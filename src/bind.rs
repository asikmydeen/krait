//! `krait bind`: writes `extern fn` declarations for the functions of a C header.
//!
//! The C compiler expands the header first, so macros and `#if` do not matter, and types
//! of other headers are known. Bound are the functions that the header itself declares.
//! What has no counterpart in Krait is listed with the reason, so nothing is missing
//! without a word.

use std::collections::{HashMap, HashSet};
use std::io::Write;

pub struct BindResult {
    pub text: String,
    pub emitted: usize,
    pub skipped: usize,
    /// What the user should know about how it was read.
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
enum Tok {
    Id(String),
    P(char),
    Dots,
    /// A number or a text, which no type depends on.
    Other,
}

#[derive(Clone, Debug)]
enum Ty {
    Void,
    /// Plain `char`, which text is made of.
    Char,
    Num(&'static str),
    Ptr(Box<Qual>),
    Array(Box<Qual>),
    Fn(Box<Signature>),
    /// A struct, by its key in `Reader::records`.
    Record(String),
    /// Something else, by its name in C.
    Other(String),
}

/// A type that may be `const`.
#[derive(Clone, Debug)]
struct Qual {
    ty: Ty,
    is_const: bool,
}

#[derive(Clone, Debug)]
struct Signature {
    params: Vec<(Option<String>, Qual)>,
    is_variadic: bool,
    ret: Qual,
}

struct Function {
    name: String,
    signature: Signature,
    is_static: bool,
}

/// What comes before the names in a declaration.
struct Specifiers {
    ty: Qual,
    is_typedef: bool,
    is_static: bool,
}

#[derive(Default)]
struct Reader {
    /// With whether the header itself has the token.
    toks: Vec<(Tok, bool)>,
    at: usize,
    types: HashMap<String, Qual>,
    /// The fields of each struct that is defined. None when Krait cannot have them.
    records: HashMap<String, Option<Vec<(String, Qual)>>>,
    /// What to call a struct, if it has a better name than its tag.
    names: HashMap<String, String>,
    functions: Vec<Function>,
}

/// Types that a header may use without a definition when there was no preprocessor.
fn known(name: &str) -> Option<&'static str> {
    Some(match name {
        "int8_t" => "i8",
        "int16_t" => "i16",
        "int32_t" | "pid_t" | "wchar_t" => "i32",
        "int64_t" | "ssize_t" | "intptr_t" | "ptrdiff_t" | "intmax_t" | "off_t" | "time_t" => "i64",
        "uint8_t" => "u8",
        "uint16_t" => "u16",
        "uint32_t" => "u32",
        "uint64_t" | "size_t" | "uintptr_t" | "uintmax_t" => "u64",
        _ => return None,
    })
}

/// Words that say nothing about the type, and those of them that have `(...)`.
fn is_noise(word: &str) -> bool {
    matches!(
        word,
        "extern" | "inline" | "__inline" | "__inline__" | "register" | "auto" | "volatile" | "__volatile__" | "__volatile" | "restrict"
            | "__restrict" | "__restrict__" | "_Noreturn" | "__extension__" | "_Thread_local" | "_Nonnull" | "_Nullable"
            | "_Null_unspecified" | "__unused"
    ) || has_group(word)
}

fn has_group(word: &str) -> bool {
    matches!(word, "__attribute__" | "__attribute" | "__declspec" | "__asm__" | "__asm" | "asm" | "_Alignas")
}

fn is_base(word: &str) -> bool {
    matches!(
        word,
        "void" | "char" | "short" | "int" | "long" | "float" | "double" | "signed" | "__signed__" | "__signed" | "unsigned" | "_Bool" | "bool"
            | "__int128" | "_Complex"
    )
}

/// The type that base words such as `unsigned long` make.
fn base_type(words: &[String]) -> Ty {
    let has = |w: &str| words.iter().any(|x| x == w);
    let is_unsigned = has("unsigned");
    let pick = |signed, unsigned| Ty::Num(if is_unsigned { unsigned } else { signed });
    if has("_Complex") || has("__int128") || has("double") && has("long") {
        return Ty::Other(words.join(" "));
    }
    match () {
        _ if has("void") => Ty::Void,
        _ if has("_Bool") || has("bool") => Ty::Num("bool"),
        _ if has("char") && words.len() == 1 => Ty::Char,
        _ if has("char") => pick("i8", "u8"),
        _ if has("short") => pick("i16", "u16"),
        _ if has("float") => Ty::Num("f32"),
        _ if has("double") => Ty::Num("f64"),
        _ if has("long") => pick("i64", "u64"),
        _ => pick("i32", "u32"),
    }
}

impl Reader {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.at).map(|t| &t.0)
    }

    fn word(&self) -> Option<&str> {
        if let Some(Tok::Id(w)) = self.peek() { Some(w) } else { None }
    }

    fn is_at(&self, c: char) -> bool {
        self.peek() == Some(&Tok::P(c))
    }

    fn eat(&mut self, c: char) -> bool {
        let is_it = self.is_at(c);
        self.at += usize::from(is_it);
        is_it
    }

    /// Goes past the brackets that start here, with all that is in them.
    fn skip_group(&mut self) {
        let mut depth = 0;
        while let Some(t) = self.peek() {
            match t {
                Tok::P('(' | '[' | '{') => depth += 1,
                Tok::P(')' | ']' | '}') => depth -= 1,
                _ => {}
            }
            self.at += 1;
            if depth <= 0 {
                return;
            }
        }
    }

    /// Goes to one of `ends` outside of brackets, or to what closes the ones around.
    fn skip_to(&mut self, ends: &[char]) {
        while let Some(t) = self.peek() {
            match t {
                Tok::P(c) if ends.contains(c) => return,
                Tok::P('(' | '[' | '{') => self.skip_group(),
                Tok::P(')' | ']' | '}') => return,
                _ => self.at += 1,
            }
        }
    }

    /// Goes past attributes and the like. Whether one of the words was `const`.
    fn qualifiers(&mut self) -> bool {
        let mut is_const = false;
        while let Some(w) = self.word() {
            if matches!(w, "const" | "__const") {
                is_const = true;
            } else if !is_noise(w) {
                break;
            }
            let has_group = has_group(w);
            self.at += 1;
            if has_group && self.is_at('(') {
                self.skip_group();
            }
        }
        is_const
    }

    fn is_type(&self, word: &str) -> bool {
        is_base(word) || matches!(word, "struct" | "union" | "enum" | "const" | "__const") || self.types.contains_key(word) || known(word).is_some()
    }

    fn specifiers(&mut self) -> Specifiers {
        let (mut words, mut ty) = (Vec::new(), None);
        let (mut is_const, mut is_typedef, mut is_static) = (false, false, false);
        loop {
            is_const |= self.qualifiers();
            let Some(w) = self.word().map(str::to_string) else { break };
            match w.as_str() {
                "typedef" => is_typedef = true,
                "static" => is_static = true,
                "struct" | "union" => {
                    self.at += 1;
                    ty = Some(self.record(w == "union"));
                    continue;
                }
                "enum" => {
                    self.at += 1;
                    self.qualifiers();
                    if self.word().is_some() {
                        self.at += 1;
                    }
                    // `enum e : uint64_t` says how wide it is.
                    ty = Some(if self.eat(':') { self.specifiers().ty.ty } else { Ty::Num("i32") });
                    if self.is_at('{') {
                        self.skip_group();
                    }
                    continue;
                }
                _ if is_base(&w) => words.push(w),
                // The name that is declared.
                _ if ty.is_some() || !words.is_empty() => break,
                _ => {
                    // A macro that nobody expanded, before the type.
                    let before_type = matches!(self.toks.get(self.at + 1), Some((Tok::Id(next), _)) if self.is_type(next));
                    if let Some(q) = self.types.get(&w) {
                        is_const |= q.is_const;
                        ty = Some(q.ty.clone());
                    } else if let Some(number) = known(&w) {
                        ty = Some(Ty::Num(number));
                    } else if !before_type {
                        ty = Some(Ty::Other(w));
                    }
                }
            }
            self.at += 1;
        }
        let ty = ty.unwrap_or_else(|| if words.is_empty() { Ty::Other("?".to_string()) } else { base_type(&words) });
        Specifiers { ty: Qual { ty, is_const }, is_typedef, is_static }
    }

    /// A struct or union after that word, with its fields if they are here.
    fn record(&mut self, is_union: bool) -> Ty {
        self.qualifiers();
        let tag = self.word().map(str::to_string);
        self.at += usize::from(tag.is_some());
        let key = tag.unwrap_or_else(|| format!("#{}", self.at));
        if self.eat('{') {
            let mut fields = Some(Vec::new());
            while !self.eat('}') && self.peek().is_some() {
                let of = self.specifiers();
                loop {
                    let (name, ty) = self.declarator(of.ty.clone());
                    self.qualifiers();
                    let is_plain = matches!(ty.ty, Ty::Char | Ty::Num(_) | Ty::Ptr(_));
                    match (&mut fields, name) {
                        (Some(list), Some(name)) if is_plain && !self.is_at(':') => list.push((name, ty)),
                        _ => fields = None,
                    }
                    self.skip_to(&[',', ';']);
                    if !self.eat(',') {
                        break;
                    }
                }
                if !self.eat(';') {
                    self.skip_to(&[]);
                }
            }
            self.records.insert(key.clone(), fields.filter(|f| !is_union && !f.is_empty()));
        }
        Ty::Record(key)
    }

    /// A name with the `*`, `(...)` and `[...]` around it, of which any may be missing.
    fn declarator(&mut self, of: Qual) -> (Option<String>, Qual) {
        let mut q = of;
        self.qualifiers();
        while self.eat('*') || self.eat('^') {
            q = Qual { ty: Ty::Ptr(Box::new(q)), is_const: self.qualifiers() };
        }
        // In `(*name)(int)` the inner part is about all of the rest.
        let is_nested = self.is_at('(')
            && match self.toks.get(self.at + 1) {
                Some((Tok::P(c), _)) => matches!(c, '*' | '^' | '('),
                Some((Tok::Id(w), _)) => !self.is_type(w),
                _ => false,
            };
        let inner = self.at + 1;
        let mut name = None;
        if is_nested {
            self.skip_group();
        } else if let Some(w) = self.word() {
            name = Some(w.to_string());
            self.at += 1;
        }
        if self.is_at('(') {
            let (params, is_variadic) = self.params();
            q = Qual { ty: Ty::Fn(Box::new(Signature { params, is_variadic, ret: q })), is_const: false };
        }
        while self.is_at('[') {
            self.skip_group();
            q = Qual { is_const: q.is_const, ty: Ty::Array(Box::new(q)) };
        }
        if is_nested {
            let end = std::mem::replace(&mut self.at, inner);
            let whole = self.declarator(q);
            self.at = end;
            return whole;
        }
        (name, q)
    }

    fn params(&mut self) -> (Vec<(Option<String>, Qual)>, bool) {
        let (mut params, mut is_variadic) = (Vec::new(), false);
        self.eat('(');
        while !self.eat(')') && self.peek().is_some() {
            if self.peek() == Some(&Tok::Dots) {
                is_variadic = true;
                self.at += 1;
                continue;
            }
            let of = self.specifiers();
            let (name, q) = self.declarator(of.ty);
            // Arrays and functions are passed as pointers.
            let q = match q.ty {
                Ty::Array(x) => Qual { ty: Ty::Ptr(x), is_const: false },
                Ty::Fn(_) => Qual { ty: Ty::Ptr(Box::new(q)), is_const: false },
                _ => q,
            };
            if !matches!(q.ty, Ty::Void) {
                params.push((name, q));
            }
            self.skip_to(&[',']);
            self.eat(',');
        }
        (params, is_variadic)
    }

    fn declarations(&mut self) {
        while let Some((_, is_own)) = self.toks.get(self.at).cloned() {
            let start = self.at;
            let of = self.specifiers();
            while !self.is_at(';') {
                let (name, q) = self.declarator(of.ty.clone());
                self.qualifiers();
                match (name, q) {
                    (Some(name), q) if of.is_typedef => {
                        // The name of a struct is the one that people write.
                        if let Ty::Record(key) = &q.ty {
                            self.names.entry(key.clone()).or_insert_with(|| name.clone());
                        }
                        self.types.insert(name, q);
                    }
                    (Some(name), Qual { ty: Ty::Fn(signature), .. }) if is_own => {
                        self.functions.push(Function { name, signature: *signature, is_static: of.is_static });
                    }
                    _ => {}
                }
                self.skip_to(&[',', ';', '{']);
                if !self.eat(',') {
                    break;
                }
            }
            // A function may have its body here.
            if self.is_at('{') {
                self.skip_group();
            }
            self.eat(';');
            if self.at == start {
                self.at += 1;
            }
        }
    }

    /// The fields of a struct as `extern struct` has them.
    fn fields(&self, key: &str) -> Option<Vec<(String, String)>> {
        let fields = self.records.get(key)?.as_ref()?;
        fields.iter().map(|(name, q)| Some((name.clone(), self.value(q).ok()?))).collect()
    }

    fn name_of(&self, key: &str) -> String {
        self.names.get(key).cloned().unwrap_or_else(|| key.to_string())
    }

    /// A type that C gives back or that is in a struct, or what is wrong with it.
    fn value(&self, q: &Qual) -> Result<String, String> {
        match &q.ty {
            Ty::Num(n) => Ok(n.to_string()),
            Ty::Char => Ok("i8".to_string()),
            Ty::Ptr(_) => Ok("Ptr".to_string()),
            Ty::Record(key) if key.starts_with('#') && !self.names.contains_key(key) => Err("a struct without a name".to_string()),
            Ty::Record(key) => Err(format!("the struct `{}` by value", self.name_of(key))),
            Ty::Other(name) => Err(format!("a `{}`", name)),
            Ty::Void | Ty::Array(_) | Ty::Fn(_) => Err("nothing that Krait has".to_string()),
        }
    }

    fn param(&self, q: &Qual, used: &mut Vec<String>) -> Result<String, String> {
        let Ty::Ptr(to) = &q.ty else { return self.value(q) };
        Ok(match &to.ty {
            Ty::Char if to.is_const => "CStr".to_string(),
            // An array of pointers is `T *const *`.
            Ty::Ptr(_) if !to.is_const => "&mut Ptr".to_string(),
            Ty::Fn(f) if !f.is_variadic => {
                let params: Vec<String> = f.params.iter().map(|(_, q)| self.value(q)).collect::<Result<_, _>>()?;
                let ret = if matches!(f.ret.ty, Ty::Void) { String::new() } else { format!(" -> {}", self.value(&f.ret)?) };
                format!("fn({}){}", params.join(", "), ret)
            }
            Ty::Record(key) if self.fields(key).is_some() => {
                used.push(key.clone());
                format!("{}{}", if to.is_const { "&" } else { "&mut " }, type_name(&self.name_of(key)))
            }
            _ => "Ptr".to_string(),
        })
    }

    /// The declaration of `f`, or why there is none.
    fn declare(&self, f: &Function, used: &mut Vec<String>) -> Result<String, String> {
        if f.is_static {
            return Err("it is `static`, so no library has it".to_string());
        }
        if f.signature.is_variadic {
            return Err("it takes `...`; put a C function of your own around it".to_string());
        }
        let mut params = Vec::new();
        for (i, (name, q)) in f.signature.params.iter().enumerate() {
            let name = name.as_deref().map_or_else(|| format!("a{}", i), usable);
            let ty = self.param(q, used).map_err(|what| format!("it takes {}", what))?;
            params.push(format!("{}: {}", name, ty));
        }
        let ret = match &f.signature.ret.ty {
            Ty::Void => String::new(),
            Ty::Record(key) if self.fields(key).is_some() => {
                used.push(key.clone());
                format!(" -> {}", type_name(&self.name_of(key)))
            }
            _ => format!(" -> {}", self.value(&f.signature.ret).map_err(|what| format!("it gives back {}", what))?),
        };
        Ok(format!("extern fn {}({}){};", f.name, params.join(", "), ret))
    }
}

