//! Objects of other languages in the C backend: the operations that `check/foreign.rs`
//! writes, and the conversions between such objects and values of Saanru. What the code
//! here calls is in `runtime/foreign.c`, and in one file for each language.

use super::*;
use crate::check::Known;

pub const PYTHON: &str = include_str!("../runtime/python.c");
pub const JS: &str = include_str!("../runtime/js.c");
pub const RUST: &str = include_str!("../runtime/rust.c");
/// What starts a program that uses JavaScript, in the same C file as that.
pub const LAUNCHER: &str = include_str!("../runtime/launch.c");

/// What the C functions and types of a language begin with.
pub(super) fn prefix(lang: Lang) -> &'static str {
    match lang {
        Lang::Python => "saanru_py",
        Lang::Js => "saanru_js",
        Lang::Rust => "saanru_rs",
    }
}

/// How numbers of type `t` are kept in a `Vec`, for `saanru_copy_numbers`.
fn number_kind(t: &Type) -> Option<char> {
    Some(match t {
        Type::I8 => 'b',
        Type::I16 => 'h',
        Type::I32 => 'i',
        Type::I64 => 'q',
        Type::U8 => 'B',
        Type::U16 => 'H',
        Type::U32 => 'I',
        Type::U64 => 'Q',
        Type::F32 => 'f',
        Type::F64 => 'd',
        Type::Bool => '?',
        _ => return None,
    })
}

/// The name and the value of an argument.
fn argument(a: &Expr) -> (Option<&str>, &Expr) {
    match &a.kind {
        ExprKind::StructLit(n, _, fields) if n == NAMED && fields.len() == 1 => (Some(&fields[0].0), &fields[0].1),
        _ => (None, a),
    }
}

impl<'a> CGen<'a> {
    /// The runtime of the languages that the program uses.
    pub(super) fn foreign_runtime(&self) -> String {
        let mut code = String::new();
        if !self.rust_functions.is_empty() {
            let all: String = self.rust_functions.iter().map(|(name, at)| format!("{{ {}, {at} }}, ", c_string(name))).collect();
            let _ = writeln!(code, "static const struct {{ const char* name; int at; }} saanru_rust_functions[] = {{ {all}{{ NULL, 0 }} }};");
            code.push_str(RUST);
        }
        if self.reg.langs.is_empty() {
            return code;
        }
        code.push_str(include_str!("../runtime/foreign.c"));
        if self.reg.langs.contains(&Lang::Python) {
            self.guest_table(&mut code, Lang::Python);
            code.push_str(PYTHON);
        }
        if self.reg.langs.contains(&Lang::Js) {
            self.guest_table(&mut code, Lang::Js);
            let _ = writeln!(code, "static const char saanru_js_help_code[] = {};", c_string(include_str!("../runtime/js_help.js")));
            code.push_str(JS);
        }
        code
    }

    /// The code of `lang` that is written in the program, a module for each file.
    fn guest_table(&self, code: &mut String, lang: Lang) {
        let mut names = HashSet::new();
        let _ = writeln!(code, "static saanru_guest {}_guests[] = {{", prefix(lang));
        for (i, guest) in self.used_guests.iter().filter(|g| g.lang == lang).enumerate() {
            let stem = std::path::Path::new(&guest.file).file_stem().map(|s| mangle(&s.to_string_lossy())).unwrap_or_default();
            let name = if names.insert(stem.clone()) { stem } else { format!("{stem}_{i}") };
            let _ = writeln!(code, "    {{ {}, {}, {}, {}, NULL }},", c_string(&name), c_string(&guest.file), c_string(&guest.dir), c_string(&guest.source));
        }
        code.push_str("    { NULL, NULL, NULL, NULL, NULL }\n};\n");
    }

    /// The place that the code of `lang` in `file` has in that table.
    fn guest_at(&mut self, lang: Lang, file: &str) -> Result<usize, String> {
        let is = |g: &&'a Guest| g.lang == lang && g.file == file;
        if !self.used_guests.iter().any(|g| is(g)) {
            self.used_guests.push(self.guests.iter().find(is).ok_or("internal: a function without its code")?);
        }
        Ok(self.used_guests.iter().filter(|g| g.lang == lang).position(|g| is(g)).unwrap_or_default())
    }

    fn known(&self, t: &Type) -> Option<Known> {
        self.checked.known(t)
    }

    /// C for a call such as `py.method(a, "b", c)`.
    pub(super) fn object_op(&mut self, e: &'a Expr, lang: Lang, what: &str, args: &'a [Expr]) -> Result<String, String> {
        if lang == Lang::Rust {
            return self.rust_call();
        }
        let p = prefix(lang);
        match what {
            "truth" => self.object_as(&args[0], lang, &format!("{p}_to_truth"), &Type::Bool),
            "text" => self.object_as(&args[0], lang, &format!("{p}_to_shown"), &Type::String),
            "len" | "more" => {
                let to = self.from_object(lang, &Type::I64)?;
                self.object_run(e, lang, what, args, &to, &Type::I64)
            }
            "set" | "set_item" => self.object_run(e, lang, what, args, &format!("{p}_to_nothing"), &Type::Unit),
            _ => self.object_as(e, lang, &format!("{p}_to_object"), &Type::Foreign(lang)),
        }
    }

    /// C for the object that `e` gives, as the `t` that the function `to` makes of it.
    fn object_as(&mut self, e: &'a Expr, lang: Lang, to: &str, t: &Type) -> Result<String, String> {
        if let ExprKind::Call(name, args) = &e.kind {
            if let Some((_, what)) = Lang::of(name).filter(|(l, what)| *l == lang && !matches!(*what, "truth" | "text" | "len" | "more")) {
                return self.object_run(e, lang, what, args, to, t);
            }
        }
        self.object_run(e, lang, "value", std::slice::from_ref(e), to, t)
    }

    /// `object as T`, or `x as Py`. `None` when neither side is an object.
    pub(super) fn object_cast(&mut self, e: &'a Expr, inner: &'a Expr, t: &Type) -> Result<Option<String>, String> {
        if let Type::Foreign(lang) = t {
            if self.type_of(inner) == *t {
                return self.owned_expr(inner, t).map(Some);
            }
            // Without an operation there is nothing that wants it but the value itself.
            let to = format!("{}_to_object", prefix(*lang));
            return self.object_run(e, *lang, "value", std::slice::from_ref(e), &to, t).map(Some);
        }
        let Type::Foreign(lang) = self.type_of(inner) else { return Ok(None) };
        if let Some(Known::Result(good)) = self.known(t) {
            return self.object_attempt(inner, lang, &good, t).map(Some);
        }
        let to = self.from_object(lang, t)?;
        self.object_as(inner, lang, &to, t).map(Some)
    }

