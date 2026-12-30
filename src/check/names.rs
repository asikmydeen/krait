//! What to say about functions, methods and variables that do not exist, and about
//! text that looks like a template.

use super::*;
use crate::mono::{Generic, TraitMethodSig};
use crate::suggest::{did_you_mean, elsewhere, signature};

/// How many methods of a type are worth listing when none is close.
const FEW: usize = 6;

/// The last part of a path.
fn last(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// The end of the message for a method that a trait does not have.
pub(super) fn of_trait(method: &str, sigs: &[TraitMethodSig]) -> String {
    let shown = sigs.iter().map(|m| {
        let params: Vec<String> = m.params.iter().map(|t| t.to_string()).collect();
        let ret = if m.ret == Type::Unit { String::new() } else { format!(" -> {}", m.ret) };
        (m.name.clone(), format!("{}({}){}", m.name, params.join(", "), ret))
    });
    listed(method, shown.collect())
}

/// The close ones of the `known` methods, or all if they are few.
fn listed(method: &str, mut known: Vec<(String, String)>) -> String {
    let near = did_you_mean(method, &known);
    if !near.is_empty() || known.is_empty() || known.len() > FEW {
        return near;
    }
    known.sort();
    let all: Vec<String> = known.iter().map(|(_, s)| format!("`{}`", s)).collect();
    format!("; it has {}", all.join(", "))
}

impl FnCtx<'_> {
    /// The functions that can be called here, with their signatures.
    fn functions(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = BUILTINS.iter().map(|(n, s)| (n.to_string(), format!("{}{}", n, s))).collect();
        let is_method = |f: &FnDecl| f.params.first().is_some_and(|(n, _)| n == "self");
        for (name, f) in self.decls.iter().filter(|(n, f)| !n.contains('<') && *n != "main" && !is_method(f)) {
            // The program's own `min` goes by `self::min`.
            let name = name.strip_prefix("self::").unwrap_or(name);
            out.push((name.to_string(), signature(name, &[], &f.params, &f.ret)));
        }
        for (name, (tparams, shape)) in &self.registry.generics {
            if let Generic::Fn(params, ret) = shape {
                out.push((name.clone(), signature(name, tparams, params, ret)));
            }
        }
        for (name, v) in self.scopes.iter().flat_map(|s| s.iter()) {
            if let Type::Fn(params, ret) = &v.ty {
                let params: Vec<String> = params.iter().map(|t| t.to_string()).collect();
                let ret = if **ret == Type::Unit { String::new() } else { format!(" -> {}", ret) };
                out.push((name.clone(), format!("{}({}){}", name, params.join(", "), ret)));
            }
        }
        out
    }

    /// The methods of `t`, with their signatures.
    fn methods(&self, t: &Type) -> Vec<(String, String)> {
        let text = matches!(t, Type::Str | Type::String);
        let of = format!("{}::", if text { "String".to_string() } else { t.to_string() });
        let own = self.decls.iter().filter_map(|(n, f)| {
            let name = n.strip_prefix(&of).filter(|n| !n.contains("::"))?;
            (f.params.first()?.0 == "self").then(|| (name.to_string(), signature(name, &[], &f.params, &f.ret)))
        });
        let mut out: Vec<(String, String)> = own.collect();
        // The type has a copy only of those that something calls.
        if let Some((base, ts)) = self.registry.specialized.get(&t.to_string()) {
            for (of, with) in self.registry.templates.iter().filter_map(|of| Some((of, of.fits(base, ts)?))) {
                for m in of.methods.iter().filter(|m| m.type_params.is_empty() && !out.iter().any(|(n, _)| *n == m.name)).collect::<Vec<_>>() {
                    let params: Vec<(String, Type)> = m.params.iter().map(|(n, t)| (n.clone(), fill(t, &with, self.registry))).collect();
                    out.push((m.name.clone(), signature(&m.name, &[], &params, &fill(&m.ret, &with, self.registry))));
                }
            }
        }
        // Those with type parameters of their own: each use has a copy.
        let reg = self.registry;
        let base = if let Type::Named(n) = t { reg.specialized.get(n).map_or(n.as_str(), |(b, _)| b) } else { of.trim_end_matches(':') };
        let ours = reg.specialized.get(&t.to_string()).map_or(0, |(_, ts)| ts.len());
        // Those of `impl Vec<i64>` come before those of `impl<T> Vec<T>`.
        let mut generics: Vec<_> = reg.generics.iter().filter_map(|(n, g)| {
            let full = n.strip_prefix(of.as_str());
            Some((full.is_none() || base.len() + 2 == of.len(), full.or_else(|| n.strip_prefix(base)?.strip_prefix("::"))?, g))
        }).collect();
        generics.sort_by_key(|(late, name, _)| (*late, *name));
        for (inherited, name, (tparams, shape)) in generics {
            let ours = if inherited { ours } else { 0 };
            if let crate::mono::Generic::Fn(params, ret) = shape {
                if tparams.len() > ours && params.first().is_some_and(|(p, _)| p == "self") && !out.iter().any(|(o, _)| o == name) {
                    out.push((name.to_string(), signature(name, &tparams[ours..], params, ret)));
                }
            }
        }
        for name in STRING_METHODS.iter().filter(|n| text && !out.iter().any(|(o, _)| o == *n)).collect::<Vec<_>>() {
            // `slice` takes what `str_slice` takes after the text.
            let builtin = string_method(name).and_then(|(b, ..)| BUILTINS.iter().find(|(n, _)| *n == b));
            let Some((_, takes)) = builtin else { continue };
            let rest = takes.split_once(", ").filter(|(first, _)| !first.contains(')')).map(|(_, rest)| rest);
            let shown = rest.unwrap_or_else(|| &takes[takes.find(')').unwrap_or(0)..]);
            out.push((name.to_string(), format!("{}({}", name, shown)));
        }
        out
    }

    /// What `elsewhere` calls a type.
    fn kind(&self, t: &Type) -> &'static str {
        let base = match unnamed(t, self.registry) {
            Type::App(b, _) | Type::Named(b) => b,
            Type::Str | Type::String => return "String",
            Type::Array(..) => return "array",
            t if t.is_numeric() => return "number",
            _ => return "",
        };
        let known = [
            ("std::vec::Vec", "Vec"), ("std::map::Map", "Map"), ("std::set::Set", "Set"), ("std::result::Maybe", "Maybe"), ("std::result::Result", "Result"),
            ("std::task::Channel", "Channel"), ("std::task::Task", "Task"), ("std::io::Reader", "Reader"),
        ];
        known.into_iter().find(|(path, _)| base.ends_with(path)).map_or("", |(_, kind)| kind)
    }

    pub(super) fn is_map(&self, t: &Type) -> bool {
        self.kind(t) == "Map"
    }

    /// What is in a `Maybe`, or in a `Result` without an error, with the pattern that takes it out.
    pub(super) fn inside(&self, t: &Type) -> Option<(Type, &'static str)> {
        let Type::App(of, ts) = unnamed(t, self.registry) else { return None };
        let taken = [("Maybe", "std::result::Maybe::Yes(x)"), ("Result", "std::result::Result::Ok(x)")];
        let (_, pattern) = taken.into_iter().find(|(name, _)| is_std_enum(&of, name))?;
        Some((ts.first()?.clone(), pattern))
    }

    /// The end of the message about `a == b`, where one is in a `Maybe` or a `Result`.
    pub(super) fn compare_inside(&self, (a, at): (&Expr, &Type), (b, bt): (&Expr, &Type)) -> String {
        let of = |x: &Expr, t: &Type, other: &Type| {
            let (inner, pattern) = self.inside(t).filter(|(inner, _)| lends(inner, other) || lends(other, inner))?;
            Some(format!("; write `if let {} = {} {{ ... }}`, and compare `x`, the `{}` in it", pattern, expr_source(x), inner))
        };
        of(a, at, bt).or_else(|| of(b, bt, at)).unwrap_or_default()
    }

    /// The message about a call of `name` with `found` arguments. `takes` is its signature.
    fn wrong_count(name: &str, wants: usize, found: usize, takes: Option<String>) -> String {
        let hint = takes.map_or(String::new(), |takes| format!("; it is `{}`", takes));
        format!("`{}` expects {} argument(s), found {}{}", name, wants, found, hint)
    }

    /// That for a function.
    pub(super) fn wrong_count_for(&self, name: &str, wants: usize, found: usize) -> String {
        let builtin = || BUILTINS.iter().find(|(n, _)| *n == name).map(|(n, takes)| format!("{}{}", n, takes));
        let takes = self.decls.get(name).map(|f| signature(last(name), &[], &f.params, &f.ret)).or_else(builtin);
        Self::wrong_count(name, wants, found, takes)
    }

    /// That for a method, which messages call `name`.
    pub(super) fn wrong_count_of(&self, t: &Type, method: &str, name: &str, wants: usize, found: usize) -> String {
        let takes = self.methods(t).into_iter().find(|(n, _)| n == method).map(|(_, takes)| takes);
        Self::wrong_count(name, wants, found, takes)
    }

    /// How to go through a map, a set or what comes in.
    pub(super) fn how_to_visit(&self, t: &Type, value: &Expr) -> Option<String> {
        let m = match &value.kind {
            // What a loop keeps it in.
            ExprKind::Var(n) if n.starts_with("__") => if self.kind(t) == "Reader" { "input" } else { "m" }.to_string(),
            _ => expr_source(value),
        };
        match self.kind(t) {
            "Reader" => Some(format!("write `while let std::result::Maybe::Yes(line) = {}.line()? {{ ... }}`", m)),
            "Map" => Some(format!("write `for i in 0..{0}.len() {{ ... {0}.key_at(i) ... {0}.value_at(i) ... }}`", m)),
            "Set" => Some(format!("write `for i in 0..{0}.len() {{ ... {0}.key_at(i) ... }}`", m)),
            _ => None,
        }
    }

    /// `name` is written to at `span`. A closure has a copy of a number from outside,
    /// which nobody looks at after the call.
    pub(super) fn write_from_closure(&mut self, name: &str, span: Span) {
        let Some(home) = self.scopes.iter().rposition(|s| s.contains_key(name)) else { return };
        let t = &self.scopes[home][name].ty;
        let closures: Vec<Span> = self.around.iter().filter(|(outside, _)| home < *outside).map(|(_, at)| *at).collect();
        if !closures.is_empty() && is_copy(t) && !matches!(t, Type::Ref(..)) {
            let msg = format!(
                "cannot mutate `{0}` in this closure: it has a copy, and the change would be lost; lend `{0}` in a block around the closure, `{{ let r = &mut {0}; ... }}`, and change `r` in it",
                name
            );
            // Some writes are looked at twice.
            if !self.errors.iter().any(|e| e.span == span && e.msg == msg) {
                self.err(span, msg);
            }
        }
        for at in closures {
            self.writes.entry(at).or_default().push(name.to_string());
        }
    }

    /// `name` is used at `span`, after its value went elsewhere at `at`.
    pub(super) fn moved_value(&mut self, name: &str, t: &Type, at: Span, span: Span) {
        if let Some(writes) = self.writes.get(&at) {
            let place = format!("at line {}, column {}", at.line, at.col);
            let what = if self.tasks.contains(&at) { "task" } else { "closure" };
            let msg = if let (Type::Ref(..), "task") = (t, what) {
                format!("use of moved value `{}`; the task {} writes to it: `await` the task in a block of its own with the borrow, or change a `Shared` from `std::task`", name, place)
            } else if let Type::Ref(..) = t {
                format!("use of moved value `{}`; the thread {} writes to it: give each thread a variable of its own, and put the results together after `join`", name, place)
            } else {
                let borrow = if writes.iter().any(|n| n == name) { "&mut " } else { "&" };
                format!("use of moved value `{0}`; the {3} {1} took it: lend it in a block around the {3}, `{{ let r = {2}{0}; ... }}`, and use `r` in it", name, place, borrow, what)
            };
            return self.err(span, msg);
        }
        // The clone of a `Vec` has the same elements, so it is no way out.
        let copy = if self.holds_storage(t) || self.has_single_owner(t) { String::new() } else { format!(", or give away `{}.clone()`", name) };
        self.err(
            span,
            format!("use of moved value `{}`; it was given away at line {}, column {}: lend it there with `&{}`{}", name, at.line, at.col, name, copy),
        );
    }

    pub(super) fn unknown_variable(&mut self, name: &str, span: Span) {
        let hint = elsewhere("fn", name).map(|h| format!("; {}", h)).unwrap_or_default();
        self.err(span, format!("unknown variable `{}`{}", name, hint));
    }

    pub(super) fn unknown_function(&mut self, name: &str, args: &[Expr], span: Span) {
        let hint = self.no_function(name, args);
        self.err(span, format!("unknown function `{}`{}", name, hint));
    }

    /// The end of the message for a function that does not exist.
    fn no_function(&mut self, name: &str, args: &[Expr]) -> String {
        if let Some(hint) = elsewhere("fn", name) {
            return format!("; {}", hint);
        }
        // `push(v, x)` for `v.push(x)`, or `Vec::push(v, x)`.
        let first = match args.first().map(|a| &a.kind) {
            Some(ExprKind::Borrow(place, _)) => Some(&**place),
            Some(_) => args.first(),
            None => None,
        };
        if let Some(value) = first.filter(|e| is_place_expr(e)) {
            let errors = self.errors.len();
            let t = self.place_expr(value);
            self.errors.truncate(errors);
            if let Some((_, takes)) = self.methods(&t).into_iter().find(|(n, _)| n == last(name)) {
                return format!("; it is a method: `{}.{}`", expr_source(value), takes);
            }
        }
        let known = self.functions();
        let (of, own) = name.rsplit_once("::").unwrap_or(("", name));
        // The same name in another module, then the names close to it in this one.
        let same: Vec<String> = known.iter().filter(|(n, _)| last(n) == own && n != name).map(|(_, s)| format!("`{}`", s)).collect();
        if let [only] = same.as_slice() {
            return format!("; did you mean {}?", only);
        }
        let near = known.into_iter().filter_map(|(n, s)| {
            let (other, n) = n.rsplit_once("::").unwrap_or(("", &n));
            (other == of).then(|| (n.to_string(), s))
        });
        did_you_mean(own, &near.collect::<Vec<_>>())
    }

    /// The end of the message for a method that a type does not have.
    pub(super) fn no_method(&self, base: &Expr, t: &Type, method: &str, args: &[Expr]) -> String {
        if let Some(hint) = elsewhere(self.kind(t), method) {
            return format!("; {}", hint);
        }
        if method == "await" {
            return "; only a task, a thread and an object of Python or JavaScript can be awaited: leave out the `.await`, or start a task with `async { ... }`".to_string();
        }
        let known = self.methods(t);
        if matches!(t, Type::Str | Type::String) && IN_STD.contains(&method) {
            return "; it is in the standard library: add `mod std;` to the file with `main`".to_string();
        }
        if matches!(method, "unwrap" | "expect") {
            return format!("; leave out the `{}`: the value is `{}` already", method, t);
        }
        if let Some((inner, pattern)) = self.inside(t).filter(|(inner, _)| self.methods(inner).iter().any(|(n, _)| n == method)) {
            return format!("; the `{}` in it has: write `if let {} = {} {{ ... }}`, or `unwrap()`, to take it out", inner, pattern, expr_source(base));
        }
        // `sort` of a `Vec<f64>`, when only two other kinds have it.
        if let Some((base, _)) = t.to_string().split_once('<') {
            let others = self.decls.keys().filter_map(|n| n.strip_suffix(method)?.strip_suffix("::")).filter(|n| n.starts_with(&format!("{}<", base)));
            let mut others: Vec<String> = others.map(|n| format!("`{}`", n)).collect();
            others.sort();
            if !others.is_empty() {
                return format!("; only {} {} it", others.join(" and "), if others.len() == 1 { "has" } else { "have" });
            }
        }
        // `x.abs()` for `abs(x)`.
        if is_builtin(method) && !method.starts_with("print") && method != "join" {
            let all: Vec<String> = std::iter::once(base).chain(args).map(expr_source).collect();
            return format!("; write `{}({})`", method, all.join(", "));
        }
        listed(method, known)
    }

    /// Whether a value of type `t` has a `Vec`, a `Buffer` or a function in it, which
    /// neither prints nor compares.
    pub(super) fn holds_storage(&self, t: &Type) -> bool {
        let storage = |t: &Type| matches!(t, Type::Fn(..)) || matches!(t, Type::App(b, _) if b == "Buffer");
        type_contains(t, &self.checked.structs, &self.checked.enums, &storage)
    }

    /// What to do about a task that uses what others own, and would outlive that.
    pub(super) fn task_hint(&self, t: &Type) -> &'static str {
        let task = type_contains(t, &self.checked.structs, &self.checked.enums, &|t| matches!(t, Type::Named(n) if n == TASK_HANDLE));
        if task { "; `await` the task here, or give it a value of its own, such as `let own = str_from(text);`" } else { "" }
    }

    /// Whether there is an `extern type` in a `t`.
    pub(super) fn holds_opaque(&self, t: &Type) -> bool {
        type_contains(t, &self.checked.structs, &self.checked.enums, &|t| matches!(t, Type::Named(n) if self.checked.opaque.contains_key(n)))
    }

    /// Who knows what is in the `extern type` in a `t`.
    pub(super) fn who_knows(&self, t: &Type) -> &'static str {
        let rust = |t: &Type| matches!(t, Type::Named(n) if self.checked.opaque.get(n).is_some_and(|o| o.rust.is_some()));
        if type_contains(t, &self.checked.structs, &self.checked.enums, &rust) { "Rust" } else { "C" }
    }

    /// Whether there is an `extern type` in a `t` of which C knows no second owner.
    pub(super) fn has_single_owner(&self, t: &Type) -> bool {
        let single = |t: &Type| matches!(t, Type::Named(n) if self.checked.opaque.get(n).is_some_and(|o| o.clone.is_none()));
        type_contains(t, &self.checked.structs, &self.checked.enums, &single)
    }

    /// Rejects values that `hash` cannot take: `==` has to be true just for the same value.
    pub(super) fn check_hashed(&mut self, value: &Expr, t: &Type) {
        let other = |t: &Type| {
            t.is_float() || matches!(t, Type::App(..) | Type::Fn(..) | Type::Dyn(_) | Type::Ref(..) | Type::Thread | Type::Ptr | Type::CStr | Type::Foreign(_))
        };
        if self.holds_opaque(t) || type_contains(t, &self.checked.structs, &self.checked.enums, &other) {
            let made = "whole numbers, `bool` and text, also in tuples, arrays, structs and enums";
            self.err(value.span, format!("cannot hash a `{}`: a key of a `Map` or an element of a `Set` is made of {}", t, made));
        }
    }

    /// Rejects values that `print` and `println` cannot show.
    pub(super) fn check_shown(&mut self, name: &str, args: &[Expr], types: &[Type]) {
        for (a, t) in args.iter().zip(types).filter(|(_, t)| self.holds_storage(t) || self.holds_opaque(t)).collect::<Vec<_>>() {
            let (text, value) = (t.to_string(), expr_source(a));
            let hint = match t {
                _ if self.who_knows(t) == "Rust" => "only Rust knows what is in it; give the type a method `to_string(&self) -> String`".to_string(),
                _ if self.holds_opaque(t) => "only C knows what is in an `extern type`".to_string(),
                Type::Fn(..) => "call it".to_string(),
                _ if text == "std::vec::Vec<String>" => format!("write `{}.join(\", \")`", value),
                Type::App(..) => format!("write `for i in 0..buffer_len({}) {{ println(buffer_get({}, i)); }}`", value, value),
                _ if text.starts_with("std::vec::Vec<") => format!("write `for x in &{} {{ println(x); }}`", value),
                _ => self.how_to_visit(t, a).unwrap_or_else(|| "print the parts that have no `Vec` in them".to_string()),
            };
            self.err(a.span, format!("`{}` cannot show a `{}`; {}", name, text, hint));
        }
    }

    /// `println("{} is {}", 1, 2)` prints the braces: only `format` fills them in.
    pub(super) fn check_template(&mut self, name: &str, args: &[Expr], types: &[Type]) {
        let Some((Expr { kind: ExprKind::Str(text), span }, values)) = args.split_first() else { return };
        let places = places(text).len() - 1;
        if places == 0 || values.is_empty() {
            return;
        }
        let (into, after) = values.split_at(places.min(values.len()));
        let filled = format_call(args.first(), into, &types[1..]);
        let all: Vec<String> = std::iter::once(filled).chain(after.iter().map(expr_source)).collect();
        self.err(*span, format!("`{}` prints this as it is, with the `{{}}`, and the values after it; write `{}({})`", name, name, all.join(", ")));
    }
}

