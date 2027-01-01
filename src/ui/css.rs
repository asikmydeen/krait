//! Reads CSS: tokens, rules, nesting, layers and conditions, as far as `ui { }` can use them.
//! What it does not know is kept with the class it is about, and is an error only where a
//! program uses that class (`style.rs`). Only a file that is no CSS at all is one by itself.

use std::collections::HashMap;

#[derive(Clone, Debug, PartialEq)]
pub enum Token {
    Ident(String),
    /// The name of a function, whose arguments go up to its `)`.
    Function(String),
    At(String),
    Hash(String),
    Text(String),
    Number(f64),
    Percent(f64),
    Length(f64, String),
    Open(char),
    Close(char),
    Delim(char),
    Space,
}

/// The tokens of a value.
pub fn value(text: &str) -> Result<Vec<Token>, String> {
    let all: Vec<Token> = tokens(text).map_err(|e| e.1)?.into_iter().map(|t| t.0).collect();
    Ok(trim(&all).to_vec())
}

/// Where something is: the file, and the line in it.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Spot {
    pub file: usize,
    pub line: usize,
}

/// Tokens as CSS, without what it can do without.
pub fn written(all: &[Token]) -> String {
    let mut out = String::new();
    let glues = |t: Option<&Token>| matches!(t, None | Some(Token::Delim(',' | '/' | '*')));
    for (i, t) in all.iter().enumerate() {
        let number = |n: f64| {
            let s = n.to_string();
            s.strip_prefix("0.").map(|r| format!(".{}", r)).or_else(|| s.strip_prefix("-0.").map(|r| format!("-.{}", r))).unwrap_or(s)
        };
        match t {
            Token::Ident(n) => out.push_str(&name(n)),
            Token::Function(n) => out.push_str(&(name(n) + "(")),
            Token::At(n) => out.push_str(&format!("@{}", n)),
            Token::Hash(n) => out.push_str(&format!("#{}", n)),
            Token::Text(n) => out.push_str(&format!("\"{}\"", n.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\a "))),
            Token::Number(n) => out.push_str(&number(*n)),
            Token::Percent(n) => out.push_str(&(number(*n) + "%")),
            Token::Length(n, u) => out.push_str(&(number(*n) + u)),
            Token::Open(c) | Token::Close(c) | Token::Delim(c) => out.push(*c),
            Token::Space => {
                let before = i.checked_sub(1).and_then(|i| all.get(i));
                let after = all.get(i + 1);
                if !glues(before) && !glues(after) && !matches!(before, Some(Token::Open(_) | Token::Function(_))) && !matches!(after, Some(Token::Close(_))) {
                    out.push(' ');
                }
            }
        }
    }
    out
}

/// A name as CSS has it, with a `\` before what is none by itself.
fn name(n: &str) -> String {
    n.chars().map(|c| if is_name(c) { c.to_string() } else { format!("\\{}", c) }).collect()
}

type Tokens = Vec<(Token, usize)>;

fn is_name(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '-' || c == '_' || !c.is_ascii()
}

fn tokens(text: &str) -> Result<Tokens, (usize, String)> {
    let s: Vec<char> = text.chars().collect();
    let at = |i: usize| s.get(i).copied().unwrap_or('\0');
    let mut out = Vec::new();
    let (mut i, mut line) = (0, 1);
    // A name can have any character behind a `\`, as in `.hover\:p-4`.
    let name = |i: &mut usize| {
        let mut n = String::new();
        loop {
            let c = at(*i);
            if is_name(c) && c != '\0' {
                n.push(c);
                *i += 1;
            } else if c == '\\' && at(*i + 1) != '\n' && *i + 1 < s.len() {
                *i += 1;
                if at(*i).is_ascii_hexdigit() {
                    let mut code = 0;
                    for _ in 0..6 {
                        let Some(d) = at(*i).to_digit(16) else { break };
                        code = code * 16 + d;
                        *i += 1;
                    }
                    if at(*i).is_whitespace() {
                        *i += 1;
                    }
                    n.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                } else {
                    n.push(at(*i));
                    *i += 1;
                }
            } else {
                return n;
            }
        }
    };
    while i < s.len() {
        let c = s[i];
        let start = line;
        if c.is_whitespace() {
            while at(i).is_whitespace() {
                line += usize::from(at(i) == '\n');
                i += 1;
            }
            out.push((Token::Space, start));
            continue;
        }
        if c == '/' && at(i + 1) == '*' {
            i += 2;
            while i < s.len() && !(at(i) == '*' && at(i + 1) == '/') {
                line += usize::from(at(i) == '\n');
                i += 1;
            }
            i += 2;
            continue;
        }
        if c == '"' || c == '\'' {
            let mut t = String::new();
            i += 1;
            while i < s.len() && at(i) != c {
                if at(i) == '\n' {
                    return Err((line, "this text has no end".to_string()));
                }
                if at(i) == '\\' {
                    i += 1;
                }
                t.push(at(i));
                i += 1;
            }
            if i >= s.len() {
                return Err((start, "this text has no end".to_string()));
            }
            i += 1;
            out.push((Token::Text(t), start));
            continue;
        }
        let signed = usize::from(c == '+' || c == '-');
        let digit = |j: usize| at(j).is_ascii_digit() || at(j) == '.' && at(j + 1).is_ascii_digit();
        if digit(i + signed) {
            let from = i;
            i += signed;
            while at(i).is_ascii_digit() || at(i) == '.' && at(i + 1).is_ascii_digit() {
                i += 1;
            }
            if matches!(at(i), 'e' | 'E') && (at(i + 1).is_ascii_digit() || matches!(at(i + 1), '+' | '-') && at(i + 2).is_ascii_digit()) {
                i += 2;
                while at(i).is_ascii_digit() {
                    i += 1;
                }
            }
            let n: f64 = s[from..i].iter().collect::<String>().parse().map_err(|_| (start, "this is no number".to_string()))?;
            if at(i) == '%' {
                i += 1;
                out.push((Token::Percent(n), start));
            } else if is_name(at(i)) && at(i) != '\0' {
                out.push((Token::Length(n, name(&mut i).to_ascii_lowercase()), start));
            } else {
                out.push((Token::Number(n), start));
            }
            continue;
        }
        if c == '#' || c == '@' {
            i += 1;
            let n = name(&mut i);
            out.push((if c == '#' { Token::Hash(n) } else { Token::At(n.to_ascii_lowercase()) }, start));
            continue;
        }
        let is_sign = c == '-' && !is_name(at(i + 1)) && at(i + 1) != '\\';
        if is_name(c) && !is_sign || c == '\\' {
            let n = name(&mut i);
            if n.is_empty() {
                return Err((start, format!("unexpected `{}`", c)));
            }
            if at(i) == '(' {
                i += 1;
                let n = n.to_ascii_lowercase();
                let is_url = n == "url";
                out.push((Token::Function(n), start));
                while is_url && at(i).is_whitespace() {
                    i += 1;
                }
                // Without quotes it is one text all the same.
                if is_url && !matches!(at(i), '"' | '\'') {
                    let from = i;
                    while i < s.len() && at(i) != ')' {
                        i += 1;
                    }
                    out.push((Token::Text(s[from..i].iter().collect::<String>().trim().to_string()), start));
                }
            } else {
                out.push((Token::Ident(n), start));
            }
            continue;
        }
        i += 1;
        out.push((match c {
            '(' | '[' | '{' => Token::Open(c),
            ')' | ']' | '}' => Token::Close(c),
            _ => Token::Delim(c),
        }, start));
    }
    Ok(out)
}

// What an element or the window can be in. `Condition` has them as bits.
pub const HOVER: u32 = 1;
pub const FOCUS: u32 = 2;
pub const FOCUS_VISIBLE: u32 = 4;
pub const FOCUS_WITHIN: u32 = 8;
pub const ACTIVE: u32 = 16;
pub const DISABLED: u32 = 32;
pub const CHECKED: u32 = 64;
pub const PLACEHOLDER: u32 = 128;
pub const DARK: u32 = 256;
pub const LESS_MOTION: u32 = 512;
/// Only for what can be disabled.
pub const ENABLED: u32 = 1024;
/// There is a mouse, and no screen that one touches.
pub const MOUSE: u32 = 2048;
/// The user has files over it that it takes. No browser has a name for that.
pub const DROP_TARGET: u32 = 4096;
/// The window is at least as high as it is wide.
pub const PORTRAIT: u32 = 8192;

/// What a length in a condition is of: the window, or the nearest container around the element. That has this name, or any if it is empty.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Axis {
    Width,
    Height,
    Container(String),
}

/// From where on this has to be, and what it has to be less than, in pixels.
#[derive(Clone, Debug, PartialEq)]
pub struct Span {
    pub of: Axis,
    /// Whether the lengths are in `rem`. Then they are the pixels for who has letters of the usual size.
    pub is_rem: bool,
    pub from: f64,
    pub to: f64,
}

/// When a rule counts: with all of `is`, none of `is_not`, and all `spans`, of which there is one for what each is about.
#[derive(Clone, Debug, PartialEq)]
pub struct Condition {
    pub is: u32,
    pub is_not: u32,
    pub spans: Vec<Span>,
    pub is_never: bool,
}

impl Condition {
    pub const ALWAYS: Condition = Condition { is: 0, is_not: 0, spans: Vec::new(), is_never: false };
    const NEVER: Condition = Condition { is: 0, is_not: 0, spans: Vec::new(), is_never: true };

    fn with(of: Axis, is_rem: bool, from: f64, to: f64) -> Condition {
        // Every window has a width, but not every element has a container.
        let is_any = from <= 0.0 && to == f64::INFINITY && !matches!(of, Axis::Container(_));
        Condition { spans: if is_any { Vec::new() } else { vec![Span { of, is_rem, from, to }] }, ..Condition::ALWAYS }
    }

    fn and(&self, o: &Condition) -> Condition {
        let mut out = Condition { is: self.is | o.is, is_not: self.is_not | o.is_not, spans: self.spans.clone(), is_never: self.is_never || o.is_never };
        for s in &o.spans {
            match out.spans.iter_mut().find(|t| t.of == s.of && t.is_rem == s.is_rem) {
                Some(t) => (t.from, t.to) = (t.from.max(s.from), t.to.min(s.to)),
                None => out.spans.push(s.clone()),
            }
        }
        out.spans.sort_by(|a, b| (&a.of, a.is_rem).cmp(&(&b.of, b.is_rem)));
        out
    }

    /// `length` says how large something is now, in pixels or, with `true`, in those that `rem` are counted in.
    pub fn holds(&self, states: u32, length: impl Fn(&Axis, bool) -> f64) -> bool {
        self.is & !states == 0 && self.is_not & states == 0 && !self.is_never && self.spans.iter().all(|s| (s.from..s.to).contains(&length(&s.of, s.is_rem)))
    }

    /// Whether it says nothing.
    pub fn is_always(&self) -> bool {
        *self == Condition::ALWAYS
    }

    pub fn is_possible(&self) -> bool {
        self.is & self.is_not == 0 && !self.is_never && self.spans.iter().all(|s| s.from < s.to)
    }
}

/// The number that a container with this name has in the program. One without a name has 0.
pub fn container(name: &str) -> i64 {
    if name.is_empty() {
        return 0;
    }
    let hash = name.bytes().fold(0x811c_9dc5_u32, |h, b| (h ^ u32::from(b)).wrapping_mul(0x0100_0193));
    i64::from(hash % (1 << 30)) + 1
}

#[derive(Clone, Debug)]
pub struct Declaration {
    pub name: String,
    pub value: Vec<Token>,
    pub is_important: bool,
    pub spot: Spot,
}

#[derive(Clone, Debug)]
pub struct Rule {
    /// The class, or nothing for `:root`, `*` and what stands for the whole window.
    pub class: Option<String>,
    /// Which part of a `slider` or `progress` it is about, one more than its place in [`PARTS`], or 0 for the element itself.
    pub part: usize,
    pub when: Condition,
    pub declarations: Vec<Declaration>,
    /// Later layers win, and what is in none wins over all of them.
    pub layer: Vec<usize>,
    pub specificity: u32,
    pub order: usize,
    /// What about its selector or condition cannot be done.
    pub problem: Option<(Spot, String)>,
}

/// All files, with their rules in order.
#[derive(Default)]
pub struct Sheet {
    pub rules: Vec<Rule>,
    /// What `@property` says a custom property is where nobody sets it.
    pub initial: HashMap<String, Vec<Token>>,
    /// The `@keyframes` that count for each name.
    pub keyframes: HashMap<String, Keyframes>,
    /// Each `@font-face`, in order.
    pub faces: Vec<Face>,
    /// Names of layers in the order in which they came up, each with the path to it.
    layers: Vec<Vec<String>>,
}

pub struct Keyframes {
    /// For each block its places, from 0 to 1, and what it says.
    pub steps: Vec<(Vec<f64>, Vec<Declaration>)>,
    layer: Vec<usize>,
    pub problem: Option<(Spot, String)>,
}

/// What an `@font-face` says. What is wrong with it is an error where a program uses the font.
#[derive(Clone, Debug)]
pub struct Face {
    pub family: String,
    /// What each `url()` of its `src` names.
    pub files: Vec<String>,
    pub weights: (i64, i64),
    pub is_italic: bool,
    pub spot: Spot,
    pub problem: Option<String>,
}

impl Face {
    pub fn is_called(&self, name: &str) -> bool {
        self.family.eq_ignore_ascii_case(name)
    }
}

/// The name of a font: a text, or words that need no quotes.
pub fn font_name(t: &[Token]) -> Option<String> {
    if let [Token::Text(n)] = trim(t) {
        return Some(n.clone());
    }
    let words: Option<Vec<&str>> = trim(t).iter().filter(|t| **t != Token::Space).map(|t| if let Token::Ident(w) = t { Some(w.as_str()) } else { None }).collect();
    words.filter(|w| !w.is_empty()).map(|w| w.join(" "))
}

/// One of the selectors of a rule.
#[derive(Clone)]
struct Selector {
    class: Option<String>,
    part: usize,
    when: Condition,
    specificity: u32,
    problem: Option<(Spot, String)>,
}

/// What is around a rule.
#[derive(Clone)]
struct Around {
    selectors: Vec<Selector>,
    when: Condition,
    layer: Vec<String>,
    problem: Option<(Spot, String)>,
}

struct Reader<'s> {
    sheet: &'s mut Sheet,
    tokens: Tokens,
    at: usize,
    file: usize,
}

