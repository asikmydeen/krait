//! What rustc gets for a program with `extern rust` in it: a function for the linker for each
//! one that the program calls, the structs and enums that go there as Rust has them, and the
//! code that the program itself has in Rust, in a file for each of its files.

use crate::ast::*;
use crate::check::{Checked, Known};
use crate::codegen_c::mangle;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::fmt::Write as _;

pub const PRELUDE: &str = include_str!("../runtime/glue.rs");

pub struct Glue {
    pub root: String,
    /// What each file of the program with Rust in it becomes. `root` has the module `code_N`
    /// for the one at `N`, without its path.
    pub files: Vec<GlueFile>,
    /// Where the program declares what each symbol is for.
    pub places: Vec<(String, String)>,
}

pub struct GlueFile {
    /// The path as the user knows it.
    pub path: String,
    /// First the code that is in the file, at the lines it has there, then what calls it.
    pub text: String,
    /// How many lines the first part has.
    pub own: usize,
}

impl Glue {
    /// Where `root` says that the file `i` is.
    pub fn place(i: usize) -> String {
        format!("@SAANRU_FILE_{i}@")
    }
}

/// For the code of the program: see `print` in `glue.rs`.
const MACROS: &str = "#[allow(unused_macros)]
macro_rules! saanru_settled { ($e:expr) => {{ use crate::saanru::{AsFuture, AsItIs}; (&crate::saanru::Given(std::cell::Cell::new(Some($e)))).settled() }} }
#[allow(unused_macros)]
macro_rules! print { ($($t:tt)*) => { crate::saanru::print(format_args!($($t)*)) } }
#[allow(unused_macros)]
macro_rules! saanru_said { ($e:expr) => {{ use crate::saanru::{ByDebug, ByDisplay, BySource}; (&&&crate::saanru::Said(&$e)).said() }} }
#[allow(unused_macros)]
macro_rules! println { () => { crate::saanru::print(format_args!(\"\\n\")) }; ($($t:tt)*) => { crate::saanru::print(format_args!(\"{}\\n\", format_args!($($t)*))) } }
";

const QUIET: &str = "#[allow(unused, dead_code, non_snake_case, non_camel_case_types, improper_ctypes_definitions, private_interfaces, async_fn_in_trait, clippy::all)]";

/// The program starts in the file `main`, and `wanted` says which symbols its C uses.
/// With `serde`, the structs and enums of the program can be read and written by it.
pub fn generate(main: &str, program: &Program, checked: &Checked, serde: bool, wanted: impl Fn(&str) -> bool) -> Glue {
    let mut extern_structs = HashSet::new();
    let mut theirs = HashMap::new();
    for item in &program.items {
        let (name, span, rust) = match item {
            Item::Struct(StructDecl { name, span, opaque: Some(Opaque { rust: Some(rust), .. }), .. }) => (name, span, rust),
            Item::Struct(StructDecl { name, span, rust: Some(rust), .. }) => (name, span, rust),
            Item::Enum(EnumDecl { name, span, rust: Some(rust), .. }) => (name, span, rust),
            Item::Struct(StructDecl { name, is_extern: true, .. }) => {
                extern_structs.insert(name.clone());
                continue;
            }
            _ => continue,
        };
        theirs.insert(name.as_str(), (*span, rust.as_str()));
    }
    let catches = crate::codegen_c::catches(program);
    let mut g = Gen { main, program, checked, extern_structs, theirs, made: HashSet::new(), types: String::new(), files: Vec::new(), name: String::new(), serde, catches };
    let mut drops = String::new();
    let mut places = Vec::new();
    for item in &program.items {
        match item {
            Item::Fn(f) if f.is_rust() && f.c_symbol.as_deref().is_some_and(&wanted) => {
                places.push((f.c_symbol.clone().unwrap_or_default(), format!("{}:{}:{}", f.span.file_name(main), f.span.line, f.span.col)));
                let i = g.file(f.span);
                if let Some(Foreign { source: Source::Code { text, at }, .. }) = &f.foreign {
                    let (head, types) = (g.head(f, i), g.types_of(f));
                    g.files[i].pieces.push((at.line, format!("{}{{{types}{}}}{}", head.0, text, head.1)));
                }
                let call = g.wrapper(f);
                g.files[i].calls.push_str(&call);
            }
            Item::Struct(StructDecl { name, span, opaque: Some(Opaque { rust: Some(_), drop, .. }), .. }) if wanted(drop) => {
                places.push((drop.clone(), format!("{}:{}:{}", span.file_name(main), span.line, span.col)));
                let ty = g.rust(&Type::Named(name.clone()));
                let _ = writeln!(drops, "#[no_mangle]\npub unsafe extern \"C\" fn {drop}(x: *mut std::ffi::c_void) {{ saanru::drop_value::<{ty}>(x) }}");
            }
            _ => {}
        }
    }
    let mut root = format!("{QUIET}\npub mod saanru {{\n{PRELUDE}}}\n{QUIET}\npub mod types {{\nuse super::saanru::{{self, Give, Take}};\nuse std::mem::ManuallyDrop;\n{}}}\n{MACROS}", g.types);
    for (i, file) in g.files.iter().enumerate() {
        // Of two with one name, the file means its own.
        let own = format!("crate::code_{i}::");
        let mut names: BTreeMap<&str, &str> = BTreeMap::new();
        for (short, full) in &file.names {
            let known = names.entry(short).or_insert(full);
            if full.starts_with(&own) {
                *known = full;
            }
        }
        let names: String = names.iter().map(|(short, full)| format!("pub type {short} = {full};\n")).collect();
        let _ = write!(root, "{QUIET}\npub mod names_{i} {{\n{names}}}\n{QUIET}\n#[path = \"{}\"]\nmod code_{i};\n", Glue::place(i));
    }
    let _ = writeln!(root, "{QUIET}\nmod drops {{\nuse super::saanru;\n{drops}}}");
    let files = g.files.into_iter().enumerate().map(|(i, f)| f.finished(i)).collect();
    Glue { root, files, places }
}

struct File {
    path: String,
    /// What the file has in Rust beside functions, padded to its lines.
    rest: String,
    pieces: Vec<(usize, String)>,
    /// The types of the program that its functions use, by the names they have there.
    names: BTreeSet<(String, String)>,
    /// Those that it declares with `extern rust type`, as they are to be found from outside.
    types: String,
    /// The functions that C calls.
    calls: String,
}

impl File {
    fn finished(mut self, i: usize) -> GlueFile {
        let mut lines: Vec<String> = self.rest.lines().map(str::to_string).collect();
        self.pieces.sort();
        for (at, piece) in &self.pieces {
            for (k, line) in piece.lines().enumerate() {
                let n = at - 1 + k;
                if lines.len() <= n {
                    lines.resize(n + 1, String::new());
                }
                if !lines[n].is_empty() {
                    lines[n].push(' ');
                }
                lines[n].push_str(line);
            }
        }
        let first = lines.first().cloned().unwrap_or_default();
        let rest = lines.get(1..).unwrap_or_default().join("\n");
        let own = lines.len().max(1);
        let calls = format!("mod saanru_calls {{\nuse super::*;\nuse crate::saanru::{{self, Give, Take, Back}};\n{}}}\n", self.calls);
        let text = format!("use crate::{{saanru, names_{i}::*}}; {first}\n{rest}\n{}{calls}", self.types);
        GlueFile { path: self.path, text, own }
    }
}

struct Gen<'a> {
    main: &'a str,
    program: &'a Program,
    checked: &'a Checked,
    extern_structs: HashSet<String>,
    /// What the program declares as types that Rust has: where, and what they are there.
    theirs: HashMap<&'a str, (Span, &'a str)>,
    /// The types that have what they need.
    made: HashSet<String>,
    types: String,
    files: Vec<File>,
    /// The function that is being written, as a text of C in Rust.
    name: String,
    serde: bool,
    /// Whether an error of Saanru can go on after it has left what Rust has on the stack.
    catches: bool,
}

/// How long Rust has what a parameter lends.
#[derive(Clone, Copy, PartialEq)]
enum For {
    Call,
    /// The call may call Saanru, which can have the same value.
    CallBack,
    /// As long as the result, which refers to it.
    Result,
}

/// How one parameter gets to Rust: its type there, what to do before the call, what to hand
/// over, and what to do after.
struct Param {
    ty: String,
    before: String,
    value: String,
    after: String,
}

/// The same for a parameter of a function that Rust calls: its layout is that of what goes to
/// Saanru.
#[derive(Default)]
struct Given {
    ty: String,
    layout: String,
    before: String,
    value: String,
}

fn word(name: &str) -> String {
    if crate::raw::is_reserved(Lang::Rust, name) && !matches!(name, "self" | "Self" | "super" | "crate") { format!("r#{name}") } else { name.to_string() }
}

fn is_plain(t: &Type) -> bool {
    t.is_numeric() || *t == Type::Bool
}

/// The name of a type without its module.
fn short(name: &str) -> &str {
    name.split('<').next().unwrap_or(name).rsplit("::").next().unwrap_or(name)
}

impl Gen<'_> {
    /// The entry for the file that `span` is in.
    fn file(&mut self, span: Span) -> usize {
        let guest = self.program.guests.iter().find(|g| g.lang == Lang::Rust && g.id == span.file);
        let path = guest.map(|g| g.file.clone()).unwrap_or_else(|| span.file_name(self.main));
        self.files.iter().position(|f| f.path == path).unwrap_or_else(|| {
            let rest = guest.map(|g| g.source.clone()).unwrap_or_default();
            self.files.push(File { path, rest, pieces: Vec::new(), names: BTreeSet::new(), types: String::new(), calls: String::new() });
            self.files.len() - 1
        })
    }

    /// What the type `n` is in Rust, if the program declares that. Its text means what it
    /// does in the file where it is.
    fn declared(&mut self, n: &str) -> Option<String> {
        let (span, text) = *self.theirs.get(n)?;
        let i = self.file(span);
        let name = format!("saanru_{}", mangle(n));
        if self.made.insert(name.clone()) {
            let _ = writeln!(self.files[i].types, "pub(crate) type {name} = {text};");
        }
        Some(format!("crate::code_{i}::{name}"))
    }

    /// The type of Rust `t`, for a value that is there during a call: any lifetime will do.
    fn declared_for_call(&mut self, t: &Type) -> String {
        let full = self.rust(t);
        let Type::Named(n) = t else { return full };
        let Some((span, text)) = self.theirs.get(n.as_str()).copied() else { return full };
        let parts: Vec<&str> = text.split(crate::lexer::STATIC).collect();
        if parts.len() == 1 {
            return full;
        }
        let name = format!("saanru_{}_in", mangle(n));
        let i = self.file(span);
        if self.made.insert(name.clone()) {
            let lives: Vec<String> = (1..parts.len()).map(|i| format!("'a{i}")).collect();
            let of: String = parts.iter().enumerate().map(|(i, p)| if i == 0 { p.to_string() } else { format!("'a{i}{p}") }).collect();
            let _ = writeln!(self.files[i].types, "pub(crate) type {name}<{}> = {of};", lives.join(", "));
        }
        format!("crate::code_{i}::{name}<{}>", vec!["'_"; parts.len() - 1].join(", "))
    }

    /// The type of Rust for values of `t`. The checker has seen to it that there is one.
    fn rust(&mut self, t: &Type) -> String {
        match t {
            Type::Unit => "()".to_string(),
            Type::String => "std::string::String".to_string(),
            Type::Str => "&str".to_string(),
            Type::Array(x, n) => format!("[{}; {n}]", self.rust(x)),
            Type::Tuple(ts) => format!("({},)", ts.iter().map(|t| self.rust(t)).collect::<Vec<_>>().join(", ")),
            Type::Fn(ps, r) => {
                let ps: Vec<String> = ps.iter().enumerate().map(|(i, t)| self.given(t, i).ty).collect();
                format!("impl Fn({}) -> {}", ps.join(", "), self.rust(r))
            }
            Type::Named(n) => match self.checked.known(t) {
                Some(Known::Vec(x)) => format!("std::vec::Vec<{}>", self.rust(&x)),
                Some(Known::Map(k, x)) => format!("std::collections::HashMap<{}, {}>", self.rust(&k), self.rust(&x)),
                Some(Known::Set(x)) => format!("std::collections::HashSet<{}>", self.rust(&x)),
                Some(Known::Maybe(x)) => format!("std::option::Option<{}>", self.rust(&x)),
                Some(Known::Result(x)) => format!("std::result::Result<{}, std::string::String>", self.rust(&x)),
                None if self.checked.opaque.contains_key(n) => self.declared(n).unwrap_or_default(),
                None => {
                    self.make(n);
                    format!("crate::types::T_{}", mangle(n))
                }
            },
            t => t.to_string(),
        }
    }

    /// The type with the layout that `t` has in Saanru. In a `Vec` it is `packed`.
    fn layout(&mut self, t: &Type, packed: bool) -> String {
        match t {
            t if t.is_integer() && !packed && !matches!(t, Type::I64 | Type::U64) => format!("saanru::Narrow<{t}>"),
            Type::Unit => "saanru::Unit".to_string(),
            Type::String => "saanru::Text".to_string(),
            Type::Str => "saanru::Str".to_string(),
            Type::Array(x, n) => format!("[{}; {n}]", self.layout(x, false)),
            Type::Tuple(ts) => format!("saanru::Tuple{}<{}>", ts.len(), ts.iter().map(|t| self.layout(t, false)).collect::<Vec<_>>().join(", ")),
            Type::Fn(..) => "saanru::Function".to_string(),
            Type::Named(n) => match self.checked.known(t) {
                Some(Known::Vec(x)) => format!("saanru::List<{}>", self.layout(&x, true)),
                Some(Known::Map(k, x)) => format!("saanru::Dict<{}, {}>", self.layout(&k, true), self.layout(&x, true)),
                Some(Known::Set(x)) => format!("saanru::Items<{}>", self.layout(&x, true)),
                Some(Known::Maybe(x)) => format!("saanru::Maybe<{}>", self.layout(&x, false)),
                Some(Known::Result(x)) => format!("saanru::Outcome<{}>", self.layout(&x, false)),
                None if self.checked.opaque.contains_key(n) => format!("saanru::Handle<{}>", self.rust(t)),
                None => {
                    self.make(n);
                    format!("crate::types::K_{}", mangle(n))
                }
            },
            t => t.to_string(),
        }
    }

    /// The struct or enum `n` in Rust, and as Saanru has it.
    fn make(&mut self, n: &str) {
        if !self.made.insert(n.to_string()) {
            return;
        }
        let id = mangle(n);
        let checked = self.checked;
        // Whether a value there can be copied is not known of every type.
        let holds = |t: &Type| crate::check::type_contains(t, &checked.structs, &checked.enums, &|t| matches!(t, Type::Named(n) if checked.opaque.contains_key(n)));
        let this = Type::Named(n.to_string());
        // serde has nothing for longer arrays.
        let long = crate::check::type_contains(&this, &checked.structs, &checked.enums, &|t| matches!(t, Type::Array(_, n) if *n > 32));
        let derive = match (holds(&this), self.serde && !long) {
            (true, _) => "",
            (false, true) => "#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)] ",
            (false, false) => "#[derive(Clone, Debug, PartialEq)] ",
        };
        // Its own name is what Rust shows and writes.
        let own = word(short(n));
        let named = |kind: &str, derive: &str, body: &str| format!("pub mod of_{id} {{ {derive}pub {kind} {own} {{ {body}}} }}\npub use of_{id}::{own} as T_{id};");
        // A crate has its own, which may have more than the program knows.
        let theirs = self.declared(n);
        let mut out = String::new();
        if let Some(fields) = checked.structs.get(n) {
            let packed = self.extern_structs.contains(n);
            let (mut there, mut here, mut take, mut give) = (String::new(), String::new(), String::new(), String::new());
            for (f, t) in fields {
                // Those of a tuple struct are `_0` and so on in Saanru.
                let f = f.strip_prefix('_').filter(|n| theirs.is_some() && n.parse::<u32>().is_ok()).map_or_else(|| word(f), str::to_string);
                let _ = write!(there, "pub {f}: {}, ", self.rust(t));
                let k = if f.starts_with(|c: char| c.is_ascii_digit()) { format!("_{f}") } else { f.clone() };
                let _ = write!(here, "{k}: {}, ", self.layout(t, packed));
                let _ = write!(take, "{f}: Take::take(&k.{k}), ");
                let _ = write!(give, "{k}: self.{f}.give(), ");
            }
            match &theirs {
                Some(path) => { let _ = writeln!(out, "pub type T_{id} = {path};"); }
                None => { let _ = writeln!(out, "{}", named("struct", derive, &there)); }
            }
            let _ = writeln!(
                out,
                "#[repr(C)] pub struct K_{id} {{ {here}}}\nimpl Take<K_{id}> for T_{id} {{ unsafe fn take(k: &K_{id}) -> Self {{ T_{id} {{ {take}}} }} }}\nimpl Give<K_{id}> for T_{id} {{ fn give(self) -> K_{id} {{ K_{id} {{ {give}}} }} }}"
            );
        }
        if let Some(variants) = checked.enums.get(n) {
            let (mut there, mut here, mut take, mut give) = (String::new(), String::new(), String::new(), String::new());
            for (i, (v, payload)) in variants.iter().enumerate() {
                let v = word(v);
                if payload.is_empty() {
                    let _ = write!(there, "{v}, ");
                    let _ = write!(take, "{i} => T_{id}::{v}, ");
                    let _ = write!(give, "T_{id}::{v} => K_{id} {{ tag: {i}, of: U_{id} {{ saanru_none: 0 }} }}, ");
                    continue;
                }
                let types: Vec<String> = payload.iter().map(|t| self.rust(t)).collect();
                let layouts: Vec<String> = payload.iter().map(|t| self.layout(t, false)).collect();
                let names: Vec<String> = (0..payload.len()).map(|j| format!("x{j}")).collect();
                let _ = write!(there, "{v}({}), ", types.join(", "));
                let _ = write!(here, "{v}: ManuallyDrop<saanru::Tuple{}<{}>>, ", payload.len(), layouts.join(", "));
                let _ = write!(take, "{i} => {{ let ({},) = Take::take(&*k.of.{v}); T_{id}::{v}({}) }} ", names.join(", "), names.join(", "));
                let _ = write!(give, "T_{id}::{v}({}) => K_{id} {{ tag: {i}, of: U_{id} {{ {v}: ManuallyDrop::new(({},).give()) }} }}, ", names.join(", "), names.join(", "));
            }
            let plain = match (variants.iter().all(|(_, p)| p.is_empty()), self.serde) {
                (true, true) => "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)] ",
                (true, false) => "#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)] ",
                _ => derive,
            };
            match &theirs {
                Some(path) => {
                    let _ = writeln!(out, "pub type T_{id} = {path};");
                    let text = self.theirs.get(n).map_or("", |(_, text)| text);
                    let _ = write!(give, "_ => panic!(\"`{text}` has a variant that the program does not have\"), ");
                }
                None => { let _ = writeln!(out, "{}", named("enum", plain, &there)); }
            }
            let _ = writeln!(
                out,
                "#[repr(C)] pub union U_{id} {{ {here}saanru_none: u8 }}\n#[repr(C)] pub struct K_{id} {{ tag: u32, of: U_{id} }}\nimpl Take<K_{id}> for T_{id} {{ unsafe fn take(k: &K_{id}) -> Self {{ match k.tag {{ {take}_ => unreachable!() }} }} }}\nimpl Give<K_{id}> for T_{id} {{ fn give(self) -> K_{id} {{ match self {{ {give}}} }} }}"
            );
        }
        self.types.push_str(&out);
    }

    fn is_opaque(&self, t: &Type) -> bool {
        matches!(t, Type::Named(n) if self.checked.opaque.contains_key(n))
    }

    /// Whether a value of type `t` can refer to others: a type of Rust in it has a lifetime.
    fn refers(&self, t: &Type) -> bool {
        let checked = self.checked;
        let is_it = |t: &Type| matches!(t, Type::Named(n) if checked.opaque.get(n).and_then(|c| c.rust.as_ref()).is_some_and(|r| r.contains(crate::lexer::STATIC)));
        crate::check::type_contains(t, &checked.structs, &checked.enums, &is_it)
    }

    /// Whether `f` may return the value it is called on, as functions that change one often do.
    fn is_same(&self, f: &FnDecl) -> bool {
        matches!((f.params.first(), &f.ret), (Some((_, Type::Ref(x, _))), Type::Named(n)) if **x == f.ret && self.checked.opaque.contains_key(n))
    }

    /// How long `f` has what it gets as `name`.
    fn time(&self, f: &FnDecl, name: &str) -> For {
        let named = f.foreign.as_ref().and_then(|x| x.borrows.as_ref());
        if self.refers(&f.ret) && named.is_none_or(|names| names.iter().any(|n| n == name)) {
            For::Result
        } else if f.params.iter().any(|(_, t)| matches!(t, Type::Fn(..))) {
            For::CallBack
        } else {
            For::Call
        }
    }

    /// The parameter that comes as `a`, a pointer to a value of Saanru.
    fn param(&mut self, t: &Type, a: &str, time: For) -> Param {
        let x = format!("x{}", &a[1..]);
        let simple = |ty: String, value: String| Param { ty, before: String::new(), value, after: String::new() };
        let kept = time == For::Result;
        let life = if kept { "'static " } else { "" };
        let text = || Param {
            ty: format!("&{life}str"),
            before: if kept { format!("let {x}: &'static str = keep.hold((*{a}).read().to_owned()); ") } else { String::new() },
            value: if kept { x.clone() } else { format!("saanru::lent(&call, (*{a}).read())") },
            after: String::new(),
        };
        match t {
            Type::Str => text(),
            Type::Ref(t, mutable) => {
                let list = match self.checked.known(t) {
                    Some(Known::Vec(e)) => Some(e),
                    _ => None,
                };
                let opaque = self.is_opaque(t);
                match (&**t, list) {
                    // The values stay where Saanru has them.
                    (_, Some(e)) if !*mutable && self.is_opaque(&e) => {
                        let ty = self.rust(&e);
                        let (before, value) = match time {
                            For::Call => (format!("let {x}: Vec<&{ty}> = (*{a}).slice().iter().map(|h| saanru::lent(&call, h.get())).collect(); "), format!("&{x}")),
                            For::CallBack => (format!("let {x}: Vec<&{ty}> = (*{a}).slice().iter().map(|h| saanru::lent(&call, h.get())).collect(); let _busy{x}: Vec<saanru::Busy> = (*{a}).slice().iter().map(|h| saanru::Busy::new(h, false)).collect(); "), format!("&{x}")),
                            For::Result => (format!("let {x}: &'static [&'static {ty}] = keep.hold((*{a}).slice().iter().map(|h| {{ let x = h.get(); keep.lend(h, false); x }}).collect::<Vec<_>>()); "), x),
                        };
                        Param { ty: format!("&{life}[&{life}{ty}]"), before, value, after: String::new() }
                    }
                    (Type::Str | Type::String, _) if !*mutable => text(),
                    (_, Some(e)) if is_plain(&e) => {
                        let e = self.rust(&e);
                        if *mutable {
                            simple(format!("&mut [{e}]"), format!("saanru::lent_mut(&call, (*{a}).slice_mut())"))
                        } else if kept {
                            let before = format!("let {x}: &'static [{e}] = keep.hold((*{a}).slice().to_vec()); ");
                            Param { ty: format!("&'static [{e}]"), before, value: x, after: String::new() }
                        } else {
                            simple(format!("&[{e}]"), format!("saanru::lent(&call, (*{a}).slice())"))
                        }
                    }
                    _ if opaque => {
                        let ty = self.rust(t);
                        let (m, get, lent) = if *mutable { ("mut ", "get_mut", "lent_mut") } else { ("", "get", "lent") };
                        let short = format!("saanru::{lent}(&call, (*{a}).{get}())");
                        let (before, value) = match time {
                            For::Call => (String::new(), short),
                            For::CallBack => (format!("let {x} = {short}; let _busy{x} = saanru::Busy::new(&*{a}, {mutable}); "), x),
                            For::Result => (format!("let {x} = (*{a}).{get}(); keep.lend(&*{a}, {mutable}); "), x),
                        };
                        Param { ty: format!("&{life}{m}{ty}"), before, value, after: String::new() }
                    }
                    (_, list) => {
                        let ty = self.rust(t);
                        let shown = list.filter(|_| !*mutable).map_or(ty.clone(), |e| format!("[{}]", self.rust(&e)));
                        let m = if *mutable { "mut " } else { "" };
                        if kept && !*mutable {
                            let before = format!("let {x}: &'static {ty} = keep.hold(Take::take(&*{a})); ");
                            return Param { ty: format!("&'static {shown}"), before, value: x, after: String::new() };
                        }
                        Param {
                            ty: format!("&{m}{shown}"),
                            before: format!("let {m}{x}: {ty} = Take::take(&*{a}); "),
                            value: format!("&{m}{x}"),
                            after: if *mutable { format!("{a}.write({x}.give()); ") } else { String::new() },
                        }
                    }
                }
            }
            Type::Fn(params, ret) => simple(self.rust(t), self.function(params, ret, a)),
            t => {
                let (ty, layout) = (self.rust(t), self.layout(t, false));
                let value = format!("<{ty} as Take<{layout}>>::take(&*{a})");
                simple(ty, value)
            }
        }
    }

    /// A parameter of a function that Rust calls. What is lent to it is there for that call.
    fn given(&mut self, t: &Type, i: usize) -> Given {
        let p = format!("p{i}");
        match t {
            Type::Str => Given { ty: "&str".into(), layout: "saanru::Str".into(), value: format!("saanru::Str::of({p})"), ..Given::default() },
            Type::Ref(x, mutable) if self.is_opaque(x) => {
                let (m, cast) = if *mutable { ("mut ", "*mut _") } else { ("", "*const _") };
                let full = self.rust(x);
                Given {
                    ty: format!("&{m}{}", self.declared_for_call(x)),
                    layout: format!("*const saanru::Handle<{full}>"),
                    before: format!("let h{i} = saanru::Shown::<{full}>::new({}, {p} as {cast} as *mut std::ffi::c_void, {mutable}); ", self.name),
                    value: format!("h{i}.handle()"),
                }
            }
            Type::Ref(x, _) => {
                let (ty, copy) = match (&**x, self.checked.known(x)) {
                    (Type::String, _) => ("str".to_string(), "give"),
                    (_, Some(Known::Vec(e))) => (format!("[{}]", self.rust(&e)), "give"),
                    _ => (self.rust(x), "clone().give"),
                };
                let layout = self.layout(x, false);
                let end = result_end(x);
                Given {
                    ty: format!("&{ty}"),
                    layout: format!("*const {layout}"),
                    before: format!("let k{i} = {{ extern \"C\" {{ fn {end}(x: *mut std::ffi::c_void); }} saanru::Copied::<{layout}>::new({p}.{copy}(), {end}) }}; "),
                    value: format!("k{i}.at()"),
                }
            }
            t => Given { ty: self.rust(t), layout: self.layout(t, false), value: format!("{p}.give()"), ..Given::default() },
        }
    }

    /// The function of Saanru that comes as `a`, as one of Rust.
    fn function(&mut self, params: &[Type], ret: &Type, a: &str) -> String {
        let all: Vec<Given> = params.iter().enumerate().map(|(i, t)| self.given(t, i)).collect();
        let (rust, layout) = (self.rust(ret), self.layout(ret, false));
        let each = |f: &dyn Fn(&Given) -> String| all.iter().map(f).collect::<String>();
        let head: Vec<String> = all.iter().enumerate().map(|(i, g)| format!("p{i}: {}", g.ty)).collect();
        let take = format!("<{rust} as Take<{layout}>>::take(&r)");
        let result = if is_plain(ret) || *ret == Type::Unit {
            take
        } else {
            let end = result_end(ret);
            format!("extern \"C\" {{ fn {end}(x: *mut std::ffi::c_void); }} let x = {take}; {end}(&mut r as *mut {layout} as *mut std::ffi::c_void); x")
        };
        let types = each(&|g| format!(", {}", g.layout));
        let mut call = format!("code(f.env(){})", each(&|g| format!(", {}", g.value)));
        let mut abi = "C";
        if self.catches {
            // What goes to C is computed before, and is nothing but numbers and addresses.
            let values: String = all.iter().enumerate().map(|(i, g)| format!("let g{i} = std::mem::ManuallyDrop::new({}); let g{i}: *const {} = &*g{i}; ", g.value, g.layout)).collect();
            let read: String = (0..all.len()).map(|i| format!(", std::ptr::read(g{i})")).collect();
            call = format!("{{ {values}let env = f.env(); saanru::called(|| code(env{read})) }}");
            abi = "C-unwind";
        }
        format!(
            "{{ let f = (*{a}).keep(); move |{}| -> {rust} {{ let code: unsafe extern \"{abi}\" fn(*mut std::ffi::c_void{types}) -> {layout} = std::mem::transmute(f.code()); {}let mut r = {call}; {result} }} }}",
            head.join(", "),
            each(&|g| g.before.clone()),
        )
    }

    /// What comes before the code of `f`, and after it. A method is one of a trait, so that
    /// `self` is what it is in Saanru.
    fn head(&mut self, f: &FnDecl, file: usize) -> (String, String) {
        let mut params = Vec::new();
        for (i, (n, t)) in f.params.iter().enumerate() {
            self.name_types(t, file);
            let ty = self.param(t, &format!("a{i}"), self.time(f, n)).ty;
            params.push(match n.as_str() {
                "self" if ty.starts_with("&'static mut ") => "&'static mut self".to_string(),
                "self" if ty.starts_with("&'static ") => "&'static self".to_string(),
                "self" if ty.starts_with("&mut ") => "&mut self".to_string(),
                "self" if ty.starts_with('&') => "&self".to_string(),
                "self" => "self".to_string(),
                n => format!("{}: {ty}", word(n)),
            });
        }
        self.name_types(&f.ret, file);
        let ret = match self.checked.known(&f.ret) {
            // `?` makes an error with a text of any other.
            Some(Known::Result(x)) => format!("std::result::Result<{}, saanru::Error>", self.rust(&x)),
            _ if self.is_same(f) && !waits(f) => format!("impl saanru::Back<{}>", self.rust(&f.ret)),
            _ => self.rust(&f.ret),
        };
        let own = own_name(f);
        let sig = format!("{}fn {own}({}) -> {ret} ", if waits(f) { "async " } else { "" }, params.join(", "));
        match f.params.first() {
            Some((n, t)) if n == "self" => {
                let of = match t {
                    Type::Ref(t, _) => self.rust(t),
                    t => self.rust(t),
                };
                let tr = format!("Of_{own}_{}", mangle(&f.name));
                (format!("pub trait {tr} {{ {}; }} impl {tr} for {of} {{ {sig}", sig.trim_end()), " }".to_string())
            }
            _ => (format!("pub {sig}"), String::new()),
        }
    }

    /// What the type parameters of `f` are in this copy of it, by their names.
    fn types_of(&mut self, f: &FnDecl) -> String {
        let types = f.foreign.as_ref().map_or(&[][..], |x| &x.types);
        // `&T` is what a view of text is, so there `T` is the text.
        types.iter().map(|(n, t)| format!("type {n} = {}; ", if *t == Type::Str { "str".to_string() } else { self.rust(t) })).collect()
    }

    /// The structs, enums and types of Rust in `t`, under the names they have in Saanru.
    fn name_types(&mut self, t: &Type, file: usize) {
        match t {
            Type::Ref(x, _) | Type::Array(x, _) => self.name_types(x, file),
            Type::Tuple(ts) => ts.iter().for_each(|t| self.name_types(t, file)),
            Type::Fn(ps, r) => ps.iter().chain(std::iter::once(&**r)).for_each(|t| self.name_types(t, file)),
            Type::Named(n) => match self.checked.known(t) {
                Some(Known::Vec(x) | Known::Set(x) | Known::Maybe(x) | Known::Result(x)) => self.name_types(&x, file),
                Some(Known::Map(k, x)) => [k, x].iter().for_each(|t| self.name_types(t, file)),
                None => {
                    let full = self.rust(t);
                    if !self.files[file].names.insert((short(n).to_string(), full)) {
                        return;
                    }
                    let parts: Vec<Type> = self.checked.structs.get(n).into_iter().flatten().map(|(_, t)| t.clone()).collect();
                    let values = self.checked.enums.get(n).into_iter().flatten().flat_map(|(_, p)| p.clone());
                    parts.into_iter().chain(values).for_each(|t| self.name_types(&t, file));
                }
            },
            _ => {}
        }
    }

    /// The function that C calls for `f`, in the module of the file that has it.
    fn wrapper(&mut self, f: &FnDecl) -> String {
        let symbol = f.c_symbol.as_deref().unwrap_or_default();
        let callee = match &f.foreign {
            Some(Foreign { source: Source::Path(path), .. }) => path.concat(),
            _ if f.params.first().is_some_and(|(n, _)| n == "self") => format!("Of_{0}_{1}::{0}", own_name(f), mangle(&f.name)),
            _ => own_name(f),
        };
        // A path can lead to a function that gives a future.
        let (before_call, after_call) = match &f.foreign {
            Some(Foreign { source: Source::Path(_), .. }) => ("saanru_settled!(", ")"),
            _ if waits(f) => ("saanru::wait(", ")"),
            _ => ("", ""),
        };
        // Where there is tokio, what may use it finds a runtime. The code of the program can do
        // anything; a function of a crate does so if the crate does.
        let inside = match &f.foreign {
            Some(Foreign { source: Source::Path(path), .. }) => path.concat(),
            _ => f.name.strip_prefix("rust::").unwrap_or_default().to_string(),
        };
        let of: String = inside.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
        let inside = format!("#[cfg(saanru_tokio{}{of})] saanru::inside(); ", if of.is_empty() { "" } else { "_" });
        let ret = self.layout(&f.ret, false);
        let name = format!("b\"{}\\0\"", shown_name(f).escape_default());
        self.name = name.clone();
        if is_scalar(f) {
            let params: Vec<String> = f.params.iter().enumerate().map(|(i, (_, t))| format!("a{i}: {}", self.layout(t, false))).collect();
            let args: Vec<String> = f.params.iter().enumerate().map(|(i, (_, t))| format!("<{t} as Take<{}>>::take(&a{i})", self.layout(t, false))).collect();
            let types = self.types_of(f);
            return format!("#[no_mangle]\npub unsafe extern \"C\" fn {symbol}({}) -> {ret} {{ {types}saanru::value({name}, || {{ {inside}{before_call}{callee}({}){after_call}.give() }}) }}\n", params.join(", "), args.join(", "));
        }
        let (mut params, mut args, mut before, mut after) = (String::new(), Vec::new(), String::new(), String::new());
        let refers = self.refers(&f.ret);
        for (i, (n, t)) in f.params.iter().enumerate() {
            let of = match t {
                Type::Ref(t, _) => self.layout(t, false),
                t => self.layout(t, false),
            };
            let _ = write!(params, "a{i}: *mut {of}, ");
            let time = self.time(f, n);
            let p = self.param(t, &format!("a{i}"), time);
            before.push_str(&p.before);
            match t {
                // It gives what it refers to itself.
                Type::Ref(x, _) if refers && time != For::Result && self.refers(x) => {
                    let _ = write!(before, "keep.join(&*a{i}); ");
                }
                Type::Ref(..) => {}
                t if !before.contains("saanru::Held") && self.refers(t) => before.insert_str(0, "let _held = saanru::Held; "),
                _ => {}
            }
            after.push_str(&p.after);
            args.push(p.value);
        }
        let give = if self.is_same(f) { "r.back(&*a0)" } else { "r.give()" };
        let (keep, give) = if refers { ("let keep = std::rc::Rc::<saanru::Keep>::default(); ", format!("keep.during(|| {give})")) } else { ("", give.to_string()) };
        let types = self.types_of(f);
        // What a function of Saanru returns as an `Err` can come out here.
        let fails = matches!(self.checked.known(&f.ret), Some(Known::Result(_)));
        let run = if fails { "try_run" } else { "run" };
        let said = if fails && before_call == "saanru_settled!(" { "let r = r.map_err(|e| saanru_said!(e)); " } else { "" };
        format!(
            "#[no_mangle]\npub unsafe extern \"C\" fn {symbol}({params}out: *mut {ret}) {{ {types}saanru::{run}({name}, out, || {{ {inside}let call = (); {keep}{before}let r = {before_call}{callee}({}){after_call}; {said}let r = {give}; {after}r }}) }}\n",
            args.join(", ")
        )
    }
}

/// Whether the code of `f` waits for a future, so that it has to be one itself.
fn waits(f: &FnDecl) -> bool {
    matches!(&f.foreign, Some(Foreign { source: Source::Code { text, .. }, .. }) if text.contains(".await"))
}

/// The name that `f` has in the program.
pub fn shown_name(f: &FnDecl) -> &str {
    f.name.trim_end_matches(crate::loader::WAITS)
}

/// What the code for `f` is called in its module.
fn own_name(f: &FnDecl) -> String {
    let name = shown_name(f);
    let types = f.foreign.as_ref().map_or(&[][..], |x| &x.types);
    if !types.is_empty() {
        // A copy for some types: `get<String>`.
        let base = name.split('<').next().unwrap_or(name);
        let types: String = types.iter().map(|(_, t)| format!("_{}", mangle(&t.to_string()))).collect();
        return format!("{}_of{types}", base.rsplit("::").next().unwrap_or(base));
    }
    let (of, name) = name.rsplit_once("::").unwrap_or(("", name));
    let method = f.params.first().is_some_and(|(n, _)| n == "self");
    // Beside the traits of the crate itself no name there may be another one's.
    if method && f.name.starts_with("rust::") {
        return format!("saanru_{name}");
    }
    // A function of a type can have the name of another one.
    let of = short(of);
    if method || !of.starts_with(char::is_uppercase) { word(name) } else { format!("{of}_{name}") }
}

/// How the names of the functions of C begin that Rust calls with a value of Saanru.
pub const RESULT_END: &str = "saanru_rust_end_";

/// The function of C that ends a `t` which a function of Saanru has returned to Rust.
pub fn result_end(t: &Type) -> String {
    format!("{RESULT_END}{}", mangle(&t.to_string()))
}

/// Whether C hands the arguments of `f` over as they are, and gets its result like that.
pub fn is_scalar(f: &FnDecl) -> bool {
    f.params.iter().all(|(_, t)| is_plain(t)) && (is_plain(&f.ret) || f.ret == Type::Unit)
}