    /// What `inner` gives, or what went wrong on the way there. The first operation that
    /// fails is the last thing that happens.
    fn object_attempt(&mut self, inner: &'a Expr, lang: Lang, good: &Type, t: &Type) -> Result<String, String> {
        let to = self.from_object(lang, good)?;
        self.tmp_counter += 1;
        let id = self.tmp_counter;
        let failure = format!("__e_{id}");
        let outer = self.failure.replace(failure.clone());
        self.hoist_stack.push(HoistFrame::default());
        let hoists = std::mem::replace(&mut self.hoist_enabled, true);
        let value = self.object_as(inner, lang, &to, good);
        self.hoist_enabled = hoists;
        let frame = self.hoist_stack.pop().unwrap_or_default();
        self.failure = outer;
        let value = value?;
        let (ct, gt, name) = (self.reg.ctype(t), self.reg.ctype(good), mangle(&t.to_string()));
        let mut code = format!("({{ saanru_failure {failure} SAANRU_OWNER(saanru_failure_drop) = {{0}}; {ct} __r; {gt} __v{} = {{0}};", self.owner(good)?);
        for t in &frame.decls {
            let _ = write!(code, " {} {}{} = {{0}};", t.ctype, t.name, t.owner);
        }
        for (t, held) in frame.decls.iter().zip(frame.held.iter().map(Vec::as_slice).chain(std::iter::repeat(&[][..]))) {
            let _ = write!(code, "\n            {} = {};", t.name, t.init);
            if t.init.contains(&failure) {
                let _ = write!(code, " if ({failure}.text) {{ {}goto __end_{id}; }}", held.iter().map(|d| format!("{d} ")).collect::<String>());
            }
        }
        let _ = write!(code, "\n            __v = {value};\n            __end_{id}:;");
        for drop in frame.drops.iter().rev() {
            let _ = write!(code, " {drop}");
        }
        let _ = write!(
            code,
            "\n            if ({failure}.text) {{ __r = ({ct}){{ .tag = saanru_tag_{name}_Err, .u.Err = {{ .f0 = saanru_string_from({failure}.text, (int64_t)strlen({failure}.text)) }} }}; saanru_failure_drop(&{failure}); }}\n            else __r = ({ct}){{ .tag = saanru_tag_{name}_Ok, .u.Ok = {{ .f0 = {} }} }};\n            __r; }})",
            self.handed(good, "__v")
        );
        Ok(code)
    }

    /// C for the operation `what` at `e`, whose result goes through `to` to become a `t`.
    fn object_run(&mut self, e: &'a Expr, lang: Lang, what: &str, args: &'a [Expr], to: &str, t: &Type) -> Result<String, String> {
        // The program needs its runtime, also when it has no object in a variable.
        self.reg.ctype(&Type::Foreign(lang));
        if lang == Lang::Js {
            return self.js_run(e, what, args, to, t);
        }
        let p = prefix(lang);
        self.order_parts(e);
        // The name of an attribute or the sign of an operator is known now.
        let (word, args): (Option<&str>, Vec<&'a Expr>) = match (what, args) {
            ("module", [name]) | ("own", [_, name]) => (text_of(name), Vec::new()),
            ("get" | "set" | "method", [x, name, rest @ ..]) => (text_of(name), std::iter::once(x).chain(rest).collect()),
            ("new", [x, _, rest @ ..]) => (None, std::iter::once(x).chain(rest).collect()),
            ("binary", [sign, a, b]) => (text_of(sign), vec![a, b]),
            _ => (None, args.iter().collect()),
        };
        let mut operands = Vec::new();
        for a in &args {
            let (name, x) = argument(a);
            self.pass_mark(a, x);
            let (place, into) = self.operand(x, lang)?;
            let name = name.map_or("NULL".to_string(), c_string);
            operands.push(format!("{{ {place}, {into}, {name} }}"));
        }
        let ct = self.reg.ctype(t);
        let failure = self.failure.as_ref().map_or("NULL".to_string(), |f| format!("&{f}"));
        let n = operands.len();
        let list = if n == 0 { "NULL".to_string() } else { format!("(const saanru_operand[]){{ {} }}", operands.join(", ")) };
        let at = format!("\"{}\", {}", self.cur_fn, e.span.code());
        let word = word.map_or("NULL".to_string(), |w| if what == "binary" { w.to_string() } else { c_string(w) });
        let site = match (what, &e.kind) {
            ("binary", _) => {
                let signs = ["+", "-", "*", "/", "%", "==", "!=", "<", "<=", ">", ">=", "&", "|", "^", "<<", ">>"];
                let i = signs.iter().position(|s| *s == word).ok_or("internal: an unknown operator")?;
                format!("{{ SAANRU_PY_BINARY + {i}, NULL, {at}, NULL, NULL, NULL }}")
            }
            ("own", ExprKind::Call(_, args)) => {
                let guest = self.guest_at(lang, args.first().and_then(text_of).unwrap_or_default())?;
                format!("{{ SAANRU_PY_OWN + {guest}, {word}, {at}, NULL, NULL, NULL }}")
            }
            _ => format!("{{ SAANRU_PY_{}, {word}, {at}, NULL, NULL, NULL }}", what.to_uppercase()),
        };
        let run = if what == "await" { "await" } else { "run" };
        // The program can stop between the operation and the end of the wait for it.
        let (owner, result) = (self.owner(t)?, self.handed(t, "__o"));
        Ok(format!("({{ static {p}_site __s = {site}; {ct} __o{owner} = {{0}}; {p}_{run}(&__s, {list}, {n}, &__o, {to}, {failure}); {result}; }})"))
    }

    /// `order` has marked `from` to be computed when it comes up, which means `to` in it.
    fn pass_mark(&mut self, from: &Expr, to: &Expr) {
        if !std::ptr::eq(from, to) && self.spill.contains(&(from as *const Expr as usize)) {
            self.keep(to);
        }
    }

