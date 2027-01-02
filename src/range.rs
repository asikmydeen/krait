//! Interval abstract interpretation used to prove contracts statically.
//!
//! Sound but deliberately simple: intervals over `i64`, three-valued
//! comparisons, path refinement from `if` conditions, direct relational facts
//! (`a <= b` between variables), and widening to "any value" at loop heads and
//! joins it cannot merge. It proves what it can and says nothing otherwise - a
//! `runtime-checked` verdict is always safe.
//!
//! What keeps it sound:
//! - only integer-typed variables are tracked (float order has NaN, and
//!   `x < y` does not mean `x <= y - 1` for floats);
//! - a variable whose `&mut` reference outlives the statement that made it is
//!   never tracked, and a call taking `&mut x` forgets `x`;
//! - a loop head forgets everything the condition or body may write, and the
//!   state after a loop joins every `break`;
//! - facts about a shadowing name die with its scope.

use crate::ast::*;
use crate::proof::{Guess, RESULT};
use std::cell::OnceCell;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::sync::{LazyLock, Mutex, MutexGuard};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bound {
    NegInf,
    Int(i64),
    PosInf,
}

/// `PosInf` says that no bound is known. The type has one all the same: `i64::MAX`, or
/// `u64::MAX`, which no `Bound` can hold.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Interval {
    lo: Bound,
    hi: Bound,
}

const TOP: Interval = Interval { lo: Bound::NegInf, hi: Bound::PosInf };

impl Interval {
    /// Past `i64::MAX`, where only a `u64` goes, a bound says no more than that.
    fn singleton(n: i128) -> Self {
        match i64::try_from(n) {
            Ok(n) => Interval { lo: Bound::Int(n), hi: Bound::Int(n) },
            Err(_) => Interval { lo: Bound::Int(i64::MAX), hi: Bound::PosInf },
        }
    }

    /// The values an integer type can hold (`i64` is unbounded here: its
    /// arithmetic traps instead of leaving the type).
    fn of_type(t: &Type) -> Interval {
        match crate::check::int_type_range(t) {
            Some((lo, hi)) => Interval {
                lo: if lo == i64::MIN.into() { Bound::NegInf } else { Bound::Int(lo as i64) },
                hi: if hi >= i64::MAX.into() { Bound::PosInf } else { Bound::Int(hi as i64) },
            },
            None => TOP,
        }
    }

    /// Intersection; `b` when the two do not overlap (an unreachable state).
    fn meet(a: Interval, b: Interval) -> Interval {
        let lo = max_bound(a.lo, b.lo);
        let hi = min_bound(a.hi, b.hi);
        match (lo, hi) {
            (Bound::Int(x), Bound::Int(y)) if x > y => b,
            _ => Interval { lo, hi },
        }
    }

    fn is_top(self) -> bool {
        self == TOP
    }

    fn join(a: Interval, b: Interval) -> Interval {
        Interval { lo: min_bound(a.lo, b.lo), hi: max_bound(a.hi, b.hi) }
    }

    fn neg(a: Interval) -> Interval {
        let flip = |b: Bound| match b {
            Bound::NegInf => Bound::PosInf,
            Bound::Int(x) => Bound::Int(x.saturating_neg()),
            Bound::PosInf => Bound::NegInf,
        };
        Interval { lo: flip(a.hi), hi: flip(a.lo) }
    }

    fn add(a: Interval, b: Interval) -> Interval {
        let lo = match (a.lo, b.lo) {
            (Bound::NegInf, _) | (_, Bound::NegInf) => Bound::NegInf,
            (Bound::Int(x), Bound::Int(y)) => match x.checked_add(y) {
                Some(v) => Bound::Int(v),
                None => return TOP,
            },
            _ => Bound::PosInf,
        };
        let hi = match (a.hi, b.hi) {
            (Bound::PosInf, _) | (_, Bound::PosInf) => Bound::PosInf,
            (Bound::Int(x), Bound::Int(y)) => match x.checked_add(y) {
                Some(v) => Bound::Int(v),
                None => return TOP,
            },
            _ => Bound::NegInf,
        };
        Interval { lo, hi }
    }

    fn sub(a: Interval, b: Interval) -> Interval {
        Self::add(a, Self::neg(b))
    }

    /// Bounds `self * k` for a constant `k`; top when it would overflow.
    fn scale(self, k: i64) -> Interval {
        if k == 0 {
            return Interval::singleton(0);
        }
        let scale_bound = |b: Bound| -> Option<Bound> {
            match b {
                Bound::NegInf => Some(if k > 0 { Bound::NegInf } else { Bound::PosInf }),
                Bound::PosInf => Some(if k > 0 { Bound::PosInf } else { Bound::NegInf }),
                Bound::Int(x) => x.checked_mul(k).map(Bound::Int),
            }
        };
        let (lo, hi) = if k > 0 {
            match (scale_bound(self.lo), scale_bound(self.hi)) {
                (Some(lo), Some(hi)) => (lo, hi),
                _ => return TOP,
            }
        } else {
            match (scale_bound(self.hi), scale_bound(self.lo)) {
                (Some(lo), Some(hi)) => (lo, hi),
                _ => return TOP,
            }
        };
        Interval { lo, hi }
    }

    fn mul(a: Interval, b: Interval) -> Interval {
        // A constant operand scales the other exactly (including infinities).
        if let (Bound::Int(x), Bound::Int(y)) = (a.lo, a.hi) {
            if x == y {
                return b.scale(x);
            }
        }
        if let (Bound::Int(x), Bound::Int(y)) = (b.lo, b.hi) {
            if x == y {
                return a.scale(x);
            }
        }
        // Both finite: min/max of the four corner products.
        if let (Bound::Int(a0), Bound::Int(a1), Bound::Int(b0), Bound::Int(b1)) = (a.lo, a.hi, b.lo, b.hi) {
            let mut acc: Option<Interval> = None;
            for x in [a0, a1] {
                for y in [b0, b1] {
                    let v = match x.checked_mul(y) {
                        Some(v) => v,
                        None => return TOP,
                    };
                    let p = Interval::singleton(v.into());
                    acc = Some(match acc {
                        Some(prev) => Interval::join(prev, p),
                        None => p,
                    });
                }
            }
            return acc.unwrap_or(TOP);
        }
        // At least one infinite bound: use sign reasoning. Multiplication is
        // monotone on each sign quadrant.
        let nonneg = |i: Interval| matches!(i.lo, Bound::Int(x) if x >= 0);
        let nonpos = |i: Interval| matches!(i.hi, Bound::Int(x) if x <= 0);
        if nonneg(a) && nonneg(b) {
            let lo = match (a.lo, b.lo) {
                (Bound::Int(x), Bound::Int(y)) => match x.checked_mul(y) {
                    Some(v) => Bound::Int(v),
                    None => return TOP,
                },
                _ => return TOP,
            };
            let hi = match (a.hi, b.hi) {
                (Bound::PosInf, _) | (_, Bound::PosInf) => Bound::PosInf,
                (Bound::Int(x), Bound::Int(y)) => match x.checked_mul(y) {
                    Some(v) => Bound::Int(v),
                    None => return TOP,
                },
                _ => return TOP,
            };
            return Interval { lo, hi };
        }
        if nonpos(a) && nonpos(b) {
            // Smallest product is at the endpoints nearest zero; the largest
            // is unbounded when either interval is unbounded below.
            let lo = match (a.hi, b.hi) {
                (Bound::Int(x), Bound::Int(y)) => match x.checked_mul(y) {
                    Some(v) => Bound::Int(v),
                    None => return TOP,
                },
                _ => return TOP,
            };
            let hi = match (a.lo, b.lo) {
                (Bound::NegInf, _) | (_, Bound::NegInf) => Bound::PosInf,
                (Bound::Int(x), Bound::Int(y)) => match x.checked_mul(y) {
                    Some(v) => Bound::Int(v),
                    None => return TOP,
                },
                _ => return TOP,
            };
            return Interval { lo, hi };
        }
        if nonneg(a) && nonpos(b) {
            let hi = Bound::Int(0);
            let lo = match (a.hi, b.lo) {
                (Bound::PosInf, _) | (_, Bound::NegInf) => Bound::NegInf,
                (Bound::Int(x), Bound::Int(y)) => match x.checked_mul(y) {
                    Some(v) => Bound::Int(v),
                    None => return TOP,
                },
                _ => return TOP,
            };
            return Interval { lo, hi };
        }
        if nonpos(a) && nonneg(b) {
            let hi = Bound::Int(0);
            let lo = match (a.lo, b.hi) {
                (Bound::NegInf, _) | (_, Bound::PosInf) => Bound::NegInf,
                (Bound::Int(x), Bound::Int(y)) => match x.checked_mul(y) {
                    Some(v) => Bound::Int(v),
                    None => return TOP,
                },
                _ => return TOP,
            };
            return Interval { lo, hi };
        }
        TOP
    }

    fn div(a: Interval, b: Interval) -> Interval {
        let d = match (b.lo, b.hi) {
            (Bound::Int(x), Bound::Int(y)) if x == y && x != 0 => x,
            _ => return TOP,
        };
        // Division by a negative number flips the sign of infinities and the
        // order of the endpoints.
        let div_bound = |bound: Bound| -> Option<Bound> {
            match bound {
                Bound::NegInf => Some(if d > 0 { Bound::NegInf } else { Bound::PosInf }),
                Bound::PosInf => Some(if d > 0 { Bound::PosInf } else { Bound::NegInf }),
                Bound::Int(v) => v.checked_div(d).map(Bound::Int),
            }
        };
        let (lo, hi) = if d > 0 {
            match (div_bound(a.lo), div_bound(a.hi)) {
                (Some(lo), Some(hi)) => (lo, hi),
                _ => return TOP,
            }
        } else {
            match (div_bound(a.hi), div_bound(a.lo)) {
                (Some(lo), Some(hi)) => (lo, hi),
                _ => return TOP,
            }
        };
        Interval { lo, hi }
    }

    /// `& | ^ << >>` on 64-bit integers.
    fn bitwise(op: BinOp, a: Interval, b: Interval) -> Interval {
        let top = TOP;
        let ends = |i: Interval| {
            let lo = if let Bound::Int(x) = i.lo { x } else { i64::MIN };
            let hi = if let Bound::Int(x) = i.hi { x } else { i64::MAX };
            (lo, hi)
        };
        let ((alo, ahi), (blo, bhi)) = (ends(a), ends(b));
        // `i64::MAX` stands for no bound: a `u64` may be larger.
        let most = |hi: i64| if hi == i64::MAX { Bound::PosInf } else { Bound::Int(hi) };
        let upto = |hi: i64| Interval { lo: Bound::Int(0), hi: most(hi) };
        match op {
            BinOp::BitAnd if alo >= 0 && blo >= 0 => upto(ahi.min(bhi)),
            BinOp::BitAnd if alo >= 0 => upto(ahi),
            BinOp::BitAnd if blo >= 0 => upto(bhi),
            // No bit above the highest one of either operand.
            BinOp::BitOr | BinOp::BitXor if alo >= 0 && blo >= 0 => {
                let bits = 64 - (ahi | bhi).leading_zeros();
                upto(((1u64 << bits) - 1) as i64)
            }
            // Moves toward 0 or -1; an amount outside 0..=63 traps.
            BinOp::Shr => Interval { lo: Bound::Int(alo.min(0)), hi: most(ahi.max(-1)) },
            _ => top,
        }
    }

    fn rem(a: Interval, b: Interval) -> Interval {
        let d = match (b.lo, b.hi) {
            (Bound::Int(x), Bound::Int(y)) if x == y && x != 0 && x != -1 => x,
            _ => return TOP,
        };
        let m = match d.checked_abs() {
            Some(m) => m,
            None => return TOP,
        };
        match (a.lo, a.hi) {
            (Bound::Int(x), Bound::Int(y)) if x >= 0 && y >= 0 => Interval { lo: Bound::Int(0), hi: Bound::Int(m - 1) },
            (Bound::Int(x), Bound::Int(y)) if x < 0 && y < 0 => Interval { lo: Bound::Int(-(m - 1)), hi: Bound::Int(0) },
            _ => Interval { lo: Bound::Int(-(m - 1)), hi: Bound::Int(m - 1) },
        }
    }

    fn lt(a: Interval, b: Interval) -> Truth {
        match (a.hi, b.lo) {
            (Bound::NegInf, _) | (_, Bound::PosInf) => return Truth::True,
            (Bound::Int(x), Bound::Int(y)) if x < y => return Truth::True,
            _ => {}
        }
        match (a.lo, b.hi) {
            (Bound::PosInf, _) | (_, Bound::NegInf) => return Truth::False,
            (Bound::Int(x), Bound::Int(y)) if x >= y => return Truth::False,
            _ => {}
        }
        Truth::Unknown
    }

    fn le(a: Interval, b: Interval) -> Truth {
        match (a.hi, b.lo) {
            (Bound::NegInf, _) => return Truth::True,
            (Bound::Int(x), Bound::Int(y)) if x <= y => return Truth::True,
            _ => {}
        }
        match (a.lo, b.hi) {
            (_, Bound::NegInf) | (Bound::PosInf, _) => return Truth::False,
            (Bound::Int(x), Bound::Int(y)) if x > y => return Truth::False,
            _ => {}
        }
        Truth::Unknown
    }

    /// `a` contains no value outside `b`.
    fn subset(a: Interval, b: Interval) -> bool {
        let lo_ok = match (a.lo, b.lo) {
            (_, Bound::NegInf) => true,
            (Bound::NegInf, _) => false,
            (Bound::Int(x), Bound::Int(y)) => x >= y,
            (Bound::Int(_), Bound::PosInf) => true,
            (Bound::PosInf, _) => false,
        };
        let hi_ok = match (a.hi, b.hi) {
            (_, Bound::PosInf) => true,
            (Bound::PosInf, _) => false,
            (Bound::Int(x), Bound::Int(y)) => x <= y,
            (Bound::Int(_), Bound::NegInf) => false,
            (Bound::NegInf, _) => true,
        };
        lo_ok && hi_ok
    }

    /// Exact interval of `abs(x)` for `x` in `self`.
    fn abs(self) -> Interval {
        let abs_bound = |b: Bound| -> Bound {
            match b {
                Bound::NegInf | Bound::PosInf => Bound::PosInf,
                Bound::Int(x) => match x.checked_abs() {
                    Some(v) => Bound::Int(v),
                    None => Bound::PosInf,
                },
            }
        };
        let hi = max_bound(abs_bound(self.lo), abs_bound(self.hi));
        let contains_zero = match (self.lo, self.hi) {
            (Bound::Int(l), Bound::Int(h)) => l <= 0 && h >= 0,
            _ => true,
        };
        let lo = if contains_zero {
            Bound::Int(0)
        } else {
            min_bound(abs_bound(self.lo), abs_bound(self.hi))
        };
        Interval { lo, hi }
    }

    /// Three-valued equality: only a pair of the same singleton is known equal.
    fn eq(a: Interval, b: Interval) -> Truth {
        match ((a.lo, a.hi), (b.lo, b.hi)) {
            ((Bound::Int(x), Bound::Int(y)), (Bound::Int(u), Bound::Int(w))) if x == y && u == w => {
                if x == u {
                    Truth::True
                } else {
                    Truth::False
                }
            }
            _ => {
                let separated = match (a.hi, b.lo) {
                    (Bound::Int(x), Bound::Int(y)) => x < y,
                    _ => false,
                } || match (b.hi, a.lo) {
                    (Bound::Int(x), Bound::Int(y)) => x < y,
                    _ => false,
                };
                if separated {
                    Truth::False
                } else {
                    Truth::Unknown
                }
            }
        }
    }