/// `geo_point` as a type of Krait, which starts with a capital letter: `GeoPoint`.
fn type_name(name: &str) -> String {
    if name.starts_with(|c: char| c.is_ascii_uppercase()) {
        return name.to_string();
    }
    let capital = |part: &str| {
        let mut letters = part.chars();
        letters.next().map(|c| c.to_ascii_uppercase().to_string() + letters.as_str())
    };
    name.split('_').filter_map(capital).collect()
}

/// `name`, or `name_` when it is a word of Krait.
fn usable(name: &str) -> String {
    let is_word = !matches!(crate::lexer::lex(name).as_deref(), Ok([t, _]) if matches!(t.tok, crate::lexer::Tok::Ident(_)));
    if is_word { format!("{}_", name) } else { name.to_string() }
}

/// Runs the preprocessor of the C compiler on `header`: a file, or a name such as
/// `zlib.h` that the compiler finds.
fn preprocess(header: &str, flags: &[String]) -> Result<String, String> {
    let cc = std::env::var("CC").ok().filter(|v| !v.is_empty()).unwrap_or_else(|| "cc".to_string());
    let include = if header.starts_with('/') { format!("#include \"{}\"\n", header) } else { format!("#include <{}>\n", header) };
    let mut child = std::process::Command::new(&cc)
        .args(flags)
        .args(["-E", "-x", "c", "-"])
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .map_err(|e| format!("cannot run `{}`: {}", cc, e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(include.as_bytes());
    }
    let out = child.wait_with_output().map_err(|e| format!("cannot run `{}`: {}", cc, e))?;
    if !out.status.success() {
        let why = String::from_utf8_lossy(&out.stderr);
        return Err(why.lines().find(|l| l.contains("error")).unwrap_or("the C compiler failed").trim().to_string());
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// The files being read, each included by the one before it, with whether what it
/// declares counts as the header's.
struct Files<'h> {
    header: &'h str,
    open: Vec<(String, bool)>,
}

impl Files<'_> {
    /// Follows a line such as `# 3 "a.h" 1`, where 1 starts a file and 2 returns to one.
    /// Whether the lines after it are the header's.
    fn follow(&mut self, file: &str, flags: &str) -> bool {
        let has = |flag: &str| flags.split_whitespace().any(|f| f == flag);
        if has("2") {
            while self.open.len() > 1 && self.open.last().is_some_and(|f| f.0 != file) {
                self.open.pop();
            }
        } else if self.open.last().is_none_or(|f| f.0 != file) {
            let is_own = self.is_own(file);
            if !has("1") {
                self.open.pop();
            }
            self.open.push((file.to_string(), is_own));
        }
        self.open.last().is_some_and(|f| f.1)
    }

    /// A header often only includes others that nobody else is meant to include:
    /// `_string.h`, `bits/mathcalls.h`, or for `curl/curl.h` the ones in the same folder.
    fn is_own(&self, file: &str) -> bool {
        let is = |name: &str| file.strip_suffix(name).is_some_and(|dir| dir.is_empty() || dir.ends_with('/'));
        let (dir, name) = file.rsplit_once('/').unwrap_or(("", file));
        let is_part = name.starts_with('_')
            || file.contains("/bits/")
            || self.header.rsplit_once('/').is_some_and(|(own, _)| !own.starts_with('/') && dir.ends_with(&format!("/{}", own)));
        is(self.header) || is_part && self.open.last().is_some_and(|f| f.1)
    }
}

/// Takes C apart. Without lines that say which file is meant, all of it is the header's.
fn tokens(src: &str, header: &str) -> Vec<(Tok, bool)> {
    let mut out = Vec::new();
    let mut is_own = true;
    let mut files = Files { header, open: Vec::new() };
    let mut chars = src.chars().peekable();
    let mut starts_line = true;
    while let Some(c) = chars.next() {
        match c {
            '\n' => starts_line = true,
            _ if c.is_whitespace() => {}
            '#' if starts_line => {
                let mut line = String::new();
                while let Some(c) = chars.next_if(|c| *c != '\n') {
                    line.push(c);
                    // A directive goes on after `\`.
                    if c == '\\' {
                        line.extend(chars.next());
                    }
                }
                let mut parts = line.trim_start_matches("line").splitn(3, '"');
                let is_marker = parts.next().is_some_and(|n| !n.trim().is_empty() && n.trim().chars().all(|c| c.is_ascii_digit()));
                if let Some(file) = parts.next().filter(|_| is_marker) {
                    is_own = files.follow(file, parts.next().unwrap_or(""));
                }
            }
            '/' if chars.peek() == Some(&'/') => while chars.next_if(|c| *c != '\n').is_some() {},
            '/' if chars.next_if_eq(&'*').is_some() => {
                let mut last = ' ';
                for c in chars.by_ref() {
                    if last == '*' && c == '/' {
                        break;
                    }
                    last = c;
                }
            }
            '"' | '\'' => {
                while let Some(d) = chars.next() {
                    if d == '\\' {
                        chars.next();
                    } else if d == c {
                        break;
                    }
                }
                out.push((Tok::Other, is_own));
                starts_line = false;
            }
            _ if c.is_alphanumeric() || c == '_' => {
                let mut word = c.to_string();
                while let Some(d) = chars.next_if(|d| d.is_alphanumeric() || *d == '_') {
                    word.push(d);
                }
                out.push((if c.is_ascii_digit() { Tok::Other } else { Tok::Id(word) }, is_own));
                starts_line = false;
            }
            _ => {
                let is_dots = c == '.' && chars.clone().take(2).eq(['.', '.']);
                if is_dots {
                    chars.nth(1);
                }
                out.push((if is_dots { Tok::Dots } else { Tok::P(c) }, is_own));
                starts_line = false;
            }
        }
    }
    out
}

/// `flags` are for the C compiler, such as `-I/opt/include`.
pub fn bind(header: &str, only: Option<&[String]>, flags: &[String]) -> Result<BindResult, String> {
    let mut notes = Vec::new();
    let path = std::fs::canonicalize(header).map_or_else(|_| header.to_string(), |p| p.display().to_string());
    let src = match preprocess(&path, flags) {
        Ok(src) => src,
        Err(why) => {
            let src = std::fs::read_to_string(header).map_err(|_| format!("cannot read {}: {}", header, why))?;
            notes.push(format!("read without the C preprocessor, so functions behind macros may be missing: {}", why));
            src
        }
    };
    let mut reader = Reader { toks: tokens(&src, &path), ..Default::default() };
    reader.declarations();

    let (mut lines, mut left_out, mut used) = (Vec::new(), Vec::new(), Vec::new());
    let mut seen = HashSet::new();
    let is_wanted = |f: &&Function| only.is_none_or(|names| names.contains(&f.name));
    for f in reader.functions.iter().filter(is_wanted).filter(|f| seen.insert(f.name.as_str())) {
        let mut needs = Vec::new();
        match reader.declare(f, &mut needs) {
            Ok(line) => {
                lines.push(line);
                used.extend(needs);
            }
            Err(why) => left_out.push(format!("// {}: {}", f.name, why)),
        }
    }
    for name in only.unwrap_or_default().iter().filter(|n| !seen.contains(n.as_str())) {
        notes.push(format!("{} itself declares no function `{}`", header, name));
    }

    let mut text = format!(
        "// Written by `krait bind` from {}.\n\
         // For NULL, or for an array where a reference to one struct is taken, write `Ptr` instead.\n",
        header
    );
    let mut declared = HashSet::new();
    for key in used.iter().filter(|k| declared.insert(k.as_str())) {
        let fields: Vec<String> = reader.fields(key).unwrap_or_default().iter().map(|(n, t)| format!("{}: {}", usable(n), t)).collect();
        let name = reader.name_of(key);
        text.push_str(&format!("extern struct {} {{ {} }} // {}\n", type_name(&name), fields.join(", "), name));
    }
    if !used.is_empty() {
        text.push('\n');
    }
    lines.iter().for_each(|l| text.push_str(&format!("{}\n", l)));
    if !left_out.is_empty() {
        text.push_str(&format!("\n// Left out:\n{}\n", left_out.join("\n")));
    }
    Ok(BindResult { text, emitted: lines.len(), skipped: left_out.len(), notes })
}