    /// `object_run` for JavaScript. The operation is a function there, `(a0, a1) => a0.f(a1)`,
    /// and what comes before it, such as `x.y` in `x.y.f(1)`, is in the same one if it can be.
    fn js_run(&mut self, e: &'a Expr, what: &str, args: &'a [Expr], to: &str, t: &Type) -> Result<String, String> {
        self.order_parts(e);
        let mut script = Script::default();
        let (run, code) = match what {
            "value" | "await" => (if what == "await" { "await" } else { "run" }, self.js_part(&args[0], &[], &mut script)?),
            _ => ("run", self.js_code(what, args, &mut script)?),
        };
        let mut operands = Vec::new();
        for x in &script.operands {
            let (place, into) = self.operand(x, Lang::Js)?;
            operands.push(format!("{{ {place}, {into}, NULL }}"));
        }
        let (source, modules) = if script.names.first().is_some_and(|n| *n == code) {
            ("NULL".to_string(), "NULL".to_string())
        } else {
            let of_modules: Vec<&str> = script.modules.iter().map(|(_, name)| name.as_str()).collect();
            let source = format!("'use strict';({})=>({})=>{code}", of_modules.join(","), script.names.join(","));
            let modules: Vec<String> = script.modules.iter().map(|(m, _)| crate::json_str(m)).collect();
            (c_string(&source), c_string(&format!("[{}]", modules.join(","))))
        };
        let ct = self.reg.ctype(t);
        let failure = self.failure.as_ref().map_or("NULL".to_string(), |f| format!("&{f}"));
        let n = operands.len();
        let list = if n == 0 { "NULL".to_string() } else { format!("(const saanru_operand[]){{ {} }}", operands.join(", ")) };
        let site = format!("{{ {source}, {modules}, \"{}\", {}, NULL }}", self.cur_fn, e.span.code());
        // The program can stop between the operation and the end of the wait for it.
        let (owner, result) = (self.owner(t)?, self.handed(t, "__o"));
        Ok(format!("({{ static saanru_js_site __s = {site}; {ct} __o{owner} = {{0}}; saanru_js_{run}(&__s, {list}, {n}, &__o, {to}, {failure}); {result}; }})"))
    }

    /// The expression that does `what`.
    fn js_code(&mut self, what: &str, args: &'a [Expr], script: &mut Script<'a>) -> Result<String, String> {
        let name = |i: usize| args.get(i).and_then(text_of).unwrap_or_default();
        Ok(match (what, args) {
            ("module", _) => script.module(name(0).to_string()),
            ("own", _) => {
                let guest = self.guest_at(Lang::Js, name(0))?;
                format!("{}.{}", script.module(format!("own:{guest}")), name(1))
            }
            ("get", [x, _]) => format!("{}.{}", self.js_part(x, &[], script)?, name(1)),
            ("set", [x, _, value]) => {
                let x = self.js_part(x, std::slice::from_ref(value), script)?;
                format!("void({x}.{}={})", name(1), self.js_part(value, &[], script)?)
            }
            ("item", [x, key]) => {
                let x = self.js_part(x, std::slice::from_ref(key), script)?;
                format!("{x}[{}]", self.js_part(key, &[], script)?)
            }
            ("set_item", [x, rest @ ..]) => {
                let (x, key) = (self.js_part(x, rest, script)?, self.js_part(&rest[0], &rest[1..], script)?);
                format!("void({x}[{key}]={})", self.js_part(&rest[1], &[], script)?)
            }
            ("call", [f, rest @ ..]) => {
                let f = self.js_part(f, rest, script)?;
                format!("({f})({})", self.js_args(rest, script)?)
            }
            ("method", [x, _, rest @ ..]) => {
                let x = self.js_part(x, rest, script)?;
                format!("{x}.{}({})", name(1), self.js_args(rest, script)?)
            }
            ("new", [x, _, rest @ ..]) => {
                let x = self.js_part(x, rest, script)?;
                format!("new ({x})({})", self.js_args(rest, script)?)
            }
            ("binary", [_, a, b]) => {
                let sign = match name(0) {
                    "==" => "===",
                    "!=" => "!==",
                    sign => sign,
                };
                let a = self.js_part(a, std::slice::from_ref(b), script)?;
                format!("({a}{sign}{})", self.js_part(b, &[], script)?)
            }
            ("negative", [x]) => format!("(-{})", self.js_part(x, &[], script)?),
            ("len", [x]) => format!("(x=>x.length??x.size)({})", self.js_part(x, &[], script)?),
            // A loop has its iterator, and the value that it is at.
            ("iter", [x]) => format!("[{}[Symbol.iterator](),void 0]", self.js_part(x, &[], script)?),
            ("more", [x]) => format!("(s=>{{const r=s[0].next();s[1]=r.value;if(r.done)s[0]=0;return r.done?0:{}}})({})", 1i64 << 53, self.js_part(x, &[], script)?),
            ("next", [x]) => format!("{}[1]", self.js_part(x, &[], script)?),
            ("await", _) => return Err("internal: a Promise inside of an operation".to_string()),
            _ => return Err(format!("internal: no operation `{what}` in JavaScript")),
        })
    }

    /// Arguments that have names come together as an object, the last argument.
    fn js_args(&mut self, args: &'a [Expr], script: &mut Script<'a>) -> Result<String, String> {
        let mut out: Vec<String> = Vec::new();
        let mut named = Vec::new();
        for (i, a) in args.iter().enumerate() {
            let (name, x) = argument(a);
            self.pass_mark(a, x);
            let code = self.js_part(x, &args[i + 1..], script)?;
            match name {
                Some(name) => named.push(format!("{name}:{code}")),
                None => out.push(code),
            }
        }
        if !named.is_empty() {
            out.push(format!("{{{}}}", named.join(",")));
        }
        Ok(out.join(","))
    }

    /// The code for a part of an operation, before the parts `later` of it. An operation can
    /// be done after those are computed if none of them can tell.
    fn js_part(&mut self, x: &'a Expr, later: &'a [Expr], script: &mut Script<'a>) -> Result<String, String> {
        if let Some(text) = js_literal(x) {
            return Ok(text);
        }
        if let ExprKind::Call(name, args) = &x.kind {
            if let Some((Lang::Js, what)) = Lang::of(name).filter(|(_, what)| !matches!(*what, "await" | "truth" | "text" | "more" | "set" | "set_item")) {
                let mut written = Vec::new();
                self.checked.writes(x, &mut written);
                if matches!(what, "module" | "own") || later.iter().all(|e| self.still(argument(e).1, &written)) {
                    self.order_parts(x);
                    return self.js_code(what, args, script);
                }
            }
        }
        Ok(script.operand(x))
    }