    fn excludes_zero(self) -> bool {
        match (self.lo, self.hi) {
            (Bound::Int(x), _) if x > 0 => true,
            (_, Bound::Int(y)) if y < 0 => true,
            _ => false,
        }
    }
}

fn min_bound(a: Bound, b: Bound) -> Bound {
    match (a, b) {
        (Bound::NegInf, _) | (_, Bound::NegInf) => Bound::NegInf,
        (Bound::PosInf, x) | (x, Bound::PosInf) => x,
        (Bound::Int(x), Bound::Int(y)) => Bound::Int(x.min(y)),
    }
}

fn max_bound(a: Bound, b: Bound) -> Bound {
    match (a, b) {
        (Bound::PosInf, _) | (_, Bound::PosInf) => Bound::PosInf,
        (Bound::NegInf, x) | (x, Bound::NegInf) => x,
        (Bound::Int(x), Bound::Int(y)) => Bound::Int(x.max(y)),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Truth {
    True,
    False,
    Unknown,
}

fn not(t: Truth) -> Truth {
    match t {
        Truth::True => Truth::False,
        Truth::False => Truth::True,
        Truth::Unknown => Truth::Unknown,
    }
}

/// Types the checker inferred, keyed by AST address: `let` statements, and
/// (match arm, name) for pattern bindings.
#[derive(Default, Debug)]
pub struct LocalTypes {
    pub lets: HashMap<usize, Type>,
    pub arms: HashMap<(usize, String), Type>,
    pub values: HashMap<usize, Type>,
}

const BUILTINS: [&str; 9] = ["assert", "len", "abs", "min", "max", "str_len", "str_byte", "buffer_len", "buffer_get"];

#[derive(Clone, Default)]
struct State {
    vars: HashMap<String, Interval>,
    notzero: HashSet<String>,
    /// `a <= b` between variables, e.g. from `requires { lo <= hi }`.
    le_facts: HashSet<(String, String)>,
    /// `a < b` between variables (strict, so `a <= b - 1` over the integers).
    lt_facts: HashSet<(String, String)>,
    /// General linear inequalities `Lin <= 0` from conditions, e.g. `x + y <= 3`.
    linear_facts: Vec<Lin>,
    /// Known types: which variables are integers, and array lengths.
    types: HashMap<String, Type>,
    /// Variables that something else may write through a live reference.
    untracked: Rc<HashSet<String>>,
    /// What each `ExprKind::Value` evaluated to, by where it is written.
    values: HashMap<Span, Interval>,
    /// Control never gets here (after `return`, `break` or `continue`).
    dead: bool,
}

impl State {
    fn get(&self, name: &str) -> Interval {
        self.vars.get(name).copied().unwrap_or(TOP)
    }

    /// The integer type of a variable the analysis may reason about.
    fn int_type(&self, name: &str) -> Option<&Type> {
        if self.untracked.contains(name) {
            return None;
        }
        match self.types.get(name)? {
            Type::Ref(inner, _) if inner.is_integer() => Some(inner),
            t if t.is_integer() => Some(t),
            _ => None,
        }
    }

    /// Whether a call of `name` is one of the builtins that only compute.
    fn builtin(&self, name: &str) -> bool {
        BUILTINS.contains(&name) && !self.untracked.contains(&format!("{}()", name))
    }

    fn tracked(&self, name: &str) -> bool {
        self.int_type(name).is_some()
    }

    fn set(&mut self, name: &str, i: Interval) {
        let old = self.get(name);
        if i.is_top() {
            self.vars.remove(name);
        } else {
            self.vars.insert(name.to_string(), i);
            if i == Interval::singleton(0) {
                self.notzero.remove(name);
            }
        }
        // Facts survive a narrowing (the value set only shrank) but not a
        // widening.
        if !Interval::subset(i, old) {
            self.forget_relations(name);
        }
    }

    fn forget_relations(&mut self, name: &str) {
        self.le_facts.retain(|(a, b)| a != name && b != name);
        self.lt_facts.retain(|(a, b)| a != name && b != name);
        self.linear_facts.retain(|c| !c.coeffs.keys().any(|n| n == name || length_owner(n) == Some(name)));
    }

    /// Assignment (`let` or `x = e`): the old value and every fact about it
    /// are gone. The new value is one the variable's type can hold.
    fn assign(&mut self, name: &str, i: Interval) {
        self.forget_relations(name);
        self.notzero.remove(name);
        let range = match self.int_type(name) {
            Some(t) => Interval::of_type(t),
            None => {
                self.vars.remove(name);
                return;
            }
        };
        let i = if Interval::subset(i, range) { i } else { range };
        if i.is_top() {
            self.vars.remove(name);
        } else {
            self.vars.insert(name.to_string(), i);
        }
    }

    /// What is known about `name` once `value` is assigned to it. Arithmetic is
    /// exact or stops the program, so for `x = x + r` the old value is the new one
    /// less `r`, in every fact about it; otherwise the new value equals `value`.
    fn after_assignment(&self, name: &str, value: &Expr) -> Vec<Lin> {
        const LIMIT: i128 = 1 << 40;
        let Some(mut rest) = lin_from_expr(value, self) else { return Vec::new() };
        let new = Lin::var(name);
        let mut known = match rest.coeffs.remove(name) {
            None if rest.is_constant() => Vec::new(), // the interval says it
            None => {
                let equal = new.add(&rest.neg());
                vec![equal.neg(), equal]
            }
            Some(sign @ (1 | -1)) => {
                let Some(old) = new.add(&rest.neg()).scale(sign) else { return Vec::new() };
                linear_assumptions(self)
                    .iter()
                    // A bound on `name` alone moves with the interval.
                    .filter(|f| f.coeffs.contains_key(name) && (f.coeffs.len() > 1 || !rest.is_constant()))
                    .filter_map(|f| {
                        let mut others = f.clone();
                        let k = others.coeffs.remove(name)?;
                        Some(others.add(&old.scale(k)?))
                    })
                    .collect()
            }
            Some(_) => Vec::new(),
        };
        known.retain(|f| !f.is_constant() && f.magnitude_ok(LIMIT));
        known
    }

    /// Adds facts from `after_assignment`, when `name` can be reasoned about.
    fn add_linear(&mut self, name: &str, facts: Vec<Lin>) {
        if self.tracked(name) {
            for f in facts {
                if self.linear_facts.len() < 32 && !self.linear_facts.contains(&f) {
                    self.linear_facts.push(f);
                }
            }
        }
    }

    /// Something may have written `name`: only its type is still known.
    fn havoc(&mut self, name: &str) {
        self.assign(name, TOP);
    }

    /// Brings a new variable into scope, hiding any other of that name.
    fn declare(&mut self, name: &str, ty: Option<Type>, i: Interval) {
        match ty {
            Some(t) => {
                self.types.insert(name.to_string(), t);
            }
            None => {
                self.types.remove(name);
            }
        }
        self.assign(name, i);
    }

    fn is_notzero(&self, name: &str) -> bool {
        self.notzero.contains(name) || (self.tracked(name) && self.get(name).excludes_zero())
    }

    fn fact_le(&self, a: &str, b: &str) -> bool {
        a == b || self.le_facts.contains(&(a.to_string(), b.to_string()))
    }

    fn fact_lt(&self, a: &str, b: &str) -> bool {
        self.lt_facts.contains(&(a.to_string(), b.to_string()))
    }

    /// What is known about variables that were just written.
    fn guesses(&self, names: &[String]) -> Vec<Guess> {
        let mut out = Vec::new();
        let names: BTreeSet<&String> = names.iter().filter(|n| self.tracked(n)).collect();
        for n in &names {
            bounds(n, self.get(n), &mut out);
            if self.notzero.contains(*n) {
                out.push(Guess { terms: vec![(n.to_string(), 1)], constant: 0, nonzero: true });
            }
        }
        let mut pairs: Vec<_> = self.le_facts.iter().map(|p| (p, 0)).chain(self.lt_facts.iter().map(|p| (p, 1))).collect();
        pairs.sort();
        for ((a, b), constant) in pairs {
            if a != b && (names.contains(a) || names.contains(b)) {
                out.push(Guess { terms: vec![(a.clone(), 1), (b.clone(), -1)], constant, nonzero: false });
            }
        }
        for l in &self.linear_facts {
            if l.coeffs.keys().any(|n| names.contains(n)) {
                let terms = l.coeffs.iter().map(|(n, k)| (n.clone(), *k)).collect();
                out.push(Guess { terms, constant: l.constant, nonzero: false });
            }
        }
        out
    }

    fn merge(a: &State, b: &State) -> State {
        if a.dead {
            return b.clone();
        }
        if b.dead {
            return a.clone();
        }
        let mut out = State { untracked: a.untracked.clone(), ..State::default() };
        let mut names: HashSet<&String> = a.vars.keys().collect();
        names.extend(b.vars.keys());
        for n in names {
            let joined = Interval::join(a.get(n), b.get(n));
            if !joined.is_top() {
                out.vars.insert(n.clone(), joined);
            }
        }
        for (s, i) in &a.values {
            if let Some(j) = b.values.get(s) {
                out.values.insert(*s, Interval::join(*i, *j));
            }
        }
        for n in a.notzero.intersection(&b.notzero) {
            out.notzero.insert(n.clone());
        }
        for f in a.le_facts.intersection(&b.le_facts) {
            out.le_facts.insert(f.clone());
        }
        for f in a.lt_facts.intersection(&b.lt_facts) {
            out.lt_facts.insert(f.clone());
        }
        for f in &a.linear_facts {
            if b.linear_facts.contains(f) && !out.linear_facts.contains(f) {
                out.linear_facts.push(f.clone());
            }
        }
        for (n, t) in &a.types {
            if b.types.get(n) == Some(t) {
                out.types.insert(n.clone(), t.clone());
            }
        }
        out
    }
}

/// The variable whose length is called `n`.
fn length_owner(n: &str) -> Option<&str> {
    n.strip_suffix(crate::proof::LENGTH)
}

/// The name for the length that `e` reads, when it is of text or a buffer in a variable
/// that nothing else writes.
fn length_name(e: &Expr, st: &State) -> Option<String> {
    let ExprKind::Call(f, args) = &e.kind else { return None };
    if !matches!(f.as_str(), "len" | "buffer_len" | "str_len") || args.len() != 1 || !st.builtin(f) {
        return None;
    }
    name_of_sized(&args[0], st)
}

fn name_of_sized(e: &Expr, st: &State) -> Option<String> {
    let e = if let ExprKind::Borrow(x, false) = &e.kind { x } else { e };
    let n = name_of(e)?;
    (st.types.get(n).is_some_and(crate::proof::is_sized) && !st.untracked.contains(n)).then(|| format!("{}{}", n, crate::proof::LENGTH))
}

/// An interval as facts about `name`.
fn bounds(name: &str, i: Interval, out: &mut Vec<Guess>) {
    if let Bound::Int(lo) = i.lo {
        out.push(Guess { terms: vec![(name.to_string(), -1)], constant: lo as i128, nonzero: false });
    }
    if let Bound::Int(hi) = i.hi {
        out.push(Guess { terms: vec![(name.to_string(), 1)], constant: -(hi as i128), nonzero: false });
    }
}

/// States leaving a loop other than through its condition.
#[derive(Default)]
struct LoopExits {
    breaks: Vec<State>,
    continues: Vec<State>,
}

/// Names one block (or match arm) declares, with what they meant outside.
struct Scope {
    saved: Vec<(String, Option<Interval>, Option<Type>, bool)>,
    /// How many exits the innermost loop had when the scope opened.
    exits: (usize, usize),
}

impl Scope {
    fn open(ctx: &Ctx) -> Scope {
        let exits = ctx.loops.last().map_or((0, 0), |l| (l.breaks.len(), l.continues.len()));
        Scope { saved: Vec::new(), exits }
    }

    /// Call before `name` is declared in this scope.
    fn declare(&mut self, name: &str, st: &State) {
        if !self.saved.iter().any(|(n, ..)| n == name) {
            self.saved.push((
                name.to_string(),
                st.vars.get(name).copied(),
                st.types.get(name).cloned(),
                st.notzero.contains(name),
            ));
        }
    }

    fn close(self, st: &mut State, ctx: &mut Ctx) {
        // States that jumped out of the scope may predate the shadowing, so
        // there only the outer variable's type is certain.
        if let Some(l) = ctx.loops.last_mut() {
            let (b, c) = self.exits;
            for exit in l.breaks[b..].iter_mut().chain(l.continues[c..].iter_mut()) {
                for (n, _, ty, _) in &self.saved {
                    exit.declare(n, ty.clone(), TOP);
                }
            }
        }
        for (n, iv, ty, notzero) in self.saved {
            st.declare(&n, ty, iv.unwrap_or(TOP));
            if notzero {
                st.notzero.insert(n);
            }
        }
    }
}

struct ReturnPoint {
    state: State,
    expr: Option<Expr>,
}

struct Ctx<'a> {
    returns: Vec<ReturnPoint>,
    invariant_errors: Vec<(Span, String)>,
    call_obligations: Vec<CallObligation>,
    asserts: Vec<(usize, Span, String, &'static str)>,
    guesses: HashMap<(usize, bool), Vec<Guess>>,
    /// For each `x += e`, by address: what `e` can be.
    added: HashMap<usize, Interval>,
    /// For each `x = e`, by address: what `e` can be.
    assigned: HashMap<usize, Interval>,
    /// One entry per enclosing loop.
    loops: Vec<LoopExits>,
    /// One entry per enclosing `ExprKind::Value`: what its branches gave.
    gives: Vec<Vec<Interval>>,
    locals: &'a LocalTypes,
    /// Every name this function declares, in any scope.
    declared: HashSet<String>,
    /// Parameters of type `&mut T`.
    mut_params: HashSet<String>,
    /// Functions of the program, for checking their preconditions.
    fns: &'a HashMap<String, &'a FnDecl>,
}

pub struct FnFacts {
    pub ensures: Vec<bool>,
    /// For each `ensures`: "interval", "linear" or "runtime".
    pub ensures_rules: Vec<&'static str>,
    /// Loop invariants that could not be proved (entry or preservation).
    pub invariant_errors: Vec<(Span, String)>,
    /// Preconditions of callees checked at their call sites.
    pub call_obligations: Vec<CallObligation>,
    /// Each `assert` by address, its condition, and what may have proved it.
    pub asserts: Vec<(usize, Span, String, &'static str)>,
    /// What is known where paths meet, for the proof checker to confirm.
    pub guesses: HashMap<(usize, bool), Vec<Guess>>,
}

/// A callee's `requires` clause checked against the caller's state.
#[derive(Clone, Debug)]
pub struct CallObligation {
    /// The call, by address, and which clause.
    pub place: (usize, usize),
    pub callee: String,
    pub span: Span,
    pub clause: String,
    /// The precondition is provably false here.
    pub violated: bool,
    /// "interval", "linear", "violated" or "runtime".
    pub rule: &'static str,
}

/// Proves contracts and index bounds of one function.
/// `consts` are the program's top-level constants (name -> (type, value)), used
/// to seed the initial state. `ask` says whether an external solver may be asked.
pub fn analyze(
    f: &FnDecl,
    fns: &HashMap<String, &FnDecl>,
    consts: &HashMap<String, (Type, crate::ast::ConstValue)>,
    locals: &LocalTypes,
    ask: bool,
) -> FnFacts {
    let mut facts = FnFacts {
        ensures: vec![false; f.ensures.len()],
        ensures_rules: vec!["runtime"; f.ensures.len()],
        invariant_errors: Vec::new(),
        call_obligations: Vec::new(),
        asserts: Vec::new(),
        guesses: HashMap::new(),
    };
    if f.is_extern {
        return facts;
    }
    let an = Analyzer { use_linear: true, use_smt: ask };
    let an_no_linear = Analyzer { use_linear: false, use_smt: false };
    let an_no_smt = Analyzer { use_linear: true, use_smt: false };
    let mut_params: HashSet<String> = f
        .params
        .iter()
        .filter(|(_, t)| matches!(t, Type::Ref(_, true)))
        .map(|(n, _)| n.clone())
        .collect();
    let mut untracked = HashSet::new();
    collect_aliased_block(&f.body, fns, locals, &mut_params, &mut untracked);
    let mut declared = HashSet::new();
    collect_declared_block(&f.body, &mut declared);
    // A function of the program that has the name of a builtin is not the builtin.
    untracked.extend(BUILTINS.iter().filter(|b| fns.contains_key(**b)).map(|b| format!("{}()", b)));
    let mut st = State { untracked: Rc::new(untracked), ..State::default() };
    for (cname, (cty, cval)) in consts {
        st.types.insert(cname.clone(), cty.clone());
        if let crate::ast::ConstValue::Int(n) = cval {
            st.vars.insert(cname.clone(), Interval::singleton(*n));
        }
    }
    for (pname, pty) in &f.params {
        // `declare` also hides a constant of the same name.
        st.declare(pname, Some(pty.clone()), TOP);
    }
    for c in &f.requires {
        an.refine(&mut st, c, true);
    }
    let mut ctx: Ctx = Ctx {
        returns: Vec::new(),
        invariant_errors: Vec::new(),
        asserts: Vec::new(),
        call_obligations: Vec::new(),
        guesses: HashMap::new(),
        added: HashMap::new(),
        assigned: HashMap::new(),
        loops: Vec::new(),
        gives: Vec::new(),
        locals,
        declared,
        mut_params,
        fns,
    };
    let final_state = an.exec_block(&f.body, st, &mut ctx);
    facts.invariant_errors = std::mem::take(&mut ctx.invariant_errors);
    facts.call_obligations = std::mem::take(&mut ctx.call_obligations);
    facts.asserts = std::mem::take(&mut ctx.asserts);
    let mut seen = HashSet::new();
    facts.asserts.retain(|(place, ..)| seen.insert(*place));
    facts.guesses = std::mem::take(&mut ctx.guesses);
    if f.ensures.is_empty() {
        return facts;
    }
    let mut returns = std::mem::take(&mut ctx.returns);
    if !final_state.dead {
        returns.push(ReturnPoint { state: final_state, expr: None });
    }

    let mut out = Vec::new();
    let mut rules = Vec::new();
    for c in &f.ensures {
        // A local that reuses a name from the clause would be mistaken for it.
        let mut proved = !clause_names(c).iter().any(|n| n != "result" && ctx.declared.contains(n));
        let mut needs_linear = false;
        let mut needs_smt = false;
        for rp in &returns {
            let st = rp.state.clone();
            let clause = match &rp.expr {
                Some(e) => replace_result(c, e),
                None => c.clone(),
            };
            if an.truth(&st, &clause) != Truth::True {
                proved = false;
                break;
            }
            if an_no_linear.truth(&st, &clause) != Truth::True {
                if an_no_smt.truth(&st, &clause) == Truth::True {
                    needs_linear = true;
                } else {
                    needs_smt = true;
                }
            }
        }
        out.push(proved);
        rules.push(if !proved {
            "runtime"
        } else if needs_smt {
            "smt"
        } else if needs_linear {
            "linear"
        } else {
            "interval"
        });
    }
    facts.ensures = out;
    facts.ensures_rules = rules;
    facts
}

#[derive(Clone, Copy)]
struct Analyzer {
    /// Whether the linear arithmetic prover may be consulted.
    use_linear: bool,
    /// Whether the optional SMT solver (when available) may be consulted.
    use_smt: bool,
}

impl Analyzer {
    fn eval(&self, e: &Expr, st: &State) -> Option<Interval> {
        match &e.kind {
            ExprKind::Int(n) => Some(Interval::singleton((*n).into())),
            ExprKind::Big(n) => Some(Interval::singleton((*n).into())),
            ExprKind::Var(n) if st.tracked(n) => Some(st.get(n)),
            ExprKind::Borrow(x, _) => self.eval(x, st),
            ExprKind::Value(_) => st.values.get(&e.span).copied(),
            // It traps unless the value fits, so past it the value does.
            ExprKind::Check(x, ty) => Some(Interval::meet(self.eval(x, st)?, Interval::of_type(ty))),
            ExprKind::Unary(UnOp::Neg, inner) => Some(Interval::neg(self.eval(inner, st)?)),
            ExprKind::Binary(op, l, r) => {
                let a = self.eval(l, st)?;
                let b = self.eval(r, st)?;
                match op {
                    BinOp::Add => Some(Interval::add(a, b)),
                    BinOp::Sub => Some(Interval::sub(a, b)),
                    BinOp::Mul => Some(Interval::mul(a, b)),
                    BinOp::Div => Some(Interval::div(a, b)),
                    BinOp::Rem => Some(Interval::rem(a, b)),
                    _ if op.is_bitwise() => Some(Interval::bitwise(*op, a, b)),
                    _ => None,
                }
            }
            ExprKind::Cast(inner, ty) => {
                // A cast keeps a value that fits and may turn any other into
                // anything the type holds.
                if !ty.is_integer() {
                    return None;
                }
                match self.eval(inner, st) {
                    Some(iv) if fits(iv, inner, ty, st) => Some(iv),
                    _ => Some(Interval::of_type(ty)),
                }
            }
            // An element holds what its type can.
            ExprKind::Index(..) => type_of_expr(e, st).filter(|t| t.is_integer()).map(|t| Interval::of_type(&t)),
            ExprKind::Call(name, args) if st.builtin(name) => match (name.as_str(), args.len()) {
                ("len", 1) if length_name(e, st).is_some() => Some(Interval { lo: Bound::Int(0), hi: Bound::Int(crate::proof::LONGEST as i64) }),
                ("len", 1) => {
                    if let Some(Type::Array(_, n)) = type_of_expr(&args[0], st) {
                        Some(Interval::singleton(n as i128))
                    } else {
                        Some(Interval { lo: Bound::Int(0), hi: Bound::PosInf })
                    }
                }
                ("buffer_len" | "str_len", 1) => Some(Interval { lo: Bound::Int(0), hi: Bound::Int(crate::proof::LONGEST as i64) }),
                ("str_byte", 2) => Some(Interval { lo: Bound::Int(0), hi: Bound::Int(255) }),
                ("buffer_get", 2) => match type_of_expr(&args[0], st)? {
                    Type::App(name, el) if name == "Buffer" && el.len() == 1 && el[0].is_integer() => Some(Interval::of_type(&el[0])),
                    _ => None,
                },
                ("abs", 1) => {
                    let a = self.eval(&args[0], st)?;
                    Some(a.abs())
                }
                ("min", 2) | ("max", 2) => {
                    let a = self.eval(&args[0], st)?;
                    let b = self.eval(&args[1], st)?;
                    let (lo, hi) = if name == "min" {
                        (min_bound(a.lo, b.lo), min_bound(a.hi, b.hi))
                    } else {
                        (max_bound(a.lo, b.lo), max_bound(a.hi, b.hi))
                    };
                    Some(Interval { lo, hi })
                }
                _ => None,
            },
            _ => None,
        }
    }

    /// Three-valued truth.
    /// The optional SMT solver is consulted only when the
    /// interval analysis and the linear prover cannot decide.
    fn truth(&self, st: &State, e: &Expr) -> Truth {
        let t = self.truth_basic(st, e);
        if t == Truth::Unknown && self.use_smt && smt_proves(st, e) {
            return Truth::True;
        }
        t
    }

    fn truth_basic(&self, st: &State, e: &Expr) -> Truth {
        match &e.kind {
            ExprKind::Bool(b) => {
                if *b {
                    Truth::True
                } else {
                    Truth::False
                }
            }
            ExprKind::Unary(UnOp::Not, inner) => not(self.truth(st, inner)),
            ExprKind::Binary(op, l, r) => match op {
                BinOp::And => {
                    let a = self.truth(st, l);
                    let b = self.truth(st, r);
                    if a == Truth::False || b == Truth::False {
                        Truth::False
                    } else if a == Truth::True && b == Truth::True {
                        Truth::True
                    } else {
                        Truth::Unknown
                    }
                }
                BinOp::Or => {
                    let a = self.truth(st, l);
                    let b = self.truth(st, r);
                    if a == Truth::True || b == Truth::True {
                        Truth::True
                    } else if a == Truth::False && b == Truth::False {
                        Truth::False
                    } else {
                        Truth::Unknown
                    }
                }
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    // Non-zero knowledge first: `x != 0` is the common case.
                    let zero_and_name = |e: &Expr, other: &Expr| -> Option<String> {
                        if matches!(e.kind, ExprKind::Int(0)) {
                            name_of(other).map(|n| n.to_string())
                        } else {
                            None
                        }
                    };
                    if matches!(op, BinOp::Ne | BinOp::Eq) {
                        let known = zero_and_name(l, r).map(|n| st.is_notzero(&n))
                            .or_else(|| zero_and_name(r, l).map(|n| st.is_notzero(&n)));
                        match (known, op) {
                            (Some(true), BinOp::Ne) => return Truth::True,
                            (Some(true), BinOp::Eq) => return Truth::False,
                            _ => {}
                        }
                    }
                    let (a, b) = match (self.eval(l, st), self.eval(r, st)) {
                        (Some(a), Some(b)) => (a, b),
                        _ => {
                            // Linear arithmetic may still decide it.
                            return if self.use_linear && linear_proves(st, e) {
                                Truth::True
                            } else {
                                Truth::Unknown
                            };
                        }
                    };
                    let base = match op {
                        BinOp::Lt => Interval::lt(a, b),
                        BinOp::Le => Interval::le(a, b),
                        BinOp::Gt => Interval::lt(b, a),
                        BinOp::Ge => Interval::le(b, a),
                        BinOp::Eq => Interval::eq(a, b),
                        BinOp::Ne => not(Interval::eq(a, b)),
                        _ => Truth::Unknown,
                    };
                    if base != Truth::Unknown {
                        return base;
                    }
                    // Linear arithmetic over the integer assumptions.
                    if self.use_linear && linear_proves(st, e) {
                        return Truth::True;
                    }
                    // Fall back to relational facts between variables.
                    match (name_of(l), name_of(r), op) {
                        (Some(x), Some(y), BinOp::Le) => {
                            if st.fact_le(x, y) {
                                return Truth::True;
                            }
                        }
                        (Some(x), Some(y), BinOp::Lt) => {
                            if st.fact_lt(x, y) {
                                return Truth::True;
                            }
                        }
                        (Some(x), Some(y), BinOp::Ge) => {
                            if st.fact_le(y, x) {
                                return Truth::True;
                            }
                        }
                        (Some(x), Some(y), BinOp::Eq) => {
                            if st.fact_le(x, y) && st.fact_le(y, x) && st.get(x) == st.get(y) && !st.get(x).is_top() {
                                return Truth::True;
                            }
                        }
                        _ => {}
                    }
                    Truth::Unknown
                }
                _ => Truth::Unknown,
            },
            _ => Truth::Unknown,
        }
    }

    fn refine(&self, st: &mut State, cond: &Expr, want: bool) {
        // Conditions are many, and starting a solver takes longer than all the rest.
        let quick = Analyzer { use_smt: false, ..*self };
        match &cond.kind {
            ExprKind::Unary(UnOp::Not, inner) => self.refine(st, inner, !want),
            ExprKind::Binary(op, l, r) => match op {
                BinOp::And => {
                    if want {
                        self.refine(st, l, true);
                        self.refine(st, r, true);
                    } else if quick.truth(st, l) == Truth::True {
                        self.refine(st, r, false);
                    } else if quick.truth(st, r) == Truth::True {
                        self.refine(st, l, false);
                    }
                }
                BinOp::Or => {
                    if want {
                        if quick.truth(st, l) == Truth::False {
                            self.refine(st, r, true);
                        } else if quick.truth(st, r) == Truth::False {
                            self.refine(st, l, true);
                        }
                    } else {
                        self.refine(st, l, false);
                        self.refine(st, r, false);
                    }
                }
                _ => self.refine_comparison(st, *op, l, r, want),
            },
            _ => {}
        }
    }

    /// Records `l <op> r` (or its negation) as a linear inequality `Lin <= 0`.
    fn add_linear_fact(&self, st: &mut State, l: &Expr, r: &Expr, op: BinOp, want: bool) {
        let (ll, rr) = match (lin_from_expr(l, st), lin_from_expr(r, st)) {
            (Some(a), Some(b)) => (a, b),
            _ => return,
        };
        let diff = ll.add(&rr.neg());
        let rev = rr.add(&ll.neg());
        let mut push = |c: Lin| {
            if st.linear_facts.len() < 64 && !st.linear_facts.contains(&c) {
                st.linear_facts.push(c);
            }
        };
        match (op, want) {
            (BinOp::Le, true) => push(diff),
            (BinOp::Lt, true) => {
                let mut c = diff;
                c.constant += 1;
                push(c);
            }
            (BinOp::Le, false) => {
                let mut c = rev;
                c.constant += 1;
                push(c);
            }
            (BinOp::Lt, false) => push(rev),
            (BinOp::Eq, true) => {
                push(diff);
                push(rev);
            }
            _ => {}
        }
    }

    fn refine_comparison(&self, st: &mut State, op: BinOp, l: &Expr, r: &Expr, want: bool) {
        // Code that runs between reading a variable and comparing it may have
        // changed the variable.
        if runs_code(l, st) || runs_code(r, st) {
            return;
        }
        let (li, ri) = match (self.eval(l, st), self.eval(r, st)) {
            (Some(a), Some(b)) => (a, b),
            _ => return,
        };
        let (op, want) = if op == BinOp::Ne { (BinOp::Eq, !want) } else { (op, want) };
        // Remember relations between variables, for the branch taken.
        let (op, l, r, li, ri) = match op {
            BinOp::Gt => (BinOp::Lt, r, l, ri, li),
            BinOp::Ge => (BinOp::Le, r, l, ri, li),
            other => (other, l, r, li, ri),
        };
        self.add_linear_fact(st, l, r, op, want);
        if let (Some(x), Some(y)) = (name_of(l), name_of(r)) {
            let xy = (x.to_string(), y.to_string());
            let yx = (y.to_string(), x.to_string());
            match (op, want) {
                (BinOp::Lt, true) => {
                    st.lt_facts.insert(xy);
                }
                (BinOp::Le, true) => {
                    st.le_facts.insert(xy);
                }
                (BinOp::Lt, false) => {
                    // !(x < y) is x >= y
                    st.le_facts.insert(yx);
                }
                (BinOp::Le, false) => {
                    // !(x <= y) is x > y
                    st.lt_facts.insert(yx);
                }
                (BinOp::Eq, true) => {
                    st.le_facts.insert(xy);
                    st.le_facts.insert(yx);
                }
                _ => {}
            }
        }

        // The most that something can be which is less than `e`.
        let below = |b: Bound, e: &Expr| if b == Bound::PosInf && is_large(e, st) { None } else { sub_one(b) };
        let (below_l, below_r) = (below(li.hi, l), below(ri.hi, r));
        match (op, want) {
            (BinOp::Lt, true) => {
                refine_var(st, l, |iv| Interval { lo: iv.lo, hi: below_r.map_or(iv.hi, |b| min_bound(iv.hi, b)) });
                refine_var(st, r, |iv| Interval { lo: add_one(li.lo).map_or(iv.lo, |b| max_bound(iv.lo, b)), hi: iv.hi });
            }
            (BinOp::Lt, false) => {
                refine_var(st, l, |iv| Interval { lo: max_bound(iv.lo, ri.lo), hi: iv.hi });
                refine_var(st, r, |iv| Interval { lo: iv.lo, hi: min_bound(iv.hi, li.hi) });
            }
            (BinOp::Le, true) => {
                refine_var(st, l, |iv| Interval { lo: iv.lo, hi: min_bound(iv.hi, ri.hi) });
                refine_var(st, r, |iv| Interval { lo: max_bound(iv.lo, li.lo), hi: iv.hi });
            }
            (BinOp::Le, false) => {
                refine_var(st, l, |iv| Interval { lo: max_bound(iv.lo, add_one(ri.lo).unwrap_or(iv.lo)), hi: iv.hi });
                refine_var(st, r, |iv| Interval { lo: iv.lo, hi: min_bound(iv.hi, below_l.unwrap_or(iv.hi)) });
            }
            (BinOp::Eq, true) => {
                if let (Bound::Int(x), Bound::Int(y)) = (ri.lo, ri.hi) {
                    if x == y {
                        refine_var(st, l, |_| ri);
                    }
                }
                if let (Bound::Int(x), Bound::Int(y)) = (li.lo, li.hi) {
                    if x == y {
                        refine_var(st, r, |_| li);
                    }
                }
            }
            (BinOp::Eq, false) => {
                for (one, other) in [(ri, l), (li, r)] {
                    if one == Interval::singleton(0) {
                        if let Some(n) = name_of(other) {
                            st.notzero.insert(n.to_string());
                            // Excluding zero tightens an interval that starts or
                            // ends at zero: [0, hi] becomes [1, hi], [lo, 0]
                            // becomes [lo, -1].
                            let cur = st.get(n);
                            let mut lo = cur.lo;
                            let mut hi = cur.hi;
                            if cur.lo == Bound::Int(0) && cur.hi != Bound::Int(0) {
                                lo = Bound::Int(1);
                            }
                            if cur.hi == Bound::Int(0) && cur.lo != Bound::Int(0) {
                                hi = Bound::Int(-1);
                            }
                            if lo != cur.lo || hi != cur.hi {
                                st.set(n, Interval { lo, hi });
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }

    /// Checks every call in `e` against the callees' preconditions.
    fn check_calls(&self, e: &Expr, st: &State, ctx: &mut Ctx) {
        if let ExprKind::Call(name, args) = &e.kind {
            if name == "assert" && args.len() == 2 && st.builtin(name) {
                let smt = self.use_smt && has_solver() && self.truth(st, &args[0]) == Truth::True;
                ctx.asserts.push((e as *const Expr as usize, e.span, crate::check::claim_source(&args[0]), if smt { "smt" } else { "linear" }));
            }
            if let Some(callee) = ctx.fns.get(name.as_str()).copied() {
                for (i, c) in callee.requires.iter().enumerate() {
                    let clause = instantiate_clause(c, callee, args, None);
                    // The clause may name a constant that a local hides here.
                    let captured = clause_names(c)
                        .iter()
                        .any(|n| ctx.declared.contains(n) && !callee.params.iter().any(|(p, _)| p == n));
                    let t = if captured { Truth::Unknown } else { self.truth(st, &clause) };
                    let rule = if t == Truth::True {
                        if (Analyzer { use_linear: false, use_smt: false }).truth(st, &clause) == Truth::True {
                            "interval"
                        } else if (Analyzer { use_linear: true, use_smt: false }).truth(st, &clause) == Truth::True {
                            "linear"
                        } else {
                            "smt"
                        }
                    } else if t == Truth::False {
                        "violated"
                    } else {
                        "runtime"
                    };
                    ctx.call_obligations.push(CallObligation {
                        place: (e as *const Expr as usize, i),
                        callee: name.clone(),
                        span: e.span,
                        clause: crate::check::expr_source(c),
                        violated: t == Truth::False,
                        rule,
                    });
                }
            }
        }
        // Closures run later with captured values; not checked here.
        for x in e.children() {
            self.check_calls(x, st, ctx);
        }
    }

    /// Analyses one evaluated expression. On return `st` holds after it: every
    /// variable the expression may write is forgotten up front, because the
    /// write can come before any other part of the same expression.
    fn visit_expr(&self, e: &Expr, st: &mut State, ctx: &mut Ctx) {
        if let ExprKind::Value(b) = &e.kind {
            // Nothing else happens in the expression, so what is known where
            // the branches end is known after it.
            let (after, given) = self.visit_value(b, st.clone(), ctx);
            *st = after;
            st.values.insert(e.span, given);
            return;
        }
        let mut writes = Vec::new();
        collect_writes_expr(e, &ctx.mut_params, &mut writes);
        if writes.is_empty() {
            self.visit_nested(e, st, ctx);
            self.check_calls(e, st, ctx);
            self.used_indexes(e, st);
            if let ExprKind::Call(name, args) = &e.kind {
                if name == "assert" && args.len() == 2 && st.builtin(name) {
                    self.refine(st, &args[0], true);
                }
            }
        } else {
            let before = st.clone();
            for w in &writes {
                st.havoc(w);
            }
            self.visit_nested(e, st, ctx);
            // The arguments of a lone call are read before the callee runs.
            let lone = matches!(&e.kind, ExprKind::Call(_, args) if !args.iter().any(contains_call));
            self.check_calls(e, if lone { &before } else { st }, ctx);
        }
    }

    /// Runs the block of a value; returns the state after it and the result.
    fn visit_value(&self, b: &Block, st: State, ctx: &mut Ctx) -> (State, Interval) {
        ctx.gives.push(Vec::new());
        let after = self.exec_block(b, st, ctx);
        let given = ctx.gives.pop().unwrap_or_default();
        let given = given.into_iter().reduce(Interval::join).unwrap_or(TOP);
        let mut writes = Vec::new();
        collect_writes_block(b, &ctx.mut_params, &mut writes);
        let mut list = after.guesses(&writes);
        bounds(RESULT, given, &mut list);
        ctx.guesses.insert((b as *const Block as usize, false), list);
        (after, given)
    }

    /// Analyses the values inside a larger expression, whose writes `st`
    /// already forgot.
    fn visit_nested(&self, e: &Expr, st: &mut State, ctx: &mut Ctx) {
        match &e.kind {
            ExprKind::Value(b) => {
                let (_, given) = self.visit_value(b, st.clone(), ctx);
                st.values.insert(e.span, given);
            }
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                self.visit_nested(a, st, ctx);
                if !b.values().is_empty() {
                    let mut rhs = st.clone();
                    self.refine(&mut rhs, a, *op == BinOp::And);
                    self.visit_nested(b, &mut rhs, ctx);
                    st.values.extend(rhs.values);
                }
            }
            ExprKind::Call(name, args) if name == "assert" && args.len() == 2 && st.builtin(name) => {
                self.visit_nested(&args[0], st, ctx);
                if !args[1].values().is_empty() {
                    let mut failed = st.clone();
                    self.refine(&mut failed, &args[0], false);
                    self.visit_nested(&args[1], &mut failed, ctx);
                    st.values.extend(failed.values);
                }
            }
            _ => {
                for x in e.children() {
                    self.visit_nested(x, st, ctx);
                }
            }
        }
    }

    /// An index that `e` has used is inside, or the program has ended.
    fn used_indexes(&self, e: &Expr, st: &mut State) {
        match &e.kind {
            ExprKind::Closure(_) | ExprKind::Value(_) => return,
            // The right side may not have run, nor what makes the message.
            ExprKind::Binary(BinOp::And | BinOp::Or, a, _) => return self.used_indexes(a, st),
            ExprKind::Call(name, args) if name == "assert" && args.len() == 2 && st.builtin(name) => return self.used_indexes(&args[0], st),
            _ => {}
        }
        for x in e.children() {
            self.used_indexes(x, st);
        }
        let ExprKind::Call(f, args) = &e.kind else { return };
        let ("buffer_get" | "str_byte", [of, i]) = (f.as_str(), args.as_slice()) else { return };
        let (true, Some(of), Some(l)) = (st.builtin(f), name_of_sized(of, st), lin_from_expr(i, st)) else { return };
        let mut below = l.add(&Lin::var(&of).neg());
        below.constant += 1;
        if st.linear_facts.len() < 32 && !st.linear_facts.contains(&below) {
            st.linear_facts.push(below);
        }
        refine_var(st, i, |iv| Interval::meet(iv, Interval { lo: Bound::Int(0), hi: Bound::Int(crate::proof::LONGEST as i64) }));
    }

    /// What every round of a loop leaves in a variable that it only writes by
    /// assignments: a value from before the loop, or one that was assigned.
    fn assigned_ranges(&self, body: &Block, writes: &[String], st: &State, ctx: &Ctx, out: &mut Vec<Guess>) {
        let mut other = Vec::new();
        let mut ranges: HashMap<&str, Interval> = HashMap::new();
        for_each_stmt(body, &mut |s| {
            for e in stmt_exprs(s) {
                collect_writes_expr(e, &ctx.mut_params, &mut other);
            }
            if let StmtKind::Assign { target: Expr { kind: ExprKind::Var(n), .. }, .. } = &s.kind {
                let iv = ctx.assigned.get(&(s as *const Stmt as usize)).copied().unwrap_or(TOP);
                let range = ranges.entry(n).or_insert_with(|| st.get(n));
                *range = Interval::join(*range, iv);
            }
        });
        for n in writes {
            if let (Some(iv), Some(t), false) = (ranges.remove(n.as_str()), st.int_type(n), other.contains(n)) {
                if !Interval::subset(Interval::of_type(t), iv) {
                    bounds(n, iv, out);
                }
            }
        }
    }

    /// After `name = f(args)`, the callee's `ensures` clauses hold for `name`:
    /// each was proved or is checked when the callee returns.
    fn assume_ensures(&self, name: &str, value: &Expr, st: &mut State, ctx: &Ctx) {
        let ExprKind::Call(f, args) = &value.kind else { return };
        let Some(callee) = ctx.fns.get(f.as_str()).copied() else { return };
        if callee.is_extern || callee.ensures.is_empty() || !st.tracked(name) {
            return;
        }
        // Arguments must still mean what the callee saw.
        let mut writes = Vec::new();
        collect_writes_expr(value, &ctx.mut_params, &mut writes);
        if !writes.is_empty() || args.iter().any(|a| clause_names(a).contains(name)) {
            return;
        }
        let mut callee_locals = HashSet::new();
        collect_declared_block(&callee.body, &mut callee_locals);
        let result = Expr { kind: ExprKind::Var(name.to_string()), span: value.span };
        for c in &callee.ensures {
            let names = clause_names(c);
            let hidden = names.iter().any(|n| {
                n != "result"
                    && (callee_locals.contains(n)
                        || (ctx.declared.contains(n) && !callee.params.iter().any(|(p, _)| p == n)))
            });
            if !hidden {
                self.refine(st, &instantiate_clause(c, callee, args, Some(&result)), true);
            }
        }
    }

    /// `x < e` held when a round began that then added at most `k` to `x`, so at the
    /// head `x <= e + k - 1`, unless `x` had more on the way in. Narrows `head`, and
    /// gives the same as guesses that name `e`.
    fn bound_counters(&self, cond: &Expr, body: &Block, counters: &[(String, bool)], st: &State, head: &mut State) -> Vec<Guess> {
        let mut out = Vec::new();
        let mut tests = Vec::new();
        conjuncts(cond, &mut tests);
        for t in tests {
            let ExprKind::Binary(op, l, r) = &t.kind else { continue };
            // As `x < e` or `x <= e` for one that grows, `x > e` or `x >= e` for one that shrinks.
            for (x, e, less) in [(l, r, matches!(op, BinOp::Lt | BinOp::Le)), (r, l, matches!(op, BinOp::Gt | BinOp::Ge))] {
                let (ExprKind::Var(x), BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) = (&x.kind, op) else { continue };
                let Some((_, up)) = counters.iter().find(|(n, up)| n == x && *up == less) else { continue };
                let Some(step) = step_of_a_round(body, x).filter(|_| st.tracked(x)) else { continue };
                let past = step - matches!(op, BinOp::Lt | BinOp::Gt) as i128;
                let (old, cur) = (st.get(x), head.get(x));
                let end = self.eval(e, head).unwrap_or(TOP);
                let fits = |n: i128| i64::try_from(n).ok();
                if let (true, Bound::Int(a), Bound::Int(b)) = (*up, old.hi, end.hi) {
                    if let Some(hi) = fits((a as i128).max(b as i128 + past)) {
                        head.set(x, Interval { lo: cur.lo, hi: min_bound(cur.hi, Bound::Int(hi)) });
                    }
                }
                if let (false, Bound::Int(a), Bound::Int(b)) = (*up, old.lo, end.lo) {
                    if let Some(lo) = fits((a as i128).min(b as i128 - past)) {
                        head.set(x, Interval { lo: max_bound(cur.lo, Bound::Int(lo)), hi: cur.hi });
                    }
                }
                if let ExprKind::Var(y) = &e.kind {
                    let sign = if *up { 1 } else { -1 };
                    out.push(Guess { terms: vec![(x.clone(), sign), (y.clone(), -sign)], constant: -past, nonzero: false });
                }
            }
        }
        out
    }

    fn exec_block(&self, b: &Block, mut st: State, ctx: &mut Ctx) -> State {
        // Declarations inside the block go out of scope at its end: restore
        // whatever the same names meant outside, or nothing at all.
        let mut scope = Scope::open(ctx);
        for s in &b.stmts {
            if let StmtKind::Let { name, .. } = &s.kind {
                scope.declare(name, &st);
            }
            st = self.exec_stmt(s, st, ctx);
        }
        scope.close(&mut st, ctx);
        st
    }

    /// What it says of the number `scrutinee`, which is in `value`, and of names for it, that `p`
    /// takes it.
    fn narrow(&self, st: &mut State, p: &Pattern, scrutinee: Option<&Expr>, value: Interval) {
        match p {
            Pattern::Tuple(parts) => {
                let Some(Expr { kind: ExprKind::TupleLit(each), .. }) = scrutinee else { return };
                for (p, e) in parts.iter().zip(each) {
                    let value = self.eval(e, st).unwrap_or(TOP);
                    self.narrow(st, p, Some(e), value);
                }
            }
            Pattern::Name(name, inside) => {
                if st.tracked(name) {
                    let known = scrutinee.map_or(Vec::new(), |e| st.after_assignment(name, e));
                    st.set(name, value);
                    st.add_linear(name, known);
                    if let Some(p) = inside {
                        self.narrow(st, p, Some(&Expr { kind: ExprKind::Var(name.clone()), span: Span::default() }), value);
                    }
                }
            }
            Pattern::Lit(_) | Pattern::Range { .. } => {
                let Some(scrutinee) = scrutinee else { return };
                let int = |n: i128| i64::try_from(n).ok().map(|n| Expr { kind: ExprKind::Int(n), span: scrutinee.span });
                let Some((low, high)) = p.numbers() else { return };
                for (end, op) in [(low, BinOp::Ge), (high, BinOp::Le)] {
                    if let Some(end) = end.and_then(int) {
                        let test = ExprKind::Binary(op, Box::new(scrutinee.clone()), Box::new(end));
                        self.refine(st, &Expr { kind: test, span: scrutinee.span }, true);
                    }
                }
            }
            _ => {}
        }
    }

    fn exec_stmt(&self, s: &Stmt, st: State, ctx: &mut Ctx) -> State {
        let after = self.exec_stmt_inner(s, st, ctx);
        if !after.dead && matches!(s.kind, StmtKind::If { .. } | StmtKind::Match { .. } | StmtKind::While { .. }) {
            let mut writes = Vec::new();
            collect_writes_stmt(s, &ctx.mut_params, &mut writes);
            let list = after.guesses(&writes);
            ctx.guesses.insert((s as *const Stmt as usize, false), list);
        }
        after
    }

    fn exec_stmt_inner(&self, s: &Stmt, mut st: State, ctx: &mut Ctx) -> State {
        match &s.kind {
            StmtKind::Let { name, init, .. } => {
                self.visit_expr(init, &mut st, ctx);
                let iv = self.eval(init, &st).unwrap_or(TOP);
                let ty = ctx.locals.lets.get(&(s as *const Stmt as usize)).cloned();
                let known = st.after_assignment(name, init);
                st.declare(name, ty, iv);
                st.add_linear(name, known);
                self.assume_ensures(name, init, &mut st, ctx);
                st
            }
            StmtKind::Assign { target, value } => {
                self.visit_expr(value, &mut st, ctx);
                self.visit_expr(target, &mut st, ctx);
                let iv = self.eval(value, &st).unwrap_or(TOP);
                match &target.kind {
                    ExprKind::Var(n) => {
                        if let Some((e, minus)) = added_to(n, value) {
                            let by = self.eval(e, &st).unwrap_or(TOP);
                            ctx.added.insert(s as *const Stmt as usize, if minus { Interval::neg(by) } else { by });
                        }
                        ctx.assigned.insert(s as *const Stmt as usize, iv);
                        let known = st.after_assignment(n, value);
                        st.assign(n, iv);
                        st.add_linear(n, known);
                        self.assume_ensures(n, value, &mut st, ctx);
                    }
                    _ => {
                        if let Some(root) = crate::check::root_name(target) {
                            st.havoc(root);
                        }
                    }
                }
                st
            }
            StmtKind::Return(v) => {
                if let Some(e) = v {
                    self.visit_expr(e, &mut st, ctx);
                }
                if !st.dead {
                    ctx.returns.push(ReturnPoint { state: st.clone(), expr: v.clone() });
                }
                st.dead = true;
                st
            }
            StmtKind::If { cond, then_block, else_block } => {
                self.visit_expr(cond, &mut st, ctx);
                let mut then_st = st.clone();
                self.refine(&mut then_st, cond, true);
                let after_then = self.exec_block(then_block, then_st, ctx);
                let mut else_st = st;
                self.refine(&mut else_st, cond, false);
                let after_else = match else_block {
                    Some(eb) => self.exec_block(eb, else_st, ctx),
                    None => else_st,
                };
                State::merge(&after_then, &after_else)
            }
            StmtKind::While { cond, invariants, body, .. } => {
                // Invariants are proved by induction: they must hold on entry,
                // they are assumed at the loop head, and they must hold again
                // wherever control goes back to it.
                for inv in invariants {
                    if self.truth(&st, inv) != Truth::True {
                        ctx.invariant_errors.push((
                            inv.span,
                            format!("loop invariant `{}` may not hold on entry", crate::check::expr_source(inv)),
                        ));
                    }
                }
                // The state at the head on any iteration: whatever the loop
                // writes is unknown, except that a counter which only grows
                // keeps its lower bound (and one which only shrinks its upper).
                let mut head = st.clone();
                let mut writes = Vec::new();
                collect_writes_expr(cond, &ctx.mut_params, &mut writes);
                collect_writes_block(body, &ctx.mut_params, &mut writes);
                for name in &writes {
                    head.havoc(name);
                }
                let counters = monotone_counters(cond, body, &ctx.mut_params);
                for (name, up) in &counters {
                    if !st.tracked(name) {
                        continue;
                    }
                    let (old, cur) = (st.get(name), head.get(name));
                    head.set(
                        name,
                        if *up {
                            Interval { lo: max_bound(old.lo, cur.lo), hi: cur.hi }
                        } else {
                            Interval { lo: cur.lo, hi: min_bound(old.hi, cur.hi) }
                        },
                    );
                }
                // The same for what is known of it and other variables, as in `i >= from`.
                for l in &st.linear_facts {
                    let mut written = l.coeffs.iter().filter(|(n, _)| writes.contains(n)).peekable();
                    let safe = |(n, k): (&String, &i128)| counters.iter().any(|(c, up)| c == n && *up == (*k < 0));
                    if written.peek().is_some() && written.all(safe) && !head.linear_facts.contains(l) {
                        head.linear_facts.push(l.clone());
                    }
                }
                let mut list = self.bound_counters(cond, body, &counters, &st, &mut head);
                list.extend(head.guesses(&writes));
                // An index that was inside before may be so again after each round.
                for l in st.linear_facts.iter().filter(|l| l.coeffs.keys().any(|n| length_owner(n).is_some())) {
                    if l.coeffs.keys().any(|n| writes.contains(n) && st.tracked(n)) {
                        let terms = l.coeffs.iter().map(|(n, k)| (n.clone(), *k)).collect();
                        list.push(Guess { terms, constant: l.constant, nonzero: false });
                    }
                }
                for inv in invariants {
                    self.refine(&mut head, inv, true);
                }
                self.visit_expr(cond, &mut head, ctx);

                ctx.loops.push(LoopExits::default());
                let mut body_st = head.clone();
                self.refine(&mut body_st, cond, true);
                let after_body = self.exec_block(body, body_st, ctx);
                let exits = ctx.loops.pop().unwrap_or_default();
                let sums = running_sums(cond, body, &counters, &writes, &st, &ctx.added);
                for (g, most) in &sums {
                    // Where branches inside meet, a part of this round is done.
                    for place in meetings(body, &g.terms[0].0) {
                        let list = ctx.guesses.entry((place, false)).or_default();
                        list.push(g.clone());
                        list.push(Guess { constant: g.constant - most, ..g.clone() });
                    }
                }
                list.extend(sums.into_iter().map(|(g, _)| g));
                self.assigned_ranges(body, &writes, &st, ctx, &mut list);
                // What starts on one side of 0 mostly stays there.
                for n in writes.iter().filter(|n| st.tracked(n) && head.get(n).lo != Bound::Int(0)) {
                    if matches!((st.get(n).lo, head.get(n).lo), (Bound::Int(0..), Bound::NegInf | Bound::Int(i64::MIN..=-1))) {
                        list.push(Guess { terms: vec![(n.clone(), -1)], constant: 0, nonzero: false });
                    }
                }
                ctx.guesses.insert((s as *const Stmt as usize, true), list);

                for inv in invariants {
                    let kept = exits
                        .continues
                        .iter()
                        .chain(std::iter::once(&after_body))
                        .all(|s| s.dead || self.truth(s, inv) == Truth::True);
                    if !kept {
                        ctx.invariant_errors.push((
                            inv.span,
                            format!("loop invariant `{}` is not preserved by the loop body", crate::check::expr_source(inv)),
                        ));
                    }
                }
                // The loop ends with the condition false, or at a `break`.
                let mut after = head;
                self.refine(&mut after, cond, false);
                if matches!(cond.kind, ExprKind::Bool(true)) {
                    after.dead = true;
                }
                for b in &exits.breaks {
                    after = State::merge(&after, b);
                }
                after.dead = after.dead || st.dead;
                after
            }
            StmtKind::Match { scrutinee, arms } => {
                self.visit_expr(scrutinee, &mut st, ctx);
                let value = self.eval(scrutinee, &st).unwrap_or(TOP);
                let mut merged: Option<State> = None;
                for arm in arms {
                    let mut arm_st = st.clone();
                    let mut scope = Scope::open(ctx);
                    let key = arm as *const MatchArm as usize;
                    for b in arm.pattern.binding_names() {
                        scope.declare(&b, &arm_st);
                        let ty = ctx.locals.arms.get(&(key, b.clone())).cloned();
                        arm_st.declare(&b, ty, TOP);
                    }
                    // A name in the pattern can hide one in the value.
                    let names = arm.pattern.binding_names();
                    self.narrow(&mut arm_st, &arm.pattern, Some(scrutinee).filter(|e| names.is_empty() || !clause_names(e).iter().any(|n| names.contains(n))), value);
                    if let Some(guard) = arm.guard() {
                        self.visit_expr(guard, &mut arm_st, ctx);
                        self.refine(&mut arm_st, guard, true);
                        // The next arm has its turn because this was false.
                        if arm.pattern.takes_all() && !clause_names(guard).iter().any(|n| arm.pattern.binding_names().contains(n)) {
                            self.refine(&mut st, guard, false);
                        }
                        let mut writes = Vec::new();
                        collect_writes_expr(guard, &ctx.mut_params, &mut writes);
                        writes.iter().for_each(|n| st.havoc(n));
                    }
                    let mut after = self.exec_block(&arm.body, arm_st, ctx);
                    scope.close(&mut after, ctx);
                    merged = Some(match merged {
                        Some(m) => State::merge(&m, &after),
                        None => after,
                    });
                }
                merged.unwrap_or(st)
            }
            StmtKind::Block(inner) => self.exec_block(inner, st, ctx),
            // The `match` has looked at it.
            StmtKind::Guard(_) => st,
            StmtKind::Expr(e) => {
                self.visit_expr(e, &mut st, ctx);
                st
            }
            StmtKind::Give(e) => {
                self.visit_expr(e, &mut st, ctx);
                let given = self.eval(e, &st).unwrap_or(TOP);
                if let (false, Some(g)) = (st.dead, ctx.gives.last_mut()) {
                    g.push(given);
                }
                st
            }
            StmtKind::Break | StmtKind::Continue => {
                if let (false, Some(l)) = (st.dead, ctx.loops.last_mut()) {
                    if matches!(s.kind, StmtKind::Break) {
                        l.breaks.push(st.clone());
                    } else {
                        l.continues.push(st.clone());
                    }
                }
                st.dead = true;
                st
            }
        }
    }
}

/// A callee's contract clause in the caller's terms: parameters become the
/// arguments, and `result` becomes `result` when given.
fn instantiate_clause(c: &Expr, callee: &FnDecl, args: &[Expr], result: Option<&Expr>) -> Expr {
    let mut map: HashMap<&str, &Expr> =
        callee.params.iter().zip(args).map(|((n, _), a)| (n.as_str(), a)).collect();
    if let Some(r) = result {
        map.insert("result", r);
    }
    substitute(c, &map)
}

/// Replaces variables in a contract clause. Forms the prover cannot read
/// anyway are copied as they are.
pub fn substitute(c: &Expr, map: &HashMap<&str, &Expr>) -> Expr {
    let sub = |x: &Expr| Box::new(substitute(x, map));
    let kind = match &c.kind {
        ExprKind::Var(n) => match map.get(n.as_str()) {
            Some(r) => return (*r).clone(),
            None => c.kind.clone(),
        },
        ExprKind::Unary(op, x) => ExprKind::Unary(op.clone(), sub(x)),
        ExprKind::Binary(op, a, b) => ExprKind::Binary(*op, sub(a), sub(b)),
        ExprKind::Cast(x, t) => ExprKind::Cast(sub(x), t.clone()),
        ExprKind::Check(x, t) => ExprKind::Check(sub(x), t.clone()),
        ExprKind::Call(n, args) => ExprKind::Call(n.clone(), args.iter().map(|a| substitute(a, map)).collect()),
        ExprKind::Index(a, b) => ExprKind::Index(sub(a), sub(b)),
        ExprKind::Field(a, f) => ExprKind::Field(sub(a), f.clone()),
        other => other.clone(),
    };
    Expr { kind, span: c.span }
}

/// Replaces `result` in a contract clause with the returned expression.
fn replace_result(c: &Expr, result: &Expr) -> Expr {
    substitute(c, &HashMap::from([("result", result)]))
}

/// Variables a contract clause mentions.
pub fn clause_names(e: &Expr) -> HashSet<String> {
    let mut out = HashSet::new();
    fn walk(e: &Expr, out: &mut HashSet<String>) {
        if let ExprKind::Var(n) = &e.kind {
            out.insert(n.clone());
        }
        for x in e.children() {
            walk(x, out);
        }
    }
    walk(e, &mut out);
    out
}

pub fn contains_call(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Call(..) | ExprKind::MethodCall(..) | ExprKind::CallValue(..) | ExprKind::Value(_))
        || e.children().into_iter().any(contains_call)
}

/// Like `contains_call`, without the builtins that only compute.
fn runs_code(e: &Expr, st: &State) -> bool {
    match &e.kind {
        ExprKind::Call(f, _) if st.builtin(f) => {}
        ExprKind::Call(..) | ExprKind::MethodCall(..) | ExprKind::CallValue(..) | ExprKind::Value(_) => return true,
        _ => {}
    }
    e.children().into_iter().any(|x| runs_code(x, st))
}


fn add_one(b: Bound) -> Option<Bound> {
    match b {
        Bound::Int(x) => x.checked_add(1).map(Bound::Int),
        Bound::NegInf => Some(Bound::Int(i64::MIN + 1)),
        Bound::PosInf => None,
    }
}

/// Not for a `u64` without an upper bound, see `is_large`.
fn sub_one(b: Bound) -> Option<Bound> {
    match b {
        Bound::Int(x) => x.checked_sub(1).map(Bound::Int),
        Bound::PosInf => Some(Bound::Int(i64::MAX - 1)),
        Bound::NegInf => None,
    }
}

fn refine_var(st: &mut State, e: &Expr, f: impl Fn(Interval) -> Interval) {
    if let Some(n) = name_of(e) {
        let refined = f(st.get(n));
        if refined != st.get(n) {
            st.set(n, refined);
        }
    }
}

fn name_of(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        _ => None,
    }
}

/// Variables evaluating `e` may write: borrowed `&mut`, `&mut` parameters
/// handed on, method receivers, and whatever a closure body writes.
fn collect_writes_expr(e: &Expr, mut_params: &HashSet<String>, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Borrow(x, true) => out.extend(crate::check::root_name(x).map(str::to_string)),
        ExprKind::Call(_, args) | ExprKind::CallValue(_, args) | ExprKind::MethodCall(_, _, args) => {
            if let ExprKind::MethodCall(base, _, _) = &e.kind {
                out.extend(crate::check::root_name(base).map(str::to_string));
            }
            for a in args {
                if let ExprKind::Var(n) = &a.kind {
                    if mut_params.contains(n) {
                        out.push(n.clone());
                    }
                }
            }
        }
        ExprKind::Closure(cl) => collect_writes_block(&cl.body, mut_params, out),
        ExprKind::Value(b) => collect_writes_block(b, mut_params, out),
        _ => {}
    }
    for x in e.children() {
        collect_writes_expr(x, mut_params, out);
    }
}

fn collect_writes_stmt(s: &Stmt, mut_params: &HashSet<String>, out: &mut Vec<String>) {
    let e = stmt_exprs(s);
    e.into_iter().for_each(|e| collect_writes_expr(e, mut_params, out));
    match &s.kind {
        StmtKind::If { then_block, else_block, .. } => {
            collect_writes_block(then_block, mut_params, out);
            else_block.iter().for_each(|b| collect_writes_block(b, mut_params, out));
        }
        StmtKind::While { body, .. } => collect_writes_block(body, mut_params, out),
        StmtKind::Match { arms, .. } => arms.iter().for_each(|a| collect_writes_block(&a.body, mut_params, out)),
        _ => {}
    }
}

fn collect_writes_block(b: &Block, mut_params: &HashSet<String>, out: &mut Vec<String>) {
    for_each_stmt(b, &mut |s| {
        if let StmtKind::Assign { target, .. } = &s.kind {
            out.extend(crate::check::root_name(target).map(str::to_string));
        }
        for e in stmt_exprs(s) {
            collect_writes_expr(e, mut_params, out);
        }
    });
}

/// Runs `f` on every statement of a block, nested ones included, also those
/// inside values.
pub fn for_each_stmt<'b>(b: &'b Block, f: &mut dyn FnMut(&'b Stmt)) {
    for s in &b.stmts {
        f(s);
        for e in stmt_exprs(s) {
            for v in e.values() {
                for_each_stmt(v, f);
            }
        }
        match &s.kind {
            StmtKind::If { then_block, else_block, .. } => {
                for_each_stmt(then_block, f);
                if let Some(eb) = else_block {
                    for_each_stmt(eb, f);
                }
            }
            StmtKind::While { body, .. } => for_each_stmt(body, f),
            StmtKind::Match { arms, .. } => {
                for a in arms {
                    for_each_stmt(&a.body, f);
                }
            }
            StmtKind::Block(inner) => for_each_stmt(inner, f),
            _ => {}
        }
    }
}

/// The expressions a statement evaluates itself (not those of nested blocks).
pub fn stmt_exprs(s: &Stmt) -> Vec<&Expr> {
    match &s.kind {
        StmtKind::Let { init: e, .. }
        | StmtKind::Expr(e)
        | StmtKind::Give(e)
        | StmtKind::Guard(e)
        | StmtKind::Return(Some(e))
        | StmtKind::If { cond: e, .. }
        | StmtKind::While { cond: e, .. }
        | StmtKind::Match { scrutinee: e, .. } => vec![e],
        StmtKind::Assign { target, value } => vec![target, value],
        _ => Vec::new(),
    }
}

/// Variables that may be written through a reference kept in another
/// variable. Nothing is assumed about them anywhere in the function.
fn collect_aliased_block(
    b: &Block,
    fns: &HashMap<String, &FnDecl>,
    locals: &LocalTypes,
    mut_params: &HashSet<String>,
    out: &mut HashSet<String>,
) {
    fn closures(e: &Expr, mut_params: &HashSet<String>, out: &mut HashSet<String>) {
        if let ExprKind::Closure(cl) = &e.kind {
            let mut w = Vec::new();
            collect_writes_block(&cl.body, mut_params, &mut w);
            out.extend(w);
        }
        for x in e.children() {
            closures(x, mut_params, out);
        }
    }
    for_each_stmt(b, &mut |s| {
        for e in stmt_exprs(s) {
            closures(e, mut_params, out);
        }
        match &s.kind {
            StmtKind::Let { name, init, .. } => {
                let ty = locals.lets.get(&(s as *const Stmt as usize));
                if matches!(ty, Some(Type::Ref(..))) {
                    out.insert(name.clone());
                }
                if !ty.is_some_and(holds_no_reference) {
                    kept_references(init, fns, mut_params, out);
                }
            }
            StmtKind::Assign { value, .. } => kept_references(value, fns, mut_params, out),
            StmtKind::Match { arms, .. } => {
                for a in arms {
                    for n in a.pattern.binding_names() {
                        let ty = locals.arms.get(&(a as *const MatchArm as usize, n.clone()));
                        if matches!(ty, Some(Type::Ref(..))) {
                            out.insert(n);
                        }
                    }
                }
            }
            _ => {}
        }
    });
}

/// A value of this type cannot carry a reference to an integer variable.
fn holds_no_reference(t: &Type) -> bool {
    t.is_numeric() || matches!(t, Type::Bool | Type::Str | Type::String | Type::Unit | Type::CStr | Type::Ptr)
}

/// Variables whose `&mut` reference may be part of the value of `e`.
fn kept_references(
    e: &Expr,
    fns: &HashMap<String, &FnDecl>,
    mut_params: &HashSet<String>,
    out: &mut HashSet<String>,
) {
    match &e.kind {
        ExprKind::Borrow(x, true) => out.extend(crate::check::root_name(x).map(str::to_string)),
        ExprKind::Var(n) => {
            if mut_params.contains(n) {
                out.insert(n.clone());
            }
        }
        ExprKind::Call(f, _) if fns.get(f.as_str()).is_some_and(|d| holds_no_reference(&d.ret)) => {}
        // These compute a new number or read one out of a place.
        ExprKind::Unary(..)
        | ExprKind::Binary(..)
        | ExprKind::Cast(..)
        | ExprKind::Check(..)
        | ExprKind::Index(..)
        | ExprKind::Field(..) => {}
        _ => {
            for x in e.children() {
                kept_references(x, fns, mut_params, out);
            }
        }
    }
}

fn type_of_expr(e: &Expr, st: &State) -> Option<Type> {
    match &e.kind {
        // A reference is transparent for indexing.
        ExprKind::Var(n) => match st.types.get(n) {
            Some(Type::Ref(inner, _)) => Some((**inner).clone()),
            Some(t) => Some(t.clone()),
            None => None,
        },
        ExprKind::Borrow(x, _) => type_of_expr(x, st),
        ExprKind::Index(base, _) => match type_of_expr(base, st)? {
            Type::Array(el, _) => Some(*el),
            _ => None,
        },
        _ => None,
    }
}

/// Integer variables every write in the loop moves the same way by a constant:
/// `(name, true)` when they only grow, `(name, false)` when they only shrink.
/// Overflow traps, so the old value stays a bound.
fn monotone_counters(cond: &Expr, body: &Block, mut_params: &HashSet<String>) -> Vec<(String, bool)> {
    let mut steps: HashMap<String, Option<bool>> = HashMap::new();
    let mut other = Vec::new();
    collect_writes_expr(cond, mut_params, &mut other);
    for_each_stmt(body, &mut |s| {
        if let StmtKind::Assign { target, value } = &s.kind {
            let step = match &target.kind {
                ExprKind::Var(n) => step_direction(n, value),
                _ => None,
            };
            if let Some(root) = crate::check::root_name(target) {
                steps.entry(root.to_string()).and_modify(|d| if *d != step { *d = None }).or_insert(step);
            }
        }
        for e in stmt_exprs(s) {
            collect_writes_expr(e, mut_params, &mut other);
        }
    });
    steps
        .into_iter()
        .filter(|(n, _)| !other.contains(n))
        .filter_map(|(n, d)| d.map(|up| (n, up)))
        .collect()
}

/// The `e` of `name + e`, `e + name` or `name - e`, and whether it is subtracted.
fn added_to<'e>(name: &str, value: &'e Expr) -> Option<(&'e Expr, bool)> {
    let is = |e: &Expr| matches!(&e.kind, ExprKind::Var(n) if n == name);
    match &value.kind {
        ExprKind::Check(x, _) => added_to(name, x),
        ExprKind::Binary(BinOp::Add, l, r) if is(l) => Some((r, false)),
        ExprKind::Binary(BinOp::Add, l, r) if is(r) => Some((l, false)),
        ExprKind::Binary(BinOp::Sub, l, r) if is(l) => Some((r, true)),
        _ => None,
    }
}

fn conjuncts<'e>(e: &'e Expr, out: &mut Vec<&'e Expr>) {
    match &e.kind {
        ExprKind::Binary(BinOp::And, l, r) => {
            conjuncts(l, out);
            conjuncts(r, out);
        }
        _ => out.push(e),
    }
}

/// The assignments to `name` in one round of a loop; `None` if an inner loop has
/// some, so that nobody knows how many there will be.
fn writes_of_a_round<'b>(body: &'b Block, name: &str) -> Option<Vec<&'b Stmt>> {
    let writes = |s: &Stmt| matches!(&s.kind, StmtKind::Assign { target, .. } if crate::check::root_name(target) == Some(name));
    let (mut all, mut inner) = (Vec::new(), false);
    for_each_stmt(body, &mut |s| {
        if writes(s) {
            all.push(s);
        }
        let mut within = |b: &'b Block| for_each_stmt(b, &mut |s| inner |= writes(s));
        if let StmtKind::While { cond, body, .. } = &s.kind {
            within(body);
            cond.values().into_iter().for_each(within);
        }
    });
    (!inner).then_some(all)
}

