//! Interval abstract interpretation used to prove contracts statically.
//!
//! Sound but deliberately simple: intervals over `i64`, three-valued
//! comparisons, path refinement from `if` conditions, direct relational facts
//! (`a <= b` between variables), and widening to "any value" at loop heads and
//! joins it cannot merge. It proves what it can and says nothing otherwise - a
//! `runtime-checked` verdict is always safe.

use crate::ast::*;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Bound {
    NegInf,
    Int(i64),
    PosInf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Interval {
    lo: Bound,
    hi: Bound,
}

const TOP: Interval = Interval { lo: Bound::NegInf, hi: Bound::PosInf };

impl Interval {
    fn singleton(n: i64) -> Self {
        Interval { lo: Bound::Int(n), hi: Bound::Int(n) }
    }

    fn is_top(self) -> bool {
        self == TOP
    }

    /// Both bounds are finite integers (the value range cannot overflow).
    fn is_finite(self) -> bool {
        matches!((self.lo, self.hi), (Bound::Int(_), Bound::Int(_)))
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
                    let p = Interval::singleton(v);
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

    fn rem(a: Interval, b: Interval) -> Interval {
        let d = match (b.lo, b.hi) {
            (Bound::Int(x), Bound::Int(y)) if x == y && x != 0 => x,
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
    /// Known types, used for array lengths and bounds proofs.
    types: HashMap<String, Type>,
}

impl State {
    fn get(&self, name: &str) -> Interval {
        self.vars.get(name).copied().unwrap_or(TOP)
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
            self.le_facts.retain(|(a, b)| a != name && b != name);
            self.lt_facts.retain(|(a, b)| a != name && b != name);
            self.linear_facts.retain(|c| !c.coeffs.contains_key(name));
        }
    }

    /// Assignment (`let` or `x = e`): the old value and every fact about it
    /// are gone.
    fn assign(&mut self, name: &str, i: Interval) {
        self.le_facts.retain(|(a, b)| a != name && b != name);
        self.lt_facts.retain(|(a, b)| a != name && b != name);
        self.linear_facts.retain(|c| !c.coeffs.contains_key(name));
        self.notzero.remove(name);
        if i.is_top() {
            self.vars.remove(name);
        } else {
            self.vars.insert(name.to_string(), i);
        }
    }

    fn is_notzero(&self, name: &str) -> bool {
        self.notzero.contains(name) || self.get(name).excludes_zero()
    }

    fn fact_le(&self, a: &str, b: &str) -> bool {
        a == b || self.le_facts.contains(&(a.to_string(), b.to_string()))
    }

    fn fact_lt(&self, a: &str, b: &str) -> bool {
        self.lt_facts.contains(&(a.to_string(), b.to_string()))
    }

    fn merge(a: &State, b: &State) -> State {
        let mut out = State::default();
        let mut names: HashSet<&String> = a.vars.keys().collect();
        names.extend(b.vars.keys());
        for n in names {
            let joined = Interval::join(a.get(n), b.get(n));
            if !joined.is_top() {
                out.vars.insert(n.clone(), joined);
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

struct ReturnPoint {
    state: State,
    expr: Option<Expr>,
}

struct Ctx<'a> {
    returns: Vec<ReturnPoint>,
    /// Pointer identity of `Index` expressions proved in bounds.
    in_bounds: HashSet<usize>,
    safe_arith: HashSet<usize>,
    invariant_errors: Vec<(Span, String)>,
    call_obligations: Vec<CallObligation>,
    /// Functions of the program, for checking their preconditions.
    fns: &'a HashMap<String, &'a FnDecl>,
}

pub struct FnFacts {
    pub ensures: Vec<bool>,
    /// For each `ensures`: "interval", "linear" or "runtime".
    pub ensures_rules: Vec<&'static str>,
    pub in_bounds: HashSet<usize>,
    /// Arithmetic expressions whose result range is bounded, so the operation
    /// cannot overflow (and division has a non-zero, non-`-1`-overflow divisor).
    pub safe_arith: HashSet<usize>,
    /// Loop invariants that could not be proved (entry or preservation).
    pub invariant_errors: Vec<(Span, String)>,
    /// Preconditions of callees checked at their call sites.
    pub call_obligations: Vec<CallObligation>,
}

/// A callee's `requires` clause checked against the caller's state.
#[derive(Clone, Debug)]
pub struct CallObligation {
    pub callee: String,
    pub span: Span,
    pub clause: String,
    /// The precondition holds at this call site.
    pub proved: bool,
    /// The precondition is provably false here.
    pub violated: bool,
    /// "interval", "linear", "violated" or "runtime".
    pub rule: &'static str,
}

/// Proves contracts and index bounds of one function.
/// `consts` are the program's top-level constants (name -> (type, value)), used
/// to seed the initial state.
pub fn analyze(
    f: &FnDecl,
    fns: &HashMap<String, &FnDecl>,
    consts: &HashMap<String, (Type, crate::ast::ConstValue)>,
) -> FnFacts {
    let mut facts = FnFacts {
        ensures: vec![false; f.ensures.len()],
        ensures_rules: vec!["runtime"; f.ensures.len()],
        in_bounds: HashSet::new(),
        safe_arith: HashSet::new(),
        invariant_errors: Vec::new(),
        call_obligations: Vec::new(),
    };
    if f.is_extern {
        return facts;
    }
    let an = Analyzer { use_linear: true, use_smt: true };
    let an_no_linear = Analyzer { use_linear: false, use_smt: false };
    let an_no_smt = Analyzer { use_linear: true, use_smt: false };
    let mut st = State::default();
    for (cname, (cty, cval)) in consts {
        st.types.insert(cname.clone(), cty.clone());
        if let crate::ast::ConstValue::Int(n) = cval {
            st.vars.insert(cname.clone(), Interval::singleton(*n));
        }
    }
    for (pname, pty) in &f.params {
        st.types.insert(pname.clone(), pty.clone());
    }
    for c in &f.requires {
        an.refine(&mut st, c, true);
    }
    let mut ctx: Ctx = Ctx {
        returns: Vec::new(),
        in_bounds: HashSet::new(),
        safe_arith: HashSet::new(),
        invariant_errors: Vec::new(),
        call_obligations: Vec::new(),
        fns,
    };
    let final_state = an.exec_block(&f.body, st, &mut ctx);
    facts.in_bounds = ctx.in_bounds;
    facts.safe_arith = ctx.safe_arith;
    facts.invariant_errors = ctx.invariant_errors;
    facts.call_obligations = ctx.call_obligations;
    if f.ensures.is_empty() {
        return facts;
    }
    let mut returns = ctx.returns;
    if f.ret == Type::Unit || !crate::check::always_returns(&f.body) {
        returns.push(ReturnPoint { state: final_state, expr: None });
    }

    let mut out = Vec::new();
    let mut rules = Vec::new();
    for c in &f.ensures {
        let mut proved = true;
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
            ExprKind::Int(n) => Some(Interval::singleton(*n)),
            ExprKind::Var(n) => Some(st.get(n)),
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
                    _ => None,
                }
            }
            ExprKind::Cast(inner, ty) => {
                if ty.is_integer() {
                    self.eval(inner, st)
                } else {
                    None
                }
            }
            ExprKind::Call(name, args) => match (name.as_str(), args.len()) {
                ("len", 1) => {
                    if let Some(Type::Array(_, n)) = type_of_expr(&args[0], st) {
                        Some(Interval::singleton(n as i64))
                    } else {
                        Some(Interval { lo: Bound::Int(0), hi: Bound::PosInf })
                    }
                }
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
        match &cond.kind {
            ExprKind::Unary(UnOp::Not, inner) => self.refine(st, inner, !want),
            ExprKind::Binary(op, l, r) => match op {
                BinOp::And => {
                    if want {
                        self.refine(st, l, true);
                        self.refine(st, r, true);
                    } else if self.truth(st, l) == Truth::True {
                        self.refine(st, r, false);
                    } else if self.truth(st, r) == Truth::True {
                        self.refine(st, l, false);
                    }
                }
                BinOp::Or => {
                    if want {
                        if self.truth(st, l) == Truth::False {
                            self.refine(st, r, true);
                        } else if self.truth(st, r) == Truth::False {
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
        let (ll, rr) = match (lin_from_expr(l), lin_from_expr(r)) {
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
            (BinOp::Eq, true) | (BinOp::Ne, false) => {
                push(diff);
                push(rev);
            }
            _ => {}
        }
    }

    fn refine_comparison(&self, st: &mut State, op: BinOp, l: &Expr, r: &Expr, want: bool) {
        let (li, ri) = match (self.eval(l, st), self.eval(r, st)) {
            (Some(a), Some(b)) => (a, b),
            _ => return,
        };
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

        match (op, want) {
            (BinOp::Lt, true) => {
                refine_var(st, l, |iv| Interval { lo: iv.lo, hi: sub_one(ri.hi).map_or(iv.hi, |b| min_bound(iv.hi, b)) });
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
                refine_var(st, r, |iv| Interval { lo: iv.lo, hi: min_bound(iv.hi, sub_one(li.hi).unwrap_or(iv.hi)) });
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
            (BinOp::Eq, false) | (BinOp::Ne, true) => {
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
        match &e.kind {
            ExprKind::Call(name, args) => {
                if let Some(callee) = ctx.fns.get(name.as_str()).copied() {
                    if !callee.requires.is_empty() {
                        let mut call_st = st.clone();
                        for (i, (pname, pty)) in callee.params.iter().enumerate() {
                            let iv = match args.get(i) {
                                Some(a) => self.eval(a, st).unwrap_or(TOP),
                                None => TOP,
                            };
                            call_st.set(pname, iv);
                            call_st.types.insert(pname.clone(), pty.clone());
                        }
                        for c in &callee.requires {
                            let t = self.truth(&call_st, c);
                            let rule = if t == Truth::True {
                                if (Analyzer { use_linear: false, use_smt: false }).truth(&call_st, c)
                                    == Truth::True
                                {
                                    "interval"
                                } else if (Analyzer { use_linear: true, use_smt: false }).truth(&call_st, c)
                                    == Truth::True
                                {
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
                                callee: name.clone(),
                                span: e.span,
                                clause: crate::check::expr_source(c),
                                proved: t == Truth::True,
                                violated: t == Truth::False,
                                rule,
                            });
                        }
                    }
                }
                for a in args {
                    self.check_calls(a, st, ctx);
                }
            }
            ExprKind::GenericCall(_, _, args) | ExprKind::ArrayLit(args) => {
                for a in args {
                    self.check_calls(a, st, ctx);
                }
            }
            ExprKind::Unary(_, x) | ExprKind::Cast(x, _) | ExprKind::ArrayRepeat(x, _) | ExprKind::Borrow(x, _) => {
                self.check_calls(x, st, ctx)
            }
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.check_calls(a, st, ctx);
                self.check_calls(b, st, ctx);
            }
            ExprKind::Field(a, _) => self.check_calls(a, st, ctx),
            ExprKind::StructLit(_, _, fs) => {
                for (_, v) in fs {
                    self.check_calls(v, st, ctx);
                }
            }
            ExprKind::MethodCall(base, _, args) => {
                self.check_calls(base, st, ctx);
                for a in args {
                    self.check_calls(a, st, ctx);
                }
            }
            ExprKind::CallValue(callee, args) => {
                self.check_calls(callee, st, ctx);
                for a in args {
                    self.check_calls(a, st, ctx);
                }
            }
            ExprKind::TupleLit(items) => {
                for it in items {
                    self.check_calls(it, st, ctx);
                }
            }
            // Closures run later with captured values; not checked here.
            ExprKind::Closure(_) => {}
            ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Var(_) => {}
        }
    }

    fn exec_block(&self, b: &Block, mut st: State, ctx: &mut Ctx) -> State {
        // Declarations inside the block go out of scope at its end: restore
        // whatever the same names meant outside, or nothing at all.
        let mut declared = Vec::new();
        collect_declared_block(b, &mut declared);
        let mut saved: Vec<(String, Option<Interval>, Option<Type>)> = Vec::new();
        for n in &declared {
            saved.push((n.clone(), st.vars.get(n).copied(), st.types.get(n).cloned()));
        }
        for s in &b.stmts {
            st = self.exec_stmt(s, st, ctx);
        }
        for (n, iv, ty) in saved {
            match iv {
                Some(v) => {
                    st.vars.insert(n.clone(), v);
                }
                None => {
                    st.vars.remove(&n);
                }
            }
            match ty {
                Some(t) => {
                    st.types.insert(n.clone(), t);
                }
                None => {
                    st.types.remove(&n);
                }
            }
        }
        st
    }

    fn exec_stmt(&self, s: &Stmt, mut st: State, ctx: &mut Ctx) -> State {
        match &s.kind {
            StmtKind::Let { name, init, ty, .. } => {
                self.check_calls(init, &st, ctx);
                self.record_bounds_with(init, &st, &mut ctx.in_bounds, &mut ctx.safe_arith);
                let iv = match ty {
                    Some(t) if !t.is_integer() => TOP,
                    _ => self.eval(init, &st).unwrap_or(TOP),
                };
                st.assign(name, iv);
                let inferred = match ty {
                    Some(t) => Some(t.clone()),
                    None => infer_type(init, &st),
                };
                match inferred {
                    Some(t) => match st.types.get(name) {
                        Some(existing) if *existing != t => {
                            st.types.remove(name);
                        }
                        _ => {
                            st.types.insert(name.to_string(), t);
                        }
                    },
                    None => {
                        st.types.remove(name);
                    }
                }
                st
            }
            StmtKind::Assign { target, value } => {
                self.check_calls(target, &st, ctx);
                self.check_calls(value, &st, ctx);
                self.record_bounds_with(target, &st, &mut ctx.in_bounds, &mut ctx.safe_arith);
                self.record_bounds_with(value, &st, &mut ctx.in_bounds, &mut ctx.safe_arith);
                let iv = self.eval(value, &st).unwrap_or(TOP);
                match &target.kind {
                    ExprKind::Var(n) => st.assign(n, iv),
                    _ => {
                        if let Some(root) = crate::check::root_name(target) {
                            st.assign(root, TOP);
                        }
                    }
                }
                st
            }
            StmtKind::Return(v) => {
                if let Some(e) = v {
                    self.check_calls(e, &st, ctx);
                    self.record_bounds_with(e, &st, &mut ctx.in_bounds, &mut ctx.safe_arith);
                }
                ctx.returns.push(ReturnPoint { state: st.clone(), expr: v.clone() });
                st
            }
            StmtKind::If { cond, then_block, else_block } => {
                self.check_calls(cond, &st, ctx);
                self.record_bounds_with(cond, &st, &mut ctx.in_bounds, &mut ctx.safe_arith);
                let mut then_st = st.clone();
                self.refine(&mut then_st, cond, true);
                let after_then = self.exec_block(then_block, then_st, ctx);
                let mut else_st = st;
                self.refine(&mut else_st, cond, false);
                let after_else = match else_block {
                    Some(eb) => self.exec_block(eb, else_st, ctx),
                    None => else_st,
                };
                // A branch that always returns leaves no reachable state.
                let then_exits = crate::check::always_returns(then_block);
                let else_exits = else_block.as_ref().map(crate::check::always_returns).unwrap_or(false);
                if then_exits && !else_exits {
                    after_else
                } else if else_exits && !then_exits {
                    after_then
                } else {
                    State::merge(&after_then, &after_else)
                }
            }
            StmtKind::While { cond, invariants, body } => {
                self.check_calls(cond, &st, ctx);
                self.record_bounds_with(cond, &st, &mut ctx.in_bounds, &mut ctx.safe_arith);
                // Invariants are proved by induction: they must hold on entry,
                // they are assumed at the top of the body, and they must hold
                // again after the body. After the loop they hold with the
                // condition false.
                for inv in invariants {
                    if self.truth(&st, inv) != Truth::True {
                        ctx.invariant_errors.push((
                            inv.span,
                            format!("loop invariant `{}` may not hold on entry", crate::check::expr_source(inv)),
                        ));
                    }
                }
                let mut body_st = st.clone();
                for name in written_vars(body) {
                    body_st.set(&name, TOP);
                }
                // A counter that only grows keeps its lower bound.
                if let Some(ind) = ascending_induction(cond, body) {
                    let lo = st.get(&ind).lo;
                    let hi = body_st.get(&ind).hi;
                    body_st.set(&ind, Interval { lo, hi });
                }
                for inv in invariants {
                    self.refine(&mut body_st, inv, true);
                }
                self.refine(&mut body_st, cond, true);
                let after_body = self.exec_block(body, body_st, ctx);
                for inv in invariants {
                    if self.truth(&after_body, inv) != Truth::True {
                        ctx.invariant_errors.push((
                            inv.span,
                            format!("loop invariant `{}` is not preserved by the loop body", crate::check::expr_source(inv)),
                        ));
                    }
                }
                // After the loop, variables the body writes are unknown again
                // (the pre-loop value is not a bound), then the invariants and
                // the negated condition are assumed.
                let pre = st.clone();
                let mut after = st;
                for name in written_vars(body) {
                    after.set(&name, TOP);
                }
                if let Some(ind) = ascending_induction(cond, body) {
                    let lo = pre.get(&ind).lo;
                    let hi = after.get(&ind).hi;
                    after.set(&ind, Interval { lo, hi });
                }
                for inv in invariants {
                    self.refine(&mut after, inv, true);
                }
                self.refine(&mut after, cond, false);
                after
            }
            StmtKind::Match { arms, .. } => {
                let mut merged: Option<State> = None;
                for arm in arms {
                    let mut arm_st = st.clone();
                    for b in arm.pattern.binding_names() {
                        arm_st.set(&b, TOP);
                    }
                    let after = self.exec_block(&arm.body, arm_st, ctx);
                    merged = Some(match merged {
                        Some(m) => State::merge(&m, &after),
                        None => after,
                    });
                }
                merged.unwrap_or(st)
            }
            StmtKind::Block(inner) => self.exec_block(inner, st, ctx),
            StmtKind::Expr(e) => {
                self.check_calls(e, &st, ctx);
                self.record_bounds_with(e, &st, &mut ctx.in_bounds, &mut ctx.safe_arith);
                st
            }
            StmtKind::Break | StmtKind::Continue => st,
        }
    }
}

/// Replaces `result` in a contract clause with the returned expression.
fn replace_result(c: &Expr, result: &Expr) -> Expr {
    let kind = match &c.kind {
        ExprKind::Var(n) if n == "result" => return result.clone(),
        ExprKind::Unary(op, x) => ExprKind::Unary(op.clone(), Box::new(replace_result(x, result))),
        ExprKind::Binary(op, a, b) => {
            ExprKind::Binary(*op, Box::new(replace_result(a, result)), Box::new(replace_result(b, result)))
        }
        ExprKind::Cast(x, t) => ExprKind::Cast(Box::new(replace_result(x, result)), t.clone()),
        ExprKind::Call(n, args) => ExprKind::Call(n.clone(), args.iter().map(|a| replace_result(a, result)).collect()),
        ExprKind::Index(a, b) => ExprKind::Index(Box::new(replace_result(a, result)), Box::new(replace_result(b, result))),
        ExprKind::Field(a, f) => ExprKind::Field(Box::new(replace_result(a, result)), f.clone()),
        other => other.clone(),
    };
    Expr { kind, span: c.span }
}

fn add_one(b: Bound) -> Option<Bound> {
    match b {
        Bound::Int(x) => x.checked_add(1).map(Bound::Int),
        Bound::NegInf => Some(Bound::Int(i64::MIN + 1)),
        Bound::PosInf => None,
    }
}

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

fn written_vars(b: &Block) -> Vec<String> {
    let mut out = Vec::new();
    collect_written_block(b, &mut out);
    out
}

fn collect_written_block(b: &Block, out: &mut Vec<String>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let { name, .. } => out.push(name.clone()),
            StmtKind::Assign { target, .. } => {
                if let Some(r) = crate::check::root_name(target) {
                    out.push(r.to_string());
                }
            }
            StmtKind::If { then_block, else_block, .. } => {
                collect_written_block(then_block, out);
                if let Some(eb) = else_block {
                    collect_written_block(eb, out);
                }
            }
            StmtKind::While { body, .. } => collect_written_block(body, out),
            StmtKind::Match { arms, .. } => {
                for a in arms {
                    collect_written_block(&a.body, out);
                }
            }
            StmtKind::Block(inner) => collect_written_block(inner, out),
            _ => {}
        }
    }
}

impl Analyzer {
    /// Marks every `Index` expression whose index is provably within the
    /// array's static length at this point.
    fn record_bounds_with(
        &self,
        e: &Expr,
        st: &State,
        out: &mut HashSet<usize>,
        safe_arith: &mut HashSet<usize>,
    ) {
        match &e.kind {
            ExprKind::Index(base, idx) => {
                if let Some(Type::Array(_, n)) = type_of_expr(base, st) {
                    let mut proven = false;
                    if let Some(iv) = self.eval(idx, st) {
                        let lo_ok = matches!(iv.lo, Bound::Int(x) if x >= 0);
                        let hi_ok = match iv.hi {
                            Bound::Int(y) => y < n as i64,
                            Bound::NegInf => true,
                            Bound::PosInf => false,
                        };
                        proven = lo_ok && hi_ok;
                    }
                    if !proven {
                        // Ask the linear prover and (if available) SMT to show
                        // 0 <= idx < n.
                        let ge0 = Expr {
                            kind: ExprKind::Binary(
                                BinOp::Ge,
                                Box::new((**idx).clone()),
                                Box::new(Expr { kind: ExprKind::Int(0), span: e.span }),
                            ),
                            span: e.span,
                        };
                        let lt_n = Expr {
                            kind: ExprKind::Binary(
                                BinOp::Lt,
                                Box::new((**idx).clone()),
                                Box::new(Expr { kind: ExprKind::Int(n as i64), span: e.span }),
                            ),
                            span: e.span,
                        };
                        if self.truth(st, &ge0) == Truth::True && self.truth(st, &lt_n) == Truth::True {
                            proven = true;
                        }
                    }
                    if proven {
                        out.insert(e as *const Expr as usize);
                    }
                }
                self.record_bounds_with(base, st, out, safe_arith);
                self.record_bounds_with(idx, st, out, safe_arith);
            }
            ExprKind::Unary(_, x)
            | ExprKind::Cast(x, _)
            | ExprKind::ArrayRepeat(x, _)
            | ExprKind::Borrow(x, _)
            | ExprKind::Field(x, _) => self.record_bounds_with(x, st, out, safe_arith),
            ExprKind::Binary(op, a, b) => {
                // If the result interval is finite, the operation cannot
                // overflow and (for / and %) the divisor is a non-zero
                // constant (Interval::div/rem return top otherwise).
                if matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem) {
                    let mut proven = false;
                    if let Some(iv) = self.eval(e, st) {
                        if iv.is_finite() {
                            proven = true;
                        }
                    }
                    if !proven && matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul) {
                        // Prove the mathematical result fits in i64 through the
                        // linear prover and (if available) SMT.
                        let le_max = Expr {
                            kind: ExprKind::Binary(
                                BinOp::Le,
                                Box::new(e.clone()),
                                Box::new(Expr { kind: ExprKind::Int(i64::MAX), span: e.span }),
                            ),
                            span: e.span,
                        };
                        let ge_min = Expr {
                            kind: ExprKind::Binary(
                                BinOp::Ge,
                                Box::new(e.clone()),
                                Box::new(Expr { kind: ExprKind::Int(i64::MIN), span: e.span }),
                            ),
                            span: e.span,
                        };
                        if self.truth(st, &le_max) == Truth::True && self.truth(st, &ge_min) == Truth::True {
                            proven = true;
                        }
                    }
                    if proven {
                        safe_arith.insert(e as *const Expr as usize);
                    }
                }
                self.record_bounds_with(a, st, out, safe_arith);
                self.record_bounds_with(b, st, out, safe_arith);
            }
            ExprKind::Call(_, args) | ExprKind::ArrayLit(args) => {
                for a in args {
                    self.record_bounds_with(a, st, out, safe_arith);
                }
            }
            ExprKind::MethodCall(base, _, args) => {
                self.record_bounds_with(base, st, out, safe_arith);
                for a in args {
                    self.record_bounds_with(a, st, out, safe_arith);
                }
            }
            ExprKind::CallValue(callee, args) => {
                self.record_bounds_with(callee, st, out, safe_arith);
                for a in args {
                    self.record_bounds_with(a, st, out, safe_arith);
                }
            }
            ExprKind::StructLit(_, _, fields) => {
                for (_, v) in fields {
                    self.record_bounds_with(v, st, out, safe_arith);
                }
            }
            _ => {}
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
        ExprKind::Index(base, _) => match type_of_expr(base, st)? {
            Type::Array(el, _) => Some(*el),
            _ => None,
        },
        _ => None,
    }
}

/// Types inferred only when certain: a wrong array length here would elide a
/// needed bounds check.
fn infer_type(e: &Expr, st: &State) -> Option<Type> {
    match &e.kind {
        ExprKind::Int(_) => Some(Type::I64),
        ExprKind::Float(_) => Some(Type::F64),
        ExprKind::Str(_) => Some(Type::Str),
        ExprKind::Bool(_) => Some(Type::Bool),
        ExprKind::Var(n) => st.types.get(n).cloned(),
        ExprKind::ArrayLit(els) => {
            let first = infer_type(els.first()?, st)?;
            Some(Type::Array(Box::new(first), els.len()))
        }
        ExprKind::ArrayRepeat(el, n) => Some(Type::Array(Box::new(infer_type(el, st)?), *n)),
        ExprKind::Index(base, _) => match infer_type(base, st)? {
            Type::Array(el, _) => Some(*el),
            _ => None,
        },
        ExprKind::Cast(_, t) => Some(t.clone()),
        ExprKind::Call(name, _) if name == "len" || name == "str_len" => Some(Type::I64),
        ExprKind::Unary(_, x) => infer_type(x, st),
        _ => None,
    }
}

/// The loop counter of `while i < bound { ... }` when the body only ever
/// increases it, so its lower bound is preserved across iterations.
fn ascending_induction(cond: &Expr, body: &Block) -> Option<String> {
    let ind = match &cond.kind {
        ExprKind::Binary(BinOp::Lt, l, _) => match &l.kind {
            ExprKind::Var(n) => n.clone(),
            _ => return None,
        },
        _ => return None,
    };
    let mut assigns = Vec::new();
    collect_assigns_block(body, &mut assigns);
    let mut seen = 0;
    for (root, value) in &assigns {
        if root != &ind {
            continue;
        }
        let ok = matches!(&value.kind, ExprKind::Binary(BinOp::Add, l, r)
            if matches!(&l.kind, ExprKind::Var(n) if n == &ind)
            && matches!(r.kind, ExprKind::Int(k) if k > 0));
        if !ok {
            return None;
        }
        seen += 1;
    }
    if seen == 0 {
        None
    } else {
        Some(ind)
    }
}

fn collect_assigns_block(b: &Block, out: &mut Vec<(String, Expr)>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Assign { target, value } => {
                if let Some(root) = crate::check::root_name(target) {
                    out.push((root.to_string(), value.clone()));
                }
            }
            StmtKind::If { then_block, else_block, .. } => {
                collect_assigns_block(then_block, out);
                if let Some(eb) = else_block {
                    collect_assigns_block(eb, out);
                }
            }
            StmtKind::While { body, .. } => collect_assigns_block(body, out),
            StmtKind::Match { arms, .. } => {
                for a in arms {
                    collect_assigns_block(&a.body, out);
                }
            }
            StmtKind::Block(inner) => collect_assigns_block(inner, out),
            _ => {}
        }
    }
}

fn collect_declared_block(b: &Block, out: &mut Vec<String>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let { name, .. } => out.push(name.clone()),
            StmtKind::If { then_block, else_block, .. } => {
                collect_declared_block(then_block, out);
                if let Some(eb) = else_block {
                    collect_declared_block(eb, out);
                }
            }
            StmtKind::While { body, .. } => collect_declared_block(body, out),
            StmtKind::Match { arms, .. } => {
                for a in arms {
                    collect_declared_block(&a.body, out);
                }
            }
            StmtKind::Block(inner) => collect_declared_block(inner, out),
            _ => {}
        }
    }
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
    fn constant(n: i64) -> Lin {
        Lin { constant: n as i128, coeffs: Default::default() }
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

fn lin_from_expr(e: &Expr) -> Option<Lin> {
    match &e.kind {
        ExprKind::Int(n) => Some(Lin::constant(*n)),
        ExprKind::Var(v) => Some(Lin::var(v)),
        ExprKind::Unary(UnOp::Neg, inner) => Some(lin_from_expr(inner)?.neg()),
        ExprKind::Binary(BinOp::Add, l, r) => Some(lin_from_expr(l)?.add(&lin_from_expr(r)?)),
        ExprKind::Binary(BinOp::Sub, l, r) => Some(lin_from_expr(l)?.add(&lin_from_expr(r)?.neg())),
        ExprKind::Binary(BinOp::Mul, l, r) => {
            let a = lin_from_expr(l)?;
            let b = lin_from_expr(r)?;
            if b.is_constant() {
                a.scale(b.constant)
            } else if a.is_constant() {
                b.scale(a.constant)
            } else {
                None
            }
        }
        ExprKind::Cast(inner, ty) if ty.is_integer() => lin_from_expr(inner),
        _ => None,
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
            if lo.abs() <= MAX_ASSUMPTION {
                // name >= lo  <=>  lo - name <= 0
                let mut coeffs = std::collections::BTreeMap::new();
                coeffs.insert(name.clone(), -1i128);
                out.push(Lin { constant: lo as i128, coeffs });
            }
        }
        if let Bound::Int(hi) = iv.hi {
            if hi.abs() <= MAX_ASSUMPTION {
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
    let (ll, rr) = match (lin_from_expr(l), lin_from_expr(r)) {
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

            let sy = Interval::singleton(y);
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
// Enabled when KRAIT_SMT names a solver executable, or when `z3` (or `cvc5`)
// is found on PATH.
// The goal is negated and the assumptions are asserted; `unsat`
// means the goal holds.
// The solver is only consulted when the interval analysis and
// the linear prover are inconclusive, and only for contracts, invariants and
// call preconditions.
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

fn solver_command() -> Option<(String, Vec<String>)> {
    static CACHE: OnceLock<Option<(String, Vec<String>)>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            if let Ok(path) = std::env::var("KRAIT_SMT") {
                let path = path.trim().to_string();
                if !path.is_empty() {
                    return Some(solver_args(path));
                }
            }
            for name in ["z3", "cvc5"] {
                if let Some(path) = find_in_path(name) {
                    return Some(solver_args(path));
                }
            }
            None
        })
        .clone()
}

fn solver_args(path: String) -> (String, Vec<String>) {
    if path.to_ascii_lowercase().contains("cvc5") {
        (path, vec!["--lang=smt2".to_string()])
    } else {
        (path, vec!["-in".to_string(), "-smt2".to_string()])
    }
}

fn smt_term(e: &Expr, vars: &mut BTreeSet<String>) -> Option<String> {
    match &e.kind {
        ExprKind::Int(n) => Some(if *n < 0 {
            format!("(- {})", -(*n as i128))
        } else {
            n.to_string()
        }),
        ExprKind::Bool(b) => Some(if *b { "true".to_string() } else { "false".to_string() }),
        ExprKind::Var(v) => {
            vars.insert(v.clone());
            Some(format!("|{}|", v))
        }
        ExprKind::Unary(UnOp::Neg, x) => Some(format!("(- {})", smt_term(x, vars)?)),
        ExprKind::Unary(UnOp::Not, x) => Some(format!("(not {})", smt_term(x, vars)?)),
        ExprKind::Binary(op, l, r) => {
            let a = smt_term(l, vars)?;
            let b = smt_term(r, vars)?;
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
            }
        }
        ExprKind::Cast(inner, ty) if ty.is_integer() => smt_term(inner, vars),
        ExprKind::Call(name, args) if name == "abs" && args.len() == 1 => {
            let x = smt_term(&args[0], vars)?;
            Some(format!("(ite (>= {x} 0) {x} (- {x}))", x = x))
        }
        ExprKind::Call(name, args) if (name == "min" || name == "max") && args.len() == 2 => {
            let a = smt_term(&args[0], vars)?;
            let b = smt_term(&args[1], vars)?;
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
    let goal_term = smt_term(goal, &mut goal_vars)?;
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

fn run_solver(script: &str) -> Option<bool> {
    static CACHE: OnceLock<Mutex<HashMap<String, bool>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Ok(guard) = cache.lock() {
        if let Some(v) = guard.get(script) {
            return Some(*v);
        }
    }
    let (exe, args) = solver_command()?;
    let mut child = Command::new(&exe)
        .args(&args)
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
    let mut answer: Option<bool> = None;
    for line in stdout.lines() {
        match line.trim() {
            "unsat" => {
                answer = Some(true);
                break;
            }
            "sat" | "unknown" => {
                answer = Some(false);
                break;
            }
            _ => {}
        }
    }
    if let Some(v) = answer {
        if let Ok(mut guard) = cache.lock() {
            guard.insert(script.to_string(), v);
        }
    }
    answer
}

fn smt_proves(st: &State, e: &Expr) -> bool {
    if solver_command().is_none() {
        return false;
    }
    match smt_script(st, e) {
        Some(script) => run_solver(&script) == Some(true),
        None => false,
    }
}
