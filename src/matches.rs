//! C for a `match` whose arms are tried one after the other, because a `switch` cannot do what
//! they ask for: a guard.
//!
//! Each arm is an `if`, and the one that ran jumps behind the last. A pattern only looks at the
//! value. So does a guard, which gets what the pattern binds without owning any of it: where it
//! is false, everything is as it was. Only then do the variables of the arm take their parts.

use super::*;

/// A variable that a pattern binds.
struct Bound {
    name: String,
    ty: Type,
    /// C for the part of the value, from the value on.
    part: String,
    /// It can be taken out of a value that nothing else sees.
    moves: bool,
}

/// Whether the arms are what `CGen::stmt_into_inner` does with a `switch` or a row of `if`s.
pub(super) fn is_switch(arms: &[MatchArm]) -> bool {
    arms.iter().all(|a| a.guard().is_none())
}

impl<'a> CGen<'a> {
    /// The value of the pattern `e`, a text or a number, is what is at `v`.
    fn is_equal(&self, e: &Expr, v: &str) -> Result<String, String> {
        if let ExprKind::Str(s) = &e.kind {
            return Ok(format!("(({v}).len == {0} && krait_cmp(({v}).ptr, {1}, {0}) == 0)", s.len(), c_string(s)));
        }
        let number = const_label(e).ok_or_else(|| format!("internal: no constant in a pattern (line {})", e.span.line))?;
        Ok(format!("(int64_t)({v}) == (int64_t)({number})"))
    }

    /// What has to hold for the value at `v`, of type `t`, to have the shape of `p`.
    fn fits(&mut self, p: &Pattern, v: &str, t: &Type, all: &mut Vec<String>) -> Result<(), String> {
        match p {
            Pattern::Wildcard => {}
            Pattern::Lit(e) => all.push(self.is_equal(e, v)?),
            Pattern::Variant { variant, .. } => all.push(format!("({v}).tag == krait_tag_{}_{}", mangle(&t.to_string()), mangle(variant))),
            Pattern::Or(alts) => {
                let mut any = Vec::new();
                for alt in alts {
                    let mut one = Vec::new();
                    self.fits(alt, v, t, &mut one)?;
                    if one.is_empty() {
                        return Ok(());
                    }
                    any.push(format!("({})", one.join(" && ")));
                }
                all.push(format!("({})", any.join(" || ")));
            }
        }
        Ok(())
    }

    /// The variables that `p` binds of a value of type `t`, which is at `v`.
    fn bound(&mut self, p: &Pattern, v: &str, t: &Type, out: &mut Vec<Bound>) {
        let Pattern::Variant { variant, bindings, .. } = p else { return };
        let of = t.to_string();
        let payload = self.enums.get(&of).and_then(|vs| vs.iter().find(|(n, _)| n == variant)).map(|(_, p)| p.clone()).unwrap_or_default();
        for (j, (name, ty)) in bindings.iter().zip(payload).enumerate().filter(|(_, (n, _))| *n != "_") {
            let part = self.payload_at(v, &of, variant, j, &ty);
            out.push(Bound { name: name.clone(), moves: !self.is_boxed(&of, variant, j), ty, part });
        }
    }

    /// `match scrutinee { arms }`, for a value of type `st` that `scrut` is C for.
    pub(super) fn match_in_turn(&mut self, scrut: &str, st: &Type, arms: &'a [MatchArm], out: &mut String) -> Result<(), String> {
        let value = format!("__m_{}", self.match_counter);
        let done = format!("__krait_matched_{}", self.match_counter);
        // Nothing else sees a value without a name, so what an arm binds moves out of it.
        let unnamed = scrut.strip_prefix("__t_").is_some_and(|n| n.bytes().all(|c| c.is_ascii_digit()));
        let _ = writeln!(out, "        {{\n            {} {} = {};", self.reg.ctype(st), value, scrut);
        let (mut jumps, mut open) = (false, true);
        for arm in arms {
            for way in &arm.pattern.ways() {
                if !open {
                    break;
                }
                let mut all = Vec::new();
                self.fits(way, &value, st, &mut all)?;
                open = !all.is_empty() || arm.guard().is_some();
                let _ = writeln!(out, "        if ({}) {{", if all.is_empty() { "1".to_string() } else { all.join(" && ") });
                if let Some(guard) = arm.guard() {
                    let mut views = Vec::new();
                    self.bound(way, &value, st, &mut views);
                    self.guard(guard, &arm.body.stmts[0], &views, out)?;
                }
                self.push_scope();
                // The arm takes from the value itself what it can have.
                let mut parts = Vec::new();
                self.bound(way, if unnamed { scrut } else { &value }, st, &mut parts);
                for b in parts {
                    let ct = self.reg.ctype(&b.ty);
                    let init = match self.clone_fn(&b.ty)? {
                        Some(_) if unnamed && b.moves => moved(&ct, &b.part),
                        Some(copy) => format!("{}({})", copy, b.part),
                        None => b.part,
                    };
                    self.hide(&b.name, out);
                    let _ = writeln!(out, "            {} v_{}{} = {};", ct, b.name, self.owner(&b.ty)?, init);
                    self.declare_local(&b.name, b.ty);
                }
                // The body may declare the names again.
                out.push_str("            {\n");
                self.block_into_inline(&arm.body, out)?;
                out.push_str("            }\n");
                if !crate::check::always_returns(&arm.body) {
                    self.emit_scope_end(out, "            ")?;
                    let _ = writeln!(out, "            goto {};", done);
                    jumps = true;
                }
                self.pop_scope();
                if arm.guard().is_some() {
                    out.push_str("        }\n");
                }
                out.push_str("        }\n");
            }
        }
        if open {
            // The checker has seen an arm for every value.
            out.push_str("        __builtin_trap();\n");
        }
        if jumps {
            let _ = writeln!(out, "        {}: ;", done);
        }
        out.push_str("        }\n");
        Ok(())
    }

    /// Looks whether the guard `e` holds, for what the pattern binds, and opens the `if` for that.
    fn guard(&mut self, e: &'a Expr, s: &'a Stmt, views: &[Bound], out: &mut String) -> Result<(), String> {
        self.push_scope();
        out.push_str("            bool __g;\n            {\n");
        for b in views {
            let _ = writeln!(out, "            {0} v_{1} = {2}; (void)v_{1};", self.reg.ctype(&b.ty), b.name, b.part);
            self.declare_local(&b.name, b.ty.clone());
        }
        // Its temporaries are gone before the arm begins, or the next one.
        self.hoist_stack.push(HoistFrame::default());
        let outer = (std::mem::replace(&mut self.hoist_enabled, true), self.current.replace(s), std::mem::take(&mut self.takes));
        let code = self.expr(e, Some(&Type::Bool));
        (self.hoist_enabled, self.current, self.takes) = outer;
        let frame = self.hoist_stack.pop().unwrap();
        let code = code?;
        for t in &frame.decls {
            let _ = writeln!(out, "            {}", t.declared());
        }
        let _ = writeln!(out, "            __g = {};", code);
        for drop in frame.drops.iter().rev() {
            let _ = writeln!(out, "            {}", drop);
        }
        out.push_str("            }\n            if (__g) {\n");
        // Nothing here owns what it shows.
        self.pop_scope();
        Ok(())
    }
}
