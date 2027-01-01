//! The C of a large program in parts, which the C compiler takes all at once. `saanru run` and `saanru test` keep the object of
//! each, so after an edit only those are compiled again in which something changed.
//!
//! `codegen_c.rs` writes one file, and that is what a program means. Here its functions are only handed out, and the program must
//! not be able to tell:
//!
//! - What is there once stays there once. A variable is in one part, and the others name it with `extern`. So is a function
//!   with a variable of its own that lives on, and one whose address somebody takes.
//! - A short function is copied to each part that calls it, since C compilers put those where they are called.
//! - A part has only the declarations that it needs, in their order. So a new type or function somewhere else leaves it as it is,
//!   and its object can be used again. That is also why `codegen_c.rs` counts names anew in each function.
//!
//! What a program calls is found by its identifiers alone. That can take too much along, but never too little. Where the C is not
//! as it is expected here there are no parts, and a C compiler that refuses one gets the whole file: see `cache.rs`.

use std::collections::{BTreeMap, HashMap, HashSet};

/// Between the runtime, whose order and macros count, and what was made for this program.
pub const PROGRAM: &str = "/* ---- The program. */\n";

pub struct Part {
    pub name: String,
    pub c: String,
}

/// What SAANRU_PARTS says, which is for tests: `off`, or `all` for small programs too. With `all` it is an error when the C compiler
/// refuses a part, and not only a reason to give it the whole file.
#[derive(Clone, Copy, PartialEq)]
pub enum Asked {
    Off,
    Large,
    All,
}

pub fn asked() -> Asked {
    match std::env::var("SAANRU_PARTS").as_deref() {
        Ok("off") => Asked::Off,
        Ok("all") => Asked::All,
        _ => Asked::Large,
    }
}

/// Bytes of C: a program with less is compiled as fast in one piece.
const LARGE: usize = 1 << 20;
/// About so much is in one part.
const PART: usize = 160 << 10;
/// A function that is not longer is copied.
const SHORT: usize = 2500;

/// The part with `main` and with what every edit changes, such as the lines of errors, and that with the runtime.
const START: &str = "start";
const RUNTIME: &str = "runtime";

/// The parts of a program, or `None` if it is better off as it is. With `always` also a small one has some. The error says
/// what is not as expected.
pub fn of(c: &str, always: bool) -> Result<Option<Vec<Part>>, String> {
    if c.len() < LARGE && !always { return Ok(None); }
    let (runtime, program) = c.split_once(PROGRAM).ok_or("nothing says where the program begins")?;
    let mut items = Vec::new();
    for (text, in_program) in [(runtime, false), (program, true)] {
        scan(text, in_program, &mut items).map_err(|at| format!("this is not understood: {}", text[at..].lines().next().unwrap_or_default()))?;
    }
    Ok(Some(Plan::new(&items).ok_or("there is no `main`")?.parts()))
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    /// A line for the preprocessor. Every part has all of them.
    Line,
    Macro,
    Type,
    /// Declared here, and defined in this file or elsewhere. One item can have several.
    Declared,
    Variable,
    Function,
    /// Assembly and the like.
    Other,
}

struct Item<'a> {
    kind: Kind,
    text: &'a str,
    tokens: Vec<Token<'a>>,
    /// What it defines or declares.
    names: Vec<&'a str>,
    /// Where the body of a function begins in `text`, and in `tokens`.
    body: (usize, usize),
    in_program: bool,
}

impl Item<'_> {
    /// Whether it is for this file alone.
    fn is_static(&self) -> bool {
        let end = if self.kind == Kind::Function { self.body.1 } else { self.tokens.iter().position(|t| t.text == "=").unwrap_or(self.tokens.len()) };
        self.tokens[..end].iter().any(|t| t.text == "static")
    }

    /// Whether it counts although nothing here mentions it: C of a package may call it, or the system when the program starts.
    fn is_root(&self) -> bool {
        match self.kind {
            Kind::Function => !self.is_static() || self.tokens[..self.body.1].iter().any(|t| matches!(t.text, "constructor" | "destructor" | "used")),
            Kind::Variable => !self.is_static(),
            _ => false,
        }
    }
}

/// An identifier or a sign, and where it is in the text of its item.
#[derive(Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    at: usize,
}

fn is_word(t: &str) -> bool {
    t.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
}

/// The byte after a literal or a comment that begins at `i`, or `i` if there is none.
fn past_literal(b: &[u8], i: usize) -> usize {
    match b[i] {
        quote @ (b'"' | b'\'') => {
            let mut k = i + 1;
            while k < b.len() && b[k] != quote { k += if b[k] == b'\\' { 2 } else { 1 }; }
            (k + 1).min(b.len())
        }
        b'/' if b.get(i + 1) == Some(&b'*') => b[i + 2..].windows(2).position(|w| w == b"*/").map_or(b.len(), |n| i + n + 4),
        b'/' if b.get(i + 1) == Some(&b'/') => b[i..].iter().position(|c| *c == b'\n').map_or(b.len(), |n| i + n),
        _ => i,
    }
}