/// The `if`s and `match`es of a loop body that write `name`.
fn meetings(body: &Block, name: &str) -> Vec<usize> {
    let mut out = Vec::new();
    for_each_stmt(body, &mut |s| {
        if matches!(s.kind, StmtKind::If { .. } | StmtKind::Match { .. }) {
            let mut writes = Vec::new();
            collect_writes_stmt(s, &HashSet::new(), &mut writes);
            if writes.iter().any(|w| w == name) {
                out.push(s as *const Stmt as usize);
            }
        }
    });
    out
}

/// The most one round can add to (or take from) a counter of `monotone_counters`.
fn step_of_a_round(body: &Block, name: &str) -> Option<i128> {
    writes_of_a_round(body, name)?
        .into_iter()
        .map(|s| match &s.kind {
            StmtKind::Assign { value, .. } => match &added_to(name, value)?.0.kind {
                ExprKind::Int(k) => Some(i128::from(*k)),
                _ => None,
            },
            _ => None,
        })
        .sum()
}

/// For a loop that counts in `c` and adds up in `x`: `x` is at most what it was, plus
/// the most a round adds times the rounds so far; and the same from below. With each,
/// what one round makes of it.
fn running_sums(
    cond: &Expr,
    body: &Block,
    counters: &[(String, bool)],
    writes: &[String],
    st: &State,
    added: &HashMap<usize, Interval>,
) -> Vec<(Guess, i128)> {
    let mut out = Vec::new();
    let mut tested = Vec::new();
    let mut tests = Vec::new();
    conjuncts(cond, &mut tests);
    for t in tests {
        if let ExprKind::Binary(_, l, r) = &t.kind {
            tested.extend([l, r].into_iter().filter_map(|e| if let ExprKind::Var(n) = &e.kind { Some(n) } else { None }));
        }
    }
    let known = |b: Bound| if let Bound::Int(n) = b { Some(n as i128) } else { None };
    let names: BTreeSet<&String> = writes.iter().filter(|n| st.tracked(n)).collect();
    for (c, up) in counters.iter().filter(|(c, _)| tested.contains(&c) && st.tracked(c)) {
        let Some(step) = step_of_a_round(body, c).filter(|k| *k > 0) else { continue };
        let start = st.get(c);
        for x in names.iter().filter(|x| **x != c) {
            let Some(sums) = writes_of_a_round(body, x) else { continue };
            let by: Option<Vec<Interval>> = sums.iter().map(|s| added.get(&(*s as *const Stmt as usize)).copied()).collect();
            let Some(by) = by else { continue };
            // `sign` 1 is for the upper bound, -1 for the lower one.
            for sign in [1, -1] {
                let ends = by.iter().map(|i| known(if sign == 1 { i.hi } else { i.lo }).map(|n| (sign * n).max(0)));
                let (Some(most), Some(before)) = (ends.sum::<Option<i128>>(), known(if sign == 1 { st.get(x).hi } else { st.get(x).lo })) else { continue };
                // The rounds so far are at most (c - start) / step, or (start - c) / step.
                let along = if *up { 1 } else { -1 };
                let Some(first) = known(if *up { start.lo } else { start.hi }) else { continue };
                let mut terms = vec![(x.to_string(), sign * step)];
                if most != 0 {
                    terms.push((c.clone(), -along * most));
                }
                let constant = (|| (along * most).checked_mul(first)?.checked_sub(sign * step * before))();
                out.extend(constant.map(|constant| (Guess { terms, constant, nonzero: false }, step * most)));
            }
        }
    }
    out
}