impl Sheet {
    /// Adds what is in a file. An error has its line.
    pub fn read(&mut self, text: &str, file: usize) -> Result<(), (usize, String)> {
        let tokens = tokens(text)?;
        let mut r = Reader { sheet: self, tokens, at: 0, file };
        let around = Around { selectors: Vec::new(), when: Condition::ALWAYS, layer: Vec::new(), problem: None };
        r.block(&around, false)
    }

    /// The order of a layer: the place of each part of its path among those next to it. A rule
    /// that is in no further layer comes after those that are.
    fn order_of(&mut self, path: &[String]) -> Vec<usize> {
        let mut out = Vec::new();
        for i in 1..=path.len() {
            let part = &path[..i];
            if !self.layers.iter().any(|l| l == part) {
                self.layers.push(part.to_vec());
            }
            let next_to = self.layers.iter().filter(|l| l.len() == i && l[..i - 1] == part[..i - 1]);
            out.push(next_to.take_while(|l| *l != part).count());
        }
        out.push(usize::MAX);
        out
    }
}

impl Reader<'_> {
    fn line(&self) -> usize {
        self.tokens.get(self.at).or(self.tokens.last()).map_or(1, |t| t.1)
    }

    fn spot(&self) -> Spot {
        Spot { file: self.file, line: self.line() }
    }

    fn spaces(&mut self) {
        while matches!(self.tokens.get(self.at), Some((Token::Space, _))) {
            self.at += 1;
        }
    }

    /// What comes before the next `{`, `;` or `}` that is not in brackets, and which it is.
    fn head(&mut self) -> (Vec<Token>, Option<char>) {
        let (mut out, mut depth) = (Vec::new(), 0);
        while let Some((t, _)) = self.tokens.get(self.at) {
            match t {
                Token::Open('{') if depth == 0 => return (out, Some('{')),
                Token::Delim(';') if depth == 0 => return (out, Some(';')),
                Token::Close('}') if depth == 0 => return (out, Some('}')),
                Token::Open(_) | Token::Function(_) => depth += 1,
                Token::Close(_) => depth -= 1,
                _ => {}
            }
            out.push(t.clone());
            self.at += 1;
        }
        (out, None)
    }

    /// Rules and declarations up to the `}`, or to the end of the file.
    fn block(&mut self, around: &Around, is_inner: bool) -> Result<(), (usize, String)> {
        let mut own = Vec::new();
        loop {
            self.spaces();
            let spot = self.spot();
            match self.tokens.get(self.at).map(|t| t.0.clone()) {
                None if is_inner => return Err((spot.line, "a `{` has no `}`".to_string())),
                None => break,
                Some(Token::Close('}')) if is_inner => {
                    self.at += 1;
                    break;
                }
                Some(Token::Delim(';')) => {
                    self.at += 1;
                    continue;
                }
                Some(Token::At(name)) => {
                    // Rules inside come after the declarations before them.
                    self.flush(around, &mut own);
                    self.at += 1;
                    self.at_rule(&name, around, spot)?;
                    continue;
                }
                _ => {}
            }
            let (head, end) = self.head();
            if end == Some('{') && !is_custom(&head) {
                self.flush(around, &mut own);
                self.at += 1;
                let selectors = selectors(&head, around, spot);
                self.block(&Around { selectors, ..around.clone() }, true)?;
                continue;
            }
            if end == Some('{') {
                return Err((spot.line, "a block cannot be the value of a property".to_string()));
            }
            own.push(declaration(&head, spot)?);
        }
        self.flush(around, &mut own);
        Ok(())
    }

    fn flush(&mut self, around: &Around, own: &mut Vec<Declaration>) {
        if own.is_empty() {
            return;
        }
        let layer = self.sheet.order_of(&around.layer);
        for s in &around.selectors {
            let order = self.sheet.rules.len();
            self.sheet.rules.push(Rule {
                class: s.class.clone(),
                part: s.part,
                when: s.when.and(&around.when),
                declarations: own.clone(),
                layer: layer.clone(),
                specificity: s.specificity,
                order,
                problem: s.problem.clone().or(around.problem.clone()),
            });
        }
        own.clear();
    }

    fn at_rule(&mut self, name: &str, around: &Around, spot: Spot) -> Result<(), (usize, String)> {
        let (head, end) = self.head();
        self.at += usize::from(matches!(end, Some('{' | ';')));
        let has_block = end == Some('{');
        match name {
            "charset" => Ok(()),
            "import" => Err((spot.line, "`@import` is not supported; name both files in `saanru.toml`".to_string())),
            "layer" => {
                let names: Vec<Vec<String>> = split(&head, ',').iter().map(|n| {
                    n.iter().filter_map(|t| if let Token::Ident(n) = t { Some(n.clone()) } else { None }).collect()
                }).collect();
                if !has_block {
                    for n in names {
                        let path = [around.layer.clone(), n].concat();
                        self.sheet.order_of(&path);
                    }
                    return Ok(());
                }
                let mut layer = around.layer.clone();
                let own = names.into_iter().next().unwrap_or_default();
                if own.is_empty() {
                    layer.push(format!("(layer without a name {})", self.sheet.layers.len()));
                }
                layer.extend(own);
                self.sheet.order_of(&layer);
                self.block(&Around { layer, ..around.clone() }, true)
            }
            "media" | "container" if has_block => {
                let mut inner = around.clone();
                match if name == "media" { media(&head) } else { containers(&head) } {
                    // Each of several queries is a rule of its own.
                    Ok(all) => {
                        let from = self.at;
                        for when in all {
                            self.at = from;
                            inner.when = around.when.and(&when);
                            self.block(&inner, true)?;
                        }
                        Ok(())
                    }
                    Err(msg) => {
                        inner.problem = inner.problem.or(Some((spot, msg)));
                        self.block(&inner, true)
                    }
                }
            }
            "supports" if has_block => {
                if supports(&head) {
                    self.block(around, true)
                } else {
                    self.skip(spot)
                }
            }
            "property" if has_block => {
                let name = head.iter().find_map(|t| if let Token::Ident(n) = t { Some(n.clone()) } else { None });
                let before = self.sheet.rules.len();
                let selectors = vec![Selector { class: None, part: 0, when: Condition::ALWAYS, specificity: 0, problem: None }];
                self.block(&Around { selectors, ..around.clone() }, true)?;
                for r in self.sheet.rules.split_off(before) {
                    for d in r.declarations {
                        if let (Some(n), "initial-value") = (&name, d.name.as_str()) {
                            self.sheet.initial.insert(n.clone(), d.value);
                        }
                    }
                }
                Ok(())
            }
            "keyframes" if has_block => self.keyframes(&head, around, spot),
            "font-face" if has_block => self.font_face(around, spot),
            "-webkit-keyframes" | "-moz-keyframes" | "page" | "counter-style" if has_block => self.skip(spot),
            _ if has_block => {
                let problem = around.problem.clone().or(Some((spot, format!("`@{}` is not supported", name))));
                self.block(&Around { problem, ..around.clone() }, true)
            }
            _ => Ok(()),
        }
    }

    fn font_face(&mut self, around: &Around, spot: Spot) -> Result<(), (usize, String)> {
        let before = self.sheet.rules.len();
        let selectors = vec![Selector { class: None, part: 0, when: Condition::ALWAYS, specificity: 0, problem: None }];
        self.block(&Around { selectors, when: Condition::ALWAYS, layer: Vec::new(), problem: None }, true)?;
        let mut face = Face { family: String::new(), files: Vec::new(), weights: (400, 400), is_italic: false, spot, problem: None };
        if around.when != Condition::ALWAYS || around.problem.is_some() {
            face.problem = Some("`@font-face` cannot be in a condition; put it at the outermost level".to_string());
        }
        for d in self.sheet.rules.split_off(before).into_iter().flat_map(|r| r.declarations) {
            let t = trim(&d.value);
            let mut wrong = |msg: String| {
                face.problem.get_or_insert(format!("`{}`: {}", d.name, msg));
            };
            match d.name.as_str() {
                "font-family" => match font_name(t) {
                    Some(n) => face.family = n,
                    None => wrong("it needs one name".to_string()),
                },
                // Of a font that the system may have nobody knows how it looks.
                "src" => face.files = t.windows(2).filter_map(|w| if let [Token::Function(f), Token::Text(path)] = w { (f == "url").then(|| path.clone()) } else { None }).collect(),
                "font-weight" => {
                    let all: Option<Vec<i64>> = t.iter().filter(|t| **t != Token::Space).map(|t| match t {
                        Token::Number(n) if (1.0..=1000.0).contains(n) => Some(*n as i64),
                        Token::Ident(w) if w == "normal" => Some(400),
                        Token::Ident(w) if w == "bold" => Some(700),
                        _ => None,
                    }).collect();
                    match all.as_deref() {
                        Some([one]) => face.weights = (*one, *one),
                        Some([a, b]) => face.weights = (*a.min(b), *a.max(b)),
                        _ => wrong("it is a number, or from which one to which, such as `100 900`".to_string()),
                    }
                }
                "font-style" => match t {
                    [Token::Ident(w)] if w == "normal" => face.is_italic = false,
                    [Token::Ident(w)] if w == "italic" => face.is_italic = true,
                    _ => wrong("it is `normal` or `italic`".to_string()),
                },
                // It is there from the start.
                "font-display" => {}
                "unicode-range" => wrong("this is not supported; take the font in one file with all its signs".to_string()),
                _ => wrong("this is not supported in an `@font-face`".to_string()),
            }
        }
        self.sheet.faces.push(face);
        Ok(())
    }

    /// What is wrong in there is an error where an element has this animation.
    fn keyframes(&mut self, head: &[Token], around: &Around, spot: Spot) -> Result<(), (usize, String)> {
        let name = match trim(head) {
            [Token::Ident(n) | Token::Text(n)] => n.clone(),
            _ => return Err((spot.line, "`@keyframes` needs a name".to_string())),
        };
        let mut problem = around.problem.clone();
        if around.when != Condition::ALWAYS {
            problem.get_or_insert((spot, "`@keyframes` cannot be in an `@media` or `@container`; give each its own name".to_string()));
        }
        let mut steps = Vec::new();
        loop {
            self.spaces();
            let spot = self.spot();
            if matches!(self.tokens.get(self.at), Some((Token::Close('}'), _))) {
                self.at += 1;
                break;
            }
            let (head, end) = self.head();
            if end != Some('{') {
                return Err((spot.line, "expected `from`, `to` or a percentage, with a `{` behind it".to_string()));
            }
            self.at += 1;
            let places: Option<Vec<f64>> = split(&head, ',').iter().map(|p| match p.as_slice() {
                [Token::Ident(w)] if w.eq_ignore_ascii_case("from") => Some(0.0),
                [Token::Ident(w)] if w.eq_ignore_ascii_case("to") => Some(1.0),
                [Token::Percent(n)] if (0.0..=100.0).contains(n) => Some(n / 100.0),
                _ => None,
            }).collect();
            if places.is_none() {
                problem.get_or_insert((spot, "the steps of `@keyframes` are `from`, `to` and percentages up to `100%`".to_string()));
            }
            let mut own = Vec::new();
            loop {
                self.spaces();
                let spot = self.spot();
                let (head, end) = self.head();
                if end.is_none() || end == Some('{') {
                    return Err((spot.line, "a step of `@keyframes` has only properties in it, up to a `}`".to_string()));
                }
                self.at += 1;
                if !trim(&head).is_empty() {
                    own.push(declaration(&head, spot)?);
                }
                if end == Some('}') {
                    break;
                }
            }
            steps.push((places.unwrap_or_default(), own));
        }
        let layer = self.sheet.order_of(&around.layer);
        if self.sheet.keyframes.get(&name).is_none_or(|k| k.layer <= layer) {
            self.sheet.keyframes.insert(name, Keyframes { steps, layer, problem });
        }
        Ok(())
    }

    /// Goes behind the `}` of the block that has just started.
    fn skip(&mut self, spot: Spot) -> Result<(), (usize, String)> {
        let mut depth = 1;
        while depth > 0 {
            match self.tokens.get(self.at) {
                Some((Token::Open('{'), _)) => depth += 1,
                Some((Token::Close('}'), _)) => depth -= 1,
                None => return Err((spot.line, "a `{` has no `}`".to_string())),
                _ => {}
            }
            self.at += 1;
        }
        Ok(())
    }
}

