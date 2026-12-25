//! Objects of Python and JavaScript, which have the types `Py` and `Js`. A program uses
//! them with the syntax for its own values. Here that becomes a call of an operation of
//! the language: `a.b(c)` is `py.method(a, "b", c as Py)` from then on, so that later
//! stages see a call that can do anything, and conversions where they happen.

use super::*;

/// A generic type of the standard library, with its arguments as they are inside of it.
pub enum Known {
    Vec(Type),
    Map(Type, Type),
    Set(Type),
    Maybe(Type),
    /// Of a `Result`, whose error is a `String`: the value.
    Result(Type),
}

impl Checked {
    pub fn known(&self, t: &Type) -> Option<Known> {
        let Type::Named(n) = t else { return None };
        let (base, ts) = self.specialized.get(n)?;
        let part = |i: usize| self.expanded(&ts[i]);
        Some(match base.strip_prefix("std::")? {
            "vec::Vec" => Known::Vec(part(0)),
            "map::Map" => Known::Map(part(0), part(1)),
            "set::Set" => Known::Set(part(0)),
            "result::Maybe" => Known::Maybe(part(0)),
            "result::Result" => Known::Result(part(0)),
            _ => return None,
        })
    }

    /// `t` with the names of the generic types that it is written with.
    fn expanded(&self, t: &Type) -> Type {
        match t {
            Type::App(base, ts) if !crate::mono::is_builtin_generic(base) => {
                let ts: Vec<Type> = ts.iter().map(|t| self.expanded(t)).collect();
                Type::Named(crate::mono::spec_name(base, &ts))
            }
            Type::App(base, ts) => Type::App(base.clone(), ts.iter().map(|t| self.expanded(t)).collect()),
            Type::Tuple(ts) => Type::Tuple(ts.iter().map(|t| self.expanded(t)).collect()),
            Type::Array(t, n) => Type::Array(Box::new(self.expanded(t)), *n),
            Type::Fn(ps, r) => Type::Fn(ps.iter().map(|t| self.expanded(t)).collect(), Box::new(self.expanded(r))),
            t => t.clone(),
        }
    }

    /// Whether Rust can have the parameters and the result of `f`; what it cannot have.
    pub(super) fn fits_rust(&self, f: &FnDecl) -> Result<(), String> {
        let theirs = |t: &Type| matches!(t, Type::Named(n) if self.opaque.contains_key(n));
        let holds = |t: &Type| !theirs(t) && type_contains(t, &self.structs, &self.enums, &theirs);
        let lent = |t: &Type| format!("a `{t}` with a value of Rust in it cannot be lent; lend that value alone, or give the whole away");
        for (_, t) in &f.params {
            let changed = |t: &Type| t.is_numeric() || matches!(t, Type::Bool | Type::String | Type::Named(_));
            match t {
                Type::Ref(x, false) if holds(x) && !matches!(self.known(x), Some(Known::Vec(x)) if theirs(&x)) => {
                    return Err(lent(x));
                }
                Type::Ref(x, true) if !changed(x) => return Err(format!("Rust cannot change a `{x}` where it is; take the value and return a new one")),
                Type::Ref(x, _) if **x == Type::Str => {}
                Type::Ref(x, _) => self.has_rust(x, &mut Vec::new())?,
                Type::Str => {}
                Type::Fn(params, ret) => {
                    for t in params {
                        match t {
                            Type::Str => {}
                            Type::Ref(x, _) if theirs(x) => {}
                            Type::Ref(x, true) => return Err(format!("a function that Rust calls cannot change a `{x}` where it is; return the new value")),
                            Type::Ref(x, _) if holds(x) => return Err(lent(x)),
                            Type::Ref(x, _) => self.has_rust(x, &mut Vec::new())?,
                            t => self.has_rust(t, &mut Vec::new())?,
                        }
                    }
                    self.has_rust(ret, &mut Vec::new())?;
                }
                t => self.has_rust(t, &mut Vec::new())?,
            }
        }
        match &f.ret {
            Type::Str | Type::Ref(..) => Err(format!("a `{}` does not own what Rust returns; return the value, such as a `String`", f.ret)),
            t => self.has_rust(t, &mut Vec::new()),
        }
    }