/// Whether `name = value` is `name + k` (true) or `name - k` (false), `k >= 0`.
fn step_direction(name: &str, value: &Expr) -> Option<bool> {
    match &value.kind {
        ExprKind::Check(x, _) => step_direction(name, x),
        ExprKind::Binary(op @ (BinOp::Add | BinOp::Sub), l, r)
            if matches!(&l.kind, ExprKind::Var(n) if n == name) && matches!(r.kind, ExprKind::Int(k) if k >= 0) =>
        {
            Some(*op == BinOp::Add)
        }
        _ => None,
    }
}

/// `collect_declared_block` as a set.
pub fn declared_names(b: &Block) -> HashSet<String> {
    let mut out = HashSet::new();
    collect_declared_block(b, &mut out);
    out
}

/// Every name a block declares: `let`, pattern bindings, nested scopes.
fn collect_declared_block(b: &Block, out: &mut HashSet<String>) {
    for_each_stmt(b, &mut |s| match &s.kind {
        StmtKind::Let { name, .. } => {
            out.insert(name.clone());
        }
        StmtKind::Match { arms, .. } => {
            for a in arms {
                out.extend(a.pattern.binding_names());
            }
        }
        _ => {}
    });
}


// ---------------------------------------------------------------------------
// Small in-process linear arithmetic prover
//
// To prove a goal, the assumptions (intervals, `a <= b` facts) and the
// negation of the goal are checked for infeasibility over the rationals by
// Fourier-Motzkin elimination. Rational infeasibility implies integer
// infeasibility, so every proof it reports is sound; it simply says "unknown"
// when it cannot decide or the system grows too large.
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
struct Lin {
    constant: i128,
    coeffs: std::collections::BTreeMap<String, i128>,
}