/// `--name: ...`, which can have anything as its value.
fn is_custom(head: &[Token]) -> bool {
    matches!(head.first(), Some(Token::Ident(n)) if n.starts_with("--"))
}

fn declaration(head: &[Token], spot: Spot) -> Result<Declaration, (usize, String)> {
    let mut parts = head.iter().skip_while(|t| **t == Token::Space);
    let Some(Token::Ident(name)) = parts.next() else {
        return Err((spot.line, "expected a property, `name: value`".to_string()));
    };
    let rest: Vec<Token> = parts.cloned().collect();
    let rest = trim(&rest);
    let Some((Token::Delim(':'), value)) = rest.split_first() else {
        return Err((spot.line, format!("`{}` has no `:` behind it", name)));
    };
    let mut value = trim(value).to_vec();
    let bang = value.iter().rposition(|t| *t == Token::Delim('!'));
    let is_important = bang.is_some_and(|i| matches!(trim(&value[i + 1..]), [Token::Ident(w)] if w.eq_ignore_ascii_case("important")));
    if let (true, Some(i)) = (is_important, bang) {
        value.truncate(i);
        value = trim(&value).to_vec();
    }
    let name = if name.starts_with("--") { name.clone() } else { name.to_ascii_lowercase() };
    Ok(Declaration { name, value, is_important, spot })
}