    /// Where the operand `x` is, and what makes an object of it.
    fn operand(&mut self, x: &'a Expr, lang: Lang) -> Result<(String, String), String> {
        let p = prefix(lang);
        let object = format!("{p}_into_object");
        let inner = match &x.kind {
            ExprKind::Cast(inner, Type::Foreign(_)) if !matches!(self.type_of(inner), Type::Foreign(_)) => inner,
            _ => {
                let t = Type::Foreign(lang);
                let code = self.borrowed_expr(x, Some(&t))?;
                return Ok((format!("(const {p}[]){{ {code} }}"), object));
            }
        };
        self.pass_mark(x, inner);
        if let ExprKind::Str(s) = &inner.kind {
            self.text_counter += 1;
            let name = format!("saanru_text_{}", self.text_counter);
            let _ = writeln!(self.protos, "static {p}_literal {name} = {{ NULL, {}, {} }};", c_string(s), s.len());
            return Ok((format!("&{name}"), format!("{p}_into_literal")));
        }
        let (value, lent) = match &inner.kind {
            ExprKind::Borrow(place, mutable) => (&**place, Some(*mutable)),
            _ => (&**inner, None),
        };
        let t = match self.type_of(value) {
            Type::IntLit => Type::I64,
            t => t,
        };
        let code = match lent {
            Some(true) => {
                // What is written there must not show in a copy of the value.
                let (place, own) = (self.lvalue(value)?, self.own_fn(&t)?);
                own.map_or(place.clone(), |own| format!("({{ __typeof__({place})* __p = &{place}; {own}(__p); *__p; }})"))
            }
            _ => self.borrowed_expr(value, Some(&t))?,
        };
        let ct = self.reg.ctype(&t);
        let lends = match (lent, self.indexable_elem_of(&t).as_ref().and_then(number_kind)) {
            (Some(mutable), Some(kind)) if !matches!(t, Type::Array(..)) => Some((mutable, kind)),
            _ => None,
        };
        let into = match lends {
            Some((mutable, kind)) => self.lend_fn(lang, &t, kind, !mutable),
            None => self.into_object(lang, &t)?,
        };
        Ok((format!("(const {ct}[]){{ {code} }}"), into))
    }

    /// The function that lends the numbers in a `t`, a `Vec`, without a copy.
    fn lend_fn(&mut self, lang: Lang, t: &Type, kind: char, readonly: bool) -> String {
        let p = prefix(lang);
        let name = format!("{p}_lend_{}_{}", if readonly { "read" } else { "write" }, mangle(&t.to_string()));
        if self.emitted_call_helpers.insert(name.clone()) {
            let ct = self.reg.ctype(t);
            let _ = writeln!(self.closures, "static void* {name}(const void* of) {{ const {ct}* v = (const {ct}*)of; return {p}_lend(v->v_buf.data, v->v_len, '{kind}', {readonly}); }}");
        }
        name
    }

    /// The function that makes an object of a `t`, given where that is.
    fn into_object(&mut self, lang: Lang, t: &Type) -> Result<String, String> {
        let p = prefix(lang);
        if matches!(t, Type::Foreign(_)) {
            return Ok(format!("{p}_into_object"));
        }
        let name = format!("{p}_into_{}", mangle(&t.to_string()));
        if !self.emitted_call_helpers.insert(name.clone()) {
            return Ok(name);
        }
        let ct = self.reg.ctype(t);
        let _ = writeln!(self.protos, "static void* {name}(const void* of);");
        let mut body = format!("static void* {name}(const void* of) {{\n    const {ct}* v = (const {ct}*)of; (void)v;\n");
        match t {
            Type::U64 => {
                let _ = writeln!(body, "    return {p}_uint(*v);");
            }
            t if t.is_integer() => {
                let _ = writeln!(body, "    return {p}_int(*v);");
            }
            t if t.is_float() => {
                let _ = writeln!(body, "    return {p}_float((double)*v);");
            }
            Type::Bool => {
                let _ = writeln!(body, "    return {p}_bool(*v);");
            }
            Type::Str | Type::String => {
                let _ = writeln!(body, "    return {p}_text(v->ptr, v->len);");
            }
            Type::Unit => {
                let _ = writeln!(body, "    return {p}_unit();");
            }
            Type::Array(x, n) => {
                let into = self.into_object(lang, x)?;
                let _ = writeln!(body, "    void* l = {p}_list({n});\n    for (int64_t i = 0; l && i < {n}; i++) l = {p}_list_put(l, i, {into}(&v->data[i]));\n    return l;");
            }
            Type::App(..) => {
                let x = self.buffer_elem_of(t).unwrap_or(Type::Never);
                self.list_into(&mut body, lang, &x, "v->data", "v->len")?;
            }
            Type::Tuple(ts) => {
                let _ = writeln!(body, "    void* l = {p}_tuple({});", ts.len());
                for (i, x) in ts.iter().enumerate() {
                    let into = self.into_object(lang, x)?;
                    let _ = writeln!(body, "    if (l) l = {p}_tuple_put(l, {i}, {into}(&v->f{i}));");
                }
                body.push_str("    return l;\n");
            }
            Type::Fn(params, ret) => {
                let kind = self.callable(lang, t, params, ret)?;
                let clone = self.clone_fn(t)?.unwrap_or_default();
                let _ = writeln!(body, "    {ct} own = {clone}(*v);\n    return {p}_function(saanru_callable_new(&{kind}, &own, sizeof own));");
            }
            Type::Named(n) => match self.known(t) {
                Some(Known::Vec(x)) => self.list_into(&mut body, lang, &x, "v->v_buf.data", "v->v_len")?,
                Some(Known::Maybe(x)) => {
                    let into = self.into_object(lang, &x)?;
                    let at = self.payload_at("(*v)", n, "Yes", 0, &x);
                    let _ = writeln!(body, "    return v->tag == saanru_tag_{}_Yes ? {into}(&{at}) : {p}_unit();", mangle(n));
                }
                Some(Known::Map(k, x)) => {
                    let (key, value) = (self.into_object(lang, &k)?, self.into_object(lang, &x)?);
                    let texts = matches!(k, Type::String);
                    let _ = writeln!(body, "    void* m = {p}_map({texts});\n    for (int64_t i = 0; m && i < v->v_keys.v_len; i++) {{");
                    self.elem(&mut body, "k", &k, "v->v_keys.v_buf.data[i]");
                    self.elem(&mut body, "x", &x, "v->v_values.v_buf.data[i]");
                    let _ = writeln!(body, "        m = {p}_map_put(m, {key}(&k), {value}(&x));\n    }}\n    return m;");
                }
                Some(Known::Set(k)) => {
                    let key = self.into_object(lang, &k)?;
                    let _ = writeln!(body, "    void* m = {p}_set();\n    for (int64_t i = 0; m && i < v->v_m.v_keys.v_len; i++) {{");
                    self.elem(&mut body, "k", &k, "v->v_m.v_keys.v_buf.data[i]");
                    let _ = writeln!(body, "        m = {p}_set_put(m, {key}(&k));\n    }}\n    return m;");
                }
                Some(Known::Result(..)) => return Err(format!("a `{t}` has no counterpart in {}", lang.name())),
                None if self.enums.contains_key(n) => {
                    body.push_str("    switch (v->tag) {\n");
                    for (v, _) in &self.enums[n] {
                        let _ = writeln!(body, "        case saanru_tag_{}_{}: return {p}_text(\"{v}\", {});", mangle(n), mangle(v), v.len());
                    }
                    let _ = writeln!(body, "    }}\n    return {p}_unit();");
                }
                None => {
                    let raw = self.extern_structs.contains(n);
                    let _ = writeln!(body, "    void* r = {p}_record();");
                    for (i, (f, x)) in self.checked.structs.get(n).cloned().unwrap_or_default().iter().enumerate() {
                        let into = self.into_object(lang, x)?;
                        let field = if raw { f.clone() } else { format!("v_{f}") };
                        let _ = writeln!(body, "    static void* k{i};");
                        // C has the real width there.
                        let xt = self.reg.ctype(x);
                        let _ = writeln!(body, "    {{ {xt} x = v->{field}; if (r) r = {p}_record_put(r, &k{i}, \"{f}\", {into}(&x)); }}");
                    }
                    body.push_str("    return r;\n");
                }
            },
            _ => return Err(format!("a `{t}` has no counterpart in {}", lang.name())),
        }
        body.push_str("}\n");
        self.closures.push_str(&body);
        Ok(name)
    }