impl Lin {
    fn constant(n: i128) -> Lin {
        Lin { constant: n, coeffs: Default::default() }
    }

    fn var(name: &str) -> Lin {
        let mut coeffs = std::collections::BTreeMap::new();
        coeffs.insert(name.to_string(), 1i128);
        Lin { constant: 0, coeffs }
    }

    fn add(&self, other: &Lin) -> Lin {
        let mut coeffs = self.coeffs.clone();
        for (k, v) in &other.coeffs {
            let e = coeffs.entry(k.clone()).or_insert(0);
            *e += v;
        }
        coeffs.retain(|_, v| *v != 0);
        Lin { constant: self.constant + other.constant, coeffs }
    }

    fn neg(&self) -> Lin {
        Lin {
            constant: -self.constant,
            coeffs: self.coeffs.iter().map(|(k, v)| (k.clone(), -v)).collect(),
        }
    }

    fn scale(&self, k: i128) -> Option<Lin> {
        let mut coeffs = std::collections::BTreeMap::new();
        for (key, v) in &self.coeffs {
            let nv = v.checked_mul(k)?;
            if nv != 0 {
                coeffs.insert(key.clone(), nv);
            }
        }
        let constant = self.constant.checked_mul(k)?;
        Some(Lin { constant, coeffs })
    }