pub fn trim(mut t: &[Token]) -> &[Token] {
    while let Some((Token::Space, rest)) = t.split_first() {
        t = rest;
    }
    while let Some((Token::Space, rest)) = t.split_last() {
        t = rest;
    }
    t
}

/// The parts between a separator that is not in brackets.
pub fn split(t: &[Token], by: char) -> Vec<Vec<Token>> {
    let (mut out, mut depth) = (vec![Vec::new()], 0);
    for x in t {
        match x {
            Token::Delim(c) if *c == by && depth == 0 => {
                out.push(Vec::new());
                continue;
            }
            Token::Open(_) | Token::Function(_) => depth += 1,
            Token::Close(_) => depth -= 1,
            _ => {}
        }
        if let Some(last) = out.last_mut() {
            last.push(x.clone());
        }
    }
    out.iter().map(|p| trim(p).to_vec()).collect()
}

fn state(name: &str) -> Option<u32> {
    Some(match name {
        "hover" => HOVER,
        "focus" => FOCUS,
        "focus-visible" => FOCUS_VISIBLE,
        "focus-within" => FOCUS_WITHIN,
        "active" => ACTIVE,
        "disabled" => DISABLED,
        "enabled" => ENABLED,
        "checked" => CHECKED,
        "placeholder-shown" => PLACEHOLDER,
        "drop-target" => DROP_TARGET,
        _ => return None,
    })
}