    fn has_rust(&self, t: &Type, seen: &mut Vec<String>) -> Result<(), String> {
        let none = |hint: &str| Err(format!("a `{t}` has no counterpart in Rust{hint}"));
        match t {
            t if t.is_numeric() => Ok(()),
            Type::Bool | Type::String | Type::Unit => Ok(()),
            Type::Array(x, _) => self.has_rust(x, seen),
            Type::Tuple(ts) if ts.len() > 6 => none("; six values are the most in a tuple"),
            Type::Tuple(ts) => ts.iter().try_for_each(|t| self.has_rust(t, seen)),
            Type::App(..) => none("; take a `Vec`"),
            Type::Str => none(" here; take a `String`"),
            Type::Fn(..) => none(" here; only a parameter can be a function"),
            Type::Named(n) => match self.known(t) {
                Some(Known::Vec(x) | Known::Set(x) | Known::Maybe(x) | Known::Result(x)) => self.has_rust(&x, seen),
                Some(Known::Map(k, x)) => self.has_rust(&k, seen).and_then(|_| self.has_rust(&x, seen)),
                None => {
                    if let Some(c) = self.opaque.get(n) {
                        return if c.rust.is_some() { Ok(()) } else { none(": only C knows what is in it") };
                    }
                    if seen.contains(n) {
                        return none(", because it contains itself");
                    }
                    seen.push(n.clone());
                    let fields = self.structs.get(n).into_iter().flatten().map(|(_, t)| t);
                    let values = self.enums.get(n).into_iter().flatten().flat_map(|(_, p)| p);
                    fields.chain(values).try_for_each(|t| self.has_rust(t, seen))?;
                    seen.pop();
                    Ok(())
                }
            },
            _ => none(""),
        }
    }
}

/// What a `for` loop goes through, and where it stops: see `desugar_for`.
const LOOP: &str = "__for_arr";
const LOOP_ENDS: [&str; 2] = ["__for_i", "__for_end"];

fn address(e: &Expr) -> usize {
    e as *const Expr as usize
}

/// The value of an argument, without the name it may have.
fn value_of(a: &Expr) -> &Expr {
    match &a.kind {
        ExprKind::StructLit(n, _, fields) if n == NAMED && fields.len() == 1 => &fields[0].1,
        _ => a,
    }
}