    fn is_constant(&self) -> bool {
        self.coeffs.is_empty()
    }

    fn magnitude_ok(&self, limit: i128) -> bool {
        let limit = limit as u128;
        self.constant.unsigned_abs() <= limit && self.coeffs.values().all(|v| v.unsigned_abs() <= limit)
    }
}

fn lin_from_expr(e: &Expr, st: &State) -> Option<Lin> {
    match &e.kind {
        ExprKind::Int(n) => Some(Lin::constant((*n).into())),
        ExprKind::Big(n) => Some(Lin::constant((*n).into())),
        ExprKind::Var(v) if st.tracked(v) => Some(Lin::var(v)),
        ExprKind::Unary(UnOp::Neg, inner) => Some(lin_from_expr(inner, st)?.neg()),
        ExprKind::Binary(BinOp::Add, l, r) => Some(lin_from_expr(l, st)?.add(&lin_from_expr(r, st)?)),
        ExprKind::Binary(BinOp::Sub, l, r) => Some(lin_from_expr(l, st)?.add(&lin_from_expr(r, st)?.neg())),
        ExprKind::Binary(BinOp::Mul, l, r) => {
            let a = lin_from_expr(l, st)?;
            let b = lin_from_expr(r, st)?;
            if b.is_constant() {
                a.scale(b.constant)
            } else if a.is_constant() {
                b.scale(a.constant)
            } else {
                None
            }
        }
        ExprKind::Borrow(inner, _) | ExprKind::Check(inner, _) => lin_from_expr(inner, st),
        ExprKind::Cast(inner, ty) if cast_keeps_value(inner, ty, st) => lin_from_expr(inner, st),
        _ => length_name(e, st).map(|n| Lin::var(&n)),
    }
}

