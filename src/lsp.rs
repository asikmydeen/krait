//! A Language Server Protocol server over stdio.
//!
//! Uses UTF-16 positions on the wire. The lexer and parser count Unicode scalar values.
//! Outlines use parsed source and editor buffers. Diagnostics and hover run the front end.
mod rename;
mod workspace;

use crate::analyze;
use crate::ast::{Item, Span};
use crate::check::Checked;
use crate::lexer::{lex, Tok};
use crate::parser::Parser;
use crate::ast::Program;
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};

// ---------------------------------------------------------------------------
// JSON
// ---------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_usize(&self) -> Option<usize> {
        match self {
            Json::Num(n) if *n >= 0.0 => Some(*n as usize),
            _ => None,
        }
    }

    pub fn obj(fields: Vec<(&str, Json)>) -> Json {
        Json::Obj(fields.into_iter().map(|(k, v)| (k.to_string(), v)).collect())
    }

    pub fn str(s: impl Into<String>) -> Json {
        Json::Str(s.into())
    }
}

/// How deep arrays and objects can be in each other. The parser and those that walk a value
/// recurse, and the text can come from anywhere.
const MAX_DEPTH: usize = 128;

pub fn parse(src: &str) -> Option<Json> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    let v = parse_value(&chars, &mut i, 0)?;
    skip_ws(&chars, &mut i);
    if i != chars.len() {
        return None;
    }
    Some(v)
}

fn skip_ws(c: &[char], i: &mut usize) {
    while *i < c.len() && c[*i].is_ascii_whitespace() {
        *i += 1;
    }
}

fn parse_value(c: &[char], i: &mut usize, depth: usize) -> Option<Json> {
    skip_ws(c, i);
    if depth == MAX_DEPTH && matches!(c.get(*i), Some('{' | '[')) {
        return None;
    }
    match c.get(*i)? {
        '{' => {
            *i += 1;
            let mut fields = Vec::new();
            skip_ws(c, i);
            if c.get(*i) == Some(&'}') {
                *i += 1;
                return Some(Json::Obj(fields));
            }
            loop {
                skip_ws(c, i);
                let key = match parse_value(c, i, depth + 1)? {
                    Json::Str(s) => s,
                    _ => return None,
                };
                skip_ws(c, i);
                if c.get(*i) != Some(&':') {
                    return None;
                }
                *i += 1;
                let value = parse_value(c, i, depth + 1)?;
                fields.push((key, value));
                skip_ws(c, i);
                match c.get(*i) {
                    Some(',') => *i += 1,
                    Some('}') => {
                        *i += 1;
                        return Some(Json::Obj(fields));
                    }
                    _ => return None,
                }
            }
        }
        '[' => {
            *i += 1;
            let mut items = Vec::new();
            skip_ws(c, i);
            if c.get(*i) == Some(&']') {
                *i += 1;
                return Some(Json::Arr(items));
            }
            loop {
                items.push(parse_value(c, i, depth + 1)?);
                skip_ws(c, i);
                match c.get(*i) {
                    Some(',') => *i += 1,
                    Some(']') => {
                        *i += 1;
                        return Some(Json::Arr(items));
                    }
                    _ => return None,
                }
            }
        }
        '"' => {
            *i += 1;
            let mut out = String::new();
            while let Some(&ch) = c.get(*i) {
                *i += 1;
                match ch {
                    '"' => return Some(Json::Str(out)),
                    '\\' => {
                        let esc = *c.get(*i)?;
                        *i += 1;
                        match esc {
                            '"' => out.push('"'),
                            '\\' => out.push('\\'),
                            '/' => out.push('/'),
                            'n' => out.push('\n'),
                            't' => out.push('\t'),
                            'r' => out.push('\r'),
                            'b' => out.push('\u{8}'),
                            'f' => out.push('\u{c}'),
                            'u' => {
                                let mut value = hex_unit(c, i)?;
                                if (0xd800..=0xdbff).contains(&value) {
                                    let mut next = *i;
                                    if let Some(low) = expect(c, &mut next, "\\u")
                                        .and_then(|()| hex_unit(c, &mut next))
                                        .filter(|low| (0xdc00..=0xdfff).contains(low))
                                    {
                                        value = 0x10000 + ((value - 0xd800) << 10) + low - 0xdc00;
                                        *i = next;
                                    }
                                }
                                out.push(char::from_u32(value).unwrap_or('\u{fffd}'));
                            }
                            _ => return None,
                        }
                    }
                    other => out.push(other),
                }
            }
            None
        }
        't' => {
            expect(c, i, "true")?;
            Some(Json::Bool(true))
        }
        'f' => {
            expect(c, i, "false")?;
            Some(Json::Bool(false))
        }
        'n' => {
            expect(c, i, "null")?;
            Some(Json::Null)
        }
        _ => {
            let start = *i;
            while *i < c.len() && (c[*i].is_ascii_digit() || matches!(c[*i], '-' | '+' | '.' | 'e' | 'E')) {
                *i += 1;
            }
            let text: String = c[start..*i].iter().collect();
            text.parse::<f64>().ok().map(Json::Num)
        }
    }
}

