//! `krait fmt`: canonical formatting.
//!
//! The AST has no trivia, so comments, blank lines and the line breaks in long
//! expressions are looked up in the source by position. Formatting must never change
//! program behaviour: `tests/run.sh` formats every program, rebuilds it and
//! compares its output with the original's.

use crate::ast::*;
use crate::lexer::{Tok, Token};
use std::fmt::Write;

pub struct Formatter {
    out: String,
    indent: usize,
    comments: Vec<(usize, String)>,
    next_comment: usize,
    source: Vec<String>,
    tokens: Vec<Token>,
    /// The line of the source that `gap` looked at last.
    seen: usize,
    /// Statements are the elements of a `ui { }`.
    in_ui: bool,
}

pub fn format_program(program: &Program, source: &str) -> String {
    let tokens = crate::lexer::lex(source).unwrap_or_default();
    let mut f = Formatter {
        out: String::new(),
        indent: 0,
        comments: collect_comments(&without_raw(source, &tokens)),
        next_comment: 0,
        source: source.lines().map(str::to_string).collect(),
        tokens,
        seen: 0,
        in_ui: false,
    };
    let mut last_is_line = true;
    let mut items = program.items.iter().peekable();
    while let Some(item) = items.next() {
        if let Item::Use { group: Some(at), .. } = item {
            let of = |i: &&Item| matches!(i, Item::Use { group: Some(g), .. } if g == at);
            let mut names = vec![item];
            while let Some(next) = items.next_if(of) {
                names.push(next);
            }
            if !last_is_line {
                f.out.push('\n');
            }
            f.names(*at, &names);
            last_is_line = true;
            continue;
        }
        // Items of one line stay together, unless the source has a blank line there.
        let is_line = f.is_line(item);
        if !(is_line && last_is_line) && !f.out.is_empty() {
            f.out.push('\n');
        }
        last_is_line = is_line;
        f.item(item);
    }
    f.flush_comments(usize::MAX);
    let mut out = f.out;
    while out.ends_with('\n') {
        out.pop();
    }
    out.push('\n');
    out
}

/// Whether `text` parses to the same program. Positions do not count.
pub fn keeps_meaning(program: &Program, text: &str) -> bool {
    let again = crate::lexer::lex(text).ok().and_then(|t| crate::parser::Parser::new(t).parse_program().ok());
    again.is_some_and(|p| shape(&p) == shape(program))
}

fn shape(program: &Program) -> String {
    let text = format!("{:?}", program);
    let mut parts = text.split("Span { ");
    let mut out = parts.next().unwrap_or("").to_string();
    for part in parts {
        out.push_str(part.split_once('}').map_or(part, |(_, rest)| rest));
    }
    out
}

/// The source with spaces in place of the code of other languages, whose comments are part
/// of that.
fn without_raw<'s>(source: &'s str, tokens: &[Token]) -> std::borrow::Cow<'s, str> {
    let raws: Vec<(Span, usize)> = tokens.iter().filter_map(|t| if let Tok::Raw(code) = &t.tok { Some((t.span, code.chars().count())) } else { None }).collect();
    if raws.is_empty() {
        return source.into();
    }
    let mut out = String::new();
    let (mut line, mut col, mut left) = (1, 1, 0);
    let mut raws = raws.into_iter().peekable();
    for c in source.chars() {
        if let Some((_, length)) = raws.next_if(|(at, _)| (at.line, at.col) == (line, col)) {
            left = length + 2;
        }
        out.push(if left > 0 && c != '\n' { ' ' } else { c });
        left = left.saturating_sub(1);
        (line, col) = if c == '\n' { (line + 1, 1) } else { (line, col + 1) };
    }
    out.into()
}

/// Line comments in the source, in order, ignoring `//` inside strings.
fn collect_comments(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let mut in_str = false;
        let bytes: Vec<char> = raw.chars().collect();
        let mut j = 0;
        while j < bytes.len() {
            match bytes[j] {
                '"' => in_str = !in_str,
                '\\' if in_str => j += 1,
                // `b'"'` starts no text.
                'r' if !in_str && !(j > 0 && (bytes[j - 1].is_alphanumeric() || bytes[j - 1] == '_')) => j += crate::lexer::raw_text(&bytes[j..]).map_or(0, |(_, length)| length - 1),
                'b' if !in_str => j += crate::lexer::byte_literal(&bytes[j..]).map_or(0, |(_, length)| length - 1),
                '/' if !in_str && j + 1 < bytes.len() && bytes[j + 1] == '/' => {
                    out.push((i + 1, raw.chars().skip(j).collect::<String>().trim_end().to_string()));
                    break;
                }
                _ => {}
            }
            j += 1;
        }
    }
    out
}

impl Formatter {
    fn line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// Emits comments that appear before `line` in the original source.
    fn flush_comments(&mut self, line: usize) {
        while let Some((at, text, space)) = self.take_comment(line) {
            let end = self.out.trim_end_matches('\n').len();
            // One behind code stays behind it, if there is no other already.
            let after_comment = self.next_comment > 1 && self.out[..end].ends_with(&self.comments[self.next_comment - 2].1);
            match space {
                Some(space) if end > 0 && !after_comment => self.out.insert_str(end, &format!("{}{}", space, text)),
                _ => {
                    self.gap(at);
                    self.line(&text);
                }
            }
        }
    }

    /// Takes the next comment if it is above `line`: its line, its text and, when it
    /// is behind code, the space between.
    fn take_comment(&mut self, line: usize) -> Option<(usize, String, Option<String>)> {
        let (at, text) = self.comments.get(self.next_comment).filter(|c| c.0 < line)?.clone();
        self.next_comment += 1;
        let code = self.source[at - 1].trim_end().strip_suffix(text.as_str()).unwrap_or("");
        let space = " ".repeat((code.len() - code.trim_end().len()).max(1));
        Some((at, text, (!code.trim().is_empty()).then_some(space)))
    }

    /// Comments above `line`, then the blank line above it if the source has one.
    fn before(&mut self, line: usize) {
        self.flush_comments(line);
        self.gap(line);
    }

    /// Keeps the blank line above `line` of the source, except at the start of a block.
    fn gap(&mut self, line: usize) {
        if line <= self.seen {
            return;
        }
        self.seen = line;
        if self.is_blank_above(line) && !self.out.is_empty() && !self.out.ends_with("{\n") && !self.out.ends_with("\n\n") {
            self.out.push('\n');
        }
    }

    fn is_blank_above(&self, line: usize) -> bool {
        line > 1 && self.source.get(line - 2).is_some_and(|l| l.trim().is_empty())
    }

    /// The token at `span`, or the first one after it.
    fn token_at(&self, span: Span) -> usize {
        self.tokens.partition_point(|t| (t.span.line, t.span.col) < (span.line, span.col))
    }