/// The tokens from `i` on, up to where `ends` says so for one and how deep it is in brackets.
fn read<'a>(text: &'a str, mut i: usize, from: usize, mut ends: impl FnMut(&[Token<'a>], i32) -> bool) -> Option<(Vec<Token<'a>>, usize)> {
    let b = text.as_bytes();
    let (mut tokens, mut depth) = (Vec::new(), 0);
    while i < b.len() {
        let past = past_literal(b, i);
        if past > i {
            // A literal is a token, too: what follows it is no declaration.
            if b[i] != b'/' { tokens.push(Token { text: &text[i..i + 1], at: i - from }); }
            i = past;
            continue;
        }
        let start = i;
        i += 1;
        match b[start] {
            c if c.is_ascii_whitespace() => continue,
            c if c.is_ascii_alphanumeric() || c == b'_' => {
                while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; }
            }
            b'#' if depth > 0 && text[..start].trim_end_matches([' ', '\t']).ends_with('\n') => {
                // A line in a function. What a condition asks for are macros, which are everywhere. What a macro there calls counts.
                i = past_line(b, i);
                if text[start + 1..i].trim_start().starts_with("define") {
                    let called = all_tokens(&text[start + 1..i]);
                    if hides_variable(&called) { return None; }
                    tokens.extend(called.into_iter().skip(1).map(|t| Token { at: t.at + start + 1 - from, ..t }));
                }
                continue;
            }
            b'(' | b'{' | b'[' => depth += 1,
            b')' | b'}' | b']' => depth -= 1,
            c if !c.is_ascii() => while !text.is_char_boundary(i) { i += 1; },
            _ => {}
        }
        tokens.push(Token { text: &text[start..i], at: start - from });
        if depth < 0 { return None; }
        if ends(&tokens, depth) { return Some((tokens, i)); }
    }
    None
}

/// Takes C apart into what stands at its outermost level. The error is where that was not possible.
fn scan<'a>(c: &'a str, in_program: bool, items: &mut Vec<Item<'a>>) -> Result<(), usize> {
    let b = c.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let past = past_literal(b, i);
        if past > i {
            i = past;
            continue;
        }
        if b[i].is_ascii_whitespace() || b[i] == b';' {
            i += 1;
            continue;
        }
        let from = i;
        if b[i] == b'#' {
            i = past_line(b, i);
            let text = &c[from..i];
            let tokens = all_tokens(&text[1..]);
            let is_macro = tokens.first().is_some_and(|t| t.text == "define");
            if is_macro && hides_variable(&tokens) { return Err(from); }
            let names = if is_macro { vec![tokens.get(1).ok_or(from)?.text] } else { Vec::new() };
            items.push(Item { kind: if is_macro { Kind::Macro } else { Kind::Line }, text, tokens: tokens.into_iter().skip(2).collect(), names, body: (0, 0), in_program });
            if text == "#ifdef __cplusplus" { i = past_condition(c, i); }
            continue;
        }
        // Up to a `;`, or to the end of the body of a function: that is a `{` after a `)`, and not in a value.
        let (mut body, mut has_value) = (None, false);
        let (tokens, end) = read(c, i, from, |t, depth| {
            let last = t[t.len() - 1].text;
            has_value |= last == "=" && depth == 0;
            if last == "{" && depth == 1 && body.is_none() && !has_value && t.len() > 1 && t[t.len() - 2].text == ")" {
                body = Some(t.len() - 1);
            }
            depth == 0 && (last == ";" || last == "}" && body.is_some())
        }).ok_or(from)?;
        i = end;
        let first = tokens.iter().map(|t| t.text).find(|t| *t != "__extension__").ok_or(from)?;
        let kind = match first {
            _ if body.is_some() => Kind::Function,
            "__asm__" | "asm" | "_Static_assert" => Kind::Other,
            "typedef" => Kind::Type,
            // A type, or something of it: then a name comes after the `}` or after the name of the type.
            "struct" | "union" | "enum" if declarators(&tokens).is_empty() => Kind::Type,
            _ if first == "extern" || is_function(&tokens) => Kind::Declared,
            _ => Kind::Variable,
        };
        let mut names = match kind {
            Kind::Function => vec![function_name(&tokens[..body.unwrap_or(0)]).ok_or(from)?],
            Kind::Other => Vec::new(),
            _ => declarators(&tokens).iter().map(|d| d.name).collect(),
        };
        if kind != Kind::Function { names.extend(tags(&tokens)); }
        if names.is_empty() && kind != Kind::Other { return Err(from); }
        let body = body.map_or((0, 0), |k| (tokens[k].at, k));
        items.push(Item { kind, text: &c[from..end], tokens, names, body, in_program });
    }
    Ok(())
}