fn hex_unit(c: &[char], i: &mut usize) -> Option<u32> {
    let hex: String = c.get(*i..*i + 4)?.iter().collect();
    *i += 4;
    u32::from_str_radix(&hex, 16).ok()
}

fn expect(c: &[char], i: &mut usize, word: &str) -> Option<()> {
    for ch in word.chars() {
        if c.get(*i) != Some(&ch) {
            return None;
        }
        *i += 1;
    }
    Some(())
}

pub fn to_string(j: &Json) -> String {
    let mut out = String::new();
    write_json(j, &mut out);
    out
}

fn write_json(j: &Json, out: &mut String) {
    match j {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => {
            if n.fract() == 0.0 && n.abs() < 9e15 {
                out.push_str(&format!("{}", *n as i64));
            } else {
                out.push_str(&format!("{}", n));
            }
        }
        Json::Str(s) => {
            out.push('"');
            for ch in s.chars() {
                match ch {
                    '"' => out.push_str("\\\""),
                    '\\' => out.push_str("\\\\"),
                    '\n' => out.push_str("\\n"),
                    '\t' => out.push_str("\\t"),
                    '\r' => out.push_str("\\r"),
                    c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        Json::Arr(items) => {
            out.push('[');
            for (i, it) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(it, out);
            }
            out.push(']');
        }
        Json::Obj(fields) => {
            out.push('{');
            for (i, (k, v)) in fields.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_json(&Json::Str(k.clone()), out);
                out.push(':');
                write_json(v, out);
            }
            out.push('}');
        }
    }
}

// ---------------------------------------------------------------------------
// JSON-RPC framing
// ---------------------------------------------------------------------------

fn read_message(r: &mut impl BufRead) -> std::io::Result<Option<String>> {
    let mut len: Option<usize> = None;
    loop {
        let mut line = String::new();
        if r.read_line(&mut line)? == 0 {
            return Ok(None);
        }
        let t = line.trim_end();
        if t.is_empty() {
            break;
        }
        if let Some(v) = t.strip_prefix("Content-Length:") {
            len = v.trim().parse().ok();
        }
    }
    let len = match len {
        Some(l) => l,
        None => return Ok(None),
    };
    let mut buf = vec![0u8; len];
    std::io::Read::read_exact(r, &mut buf)?;
    Ok(Some(String::from_utf8_lossy(&buf).to_string()))
}

fn write_message(w: &mut impl Write, j: &Json) {
    let body = to_string(j);
    let _ = write!(w, "Content-Length: {}\r\n\r\n{}", body.len(), body);
    let _ = w.flush();
}

fn respond(w: &mut impl Write, id: Option<Json>, result: Json) {
    let msg = Json::obj(vec![
        ("jsonrpc", Json::str("2.0")),
        ("id", id.unwrap_or(Json::Null)),
        ("result", result),
    ]);
    write_message(w, &msg);
}

fn notify(w: &mut impl Write, method: &str, params: Json) {
    let msg = Json::obj(vec![
        ("jsonrpc", Json::str("2.0")),
        ("method", Json::str(method)),
        ("params", params),
    ]);
    write_message(w, &msg);
}

// ---------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------

pub fn run() -> std::process::ExitCode {
    let stdin = std::io::stdin();
    let mut reader = BufReader::new(stdin.lock());
    let stdout = std::io::stdout();
    let mut writer = std::io::BufWriter::new(stdout.lock());
    let mut docs: HashMap<String, String> = HashMap::new();
    let mut workspace = workspace::Workspace::default();
    let mut versions = HashMap::new();
    let mut versioned_edits = false;

    loop {
        let body = match read_message(&mut reader) {
            Ok(Some(b)) => b,
            Ok(None) => break,
            Err(e) => {
                eprintln!("saanru lsp: {}", e);
                break;
            }
        };
        let msg = match parse(&body) {
            Some(m) => m,
            None => continue,
        };
        let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("").to_string();
        let id = msg.get("id").cloned();
        let params = msg.get("params").cloned().unwrap_or(Json::Null);

        match method.as_str() {
            "initialize" => {
                workspace.initialize(&params);
                versioned_edits = params.get("capabilities").and_then(|c| c.get("workspace"))
                    .and_then(|w| w.get("workspaceEdit")).and_then(|w| w.get("documentChanges")) == Some(&Json::Bool(true));
                let caps = Json::obj(vec![
                    (
                        "capabilities",
                        Json::obj(vec![
                            ("textDocumentSync", Json::Num(1.0)),
                            ("positionEncoding", Json::str("utf-16")),
                            ("documentSymbolProvider", Json::Bool(true)),
                            ("workspaceSymbolProvider", Json::Bool(true)),
                            ("workspace", Json::obj(vec![("workspaceFolders", Json::obj(vec![
                                ("supported", Json::Bool(true)), ("changeNotifications", Json::Bool(true)),
                            ]))])),
                            ("foldingRangeProvider", Json::Bool(true)),
                            ("hoverProvider", Json::Bool(true)),
                            ("definitionProvider", Json::Bool(true)),
                            ("renameProvider", Json::obj(vec![("prepareProvider", Json::Bool(true))])),
                        ]),
                    ),
                    (
                        "serverInfo",
                        Json::obj(vec![("name", Json::str("saanru")), ("version", Json::str("0.1"))]),
                    ),
                ]);
                respond(&mut writer, id, caps);
            }
            "initialized" => {}
            "workspace/didChangeWorkspaceFolders" => workspace.change(&params),
            "workspace/symbol" => {
                if let Some(query) = params.get("query").and_then(Json::as_str) {
                    respond(&mut writer, id, Json::Arr(workspace.search(query, &docs)));
                } else {
                    write_message(&mut writer, &Json::obj(vec![
                        ("jsonrpc", Json::str("2.0")), ("id", id.unwrap_or(Json::Null)),
                        ("error", Json::obj(vec![("code", Json::Num(-32602.0)), ("message", Json::str("expected a string query"))])),
                    ]));
                }
            }
            "textDocument/didOpen" => {
                if let Some(doc) = params.get("textDocument") {
                    let uri = doc.get("uri").and_then(|u| u.as_str()).unwrap_or("").to_string();
                    let text = doc.get("text").and_then(|t| t.as_str()).unwrap_or("").to_string();
                    versions.insert(uri.clone(), doc.get("version").cloned().unwrap_or(Json::Null));
                    docs.insert(uri.clone(), text.clone());
                    publish_diagnostics(&mut writer, &uri, &text);
                }
            }
            "textDocument/didChange" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                if let Some(changes) = params.get("contentChanges").and_then(|c| match c {
                    Json::Arr(items) => items.last(),
                    _ => None,
                }) {
                    if let Some(text) = changes.get("text").and_then(|t| t.as_str()) {
                        versions.insert(uri.clone(), params.get("textDocument").and_then(|d| d.get("version")).cloned().unwrap_or(Json::Null));
                        docs.insert(uri.clone(), text.to_string());
                        publish_diagnostics(&mut writer, &uri, text);
                    }
                }
            }
            "textDocument/didClose" => {
                let uri = params
                    .get("textDocument")
                    .and_then(|d| d.get("uri"))
                    .and_then(|u| u.as_str())
                    .unwrap_or("")
                    .to_string();
                versions.remove(&uri);
                docs.remove(&uri);
                let p = Json::obj(vec![("uri", Json::str(uri.clone())), ("diagnostics", Json::Arr(Vec::new()))]);
                notify(&mut writer, "textDocument/publishDiagnostics", p);
            }
            "textDocument/documentSymbol" | "textDocument/foldingRange" => {
                let uri = params.get("textDocument").and_then(|d| d.get("uri")).and_then(Json::as_str);
                let items = uri.and_then(|u| docs.get(u).map(|text| (u, text))).map_or_else(Vec::new, |(uri, text)| {
                    if method == "textDocument/documentSymbol" { document_symbols(uri, text) } else { folding_ranges(text) }
                });
                respond(&mut writer, id, Json::Arr(items));
            }
            "textDocument/rename" | "textDocument/prepareRename" => {
                let prepare = method == "textDocument/prepareRename";
                match rename::request(&params, &docs, &workspace, prepare, versioned_edits.then_some(&versions)) {
                    Ok(result) => respond(&mut writer, id, result),
                    Err(_) if prepare => respond(&mut writer, id, Json::Null),
                    Err(msg) => write_message(&mut writer, &Json::obj(vec![
                        ("jsonrpc", Json::str("2.0")), ("id", id.unwrap_or(Json::Null)),
                        ("error", Json::obj(vec![("code", Json::Num(-32803.0)), ("message", Json::str(msg))])),
                    ])),
                }
            }
            "textDocument/hover" => {
                let result = hover_or_definition(&params, &docs, false);
                respond(&mut writer, id, result);
            }
            "textDocument/definition" => {
                let result = hover_or_definition(&params, &docs, true);
                respond(&mut writer, id, result);
            }
            "shutdown" => respond(&mut writer, id, Json::Null),
            "exit" => break,
            _ => {
                if id.is_some() {
                    respond(&mut writer, id, Json::Null);
                }
            }
        }
    }
    std::process::ExitCode::SUCCESS
}

