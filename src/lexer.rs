//! Lexer for Krait.

use crate::ast::Span;

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Ident(String),
    /// Up to `u64::MAX`.
    Int(i128),
    Float(f64),
    Str(String),
    /// `/// ...` - documentation for the next item.
    Doc(String),
    /// `//! ...` - documentation for the module.
    InnerDoc(String),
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
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Ident(s) => format!("identifier `{}`", s),
            Tok::Int(n) => format!("integer `{}`", n),
            Tok::Float(x) => format!("float `{}`", x),
            Tok::Str(_) => "string literal".to_string(),
            Tok::Doc(_) => "doc comment".to_string(),
            Tok::InnerDoc(_) => "inner doc comment".to_string(),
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
            Tok::Ident(_) | Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Doc(_) | Tok::InnerDoc(_)
            | Tok::Eof => "",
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

pub fn lex(src: &str) -> Result<Vec<Token>, Vec<LexError>> {
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0usize;
    let mut line = 1usize;
    let mut col = 1usize;
    let mut out = Vec::new();
    let mut errors = Vec::new();

    macro_rules! bump {
        () => {{
            if chars[i] == '\n' {
                line += 1;
                col = 1;
            } else {
                col += 1;
            }
            i += 1;
        }};
    }

    while i < chars.len() {
        let c = chars[i];
        let start = Span::new(line, col);

        if c == '\n' || c == ' ' || c == '\t' || c == '\r' {
            bump!();
            continue;
        }

        if c == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            // `///` documents the next item, `//!` the module, `////` and `//`
            // are ordinary comments.
            let is_doc = i + 2 < chars.len() && chars[i + 2] == '/' && !(i + 3 < chars.len() && chars[i + 3] == '/');
            let is_inner = i + 2 < chars.len() && chars[i + 2] == '!';
            if is_doc || is_inner {
                let kind_len = 3;
                let start_text = i + kind_len;
                let mut end = start_text;
                while end < chars.len() && chars[end] != '\n' {
                    end += 1;
                }
                let text: String = chars[start_text..end].iter().collect();
                let text = text.strip_prefix(' ').unwrap_or(&text).trim_end().to_string();
                let tok = if is_doc { Tok::Doc(text) } else { Tok::InnerDoc(text) };
                out.push(Token { tok, span: start });
                while i < chars.len() && chars[i] != '\n' {
                    bump!();
                }
                continue;
            }
            while i < chars.len() && chars[i] != '\n' {
                bump!();
            }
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
                    let decoded = match esc {
                        'n' => '\n',
                        't' => '\t',
                        'r' => '\r',
                        '0' => '\0',
                        '\\' => '\\',
                        '"' => '"',
                        other => {
                            errors.push(LexError {
                                span: Span::new(line, col),
                                msg: format!("unknown escape sequence `\\{}`", other),
                            });
                            other
                        }
                    };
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
                    other => {
                        // `'a'` and `'\n'` are one mistake each, not one for each quote.
                        let quoted = match (other, chars.get(i + 1), chars.get(i + 2), chars.get(i + 3)) {
                            ('\'', Some('\\'), Some(c), Some('\'')) => Some((format!("\\{}", c), "nrt0".find(*c).map_or(*c, |at| b"\n\r\t\0"[at] as char), 4)),
                            ('\'', Some(c), Some('\''), _) => Some((c.to_string(), *c, 3)),
                            _ => None,
                        };
                        let hint = match (&quoted, other) {
                            (Some((text, c, _)), _) if c.is_ascii() => format!("; write `\"{}\"` for a text, or `{}` for a byte", text, *c as u32),
                            (Some((text, ..)), _) => format!("; write `\"{}\"`", text),
                            (None, '\'') => "; leave out lifetimes".to_string(),
                            (None, '#') => "; leave out attributes such as `#[derive(Clone)]`".to_string(),
                            _ => String::new(),
                        };
                        errors.push(LexError {
                            span: start,
                            msg: format!("unexpected character `{}`{}", other, hint),
                        });
                        for _ in 0..quoted.map_or(1, |(.., length)| length) {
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