/// The selectors in front of a block. With `&`, or in another rule, they go on with those around.
fn selectors(head: &[Token], around: &Around, spot: Spot) -> Vec<Selector> {
    let mut out = Vec::new();
    for part in split(head, ',') {
        let outer = if around.selectors.is_empty() {
            vec![Selector { class: None, part: 0, when: Condition::ALWAYS, specificity: 0, problem: None }]
        } else {
            around.selectors.clone()
        };
        let is_nested = !around.selectors.is_empty();
        for o in outer {
            out.extend(selector(&part, &o, is_nested, spot));
        }
    }
    out
}

/// `::slider-track` and so on, as "CSS Form Control Styling" has them, in the order of `std/ui/gauge.snru`.
pub const PARTS: [&str; 3] = ["slider-track", "slider-fill", "slider-thumb"];

/// One selector. `:is` makes several.
fn selector(part: &[Token], outer: &Selector, is_nested: bool, spot: Spot) -> Vec<Selector> {
    let mut all = vec![Selector { class: None, ..outer.clone() }];
    let mut has_outer = !is_nested;
    let mut i = 0;
    let fail = |all: &mut Vec<Selector>, msg: String| all.iter_mut().for_each(|s| { s.problem.get_or_insert((spot, msg.clone())); });
    while i < part.len() {
        match &part[i] {
            Token::Delim('&') => {
                has_outer = true;
                all.iter_mut().for_each(|s| s.class = outer.class.clone());
            }
            Token::Delim('*') => {}
            Token::Delim('.') => {
                i += 1;
                let Some(Token::Ident(n)) = part.get(i) else {
                    fail(&mut all, "a `.` has no name behind it".to_string());
                    break;
                };
                for s in &mut all {
                    if s.class.is_some() {
                        s.problem.get_or_insert((spot, "it needs two classes at once".to_string()));
                    }
                    s.class = Some(n.clone());
                    s.specificity += 100;
                }
            }
            Token::Delim(':') => {
                let is_element = part.get(i + 1) == Some(&Token::Delim(':'));
                i += 1 + usize::from(is_element);
                if let Some(part) = all.iter().find_map(|s| s.part.checked_sub(1)) {
                    fail(&mut all, format!("nothing can stand behind `::{0}`; write a state before it, as in `:hover::{0}`", PARTS[part]));
                }
                match part.get(i) {
                    Some(Token::Ident(n)) if is_element && PARTS.contains(&n.to_ascii_lowercase().as_str()) => {
                        let part = PARTS.iter().position(|p| n.eq_ignore_ascii_case(p)).map_or(0, |i| i + 1);
                        all.iter_mut().for_each(|s| { s.part = part; s.specificity += 1; });
                    }
                    Some(Token::Ident(n)) if !is_element && (n == "root" || n == "host") => {}
                    Some(Token::Ident(n)) if !is_element => match state(&n.to_ascii_lowercase()) {
                        Some(bit) => all.iter_mut().for_each(|s| { s.when.is |= bit; s.specificity += 100; }),
                        None => fail(&mut all, format!("`:{}` is not supported", n)),
                    },
                    Some(Token::Function(n)) if !is_element => {
                        let end = closing(part, i);
                        let inside = &part[i + 1..end];
                        i = end;
                        if n == "not" {
                            match split(inside, ',').iter().map(|p| match p.as_slice() {
                                [Token::Delim(':'), Token::Ident(n)] => state(&n.to_ascii_lowercase()),
                                _ => None,
                            }).collect::<Option<Vec<u32>>>() {
                                Some(bits) => all.iter_mut().for_each(|s| { s.when.is_not |= bits.iter().fold(0, |a, b| a | b); s.specificity += 100; }),
                                None => fail(&mut all, "`:not` works with states only, such as `:not(:disabled)`".to_string()),
                            }
                        } else if n == "is" || n == "where" {
                            let mut next = Vec::new();
                            for s in &all {
                                for p in split(inside, ',') {
                                    let mut found = selector(&p, s, false, spot);
                                    for f in &mut found {
                                        if f.class.is_none() {
                                            f.class = s.class.clone();
                                        }
                                        if n == "where" {
                                            f.specificity = s.specificity;
                                        }
                                    }
                                    next.extend(found);
                                }
                            }
                            all = next;
                        } else {
                            fail(&mut all, format!("`:{}()` is not supported", n));
                        }
                    }
                    Some(Token::Ident(n)) | Some(Token::Function(n)) => {
                        fail(&mut all, format!("`::{}` is not supported", n));
                        if matches!(part.get(i), Some(Token::Function(_))) {
                            i = closing(part, i);
                        }
                    }
                    _ => fail(&mut all, "a `:` has no name behind it".to_string()),
                }
            }
            Token::Space | Token::Delim('>' | '+' | '~') => {
                // A selector for something in or next to something else.
                fail(&mut all, "it depends on other elements around it".to_string());
                all.iter_mut().for_each(|s| s.class = None);
                let last = part[i..].iter().enumerate().filter(|(_, t)| **t == Token::Delim('.')).last();
                if let Some((k, _)) = last {
                    if let Some(Token::Ident(n)) = part.get(i + k + 1) {
                        all.iter_mut().for_each(|s| s.class = Some(n.clone()));
                    }
                } else {
                    all.iter_mut().for_each(|s| s.class = outer.class.clone().or(first_class(part)));
                }
                has_outer = true;
                break;
            }
            Token::Open('[') => {
                fail(&mut all, "attributes in selectors are not supported".to_string());
                i = closing(part, i);
            }
            // Elements of HTML, which `ui { }` does not have: the rule is about nothing here.
            Token::Ident(_) | Token::Hash(_) => return Vec::new(),
            _ => fail(&mut all, "this selector is not supported".to_string()),
        }
        i += 1;
    }
    if !has_outer {
        fail(&mut all, "it depends on other elements around it".to_string());
        all.iter_mut().for_each(|s| s.class = s.class.take().or(outer.class.clone()));
    }
    all
}