/// Saanru counts scalars, LSP counts UTF-16 units. Only supplementary characters
/// add a unit. Index them once so looking up every symbol on a long line stays cheap.
struct Line {
    len: usize,
    extra: Vec<usize>,
}

impl Line {
    fn units(&self, col: usize) -> usize {
        let col = col.min(self.len);
        col + self.extra.partition_point(|&at| at < col)
    }
}

struct Lines(Vec<Line>);

impl Lines {
    fn new(text: &str) -> Self {
        Self(crate::lexer::source_lines(text).map(|(_, line)| {
            let mut extra = Vec::new();
            let mut len = 0;
            for c in line.chars() {
                if c.len_utf16() == 2 { extra.push(len); }
                len += 1;
            }
            Line { len, extra }
        }).collect())
    }

    fn range(&self, span: Span, width: usize) -> Json {
        let line = span.line.saturating_sub(1).min(self.0.len() - 1);
        let col = span.col.saturating_sub(1);
        let pos = |col| Json::obj(vec![
            ("line", Json::Num(line as f64)),
            ("character", Json::Num(self.0[line].units(col) as f64)),
        ]);
        Json::obj(vec![("start", pos(col)), ("end", pos(col.saturating_add(width)))])
    }
}

/// A flat SymbolInformation outline works for clients with or without hierarchical symbol support.
fn document_symbols(uri: &str, text: &str) -> Vec<Json> {
    let Ok(tokens) = lex(text) else { return Vec::new(); };
    let mut parser = Parser::new(tokens);
    let Ok(program) = parser.parse_program() else { return Vec::new(); };
    let tokens = parser.tokens();
    let lines = Lines::new(text);
    let mut out = Vec::new();
    let mut add = |name: &str, span: Span, kind: u8, container: Option<&str>| {
        // Each named declaration's parser span is its keyword, followed by the name itself.
        let Ok(at) = tokens.binary_search_by_key(&span, |t| t.span) else { return; };
        let Some(token) = tokens.get(at + 1) else { return; };
        if !matches!(&token.tok, Tok::Ident(n) if n == name) { return; }
        let location = Json::obj(vec![("uri", Json::str(uri)), ("range", lines.range(token.span, name.chars().count()))]);
        let mut fields = vec![("name", Json::str(name)), ("kind", Json::Num(kind as f64)), ("location", location)];
        if let Some(owner) = container { fields.push(("containerName", Json::str(owner))); }
        out.push(Json::obj(fields));
    };
    for item in program.items {
        match item {
            Item::Mod { name, span } => add(&name, span, 2, None),
            Item::Fn(f) => add(&f.name, f.span, 12, None),
            Item::Const(c) => add(&c.name, c.span, 14, None),
            Item::Enum(e) => add(&e.name, e.span, 10, None),
            Item::Struct(s) => add(&s.name, s.span, 23, None),
            Item::Trait(t) => {
                add(&t.name, t.span, 11, None);
                for m in t.methods { add(&m.name, m.span, 6, Some(&t.name)); }
            }
            Item::Impl { ty, methods, trait_name, .. } => {
                let owner = match trait_name { Some(t) => format!("{t} for {ty}"), None => ty.to_string() };
                for m in methods { add(&m.name, m.span, 6, Some(&owner)); }
            }
            Item::Use { .. } | Item::Foreign { .. } => {}
        }
    }
    out
}

