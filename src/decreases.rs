//! `decreases { a, b }` on functions and `while` loops.
//!
//! The clause names integers that show why recursion or a loop ends: each time
//! round, the first of them that changes gets smaller, and was not negative.
//! This turns it into plain assertions, one at every recursive call and one at
//! the end of every pass, so that nothing later has to know about it: the
//! prover may prove them, and the program checks them where it does not.

use std::collections::{HashMap, HashSet};

use crate::ast::*;
use crate::range::{clause_names, declared_names};

struct Measured {
    params: Vec<(String, Type)>,
    measure: Vec<Expr>,
}

/// Applies all `decreases` clauses. The clauses stay in the declarations, to
/// say which functions have one.
pub fn apply(program: &mut Program, errors: &mut Vec<(Span, String)>) {
    let mut calls: HashMap<String, HashSet<String>> = HashMap::new();
    let mut measured: HashMap<String, Measured> = HashMap::new();
    let mut used = HashSet::new();
    for item in &mut program.items {
        match item {
            Item::Fn(f) => {
                used.insert(f.name.clone());
                let mut names = HashSet::new();
                block(&mut f.body, &mut |e| {
                    if let ExprKind::Call(n, _) | ExprKind::GenericCall(n, _, _) = &e.kind {
                        names.insert(n.clone());
                    }
                });
                calls.insert(f.name.clone(), names);
                if !f.decreases.is_empty() {
                    let hidden = declared_names(&f.body);
                    check_names(&f.decreases, &hidden, errors);
                    measured.insert(f.name.clone(), Measured { params: f.params.clone(), measure: f.decreases.clone() });
                }
            }
            Item::Impl { methods, .. } => {
                for m in methods.iter().filter(|m| !m.decreases.is_empty()) {
                    errors.push((m.decreases[0].span, "a method cannot have `decreases`; move the recursion to a function".to_string()));
                }
            }
            _ => {}
        }
    }
    let mut temps = 0;
    for item in &mut program.items {
        match item {
            Item::Fn(f) => {
                if !f.decreases.is_empty() {
                    let group = cycle(&f.name, &calls);
                    if group.is_empty() {
                        errors.push((f.decreases[0].span, format!("`{}` has `decreases` but never calls itself", f.name)));
                    }
                    let hidden: HashSet<String> = declared_names(&f.body);
                    block(&mut f.body, &mut |e| guard(e, &group, &measured, f.decreases.len(), &hidden, &mut temps, errors));
                    let entry = f.decreases.iter().enumerate().map(|(i, d)| bind(&format!("__d{i}"), Type::I64, d.clone()));
                    f.body.stmts.splice(0..0, entry.collect::<Vec<_>>());
                }
                loops(&mut f.body, &mut temps, errors);
            }
            Item::Impl { methods, .. } => methods.iter_mut().for_each(|m| loops(&mut m.body, &mut temps, errors)),
            _ => {}
        }
    }
}

/// The functions that `name` can get back to itself through, itself included.
/// Empty when it cannot.
pub fn cycle(name: &str, calls: &HashMap<String, HashSet<String>>) -> HashSet<String> {
    let reach = |from: &str| {
        let mut seen: HashSet<&String> = HashSet::new();
        let mut todo = vec![from.to_string()];
        while let Some(n) = todo.pop() {
            for c in calls.get(&n).into_iter().flatten() {
                if seen.insert(c) {
                    todo.push(c.clone());
                }
            }
        }
        seen
    };
    reach(name).into_iter().filter(|n| reach(n).iter().any(|m| *m == name)).cloned().collect()
}

fn check_names(measure: &[Expr], hidden: &HashSet<String>, errors: &mut Vec<(Span, String)>) {
    for e in measure {
        for n in clause_names(e).into_iter().filter(|n| hidden.contains(n)) {
            errors.push((e.span, format!("`{n}` is used in `decreases`, so the body cannot declare another `{n}`; rename the local")));
        }
    }
}