/// The text that has `values` in the places of the `template`, which is `f"..."` for a literal.
pub(super) fn format_call(template: Option<&Expr>, values: &[Expr], types: &[Type]) -> String {
    let literal = template.and_then(|t| if let ExprKind::Str(text) = &t.kind { Some(places(text)) } else { None });
    if let Some(parts) = literal.filter(|parts| parts.len() > values.len()) {
        let mut out = String::new();
        for (i, (text, layout)) in parts.iter().enumerate() {
            out.push_str(&texts::in_quotes(text));
            match (layout, values.get(i)) {
                (Some(""), Some(value)) => out.push_str(&texts::in_text(value)),
                (Some(layout), value) => {
                    let value = value.map_or("...".to_string(), expr_source);
                    out.push_str(&format!("{{{}{}{}}}", value, if layout.is_empty() { "" } else { ":" }, layout));
                }
                (None, _) => {}
            }
        }
        return format!("f\"{}\"", out);
    }
    let shown: Vec<String> = values.iter().zip(types).map(|(a, t)| as_text(a, t)).collect();
    format!("format({}, [{}])", template.map_or("\"{}\"".to_string(), expr_source), shown.join(", "))
}

/// How to get at a text that C returns.
pub(super) const C_TEXT: &str = "return a `Ptr`, and read it with `ptr_read_str(p)`";