impl FnCtx<'_> {
    /// `e` is the operation `what`, which gives an object.
    pub(super) fn object_op(&mut self, e: &Expr, lang: Lang, what: &str) -> Type {
        self.ops.insert(address(e), lang.op(what));
        Type::Foreign(lang)
    }

    /// The operation `what` on the value of `e` goes around it.
    fn around_object(&mut self, e: &Expr, lang: Lang, what: &str) {
        self.rewrites.insert(address(e), Rewrite::Around(lang.op(what)));
    }

    /// `f(args)`, where `f` is an object, or `x.method(args)`.
    pub(super) fn object_call(&mut self, e: &Expr, lang: Lang, method: Option<&str>, args: &[Expr]) -> Type {
        self.hand_over(lang, args);
        let what = match method {
            Some("await") if args.is_empty() => "await",
            Some("new") if lang == Lang::Js => "new",
            Some(_) => "method",
            None => "call",
        };
        self.object_op(e, lang, what)
    }

    /// Checks what an operation gets. It only looks at that, so nothing moves.
    pub(super) fn hand_over(&mut self, lang: Lang, args: &[Expr]) {
        for a in args.iter().map(value_of) {
            let t = self.handed(a);
            self.into_object(a, &t, lang);
        }
    }

    /// The type of the value in `a`, or in the place that `a` lends.
    pub(super) fn handed(&mut self, a: &Expr) -> Type {
        let ExprKind::Borrow(place, mutable) = &a.kind else { return self.place_expr(a) };
        let t = self.place_expr(place);
        if *mutable {
            self.require_mutable_root(place);
            if self.lent_numbers(&t).is_none() && t != Type::Never {
                self.err(a.span, format!("only the numbers in a `Vec` can be lent as `&mut` to another language, found `{}`", t));
            }
        }
        t
    }

    /// What `&v` lends to another language without a copy: the numbers in a `Vec`.
    fn lent_numbers(&self, t: &Type) -> Option<Type> {
        self.element(t).filter(Type::is_numeric).filter(|_| !matches!(t, Type::Array(..)))
    }

    /// Makes the value of `e`, which is a `t`, an object of `lang`.
    fn into_object(&mut self, e: &Expr, t: &Type, lang: Lang) -> Type {
        let object = Type::Foreign(lang);
        if *t == object || *t == Type::Never {
            return object;
        }
        if self.keeps_borrow(e, t) && !matches!(e.kind, ExprKind::Borrow(..)) {
            self.err(e.span, format!("{} may keep this, so it cannot use a borrow of a local", lang.name()));
        } else if let Err(why) = self.counterpart(t, lang, true) {
            self.err(e.span, why);
        } else {
            self.rewrites.insert(address(e), Rewrite::Cast(object.clone()));
        }
        object
    }

    /// The type of `e`, which is a `t`, where a `want` is wanted. When just one of the two
    /// is an object, the value is converted.
    pub(super) fn crossed(&mut self, e: &Expr, t: Type, want: &Type) -> Type {
        if !self.foreign || !matches!(t, Type::Foreign(_)) && !matches!(want, Type::Foreign(_)) {
            return t;
        }
        let want = self.known(want);
        let vague = type_contains(&want, &HashMap::new(), &HashMap::new(), &|t| matches!(t, Type::Never | Type::Open(_) | Type::Param(_)));
        match (&t, &want) {
            _ if vague || t == want => t,
            (Type::Foreign(lang), _) => {
                // A `str` is a view of text that somebody has to own.
                let want = if want == Type::Str { Type::String } else { want };
                if let Err(why) = self.counterpart(&want, *lang, false) {
                    self.err(e.span, why);
                    return Type::Never;
                }
                self.rewrites.insert(address(e), Rewrite::Cast(want.clone()));
                want
            }
            (_, Type::Foreign(lang)) => self.into_object(e, &t, *lang),
            _ => t,
        }
    }

    /// The type of a condition. What an object counts as is up to its language.
    pub(super) fn condition(&mut self, e: &Expr) -> Type {
        let t = self.expr(e);
        let Type::Foreign(lang) = t else { return t };
        self.around_object(e, lang, "truth");
        Type::Bool
    }

    /// Objects among what is printed show themselves, and so does an `extern type` that has
    /// a method for it.
    pub(super) fn show_objects(&mut self, args: &[Expr], types: &mut [Type]) {
        for (a, t) in args.iter().zip(types) {
            match t {
                Type::Foreign(lang) => self.around_object(a, *lang, "text"),
                Type::Named(n) if self.checked.opaque.contains_key(n) => {
                    let shown = format!("{n}::to_string");
                    let own = |f: &&FnDecl| f.ret == Type::String && matches!(&f.params[..], [(_, Type::Ref(x, false))] if **x == *t);
                    if self.decls.get(&shown).copied().filter(|f| own(&f)).is_none() {
                        continue;
                    }
                    self.rewrites.insert(address(a), Rewrite::Lent(shown));
                }
                _ => continue,
            }
            *t = Type::String;
        }
    }

    /// `a op b` with an object on one side, if there is one.
    pub(super) fn object_operator(&mut self, e: &Expr, l: (&Expr, &Type), r: (&Expr, &Type)) -> Option<Type> {
        let lang = match (l.1, r.1) {
            (Type::Foreign(lang), _) | (_, Type::Foreign(lang)) => *lang,
            _ => return None,
        };
        self.into_object(l.0, l.1, lang);
        self.into_object(r.0, r.1, lang);
        Some(self.object_op(e, lang, "binary"))
    }

    /// `let name = init;` in what a `for` loop is written as.
    pub(super) fn loop_over(&mut self, name: &str, init: &Expr, t: Type) -> Type {
        let Type::Foreign(lang) = t else { return t };
        if name == LOOP {
            self.around_object(init, lang, "iter");
        } else if LOOP_ENDS.contains(&name) {
            return self.crossed(init, t, &Type::I64);
        }
        t
    }

    /// `len(x)` of an object. In a loop it asks whether there is one more.
    pub(super) fn object_len(&mut self, e: &Expr, args: &[Expr]) -> Option<Type> {
        let [x] = args else { return None };
        let Type::Foreign(lang) = self.place_expr(x) else { return None };
        let more = matches!(&x.kind, ExprKind::Var(n) if n == LOOP);
        self.object_op(e, lang, if more { "more" } else { "len" });
        Some(Type::I64)
    }

    /// `x[key]`, or the next one in a loop.
    pub(super) fn object_item(&mut self, e: &Expr, lang: Lang, base: &Expr, key: &Expr) -> Type {
        if matches!(&base.kind, ExprKind::Var(n) if n == LOOP) {
            self.expr(key);
            return self.object_op(e, lang, "next");
        }
        self.hand_over(lang, std::slice::from_ref(key));
        self.object_op(e, lang, "item")
    }

    /// `x.name = value;` and `x[key] = value;` where `x` is an object. False for any other
    /// assignment, of which nothing is checked then.
    pub(super) fn object_assign(&mut self, target: &Expr, value: &Expr) -> bool {
        let (ExprKind::Field(base, _) | ExprKind::Index(base, _)) = &target.kind else { return false };
        let before = self.errors.len();
        let Type::Foreign(lang) = self.place_expr(base) else {
            self.errors.truncate(before);
            return false;
        };
        let what = if let ExprKind::Index(_, key) = &target.kind {
            self.hand_over(lang, std::slice::from_ref(key));
            "set_item"
        } else {
            "set"
        };
        self.hand_over(lang, std::slice::from_ref(value));
        self.object_op(target, lang, what);
        true
    }

    /// The type of a call that this module has written: `py.method(...)`. Its arguments are
    /// objects already.
    pub(super) fn object_builtin(&mut self, lang: Lang, what: &str, args: &[Expr]) -> Type {
        for a in args.iter().map(value_of) {
            self.place_expr(a);
        }
        match what {
            // The body of an `extern rust fn`.
            "call" if lang == Lang::Rust => self.ret.clone(),
            "truth" => Type::Bool,
            "text" => Type::String,
            "len" | "more" => Type::I64,
            "set" | "set_item" => Type::Unit,
            _ => Type::Foreign(lang),
        }
    }

    /// The type of `x as Py`, or of `object as T`, where `from` is the type of the operand.
    pub(super) fn object_cast(&mut self, e: &Expr, from: &Type, to: &Type) -> Type {
        let missing = match (from, to) {
            (Type::Never, _) => Ok(()),
            (_, Type::Foreign(_)) if from == to => Ok(()),
            (_, Type::Foreign(lang)) => self.counterpart(from, *lang, true),
            (Type::Foreign(lang), _) => self.counterpart(to, *lang, false),
            _ => Ok(()),
        };
        if let Err(why) = missing {
            self.err(e.span, why);
        }
        to.clone()
    }

    /// The type of `x?` when `x` is an object: what went wrong while getting it is the
    /// `Err`, with its text. The `Result` that stands for `x` is the second type recorded.
    pub(super) fn object_try(&mut self, e: &Expr, lang: Lang) -> Option<Type> {
        let ret = unnamed(&self.known(&self.ret), self.registry);
        let Type::App(base, targs) = &ret else { return None };
        if !is_std_enum(base, "Result") {
            return None;
        }
        if targs[1] != Type::String {
            let how = format!("bind it with a type first, `let r: Result<T, String> = ...;`, and convert the error with `std::result::map_err`, or return a `Result<_, String>`, found `{}`", targs[1]);
            self.err(e.span, format!("an error of {} is a `String`; {}", lang.name(), how));
            return Some(Type::Never);
        }
        let want = self.asked.get(&address(e)).map(|t| self.known(t));
        let good = want.filter(|t| *t != Type::Str && self.counterpart(t, lang, false).is_ok()).unwrap_or(Type::Foreign(lang));
        let step = Type::App(base.clone(), vec![unnamed(&good, self.registry), Type::String]);
        self.record(e.span, vec![ret, step]);
        Some(good)
    }

    /// Whether a value of type `t` has a counterpart in `lang`, to go there with `into`, else
    /// to come from there. Says what has none.
    fn counterpart(&self, t: &Type, lang: Lang, into: bool) -> Result<(), String> {
        // Only a conversion as a whole can fail, not a part of it.
        let good = if into { None } else { self.can_fail(t) };
        self.matches_object(good.as_ref().unwrap_or(t), lang, into, &mut Vec::new())
    }

    /// The `T` of a `Result<T, String>`.
    fn can_fail(&self, t: &Type) -> Option<Type> {
        match unnamed(t, self.registry) {
            Type::App(base, mut ts) if is_std_enum(&base, "Result") && ts[1] == Type::String => Some(ts.swap_remove(0)),
            _ => None,
        }
    }

    fn matches_object(&self, t: &Type, lang: Lang, into: bool, seen: &mut Vec<String>) -> Result<(), String> {
        let none = |hint: &str| Err(format!("a `{}` has no counterpart in {}{}", t, lang.name(), hint));
        match t {
            t if t.is_numeric() => Ok(()),
            Type::Bool | Type::String | Type::Unit | Type::Never | Type::Open(_) => Ok(()),
            Type::Str if into => Ok(()),
            Type::Str => none(": it cannot own text; take a `String`"),
            Type::Foreign(l) if *l == lang => Ok(()),
            Type::Foreign(_) => none("; give it a type of Krait in between, as in `let text: String = x;`"),
            Type::Array(x, _) | Type::Ref(x, _) => self.matches_object(x, lang, into, seen),
            Type::Tuple(ts) => ts.iter().try_for_each(|t| self.matches_object(t, lang, into, seen)),
            // An `Err` that it returns is raised there.
            Type::Fn(params, ret) if into => {
                params.iter().try_for_each(|t| self.matches_object(t, lang, false, seen))?;
                self.matches_object(&self.can_fail(ret).unwrap_or((**ret).clone()), lang, true, seen)
            }
            Type::Fn(..) => none("; keep the object, and call that"),
            Type::App(..) | Type::Named(_) => {
                if let Type::App(base, ts) = unnamed(t, self.registry) {
                    let known = ["std::vec::Vec", "std::map::Map", "std::set::Set", "std::result::Maybe"];
                    if base == "Buffer" || known.iter().any(|k| base.ends_with(k)) {
                        return ts.iter().try_for_each(|t| self.matches_object(t, lang, into, seen));
                    }
                }
                let Type::Named(n) = t else { return none("") };
                if self.checked.opaque.contains_key(n) {
                    return none(": only C knows what is in it");
                }
                if seen.contains(n) {
                    return Ok(());
                }
                seen.push(n.clone());
                match (self.checked.enums.get(n), self.checked.structs.get(n)) {
                    (Some(variants), _) if variants.iter().all(|(_, payload)| payload.is_empty()) => Ok(()),
                    (Some(_), _) => none(", because it has variants with values; give it a struct, or one of the values"),
                    (_, Some(fields)) => fields.iter().try_for_each(|(_, t)| self.matches_object(t, lang, into, seen)),
                    _ => none(""),
                }
            }
            _ => none(""),
        }
    }
}

