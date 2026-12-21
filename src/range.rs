//! Interval abstract interpretation used to prove contracts statically.
//!
//! Sound but deliberately simple: intervals over `i64`, three-valued
//! comparisons, path refinement from `if` conditions, direct relational facts
//! (`a <= b` between variables), and widening to "any value" at loop heads and
//! joins it cannot merge. It proves what it can and says nothing otherwise - a
//! `runtime-checked` verdict is always safe.

use crate::ast::*;
use std::collections::{HashMap, HashSet};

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

    fn mul(a: Interval, b: Interval) -> Interval {
        if a == Interval::singleton(0) || b == Interval::singleton(0) {
            return Interval::singleton(0);
        }
        let mut acc: Option<Interval> = None;
        for x in [a.lo, a.hi] {
            for y in [b.lo, b.hi] {
                if let (Bound::Int(x), Bound::Int(y)) = (x, y) {
                    match x.checked_mul(y) {
                        Some(v) => {
                            let p = Interval::singleton(v);
                            acc = Some(match acc {
                                Some(prev) => Interval::join(prev, p),
                                None => p,
                            });
                        }
                        None => return TOP,
                    }
                }
            }
        }
        acc.unwrap_or(TOP)
    }

    fn div(a: Interval, b: Interval) -> Interval {
        let d = match (b.lo, b.hi) {
            (Bound::Int(x), Bound::Int(y)) if x == y && x != 0 => x,
            _ => return TOP,
        };
        let div_bound = |bound: Bound| match bound {
            Bound::NegInf => Bound::NegInf,
            Bound::PosInf => Bound::PosInf,
            Bound::Int(v) => Bound::Int(v / d),
        };
        let r = Interval { lo: div_bound(a.lo), hi: div_bound(a.hi) };
        // Truncating division can swap the endpoints for a negative divisor.
        if d < 0 {
            Interval { lo: r.hi, hi: r.lo }
        } else {
            r
        }
    }

    fn rem(a: Interval, b: Interval) -> Interval {
        let d = match (b.lo, b.hi) {
            (Bound::Int(x), Bound::Int(y)) if x == y && x != 0 => x,
            _ => return TOP,
        };
        let m = d.abs();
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
        }
    }

    fn is_notzero(&self, name: &str) -> bool {
        self.notzero.contains(name) || self.get(name).excludes_zero()
    }

    fn fact_le(&self, a: &str, b: &str) -> bool {
        a == b || self.le_facts.contains(&(a.to_string(), b.to_string()))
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
        out
    }
}

struct ReturnPoint {
    state: State,
    expr: Option<Expr>,
}

/// Proves `ensures` clauses of one function. `out[i]` is true when the i-th
/// clause holds on every reachable return path.
pub fn prove_ensures(f: &FnDecl) -> Vec<bool> {
    if f.ensures.is_empty() || f.is_extern {
        return vec![false; f.ensures.len()];
    }
    let an = Analyzer;
    let mut st = State::default();
    for c in &f.requires {
        an.refine(&mut st, c, true);
    }
    let mut returns: Vec<ReturnPoint> = Vec::new();
    let final_state = an.exec_block(&f.body, st, &mut returns);
    if f.ret == Type::Unit || !crate::check::always_returns(&f.body) {
        returns.push(ReturnPoint { state: final_state, expr: None });
    }

    let mut out = Vec::new();
    for c in &f.ensures {
        let mut proved = true;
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
        }
        out.push(proved);
    }
    out
}