/// The line that ends what stands under a condition, whose own line ends at `i`. Parts are C, so nothing for C++ counts, such as
/// an `extern "C" {` whose other bracket is under a condition of its own.
fn past_condition(c: &str, mut i: usize) -> usize {
    let mut depth = 0;
    while let Some(n) = c[i..].find("\n#") {
        i += n + 1;
        let line = &c[i..];
        if line.starts_with("#if") { depth += 1; }
        else if depth == 0 && ["#endif", "#else", "#elif"].iter().any(|w| line.starts_with(w)) { return i; }
        else if line.starts_with("#endif") { depth -= 1; }
    }
    c.len()
}

/// The end of the line for the preprocessor that `i` is in, which goes on after a `\`.
fn past_line(b: &[u8], mut i: usize) -> usize {
    while i < b.len() && b[i] != b'\n' { i += if b[i] == b'\\' { 2 } else { 1 }; }
    i.min(b.len())
}

/// Whether a macro could declare something that has to be in one part: nobody would see that where it is used.
fn hides_variable(t: &[Token]) -> bool {
    let [_, name, body @ ..] = t else { return false };
    let tls = |s: &str| matches!(s, "SAANRU_PER_THREAD" | "SAANRU_CB_SLOT");
    // The code generator puts these qualifiers after a visible `static`. A definition and
    // its extern declaration must keep the same qualifier when they go to different parts.
    if tls(name.text) && matches!(body, [word] if word.text == "_Thread_local") { return false; }
    body.iter().any(|t| tls(t.text) || matches!(t.text, "static" | "__thread" | "_Thread_local"))
}

/// The tokens of a macro, whose brackets need not match.
fn all_tokens(text: &str) -> Vec<Token<'_>> {
    let b = text.as_bytes();
    let (mut all, mut i) = (Vec::new(), 0);
    while i < b.len() {
        let start = i;
        i = past_literal(b, i);
        if i > start { continue; }
        i += 1;
        if b[start].is_ascii_whitespace() { continue; }
        if b[start].is_ascii_alphanumeric() || b[start] == b'_' { while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') { i += 1; } }
        while !text.is_char_boundary(i) { i += 1; }
        all.push(Token { text: &text[start..i], at: start });
    }
    all
}

/// The place after the bracket that opens at `i`.
fn past_brackets(t: &[Token], mut i: usize) -> usize {
    let mut depth = 0;
    while i < t.len() {
        match t[i].text {
            "(" | "{" | "[" => depth += 1,
            ")" | "}" | "]" => depth -= 1,
            _ => {}
        }
        i += 1;
        if depth == 0 { break; }
    }
    i
}

struct Declarator<'a> {
    name: &'a str,
    /// Whether it is a function, and no pointer to one.
    is_function: bool,
    /// An array that gets its size from its value.
    is_open: bool,
    /// Its tokens, without its value.
    from: usize,
    to: usize,
}

/// What a declaration declares, each up to its value.
fn declarators<'a>(t: &[Token<'a>]) -> Vec<Declarator<'a>> {
    let mut all = Vec::new();
    let mut i = 0;
    // Before the first one stand its words, and maybe the body of a type.
    let mut from = 0;
    let (mut name, mut is_function, mut is_open, mut is_named_type, mut stop) = (None, false, false, false, None);
    while i < t.len() {
        match t[i].text {
            "__attribute__" | "_Alignas" | "__asm__" | "SAANRU_SYMBOL" => {
                i = past_brackets(t, i + 1);
                continue;
            }
            "struct" | "union" | "enum" => is_named_type = true,
            "{" => {
                i = past_brackets(t, i);
                (name, is_named_type) = (None, false);
                continue;
            }
            "(" if stop.is_none() => {
                // `(*name)(..)`, or the parameters of a function.
                if let Some(star) = t.get(i + 1).filter(|x| x.text == "*") {
                    let _ = star;
                    name = t[i..].iter().find(|x| is_word(x.text) && !matches!(x.text, "const" | "volatile")).map(|x| x.text);
                    i = past_brackets(t, i);
                } else {
                    is_function = name.is_some();
                }
                i = past_brackets(t, i);
                stop = Some(i);
                continue;
            }
            "[" if stop.is_none() => {
                is_open = t.get(i + 1).is_some_and(|x| x.text == "]");
                stop = Some(past_brackets(t, i));
                i = past_brackets(t, i);
                // More dimensions, and then maybe a value.
                while t.get(i).is_some_and(|x| x.text == "[") { i = past_brackets(t, i); stop = Some(i); }
                continue;
            }
            "=" => {
                stop = Some(stop.unwrap_or(i));
                while i < t.len() && !matches!(t[i].text, "," | ";") { i = if matches!(t[i].text, "(" | "{" | "[") { past_brackets(t, i) } else { i + 1 }; }
                continue;
            }
            end @ ("," | ";") => {
                if let Some(name) = name.take() {
                    all.push(Declarator { name, is_function, is_open, from, to: stop.unwrap_or(i) });
                }
                (is_function, is_open, is_named_type, stop) = (false, false, false, None);
                from = i + 1;
                if end == ";" { break; }
            }
            word if stop.is_none() && is_word(word) => {
                // `struct name` is a type.
                if is_named_type { is_named_type = false; name = None; } else { name = Some(word); }
            }
            _ => {}
        }
        i += 1;
    }
    all
}

