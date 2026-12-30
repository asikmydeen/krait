//! What the arms of a `match` say about values: guards.

use super::*;

impl FnCtx<'_> {
    /// The condition behind a pattern. Where it is false another arm has its turn, with the same
    /// value, so nothing may have changed and nothing may be gone.
    pub(super) fn guard(&mut self, e: &Expr) {
        let before = self.scopes.clone();
        let t = self.condition(e);
        if t != Type::Bool && t != Type::Never {
            self.err(e.span, format!("a guard must be bool, found `{}`", t));
        }
        let mut changed = Vec::new();
        self.checked.writes_in(e, &self.steady, &mut Vec::new(), &mut changed);
        self.closure_writes(e, &mut changed);
        if let Some(name) = changed.first() {
            self.err(e.span, format!("a guard only looks at values, and this one changes `{}`; do that in the arm", name));
        }
        let gone = before.iter().zip(&self.scopes).find_map(|(a, b)| {
            let mut lost: Vec<(&String, Span)> = a.iter().filter(|(_, v)| v.moved.is_none()).filter_map(|(n, _)| Some((n, b.get(n)?.moved?))).collect();
            lost.sort_by_key(|(_, at)| (at.line, at.col));
            lost.first().map(|(n, at)| (n.to_string(), *at))
        });
        if let Some((name, at)) = gone {
            self.err(at, format!("a guard only looks at values, and this one gives `{0}` away; lend it with `&{0}`, or give `{0}.clone()`", name));
        }
        self.scopes = before;
    }

    /// What closures in `e` write to that is declared outside of them.
    fn closure_writes(&self, e: &Expr, out: &mut Vec<String>) {
        if let ExprKind::Closure(cl) = &e.kind {
            out.extend(self.writes.get(&cl.span).into_iter().flatten().cloned());
        }
        e.children().into_iter().for_each(|x| self.closure_writes(x, out));
    }
}
