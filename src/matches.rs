//! C for a `match` whose arms are tried one after the other, because a `switch` cannot do what
//! they ask for: a guard, a range, a name for the whole value, or a pattern in a pattern.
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

/// The place and the type of what a value at `v` of type `t` shows, if that is a reference.
fn shown(v: &str, t: &Type) -> (String, Type) {
    if let Type::Ref(t, _) = t { (format!("*({v})"), (**t).clone()) } else { (v.to_string(), t.clone()) }
}

/// Whether the arms, for a value of type `t`, are what `CGen::stmt_into_inner` does with a `switch`
/// or a row of `if`s.
pub(super) fn is_switch(arms: &[MatchArm], t: &Type, checked: &Checked) -> bool {
    let of = if let Type::Ref(t, _) = t { t } else { t };
    let whole = match of {
        Type::Unit | Type::Tuple(_) => true,
        Type::Named(n) => checked.structs.contains_key(n),
        _ => false,
    };
    // A `default` has the last word wherever it stands, and there can only be one.
    let last = arms.len().saturating_sub(1);
    let in_order = |i: usize, p: &Pattern| !p.takes_all() || i == last && matches!(p, Pattern::Wildcard);
    !whole && arms.iter().enumerate().all(|(i, a)| a.guard().is_none() && a.pattern.is_flat() && in_order(i, &a.pattern))
}

impl<'a> CGen<'a> {
    /// The value of the pattern `e`, a text or a number, is what is at `v`.
    fn is_equal(&self, e: &Expr, v: &str) -> Result<String, String> {
        if let ExprKind::Str(s) = &e.kind {
            return Ok(format!("(({v}).len == {0} && saanru_cmp(({v}).ptr, {1}, {0}) == 0)", s.len(), c_string(s)));
        }
        let number = const_label(e).ok_or_else(|| format!("internal: no constant in a pattern (line {})", e.span.line))?;
        Ok(format!("(int64_t)({v}) == (int64_t)({number})"))
    }

    /// What has to hold for the value at `v`, of type `t`, to have the shape of `p`.
    fn fits(&mut self, p: &Pattern, v: &str, t: &Type, all: &mut Vec<String>) -> Result<(), String> {
        let (v, t) = (&shown(v, t).0, &shown(v, t).1);
        match p {
            Pattern::Wildcard | Pattern::Name(_, None) => {}
            Pattern::Name(_, Some(p)) => self.fits(p, v, t, all)?,
            Pattern::Lit(e) => all.push(self.is_equal(e, v)?),
            Pattern::Range { .. } => {
                let (low, high) = p.numbers().unwrap_or_default();
                let ct = if *t == Type::U64 { "uint64_t" } else { "int64_t" };
                // One that every value of the type passes would be a warning.
                let (least, most) = crate::check::int_type_range(t).unwrap_or((i64::MIN.into(), i64::MAX.into()));
                all.extend(low.filter(|n| *n > least).map(|n| format!("({ct})({v}) >= ({ct})({})", c_int(n))));
                all.extend(high.filter(|n| *n < most).map(|n| format!("({ct})({v}) <= ({ct})({})", c_int(n))));
            }
            Pattern::Variant { variant, .. } => {
                all.push(format!("({v}).tag == saanru_tag_{}_{}", mangle(&t.to_string()), mangle(variant)));
                for (p, at, t) in self.inside(p, v, t) {
                    self.fits(p, &at, &t, all)?;
                }
            }
            Pattern::Struct { .. } | Pattern::Tuple(_) => {
                for (p, at, t) in self.inside(p, v, t) {
                    self.fits(p, &at, &t, all)?;
                }
            }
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

    /// The patterns in `p` for a value of type `t` at `v`, each with the place and the type of its part.
    fn inside<'p>(&mut self, p: &'p Pattern, v: &str, t: &Type) -> Vec<(&'p Pattern, String, Type)> {
        let (v, t) = shown(v, t);
        match (p, &t) {
            (Pattern::Variant { variant, parts, .. }, Type::Named(of)) => {
                let payload = self.enums.get(of).and_then(|vs| vs.iter().find(|(n, _)| n == variant)).map(|(_, p)| p.clone()).unwrap_or_default();
                parts.iter().zip(payload).enumerate().map(|(j, (p, t))| (p, self.payload_at(&format!("({v})"), of, variant, j, &t), t)).collect()
            }
            (Pattern::Struct { fields, .. }, Type::Named(of)) => {
                let raw = if self.extern_structs.contains(of) { "" } else { "v_" };
                let known = self.checked.structs.get(of);
                let ty = |f: &str| known.and_then(|fs| fs.iter().find(|(g, _)| g == f)).map_or(Type::Never, |(_, t)| t.clone());
                fields.iter().map(|(f, p)| (p, format!("({v}).{raw}{f}"), ty(f))).collect()
            }
            (Pattern::Tuple(parts), Type::Tuple(ts)) => parts.iter().zip(ts).enumerate().map(|(i, (p, t))| (p, format!("({v}).f{i}"), t.clone())).collect(),
            _ => Vec::new(),
        }
    }

    /// The variables that `p` binds of a value of type `t`, which is at `v`, and `moves` if
    /// that can be taken from there.
    fn bound(&mut self, p: &Pattern, v: &str, t: &Type, moves: bool, out: &mut Vec<Bound>) {
        match p {
            Pattern::Name(name, inside) => {
                // The whole and a part of it: each gets a copy.
                let moves = moves && inside.as_ref().is_none_or(|p| p.binding_names().is_empty());
                out.push(Bound { name: name.clone(), ty: t.clone(), part: v.to_string(), moves });
                if let Some(p) = inside {
                    self.bound(p, v, t, moves, out);
                }
            }
            Pattern::Variant { .. } | Pattern::Struct { .. } | Pattern::Tuple(_) => {
                for (j, (inside, part, ty)) in self.inside(p, v, t).into_iter().enumerate() {
                    // What is behind a reference or a counted pointer stays there.
                    let boxed = matches!((p, t), (Pattern::Variant { variant, .. }, Type::Named(of)) if self.is_boxed(of, variant, j));
                    self.bound(inside, &part, &ty, moves && !boxed && !matches!(t, Type::Ref(..)), out);
                }
            }
            // `Pattern::ways` leaves only alternatives without names.
            Pattern::Wildcard | Pattern::Lit(_) | Pattern::Range { .. } | Pattern::Or(_) => {}
        }
    }

    /// `match scrutinee { arms }`, for a value of type `st` that `scrut` is C for.
    pub(super) fn match_in_turn(&mut self, scrut: &str, st: &Type, arms: &'a [MatchArm], out: &mut String) -> Result<(), String> {
        let value = format!("__m_{}", self.match_counter);
        let done = format!("__saanru_matched_{}", self.match_counter);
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
                    self.bound(way, &value, st, false, &mut views);
                    self.guard(guard, &arm.body.stmts[0], &views, out)?;
                }
                self.push_scope();
                // The arm takes from the value itself what it can have.
                let mut parts = Vec::new();
                self.bound(way, if unnamed { scrut } else { &value }, st, unnamed, &mut parts);
                for b in parts {
                    let ct = self.reg.ctype(&b.ty);
                    let init = match self.clone_fn(&b.ty)? {
                        Some(_) if b.moves => moved(&ct, &b.part),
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
