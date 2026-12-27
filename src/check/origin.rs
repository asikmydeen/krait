//! A shared result borrows from the only parameter of a plain, direct function.
//! Calls are bound with let or forwarded by return. Those two sites retain the
//! origin; all other expression contexts would erase it.
use super::*;

#[derive(Clone)]
pub(super) struct Origin {
    pub root: String,
    pub parameter: bool,
}

pub(super) fn signature(f: &FnDecl) -> bool {
    matches!(&f.ret, Type::Ref(inner, false) if inner.is_numeric() || **inner == Type::Bool)
        && matches!(&f.params[..], [(_, Type::Ref(_, false))])
        && !f.is_extern && f.foreign.is_none() && !f.is_async
        && f.requires.is_empty() && f.ensures.is_empty()
        && f.name != "main" && f.params[0].0 != "self"
}

impl FnCtx<'_> {
    pub(super) fn view_call(&self, e: &Expr) -> bool {
        matches!(&e.kind, ExprKind::Call(f, _) if self.lookup(f).is_none()
            && self.decls.get(f).is_some_and(|f| signature(f)))
    }

    /// Roots and inline record fields have stable addresses. Indexed storage,
    /// temporary coercions (including dyn), and fields that themselves hold a
    /// reference need other origin rules.
    fn stable_place(&self, e: &Expr) -> Option<(Origin, Type)> {
        match &e.kind {
            ExprKind::Var(n) => {
                let v = self.lookup(n)?;
                let (origin, ty) = match &v.ty {
                    Type::Ref(t, false) => (v.origin.clone()?, (**t).clone()),
                    Type::Ref(_, true) => return None,
                    t => (Origin { root: n.clone(), parameter: false }, t.clone()),
                };
                Some((origin, ty))
            }
            ExprKind::Field(base, field) => {
                let (origin, t) = self.stable_place(base)?;
                let Type::Named(name) = t else { return None };
                let field = &self.checked.structs.get(&name)?.iter().find(|(n, _)| n == field)?.1;
                if matches!(field, Type::Ref(..)) { return None; }
                Some((origin, field.clone()))
            }
            _ => None,
        }
    }

    pub(super) fn shared_origin(&self, value: &Expr) -> Option<(Origin, Type)> {
        match &value.kind {
            ExprKind::Borrow(place, false) => self.stable_place(place),
            ExprKind::Var(n) if self.lookup(n).is_some_and(|v| matches!(v.ty, Type::Ref(_, false))) => self.stable_place(value),
            ExprKind::Call(f, args) if self.view_call(value) => {
                let [arg] = &args[..] else { return None };
                let decl = self.decls[f];
                let (origin, actual) = self.shared_origin(arg)?;
                if type_contains(&actual, &self.checked.structs, &self.checked.enums,
                    &|t| matches!(t, Type::Ref(..) | Type::Fn(..) | Type::Dyn(_))) { return None; }
                if decl.params[0].1 != Type::Ref(Box::new(actual), false) { return None; }
                let Type::Ref(inner, _) = &decl.ret else { return None };
                Some((origin, (**inner).clone()))
            }
            _ => None,
        }
    }
}