fn folding_ranges(text: &str) -> Vec<Json> {
    let Ok(tokens) = lex(text) else { return Vec::new(); };
    let mut opens = Vec::new();
    let mut pairs = Vec::new();
    for t in tokens {
        let start = t.span.line - 1;
        match t.tok {
            Tok::LBrace => opens.push(start),
            Tok::RBrace => {
                if let Some(open) = opens.pop() {
                    if open < start { pairs.push((open, start)); }
                }
            }
            // Foreign bodies arrive as one lexer token, with both outer braces consumed.
            Tok::Raw(body) => {
                let newlines = crate::lexer::source_lines(&body).count() - 1;
                if newlines > 0 { pairs.push((start, start + newlines)); }
            }
            _ => {}
        }
    }
    // Line-only clients can display at most one fold beginning on any given line.
    pairs.sort_unstable_by_key(|&(start, end)| (start, std::cmp::Reverse(end)));
    pairs.dedup_by_key(|pair| pair.0);
    pairs.into_iter().map(|(start, end)| Json::obj(vec![
        ("startLine", Json::Num(start as f64)), ("endLine", Json::Num(end as f64)),
    ])).collect()
}

fn publish_diagnostics(w: &mut impl Write, uri: &str, text: &str) {
    let path = path_from_uri(uri);
    let mut diagnostics = Vec::new();
    if let Err(errs) = analyze(&path, Some(text)) {
        let lines = Lines::new(text);
        for d in errs {
            // An error in a module this file loads is shown at the top.
            let here = d.file == path;
            let span = if here { Span::new(d.line, d.col) } else { Span::new(1, 1) };
            let msg = if here { d.msg } else { format!("{}:{}:{}: {}", d.file, d.line, d.col, d.msg) };
            diagnostics.push(Json::obj(vec![
                ("range", lines.range(span, 1)),
                ("severity", Json::Num(1.0)),
                ("source", Json::str("saanru")),
                ("code", Json::str(d.phase)),
                ("message", Json::str(msg)),
            ]));
        }
    }
    let params = Json::obj(vec![("uri", Json::str(uri)), ("diagnostics", Json::Arr(diagnostics))]);
    notify(w, "textDocument/publishDiagnostics", params);
}

