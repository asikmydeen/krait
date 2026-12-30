//! `f"{name}: {n:>5}"` and `a + b`, which make one new text of others.

use super::*;
use crate::ast::{JOIN, SHOW};
use crate::text::{Layout, Side};

impl FnCtx<'_> {
    /// `JOIN` or `ADD` with these arguments.
    pub(super) fn joined(&mut self, args: &[Expr]) -> Type {
        for a in args {
            match &a.kind {
                // Of a text without a layout nothing has to be made.
                ExprKind::Call(name, shown) if name == SHOW => {
                    if matches!(self.shown(shown), Type::Str | Type::String) && shown.len() == 1 {
                        self.rewrites.insert(a as *const Expr as usize, Rewrite::Bare);
                    }
                }
                _ => {
                    self.place_expr(a);
                }
            }
        }
        Type::String
    }

    /// `SHOW` with these arguments. Gives the type of the value.
    pub(super) fn shown(&mut self, args: &[Expr]) -> Type {
        let mut types = vec![self.place_expr(&args[0])];
        if let (Type::Foreign(lang), Some(Expr { kind: ExprKind::Str(text), span })) = (&types[0], args.get(1)) {
            // Its text is not for us to take apart.
            if text.contains('.') || text.starts_with('0') {
                self.err(*span, format!("only {} knows whether this is a number; write `let x: f64 = {};`, and then `{{x:{}}}`", lang.name(), expr_source(&args[0]), text));
                return Type::Never;
            }
        }
        self.show_objects(&args[..1], &mut types);
        self.check_shown("f\"...\"", &args[..1], &types);
        let t = match types.remove(0) {
            Type::Ref(t, _) => *t,
            t => t,
        };
        let Some(Expr { kind: ExprKind::Str(text), span }) = args.get(1) else { return t };
        let (Some(layout), false) = (Layout::parse(text), t == Type::Never) else { return t };
        let is_text = matches!(t, Type::Str | Type::String | Type::CStr);
        match layout.most {
            Some(_) if !is_text && !t.is_float() => {
                self.err(*span, format!("`:{}` asks for decimals, which a value of type `{}` does not have; leave out what is behind the point", text, pinned(&t)));
            }
            Some(n) if n > 100 && t.is_float() => self.err(*span, format!("{} decimals, but 0 to 100 are possible", n)),
            _ => {}
        }
        if layout.side == Side::Zeros && !t.is_numeric() {
            self.err(*span, format!("`:{}` puts zeros in front of a number, and this is a `{}`; write `:0>{}`", text, t, &text[1..]));
        }
        t
    }

    /// What reads like a layout in the literal template of a `format`, and is none, as `{:?}`.
    pub(super) fn check_layouts(&mut self, template: &Expr) {
        let ExprKind::Str(text) = &template.kind else { return };
        for part in text.replace("{{", "").split("{:").skip(1) {
            let layout = part.split('}').next().filter(|l| l.len() < part.len() && !l.contains(['{', '"', '\'', ' ', '\n']));
            if let Some(layout) = layout.filter(|l| Layout::parse(l).is_none()) {
                self.err(template.span, crate::parser::no_layout(layout));
            }
        }
    }

    /// Whether `target = value` adds texts to what is at `target`, which then stays where it is.
    pub(super) fn appends(&self, target: &Expr, value: &Expr) -> bool {
        fn first(e: &Expr) -> &Expr {
            match &e.kind {
                ExprKind::Binary(BinOp::Add, l, _) => first(l),
                ExprKind::Call(name, args) if name == JOIN => match args.first().map(|a| &a.kind) {
                    Some(ExprKind::Call(name, shown)) if name == SHOW && shown.len() == 1 => &shown[0],
                    _ => e,
                },
                _ => e,
            }
        }
        // Whatever else the new text is made of may neither read the old one nor choose another place.
        fn once<'e>(e: &'e Expr, names: &[String], out: &mut Vec<&'e str>) -> bool {
            match &e.kind {
                ExprKind::Var(n) => {
                    out.push(n);
                    true
                }
                ExprKind::Field(x, _) => once(x, names, out),
                ExprKind::Index(x, i) => once(x, names, out) && once(i, names, out),
                ExprKind::Int(_) => true,
                _ => false,
            }
        }
        let place = first(value);
        let (mut used, mut names, mut changed) = (Vec::new(), Vec::new(), Vec::new());
        collect_expr_names(value, &mut names);
        self.checked.writes(value, &mut changed);
        expr_source(target) == expr_source(place)
            && !self.checked.fns.contains_key("str_push")
            && self.lookup("str_push").is_none()
            && once(place, &names, &mut used)
            && root_name(place).is_some_and(|root| names.iter().filter(|n| *n == root).count() == 1)
            && !used.iter().any(|n| changed.iter().any(|c| c == n))
    }
}

/// `text` as it is written in an `f"..."`, without the quotes.
pub(super) fn in_quotes(text: &str) -> String {
    let shown = format!("{:?}", text);
    shown[1..shown.len() - 1].replace('{', "{{").replace('}', "}}")
}

/// `{e}`, or what that shows if it is written there.
pub(super) fn in_text(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Str(text) => in_quotes(text),
        ExprKind::Int(n) => n.to_string(),
        _ => format!("{{{}}}", expr_source(e)),
    }
}

/// A text with the values in it, `f"a{x}"`, for `a + b`.
pub(super) fn template(parts: &[&Expr]) -> String {
    format!("f\"{}\"", parts.iter().map(|p| in_text(p)).collect::<String>())
}