fn first_class(part: &[Token]) -> Option<String> {
    part.windows(2).find_map(|w| if let [Token::Delim('.'), Token::Ident(n)] = w { Some(n.clone()) } else { None })
}

/// The bracket that ends what starts at `i`.
pub fn closing(t: &[Token], i: usize) -> usize {
    let mut depth = 0;
    for (k, x) in t.iter().enumerate().skip(i) {
        match x {
            Token::Open(_) | Token::Function(_) => depth += 1,
            Token::Close(_) => {
                depth -= 1;
                if depth == 0 {
                    return k;
                }
            }
            _ => {}
        }
    }
    t.len()
}

/// The queries of an `@media`, of which one has to hold.
fn media(head: &[Token]) -> Result<Vec<Condition>, String> {
    split(head, ',').iter().map(|q| query(q, None)).collect()
}

/// The same for an `@container`, which has its name before the first query.
fn containers(head: &[Token]) -> Result<Vec<Condition>, String> {
    split(trim(head), ',').iter().map(|q| match trim(q) {
        [Token::Ident(n), rest @ ..] if !matches!(n.as_str(), "not" | "and" | "or") => query(rest, Some(n)),
        q => query(q, Some("")),
    }).collect()
}

/// One of them, which is about the container with this name, or about the window.
fn query(q: &[Token], name: Option<&str>) -> Result<Condition, String> {
    let rule = if name.is_some() { "@container" } else { "@media" };
    let mut when = Condition::ALWAYS;
    let mut i = 0;
    let mut is_not = false;
    while i < q.len() {
        match &q[i] {
            Token::Space => {}
            Token::Ident(n) if n == "and" || name.is_none() && matches!(n.as_str(), "screen" | "all" | "only") => {}
            Token::Ident(n) if n == "not" => is_not = true,
            Token::Ident(n) if n == "print" && name.is_none() => when.is_never = true,
            Token::Open('(') => {
                let end = closing(q, i);
                let one = feature(trim(&q[i + 1..end]), name)?;
                let one = if is_not { inverse(&one).ok_or(format!("this `not` is not supported in `{}`", rule))? } else { one };
                is_not = false;
                when = when.and(&one);
                i = end;
            }
            _ => return Err(format!("this `{}` is not supported", rule)),
        }
        i += 1;
    }
    Ok(when)
}