    /// Declares `name` for what a `Vec` has at the C place `at`.
    fn elem(&mut self, body: &mut String, name: &str, t: &Type, at: &str) {
        let _ = writeln!(body, "        {} {name} = {at};", self.reg.ctype(t));
    }

    fn list_into(&mut self, body: &mut String, lang: Lang, x: &Type, data: &str, len: &str) -> Result<(), String> {
        let p = prefix(lang);
        if let Some(kind) = number_kind(x) {
            let _ = writeln!(body, "    return {p}_numbers({data}, {len}, '{kind}');");
            return Ok(());
        }
        let into = self.into_object(lang, x)?;
        let _ = writeln!(body, "    void* l = {p}_list({len});\n    for (int64_t i = 0; l && i < {len}; i++) l = {p}_list_put(l, i, {into}(&{data}[i]));\n    return l;");
        Ok(())
    }

    /// The function that makes a `t` of an object, which is false when that is another thing.
    fn from_object(&mut self, lang: Lang, t: &Type) -> Result<String, String> {
        let p = prefix(lang);
        match t {
            Type::Foreign(_) => return Ok(format!("{p}_to_object")),
            Type::Unit => return Ok(format!("{p}_to_nothing")),
            _ => {}
        }
        let name = format!("{p}_from_{}", mangle(&t.to_string()));
        if !self.emitted_call_helpers.insert(name.clone()) {
            return Ok(name);
        }
        let ct = self.reg.ctype(t);
        let _ = writeln!(self.protos, "static bool {name}(void* o, void* out);");
        let mut body = format!("static bool {name}(void* o, void* out) {{\n    {ct}* v = ({ct}*)out;\n");
        let undo = self.drop_fn(t)?.map_or(String::new(), |d| format!("{d}(v); "));
        match t {
            Type::U64 => {
                let _ = writeln!(body, "    return {p}_to_uint(o, v);");
            }
            t if t.is_integer() => {
                let (lo, hi) = crate::check::int_type_range(t).unwrap_or((i64::MIN.into(), i64::MAX.into()));
                let what = if *t == Type::I64 { "an int".to_string() } else { t.to_string() };
                let _ = writeln!(body, "    return {p}_to_int(o, {}, {}, \"{what}\", v);", c_int(lo), c_int(hi));
            }
            Type::F64 => {
                let _ = writeln!(body, "    return {p}_to_float(o, v);");
            }
            Type::F32 => {
                let _ = writeln!(body, "    double x;\n    if (!{p}_to_float(o, &x)) return false;\n    *v = (float)x;\n    return true;");
            }
            Type::Bool => {
                let _ = writeln!(body, "    return {p}_to_bool(o, v);");
            }
            Type::String => {
                let _ = writeln!(body, "    return {p}_to_text(o, v);");
            }
            Type::Array(x, n) => {
                let from = self.from_object(lang, x)?;
                let _ = writeln!(
                    body,
                    "    memset(v, 0, sizeof *v);\n    {p}_parts s;\n    if (!{p}_open(&s, o, \"a list of {n}\")) return false;\n    bool ok = s.count == {n};\n    if (!ok) {{ char found[40]; snprintf(found, sizeof found, \"%lld\", (long long)s.count); saanru_no_fit(\"a list of {n}\", found); }}\n    for (int64_t i = 0; ok && i < {n}; i++) if (!(ok = {from}({p}_part(&s, i), &v->data[i]))) saanru_no_fit_at(i);\n    {p}_close(&s);\n    if (!ok) {{ {undo}}}\n    return ok;"
                );
            }
            Type::Tuple(ts) => {
                let n = ts.len();
                let _ = writeln!(
                    body,
                    "    memset(v, 0, sizeof *v);\n    {p}_parts s;\n    if (!{p}_open(&s, o, \"a tuple of {n}\")) return false;\n    bool ok = s.count == {n};\n    if (!ok) {{ char found[40]; snprintf(found, sizeof found, \"%lld\", (long long)s.count); saanru_no_fit(\"a tuple of {n}\", found); }}"
                );
                for (i, x) in ts.iter().enumerate() {
                    let from = self.from_object(lang, x)?;
                    let _ = writeln!(body, "    if (ok && !(ok = {from}({p}_part(&s, {i}), &v->f{i}))) saanru_no_fit_at({i});");
                }
                let _ = writeln!(body, "    {p}_close(&s);\n    if (!ok) {{ {undo}}}\n    return ok;");
            }
            Type::App(..) => {
                let x = self.buffer_elem_of(t).unwrap_or(Type::Never);
                body.push_str("    memset(v, 0, sizeof *v);\n");
                self.list_from(&mut body, lang, &x, "v->data", "v->len", "", &undo)?;
            }
            Type::Named(n) => match self.known(t) {
                Some(Known::Vec(x)) => {
                    body.push_str("    memset(v, 0, sizeof *v);\n");
                    self.list_from(&mut body, lang, &x, "v->v_buf.data", "v->v_buf.len", "v->v_len = v->v_cap = v->v_buf.len; ", &undo)?;
                }
                Some(Known::Maybe(x)) => {
                    let (from, tag) = (self.from_object(lang, &x)?, format!("saanru_tag_{}", mangle(n)));
                    let xt = self.reg.ctype(&x);
                    let kept = if self.is_boxed(n, "Yes", 0) { format!("{}(x)", self.box_fn("new", &x)?) } else { "x".to_string() };
                    let _ = writeln!(body, "    memset(v, 0, sizeof *v);\n    v->tag = {tag}_No;\n    if ({p}_none(o)) return true;\n    {xt} x;\n    if (!{from}(o, &x)) return false;\n    v->u.Yes.f0 = {kept};\n    v->tag = {tag}_Yes;\n    return true;");
                }
                Some(Known::Map(k, x)) => self.map_from(&mut body, lang, t, "v->", &k, Some(&x), &undo)?,
                Some(Known::Set(k)) => self.map_from(&mut body, lang, &Type::Named(crate::mono::spec_name("std::map::Map", &[k.clone(), Type::Bool])), "v->v_m.", &k, None, &undo)?,
                Some(Known::Result(..)) => return Err(format!("a `{t}` has no counterpart in {}", lang.name())),
                None if self.enums.contains_key(n) => {
                    let names: Vec<String> = self.enums[n].iter().map(|(v, _)| v.clone()).collect();
                    let listed = names.iter().map(|v| format!("`{v}`")).collect::<Vec<_>>().join(", ");
                    let _ = writeln!(body, "    memset(v, 0, sizeof *v);\n    saanru_string s;\n    if (!{p}_to_text(o, &s)) return false;\n    bool ok = true;\n    saanru_str is = {{ s.ptr, s.len }};");
                    for v in &names {
                        let _ = writeln!(body, "    if (saanru_str_eq(is, (saanru_str){{ \"{v}\", {} }})) v->tag = saanru_tag_{}_{};\n    else", v.len(), mangle(n), mangle(v));
                    }
                    let _ = writeln!(body, "    {{ char found[80]; snprintf(found, sizeof found, \"%.*s\", (int)(s.len < 70 ? s.len : 70), s.ptr ? s.ptr : \"\"); ok = saanru_no_fit({}, found); }}\n    saanru_string_drop(s);\n    return ok;", c_string(&format!("one of {listed}")));
                }
                None => {
                    let raw = self.extern_structs.contains(n);
                    body.push_str("    memset(v, 0, sizeof *v);\n");
                    for (f, x) in &self.checked.structs.get(n).cloned().unwrap_or_default() {
                        let from = self.from_object(lang, x)?;
                        let field = if raw { f.clone() } else { format!("v_{f}") };
                        let xt = self.reg.ctype(x);
                        let lacks = match (self.known(x), x) {
                            (Some(Known::Maybe(_)), Type::Named(m)) => Some(format!("saanru_tag_{}_No", mangle(m))),
                            _ => None,
                        };
                        let _ = writeln!(body, "    {{\n        static void* k;\n        void* f = {p}_field(o, &k, \"{f}\", {});", lacks.is_some());
                        let _ = writeln!(body, "        {xt} x;\n        bool ok = f && {from}(f, &x);\n        {p}_field_done(f);");
                        if let Some(no) = &lacks {
                            let _ = writeln!(body, "        if (!f && !{p}_failed()) {{ memset(&x, 0, sizeof x); x.tag = {no}; ok = true; }}");
                        }
                        let _ = writeln!(body, "        if (!ok) {{ {undo}return f ? saanru_no_fit_in(\".{f}\") : false; }}\n        v->{field} = x;\n    }}");
                    }
                    body.push_str("    return true;\n");
                }
            },
            _ => return Err(format!("a `{t}` has no counterpart in {}", lang.name())),
        }
        body.push_str("}\n");
        self.closures.push_str(&body);
        Ok(name)
    }

