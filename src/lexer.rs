//! Lexer for Saanru.

use crate::ast::{Lang, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    /// Up to `u64::MAX`.
    Int(i128),
    /// `b'a'`
    Byte(u8),
    Float(f64),
    Str(String),
    /// `f"n: {`, with the text in front of the first value. The tokens of the value follow.
    Text(String),
    /// `:>5} of {`: what stands behind the `:`, and the text up to the next value or the end.
    TextNext(String, String),
    /// The end of an `f"..."`, with all of its source.
    TextEnd(String),
    /// `/// ...` - documentation for the next item.
    Doc(String),
    /// `//! ...` - documentation for the module.
    InnerDoc(String),
    /// The code of another language after `extern python fn f()`, without its braces.
    Raw(String),
    // keywords
    Fn,
    Let,
    Mut,
    Return,
    If,
    Else,
    While,
    Struct,
    Const,
    In,
    Enum,
    Match,
    Impl,
    Trait,
    Extern,
    For,
    Mod,
    Use,
    As,
    ColonColon,
    Requires,
    Ensures,
    True,
    False,
    Break,
    Continue,
    // punctuation
    LParen,
    RParen,
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Comma,
    Semi,
    Colon,
    Arrow,
    FatArrow,
    Plus,
    Minus,
    Star,
    Slash,
    Percent,
    Question,
    Eq,
    EqEq,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    PercentEq,
    Bang,
    BangEq,
    Lt,
    LtEq,
    Gt,
    GtEq,
    Amp,
    Pipe,
    AmpAmp,
    PipePipe,
    Caret,
    CaretEq,
    PipeEq,
    AmpEq,
    Dot,
    DotDot,
    DotDotEq,
    At,
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("identifier `{}`", s),
            Tok::Int(n) => format!("integer `{}`", n),
            Tok::Byte(n) => format!("byte `{}`", crate::ast::byte_text(*n)),
            Tok::Float(x) => format!("float `{}`", x),
            Tok::Str(_) => "string literal".to_string(),
            Tok::Text(_) => "a text with values".to_string(),
            Tok::TextNext(..) => "the end of a value in an `f\"...\"`".to_string(),
            Tok::TextEnd(_) => "the end of an `f\"...\"`".to_string(),
            Tok::Doc(_) => "doc comment".to_string(),
            Tok::InnerDoc(_) => "inner doc comment".to_string(),
            Tok::Raw(_) => "code of another language".to_string(),
            Tok::Eof => "end of file".to_string(),
            other => format!("`{}`", other.text()),
        }
    }

    pub fn text(&self) -> &'static str {
        match self {
            Tok::Fn => "fn",
            Tok::Let => "let",
            Tok::Mut => "mut",
            Tok::Return => "return",
            Tok::If => "if",
            Tok::Else => "else",
            Tok::While => "while",
            Tok::Struct => "struct",
            Tok::Const => "const",
            Tok::For => "for",
            Tok::In => "in",
            Tok::DotDot => "..",
            Tok::DotDotEq => "..=",
            Tok::Enum => "enum",
            Tok::Match => "match",
            Tok::Impl => "impl",
            Tok::Trait => "trait",
            Tok::Extern => "extern",
            Tok::Mod => "mod",
            Tok::Use => "use",
            Tok::ColonColon => "::",
            Tok::As => "as",
            Tok::Requires => "requires",
            Tok::Ensures => "ensures",
            Tok::True => "true",
            Tok::False => "false",
            Tok::Break => "break",
            Tok::Continue => "continue",
            Tok::LParen => "(",
            Tok::RParen => ")",
            Tok::LBrace => "{",
            Tok::RBrace => "}",
            Tok::LBracket => "[",
            Tok::RBracket => "]",
            Tok::Comma => ",",
            Tok::Semi => ";",
            Tok::Colon => ":",
            Tok::Arrow => "->",
            Tok::FatArrow => "=>",
            Tok::Plus => "+",
            Tok::Minus => "-",
            Tok::Star => "*",
            Tok::Slash => "/",
            Tok::Percent => "%",
            Tok::Question => "?",
            Tok::Eq => "=",
            Tok::EqEq => "==",
            Tok::PlusEq => "+=",
            Tok::MinusEq => "-=",
            Tok::StarEq => "*=",
            Tok::SlashEq => "/=",
            Tok::PercentEq => "%=",
            Tok::Bang => "!",
            Tok::BangEq => "!=",
            Tok::Lt => "<",
            Tok::LtEq => "<=",
            Tok::Gt => ">",
            Tok::GtEq => ">=",
            Tok::AmpAmp => "&&",
            Tok::Amp => "&",
            Tok::Pipe => "|",
            Tok::PipePipe => "||",
            Tok::Caret => "^",
            Tok::CaretEq => "^=",
            Tok::PipeEq => "|=",
            Tok::AmpEq => "&=",
            Tok::Dot => ".",
            Tok::At => "@",
            Tok::Ident(_) | Tok::Int(_) | Tok::Byte(_) | Tok::Float(_) | Tok::Str(_) | Tok::Text(_) | Tok::TextNext(..) | Tok::TextEnd(_) | Tok::Doc(_) | Tok::InnerDoc(_)
            | Tok::Raw(_) | Tok::Eof => "",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

pub struct LexError {
    pub span: Span,
    pub msg: String,
}

/// The character that `rest` starts with, in quotes as in `'a'` or `'\n'`, and how many
/// characters that takes.
fn quoted(rest: &[char]) -> Option<(char, usize)> {
    match rest {
        ['\'', '\\', c, '\'', ..] => Some((b"\n\r\t\0\\'\""["nrt0\\'\"".find(*c)?] as char, 4)),
        ['\'', c, '\'', ..] if !matches!(c, '\\' | '\'') => Some((*c, 3)),
        _ => None,
    }
}

/// The text of `r"..."` or `r#"..."#` at the start of `rest`, in which `\` means nothing, and
/// how many characters all of it takes.
pub fn raw_text(rest: &[char]) -> Option<(String, usize)> {
    let hashes = rest.strip_prefix(&['r'])?.iter().take_while(|c| **c == '#').count();
    let from = hashes + 2;
    if rest.get(from - 1) != Some(&'"') {
        return None;
    }
    let ends = |i: &usize| rest[*i] == '"' && rest[i + 1..].iter().take_while(|c| **c == '#').count() >= hashes;
    let end = (from..rest.len()).find(ends)?;
    Some((rest[from..end].iter().collect(), end + 1 + hashes))
}

/// The same for a byte, as in `b'a'`.
pub fn byte_literal(rest: &[char]) -> Option<(char, usize)> {
    quoted(rest.strip_prefix(&['b'])?).map(|(c, length)| (c, length + 1))
}

/// Whether `f"` starts at `rest`.
fn starts_text(rest: &[char]) -> bool {
    rest.starts_with(&['f', '"'])
}

/// How many characters the value has that `rest` starts with, up to the `:` or `}` behind it. It
/// can have texts in it, but no end of a line, so that a forgotten `}` does not take the rest of
/// the file.
fn value_length(rest: &[char]) -> Option<usize> {
    let (mut i, mut open) = (0, 0);
    while i < rest.len() {
        let in_word = i > 0 && (rest[i - 1].is_ascii_alphanumeric() || rest[i - 1] == '_');
        let from = &rest[i..];
        if let Some((_, length)) = raw_text(from).filter(|_| !in_word) {
            i += length;
            continue;
        }
        if let Some((_, length)) = byte_literal(from).filter(|_| !in_word) {
            i += length;
            continue;
        }
        match from {
            ['\n' | '\r', ..] | ['/', '/', ..] => return None,
            ['f', '"', ..] if !in_word => {
                i += 2;
                while *rest.get(i).filter(|c| !matches!(c, '\n' | '\r'))? != '"' {
                    match &rest[i..] {
                        ['{', '{', ..] | ['\\', _, ..] => i += 2,
                        ['{', ..] => {
                            i += 1 + value_length(&rest[i + 1..])?;
                            i += rest[i..].iter().position(|c| *c == '}')? + 1;
                        }
                        _ => i += 1,
                    }
                }
            }
            ['"', ..] => {
                i += 1;
                while *rest.get(i).filter(|c| !matches!(c, '\n' | '\r'))? != '"' {
                    i += 1 + usize::from(rest[i] == '\\');
                }
            }
            [':', ':', ..] => i += 1,
            ['}' | ':', ..] if open == 0 => return Some(i),
            ['(' | '[' | '{', ..] => open += 1,
            [')' | ']' | '}', ..] => open -= usize::from(open > 0),
            _ => {}
        }
        i += 1;
    }
    None
}

/// The character that `\` and `c` stand for in a text.
fn escaped(c: char) -> Option<char> {
    Some(match c {
        'n' => '\n',
        't' => '\t',
        'r' => '\r',
        '0' => '\0',
        '\\' | '"' => c,
        _ => return None,
    })
}

/// The lifetime of what never goes away.
pub const STATIC: &str = "'static";

/// Source lines with their starting byte offsets, including the empty line after a final break.
pub fn source_lines(src: &str) -> impl Iterator<Item = (usize, &str)> {
    let mut rest = Some(src);
    std::iter::from_fn(move || {
        let line = rest.take()?;
        let start = src.len() - line.len();
        let end = line.find(['\r', '\n']).unwrap_or(line.len());
        if end < line.len() {
            let skip = if line[end..].starts_with("\r\n") { 2 } else { 1 };
            rest = Some(&line[end + skip..]);
        }
        Some((start, &line[..end]))
    })
}

/// A CRLF counts once, including inside a literal whose original characters must be kept.
pub fn advance(c: char, previous_cr: bool, line: &mut usize, col: &mut usize) {
    match c {
        '\n' if previous_cr => {}
        '\r' | '\n' => { *line += 1; *col = 1; }
        _ => *col += 1,
    }
}

pub fn lex(src: &str) -> Result<Vec<Token>, Vec<LexError>> {
    lex_with_comments(src, |_, _| {})
}

/// Formatting needs ordinary and documentation comments at their original positions.
pub fn lex_with_comments(src: &str, mut comment: impl FnMut(usize, &[char])) -> Result<Vec<Token>, Vec<LexError>> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut out: Vec<Token> = Vec::new();
    let mut errors = Vec::new();
    // After `extern python`: the language whose code the next `{` starts, and how many
    // brackets are open, those of clauses such as `requires { }` too.
    let mut raw: Option<(Lang, usize)> = None;
    // The `f"..."` that are open: where each starts, and where its value ends.
    let mut texts: Vec<(usize, usize)> = Vec::new();

    macro_rules! bump {
        () => {{
            advance(chars[i], i > 0 && chars[i - 1] == '\r', &mut line, &mut col);
            i += 1;
        }};
    }

    while i < chars.len() {
        let c = chars[i];
        let start = Span::new(line, col);

        let ends = texts.last().is_some_and(|(_, end)| *end == i);
        if ends || starts_text(&chars[i..]) {
            let mut layout = String::new();
            if ends {
                if c == ':' {
                    bump!();
                    // With `{w}` in it, to say what is wrong with that.
                    let mut open = 0;
                    while i < chars.len() && !matches!(chars[i], '"' | '\n' | '\r') && (chars[i] != '}' || open > 0) {
                        open = open + i32::from(chars[i] == '{') - i32::from(chars[i] == '}');
                        layout.push(chars[i]);
                        bump!();
                    }
                }
                if chars.get(i) != Some(&'}') {
                    errors.push(LexError { span: start, msg: "expected `}` after what stands behind the `:`, as in `{x:>8.2}`".to_string() });
                    texts.pop();
                    continue;
                }
                bump!();
            } else {
                texts.push((i, 0));
                bump!();
                bump!();
            }
            let (mut text, mut closed, mut value) = (String::new(), false, None);
            while i < chars.len() && !closed && value.is_none() {
                let at = Span::new(line, col);
                match (chars[i], chars.get(i + 1)) {
                    ('"', _) => closed = true,
                    ('\\', Some(c)) => {
                        text.push(escaped(*c).unwrap_or_else(|| {
                            errors.push(LexError { span: Span::new(line, col + 1), msg: format!("unknown escape sequence `\\{0}`; write `\\\\{0}`", c) });
                            *c
                        }));
                        bump!();
                    }
                    ('{', Some('{')) | ('}', Some('}')) => {
                        text.push(chars[i]);
                        bump!();
                    }
                    ('{', _) => value = Some(value_length(&chars[i + 1..]).map(|length| i + 1 + length)),
                    ('}', _) => errors.push(LexError { span: at, msg: "unexpected `}` in this text; write `}}` for a brace".to_string() }),
                    (c, _) => text.push(c),
                }
                if value == Some(None) {
                    let msg = "there is no `}` behind this value; write `{{` for a brace, and all of the value on this line";
                    errors.push(LexError { span: at, msg: msg.to_string() });
                }
                bump!();
            }
            let from = texts.last().map_or(i, |(from, _)| *from);
            out.push(Token { tok: if ends { Tok::TextNext(layout, text) } else { Tok::Text(text) }, span: start });
            match value {
                Some(Some(end)) => {
                    texts.pop();
                    texts.push((from, end));
                }
                Some(None) => {
                    // What comes after it on this line would only be more errors.
                    texts.pop();
                    while i < chars.len() && chars[i] != '\n' {
                        bump!();
                    }
                }
                None => {
                    if !closed {
                        errors.push(LexError { span: start, msg: "unterminated string literal".to_string() });
                    }
                    texts.pop();
                    out.push(Token { tok: Tok::TextEnd(chars[from..i].iter().collect()), span: Span::new(line, col.saturating_sub(1)) });
                }
            }
            continue;
        }

        if c == '\n' || c == ' ' || c == '\t' || c == '\r' {
            bump!();
            continue;
        }

        if let Some((lang, open)) = raw {
            let clause = matches!(out.last().map(|t| &t.tok), Some(Tok::Requires | Tok::Ensures))
                || matches!(out.last().map(|t| &t.tok), Some(Tok::Ident(n)) if n == "where" || n == "borrows");
            match c {
                '{' if open == 0 && !clause => {
                    raw = None;
                    let Some(length) = crate::raw::length(lang, &chars[i + 1..]) else {
                        errors.push(LexError { span: start, msg: format!("this code of {} has no `}}` that closes it", lang.name()) });
                        break;
                    };
                    out.push(Token { tok: Tok::Raw(chars[i + 1..i + 1 + length].iter().collect()), span: start });
                    for _ in 0..length + 2 {
                        bump!();
                    }
                    continue;
                }
                '{' | '(' | '[' => raw = Some((lang, open + 1)),
                '}' | ')' | ']' => raw = Some((lang, open.saturating_sub(1))),
                ';' if open == 0 => raw = None,
                _ => {}
            }
        }

        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            // `///` documents the next item, `//!` the module, `////` and `//`
            // are ordinary comments.
            let is_doc = i + 2 < chars.len() && chars[i + 2] == '/' && !(i + 3 < chars.len() && chars[i + 3] == '/');
            let is_inner = i + 2 < chars.len() && chars[i + 2] == '!';
            let from = i;
            while i < chars.len() && !matches!(chars[i], '\r' | '\n') {
                bump!();
            }
            comment(start.line, &chars[from..i]);
            if is_doc || is_inner {
                let text: String = chars[from + 3..i].iter().collect();
                let text = text.strip_prefix(' ').unwrap_or(&text).trim_end().to_string();
                let tok = if is_doc { Tok::Doc(text) } else { Tok::InnerDoc(text) };
                out.push(Token { tok, span: start });
            }
            continue;
        }

        if let Some((text, length)) = raw_text(&chars[i..]) {
            out.push(Token { tok: Tok::Str(text), span: start });
            for _ in 0..length {
                bump!();
            }
            continue;
        }

        if let Some((byte, length)) = byte_literal(&chars[i..]) {
            if !byte.is_ascii() {
                let msg = format!("`b'{0}'` is no byte literal, as `{0}` has {1} bytes; write `\"{0}\"` for a text", byte, byte.len_utf8());
                errors.push(LexError { span: start, msg });
            }
            out.push(Token { tok: Tok::Byte(byte as u8), span: start });
            for _ in 0..length {
                bump!();
            }
            continue;
        }

        // The path behind `extern rust type` can have it. The parser refuses it elsewhere.
        let word = |c: Option<&char>| c.is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '\''));
        if c == '\'' && chars[i..].iter().copied().take(STATIC.len()).eq(STATIC.chars()) && !word(chars.get(i + STATIC.len())) {
            for _ in 0..STATIC.len() {
                bump!();
            }
            out.push(Token { tok: Tok::Ident(STATIC.to_string()), span: start });
            continue;
        }

        if c.is_ascii_alphabetic() || c == '_' {
            let mut s = String::new();
            while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                s.push(chars[i]);
                bump!();
            }
            let tok = match s.as_str() {
                "fn" => Tok::Fn,
                "let" => Tok::Let,
                "mut" => Tok::Mut,
                "return" => Tok::Return,
                "if" => Tok::If,
                "else" => Tok::Else,
                "while" => Tok::While,
                "struct" => Tok::Struct,
                "const" => Tok::Const,
                "for" => Tok::For,
                "in" => Tok::In,
                "enum" => Tok::Enum,
                "match" => Tok::Match,
                "impl" => Tok::Impl,
                "trait" => Tok::Trait,
                "extern" => Tok::Extern,
                "mod" => Tok::Mod,
                "use" => Tok::Use,
                "as" => Tok::As,
                "requires" => Tok::Requires,
                "ensures" => Tok::Ensures,
                "true" => Tok::True,
                "false" => Tok::False,
                "break" => Tok::Break,
                "continue" => Tok::Continue,
                _ => Tok::Ident(s),
            };
            if let (Some(Token { tok: Tok::Extern, .. }), Tok::Ident(word)) = (out.last(), &tok) {
                raw = Lang::of_word(word).map(|lang| (lang, 0));
            } else if matches!(tok, Tok::Struct | Tok::Enum) {
                // `extern rust struct P = geo::Point { ... }` has fields of Saanru.
                raw = None;
            }
            out.push(Token { tok, span: start });
            continue;
        }

        if c.is_ascii_digit() {
            let mut s = String::new();
            let mut is_float = false;
            // 0xFF, 0b1010, 0o17
            let radix = match (c, chars.get(i + 1)) {
                ('0', Some('x')) => 16,
                ('0', Some('b')) => 2,
                ('0', Some('o')) => 8,
                _ => 10,
            };
            if radix != 10 {
                bump!();
                bump!();
                while i < chars.len() && (chars[i].is_ascii_alphanumeric() || chars[i] == '_') {
                    if chars[i] != '_' {
                        s.push(chars[i]);
                    }
                    bump!();
                }
                let n = u64::from_str_radix(&s, radix).map(i128::from).unwrap_or_else(|_| {
                    errors.push(LexError {
                        span: start,
                        msg: format!("invalid integer literal: `{}` is not a base-{} number that fits in 64 bits", s, radix),
                    });
                    0
                });
                out.push(Token { tok: Tok::Int(n), span: start });
                continue;
            }
            // `_` may separate digits: 1_000_000.
            macro_rules! digits {
                () => {
                    while i < chars.len()
                        && (chars[i].is_ascii_digit()
                            || (chars[i] == '_' && chars.get(i + 1).is_some_and(|c| c.is_ascii_digit())))
                    {
                        if chars[i] != '_' {
                            s.push(chars[i]);
                        }
                        bump!();
                    }
                };
            }
            digits!();
            if i + 1 < chars.len() && chars[i] == '.' && chars[i + 1].is_ascii_digit() {
                is_float = true;
                s.push('.');
                bump!();
                digits!();
            }
            // Exponent: 1e9, 2.5e-3.
            if i < chars.len() && (chars[i] == 'e' || chars[i] == 'E') {
                let sign = matches!(chars.get(i + 1), Some('+' | '-')) as usize;
                if chars.get(i + 1 + sign).is_some_and(|c| c.is_ascii_digit()) {
                    is_float = true;
                    for _ in 0..=sign {
                        s.push(chars[i]);
                        bump!();
                    }
                    digits!();
                }
            }
            let tok = if is_float {
                match s.parse::<f64>() {
                    Ok(v) => Tok::Float(v),
                    Err(_) => {
                        errors.push(LexError { span: start, msg: format!("invalid float literal `{}`", s) });
                        Tok::Float(0.0)
                    }
                }
            } else {
                match s.parse::<u64>() {
                    Ok(v) => Tok::Int(v.into()),
                    Err(_) => {
                        errors.push(LexError {
                            span: start,
                            msg: format!("integer literal `{}` does not fit in 64 bits", s),
                        });
                        Tok::Int(0)
                    }
                }
            };
            out.push(Token { tok, span: start });
            continue;
        }

        if c == '"' {
            bump!();
            let mut s = String::new();
            let mut closed = false;
            while i < chars.len() {
                let ch = chars[i];
                if ch == '"' {
                    bump!();
                    closed = true;
                    break;
                }
                if ch == '\\' {
                    bump!();
                    if i >= chars.len() {
                        break;
                    }
                    let esc = chars[i];
                    let decoded = escaped(esc).unwrap_or_else(|| {
                        errors.push(LexError {
                            span: Span::new(line, col),
                            msg: format!("unknown escape sequence `\\{0}`; write `\\\\{0}`, or `r\"...\"` for a text without escapes", esc),
                        });
                        esc
                    });
                    s.push(decoded);
                    bump!();
                    continue;
                }
                s.push(ch);
                bump!();
            }
            if !closed {
                errors.push(LexError { span: start, msg: "unterminated string literal".to_string() });
            }
            out.push(Token { tok: Tok::Str(s), span: start });
            continue;
        }

        let two = if i + 1 < chars.len() {
            Some((c, chars[i + 1]))
        } else {
            None
        };

        let tok = match two {
            Some(('=', '>')) => {
                bump!();
                bump!();
                Tok::FatArrow
            }
            Some(('-', '>')) => {
                bump!();
                bump!();
                Tok::Arrow
            }
            Some(('=', '=')) => {
                bump!();
                bump!();
                Tok::EqEq
            }
            Some(('+', '=')) => {
                bump!();
                bump!();
                Tok::PlusEq
            }
            Some(('-', '=')) => {
                bump!();
                bump!();
                Tok::MinusEq
            }
            Some(('*', '=')) => {
                bump!();
                bump!();
                Tok::StarEq
            }
            Some(('/', '=')) => {
                bump!();
                bump!();
                Tok::SlashEq
            }
            Some(('%', '=')) => {
                bump!();
                bump!();
                Tok::PercentEq
            }
            Some(('^', '=')) => {
                bump!();
                bump!();
                Tok::CaretEq
            }
            Some(('|', '=')) => {
                bump!();
                bump!();
                Tok::PipeEq
            }
            Some(('&', '=')) => {
                bump!();
                bump!();
                Tok::AmpEq
            }
            Some(('!', '=')) => {
                bump!();
                bump!();
                Tok::BangEq
            }
            Some(('<', '=')) => {
                bump!();
                bump!();
                Tok::LtEq
            }
            Some(('>', '=')) => {
                bump!();
                bump!();
                Tok::GtEq
            }
            Some(('&', '&')) => {
                bump!();
                bump!();
                Tok::AmpAmp
            }
            Some(('|', '|')) => {
                bump!();
                bump!();
                Tok::PipePipe
            }
            Some((':', ':')) => {
                bump!();
                bump!();
                Tok::ColonColon
            }
            Some(('.', '.')) => {
                // `..=` is an inclusive range, `..` a plain one.
                if i + 2 < chars.len() && chars[i + 2] == '=' {
                    bump!();
                    bump!();
                    bump!();
                    Tok::DotDotEq
                } else {
                    bump!();
                    bump!();
                    Tok::DotDot
                }
            }
            _ => {
                let one = match c {
                    '(' => Tok::LParen,
                    ')' => Tok::RParen,
                    '{' => Tok::LBrace,
                    '}' => Tok::RBrace,
                    '[' => Tok::LBracket,
                    ']' => Tok::RBracket,
                    ',' => Tok::Comma,
                    ';' => Tok::Semi,
                    ':' => Tok::Colon,
                    '+' => Tok::Plus,
                    '-' => Tok::Minus,
                    '*' => Tok::Star,
                    '/' => Tok::Slash,
                    '%' => Tok::Percent,
                    '?' => Tok::Question,
                    '&' => Tok::Amp,
                    '|' => Tok::Pipe,
                    '^' => Tok::Caret,
                    '=' => Tok::Eq,
                    '!' => Tok::Bang,
                    '<' => Tok::Lt,
                    '>' => Tok::Gt,
                    '.' => Tok::Dot,
                    '@' => Tok::At,
                    other => {
                        // `'a'` and `'\n'` are one mistake each, not one for each quote.
                        let quoted = quoted(&chars[i..]);
                        let hint = match (quoted, other) {
                            (Some((c, length)), _) => {
                                let source: String = chars[i + 1..i + length - 1].iter().collect();
                                let text = if c == '"' { "\\\"" } else { source.as_str() };
                                let byte = if c.is_ascii() { format!(" for a text, or `b'{}'` for a byte", source) } else { String::new() };
                                format!("; write `\"{}\"`{}", text, byte)
                            }
                            (None, '\'') => "; leave out lifetimes".to_string(),
                            (None, '#') => "; leave out attributes such as `#[derive(Clone)]`".to_string(),
                            _ => String::new(),
                        };
                        errors.push(LexError {
                            span: start,
                            msg: format!("unexpected character `{}`{}", other, hint),
                        });
                        for _ in 0..quoted.map_or(1, |(_, length)| length) {
                            bump!();
                        }
                        continue;
                    }
                };
                bump!();
                one
            }
        };
        out.push(Token { tok, span: start });
    }

    out.push(Token { tok: Tok::Eof, span: Span::new(line, col) });

    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}