/// Of a condition that says one thing.
fn inverse(c: &Condition) -> Option<Condition> {
    match (c.is.count_ones() + c.is_not.count_ones(), c.spans.as_slice()) {
        (0, []) => Some(if c.is_never { Condition::ALWAYS } else { Condition::NEVER }),
        (1, []) => Some(Condition { is: c.is_not, is_not: c.is, ..Condition::ALWAYS }),
        (0, [s]) if s.from <= 0.0 => Some(Condition::with(s.of.clone(), s.is_rem, s.to, f64::INFINITY)),
        (0, [s]) if s.to == f64::INFINITY => Some(Condition::with(s.of.clone(), s.is_rem, 0.0, s.from)),
        _ => None,
    }
}

/// A length in a query, in pixels, and whether it is in `rem`. `em` is the font that the user starts with there.
fn pixels(t: &Token) -> Option<(f64, bool)> {
    match t {
        Token::Length(n, u) if u == "px" => Some((*n, false)),
        Token::Length(n, u) if u == "rem" || u == "em" => Some((n * 16.0, true)),
        Token::Number(n) if *n == 0.0 => Some((0.0, false)),
        _ => None,
    }
}

/// The least number that is more than `x`: `width > 40rem` starts there.
fn above(x: f64) -> f64 {
    x + 1.0 / 64.0
}