    #[allow(clippy::too_many_arguments)]
    fn list_from(&mut self, body: &mut String, lang: Lang, x: &Type, data: &str, len: &str, done: &str, undo: &str) -> Result<(), String> {
        let p = prefix(lang);
        let st = self.reg.stored_ctype(x);
        if let Some(kind) = number_kind(x) {
            let _ = writeln!(body, "    void* numbers; int64_t count;\n    int shown = {p}_to_numbers(o, '{kind}', &numbers, &count);\n    if (shown < 0) return false;\n    if (shown) {{ {data} = ({st}*)numbers; {len} = count; {done}return true; }}");
        }
        let (from, xt) = (self.from_object(lang, x)?, self.reg.ctype(x));
        let _ = writeln!(
            body,
            "    {p}_parts s;\n    if (!{p}_open(&s, o, \"a list\")) return false;\n    {data} = s.count ? ({st}*)saanru_hdr_alloc((int64_t)sizeof({st}) * s.count) : NULL;\n    for (int64_t i = 0; i < s.count; i++) {{\n        {xt} x;\n        if (!{from}({p}_part(&s, i), &x)) {{ {len} = i; {undo}{p}_close(&s); return saanru_no_fit_at(i); }}\n        {data}[i] = ({st})x;\n    }}\n    {len} = s.count; {done}\n    {p}_close(&s);\n    return true;"
        );
        if number_kind(x).is_none() {
            // A cast to the type of an aggregate is no C.
            *body = body.replace(&format!("({st})x"), "x");
        }
        Ok(())
    }

    /// Fills the `Map` at `at`, of type `map`, from pairs, or from a set without `value`.
    #[allow(clippy::too_many_arguments)]
    fn map_from(&mut self, body: &mut String, lang: Lang, map: &Type, at: &str, key: &Type, value: Option<&Type>, undo: &str) -> Result<(), String> {
        let p = prefix(lang);
        let (kf, kt, ks) = (self.from_object(lang, key)?, self.reg.ctype(key), self.reg.stored_ctype(key));
        let plain = |t: &Type, st: &str| if number_kind(t).is_some() { format!("({st})") } else { String::new() };
        let kc = plain(key, &ks);
        let open = if value.is_some() { "open_pairs(&s, o)" } else { "open(&s, o, \"a set\")" };
        let first = if value.is_some() { format!("{p}_pair_part(&s, i, 0)") } else { format!("{p}_part(&s, i)") };
        let other = value.cloned().unwrap_or(Type::Bool);
        let (xt, xs) = (self.reg.ctype(&other), self.reg.stored_ctype(&other));
        let xc = plain(&other, &xs);
        let _ = writeln!(body, "    memset(v, 0, sizeof *v);\n    {p}_parts s;\n    if (!{p}_{open}) return false;");
        let _ = writeln!(body, "    if (s.count) {{ {at}v_keys.v_buf.data = ({ks}*)saanru_hdr_alloc((int64_t)sizeof({ks}) * s.count); {at}v_values.v_buf.data = ({xs}*)saanru_hdr_alloc((int64_t)sizeof({xs}) * s.count); }}");
        let get = match value {
            Some(x) => format!("{}({p}_pair_part(&s, i, 1), &x)", self.from_object(lang, x)?),
            None => "(x = true)".to_string(),
        };
        let drop_key = self.drop_fn(key)?.map_or(String::new(), |d| format!("{d}(&k); "));
        let _ = writeln!(
            body,
            "    for (int64_t i = 0; i < s.count; i++) {{\n        {kt} k; {xt} x;\n        bool ok = {kf}({first}, &k);\n        if (ok && !(ok = {get})) {{ {drop_key}}}\n        {at}v_keys.v_buf.len = {at}v_values.v_buf.len = i;\n        if (!ok) {{ {undo}{p}_close(&s); return saanru_no_fit_at(i); }}\n        {at}v_keys.v_buf.data[i] = {kc}k; {at}v_values.v_buf.data[i] = {xc}x;\n    }}"
        );
        let _ = writeln!(body, "    {at}v_keys.v_buf.len = {at}v_keys.v_len = {at}v_keys.v_cap = {at}v_values.v_buf.len = {at}v_values.v_len = {at}v_values.v_cap = s.count;\n    {p}_close(&s);");
        let settle = self.callee(&format!("{map}::settle"));
        let whole = at.strip_suffix("->").or(at.strip_suffix('.')).map_or(String::new(), |m| if at.ends_with('.') { format!("&{m}") } else { m.to_string() });
        let _ = writeln!(body, "    {settle}{whole});\n    return true;");
        Ok(())
    }