/// The cast changes nothing: every value `inner` can have fits in `ty`.
fn cast_keeps_value(inner: &Expr, ty: &Type, st: &State) -> bool {
    ty.is_integer()
        && (Analyzer { use_linear: false, use_smt: false })
            .eval(inner, st)
            .is_some_and(|iv| fits(iv, inner, ty, st))
}

/// Whether every value in `iv`, which is what `e` can be, is one of the integer type `ty`.
fn fits(iv: Interval, e: &Expr, ty: &Type, st: &State) -> bool {
    Interval::subset(iv, Interval::of_type(ty)) && (iv.hi != Bound::PosInf || *ty == Type::U64 || !is_large(e, st))
}

/// Whether `e` may be past `i64::MAX`, as only a `u64` can be. An interval without an upper
/// bound ends at `i64::MAX` for everything else.
fn is_large(e: &Expr, st: &State) -> bool {
    match &e.kind {
        ExprKind::Int(_) => false,
        ExprKind::Var(_) | ExprKind::Index(..) => type_of_expr(e, st).is_none_or(|t| t == Type::U64),
        ExprKind::Borrow(x, _) | ExprKind::Unary(_, x) => is_large(x, st),
        ExprKind::Binary(_, l, r) => is_large(l, st) || is_large(r, st),
        ExprKind::Cast(_, ty) | ExprKind::Check(_, ty) => *ty == Type::U64,
        ExprKind::Call(name, args) if st.builtin(name) => match name.as_str() {
            "len" | "str_len" | "buffer_len" | "str_byte" => false,
            "abs" | "min" | "max" => args.iter().any(|a| is_large(a, st)),
            "buffer_get" => match type_of_expr(&args[0], st) {
                Some(Type::App(_, el)) => el.contains(&Type::U64),
                _ => true,
            },
            _ => true,
        },
        _ => true,
    }
}

/// Linear inequalities (`Lin <= 0`) that hold in this state.
fn linear_assumptions(st: &State) -> Vec<Lin> {
    let mut out = Vec::new();
    // Huge bounds (from interval refinement near i64::MIN/MAX) are skipped:
    // they are useless for proofs and only risk coefficient overflow.
    const MAX_ASSUMPTION: i64 = 1 << 40;
    for (name, iv) in &st.vars {
        if let Bound::Int(lo) = iv.lo {
            if (-MAX_ASSUMPTION..=MAX_ASSUMPTION).contains(&lo) {
                // name >= lo  <=>  lo - name <= 0
                let mut coeffs = std::collections::BTreeMap::new();
                coeffs.insert(name.clone(), -1i128);
                out.push(Lin { constant: lo as i128, coeffs });
            }
        }
        if let Bound::Int(hi) = iv.hi {
            if (-MAX_ASSUMPTION..=MAX_ASSUMPTION).contains(&hi) {
                // name <= hi  <=>  name - hi <= 0
                let mut coeffs = std::collections::BTreeMap::new();
                coeffs.insert(name.clone(), 1i128);
                out.push(Lin { constant: -(hi as i128), coeffs });
            }
        }
    }
    for (a, b) in &st.le_facts {
        if a == b {
            continue;
        }
        let mut coeffs = std::collections::BTreeMap::new();
        coeffs.insert(a.clone(), 1i128);
        coeffs.insert(b.clone(), -1i128);
        out.push(Lin { constant: 0, coeffs });
    }
    // a < b over the integers is a - b + 1 <= 0
    for (a, b) in &st.lt_facts {
        let mut coeffs = std::collections::BTreeMap::new();
        coeffs.insert(a.clone(), 1i128);
        coeffs.insert(b.clone(), -1i128);
        out.push(Lin { constant: 1, coeffs });
    }
    for c in &st.linear_facts {
        out.push(c.clone());
    }
    out
}

/// Fourier-Motzkin elimination: is `constraints` (each `Lin <= 0`) infeasible?
/// Returns true only when it is provably infeasible.
fn linear_infeasible(constraints: &[Lin]) -> bool {
    // i64 range constants (e.g. overflow bounds) must fit, while i128 checked
    // arithmetic still guards every combination below.
const LIMIT: i128 = 1 << 63;
    let mut vars: std::collections::BTreeMap<String, usize> = Default::default();
    let mut rows: Vec<(std::collections::BTreeMap<usize, i128>, i128)> = Vec::new();
    for c in constraints {
        if !c.magnitude_ok(LIMIT) {
            return false;
        }
        let mut row = std::collections::BTreeMap::new();
        for (name, coeff) in &c.coeffs {
            let idx = match vars.get(name) {
                Some(i) => *i,
                None => {
                    let i = vars.len();
                    vars.insert(name.clone(), i);
                    i
                }
            };
            row.insert(idx, *coeff);
        }
        if row.is_empty() {
            if c.constant > 0 {
                return true;
            }
            continue;
        }
        rows.push((row, c.constant));
    }
    let nvars = vars.len();
    if rows.len() > 120 || nvars > 24 {
        return false;
    }
    for v in 0..nvars {
        let mut pos: Vec<(std::collections::BTreeMap<usize, i128>, i128)> = Vec::new();
        let mut neg: Vec<(std::collections::BTreeMap<usize, i128>, i128)> = Vec::new();
        let mut next: Vec<(std::collections::BTreeMap<usize, i128>, i128)> = Vec::new();
        for row in rows {
            match row.0.get(&v).copied() {
                Some(c) if c > 0 => pos.push(row),
                Some(c) if c < 0 => neg.push(row),
                _ => next.push(row),
            }
        }
        for p in &pos {
            for n in &neg {
                let pc = p.0[&v];
                let nc = n.0[&v];
                let mp = -nc;
                let mn = pc;
                let mut coeffs = std::collections::BTreeMap::new();
                for (k, c) in &p.0 {
                    if *k != v {
                        let val = match c.checked_mul(mp) {
                            Some(x) => x,
                            None => return false,
                        };
                        let slot = coeffs.entry(*k).or_insert(0i128);
                        *slot = match slot.checked_add(val) {
                            Some(x) => x,
                            None => return false,
                        };
                    }
                }
                for (k, c) in &n.0 {
                    if *k != v {
                        let val = match c.checked_mul(mn) {
                            Some(x) => x,
                            None => return false,
                        };
                        let slot = coeffs.entry(*k).or_insert(0i128);
                        *slot = match slot.checked_add(val) {
                            Some(x) => x,
                            None => return false,
                        };
                    }
                }
                let constant = match p
                    .1
                    .checked_mul(mp)
                    .and_then(|a| n.1.checked_mul(mn).and_then(|b| a.checked_add(b)))
                {
                    Some(x) => x,
                    None => return false,
                };
                if coeffs.values().any(|c| c.unsigned_abs() > LIMIT as u128)
                    || constant.unsigned_abs() > LIMIT as u128
                {
                    return false;
                }
                coeffs.retain(|_, c| *c != 0);
                if coeffs.is_empty() {
                    if constant > 0 {
                        return true;
                    }
                } else {
                    next.push((coeffs, constant));
                }
            }
        }
        if next.len() > 400 {
            return false;
        }
        rows = next;
    }
    rows.iter().any(|(coeffs, constant)| coeffs.is_empty() && *constant > 0)
}

fn is_cmp(op: BinOp) -> bool {
    matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge)
}

fn negate_cmp(op: BinOp) -> BinOp {
    match op {
        BinOp::Eq => BinOp::Ne,
        BinOp::Ne => BinOp::Eq,
        BinOp::Lt => BinOp::Ge,
        BinOp::Le => BinOp::Gt,
        BinOp::Gt => BinOp::Le,
        _ => BinOp::Lt,
    }
}

fn linear_proves_cmp(st: &State, op: BinOp, l: &Expr, r: &Expr) -> bool {
    let (ll, rr) = match (lin_from_expr(l, st), lin_from_expr(r, st)) {
        (Some(a), Some(b)) => (a, b),
        _ => return false,
    };
    let diff = ll.add(&rr.neg()); // l - r
    let base = linear_assumptions(st);
    let check = |extra: Vec<Lin>| -> bool {
        let mut all = base.clone();
        all.extend(extra);
        linear_infeasible(&all)
    };
    match op {
        // l <= r  <=>  diff <= 0; its negation is diff >= 1.
        BinOp::Le => check(vec![diff.neg().add(&Lin::constant(1))]),
        // l < r  <=>  diff <= -1; its negation is diff >= 0.
        BinOp::Lt => check(vec![diff.neg()]),
        // l >= r  <=>  -diff <= 0; its negation is -diff >= 1.
        BinOp::Ge => check(vec![diff.add(&Lin::constant(1))]),
        // l > r  <=>  -diff <= -1; its negation is -diff >= 0.
        BinOp::Gt => check(vec![diff]),
        // l == r: both directions.
        BinOp::Eq => check(vec![diff.neg().add(&Lin::constant(1))]) && check(vec![diff.add(&Lin::constant(1))]),
        // l != r: refute l == r.
        BinOp::Ne => {
            let mut extra = base.clone();
            extra.push(diff.clone());
            extra.push(diff.neg());
            linear_infeasible(&extra)
        }
        _ => false,
    }
}