/// Hover shows the declaration's signature; definition returns its location.
fn hover_or_definition(params: &Json, docs: &HashMap<String, String>, want_definition: bool) -> Json {
    let uri = match params.get("textDocument").and_then(|d| d.get("uri")).and_then(|u| u.as_str()) {
        Some(u) => u.to_string(),
        None => return Json::Null,
    };
    let text = match docs.get(&uri) {
        Some(t) => t,
        None => return Json::Null,
    };
    let pos = match params.get("position") {
        Some(p) => p,
        None => return Json::Null,
    };
    let line = pos.get("line").and_then(|l| l.as_usize()).unwrap_or(0);
    let character = pos.get("character").and_then(|c| c.as_usize()).unwrap_or(0);
    let path = path_from_uri(&uri);
    if let Some(rule) = class_at(text, line, character).and_then(|c| crate::ui::rule_of(&path, &c)) {
        return if want_definition {
            let Some((uri, text)) = opened(&rule.file, docs) else { return Json::Null };
            let start = Span { line: rule.line, col: 1, ..Span::default() };
            Json::obj(vec![("uri", Json::str(uri)), ("range", Lines::new(&text).range(start, 1))])
        } else {
            Json::obj(vec![("contents", Json::obj(vec![("kind", Json::str("markdown")), ("value", Json::str(format!("```css\n{}\n```", rule.text)))]))])
        };
    }
    let word = match word_at(text, line, character) {
        Some(w) => w,
        None => return Json::Null,
    };
    let compiled = match analyze(&path, Some(text)) {
        Ok(c) => c,
        Err(_) => return Json::Null,
    };
    let (signature, span) = match symbol(&compiled.program, &compiled.checked, &word) {
        Some(x) => x,
        None => return Json::Null,
    };

    if want_definition {
        let file = span.file_name(&path);
        // The library in the compiler is no file, so there is nothing to open.
        let Some((uri, text)) = (if file == path { Some((uri, text.clone())) } else { opened(&file, docs) }) else { return Json::Null };
        let range = Lines::new(&text).range(span, 1);
        Json::obj(vec![("uri", Json::str(uri)), ("range", range)])
    } else {
        Json::obj(vec![(
            "contents",
            Json::obj(vec![
                ("kind", Json::str("markdown")),
                ("value", Json::str(format!("```saanru\n{}\n```", signature))),
            ]),
        )])
    }
}