    /// How the other language calls a function of type `t`: a `saanru_callable_kind`.
    fn callable(&mut self, lang: Lang, t: &Type, params: &[Type], ret: &Type) -> Result<String, String> {
        let kind = format!("{}_call_{}", prefix(lang), mangle(&t.to_string()));
        if !self.emitted_call_helpers.insert(kind.clone()) {
            return Ok(kind);
        }
        let (ct, rt) = (self.reg.ctype(t), self.reg.ctype(ret));
        let (mut fields, mut take, mut given) = (String::new(), String::new(), String::new());
        for (i, x) in params.iter().enumerate() {
            let (from, xt) = (self.from_object(lang, x)?, self.reg.ctype(x));
            let _ = write!(fields, "{xt} a{i}; ");
            let _ = write!(take, "    if (!{from}(a[{i}], &x->a{i})) {{ {given}return saanru_no_fit_in(\"argument {}\"); }}\n", i + 1);
            if let Some(d) = self.drop_fn(x)? {
                let _ = write!(given, "{d}(&x->a{i}); ");
            }
        }
        let args: String = (0..params.len()).map(|i| format!(", x->a{i}")).collect();
        let drop_result = self.drop_fn(ret)?.map_or(String::new(), |d| format!("{d}(&x->r); "));
        let drop = self.drop_fn(t)?.unwrap_or_default();
        let object = match (self.known(ret), ret) {
            (Some(Known::Result(good)), Type::Named(n)) => {
                let into = self.into_object(lang, &good)?;
                format!("x->r.tag == saanru_tag_{}_Ok ? {into}(&x->r.u.Ok.f0) : saanru_callable_failed((saanru_str){{ x->r.u.Err.f0.ptr, x->r.u.Err.f0.len }})", mangle(n))
            }
            _ => format!("{}(&x->r)", self.into_object(lang, ret)?),
        };
        let _ = write!(
            self.closures,
            "typedef struct {{ {fields}{rt} r; }} {kind}_frame;
static bool {kind}_take(void* frame, void* const* a) {{\n    {kind}_frame* x = ({kind}_frame*)frame; (void)x; (void)a;\n{take}    return true;\n}}
static void {kind}_run(void* of, void* frame) {{ {ct}* f = ({ct}*)of; {kind}_frame* x = ({kind}_frame*)frame; x->r = f->f(f->env{args}); }}
static void* {kind}_give(void* frame) {{ {kind}_frame* x = ({kind}_frame*)frame; void* o = {object}; {drop_result}return o; }}
static void {kind}_drop(void* of) {{ {drop}(({ct}*)of); }}
static const saanru_callable_kind {kind} = {{ {kind}_take, {kind}_run, {kind}_give, {kind}_drop, {}, sizeof({kind}_frame) }};\n",
            params.len()
        );
        Ok(kind)
    }
}

