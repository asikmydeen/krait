//! `krait bind`: emit `extern fn` declarations from a C header.
//!
//! This is deliberately conservative: only plain C function declarations whose
//! return type and parameters map exactly to Krait's FFI types are emitted.
//! Anything with a struct, array, function pointer, varargs or unknown type is
//! skipped and counted, so the output is always safe to check with `krait check`.

use std::collections::HashSet;

pub struct BindResult {
    pub text: String,
    pub emitted: usize,
    pub skipped: usize,
}

/// Maps a C type spelling to a Krait FFI type.
fn map_type(c: &str) -> Option<&'static str> {
    let mut t = c.to_string();
    for noise in ["const", "volatile", "restrict", "__restrict__", "__restrict", "register", "extern"] {
        t = t.replace(noise, " ");
    }
    let t: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
    // Normalise pointer spacing.
    let ptr = t.replace(" *", "*").replace("* ", "*");
    if ptr == "char*" {
        // Without `const` it may be written to, which a `CStr` is not for.
        return Some(if c.contains("const") { "CStr" } else { "Ptr" });
    }
    if ptr == "void*" {
        return Some("Ptr");
    }
    if ptr.contains('*') {
        return None;
    }
    let mapped = match t.as_str() {
        "void" => "Unit",
        "int" => "i32",
        "unsigned int" | "unsigned" => "u32",
        "long" | "long long" | "signed long" | "signed long long" | "int64_t" | "ssize_t" | "intptr_t" | "ptrdiff_t" => "i64",
        "unsigned long" | "unsigned long long" | "uint64_t" | "size_t" | "uintptr_t" => "u64",
        "short" | "int16_t" => "i16",
        "unsigned short" => "u16",
        "char" | "signed char" | "int8_t" => "i8",
        "unsigned char" | "uint8_t" => "u8",
        "int32_t" => "i32",
        "uint32_t" => "u32",
        "double" => "f64",
        "float" => "f32",
        "bool" | "_Bool" => "bool",
        _ => return None,
    };
    Some(mapped)
}