    /// The first token of `e`, without `(` around it. The span of a call, an operator
    /// or an index is further inside.
    fn first_token(&self, e: &Expr) -> usize {
        match &e.kind {
            ExprKind::Call(..) | ExprKind::GenericCall(..) => {
                // The `(` comes after the name: `a::b(`, `a::b<T>(`.
                let mut i = self.token_at(e.span);
                if i > 0 && self.tokens[i].tok == Tok::LParen {
                    i -= 1;
                }
                while i > 1 && self.tokens[i - 1].tok == Tok::ColonColon {
                    i -= 2;
                }
                i
            }
            ExprKind::Binary(_, x, _) | ExprKind::Index(x, _) | ExprKind::Field(x, _) | ExprKind::MethodCall(x, ..) | ExprKind::GenericMethod(x, ..)
            | ExprKind::CallValue(x, _) | ExprKind::Cast(x, _) | ExprKind::Try(x) | ExprKind::Check(x, _) => self.first_token(x),
            _ => self.token_at(e.span),
        }
    }

    /// Whether token `i` is the first one on its line.
    fn starts_line(&self, i: usize) -> bool {
        i > 0 && self.tokens.get(i).is_some_and(|t| t.span.line > self.tokens[i - 1].span.line)
    }

    fn margin(&self) -> String {
        format!("\n{}", "    ".repeat(self.indent))
    }

    /// Comments above `line`, inside an expression.
    fn inner_comments(&mut self, text: &mut String, line: usize) {
        while let Some((at, comment, space)) = self.take_comment(line) {
            if space.is_none() && self.is_blank_above(at) && !text.ends_with(['(', '[', '{']) {
                text.push('\n');
            }
            text.push_str(&space.unwrap_or_else(|| self.margin()));
            text.push_str(&comment);
        }
    }

    /// `items` between `open` and `close`, the first of which is at `at`. An item that
    /// starts a line in the source starts one here. `pad` goes inside of the brackets.
    fn list(&mut self, open: &str, close: &str, pad: &str, at: Span, items: &[(&str, &Expr)]) -> String {
        let first_token = |f: &Self, name: &str, e: &Expr| {
            let mut i = f.first_token(e);
            while i > 0 && f.tokens[i - 1].tok == Tok::LParen && f.tokens[i - 1].span != at {
                i -= 1;
            }
            // Before a field are its name and the `:`.
            if name.is_empty() { i } else { i.saturating_sub(2) }
        };
        let firsts: Vec<usize> = items.iter().map(|(name, e)| first_token(self, name, e)).collect();
        let is_split = firsts.iter().any(|i| self.starts_line(*i));
        let as_block = firsts.first().is_some_and(|i| self.starts_line(*i));
        self.indent += usize::from(is_split);
        let mut text = open.to_string();
        for (n, ((name, e), i)) in items.iter().zip(&firsts).enumerate() {
            if n > 0 {
                text.push(',');
            }
            if self.starts_line(*i) {
                let line = self.tokens[*i].span.line;
                self.inner_comments(&mut text, line);
                if n > 0 && self.is_blank_above(line) {
                    text.push('\n');
                }
                text.push_str(&self.margin());
            } else {
                text.push_str(if n > 0 { " " } else { pad });
            }
            if !name.is_empty() {
                text.push_str(&format!("{}: ", name));
            }
            text.push_str(&self.expr(e, 0));
        }
        if as_block {
            text.push(',');
            let end = self.matching(self.token_at(at));
            self.inner_comments(&mut text, self.tokens[end].span.line);
        }
        self.indent -= usize::from(is_split);
        text.push_str(&if as_block { self.margin() } else { pad.to_string() });
        text + close
    }

    /// The token that closes the bracket at token `open`.
    fn matching(&self, open: usize) -> usize {
        let mut depth = 0;
        for (i, t) in self.tokens.iter().enumerate().skip(open) {
            match t.tok {
                Tok::LParen | Tok::LBracket | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBracket | Tok::RBrace if depth <= 1 => return i,
                Tok::RParen | Tok::RBracket | Tok::RBrace => depth -= 1,
                _ => {}
            }
        }
        self.tokens.len() - 1
    }

    /// The token that opens the bracket which token `close` closes.
    fn opening_of(&self, close: usize) -> usize {
        let mut depth = 0;
        for i in (0..=close).rev() {
            match self.tokens[i].tok {
                Tok::RParen | Tok::RBracket | Tok::RBrace => depth += 1,
                Tok::LParen | Tok::LBracket | Tok::LBrace if depth <= 1 => return i,
                Tok::LParen | Tok::LBracket | Tok::LBrace => depth -= 1,
                _ => {}
            }
        }
        0
    }

    /// The first `{` from token `from` on that is not in parentheses, and not of an `if` or a
    /// `match` that is a value there.
    fn opening(&self, from: usize) -> usize {
        let mut i = from;
        while i + 1 < self.tokens.len() && self.tokens[i].tok != Tok::LBrace {
            if i > from && self.tokens[i - 1].tok != Tok::Else && matches!(self.tokens[i].tok, Tok::If | Tok::Match) {
                i = self.last_brace(i) + 1;
                continue;
            }
            i = if matches!(self.tokens[i].tok, Tok::LParen | Tok::LBracket) { self.matching(i) + 1 } else { i + 1 };
        }
        i.min(self.tokens.len() - 1)
    }

    /// The source from token `from` to the end of its block, on one line.
    fn source_text(&self, from: usize) -> String {
        let (a, z) = (self.tokens[from].span, self.tokens[self.matching(self.opening(from))].span);
        let part = |n: usize| {
            let end = if n == z.line { z.col } else { usize::MAX };
            let skip = if n == a.line { a.col - 1 } else { 0 };
            self.source[n - 1].chars().take(end).skip(skip).collect::<String>().trim().to_string()
        };
        (a.line..=z.line).map(part).collect::<Vec<_>>().join(" ")
    }

    /// The line of the `}` of the first block from `span` on.
    fn closing(&self, span: Span) -> usize {
        self.tokens[self.matching(self.opening(self.token_at(span)))].span.line
    }

    /// Whether what starts at `span` and has blocks is on one line, with every `else`.
    fn is_on_one_line(&self, span: Span) -> bool {
        self.tokens[self.last_brace(self.token_at(span))].span.line == span.line
    }

    /// The `}` at the end of what starts at token `from` and has blocks, after every `else`.
    fn last_brace(&self, from: usize) -> usize {
        let mut end = self.matching(self.opening(from));
        while self.tokens.get(end + 1).is_some_and(|t| t.tok == Tok::Else) {
            end = self.matching(self.opening(end));
        }
        end
    }

    /// Puts what was written since `from` on one line.
    fn join_lines(&mut self, from: usize) {
        let text = self.out.split_off(from);
        let mut lines = text.lines();
        self.out.push_str(lines.next().unwrap_or(""));
        for line in lines.map(str::trim) {
            let is_end = line.starts_with('}');
            if is_end && self.out.ends_with(',') {
                self.out.pop();
            }
            if !(is_end && self.out.ends_with('{')) {
                self.out.push(' ');
            }
            self.out.push_str(line);
        }
        self.out.push('\n');
    }

    /// Whether the source has parentheses around an operand: `inner` is one, and the
    /// parentheses are from token `open` to `close`.
    fn is_grouped(&self, inner: &Expr, open: usize, close: usize) -> bool {
        matches!(inner.kind, ExprKind::Binary(..) | ExprKind::Cast(..))
            && self.tokens[open].tok == Tok::LParen
            && open < self.first_token(inner)
            && self.token_at(inner.span) < close
    }