/// How to pass to C what a parameter of type `t` was meant for.
pub(super) fn for_c(t: &Type) -> String {
    match t {
        Type::Ref(of, _) if of.is_numeric() || **of == Type::Bool => {
            let seed = if **of == Type::Bool { "false" } else { "0" };
            format!("; take a `Ptr`, and pass `buffer_ptr(b)` with `let b: Buffer<{}> = buffer_filled(1, {});`", of, seed)
        }
        Type::Ref(of, _) if matches!(**of, Type::Str | Type::String | Type::Array(..) | Type::App(..) | Type::Named(_)) => for_c(of),
        Type::Str | Type::String => "; take a `CStr`, and pass `cstr_from(text)`".to_string(),
        Type::App(..) | Type::Array(..) => "; take a `Ptr`, and pass `buffer_ptr(b)` of a `Buffer`".to_string(),
        Type::Named(n) if n.starts_with("std::vec::Vec<") => "; take a `Ptr`, and pass `buffer_ptr(b)` of a `Buffer`".to_string(),
        Type::Named(n) => format!("; declare it as `extern struct {}`, and take `&{}` or `&mut {}`", n, n, n),
        _ => String::new(),
    }
}

/// The texts in a template of `format`, each with the layout of the value behind it, if there is one.
fn places(template: &str) -> Vec<(String, Option<&str>)> {
    let (mut out, mut text, mut rest) = (Vec::new(), String::new(), template);
    while let Some(c) = rest.chars().next() {
        let layout = rest.strip_prefix('{').and_then(|r| r.split_once('}')).map(|(l, _)| l);
        let layout = layout.filter(|l| l.is_empty() || l.strip_prefix(':').is_some_and(|l| crate::text::Layout::parse(l).is_some()));
        match layout {
            _ if rest.starts_with("{{") || rest.starts_with("}}") => {
                text.push(c);
                rest = &rest[2..];
            }
            Some(l) => {
                out.push((std::mem::take(&mut text), Some(l.trim_start_matches(':'))));
                rest = &rest[l.len() + 2..];
            }
            None => {
                text.push(c);
                rest = &rest[c.len_utf8()..];
            }
        }
    }
    out.push((text, None));
    out
}

/// `e` written as the `String` that `format` wants.
fn as_text(e: &Expr, t: &Type) -> String {
    let source = expr_source(e);
    match t {
        Type::String if is_place_expr(e) => format!("{}.clone()", source),
        Type::String => source,
        Type::Str => format!("str_from({})", source),
        Type::I64 | Type::U64 | Type::IntLit => format!("int_to_str({})", source),
        Type::F64 => format!("float_to_str({})", source),
        t if t.is_integer() => format!("int_to_str({} as i64)", grouped(e)),
        Type::F32 => format!("float_to_str({} as f64)", grouped(e)),
        Type::Bool => format!("str_from(if {} {{ \"true\" }} else {{ \"false\" }})", source),
        _ => "...".to_string(),
    }
}