/// The URI and the text of a file: those of its buffer if the editor has one.
fn opened(file: &str, docs: &HashMap<String, String>) -> Option<(String, String)> {
    let path = std::path::absolute(file).ok()?;
    let same = crate::watch::canonical(&path);
    docs.iter().find(|(uri, _)| crate::watch::canonical(path_from_uri(uri).as_ref()) == same)
        .map(|(uri, text)| (uri.clone(), text.clone()))
        .or_else(|| Some((workspace::file_uri(&path)?, std::fs::read_to_string(&path).ok()?)))
}

fn symbol(program: &Program, _checked: &Checked, word: &str) -> Option<(String, Span)> {
    for item in &program.items {
        match item {
            Item::Fn(f) if f.name == word => {
                let params: Vec<String> = f
                    .params
                    .iter()
                    .map(|(n, t)| {
                        if n == "self" {
                            match t {
                                crate::ast::Type::Ref(_, true) => "&mut self".to_string(),
                                crate::ast::Type::Ref(_, false) => "&self".to_string(),
                                _ => "self".to_string(),
                            }
                        } else {
                            format!("{}: {}", n, t)
                        }
                    })
                    .collect();
                let ret = if f.ret == crate::ast::Type::Unit { String::new() } else { format!(" -> {}", f.ret) };
                return Some((format!("fn {}({}){}", f.name, params.join(", "), ret), f.span));
            }
            Item::Struct(sd) if sd.name == word => {
                let fields: Vec<String> = sd.fields.iter().map(|(n, t)| format!("{}: {}", n, t)).collect();
                return Some((format!("struct {} {{ {} }}", sd.name, fields.join(", ")), sd.span));
            }
            Item::Enum(en) if en.name == word => {
                let variants: Vec<String> = en
                    .variants
                    .iter()
                    .map(|(n, p)| {
                        if p.is_empty() {
                            n.clone()
                        } else {
                            format!("{}({})", n, p.iter().map(|t| t.to_string()).collect::<Vec<_>>().join(", "))
                        }
                    })
                    .collect();
                return Some((format!("enum {} {{ {} }}", en.name, variants.join(", ")), en.span));
            }
            _ => {}
        }
    }
    None
}