    /// Emits the comments above the field or variant `name`, which is on line
    /// `from` or later, and not after `end`. Returns its line.
    fn member(&mut self, from: usize, end: usize, name: &str) -> usize {
        let is_it = |l: &String| {
            let rest = l.trim_start().strip_prefix(name);
            rest.is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        };
        let found = self.source.iter().take(end).skip(from).position(is_it).map(|i| from + i + 1);
        if let Some(line) = found {
            self.before(line);
        }
        found.unwrap_or(from)
    }

    /// Whether the source has `item` on one line.
    fn is_line(&self, item: &Item) -> bool {
        match item {
            Item::Const(_) | Item::Mod { .. } | Item::Use { .. } | Item::Struct(StructDecl { opaque: Some(_), .. }) => true,
            Item::Foreign { code, .. } => !code.contains('\n'),
            Item::Fn(f) => f.is_extern && !has_clauses(f) || !f.is_extern && self.is_line_fn(f),
            Item::Struct(StructDecl { span, .. }) | Item::Enum(EnumDecl { span, .. }) | Item::Impl { span, .. } | Item::Trait(TraitDecl { span, .. }) => {
                self.is_on_one_line(*span)
            }
        }
    }

    /// Clauses have lines of their own.
    fn is_line_fn(&self, f: &FnDecl) -> bool {
        if has_clauses(f) {
            return false;
        }
        match &f.foreign {
            Some(Foreign { source: Source::Code { text, .. }, .. }) => !text.contains('\n'),
            Some(_) => true,
            None => self.closing(written_fn(f).1.span) == f.span.line,
        }
    }

    /// `use a::{b, c as d};`, with the `{` at `open`.
    fn names(&mut self, open: Span, items: &[&Item]) {
        let all: Vec<(&Vec<String>, &Option<String>, Span)> = items.iter().filter_map(|i| if let Item::Use { path, alias, span, .. } = i { Some((path, alias, *span)) } else { None }).collect();
        // `self` is the path itself.
        let first = all[0].0;
        let mut shared = (0..first.len()).take_while(|i| all.iter().all(|(p, ..)| p.get(*i) == first.get(*i))).count();
        if all.len() == 1 {
            shared -= 1;
        }
        let head = crate::parser::written_path(&first[..shared]);
        let name = |(path, alias, _): &(&Vec<String>, &Option<String>, Span)| {
            let name = if path.len() == shared { "self".to_string() } else { crate::parser::written_path(&path[shared..]) };
            alias.as_ref().map_or(name.clone(), |a| format!("{name} as {a}"))
        };
        let from = self.token_at(open);
        let start = self.tokens[..from].iter().rposition(|t| t.tok == Tok::Use).unwrap_or(from);
        self.before(self.tokens[start].span.line);
        let end = self.tokens[self.matching(from)].span.line;
        if end == open.line {
            return self.line(&format!("use {head}::{{{}}};", all.iter().map(name).collect::<Vec<_>>().join(", ")));
        }
        self.line(&format!("use {head}::{{"));
        self.indent += 1;
        for n in &all {
            self.before(n.2.line);
            self.line(&format!("{},", name(n)));
        }
        self.flush_comments(end);
        self.indent -= 1;
        self.line("};");
    }

    fn item(&mut self, item: &Item) {
        let (Item::Struct(StructDecl { span, .. }) | Item::Enum(EnumDecl { span, .. }) | Item::Impl { span, .. } | Item::Trait(TraitDecl { span, .. })) = item else {
            return self.item_lines(item);
        };
        self.before(span.line);
        let from = self.out.len();
        self.item_lines(item);
        if self.is_on_one_line(*span) {
            self.join_lines(from);
        }
    }