fn is_function(t: &[Token]) -> bool {
    declarators(t).first().is_some_and(|d| d.is_function)
}

/// The name of a function, whose body comes after these tokens.
fn function_name<'a>(head: &[Token<'a>]) -> Option<&'a str> {
    let mut i = 0;
    while i < head.len() {
        match head[i].text {
            "__attribute__" => i = past_brackets(head, i + 1),
            "(" => return head[..i].last().map(|t| t.text).filter(|t| is_word(t)),
            _ => i += 1,
        }
    }
    None
}

/// The names of types and constants in braces: `struct name {`, `enum { A, B = 2 }`.
fn tags<'a>(t: &[Token<'a>]) -> Vec<&'a str> {
    let mut all = Vec::new();
    for i in 0..t.len() {
        if !matches!(t[i].text, "struct" | "union" | "enum") { continue; }
        let mut k = i + 1;
        if let Some(name) = t.get(k).filter(|x| is_word(x.text)) {
            // Only where it is defined, or declared alone.
            if t.get(k + 1).is_some_and(|x| x.text == "{" || x.text == ";") { all.push(name.text); }
            k += 1;
        }
        if t[i].text != "enum" || t.get(k).is_none_or(|x| x.text != "{") { continue; }
        let end = past_brackets(t, k);
        let mut begins = true;
        for x in &t[k + 1..end] {
            if begins && is_word(x.text) { all.push(x.text); }
            begins = x.text == ",";
        }
    }
    all
}

/// Whether the size of what the token at `i` names is asked for.
fn is_measured(t: &[Token], i: usize) -> bool {
    matches!(t[..i], [.., Token { text: "sizeof", .. }] | [.., Token { text: "sizeof", .. }, Token { text: "(", .. }])
}

/// Whether a `static` that begins at `t` is for something that nobody writes.
fn is_constant(t: &[Token]) -> bool {
    let mut constant = false;
    for x in t {
        match x.text {
            "const" => constant = true,
            "*" => constant = false,
            "=" | ";" | "[" | "," | "(" => break,
            _ => {}
        }
    }
    constant
}

/// Where a function or a variable is.
#[derive(Clone, Copy, PartialEq)]
enum Place {
    /// Wherever it is called.
    Copied,
    In(usize),
    /// The same, next to the only function that calls it. No other part knows of it, so the C compiler can do with it as it
    /// likes, which is mostly to put it where it is called.
    Beside(usize),
}

impl Place {
    fn part(self) -> Option<usize> {
        match self {
            Place::Copied => None,
            Place::In(at) | Place::Beside(at) => Some(at),
        }
    }
}

struct Plan<'a> {
    items: &'a [Item<'a>],
    /// The items with a name.
    named: HashMap<&'a str, Vec<usize>>,
    /// Those that a program needs, from `main` on.
    needed: HashSet<&'a str>,
    parts: Vec<String>,
    /// For each function and variable that is needed, by name.
    places: HashMap<&'a str, Place>,
}