/// The word between spaces at this place, if it is in a text of one line.
fn class_at(text: &str, line0: usize, ch0: usize) -> Option<String> {
    let line = crate::lexer::source_lines(text).nth(line0)?.1;
    let mut word = String::new();
    let (mut in_text, mut is_escaped, mut has_cursor, mut units) = (false, false, false, 0);
    for c in line.chars() {
        let ends = !in_text || c == '"' && !is_escaped || c.is_whitespace();
        if ends && has_cursor {
            break;
        }
        if ends {
            word.clear();
        } else {
            word.push(c);
        }
        if c == '"' && !is_escaped {
            in_text = !in_text;
        }
        is_escaped = in_text && c == '\\' && !is_escaped;
        has_cursor |= !ends && (units..units + c.len_utf16()).contains(&ch0);
        units += c.len_utf16();
    }
    (has_cursor && !word.is_empty()).then_some(word)
}

fn word_at(text: &str, line0: usize, ch0: usize) -> Option<String> {
    let line = crate::lexer::source_lines(text).nth(line0)?.1;
    let chars: Vec<char> = line.chars().collect();
    let is_word = |c: char| c.is_alphanumeric() || c == '_' || c == ':';
    let mut units = 0;
    let mut i = 0;
    while i < chars.len() && units < ch0 {
        units += chars[i].len_utf16();
        i += 1;
    }
    if units != ch0 { return None; }
    if i >= chars.len() {
        i = chars.len().checked_sub(1)?;
    }
    if !is_word(chars[i]) {
        i = i.checked_sub(1)?;
    }
    if !is_word(chars[i]) {
        return None;
    }
    let mut a = i;
    while a > 0 && is_word(chars[a - 1]) {
        a -= 1;
    }
    let mut b = i;
    while b + 1 < chars.len() && is_word(chars[b + 1]) {
        b += 1;
    }
    let word: String = chars[a..=b].iter().collect();
    let word = word.trim_matches(':').to_string();
    if word.is_empty() {
        None
    } else {
        Some(word)
    }
}

/// Editors do not all escape a path as they should. Its text still leads to the file.
fn path_from_uri(uri: &str) -> String {
    workspace::file_path(uri).and_then(|p| p.into_os_string().into_string().ok()).unwrap_or_else(|| {
        let (path, _) = workspace::unescape(uri.strip_prefix("file://").unwrap_or(uri));
        String::from_utf8_lossy(&path).into_owned()
    })
}
