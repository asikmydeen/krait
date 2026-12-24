//! Recognize a small language of substitutions. The ordinary call checker
//! performs substitution and proves preconditions at each use.
use super::{BinOp, Expr, FnDecl, Type, UnOp, E, S};

fn term(e: &Expr, base: &str) -> bool {
    match &e.kind {
        E::Int(_) | E::Var(_) => true,
        E::Unary(UnOp::Neg, a) => term(a, base),
        E::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, a, b) => term(a, base) && term(b, base),
        E::Call(name, args) => name == base && args.iter().all(|a| term(a, base)),
        _ => false,
    }
}

pub(super) fn target<'a>(f: &'a FnDecl, base: Option<&FnDecl>) -> Option<&'a str> {
    let base = base?;
    if base.params.is_empty()
        || f.params
            .iter()
            .chain(&base.params)
            .any(|(_, t)| *t != Type::I64)
    {
        return None;
    }
    let [stmt] = f.body.stmts.as_slice() else {
        return None;
    };
    let S::Return(Some(expr)) = &stmt.kind else {
        return None;
    };
    let E::Call(name, _) = &expr.kind else {
        return None;
    };
    term(expr, &base.name).then_some(name)
}
