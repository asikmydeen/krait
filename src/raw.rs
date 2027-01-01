//! Code of another language in a program: `extern python fn f() { ... }`. Where that ends is
//! up to the language, since a brace in one of its texts or comments closes nothing.

use crate::ast::Lang;

/// Whether a function cannot have this name in `lang`, which a program of Saanru can give it.
pub fn is_reserved(lang: Lang, name: &str) -> bool {
    let words = match lang {
        Lang::Python => "False None True and as assert async await break class continue def del elif except finally for from global import in is lambda nonlocal not or pass raise return try while with yield",
        Lang::Js => "arguments await break case catch class const continue debugger default delete do else enum eval export extends finally for function if implements import in instanceof interface let new null package private protected public return static super switch this throw try typeof var void while with yield require exports saanru",
        Lang::Rust => "as async await become box break const continue crate do dyn else enum extern false final fn for if impl in let loop macro match mod move mut override priv pub ref return self Self static struct super trait true try type typeof unsafe unsized use virtual where while yield",
    };
    words.split(' ').any(|w| w == name)
}

/// How many characters of `code` come before the `}` that closes it, if there is one.
pub fn length(lang: Lang, code: &[char]) -> Option<usize> {
    let mut at = 0;
    let mut depth = 0;
    // The last character that is no space, which tells a regular expression from a `/`.
    let mut last = ' ';
    while at < code.len() {
        let rest = &code[at..];
        let skipped = match lang {
            Lang::Python => python(rest),
            Lang::Js => js(rest, last, &code[..at]),
            Lang::Rust => rust(rest),
        };
        if skipped > 0 {
            at += skipped;
            last = '"';
            continue;
        }
        match rest[0] {
            '{' => depth += 1,
            '}' if depth == 0 => return Some(at),
            '}' => depth -= 1,
            _ => {}
        }
        if !rest[0].is_whitespace() {
            last = rest[0];
        }
        at += 1;
    }
    None
}

fn starts(code: &[char], with: &str) -> bool {
    with.chars().enumerate().all(|(i, c)| code.get(i) == Some(&c))
}

/// The length of what goes on to the first `end`, and past it, or to the end of the code.
/// A backslash takes the next character with it when `escapes`.
fn through(code: &[char], from: usize, end: &str, escapes: bool) -> usize {
    let mut at = from;
    while at < code.len() {
        if escapes && code[at] == '\\' {
            at += 2;
        } else if starts(&code[at..], end) {
            return at + end.chars().count();
        } else {
            at += 1;
        }
    }
    code.len()
}

/// The length of the text or comment that `code` starts with, or 0.
fn python(code: &[char]) -> usize {
    match code[0] {
        '#' => line(code),
        q @ ('"' | '\'') => {
            let three = q.to_string().repeat(3);
            if starts(code, &three) { through(code, 3, &three, true) } else { through(code, 1, &q.to_string(), true) }
        }
        _ => 0,
    }
}

fn line(code: &[char]) -> usize {
    code.iter().position(|c| matches!(c, '\n' | '\r')).unwrap_or(code.len())
}

fn js(code: &[char], last: char, before: &[char]) -> usize {
    match (code[0], code.get(1)) {
        ('/', Some('/')) => line(code),
        ('/', Some('*')) => through(code, 2, "*/", false),
        ('/', _) if starts_regex(last, before) => regex(code),
        (q @ ('"' | '\''), _) => through(code, 1, &q.to_string(), true),
        ('`', _) => template(code),
        _ => 0,
    }
}

/// A `/` divides what comes before it, unless there is nothing that can be divided.
fn starts_regex(last: char, before: &[char]) -> bool {
    if last.is_alphanumeric() || matches!(last, '_' | '$') {
        let end = before.iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1);
        let from = before[..end].iter().rposition(|c| !c.is_alphanumeric() && !matches!(c, '_' | '$')).map_or(0, |i| i + 1);
        let word: String = before[from..end].iter().collect();
        return matches!(word.as_str(), "return" | "typeof" | "case" | "in" | "of" | "do" | "else" | "void" | "delete" | "throw" | "new" | "await" | "yield" | "instanceof");
    }
    !matches!(last, ')' | ']' | '}' | '"')
}

fn regex(code: &[char]) -> usize {
    let mut in_class = false;
    let mut at = 1;
    while at < code.len() && !matches!(code[at], '\r' | '\n') {
        match code[at] {
            '\\' => at += 1,
            '[' => in_class = true,
            ']' => in_class = false,
            '/' if !in_class => return at + 1,
            _ => {}
        }
        at += 1;
    }
    // It was no regular expression after all.
    1
}

/// `text ${code} text`, where the code can have templates too.
fn template(code: &[char]) -> usize {
    let mut at = 1;
    while at < code.len() {
        if code[at] == '\\' {
            at += 2;
        } else if code[at] == '`' {
            return at + 1;
        } else if starts(&code[at..], "${") {
            at += 2 + length(Lang::Js, &code[at + 2..]).map_or(code.len(), |n| n + 1);
        } else {
            at += 1;
        }
    }
    code.len()
}

fn rust(code: &[char]) -> usize {
    match (code[0], code.get(1), code.get(2)) {
        ('/', Some('/'), _) => line(code),
        ('/', Some('*'), _) => {
            let (mut at, mut depth) = (2, 1);
            while at < code.len() && depth > 0 {
                let step = if starts(&code[at..], "*/") { -1 } else if starts(&code[at..], "/*") { 1 } else { 0 };
                depth += step;
                at += if step == 0 { 1 } else { 2 };
            }
            at
        }
        ('r', Some('"' | '#'), _) => {
            let hashes = code[1..].iter().take_while(|c| **c == '#').count();
            // `r#name` is a name.
            if code.get(1 + hashes) != Some(&'"') { 0 } else { through(code, 2 + hashes, &format!("\"{}", "#".repeat(hashes)), false) }
        }
        ('"', ..) => through(code, 1, "\"", true),
        ('\'', Some('\\'), _) => through(code, 1, "'", true),
        // `'a` without another quote is a lifetime.
        ('\'', Some(_), Some('\'')) => 3,
        _ => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rest(lang: Lang, code: &str) -> String {
        let chars: Vec<char> = code.chars().collect();
        length(lang, &chars).map_or("no end".to_string(), |n| chars[n..].iter().collect())
    }

    #[test]
    fn braces_that_close_nothing() {
        for (lang, code) in [
            (Lang::Python, "x = {'}': \"}\"} # }\n s = '''}''' + \"\\\"}\" + f\"{a['b']}\" }<"),
            (Lang::Python, " return {} }<"),
            (Lang::Js, "return a / {b: 1} / 2 }<"),
            (Lang::Js, "if (/}[/}]\\/}/.test(x)) { return /}/ } // }\n /* } */ '}' }<"),
            (Lang::Js, "`}${ f({a: `}`}) }}` + x[0] / 2 }<"),
            (Lang::Rust, "let a = '}'; let b = '\\''; fn f<'a>(x: &'a str) {} r#\"}\"}\"# /* } /* } */ } */ }<"),
            (Lang::Rust, "let r#fn = \"\\\"}\"; b'}'; }<"),
        ] {
            assert_eq!(rest(lang, code), "}<", "{}", code);
        }
        assert_eq!(rest(Lang::Python, "x = '}'"), "no end");
    }
}