    fn item_lines(&mut self, item: &Item) {
        match item {
            Item::Const(c) => {
                self.before(c.span.line);
                let value = self.expr(&c.value, 0);
                self.line(&format!("const {}: {} = {};", c.name, written_type(&c.ty), value));
            }
            Item::Fn(f) => self.fn_decl(f),
            Item::Struct(StructDecl { name, opaque: Some(Opaque { rust: Some(rust), .. }), span, .. }) => {
                self.before(span.line);
                self.line(&format!("extern rust type {} = {};", name, rust));
            }
            Item::Struct(StructDecl { name, opaque: Some(c), span, .. }) => {
                self.before(span.line);
                let clone = c.clone.as_ref().map_or(String::new(), |f| format!("clone: {}, ", f));
                self.line(&format!("extern type {} {{ {}drop: {} }}", name, clone, c.drop));
            }
            Item::Struct(s) => {
                self.before(s.span.line);
                let params = shown_params(&s.type_params, &s.defaults, written_type);
                let head = match &s.rust {
                    Some(rust) => format!("extern rust struct {} = {}", s.name, rust),
                    None => format!("{} {}{}", if s.is_extern { "extern struct" } else { "struct" }, s.name, params),
                };
                self.line(&format!("{} {{", head));
                self.indent += 1;
                let (mut at, end) = (s.span.line, self.closing(s.span));
                for (name, ty) in &s.fields {
                    at = self.member(at, end, name);
                    self.line(&format!("{}: {},", name, written_type(ty)));
                }
                self.flush_comments(end);
                self.indent -= 1;
                self.line("}");
            }
            Item::Enum(e) => {
                self.before(e.span.line);
                let params = shown_params(&e.type_params, &e.defaults, written_type);
                self.line(&match &e.rust {
                    Some(rust) => format!("extern rust enum {} = {} {{", e.name, rust),
                    None => format!("enum {}{} {{", e.name, params),
                });
                self.indent += 1;
                let (mut at, end) = (e.span.line, self.closing(e.span));
                for (name, payload) in &e.variants {
                    at = self.member(at, end, name);
                    if payload.is_empty() {
                        self.line(&format!("{},", name));
                    } else {
                        let ps: Vec<String> = payload.iter().map(written_type).collect();
                        self.line(&format!("{}({}),", name, ps.join(", ")));
                    }
                }
                self.flush_comments(end);
                self.indent -= 1;
                self.line("}");
            }
            Item::Impl { trait_name, ty, methods, type_params, span } => {
                self.before(span.line);
                let generics = if type_params.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", type_params.join(", "))
                };
                match trait_name {
                    Some(t) => self.line(&format!("impl{} {} for {} {{", generics, t, ty)),
                    None => self.line(&format!("impl{} {} {{", generics, ty)),
                }
                self.indent += 1;
                for (i, m) in methods.iter().enumerate() {
                    if i > 0 && !(self.is_line_fn(m) && self.is_line_fn(&methods[i - 1])) {
                        self.out.push('\n');
                    }
                    self.fn_decl(m);
                }
                self.flush_comments(self.closing(*span));
                self.indent -= 1;
                self.line("}");
            }
            Item::Trait(t) => {
                self.before(t.span.line);
                self.line(&format!("trait {} {{", t.name));
                self.indent += 1;
                for m in &t.methods {
                    self.before(m.span.line);
                    let ps: Vec<String> = m
                        .params
                        .iter()
                        .enumerate()
                        .map(|(i, (n, t))| {
                            if n == "self" && i == 0 {
                                match t {
                                    Type::Ref(_, true) => "&mut self".to_string(),
                                    Type::Ref(_, false) => "&self".to_string(),
                                    _ => "self".to_string(),
                                }
                            } else {
                                format!("{}: {}", n, written_type(t))
                            }
                        })
                        .collect();
                    let ret = if m.ret == Type::Unit { String::new() } else { format!(" -> {}", m.ret) };
                    match &m.default {
                        None => self.line(&format!("fn {}({}){};", m.name, ps.join(", "), ret)),
                        Some(body) => {
                            self.line(&format!("fn {}({}){} {{", m.name, ps.join(", "), ret));
                            self.stmts(&body.stmts, body.span);
                            self.line("}");
                        }
                    }
                }
                self.flush_comments(self.closing(t.span));
                self.indent -= 1;
                self.line("}");
            }
            Item::Mod { name, span } => {
                self.before(span.line);
                self.line(&format!("mod {};", name));
            }
            Item::Foreign { lang, code, span } => {
                self.before(span.line);
                self.line(&format!("extern {} {{{}}}", lang.word(), code));
            }
            Item::Use { path, alias, span, .. } => {
                self.before(span.line);
                let alias = alias.as_ref().map_or(String::new(), |a| format!(" as {}", a));
                self.line(&format!("use {}{};", crate::parser::written_path(path), alias));
            }
        }
    }

    fn fn_decl(&mut self, f: &FnDecl) {
        self.before(f.span.line);
        let mut params: Vec<String> = Vec::new();
        for (i, (name, ty)) in f.params.iter().enumerate() {
            // `self`, `&self`, `&mut self` keep their short form.
            if name == "self" && i == 0 {
                match ty {
                    Type::Ref(_, true) => params.push("&mut self".to_string()),
                    Type::Ref(_, false) => params.push("&self".to_string()),
                    _ => params.push("self".to_string()),
                }
            } else {
                params.push(format!("{}: {}", name, written_type(ty)));
            }
        }
        for (clause, &slot) in f.requires.iter().zip(&f.refined_params) {
            params[slot].push_str(&format!(" where {{ {} }}", self.expr(clause, 0)));
        }
        let generics = if f.type_params.is_empty() {
            String::new()
        } else {
            let ps: Vec<String> = f
                .type_params
                .iter()
                .map(|(n, bounds)| {
                    if bounds.is_empty() {
                        n.clone()
                    } else {
                        format!("{}: {}", n, bounds.join(" + "))
                    }
                })
                .collect();
            format!("<{}>", ps.join(", "))
        };
        let (returns, body) = written_fn(f);
        let mut ret = if *returns == Type::Unit { String::new() } else { format!(" -> {}", returns) };
        if f.refined_result {
            ret.push_str(&format!(" where {{ {} }}", self.expr(&f.ensures[0], 0)));
        }
        if let Some(names) = f.foreign.as_ref().and_then(|x| x.borrows.as_ref()) {
            ret.push_str(&if names.is_empty() { " borrows {}".to_string() } else { format!(" borrows {{ {} }}", names.join(", ")) });
        }
        let from = self.token_at(f.span);
        let open = self.tokens[from..].iter().position(|t| t.tok == Tok::LParen).map_or(0, |i| from + i);
        let params = if !params.is_empty() && self.starts_line(open + 1) {
            let margin = self.margin();
            format!("{0}    {1},{0}", margin, params.join(&format!(",{}    ", margin)))
        } else {
            params.join(", ")
        };
        let of = f.foreign.as_ref().map_or(String::new(), |x| format!("extern {} ", x.lang.word()));
        let head = if f.is_extern && f.foreign.is_none() {
            format!("extern fn {}{}({}){};", f.name, generics, params, ret)
        } else {
            format!("{}{}fn {}{}({}){}", of, if f.is_async { "async " } else { "" }, f.name, generics, params, ret)
        };
        if f.is_extern && f.foreign.is_none() {
            self.line(&head);
            return;
        }
        let elsewhere = f.foreign.as_ref().map(|x| match &x.source {
            Source::Path(path) => format!("= {};", crate::parser::foreign_path(x.lang, path)),
            Source::Code { text, .. } => format!("{{{}}}", text),
        });
        if let (Some(source), false) = (&elsewhere, has_clauses(f)) {
            self.line(&format!("{} {}", head, source));
        } else if !has_clauses(f) {
            let from = self.out.len();
            self.line(&format!("{} {{", head));
            self.stmts(&body.stmts, body.span);
            self.line("}");
            if self.is_line_fn(f) {
                self.join_lines(from);
            }
        } else {
            self.line(&head);
            self.indent += 1;
            for c in f.requires.iter().skip(f.refined_params.len()) {
                let text = self.expr(c, 0);
                self.line(&format!("requires {{ {} }}", text));
            }
            for c in f.ensures.iter().skip(usize::from(f.refined_result)) {
                let text = self.expr(c, 0);
                self.line(&format!("ensures {{ {} }}", text));
            }
            if !f.decreases.is_empty() {
                let all: Vec<String> = f.decreases.iter().map(|e| self.expr(e, 0)).collect();
                self.line(&format!("decreases {{ {} }}", all.join(", ")));
            }
            if let Some(path) = elsewhere.as_ref().filter(|s| s.starts_with('=')) {
                self.line(path);
            }
            self.indent -= 1;
            match elsewhere {
                Some(code) if code.starts_with('{') => self.line(&code),
                Some(_) => {}
                None => self.block(&f.body),
            }
        }
    }

    fn block(&mut self, b: &Block) {
        let from = self.out.len();
        self.line("{");
        self.stmts(&b.stmts, b.span);
        self.line("}");
        if self.is_on_one_line(b.span) {
            self.join_lines(from);
        }
    }

    /// What is in the block that starts at `block`.
    fn stmts(&mut self, stmts: &[Stmt], block: Span) {
        self.indent += 1;
        for s in stmts {
            self.stmt(s);
        }
        self.flush_comments(self.closing(block));
        self.indent -= 1;
    }

    /// `{ ... }` with elements in it, behind what comes before.
    fn nodes(&mut self, b: &Block) -> String {
        let saved = std::mem::replace(&mut self.in_ui, true);
        let text = self.block_text(b);
        self.in_ui = saved;
        text
    }

    /// `for` between elements.
    fn rows(&mut self, r: &Rows) {
        let mut head = format!("for {} in {}", r.name, self.header(&r.over));
        if let Some((end, inclusive)) = &r.end {
            head.push_str(&format!("{}{}", if *inclusive { "..=" } else { ".." }, self.header(end)));
        }
        if let Some(k) = &r.key {
            head.push_str(&format!(" key {}", self.header(k)));
        }
        self.line(&format!("{} {{", head));
        self.stmts(&r.body.stmts, r.body.span);
        self.line("}");
    }

    /// Whether the source has `word` at `span`.
    fn written(&self, span: Span, word: &str) -> bool {
        let line = span.line.checked_sub(1).and_then(|l| self.source.get(l));
        line.is_some_and(|l| {
            let mut rest = l.chars().skip(span.col.saturating_sub(1));
            word.chars().all(|c| rest.next() == Some(c))
        })
    }

    /// Statements the parser builds out of shorter syntax are written back in
    /// that syntax. Everything made from one statement has that statement's
    /// span, which is how these are told from code the author wrote out.
    fn sugar(&mut self, s: &Stmt) -> bool {
        match &s.kind {
            StmtKind::Block(b) if b.span == s.span && !self.written(s.span, "{") => {
                if self.written(s.span, "for") {
                    return self.sugar_for(b).is_some();
                }
                // `xs[i + 1] += v`: hidden bindings, then the assignment.
                let Some((last, temps)) = b.stmts.split_last() else { return false };
                let StmtKind::Assign { target, value } = &last.kind else { return false };
                let ExprKind::Binary(op, _, v) = &value.kind else { return false };
                let mut target = target.clone();
                for t in temps.iter().rev() {
                    if let StmtKind::Let { name, init, .. } = &t.kind {
                        put_back(&mut target, name, init);
                    }
                }
                let line = format!("{} {}= {};", self.expr(&target, 0), crate::check::op_text(*op), self.expr(v, 0));
                self.line(&line);
                true
            }
            StmtKind::Assign { target, value } => match &value.kind {
                ExprKind::Binary(op, _, v) if value.span == s.span => {
                    let line = format!("{} {}= {};", self.expr(target, 0), crate::check::op_text(*op), self.expr(v, 0));
                    self.line(&line);
                    true
                }
                _ => false,
            },
            StmtKind::Match { scrutinee, arms } if self.written(s.span, "if") => {
                self.if_let(scrutinee, arms, "");
                true
            }
            StmtKind::While { cond, body, .. } if cond.span == s.span && !self.written(s.span, "loop") => {
                let Some(Stmt { kind: StmtKind::Match { scrutinee, arms }, .. }) = body.stmts.first() else { return false };
                let line = format!("while let {} = {} {{", self.pattern(&arms[0].pattern), self.header(scrutinee));
                self.line(&line);
                self.stmts(&arms[0].body.stmts, arms[0].body.span);
                self.line("}");
                true
            }
            _ => false,
        }
    }

    fn sugar_for(&mut self, b: &Block) -> Option<()> {
        let [first, second, Stmt { kind: StmtKind::While { cond, body, .. }, .. }] = b.stmts.as_slice() else { return None };
        let (StmtKind::Let { name, init: a, .. }, StmtKind::Let { init: z, .. }) = (&first.kind, &second.kind) else { return None };
        let StmtKind::Let { name: var, .. } = &body.stmts.first()?.kind else { return None };
        let over = if name == "__for_arr" {
            self.header(a)
        } else {
            let dots = if matches!(cond.kind, ExprKind::Binary(BinOp::Le, ..)) { "..=" } else { ".." };
            format!("{}{}{}", self.header(a), dots, self.header(z))
        };
        self.line(&format!("for {} in {} {{", var, over));
        self.stmts(&body.stmts[2..], body.span);
        self.line("}");
        Some(())
    }

    fn if_let(&mut self, scrutinee: &Expr, arms: &[MatchArm], lead: &str) {
        let line = format!("{}if let {} = {} {{", lead, self.pattern(&arms[0].pattern), self.header(scrutinee));
        self.line(&line);
        self.stmts(&arms[0].body.stmts, arms[0].body.span);
        match arms.get(1) {
            Some(rest) => self.else_part(&rest.body, arms[1].span),
            None => self.line("}"),
        }
    }

    /// Everything after an `if`'s first block; `outer` is the `if`'s span.
    fn else_part(&mut self, b: &Block, outer: Span) {
        if b.span == outer {
            match b.stmts.as_slice() {
                [] => return self.line("}"),
                [s] => match &s.kind {
                    StmtKind::If { cond, then_block, else_block } => {
                        self.flush_comments(s.span.line);
                        return self.if_chain(cond, then_block, else_block.as_ref(), s.span, "} else ");
                    }
                    StmtKind::Match { scrutinee, arms } => return self.if_let(scrutinee, arms, "} else "),
                    _ => {}
                },
                _ => {}
            }
        }
        self.line("} else {");
        self.stmts(&b.stmts, b.span);
        self.line("}");
    }

    fn if_chain(&mut self, cond: &Expr, then_block: &Block, else_block: Option<&Block>, span: Span, lead: &str) {
        let line = format!("{}if {} {{", lead, self.header(cond));
        self.line(&line);
        self.stmts(&then_block.stmts, then_block.span);
        match else_block {
            Some(eb) => self.else_part(eb, span),
            None => self.line("}"),
        }
    }

    fn pattern(&mut self, p: &Pattern) -> String {
        match p {
            Pattern::Wildcard => "_".to_string(),
            Pattern::Lit(e) => self.expr(e, 0),
            Pattern::Or(alts) => alts.iter().map(|a| self.pattern(a)).collect::<Vec<_>>().join(" | "),
            Pattern::Variant { enum_name, variant, bindings } if bindings.is_empty() => format!("{}::{}", enum_name, variant),
            Pattern::Variant { enum_name, variant, bindings } => {
                format!("{}::{}({})", enum_name, variant, bindings.join(", "))
            }
        }
    }

    fn stmt(&mut self, s: &Stmt) {
        self.before(s.span.line);
        let from = self.out.len();
        self.stmt_lines(s);
        let is_on_one_line = match &s.kind {
            // Before its body come the invariants.
            StmtKind::While { body, .. } => self.closing(body.span) == s.span.line,
            StmtKind::If { .. } | StmtKind::Match { .. } => self.is_on_one_line(s.span),
            StmtKind::Block(b) => b.span == s.span && self.written(s.span, "for") && self.is_on_one_line(s.span),
            StmtKind::Expr(Expr { kind: ExprKind::Ui(ui), .. }) => matches!(&**ui, Ui::Rows(r) if self.closing(r.body.span) == s.span.line),
            _ => false,
        };
        if is_on_one_line {
            self.join_lines(from);
        }
    }

    fn stmt_lines(&mut self, s: &Stmt) {
        if self.sugar(s) {
            return;
        }
        match &s.kind {
            // The rest of `let (a, b) = e;`, whose first part wrote it all.
            StmtKind::Let { init: Expr { kind: ExprKind::Field(base, _), .. }, .. }
                if matches!(&base.kind, ExprKind::Var(n) if n.starts_with("__tuple_let_")) => {}
            StmtKind::Let { name, init, .. } if name.starts_with("__tuple_let_") => {
                // The names are only in the source: `let mut (a, b) =`.
                let text = self.source[s.span.line - 1..].join(" ");
                let text: String = text.chars().skip(s.span.col - 1).collect();
                let names = text.split('=').next().unwrap_or("");
                let names = names.split_whitespace().collect::<Vec<_>>().join(" ");
                let line = format!("{} = {};", names, self.expr(init, 0));
                self.line(&line);
            }
            StmtKind::Let { name, ty, mutable, init } => {
                let m = if *mutable { "mut " } else { "" };
                let value = self.expr(init, 0);
                match ty {
                    Some(t) => self.line(&format!("let {}{}: {} = {};", m, name, written_type(t), value)),
                    None => self.line(&format!("let {}{} = {};", m, name, value)),
                }
            }
            StmtKind::Assign { target, value } => {
                let line = format!("{} = {};", self.expr(target, 0), self.expr(value, 0));
                self.line(&line);
            }
            StmtKind::Give(e) => {
                let line = self.expr(e, 0);
                self.line(&line);
            }
            StmtKind::Expr(e) if self.in_ui => match &e.kind {
                ExprKind::Ui(ui) => {
                    if let Ui::Rows(r) = &**ui {
                        self.rows(r);
                    }
                }
                _ => {
                    let line = self.expr(e, 0);
                    self.line(&line);
                }
            },
            StmtKind::Expr(e) => {
                // Starting with `if`, it would read as a statement.
                let line = format!("{};", self.expr(e, 1));
                self.line(&line);
            }
            StmtKind::Return(v) => match v {
                Some(e) => {
                    let value = self.expr(e, 0);
                    let line = if self.written(s.span, "return") { format!("return {};", value) } else { value };
                    self.line(&line);
                }
                None => self.line("return;"),
            },
            StmtKind::If { cond, then_block, else_block } => self.if_chain(cond, then_block, else_block.as_ref(), s.span, ""),
            StmtKind::While { cond, invariants, decreases, body } => {
                let mut header = if self.written(s.span, "loop") { "loop".to_string() } else { format!("while {}", self.header(cond)) };
                let is_clause = |t: &Token| matches!(&t.tok, Tok::Ident(n) if n == "invariant" || n == "decreases");
                let from = self.token_at(s.span);
                let first = self.tokens[from..].iter().position(is_clause).filter(|_| !(invariants.is_empty() && decreases.is_empty()));
                // On lines of their own, or behind the condition.
                let own_lines = first.is_some_and(|i| self.starts_line(from + i));
                self.indent += 1;
                let space = if own_lines { self.margin() } else { " ".to_string() };
                for inv in invariants {
                    header.push_str(&format!("{}invariant {{ {} }}", space, self.expr(inv, 0)));
                }
                if !decreases.is_empty() {
                    let all: Vec<String> = decreases.iter().map(|e| self.expr(e, 0)).collect();
                    header.push_str(&format!("{}decreases {{ {} }}", space, all.join(", ")));
                }
                self.indent -= 1;
                let space = if own_lines { self.margin() } else { " ".to_string() };
                self.line(&format!("{}{}{{", header, space));
                self.stmts(&body.stmts, body.span);
                self.line("}");
            }
            StmtKind::Break => self.line("break;"),
            StmtKind::Continue => self.line("continue;"),
            StmtKind::Block(b) => self.block(b),
            StmtKind::Match { scrutinee, arms } => {
                let line = format!("match {} {{", self.header(scrutinee));
                self.line(&line);
                self.indent += 1;
                for arm in arms {
                    self.before(arm.span.line);
                    let pat = self.pattern(&arm.pattern);
                    // `P => expr,`
                    if let [Stmt { kind, span }] = arm.body.stmts.as_slice() {
                        if arm.body.span == *span && (!self.written(*span, "{") || matches!(kind, StmtKind::Give(_))) {
                            let text = match kind {
                                StmtKind::Return(None) => Some("return".to_string()),
                                StmtKind::Return(Some(e)) if self.written(*span, "return") => Some(format!("return {}", self.expr(e, 0))),
                                StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Return(Some(e)) => Some(self.expr(e, 0)),
                                StmtKind::Break => Some("break".to_string()),
                                StmtKind::Continue => Some("continue".to_string()),
                                _ => None,
                            };
                            if let Some(text) = text {
                                self.line(&format!("{} => {},", pat, text));
                                continue;
                            }
                        }
                    }
                    let from = self.out.len();
                    self.line(&format!("{} => {{", pat));
                    self.stmts(&arm.body.stmts, arm.body.span);
                    self.line("}");
                    if self.closing(arm.body.span) == arm.span.line {
                        self.join_lines(from);
                    }
                }
                self.flush_comments(self.closing(s.span));
                self.indent -= 1;
                self.line("}");
            }
        }
    }

    /// An expression before a `{`, where a struct literal or a block has to be
    /// in parentheses.
    fn header(&mut self, e: &Expr) -> String {
        fn braces(e: &Expr) -> bool {
            // What is in brackets cannot be taken for the body.
            let outside = match &e.kind {
                ExprKind::StructLit(..) => return true,
                ExprKind::Call(..) | ExprKind::GenericCall(..) | ExprKind::TupleLit(_) | ExprKind::ArrayLit(_) | ExprKind::ArrayRepeat(..) => return false,
                ExprKind::MethodCall(x, ..) | ExprKind::GenericMethod(x, ..) | ExprKind::CallValue(x, _) | ExprKind::Index(x, _) => vec![&**x],
                _ => e.children(),
            };
            outside.into_iter().any(braces)
        }
        let text = self.expr(e, 0);
        // One that is an operand is in parentheses already.
        if matches!(e.kind, ExprKind::Value(_)) || braces(e) { format!("({})", text) } else { text }
    }

    /// `if c { a } else { b }`, when the source has it on one line.
    fn one_line(&mut self, s: &Stmt) -> Option<String> {
        let line = s.span.line;
        let (head, a, rest) = match &s.kind {
            StmtKind::If { cond, then_block, else_block: Some(eb) } => {
                (format!("if {}", self.header(cond)), then_block, eb)
            }
            StmtKind::Match { scrutinee, arms } if arms.len() == 2 && self.written(s.span, "if") => {
                (format!("if let {} = {}", self.pattern(&arms[0].pattern), self.header(scrutinee)), &arms[0].body, &arms[1].body)
            }
            _ => return None,
        };
        let a = self.one_line_block(a, line)?;
        let b = match rest.stmts.as_slice() {
            [inner] if rest.span == s.span => self.one_line(inner)?,
            _ => self.one_line_block(rest, line)?,
        };
        Some(format!("{} {} else {}", head, a, b)).filter(|t| !t.contains('\n'))
    }

    fn one_line_block(&mut self, b: &Block, line: usize) -> Option<String> {
        let [Stmt { kind, span }] = b.stmts.as_slice() else { return None };
        let text = match kind {
            _ if span.line != line => return None,
            StmtKind::Give(e) => self.expr(e, 0),
            StmtKind::Return(Some(e)) => format!("return {}", self.expr(e, 0)),
            StmtKind::Return(None) => "return".to_string(),
            StmtKind::Break => "break".to_string(),
            StmtKind::Continue => "continue".to_string(),
            _ => return None,
        };
        Some(format!("{{ {} }}", text))
    }

    /// Renders with `f` into a string, at the current indentation.
    fn nested(&mut self, f: impl FnOnce(&mut Self)) -> String {
        let outer = std::mem::take(&mut self.out);
        f(self);
        std::mem::replace(&mut self.out, outer).trim().to_string()
    }

    fn expr(&mut self, e: &Expr, parent: u8) -> String {
        let saved = std::mem::replace(&mut self.in_ui, false);
        let (prec, text) = self.expr_prec(e);
        self.in_ui = saved;
        if prec < parent {
            format!("({})", text)
        } else {
            text
        }
    }

    /// How the source writes the number at `span`, if it is `tok`.
    fn spelling(&self, span: Span, tok: &Tok) -> Option<String> {
        let line = self.source.get(span.line.checked_sub(1)?)?;
        let rest: Vec<char> = line.chars().skip(span.col.checked_sub(1)?).collect();
        // In a pattern a byte is a number.
        if let Some((_, length)) = crate::lexer::byte_literal(&rest) {
            return Some(rest[..length].iter().collect());
        }
        // The longest prefix that lexes to exactly this number.
        let end = rest.iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-')).count();
        (1..=end).rev().map(|n| rest[..n].iter().collect::<String>()).find(|text| {
            matches!(crate::lexer::lex(text).as_deref(), Ok([t, _]) if t.tok == *tok)
        })
    }

    /// `r"\d"` keeps its form.
    fn raw_spelling(&self, span: Span, text: &str) -> Option<String> {
        let first = self.source.get(span.line.checked_sub(1)?)?;
        let rest: Vec<char> = first.chars().skip(span.col - 1).collect();
        if rest.first() != Some(&'r') {
            return None;
        }
        let more = self.source[span.line..].iter().flat_map(|l| std::iter::once('\n').chain(l.chars()));
        let rest: Vec<char> = rest.into_iter().chain(more).collect();
        let (found, length) = crate::lexer::raw_text(&rest)?;
        (found == text).then(|| rest[..length].iter().collect())
    }

    fn expr_prec(&mut self, e: &Expr) -> (u8, String) {
        // The block behind an element is its last argument.
        if let ExprKind::Call(_, args) | ExprKind::GenericCall(_, _, args) | ExprKind::MethodCall(_, _, args) | ExprKind::GenericMethod(_, _, _, args) = &e.kind {
            if let Some(Expr { kind: ExprKind::Ui(ui), span }) = args.last() {
                if let (Ui::Nodes(b), true) = (&**ui, self.written(*span, "{")) {
                    let mut head = e.clone();
                    if let ExprKind::Call(_, args) | ExprKind::GenericCall(_, _, args) | ExprKind::MethodCall(_, _, args) | ExprKind::GenericMethod(_, _, _, args) = &mut head.kind {
                        args.pop();
                    }
                    let head = match &head.kind {
                        ExprKind::Call(name, _) if !self.written(e.span, "(") => name.clone(),
                        _ => self.expr(&head, 0),
                    };
                    return (13, format!("{} {}", head, self.nodes(b)));
                }
            }
        }
        match &e.kind {
            ExprKind::Ui(ui) => match &**ui {
                Ui::Nodes(b) => (13, format!("ui {}", self.nodes(b))),
                Ui::Rows(r) => (0, self.nested(|f| f.rows(r))),
            },
            // Numbers keep the spelling they have in the source: 0xFF, 1_000.
            ExprKind::Int(n) => (13, self.spelling(e.span, &Tok::Int(*n as i128)).unwrap_or_else(|| n.to_string())),
            ExprKind::Big(n) => (13, self.spelling(e.span, &Tok::Int(*n as i128)).unwrap_or_else(|| n.to_string())),
            ExprKind::Float(x) => (13, self.spelling(e.span, &Tok::Float(*x)).unwrap_or_else(|| format!("{:?}", x))),
            ExprKind::Str(s) => (13, self.raw_spelling(e.span, s).unwrap_or_else(|| quoted(s))),
            ExprKind::Bool(b) => (13, b.to_string()),
            ExprKind::Var(n) => (13, n.clone()),
            ExprKind::Unary(op, inner) => {
                let t = match op {
                    UnOp::Neg => format!("-{}", self.expr(inner, 12)),
                    UnOp::Not => format!("!{}", self.expr(inner, 12)),
                };
                (12, t)
            }
            ExprKind::Borrow(inner, m) => {
                let t = if *m {
                    format!("&mut {}", self.expr(inner, 12))
                } else {
                    format!("&{}", self.expr(inner, 12))
                };
                (12, t)
            }
            // The parser writes `forall i in 0..3 { c }` out as `c && c && c`.
            ExprKind::Binary(BinOp::And, ..) if self.written(e.span, "forall") => (13, self.source_text(self.token_at(e.span))),
            ExprKind::Binary(op, l, r) => {
                let (prec, sym) = match op {
                    BinOp::Or => (1, "||"),
                    BinOp::And => (2, "&&"),
                    BinOp::Eq => (3, "=="),
                    BinOp::Ne => (3, "!="),
                    BinOp::Lt => (4, "<"),
                    BinOp::Le => (4, "<="),
                    BinOp::Gt => (4, ">"),
                    BinOp::Ge => (4, ">="),
                    BinOp::Add => (9, "+"),
                    BinOp::Sub => (9, "-"),
                    BinOp::Mul => (10, "*"),
                    BinOp::Div => (10, "/"),
                    BinOp::Rem => (10, "%"),
                    BinOp::BitOr => (5, "|"),
                    BinOp::BitXor => (6, "^"),
                    BinOp::BitAnd => (7, "&"),
                    BinOp::Shl => (8, "<<"),
                    BinOp::Shr => (8, ">>"),
                };
                let at = self.token_at(e.span);
                let after = at + if matches!(op, BinOp::Shl | BinOp::Shr) { 2 } else { 1 };
                // Parentheses that are not needed stay: they are there for the reader.
                let group = |is_grouped: bool, prec: u8| if is_grouped { 14 } else { prec };
                let open = if self.tokens[at.max(1) - 1].tok == Tok::RParen { self.opening_of(at - 1) } else { at };
                let left = group(self.is_grouped(l, open, at), prec);
                let right = group(self.is_grouped(r, after, self.matching(after)), prec + 1);
                let mut lt = self.expr(l, left);
                // `x as u64 < y` would start type arguments.
                if matches!(op, BinOp::Lt | BinOp::Shl) && ends_in_type(l) && !lt.ends_with(')') {
                    lt = format!("({})", lt);
                }
                // A line break on either side of the operator stays, too.
                let split = [at, after].into_iter().find(|i| self.starts_line(*i));
                self.indent += usize::from(split.is_some());
                if let Some(i) = split {
                    if i == after {
                        lt.push_str(&format!(" {}", sym));
                    }
                    self.inner_comments(&mut lt, self.tokens[i].span.line);
                    lt.push_str(&self.margin());
                }
                let rt = self.expr(r, right);
                self.indent -= usize::from(split.is_some());
                let text = match split {
                    None => format!("{} {} {}", lt, sym, rt),
                    Some(i) if i == at => format!("{}{} {}", lt, sym, rt),
                    Some(_) => lt + &rt,
                };
                (prec, text)
            }
            // As an operand it goes in parentheses.
            ExprKind::Value(b) => {
                let text = match b.stmts.as_slice() {
                    [s] if !self.written(e.span, "{") => match self.one_line(s) {
                        Some(t) => t,
                        None => self.nested(|f| f.stmt(s)),
                    },
                    [Stmt { kind: StmtKind::Give(x), span }] if span.line == e.span.line => format!("{{ {} }}", self.expr(x, 0)),
                    _ => self.nested(|f| f.block(b)),
                };
                (0, text)
            }
            // Only exists after type checking; never formatted.
            ExprKind::Check(inner, _) => return self.expr_prec(inner),
            ExprKind::Cast(inner, _) if e.byte().is_some() => return self.expr_prec(inner),
            ExprKind::Cast(inner, ty) => (11, format!("{} as {}", self.expr(inner, 11), ty)),
            ExprKind::Call(name, args) => match started(e) {
                Some(cl) if cl.span == e.span => {
                    let ret = if matches!(cl.ret, FOUND_LATER) { String::new() } else { format!("-> {} ", written_type(&cl.ret)) };
                    (13, format!("async {}{}", ret, self.block_text(&cl.body)))
                }
                _ => (13, self.list(&format!("{}(", name), ")", "", e.span, &plain(args))),
            },
            ExprKind::GenericCall(name, targs, args) => {
                let ts: Vec<String> = targs.iter().map(written_type).collect();
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (13, format!("{}<{}>({})", name, ts.join(", "), args.join(", ")))
            }
            ExprKind::Index(base, idx) => (13, format!("{}[{}]", self.expr(base, 13), self.expr(idx, 0))),
            ExprKind::Try(x) => (13, format!("{}?", self.expr(x, 13))),
            ExprKind::Field(base, f) => (13, format!("{}.{}", self.expr(base, 13), f)),
            ExprKind::GenericMethod(base, m, targs, args) => {
                let ts: Vec<String> = targs.iter().map(written_type).collect();
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (13, format!("{}.{}<{}>({})", self.expr(base, 13), m, ts.join(", "), args.join(", ")))
            }
            ExprKind::MethodCall(base, m, args) => {
                let mut text = self.expr(base, 13);
                let dot = self.token_at(e.span);
                let split = self.starts_line(dot);
                self.indent += usize::from(split);
                if split {
                    self.inner_comments(&mut text, e.span.line);
                    text.push_str(&self.margin());
                }
                if m == "await" && args.is_empty() {
                    text.push_str(".await");
                } else {
                    // After the `.` and the name.
                    let open = self.tokens.get(dot + 2).map_or(e.span, |t| t.span);
                    text = self.list(&format!("{}.{}(", text, m), ")", "", open, &plain(args));
                }
                self.indent -= usize::from(split);
                (13, text)
            }
            ExprKind::CallValue(callee, args) => {
                // Calling a function stored in a field needs parentheses. Without
                // them the parser looks up a method of the receiver instead.
                let callee = if matches!(callee.kind, ExprKind::Field(..)) {
                    format!("({})", self.expr(callee, 0))
                } else { self.expr(callee, 13) };
                (13, self.list(&format!("{}(", callee), ")", "", e.span, &plain(args)))
            }
            // An argument with a name.
            ExprKind::StructLit(n, _, fields) if n == NAMED && fields.len() == 1 => (0, format!("{} = {}", fields[0].0, self.expr(&fields[0].1, 0))),
            ExprKind::StructLit(name, targs, fields) => {
                let ts = if targs.is_empty() {
                    String::new()
                } else {
                    let t: Vec<String> = targs.iter().map(written_type).collect();
                    format!("<{}>", t.join(", "))
                };
                if fields.is_empty() {
                    (13, format!("{}{} {{}}", name, ts))
                } else {
                    let from = self.token_at(e.span);
                    let open = self.tokens[from..].iter().find(|t| t.tok == Tok::LBrace).map_or(e.span, |t| t.span);
                    let fields: Vec<(&str, &Expr)> = fields.iter().map(|(k, v)| (k.as_str(), v)).collect();
                    (13, self.list(&format!("{}{} {{", name, ts), "}", " ", open, &fields))
                }
            }
            ExprKind::ArrayLit(els) => (13, self.list("[", "]", "", e.span, &plain(els))),
            ExprKind::ArrayRepeat(el, n) => (13, format!("[{}; {}]", self.expr(el, 0), n)),
            ExprKind::TupleLit(items) => (13, self.list("(", ")", "", e.span, &plain(items))),
            ExprKind::Closure(cl) => {
                let ps: Vec<String> = cl.params.iter().map(|(n, t)| format!("{}: {}", n, written_type(t))).collect();
                let ret = if cl.ret == Type::Unit { String::new() } else { format!(" -> {}", cl.ret) };
                (13, format!("|{}|{} {}", ps.join(", "), ret, self.block_text(&cl.body)))
            }
        }
    }

    /// A block inside an expression.
    fn block_text(&mut self, b: &Block) -> String {
        let outer = std::mem::take(&mut self.out);
        let indent = self.indent;
        self.block(b);
        self.indent = indent;
        std::mem::replace(&mut self.out, outer).trim().to_string()
    }
}