fn strip_comments(src: &str) -> String {
    let mut out = String::with_capacity(src.len());
    let chars: Vec<char> = src.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '*' {
            i += 2;
            while i + 1 < chars.len() && !(chars[i] == '*' && chars[i + 1] == '/') {
                i += 1;
            }
            i += 2;
            out.push(' ');
        } else if chars[i] == '/' && i + 1 < chars.len() && chars[i + 1] == '/' {
            while i < chars.len() && chars[i] != '\n' {
                i += 1;
            }
            out.push(' ');
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    out
}

fn strip_preprocessor(src: &str) -> String {
    let mut out = String::new();
    let mut continuation = false;
    for line in src.lines() {
        let trimmed = line.trim_start();
        if continuation {
            continuation = line.trim_end().ends_with('\\');
            out.push('\n');
            continue;
        }
        if trimmed.starts_with('#') {
            continuation = line.trim_end().ends_with('\\');
            out.push('\n');
            continue;
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

/// Splits on top-level semicolons (outside parentheses and braces).
fn split_declarations(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut paren = 0i32;
    let mut brace = 0i32;
    for ch in src.chars() {
        match ch {
            '(' => paren += 1,
            ')' => paren -= 1,
            '{' => brace += 1,
            '}' => brace -= 1,
            _ => {}
        }
        if ch == ';' && paren == 0 && brace == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    if !cur.trim().is_empty() {
        out.push(cur);
    }
    out
}

fn split_top_level(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut depth = 0i32;
    for ch in s.chars() {
        match ch {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        if ch == sep && depth == 0 {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(ch);
        }
    }
    out.push(cur);
    out
}

/// Parses `RET name(PARAMS)` into (return type, name, params).
fn parse_decl(decl: &str) -> Option<(String, String, Vec<String>)> {
    let decl = decl.trim();
    if decl.is_empty() || decl.starts_with("typedef") || decl.starts_with("struct ") || decl.starts_with("union ")
        || decl.starts_with("enum ") || decl.contains('{') || decl.contains('[') || decl.contains("...")
    {
        return None;
    }
    // Must end with `)` (possibly followed by attributes we ignore).
    let open = decl.find('(')?;
    let close = decl.rfind(')')?;
    if close < open {
        return None;
    }
    let before = decl[..open].trim();
    let params_src = &decl[open + 1..close];
    if before.contains('(') || before.contains('*') && before.trim_end().ends_with('*') {
        return None;
    }
    // The name is the last identifier in `before`.
    let name_start = before
        .char_indices()
        .rev()
        .find(|(_, c)| !(c.is_alphanumeric() || *c == '_'))
        .map(|(i, _)| i + 1)
        .unwrap_or(0);
    let name = before[name_start..].to_string();
    let ret = before[..name_start].trim().to_string();
    if name.is_empty() || ret.is_empty() || !name.chars().next().map(|c| c.is_alphabetic() || c == '_').unwrap_or(false) {
        return None;
    }
    // Reject C keywords used as names and macro-ish spellings.
    const RESERVED: &[&str] = &[
        "if", "while", "for", "switch", "return", "sizeof", "defined", "attribute", "__attribute__", "__asm__", "asm",
    ];
    if RESERVED.contains(&name.as_str()) {
        return None;
    }
    let params: Vec<String> = if params_src.trim().is_empty() || params_src.trim() == "void" {
        Vec::new()
    } else {
        split_top_level(params_src, ',').into_iter().map(|p| p.trim().to_string()).collect()
    };
    Some((ret, name, params))
}

/// Splits a parameter into its type and optional name.
fn split_param(param: &str) -> (String, Option<String>) {
    let p = param.trim();
    if p == "..." {
        return (p.to_string(), None);
    }
    let parts: Vec<&str> = p.split_whitespace().collect();
    if parts.is_empty() {
        return (String::new(), None);
    }
    let last = parts[parts.len() - 1];
    // `const char *text`: the stars are attached to the parameter name.
    let stars: String = last.chars().take_while(|c| *c == '*').collect();
    let rest: String = last.chars().skip_while(|c| *c == '*').collect();
    if parts.len() > 1
        && !stars.is_empty()
        && !rest.is_empty()
        && rest.chars().all(|c| c.is_alphanumeric() || c == '_')
    {
        let ty = format!("{} {}", parts[..parts.len() - 1].join(" "), stars);
        return (ty, Some(rest));
    }
    let is_name = !last.contains('*')
        && parts.len() > 1
        && last.chars().all(|c| c.is_alphanumeric() || c == '_')
        && !matches!(
            last,
            "int"
                | "char"
                | "long"
                | "short"
                | "double"
                | "float"
                | "void"
                | "unsigned"
                | "signed"
                | "bool"
                | "_Bool"
                | "const"
                | "struct"
                | "union"
                | "enum"
                | "size_t"
                | "ssize_t"
                | "int32_t"
                | "uint32_t"
                | "int64_t"
                | "uint64_t"
                | "int16_t"
                | "uint16_t"
                | "int8_t"
                | "uint8_t"
                | "intptr_t"
                | "uintptr_t"
                | "ptrdiff_t"
        );
    if is_name {
        let ty = parts[..parts.len() - 1].join(" ");
        (ty, Some(last.to_string()))
    } else {
        (parts.join(" "), None)
    }
}

pub fn bind(header_path: &str, src: &str, only: Option<&[String]>) -> BindResult {
    let cleaned = strip_preprocessor(&strip_comments(src));
    let mut emitted = 0usize;
    let mut skipped = 0usize;
    let mut seen: HashSet<String> = HashSet::new();
    let mut lines: Vec<String> = Vec::new();

    for decl in split_declarations(&cleaned) {
        let decl = decl.trim();
        if decl.is_empty() {
            continue;
        }
        let looks_like_fn = decl.contains('(') && decl.contains(')') && !decl.starts_with("typedef");
        if !looks_like_fn {
            continue;
        }
        let (ret, name, params) = match parse_decl(decl) {
            Some(x) => x,
            None => {
                skipped += 1;
                continue;
            }
        };
        if let Some(filter) = only {
            if !filter.contains(&name) {
                continue;
            }
        }
        if !seen.insert(name.clone()) {
            continue;
        }
        let ret_kr = match map_type(&ret) {
            // Whose memory it is, only the documentation of the function says.
            Some("CStr") => "Ptr",
            Some(t) => t,
            None => {
                skipped += 1;
                continue;
            }
        };
        let mut param_strs = Vec::new();
        let mut ok = true;
        for (i, p) in params.iter().enumerate() {
            let (pty, pname) = split_param(p);
            if pty.is_empty() {
                ok = false;
                break;
            }
            match map_type(&pty) {
                Some(t) => {
                    let pname = pname.unwrap_or_else(|| format!("a{}", i));
                    param_strs.push(format!("{}: {}", pname, t));
                }
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if !ok {
            skipped += 1;
            continue;
        }
        if ret_kr == "Unit" {
            lines.push(format!("extern fn {}({});", name, param_strs.join(", ")));
        } else {
            lines.push(format!("extern fn {}({}) -> {};", name, param_strs.join(", "), ret_kr));
        }
        emitted += 1;
    }

    let mut text = String::new();
    text.push_str(&format!("// Bindings generated by `krait bind` from {}.\n", header_path));
    text.push_str("// Only functions whose C types map exactly to Krait FFI types are listed.\n");
    for l in lines {
        text.push_str(&l);
        text.push('\n');
    }
    BindResult { text, emitted, skipped }
}