/// What is between the brackets of a query.
fn feature(t: &[Token], container: Option<&str>) -> Result<Condition, String> {
    let t: Vec<&Token> = t.iter().filter(|t| **t != Token::Space).collect();
    let all = Condition::ALWAYS;
    let name = t.iter().find_map(|t| if let Token::Ident(n) = t { Some(n.to_ascii_lowercase()) } else { None }).unwrap_or_default();
    let unknown = || format!("`({}: ...)` is not supported in `{}`", name, if container.is_some() { "@container" } else { "@media" });
    // A container is known by its width only: its height comes from what is in it.
    let of = match (name.trim_start_matches("min-").trim_start_matches("max-"), container) {
        ("width" | "inline-size", Some(c)) => Some(Axis::Container(c.to_string())),
        ("width", None) => Some(Axis::Width),
        ("height", None) => Some(Axis::Height),
        _ => None,
    };
    if let [Token::Ident(_), Token::Delim(':'), value] = t.as_slice() {
        if let (Some(of), Some((x, is_rem))) = (of, pixels(value)) {
            let (from, to) = if name.starts_with("min-") { (x, f64::INFINITY) } else if name.starts_with("max-") { (0.0, above(x)) } else { (x, above(x)) };
            return Ok(Condition::with(of, is_rem, from, to));
        }
        let word = if let (Token::Ident(w), None) = (value, container) { w.to_ascii_lowercase() } else { String::new() };
        return match (name.as_str(), word.as_str()) {
            ("orientation", "portrait") => Ok(Condition { is: PORTRAIT, ..all }),
            ("orientation", "landscape") => Ok(Condition { is_not: PORTRAIT, ..all }),
            ("prefers-color-scheme", "dark") => Ok(Condition { is: DARK, ..all }),
            ("prefers-color-scheme", "light") => Ok(Condition { is_not: DARK, ..all }),
            ("prefers-reduced-motion", "reduce") => Ok(Condition { is: LESS_MOTION, ..all }),
            ("prefers-reduced-motion", "no-preference") => Ok(Condition { is_not: LESS_MOTION, ..all }),
            ("hover" | "any-hover", "hover") | ("pointer" | "any-pointer", "fine") => Ok(Condition { is: MOUSE, ..all }),
            // A system that has only a few colors is none that a window can be on.
            ("forced-colors", "active") => Ok(Condition::NEVER),
            ("forced-colors", "none") => Ok(all),
            ("hover" | "any-hover", "none") | ("pointer" | "any-pointer", "coarse") => Ok(Condition { is_not: MOUSE, ..all }),
            ("pointer" | "any-pointer", "none") => Ok(Condition::NEVER),
            _ => Err(unknown()),
        };
    }
    let Some(of) = of.filter(|_| !name.starts_with("m")) else { return Err(unknown()) };
    // `width >= 40rem`, `40rem <= width < 60rem`
    let mut when = all;
    let mut i = 0;
    let mut before: Option<(f64, bool)> = None;
    let mut is_behind = false;
    while i < t.len() {
        match t[i] {
            Token::Ident(_) => is_behind = true,
            Token::Delim(c @ ('<' | '>')) => {
                let or_same = t.get(i + 1) == Some(&&Token::Delim('='));
                let next = i + 1 + usize::from(or_same);
                let ((x, is_rem), is_less) = match (is_behind, before) {
                    (true, _) => (t.get(next).and_then(|t| pixels(t)).ok_or_else(unknown)?, *c == '<'),
                    (false, Some(x)) => (x, *c == '>'),
                    _ => return Err(unknown()),
                };
                let edge = if is_less == or_same { above(x) } else { x };
                let (from, to) = if is_less { (0.0, edge) } else { (edge, f64::INFINITY) };
                when = when.and(&Condition::with(of.clone(), is_rem, from, to));
                i += usize::from(or_same);
            }
            x => before = pixels(x),
        }
        i += 1;
    }
    Ok(when)
}

/// `@supports`: what this reads it says yes to. Tailwind asks for what old browsers lack.
fn supports(head: &[Token]) -> bool {
    let t = trim(head);
    match t.first() {
        Some(Token::Ident(n)) if n == "not" => !supports(&t[1..]),
        Some(Token::Function(n)) if n == "selector" => false,
        Some(Token::Open('(')) => {
            let end = closing(t, 0);
            let inside = trim(&t[1..end]);
            let first = if matches!(inside.first(), Some(Token::Open('('))) || matches!(inside.first(), Some(Token::Ident(n)) if n == "not") {
                supports(inside)
            } else {
                // Prefixes of one browser are what this is not.
                !matches!(inside.first(), Some(Token::Ident(n)) if n.starts_with('-') && !n.starts_with("--") && !n.starts_with("-saanru-"))
            };
            let rest = trim(t.get(end + 1..).unwrap_or(&[]));
            match rest.first() {
                Some(Token::Ident(n)) if n == "and" => first && supports(&rest[1..]),
                Some(Token::Ident(n)) if n == "or" => first || supports(&rest[1..]),
                _ => first,
            }
        }
        _ => false,
    }
}