impl<'a> Plan<'a> {
    fn new(items: &'a [Item<'a>]) -> Option<Plan<'a>> {
        let mut named: HashMap<&str, Vec<usize>> = HashMap::new();
        for (i, item) in items.iter().enumerate() {
            for name in &item.names { named.entry(name).or_default().push(i); }
        }
        let mut plan = Plan { items, named, needed: HashSet::new(), parts: vec![START.to_string(), RUNTIME.to_string()], places: HashMap::new() };
        plan.named.get("main")?;
        plan.needed = plan.reach(items.iter().filter(|i| i.is_root()).flat_map(|i| &i.names).copied().collect(), |_| true);

        // Whose address is taken, or whose size somebody asks for.
        let (mut taken, mut measured) = (HashSet::new(), HashSet::new());
        for item in items {
            let skip = if item.kind == Kind::Function { item.body.1 } else { 0 };
            for (i, t) in item.tokens.iter().enumerate().skip(skip) {
                if !is_word(t.text) { continue; }
                let called = item.tokens.get(i + 1).is_some_and(|x| x.text == "(") || i > 1 && item.tokens[i - 2].text == "SAANRU_OWNER";
                if !called && !matches!(item.kind, Kind::Declared | Kind::Type) { taken.insert(t.text); }
                if is_measured(&item.tokens, i) { measured.insert(t.text); }
            }
        }
        // An array without a size, of which another part cannot know it.
        let open: HashSet<&str> = items.iter().filter(|i| i.kind == Kind::Variable).flat_map(|i| declarators(&i.tokens)).filter(|d| d.is_open && measured.contains(d.name)).map(|d| d.name).collect();

        // The function that calls it, or `None` if there are several. What a macro calls is called from anywhere.
        let mut callers: HashMap<&str, Option<&str>> = HashMap::new();
        for item in items.iter().filter(|i| i.kind == Kind::Macro || i.kind == Kind::Function && plan.needed.contains(i.names[0])) {
            let by = item.names.first().copied().filter(|_| item.kind == Kind::Function);
            for t in item.tokens[item.body.1..].iter().filter(|t| is_word(t.text) && Some(t.text) != by) {
                callers.entry(t.text).and_modify(|c| if *c != by { *c = None; }).or_insert(by);
            }
        }

        let mut groups: BTreeMap<String, (usize, Vec<&str>)> = BTreeMap::new();
        for item in items {
            let Some(name) = item.names.first().copied().filter(|n| plan.needed.contains(n)) else { continue };
            match item.kind {
                Kind::Variable => {
                    let at = if item.in_program || name.starts_with("saanru_sites") || name == "saanru_files" { 0 } else { 1 };
                    plan.places.extend(item.names.iter().map(|n| (*n, Place::In(at))));
                }
                Kind::Function => {
                    let (head, body) = item.tokens.split_at(item.body.1);
                    let says = |word: &str| head.iter().any(|t| t.text == word);
                    let keeps = body.iter().enumerate().any(|(i, t)| t.text == "static" && !is_constant(&body[i + 1..]));
                    let asks = (0..body.len()).find(|i| open.contains(body[*i].text) && is_measured(body, *i)).map(|i| body[i].text);
                    if let Some(array) = asks {
                        let at = items.iter().any(|i| i.kind == Kind::Variable && i.in_program && i.names.contains(&array));
                        plan.places.insert(name, Place::In(if at { 0 } else { 1 }));
                    } else if says("always_inline") || !(keeps || says("noinline") || says("noreturn") || taken.contains(name) || item.is_root() || item.text.len() > SHORT) {
                        plan.places.entry(name).or_insert(Place::Copied);
                    } else if !item.in_program {
                        plan.places.insert(name, Place::In(1));
                    } else {
                        match group(name) {
                            None => { plan.places.insert(name, Place::In(0)); }
                            Some(g) => {
                                let (size, names) = groups.entry(g).or_default();
                                *size += item.text.len();
                                names.push(name);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
        // Only from one of its own group: what the program alone calls of `std` is not compiled with each edit of the program.
        let grouped: HashMap<&str, &str> = groups.iter().flat_map(|(g, (_, names))| names.iter().map(move |n| (*n, g.as_str()))).collect();
        let beside = |name: &str| callers.get(name).copied().flatten().filter(|by| !taken.contains(name) && grouped.contains_key(by) && grouped.get(by) == grouped.get(name));
        let mut firsts: HashMap<&str, &str> = HashMap::new();
        for name in grouped.keys() {
            // Functions that only call each other have no first one.
            let (mut first, mut steps) = (*name, 0);
            while let Some(by) = beside(first).filter(|_| steps < 100) { (first, steps) = (by, steps + 1); }
            if steps > 0 && steps < 100 { firsts.insert(name, first); }
        }
        for (g, (size, names)) in &groups {
            // Few numbers of parts, so that an edit seldom leads to another one.
            let n = [1, 2, 3, 4, 6, 8, 12, 16, 24, 32].into_iter().find(|n| n * PART >= *size).unwrap_or(32);
            let first = plan.parts.len();
            plan.parts.extend((0..n).map(|i| if n == 1 { g.clone() } else { format!("{g}-{}", i + 1) }));
            for name in names {
                let part = |name: &str| first + (hash(name) % n as u64) as usize;
                plan.places.insert(name, firsts.get(name).map_or_else(|| Place::In(part(name)), |by| Place::Beside(part(by))));
            }
        }
        Some(plan)
    }

    /// All that these names need, and themselves. `goes` says of which functions and variables the body and the value count.
    fn reach(&self, mut todo: Vec<&'a str>, goes: impl Fn(&str) -> bool) -> HashSet<&'a str> {
        let mut seen: HashSet<&str> = todo.iter().copied().collect();
        while let Some(name) = todo.pop() {
            for item in self.named.get(name).into_iter().flatten().map(|i| &self.items[*i]) {
                let upto = match item.kind {
                    Kind::Function if !goes(name) => item.body.1,
                    Kind::Variable if !goes(name) => item.tokens.iter().position(|t| t.text == "=").unwrap_or(item.tokens.len()),
                    _ => item.tokens.len(),
                };
                for t in &item.tokens[..upto] {
                    if is_word(t.text) && self.named.contains_key(t.text) && seen.insert(t.text) { todo.push(t.text); }
                }
            }
        }
        seen
    }

    fn parts(&self) -> Vec<Part> {
        let mut homes: Vec<Vec<&str>> = vec![Vec::new(); self.parts.len()];
        for (name, place) in &self.places {
            if let Some(at) = place.part() { homes[at].push(name); }
        }
        let mut all = Vec::new();
        for (at, mut names) in homes.into_iter().enumerate() {
            names.sort();
            // What nobody declares stands between the others, and belongs to the runtime.
            if at == 1 { names.extend(self.items.iter().filter(|i| i.kind == Kind::Other).flat_map(|i| &i.tokens).map(|t| t.text).filter(|t| self.named.contains_key(t))); }
            let has = self.reach(names, |n| self.places.get(n).and_then(|p| p.part()).is_none_or(|home| home == at));
            all.push(Part { name: self.parts[at].clone(), c: self.write(at, &has) });
        }
        all
    }

    fn write(&self, at: usize, has: &HashSet<&str>) -> String {
        let mut out = String::from("#define SAANRU_ONE __attribute__((visibility(\"hidden\")))\n");
        for item in self.items {
            let wanted = item.names.iter().any(|n| has.contains(n));
            match item.kind {
                Kind::Line | Kind::Macro => { out.push_str(item.text); out.push('\n'); }
                Kind::Other if at == 1 => { out.push_str(item.text); out.push('\n'); }
                Kind::Type if wanted => { out.push_str(item.text); out.push('\n'); }
                Kind::Declared if wanted => self.declare(item, has, &mut out),
                Kind::Variable if wanted => {
                    let here = self.places.get(item.names[0]) == Some(&Place::In(at));
                    if !here { out.push_str("extern "); }
                    if item.is_static() { out.push_str("SAANRU_ONE "); }
                    if here {
                        without_static(item.text, &item.tokens, 0, item.text.len(), &mut out);
                    } else {
                        for (i, d) in declarators(&item.tokens).iter().enumerate() {
                            out.push_str(if i > 0 { ", " } else { "" });
                            let end = item.tokens[d.to - 1];
                            without_static(item.text, &item.tokens, item.tokens[d.from].at, end.at + end.text.len(), &mut out);
                        }
                        out.push(';');
                    }
                    out.push('\n');
                }
                Kind::Function if wanted => {
                    match self.places.get(item.names[0]) {
                        Some(Place::Copied | Place::Beside(_)) => out.push_str(item.text),
                        Some(Place::In(home)) => {
                            let here = *home == at;
                            if item.is_static() { out.push_str("SAANRU_ONE "); }
                            without_static(item.text, &item.tokens[..item.body.1], 0, item.body.0, &mut out);
                            out.push_str(if here { &item.text[item.body.0..] } else { ";" });
                        }
                        None => continue,
                    }
                    out.push('\n');
                }
                _ => {}
            }
        }
        out
    }

    /// Declarations as they are, but for functions that are in one part now.
    fn declare(&self, item: &Item, has: &HashSet<&str>, out: &mut String) {
        let all = declarators(&item.tokens);
        let moved = |name: &str| matches!(self.places.get(name), Some(Place::In(_)));
        if !all.iter().any(|d| moved(d.name) || !has.contains(d.name)) {
            out.push_str(item.text);
            out.push('\n');
            return;
        }
        // What stands before the first name is for each of them.
        let Some(first) = all.first() else { return };
        let name_at = item.tokens.iter().position(|t| t.text == first.name).unwrap_or(0);
        let star = item.tokens[..name_at].iter().rposition(|t| !matches!(t.text, "*" | "const")).map_or(0, |i| i + 1);
        let words = &item.text[..item.tokens[star].at];
        for d in all.iter().filter(|d| has.contains(d.name)) {
            let from = if std::ptr::eq(d, first) { star } else { d.from };
            // With the attributes that come after it.
            let end = item.tokens[d.from..].iter().scan(0, |depth, t| {
                match t.text { "(" | "[" | "{" => *depth += 1, ")" | "]" | "}" => *depth -= 1, _ => {} }
                Some((*depth, t))
            }).find(|(depth, t)| *depth == 0 && matches!(t.text, "," | ";")).map_or(item.text.len(), |(_, t)| t.at);
            if moved(d.name) && item.is_static() {
                out.push_str("SAANRU_ONE ");
                without_static(words, &item.tokens[..star], 0, words.len(), out);
            } else {
                out.push_str(words);
            }
            out.push(' ');
            out.push_str(item.text[item.tokens[from].at..end].trim_end());
            out.push_str(";\n");
        }
    }
}

/// `text` from one place to another, without the words that keep a function or a variable in its file.
fn without_static(text: &str, tokens: &[Token], from: usize, to: usize, out: &mut String) {
    let mut at = from;
    let mut depth = 0;
    for t in tokens.iter().filter(|t| t.at >= from && t.at < to) {
        match t.text {
            "(" | "[" | "{" => depth += 1,
            ")" | "]" | "}" => depth -= 1,
            "=" if depth == 0 => break,
            "static" | "inline" | "extern" if depth == 0 => {
                out.push_str(&text[at..t.at]);
                at = t.at + t.text.len();
            }
            _ => {}
        }
    }
    out.push_str(&text[at..to]);
}

/// Which functions are compiled together: those of a module of the program, since an edit there can change several, and all of
/// `std` and of packages with them. `None` is for what starts the program.
fn group(name: &str) -> Option<String> {
    const IN: &str = "_3a__3a_";
    let Some(rest) = ["saanru_f_", "saanru_clo_", "saanru_env_new_", "saanru_env_free_"].iter().find_map(|p| name.strip_prefix(p)) else {
        if ["main", "saanru_main", "saanru_start"].contains(&name) || name.starts_with("saanru_test") { return None; }
        // What is done with a value of a type, whose name comes last.
        return Some(if name.contains("_std_3a__3a_") { "std" } else { "program" }.to_string());
    };
    let path = rest.split("_3c_").next().unwrap_or(rest);
    let of_std = ["std", "String", "str", "Buffer"].iter().any(|s| path.strip_prefix(s).is_some_and(|r| r.starts_with(IN)));
    if of_std { return Some("std".to_string()); }
    // Modules begin with a small letter, and types do not.
    let all: Vec<&str> = path.split(IN).collect();
    let modules: Vec<&str> = all[..all.len() - 1].iter().copied().take_while(|m| m.starts_with(|c: char| !c.is_ascii_uppercase())).collect();
    Some(if modules.is_empty() { "program".to_string() } else { format!("program_{}", modules.join("_")) })
}

/// The same number in every version of the compiler.
fn hash(name: &str) -> u64 {
    name.bytes().fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)) >> 7
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The parts of a program, by name.
    fn parts(runtime: &str, program: &str) -> HashMap<String, String> {
        let all = of(&format!("{runtime}{PROGRAM}{program}"), true);
        all.unwrap().unwrap().into_iter().map(|p| (p.name, p.c.lines().map(|l| l.split_whitespace().collect::<Vec<_>>().join(" ") + "\n").collect())).collect()
    }

    fn with<'a>(parts: &'a HashMap<String, String>, text: &str) -> Vec<&'a str> {
        let mut names: Vec<&str> = parts.iter().filter(|(_, c)| c.contains(text)).map(|(n, _)| n.as_str()).collect();
        names.sort();
        names
    }

    fn long(name: &str, body: &str) -> String {
        format!("static int {name}(int x) {{ {body} {} return x; }}\n", "x = x * 3 + 1;".repeat(SHORT / 10))
    }

    #[test]
    fn what_a_program_keeps_is_in_one_part() {
        let runtime = "static int seen, *last = &seen;\nstatic __thread char buffer[] = \"a;{\";\nstatic const int table[2] = { 1, 2 };\n\
                       static int next(void) { static int n; return ++n; }\nstatic int known(void) { static const int n[] = { 1 }; return n[0] + table[1]; }\n\
                       static void see(void) { seen++; last = &seen; buffer[0] = 'b'; }\n";
        let a = long("saanru_f_a", "see(); x += next() + known();");
        let b = long("saanru_f_b_3a__3a_f", "see(); x += next() + known() + (int)sizeof buffer;");
        let all = parts(runtime, &format!("{a}{b}int main(void) {{ return saanru_f_a(1) + saanru_f_b_3a__3a_f(2); }}\n"));
        assert_eq!(with(&all, "seen, *last = &seen;"), ["runtime"]);
        assert_eq!(with(&all, "extern SAANRU_ONE int seen, *last;"), ["program"]);
        assert_eq!(with(&all, "static int n;"), ["runtime"]);
        // Its size is in its value, so who asks for that is where it is.
        assert_eq!(with(&all, "sizeof buffer"), ["runtime"]);
        assert_eq!(with(&all, "extern SAANRU_ONE __thread char buffer[];"), ["program"]);
        // These are short and keep nothing.
        assert_eq!(with(&all, "static void see(void) {"), ["program", "runtime"]);
        assert_eq!(with(&all, "static int known(void) {"), ["program", "runtime"]);
    }

    #[test]
    fn what_nobody_mentions_stays() {
        let runtime = "static int began;\n__attribute__((constructor)) static void begin(void) { began = 1; }\nstatic void unused(void) { began = 2; }\n\
                       int for_other_c(void) { return began; }\nint shared = 3;\n\
                       #ifdef __cplusplus\nextern \"C\" {\n#endif\nint elsewhere(void);\n#ifdef __cplusplus\n}\n#endif\n";
        let all = parts(runtime, "int main(void) { return elsewhere(); }\n");
        for text in ["__attribute__((constructor)) void begin(void) {", "\nint for_other_c(void) {", "\nint shared = 3;"] { assert_eq!(with(&all, text), ["runtime"], "{text}"); }
        assert_eq!(with(&all, "unused"), [""; 0]);
        assert_eq!(with(&all, "int elsewhere(void);"), ["start"]);
    }

    #[test]
    fn a_function_is_next_to_its_only_caller() {
        let (inner, shared) = (long("saanru_f_inner", ""), long("saanru_f_m_3a__3a_shared", ""));
        let outer = long("saanru_f_outer", "x += saanru_f_inner(x) + saanru_f_m_3a__3a_shared(x);");
        let all = parts("", &format!("{inner}{shared}{outer}int main(void) {{ return saanru_f_outer(1); }}\n"));
        assert_eq!(with(&all, "static int saanru_f_inner(int x) {"), ["program"]);
        assert_eq!(with(&all, "saanru_f_inner"), ["program"]);
        // The only one that calls this is in another module, so an edit there leaves it as it is.
        assert_eq!(with(&all, "SAANRU_ONE int saanru_f_m_3a__3a_shared(int x) {"), ["program_m"]);
        assert_eq!(with(&all, "SAANRU_ONE int saanru_f_m_3a__3a_shared(int x) ;"), ["program"]);
    }

    #[test]
    fn what_a_macro_in_a_function_calls_is_there() {
        let runtime = "static int find(const char* name) { return name[0]; }\n\
                       static int all(void) {\n    int n = 0;\n#define FIND(name) if (!(n += find(#name))) \\\n    n = 1;\n    FIND(a)\n    return n;\n}\n";
        let all = parts(runtime, "int main(void) { return all(); }\n");
        assert_eq!(with(&all, "static int find("), ["start"]);
    }

    #[test]
    fn generated_thread_local_qualifiers_stay_on_definitions_and_declarations() {
        for name in ["SAANRU_PER_THREAD", "SAANRU_CB_SLOT"] {
            let runtime = format!("#if defined(HAS_THREADS)\n#define {name} _Thread_local\n#else\n#define {name}\n#endif\n\
                                   static {name} int slot;\nstatic int next(void) {{ static {name} int n; return ++n; }}\n");
            let all = parts(&runtime, &format!("{}int main(void) {{ return saanru_f_a(0) + next(); }}\n",
                                               long("saanru_f_a", "x += ++slot + next();")));
            assert_eq!(with(&all, &format!("\nSAANRU_ONE {name} int slot;\n")), ["runtime"]);
            assert_eq!(with(&all, &format!("extern SAANRU_ONE {name} int slot;")), ["program"]);
            assert_eq!(with(&all, &format!("static {name} int n;")), ["runtime"]);
        }
    }

    #[test]
    fn macros_cannot_hide_storage_in_a_declaration_or_in_a_copied_function() {
        for definition in ["ALIAS static", "OTHER _Thread_local", "LOCAL(x) static int x",
                           "SAANRU_CB_SLOT _Thread_local int n", "T(x) __thread int x", "T(x) SAANRU_PER_THREAD int x"] {
            for c in [format!("#define {definition}\nint main(void) {{ return 0; }}\n"),
                      format!("int main(void) {{\n#define {definition}\nreturn 0; }}\n")] {
                assert!(of(&format!("{PROGRAM}{c}"), true).is_err(), "{c}");
            }
        }
    }

    #[test]
    fn what_is_not_understood_is_an_error() {
        assert!(of("int main(void) { return 0; }\n", true).is_err());
        let hidden = "#define COUNT static int n\nstatic int f(void) { COUNT; return ++n; }\nint main(void) { return f(); }\n";
        for c in ["int main(void) { return 0;\n", "static int f(void) { return 0; } }\n", "static int f(void) { return 0; }\n", hidden] {
            assert!(of(&format!("{PROGRAM}{c}"), true).is_err(), "{c}");
        }
        assert!(of("int main(void) { return 0; }\n", false).is_ok_and(|parts| parts.is_none()));
    }
}