/// What a function says it returns, and its body as it is written: in an `async fn`, the
/// parser has put these into the task that it starts.
fn written_fn(f: &FnDecl) -> (&Type, &Block) {
    let task = f.body.stmts.last().filter(|_| f.is_async).and_then(|s| match &s.kind {
        StmtKind::Return(Some(e)) => started(e),
        _ => None,
    });
    let Some(task) = task else { return (&f.ret, &f.body) };
    match task.body.stmts.last().map(|s| &s.kind) {
        // After copies of parameters.
        Some(StmtKind::Block(b)) if f.body.stmts.len() > 1 => (&task.ret, b),
        _ => (&task.ret, &task.body),
    }
}

/// Whether `f` has clauses other than `where`, which is part of its first line.
fn has_clauses(f: &FnDecl) -> bool {
    f.requires.len() > f.refined_params.len() || f.ensures.len() > usize::from(f.refined_result) || !f.decreases.is_empty()
}

/// `fn(i64)`, not `fn(i64) -> ()`.
fn written_type(t: &Type) -> String {
    t.to_string().replace(" -> ()", "")
}

/// Items of a list that have no names.
fn plain(items: &[Expr]) -> Vec<(&str, &Expr)> {
    items.iter().map(|e| ("", e)).collect()
}

/// Replaces the hidden variable `name` with the index it stands for.
fn put_back(e: &mut Expr, name: &str, with: &Expr) {
    if matches!(&e.kind, ExprKind::Var(n) if n == name) {
        *e = with.clone();
        return;
    }
    if let ExprKind::Index(..) | ExprKind::Field(..) = e.kind {
        for c in e.children_mut() {
            put_back(c, name, with);
        }
    }
}

/// A text with the escapes that the lexer knows. Any other character stays as it is.
fn quoted(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\0' => out.push_str("\\0"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            _ => out.push(c),
        }
    }
    out.push('"');
    out
}

#[allow(dead_code)]
fn join(items: &[String], sep: &str) -> String {
    let mut out = String::new();
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        let _ = write!(out, "{}", it);
    }
    out
}

/// Whether the text of `e` ends with the type of a cast.
fn ends_in_type(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Cast(..) => true,
        ExprKind::Binary(_, _, x) | ExprKind::Unary(_, x) | ExprKind::Check(x, _) => ends_in_type(x),
        _ => false,
    }
}