/// Turns `f(a, b)` into `{ let p = a; ...; assert(smaller); f(p, b) }`.
fn guard(
    e: &mut Expr,
    group: &HashSet<String>,
    measured: &HashMap<String, Measured>,
    len: usize,
    hidden: &HashSet<String>,
    temps: &mut usize,
    errors: &mut Vec<(Span, String)>,
) {
    let span = e.span;
    let (ExprKind::Call(name, args) | ExprKind::GenericCall(name, _, args)) = &mut e.kind else { return };
    if !group.contains(name) {
        return;
    }
    let Some(callee) = measured.get(name) else {
        errors.push((span, format!("`{name}` is part of this recursion and needs a `decreases` too")));
        return;
    };
    if callee.measure.len() != len || callee.params.len() != args.len() {
        errors.push((span, format!("`{name}` must have as many values in `decreases` as this function")));
        return;
    }
    let mut stmts = Vec::new();
    let mut now = HashMap::new();
    let wanted: HashSet<String> = callee.measure.iter().flat_map(clause_names).collect();
    // Constants the measure names must mean the same here.
    let own: HashSet<&String> = callee.params.iter().map(|(p, _)| p).collect();
    for n in wanted.iter().filter(|n| !own.contains(n) && hidden.contains(*n)) {
        errors.push((span, format!("`decreases` of `{name}` uses `{n}`, which a local hides here; rename the local")));
    }
    for ((p, t), a) in callee.params.iter().zip(args.iter_mut()) {
        if !wanted.contains(p) {
            continue;
        }
        if !matches!(a.kind, ExprKind::Var(_) | ExprKind::Int(_) | ExprKind::Borrow(..)) {
            *temps += 1;
            let temp = format!("__a{temps}");
            stmts.push(bind(&temp, t.clone(), a.clone()));
            a.kind = ExprKind::Var(temp);
        }
        now.insert(p.clone(), a.clone());
    }
    let next: Vec<String> = callee
        .measure
        .iter()
        .map(|m| {
            *temps += 1;
            let temp = format!("__n{temps}");
            stmts.push(bind(&temp, Type::I64, at(crate::range::substitute(m, &now.iter().map(|(n, e): (&String, &Expr)| (n.as_str(), e)).collect()), span)));
            temp
        })
        .collect();
    let before: Vec<String> = (0..len).map(|i| format!("__d{i}")).collect();
    stmts.push(assertion(&before, &next, format!("`decreases` does not get smaller in this call of `{name}`"), span));
    let call = Expr { kind: std::mem::replace(&mut e.kind, ExprKind::Bool(false)), span };
    stmts.push(Stmt { kind: StmtKind::Give(call), span });
    e.kind = ExprKind::Value(Box::new(Block { stmts, span }));
}

/// `(0 <= a && a' < a) || (a' == a && 0 <= b && b' < b) || ...`
fn assertion(before: &[String], next: &[String], msg: String, span: Span) -> Stmt {
    let ex = |kind| Expr { kind, span };
    let var = |n: &String| Box::new(ex(ExprKind::Var(n.clone())));
    let bin = |op, a: Expr, b: Expr| ex(ExprKind::Binary(op, Box::new(a), Box::new(b)));
    let mut any: Option<Expr> = None;
    for i in 0..before.len() {
        let mut all: Vec<Expr> = (0..i).map(|j| ex(ExprKind::Binary(BinOp::Eq, var(&next[j]), var(&before[j])))).collect();
        all.push(ex(ExprKind::Binary(BinOp::Le, Box::new(ex(ExprKind::Int(0))), var(&before[i]))));
        all.push(ex(ExprKind::Binary(BinOp::Lt, var(&next[i]), var(&before[i]))));
        let all = all.into_iter().reduce(|a, b| bin(BinOp::And, a, b)).unwrap();
        any = Some(match any {
            None => all,
            Some(a) => bin(BinOp::Or, a, all),
        });
    }
    let args = vec![any.unwrap(), ex(ExprKind::Str(msg))];
    Stmt { kind: StmtKind::Expr(ex(ExprKind::Call("assert".to_string(), args))), span }
}

fn bind(name: &str, ty: Type, init: Expr) -> Stmt {
    let span = init.span;
    Stmt { kind: StmtKind::Let { name: name.to_string(), ty: Some(ty), mutable: false, init }, span }
}

fn at(mut e: Expr, span: Span) -> Expr {
    e.span = span;
    for x in e.children_mut() {
        let y = std::mem::replace(x, Expr { kind: ExprKind::Bool(false), span });
        *x = at(y, span);
    }
    e
}