/// The arguments of the operation `op` that `e` is.
pub(super) fn operands(op: &str, e: ExprKind, span: Span) -> Vec<Expr> {
    let text = |s: String| Expr { kind: ExprKind::Str(s), span };
    match e {
        ExprKind::Field(x, name) => vec![*x, text(name)],
        ExprKind::Index(x, _) if op.ends_with(".next") => vec![*x],
        ExprKind::Index(x, key) => vec![*x, *key],
        ExprKind::MethodCall(x, name, _) if name == "await" => vec![*x],
        ExprKind::MethodCall(x, name, args) => [*x, text(name)].into_iter().chain(args).collect(),
        ExprKind::CallValue(f, args) => std::iter::once(*f).chain(args).collect(),
        ExprKind::Call(n, args) if n == "len" => args,
        ExprKind::Call(f, args) => std::iter::once(Expr { kind: ExprKind::Var(f), span }).chain(args).collect(),
        ExprKind::Binary(op, a, b) => vec![text(op_text(op).to_string()), *a, *b],
        ExprKind::Unary(_, x) => vec![*x],
        other => vec![Expr { kind: other, span }],
    }
}

/// `py.method(a, "b", c)` as the program has it: `a.b(c)`.
pub(super) fn object_source(lang: Lang, what: &str, args: &[Expr]) -> String {
    let shown: Vec<String> = args.iter().map(expr_source).collect();
    let name = |i: usize| match args.get(i).map(|a| &a.kind) {
        Some(ExprKind::Str(s)) => s.clone(),
        _ => String::new(),
    };
    let rest = |from: usize| shown.get(from..).unwrap_or_default().join(", ");
    match (what, shown.as_slice()) {
        ("module", _) if lang == Lang::Js => name(0).replacen(':', "::", 1),
        ("module", _) => format!("python::{}", name(0).replace('.', "::")),
        ("get", [x, _]) => format!("{}.{}", x, name(1)),
        ("item", [x, key]) => format!("{}[{}]", x, key),
        ("method", [x, _, ..]) => format!("{}.{}({})", x, name(1), rest(2)),
        ("new", [x, _, ..]) => format!("{}.new({})", x, rest(2)),
        ("call", [f, ..]) => format!("{}({})", f, rest(1)),
        ("binary", [_, a, b]) => format!("{} {} {}", a, name(0), b),
        ("negative", [x]) => format!("-{}", x),
        ("await", [x]) => format!("{}.await", x),
        ("len", [x]) => format!("len({})", x),
        _ => rest(0),
    }
}