/// True only when the state's assumptions imply `e`, by linear arithmetic.
fn linear_proves(st: &State, e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Bool(true) => true,
        ExprKind::Bool(false) => false,
        ExprKind::Unary(UnOp::Not, inner) => match &inner.kind {
            ExprKind::Binary(op, l, r) if is_cmp(*op) => linear_proves_cmp(st, negate_cmp(*op), l, r),
            _ => false,
        },
        ExprKind::Binary(BinOp::And, l, r) => linear_proves(st, l) && linear_proves(st, r),
        ExprKind::Binary(BinOp::Or, l, r) => linear_proves(st, l) || linear_proves(st, r),
        ExprKind::Binary(op, l, r) if is_cmp(*op) => linear_proves_cmp(st, *op, l, r),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }

        fn range(&mut self, lo: i64, hi: i64) -> i64 {
            // inclusive lo, exclusive hi
            lo + (self.next() % ((hi - lo) as u64)) as i64
        }
    }

    fn contains(i: Interval, v: i64) -> bool {
        let lo_ok = match i.lo {
            Bound::NegInf => true,
            Bound::Int(x) => v >= x,
            Bound::PosInf => false,
        };
        let hi_ok = match i.hi {
            Bound::PosInf => true,
            Bound::Int(x) => v <= x,
            Bound::NegInf => false,
        };
        lo_ok && hi_ok
    }

    #[test]
    fn interval_ops_are_sound() {
        let mut rng = Rng(0x1234_5678_9abc_def0);
        for _ in 0..20000 {
            let a1 = rng.range(-500, 500);
            let a2 = rng.range(-500, 500);
            let b1 = rng.range(-500, 500);
            let b2 = rng.range(-500, 500);
            let a = Interval { lo: Bound::Int(a1.min(a2)), hi: Bound::Int(a1.max(a2)) };
            let b = Interval { lo: Bound::Int(b1.min(b2)), hi: Bound::Int(b1.max(b2)) };
            let x = rng.range(a1.min(a2), a1.max(a2) + 1);
            let y = rng.range(b1.min(b2), b1.max(b2) + 1);

            let sum = Interval::add(a, b);
            assert!(contains(sum, x + y), "add {:?} + {:?} = {:?} misses {} + {}", a, b, sum, x, y);
            let diff = Interval::sub(a, b);
            assert!(contains(diff, x - y), "sub {:?} - {:?} = {:?} misses {} - {}", a, b, diff, x, y);
            let prod = Interval::mul(a, b);
            assert!(contains(prod, x * y), "mul {:?} * {:?} = {:?} misses {} * {}", a, b, prod, x, y);
            let ab = a.abs();
            assert!(contains(ab, x.abs()), "abs {:?} = {:?} misses |{}|", a, ab, x);

            let sy = Interval::singleton(y.into());
            if y != 0 {
                let q = Interval::div(a, sy);
                assert!(contains(q, x / y), "div {:?} / {} = {:?} misses {} / {}", a, y, q, x, y);
                let r = Interval::rem(a, sy);
                assert!(contains(r, x % y), "rem {:?} % {} = {:?} misses {} % {}", a, y, r, x, y);
            }

            let lt = Interval::lt(a, b);
            if x < y {
                assert!(lt != Truth::False, "lt {:?} {:?} wrongly false for {} < {}", a, b, x, y);
            }
            if x >= y {
                assert!(lt != Truth::True, "lt {:?} {:?} wrongly true for {} >= {}", a, b, x, y);
            }
            let le = Interval::le(a, b);
            if x <= y {
                assert!(le != Truth::False, "le {:?} {:?} wrongly false for {} <= {}", a, b, x, y);
            }
            if x > y {
                assert!(le != Truth::True, "le {:?} {:?} wrongly true for {} > {}", a, b, x, y);
            }
            let eq = Interval::eq(a, b);
            if x == y {
                assert!(eq != Truth::False, "eq {:?} {:?} wrongly false for {} == {}", a, b, x, y);
            }
            if x != y {
                assert!(eq != Truth::True, "eq {:?} {:?} wrongly true for {} != {}", a, b, x, y);
            }
        }
    }

    #[test]
    fn unbounded_interval_ops_are_sound() {
        // Corner cases that interval code often gets wrong.
        let nonneg = Interval { lo: Bound::Int(0), hi: Bound::PosInf };
        let nonpos = Interval { lo: Bound::NegInf, hi: Bound::Int(0) };
        let pos = Interval {
            lo: Bound::Int(2),
            hi: Bound::PosInf,
        };
        let neg = Interval {
            lo: Bound::NegInf,
            hi: Bound::Int(-2),
        };
        // Non-negative * non-negative is non-negative and unbounded above.
        assert_eq!(Interval::mul(nonneg, nonneg), nonneg);
        // Non-positive * non-positive is non-negative.
        let r = Interval::mul(nonpos, nonpos);
        assert!(contains(r, 0) && contains(r, 4) && r.lo != Bound::NegInf);
        // Unbounded positives can be arbitrarily large.
        assert!(contains(Interval::mul(pos, pos), 1_000_000_000));
        assert!(contains(Interval::mul(neg, neg), 1_000_000_000));
        // Mixed signs are non-positive.
        let mixed = Interval::mul(nonneg, nonpos);
        assert!(contains(mixed, -1_000_000_000) && matches!(mixed.hi, Bound::Int(x) if x == 0));
        // Scaling by a constant keeps infinities.
        assert_eq!(nonneg.scale(3), nonneg);
        assert_eq!(nonneg.scale(-3), nonpos);
        // Random concrete checks with infinite bounds.
        let mut rng = Rng(0xdead_beef_1234_5678);
        for _ in 0..5000 {
            let a_lo = rng.range(-100, 100);
            let a_hi = a_lo + rng.range(0, 100);
            let b_lo = rng.range(-100, 100);
            let b_hi = b_lo + rng.range(0, 100);
            let a = Interval { lo: Bound::Int(a_lo), hi: Bound::Int(a_hi) };
            let b = Interval { lo: Bound::Int(b_lo), hi: Bound::Int(b_hi) };
            let x = rng.range(a_lo, a_hi + 1);
            let y = rng.range(b_lo, b_hi + 1);
            assert!(contains(Interval::mul(a, b), x * y), "mul {:?} * {:?} misses {} * {}", a, b, x, y);
            // With one bound infinite, the product of concrete values must still be contained.
            let a_inf = Interval { lo: Bound::NegInf, hi: Bound::Int(a_hi) };
            assert!(contains(Interval::mul(a_inf, b), x * y), "mul {:?} * {:?} misses {} * {}", a_inf, b, x, y);
            let b_inf = Interval { lo: Bound::Int(b_lo), hi: Bound::PosInf };
            assert!(contains(Interval::mul(a, b_inf), x * y), "mul {:?} * {:?} misses {} * {}", a, b_inf, x, y);
        }
    }

    #[test]
    fn linear_prover_is_sound() {
        // When a small concrete assignment satisfies every constraint, the
        // prover must never claim the system is infeasible.
let mut rng = Rng(0xabcdef123456789);
        for _ in 0..3000 {
            let nvars = 2 + (rng.next() % 2) as usize;
            let ncons = 1 + (rng.next() % 4) as usize;
            let mut constraints: Vec<Lin> = Vec::new();
            for _ in 0..ncons {
                let mut coeffs = std::collections::BTreeMap::new();
                for v in 0..nvars {
                    let c = rng.range(-3, 4) as i128;
                    if c != 0 {
                        coeffs.insert(format!("x{}", v), c);
                    }
                }
                if coeffs.is_empty() {
                    continue;
                }
                let k = rng.range(-5, 6) as i128;
                constraints.push(Lin { constant: k, coeffs });
            }
            if constraints.is_empty() {
                continue;
            }
            let sat = |vals: &[i128]| -> bool {
                constraints.iter().all(|c| {
                    let mut v = c.constant;
                    for (name, coef) in &c.coeffs {
                        let idx: usize = name[1..].parse().unwrap();
                        v += coef * vals[idx];
                    }
                    v <= 0
                })
            };
            let mut witness = false;
            'search: for a in -6..=6i128 {
                for b in -6..=6i128 {
                    let vals = [a, b, 0];
                    if sat(&vals) {
                        witness = true;
                        break 'search;
                    }
                    if nvars > 2 {
                        for c in -6..=6i128 {
                            let vals = [a, b, c];
                            if sat(&vals) {
                                witness = true;
                                break 'search;
                            }
                        }
                    }
                }
            }
            if witness {
                assert!(
                    !linear_infeasible(&constraints),
                    "linear prover claimed infeasible though a solution exists: {:?}",
                    constraints
                );
            }
        }
    }

    #[test]
    fn linear_prover_finds_contradictions() {
        // x - y + 1 <= 0 (x < y) and y - x <= 0 (y <= x) cannot both hold.
let mut coeffs1 = std::collections::BTreeMap::new();
        coeffs1.insert("x".to_string(), 1i128);
        coeffs1.insert("y".to_string(), -1i128);
        let mut coeffs2 = std::collections::BTreeMap::new();
        coeffs2.insert("y".to_string(), 1i128);
        coeffs2.insert("x".to_string(), -1i128);
        let constraints = vec![
            Lin { constant: 1, coeffs: coeffs1 },
            Lin { constant: 0, coeffs: coeffs2.clone() },
        ];
        assert!(linear_infeasible(&constraints));
        // With a looser first constraint (x <= y) it is satisfiable.
let mut coeffs3 = std::collections::BTreeMap::new();
        coeffs3.insert("x".to_string(), 1i128);
        coeffs3.insert("y".to_string(), -1i128);
        let constraints2 = vec![
            Lin { constant: 0, coeffs: coeffs3 },
            Lin { constant: 0, coeffs: coeffs2 },
        ];
        assert!(!linear_infeasible(&constraints2));
    }

    #[test]
    fn unbounded_intervals_are_sound() {
        let top = TOP;
        // Dividing an unbounded interval by a negative constant stays top.
        assert_eq!(Interval::div(top, Interval::singleton(-2)), TOP);
        assert_eq!(Interval::div(top, Interval::singleton(2)), TOP);
        // abs of top is non-negative, unbounded above.
        let ab = top.abs();
        assert_eq!(ab.lo, Bound::Int(0));
        assert_eq!(ab.hi, Bound::PosInf);
        // Half-infinite division flips signs correctly.
        let nonneg = Interval { lo: Bound::Int(0), hi: Bound::PosInf };
        let q = Interval::div(nonneg, Interval::singleton(-1));
        assert_eq!(q, Interval { lo: Bound::NegInf, hi: Bound::Int(0) });
    }
}


// ---------------------------------------------------------------------------
// Optional SMT fallback (QF_LIA + NIA via SMT-LIB2)
//
// Enabled when SAANRU_SMT names a solver executable, or when `z3` (or `cvc5`)
// is found on PATH.
// The goal is negated and the assumptions are asserted; `unsat`
// means the goal holds.
// The solver is only consulted when the interval analysis and
// the linear prover are inconclusive, and only for contracts, invariants,
// asserts and call preconditions. Each question has a few seconds: about products
// some have no end.
// ---------------------------------------------------------------------------

fn find_in_path(name: &str) -> Option<String> {
    let paths = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&paths) {
        let cand = dir.join(name);
        if cand.is_file() {
            return Some(cand.to_string_lossy().to_string());
        }
    }
    None
}

/// A solver, with the size of its file and when that was written: another one can come to its place.
#[derive(Clone, PartialEq)]
struct Executable {
    path: String,
    args: &'static [&'static str],
    stamp: Option<(u64, std::time::SystemTime)>,
}

#[derive(Default)]
struct Solver {
    asked: bool,
    command: OnceCell<Option<Executable>>,
    answers: HashMap<String, bool>,
}

static SOLVER: LazyLock<Mutex<Solver>> = LazyLock::new(Mutex::default);

/// What is known about the solver, for all threads. It is not held while one waits for an answer.
fn solver() -> MutexGuard<'static, Solver> {
    SOLVER.lock().unwrap_or_else(|e| e.into_inner())
}

/// Editors and watchers check many times in one process, and meanwhile a solver can come, go or
/// change. As long as it is the same its answers stay, also that it has none: to find that out
/// takes seconds, which nobody wants to wait for after each key.
pub fn reset_solver() {
    let mut s = solver();
    s.asked = false;
    let Some(before) = s.command.take() else { return };
    // Nobody knows whether it is the same without a file to look at.
    if s.command() != before.as_ref() || before.is_some_and(|b| b.stamp.is_none()) {
        s.answers.clear();
    }
}

impl Solver {
    fn command(&self) -> Option<&Executable> {
        self.command.get_or_init(|| {
            if let Ok(path) = std::env::var("SAANRU_SMT") {
                let path = path.trim().to_string();
                if !path.is_empty() {
                    return Some(Executable::new(path));
                }
            }
            ["z3", "cvc5"].iter().find_map(|name| find_in_path(name)).map(Executable::new)
        }).as_ref()
    }
}

impl Executable {
    fn new(path: String) -> Executable {
        let args: &[&str] = if path.to_ascii_lowercase().contains("cvc5") { &["--lang=smt2", "--tlimit=3000"] } else { &["-in", "-smt2", "-T:3"] };
        // A name without a folder is looked up as the system does it, so that its file is known.
        let path = if std::path::Path::new(&path).components().count() > 1 { path } else { find_in_path(&path).unwrap_or(path) };
        let stamp = std::fs::metadata(&path).and_then(|m| Ok((m.len(), m.modified()?))).ok();
        Executable { path, args, stamp }
    }
}

/// Whether an answer may come from an external solver, which gives no evidence.
pub fn has_solver() -> bool {
    !cfg!(target_os = "wasi") && solver().command().is_some()
}

fn smt_term(e: &Expr, st: &State, vars: &mut BTreeSet<String>) -> Option<String> {
    match &e.kind {
        ExprKind::Int(n) => Some(if *n < 0 {
            format!("(- {})", -i128::from(*n))
        } else {
            n.to_string()
        }),
        ExprKind::Big(n) => Some(n.to_string()),
        ExprKind::Bool(b) => Some(if *b { "true".to_string() } else { "false".to_string() }),
        ExprKind::Var(v) if st.tracked(v) => {
            vars.insert(v.clone());
            Some(format!("|{}|", v))
        }
        ExprKind::Unary(UnOp::Neg, x) => Some(format!("(- {})", smt_term(x, st, vars)?)),
        ExprKind::Unary(UnOp::Not, x) => Some(format!("(not {})", smt_term(x, st, vars)?)),
        ExprKind::Binary(op, l, r) => {
            let a = smt_term(l, st, vars)?;
            let b = smt_term(r, st, vars)?;
            match op {
                BinOp::Add => Some(format!("(+ {} {})", a, b)),
                BinOp::Sub => Some(format!("(- {} {})", a, b)),
                BinOp::Mul => Some(format!("(* {} {})", a, b)),
                BinOp::Eq => Some(format!("(= {} {})", a, b)),
                BinOp::Ne => Some(format!("(not (= {} {}))", a, b)),
                BinOp::Lt => Some(format!("(< {} {})", a, b)),
                BinOp::Le => Some(format!("(<= {} {})", a, b)),
                BinOp::Gt => Some(format!("(> {} {})", a, b)),
                BinOp::Ge => Some(format!("(>= {} {})", a, b)),
                BinOp::And => Some(format!("(and {} {})", a, b)),
                BinOp::Or => Some(format!("(or {} {})", a, b)),
                // Integer div/rem semantics differ between C/Rust and SMT-LIB.
                BinOp::Div | BinOp::Rem => None,
                _ => None,
            }
        }
        ExprKind::Borrow(inner, _) | ExprKind::Check(inner, _) => smt_term(inner, st, vars),
        ExprKind::Cast(inner, ty) if cast_keeps_value(inner, ty, st) => smt_term(inner, st, vars),
        ExprKind::Call(name, args) if name == "abs" && args.len() == 1 && st.builtin(name) => {
            let x = smt_term(&args[0], st, vars)?;
            Some(format!("(ite (>= {x} 0) {x} (- {x}))", x = x))
        }
        ExprKind::Call(name, args) if (name == "min" || name == "max") && args.len() == 2 && st.builtin(name) => {
            let a = smt_term(&args[0], st, vars)?;
            let b = smt_term(&args[1], st, vars)?;
            let cmp = if name == "min" { "<=" } else { ">=" };
            Some(format!("(ite ({} {} {}) {} {})", cmp, a, b, a, b))
        }
        _ => None,
    }
}

/// SMT-LIB2 term for a linear form.
fn lin_to_smt(l: &Lin) -> String {
    let mut parts: Vec<String> = Vec::new();
    if l.constant != 0 {
        parts.push(if l.constant < 0 {
            format!("(- {})", -l.constant)
        } else {
            l.constant.to_string()
        });
    }
    for (v, c) in &l.coeffs {
        if *c == 1 {
            parts.push(format!("|{}|", v));
        } else if *c == -1 {
            parts.push(format!("(- |{}|)", v));
        } else if *c < 0 {
            parts.push(format!("(* (- {}) |{}|)", -c, v));
        } else {
            parts.push(format!("(* {} |{}|)", c, v));
        }
    }
    match parts.len() {
        0 => "0".to_string(),
        1 => parts.pop().unwrap(),
        _ => format!("(+ {})", parts.join(" ")),
    }
}

fn smt_script(st: &State, goal: &Expr) -> Option<String> {
    let mut goal_vars: BTreeSet<String> = BTreeSet::new();
    let goal_term = smt_term(goal, st, &mut goal_vars)?;
    let mut vars = goal_vars.clone();
    // Pull in variables connected to the goal by relational facts.
    loop {
        let mut changed = false;
        for (a, b) in st.le_facts.iter().chain(st.lt_facts.iter()) {
            if vars.contains(a) || vars.contains(b) {
                if vars.insert(a.clone()) {
                    changed = true;
                }
                if vars.insert(b.clone()) {
                    changed = true;
                }
            }
        }
        if !changed {
            break;
        }
    }
    for c in &st.linear_facts {
        for v in c.coeffs.keys() {
            vars.insert(v.clone());
        }
    }
    let mut script = String::from("(set-logic ALL)\n");
    for v in &vars {
        script.push_str(&format!("(declare-const |{}| Int)\n", v));
    }
    for c in &st.linear_facts {
        script.push_str(&format!("(assert (<= {} 0))\n", lin_to_smt(c)));
    }
    for v in &vars {
        if let Some(iv) = st.vars.get(v) {
            if let Bound::Int(lo) = iv.lo {
                script.push_str(&format!("(assert (>= |{}| {}))\n", v, lo as i128));
            }
            if let Bound::Int(hi) = iv.hi {
                script.push_str(&format!("(assert (<= |{}| {}))\n", v, hi as i128));
            }
        }
        if st.notzero.contains(v) {
            script.push_str(&format!("(assert (not (= |{}| 0)))\n", v));
        }
    }
    for (a, b) in &st.le_facts {
        if vars.contains(a) && vars.contains(b) {
            script.push_str(&format!("(assert (<= |{}| |{}|))\n", a, b));
        }
    }
    for (a, b) in &st.lt_facts {
        if vars.contains(a) && vars.contains(b) {
            script.push_str(&format!("(assert (< |{}| |{}|))\n", a, b));
        }
    }
    script.push_str(&format!("(assert (not {}))\n(check-sat)\n", goal_term));
    Some(script)
}

pub fn used_solver() -> bool { solver().asked }

fn run_solver(script: &str) -> Option<bool> {
    let known = {
        let mut s = solver();
        s.asked = true;
        s.answers.get(script).copied()
    };
    if known.is_some() {
        return known;
    }
    let Executable { path, args, .. } = solver().command().cloned()?;
    let mut child = Command::new(&path)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    {
        let stdin = child.stdin.as_mut()?;
        stdin.write_all(script.as_bytes()).ok()?;
    }
    let output = child.wait_with_output().ok()?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    // Anything but these two, such as `timeout`, is no proof either.
    let answer = stdout.lines().map(str::trim).find(|l| matches!(*l, "sat" | "unsat"));
    let proved = answer == Some("unsat");
    solver().answers.insert(script.to_string(), proved);
    Some(proved)
}

fn smt_proves(st: &State, e: &Expr) -> bool {
    if !has_solver() {
        return false;
    }
    match smt_script(st, e) {
        Some(script) => run_solver(&script) == Some(true),
        None => false,
    }
}