struct Analyzer;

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
                ("len", 1) => Some(Interval { lo: Bound::Int(0), hi: Bound::PosInf }),
                ("abs", 1) => {
                    let a = self.eval(&args[0], st)?;
                    Some(Interval {
                        lo: Bound::Int(0),
                        hi: match a.hi {
                            Bound::Int(x) => Bound::Int(x.abs()),
                            other => other,
                        },
                    })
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

    fn truth(&self, st: &State, e: &Expr) -> Truth {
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
                        _ => return Truth::Unknown,
                    };
                    let base = match op {
                        BinOp::Lt => Interval::lt(a, b),
                        BinOp::Le => Interval::le(a, b),
                        BinOp::Gt => Interval::lt(b, a),
                        BinOp::Ge => Interval::le(b, a),
                        BinOp::Eq => {
                            if a == b && !a.is_top() {
                                Truth::True
                            } else if a.lo == a.hi && b.lo == b.hi && a.lo != b.lo {
                                Truth::False
                            } else if match (a.hi, b.lo) {
                                (Bound::Int(x), Bound::Int(y)) => x < y,
                                _ => false,
                            } || match (b.hi, a.lo) {
                                (Bound::Int(x), Bound::Int(y)) => x < y,
                                _ => false,
                            } {
                                Truth::False
                            } else {
                                Truth::Unknown
                            }
                        }
                        BinOp::Ne => not(if a == b && !a.is_top() { Truth::True } else { Truth::Unknown }),
                        _ => Truth::Unknown,
                    };
                    if base != Truth::Unknown {
                        return base;
                    }
                    // Fall back to relational facts between variables.
                    match (name_of(l), name_of(r), op) {
                        (Some(x), Some(y), BinOp::Le) => {
                            if st.fact_le(x, y) {
                                return Truth::True;
                            }
                        }
                        (Some(x), Some(y), BinOp::Ge) => {
                            if st.fact_le(y, x) {
                                return Truth::True;
                            }
                        }
                        (Some(x), Some(y), BinOp::Lt) => {
                            if st.fact_le(x, y) && st.get(x).hi == st.get(y).lo {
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
        if let (Some(x), Some(y)) = (name_of(l), name_of(r)) {
            match (op, want) {
                (BinOp::Lt | BinOp::Le, true) => {
                    st.le_facts.insert((x.to_string(), y.to_string()));
                }
                (BinOp::Lt | BinOp::Le, false) => {
                    st.le_facts.insert((y.to_string(), x.to_string()));
                }
                (BinOp::Eq, true) => {
                    st.le_facts.insert((x.to_string(), y.to_string()));
                    st.le_facts.insert((y.to_string(), x.to_string()));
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
                        }
                    }
                }
            }
            _ => {}
        }
    }

    fn exec_block(&self, b: &Block, mut st: State, returns: &mut Vec<ReturnPoint>) -> State {
        for s in &b.stmts {
            st = self.exec_stmt(s, st, returns);
        }
        st
    }

    fn exec_stmt(&self, s: &Stmt, mut st: State, returns: &mut Vec<ReturnPoint>) -> State {
        match &s.kind {
            StmtKind::Let { name, init, ty, .. } => {
                let iv = match ty {
                    Some(t) if !t.is_integer() => TOP,
                    _ => self.eval(init, &st).unwrap_or(TOP),
                };
                st.set(name, iv);
                st
            }
            StmtKind::Assign { target, value } => {
                let iv = self.eval(value, &st).unwrap_or(TOP);
                match &target.kind {
                    ExprKind::Var(n) => st.set(n, iv),
                    _ => {
                        if let Some(root) = crate::check::root_name(target) {
                            st.set(root, TOP);
                        }
                    }
                }
                st
            }
            StmtKind::Return(v) => {
                returns.push(ReturnPoint { state: st.clone(), expr: v.clone() });
                st
            }
            StmtKind::If { cond, then_block, else_block } => {
                let mut then_st = st.clone();
                self.refine(&mut then_st, cond, true);
                let after_then = self.exec_block(then_block, then_st, returns);
                let mut else_st = st;
                self.refine(&mut else_st, cond, false);
                let after_else = match else_block {
                    Some(eb) => self.exec_block(eb, else_st, returns),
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
            StmtKind::While { cond, body } => {
                // Widen what the body may write, then refine by the condition,
                // which holds at the top of every iteration.
                let mut body_st = st.clone();
                for name in written_vars(body) {
                    body_st.set(&name, TOP);
                }
                self.refine(&mut body_st, cond, true);
                let _ = self.exec_block(body, body_st, returns);
                let mut after = st;
                self.refine(&mut after, cond, false);
                after
            }
            StmtKind::Match { arms, .. } => {
                let mut merged: Option<State> = None;
                for arm in arms {
                    let mut arm_st = st.clone();
                    if let Pattern::Variant { bindings, .. } = &arm.pattern {
                        for b in bindings {
                            arm_st.set(b, TOP);
                        }
                    }
                    let after = self.exec_block(&arm.body, arm_st, returns);
                    merged = Some(match merged {
                        Some(m) => State::merge(&m, &after),
                        None => after,
                    });
                }
                merged.unwrap_or(st)
            }
            StmtKind::Block(inner) => self.exec_block(inner, st, returns),
            StmtKind::Expr(_) | StmtKind::Break | StmtKind::Continue => st,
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