/// `while c decreases { m } { body }`: `m` is read before the body and compared
/// where the next pass begins.
fn loops(b: &mut Block, temps: &mut usize, errors: &mut Vec<(Span, String)>) {
    for s in &mut b.stmts {
        match &mut s.kind {
            StmtKind::While { decreases, body, .. } => {
                loops(body, temps, errors);
                if decreases.is_empty() {
                    continue;
                }
                check_names(decreases, &declared_names(body), errors);
                let mut names = |kind: char| -> Vec<String> {
                    decreases
                        .iter()
                        .map(|_| {
                            *temps += 1;
                            format!("__{kind}{temps}")
                        })
                        .collect()
                };
                let (before, next) = (names('w'), names('x'));
                let end = |span: Span| {
                    let mut stmts: Vec<Stmt> = next.iter().zip(decreases.iter()).map(|(n, d)| bind(n, Type::I64, at(d.clone(), span))).collect();
                    stmts.push(assertion(&before, &next, "`decreases` does not get smaller in this pass of the loop".to_string(), span));
                    Stmt { kind: StmtKind::Block(Block { stmts, span }), span }
                };
                continues(body, &end);
                let span = body.span;
                let leaves = crate::check::always_returns(body);
                let inner = std::mem::replace(body, Block { stmts: Vec::new(), span });
                body.stmts.extend(before.iter().zip(decreases.iter()).map(|(n, d)| bind(n, Type::I64, d.clone())));
                body.stmts.push(Stmt { kind: StmtKind::Block(inner), span });
                if !leaves {
                    body.stmts.push(end(decreases[0].span));
                }
            }
            StmtKind::If { then_block, else_block, .. } => {
                loops(then_block, temps, errors);
                if let Some(b) = else_block {
                    loops(b, temps, errors);
                }
            }
            StmtKind::Match { arms, .. } => arms.iter_mut().for_each(|a| loops(&mut a.body, temps, errors)),
            StmtKind::Block(b) => loops(b, temps, errors),
            _ => {}
        }
    }
}

/// Puts `end` before every `continue` of the loop with this body.
fn continues(b: &mut Block, end: &dyn Fn(Span) -> Stmt) {
    let mut i = 0;
    while i < b.stmts.len() {
        let span = b.stmts[i].span;
        let inside = |e: &mut Expr| {
            expr(e, &mut |e| {
                if let ExprKind::Value(b) = &mut e.kind {
                    continues(b, end);
                }
            })
        };
        match &mut b.stmts[i].kind {
            StmtKind::Continue => {
                b.stmts.insert(i, end(span));
                i += 1;
            }
            StmtKind::If { cond, then_block, else_block } => {
                inside(cond);
                continues(then_block, end);
                if let Some(b) = else_block {
                    continues(b, end);
                }
            }
            StmtKind::Match { scrutinee, arms } => {
                inside(scrutinee);
                arms.iter_mut().for_each(|a| continues(&mut a.body, end));
            }
            StmtKind::Block(b) => continues(b, end),
            StmtKind::While { cond: e, .. } | StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => inside(e),
            StmtKind::Assign { target, value } => {
                inside(target);
                inside(value);
            }
            StmtKind::Return(None) | StmtKind::Break => {}
        }
        i += 1;
    }
}

fn expr(e: &mut Expr, see: &mut dyn FnMut(&mut Expr)) {
    e.children_mut().into_iter().for_each(|x| expr(x, see));
    see(e);
}

/// Shows every expression in a block, parts before the whole.
pub fn block(b: &mut Block, see: &mut dyn FnMut(&mut Expr)) {
    fn deep(e: &mut Expr, see: &mut dyn FnMut(&mut Expr)) {
        match &mut e.kind {
            ExprKind::Closure(c) => block(&mut c.body, see),
            ExprKind::Value(b) => block(b, see),
            _ => {}
        }
        e.children_mut().into_iter().for_each(|x| deep(x, see));
        see(e);
    }
    for s in &mut b.stmts {
        match &mut s.kind {
            StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => deep(e, see),
            StmtKind::Assign { target, value } => {
                deep(target, see);
                deep(value, see);
            }
            StmtKind::If { cond, then_block, else_block } => {
                deep(cond, see);
                block(then_block, see);
                if let Some(b) = else_block {
                    block(b, see);
                }
            }
            StmtKind::While { cond, invariants, body, .. } => {
                deep(cond, see);
                invariants.iter_mut().for_each(|e| deep(e, see));
                block(body, see);
            }
            StmtKind::Match { scrutinee, arms } => {
                deep(scrutinee, see);
                arms.iter_mut().for_each(|a| block(&mut a.body, see));
            }
            StmtKind::Block(b) => block(b, see),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}