impl CGen<'_> {
    /// The body of an `extern rust fn`: a call of what `src/glue.rs` makes for it.
    fn rust_call(&mut self) -> Result<String, String> {
        let f = self.current_decl.ok_or("internal: Rust is called outside of its function")?;
        let symbol = f.c_symbol.clone().unwrap_or_default();
        let (at, ct) = (f.span.code(), self.reg.ctype(&f.ret));
        self.rust_functions.push((crate::glue::shown_name(f).to_string(), at));
        if crate::glue::is_scalar(f) {
            let types: Vec<String> = f.params.iter().map(|(_, t)| self.reg.ctype(t)).collect();
            let args: Vec<String> = f.params.iter().map(|(n, _)| format!("v_{n}")).collect();
            let types = if types.is_empty() { "void".to_string() } else { types.join(", ") };
            let _ = writeln!(self.protos, "extern {ct} {symbol}({types});");
            return Ok(format!("({{ {ct} __o = {symbol}({}); SAANRU_RUST_WENT(); __o; }})", args.join(", ")));
        }
        let (mut args, mut before, mut after) = (String::new(), String::new(), String::new());
        for (i, (n, t)) in f.params.iter().enumerate() {
            let _ = write!(args, "{}v_{n}, ", if matches!(t, Type::Ref(..)) { "" } else { "&" });
            match t {
                Type::Ref(x, true) if matches!(self.known(x), Some(Known::Vec(e)) if e.is_numeric() || e == Type::Bool) => {
                    // What is written there must not show in a copy of the value.
                    if let Some(own) = self.own_fn(x)? {
                        let _ = write!(before, "{own}(v_{n}); ");
                    }
                }
                Type::Fn(params, r) => {
                    self.result_end(r)?;
                    for x in params {
                        match x {
                            Type::Ref(x, _) if !matches!(&**x, Type::Named(m) if self.checked.opaque.contains_key(m)) => self.result_end(x)?,
                            _ => {}
                        }
                    }
                }
                Type::Ref(x, true) if !matches!(&**x, Type::Named(m) if self.checked.opaque.contains_key(m)) => {
                    // A new value takes the place of the old one.
                    if let Some(drop) = self.drop_fn(x)? {
                        let xt = self.reg.ctype(x);
                        let _ = write!(before, "{xt} __b{i} = *v_{n}; ");
                        let _ = write!(after, "{drop}(&__b{i}); ");
                    }
                }
                _ => {}
            }
        }
        let types: String = f.params.iter().map(|_| "const void*, ").collect();
        let _ = writeln!(self.protos, "extern void {symbol}({types}void*);");
        if let Some(index) = self.index_maps(&f.ret)? {
            let _ = write!(after, "{index}(&__o); ");
        }
        Ok(format!("({{ {ct} __o; {before}{symbol}({args}&__o); SAANRU_RUST_WENT(); {after}__o; }})"))
    }

    /// What Rust calls when it has what a function of Saanru returned, a `t`, or when that
    /// function has seen what it was lent.
    fn result_end(&mut self, t: &Type) -> Result<(), String> {
        let name = crate::glue::result_end(t);
        if t.is_numeric() || matches!(t, Type::Bool | Type::Unit) || !self.emitted_call_helpers.insert(name.clone()) {
            return Ok(());
        }
        let ct = self.reg.ctype(t);
        let drop = self.drop_fn(t)?.map_or(String::new(), |d| format!("{d}(({ct}*)x);"));
        let _ = writeln!(self.closures, "void {name}(void* x) {{ (void)x; {drop} }}");
        Ok(())
    }

    /// The function that gives every `Map` in a `t` its table, if there can be one.
    fn index_maps(&mut self, t: &Type) -> Result<Option<String>, String> {
        let checked = self.checked;
        if !crate::check::type_contains(t, &checked.structs, &checked.enums, &|t| matches!(checked.known(t), Some(Known::Map(..)))) {
            return Ok(None);
        }
        let name = format!("saanru_index_{}", mangle(&t.to_string()));
        if !self.emitted_call_helpers.insert(name.clone()) {
            return Ok(Some(name));
        }
        let ct = self.reg.ctype(t);
        let _ = writeln!(self.protos, "static void {name}({ct}* v);");
        let mut body = format!("static void {name}({ct}* v) {{\n");
        match (t, self.known(t)) {
            (_, Some(Known::Map(_, x))) => {
                if let Some(f) = self.index_maps(&x)? {
                    let _ = writeln!(body, "    for (int64_t i = 0; i < v->v_values.v_len; i++) {f}(&v->v_values.v_buf.data[i]);");
                }
                // As `insert` makes it.
                let index = self.callee(&format!("{t}::index"));
                let _ = writeln!(body, "    int64_t slots = 32;\n    while (slots < 2 * v->v_keys.v_len) slots *= 2;\n    if (v->v_keys.v_len > 8) {index}v, slots);");
            }
            (_, Some(Known::Set(k))) => {
                let map = Type::Named(crate::mono::spec_name("std::map::Map", &[k, Type::Bool]));
                if let Some(f) = self.index_maps(&map)? {
                    let _ = writeln!(body, "    {f}(&v->v_m);");
                }
            }
            (_, Some(Known::Vec(x))) => {
                if let Some(f) = self.index_maps(&x)? {
                    let _ = writeln!(body, "    for (int64_t i = 0; i < v->v_len; i++) {f}(&v->v_buf.data[i]);");
                }
            }
            (Type::Array(x, n), _) => {
                if let Some(f) = self.index_maps(x)? {
                    let _ = writeln!(body, "    for (int64_t i = 0; i < {n}; i++) {f}(&v->data[i]);");
                }
            }
            (Type::Tuple(ts), _) => {
                for (i, x) in ts.iter().enumerate() {
                    if let Some(f) = self.index_maps(x)? {
                        let _ = writeln!(body, "    {f}(&v->f{i});");
                    }
                }
            }
            (Type::Named(n), _) => {
                for (f, x) in &checked.structs.get(n).cloned().unwrap_or_default() {
                    if let Some(index) = self.index_maps(x)? {
                        let _ = writeln!(body, "    {index}(&v->v_{f});");
                    }
                }
                for (v, payload) in &checked.enums.get(n).cloned().unwrap_or_default() {
                    for (i, x) in payload.iter().enumerate() {
                        if let Some(index) = self.index_maps(x)? {
                            let at = self.payload_at("(*v)", n, v, i, x);
                            let _ = writeln!(body, "    if (v->tag == saanru_tag_{}_{}) {index}(&{at});", mangle(n), mangle(v));
                        }
                    }
                }
            }
            _ => {}
        }
        body.push_str("}\n");
        self.closures.push_str(&body);
        Ok(Some(name))
    }
}

/// A function of JavaScript for one operation: what Saanru computes for it, and the modules
/// that it uses, each with its name there.
#[derive(Default)]
struct Script<'a> {
    operands: Vec<&'a Expr>,
    names: Vec<String>,
    modules: Vec<(String, String)>,
}

impl<'a> Script<'a> {
    /// `wish` as a name in the function, or another one. Messages of JavaScript mention it.
    fn free_name(&self, wish: &str, other: String) -> String {
        let plain = wish.starts_with(|c: char| c.is_ascii_alphabetic()) && wish.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
        let taken = self.names.iter().chain(self.modules.iter().map(|(_, n)| n)).any(|n| n == wish);
        // `a7` may still come up, and `Symbol` is in the code of a loop.
        let own = wish == "Symbol" || wish.strip_prefix('a').is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()));
        if plain && !taken && !own && !crate::raw::is_reserved(Lang::Js, wish) { wish.to_string() } else { other }
    }

    fn operand(&mut self, x: &'a Expr) -> String {
        let value = if let ExprKind::Cast(inner, Type::Foreign(_)) = &x.kind { inner } else { x };
        let wish = if let ExprKind::Var(n) = &value.kind { n } else { "" };
        let name = self.free_name(wish, format!("a{}", self.operands.len()));
        self.operands.push(x);
        self.names.push(name.clone());
        name
    }

    fn module(&mut self, module: String) -> String {
        if let Some((_, name)) = self.modules.iter().find(|(m, _)| *m == module) {
            return name.clone();
        }
        let wish = if module.starts_with("own:") { "" } else { module.rsplit([':', '/']).next().unwrap_or_default() };
        let name = self.free_name(wish, format!("${}", self.modules.len()));
        self.modules.push((module, name.clone()));
        name
    }
}

/// `x` as JavaScript has it, if it is a literal.
fn js_literal(x: &Expr) -> Option<String> {
    let ExprKind::Cast(x, Type::Foreign(_)) = &x.kind else { return None };
    let whole = |n: i128| if n.abs() <= 1 << 53 { format!("({n})") } else { format!("({n}n)") };
    Some(match &x.kind {
        ExprKind::Str(s) => crate::json_str(s),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Int(n) => whole((*n).into()),
        ExprKind::Unary(UnOp::Neg, x) => match &x.kind {
            ExprKind::Int(n) => whole(-i128::from(*n)),
            ExprKind::Float(x) if x.is_finite() => format!("(-{x:?})"),
            _ => return None,
        },
        ExprKind::Float(x) if x.is_finite() => format!("({x:?})"),
        _ => return None,
    })
}

fn text_of(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Str(s) => Some(s),
        _ => None,
    }
}
