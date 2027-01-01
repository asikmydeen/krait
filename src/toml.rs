//! The part of TOML that `saanru.toml` and `packages.lock` are written in: sections, also
//! dotted and repeated ones (`[[package]]`), strings on one line, arrays and inline tables.
//! Everything else that can stand after `=` is kept as the text it is. Every entry knows
//! where it was, so that a command can change one and leave the rest of the file alone.

/// Deeper than any manifest, and shallow enough for the stack.
const DEEPEST: usize = 16;

#[derive(Debug, PartialEq)]
pub struct Error {
    pub line: usize,
    pub msg: String,
}

#[derive(Debug)]
pub enum Value {
    /// A string, or a word without quotes.
    Text(String),
    List(Vec<Value>),
    Table(Table),
}

#[derive(Debug, Default)]
pub struct Table {
    pub entries: Vec<Entry>,
    /// Where the line `[name]` begins, if the table has one.
    pub header: Option<usize>,
}

#[derive(Debug)]
pub struct Entry {
    pub key: String,
    pub line: usize,
    /// The bytes of `key = value`, and of the value alone. For a section both are the header.
    pub start: usize,
    pub value_start: usize,
    pub end: usize,
    pub value: Value,
}

pub struct Document {
    pub root: Table,
    /// Where each `[` of a section header is.
    pub headers: Vec<usize>,
}

impl Value {
    pub fn text(&self) -> Option<&str> {
        match self {
            Value::Text(s) => Some(s),
            _ => None,
        }
    }

    pub fn table(&self) -> Option<&Table> {
        match self {
            Value::Table(t) => Some(t),
            _ => None,
        }
    }
}

impl Table {
    pub fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }
}

/// `text` as a string of TOML.
pub fn quote(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if c.is_control() => out.push_str(&format!("\\u{:04X}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

pub fn parse(src: &str) -> Result<Document, Error> {
    let mut p = Parser { src, at: 0, line: 1 };
    let mut doc = Document { root: Table::default(), headers: Vec::new() };
    if src.starts_with('\u{feff}') {
        p.at = '\u{feff}'.len_utf8();
    }
    let mut section: Vec<String> = Vec::new();
    loop {
        p.blank_lines();
        let (start, line) = (p.at, p.line);
        match p.peek() {
            None => return Ok(doc),
            Some('[') => {
                p.at += 1;
                let list = p.eat('[');
                section = p.key()?;
                if !p.eat(']') || list && !p.eat(']') {
                    return Err(p.error(format!("a section begins with `[name]`, but this one is `{}`", p.rest_of_line(start))));
                }
                doc.headers.push(start);
                open(&mut doc.root, &section, start, p.at, line, list)?;
            }
            Some(_) => {
                let path = p.key()?;
                if !p.eat('=') {
                    return Err(p.error(format!("expected `key = value`, found `{}`", p.rest_of_line(start))));
                }
                p.spaces();
                let value_start = p.at;
                let value = p.value(0, true)?;
                let table = inside(&mut doc.root, &section, line)?;
                insert(table, &path, Entry { key: String::new(), line, start, value_start, end: p.at, value })?;
            }
        }
        p.spaces();
        if !matches!(p.peek(), None | Some('\n' | '#')) {
            return Err(p.error(format!("expected the end of the line, found `{}`", p.rest_of_line(p.at))));
        }
    }
}

/// The table that a section header leads to, made if it is not there. The same section can
/// come again and goes on then.
fn open(root: &mut Table, path: &[String], start: usize, end: usize, line: usize, list: bool) -> Result<(), Error> {
    let Some((last, around)) = path.split_last() else { return Ok(()) };
    let table = inside(root, around, line)?;
    let entry = |value| Entry { key: last.clone(), line, start, value_start: start, end, value };
    let new = Table { entries: Vec::new(), header: Some(start) };
    let known = table.entries.iter_mut().find(|e| e.key == *last);
    match (known, list) {
        (None, false) => table.entries.push(entry(Value::Table(new))),
        (None, true) => table.entries.push(entry(Value::List(vec![Value::Table(new)]))),
        (Some(Entry { value: Value::List(all), .. }), true) => all.push(Value::Table(new)),
        (Some(Entry { value: Value::Table(t), .. }), false) => t.header = t.header.or(Some(start)),
        (Some(known), _) => return Err(twice(last, line, known.line)),
    }
    Ok(())
}

fn twice(key: &str, line: usize, first: usize) -> Error {
    Error { line, msg: format!("`{}` is given twice, first in line {}; keep one of them", key, first) }
}

/// The table at `path`, made if it is not there; of a list, its last one.
fn inside<'t>(root: &'t mut Table, path: &[String], line: usize) -> Result<&'t mut Table, Error> {
    let mut table = root;
    for key in path {
        let at = match table.entries.iter().position(|e| e.key == *key) {
            Some(at) => at,
            None => {
                table.entries.push(Entry { key: key.clone(), line, start: 0, value_start: 0, end: 0, value: Value::Table(Table::default()) });
                table.entries.len() - 1
            }
        };
        let first = table.entries[at].line;
        let value = match &mut table.entries[at].value {
            Value::List(all) => all.last_mut(),
            value => Some(value),
        };
        table = match value {
            Some(Value::Table(t)) => t,
            _ => return Err(twice(key, line, first)),
        };
    }
    Ok(table)
}

/// Puts `entry` into `table` under a key that may be dotted.
fn insert(table: &mut Table, path: &[String], mut entry: Entry) -> Result<(), Error> {
    let Some((last, around)) = path.split_last() else { return Ok(()) };
    let table = inside(table, around, entry.line)?;
    if let Some(first) = table.get(last) {
        return Err(twice(last, entry.line, first.line));
    }
    entry.key.clone_from(last);
    table.entries.push(entry);
    Ok(())
}

struct Parser<'s> {
    src: &'s str,
    at: usize,
    line: usize,
}

impl Parser<'_> {
    fn error(&self, msg: String) -> Error {
        Error { line: self.line, msg }
    }

    fn peek(&self) -> Option<char> {
        self.src[self.at..].chars().next()
    }

    fn rest_of_line(&self, from: usize) -> &str {
        self.src[from..].lines().next().unwrap_or("").trim_end()
    }

    fn spaces(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\r')) {
            self.at += 1;
        }
    }

    /// Skips spaces, comments and the ends of lines.
    fn blank_lines(&mut self) {
        loop {
            self.spaces();
            match self.peek() {
                Some('\n') => {
                    self.at += 1;
                    self.line += 1;
                }
                Some('#') => self.at += self.src[self.at..].find('\n').unwrap_or(self.src.len() - self.at),
                _ => return,
            }
        }
    }

    /// Skips `c` and the spaces before it, if it is next.
    fn eat(&mut self, c: char) -> bool {
        self.spaces();
        let found = self.peek() == Some(c);
        if found {
            self.at += c.len_utf8();
        }
        found
    }

    /// `name`, `"name"` or several with dots between them.
    fn key(&mut self) -> Result<Vec<String>, Error> {
        let mut path = Vec::new();
        loop {
            self.spaces();
            let start = self.at;
            path.push(match self.peek() {
                Some(q @ ('"' | '\'')) => self.string(q)?,
                _ => {
                    let name = self.src[start..].chars().take_while(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/' | '+'));
                    self.at += name.map(char::len_utf8).sum::<usize>();
                    self.src[start..self.at].to_string()
                }
            });
            if self.at == start {
                return Err(self.error(format!("expected `key = value`, found `{}`", self.rest_of_line(start))));
            }
            if !self.eat('.') {
                return Ok(path);
            }
        }
    }

    /// The value at this place. One without quotes ends with the line, or with what
    /// can follow it in a list.
    fn value(&mut self, depth: usize, whole_line: bool) -> Result<Value, Error> {
        if depth > DEEPEST {
            return Err(self.error("the brackets are nested too deep".to_string()));
        }
        self.spaces();
        match self.peek() {
            Some(q @ ('"' | '\'')) => Ok(Value::Text(self.string(q)?)),
            Some('[') => {
                self.at += 1;
                let mut all = Vec::new();
                loop {
                    self.blank_lines();
                    if self.eat(']') {
                        return Ok(Value::List(all));
                    }
                    all.push(self.value(depth + 1, false)?);
                    self.blank_lines();
                    if !self.eat(',') && self.peek() != Some(']') {
                        return Err(self.error("the list does not end; add `]`".to_string()));
                    }
                }
            }
            Some('{') => {
                self.at += 1;
                let mut table = Table::default();
                loop {
                    self.blank_lines();
                    if self.eat('}') {
                        return Ok(Value::Table(table));
                    }
                    let (start, line) = (self.at, self.line);
                    let path = self.key()?;
                    if !self.eat('=') {
                        return Err(self.error(format!("expected `key = value`, found `{}`", self.rest_of_line(start))));
                    }
                    self.spaces();
                    let value_start = self.at;
                    let value = self.value(depth + 1, false)?;
                    insert(&mut table, &path, Entry { key: String::new(), line, start, value_start, end: self.at, value })?;
                    self.blank_lines();
                    if !self.eat(',') && self.peek() != Some('}') {
                        return Err(self.error("the table does not end; add `}`".to_string()));
                    }
                }
            }
            _ => {
                let ends = |c: char| matches!(c, '\n' | '#') || !whole_line && matches!(c, ',' | ']' | '}');
                let rest = &self.src[self.at..];
                let word = rest[..rest.find(ends).unwrap_or(rest.len())].trim_end();
                if word.is_empty() {
                    return Err(self.error("expected a value after `=`".to_string()));
                }
                if word.contains('"') {
                    return Err(self.error(format!("expected a value, found `{}`; put all of it in quotes", word)));
                }
                self.at += word.len();
                Ok(Value::Text(word.to_string()))
            }
        }
    }

    /// `"text"` with escapes, or `'text'` without.
    fn string(&mut self, quote: char) -> Result<String, Error> {
        if self.src[self.at..].starts_with(&quote.to_string().repeat(3)) {
            return Err(self.error("a string of several lines is not supported; write it in one line, with `\\n`".to_string()));
        }
        self.at += 1;
        let mut out = String::new();
        loop {
            let Some(c) = self.peek().filter(|c| *c != '\n') else {
                return Err(self.error(format!("the string does not end; add `{}`", quote)));
            };
            self.at += c.len_utf8();
            if c == quote {
                return Ok(out);
            }
            if c != '\\' || quote == '\'' {
                out.push(c);
                continue;
            }
            let e = self.peek().unwrap_or('\n');
            self.at += if e == '\n' { 0 } else { e.len_utf8() };
            out.push(match e {
                'b' => '\u{8}',
                't' => '\t',
                'n' => '\n',
                'f' => '\u{c}',
                'r' => '\r',
                '"' | '\\' => e,
                'u' | 'U' => {
                    let digits = self.src.get(self.at..self.at + if e == 'u' { 4 } else { 8 }).unwrap_or("");
                    let code = u32::from_str_radix(digits, 16).ok().filter(|_| digits.bytes().all(|b| b.is_ascii_hexdigit()));
                    let Some(c) = code.and_then(char::from_u32) else {
                        return Err(self.error(format!("`\\{}` needs the number of a character, as in `\\u00e9`", e)));
                    };
                    self.at += digits.len();
                    c
                }
                _ => return Err(self.error("a `\\` in a string begins an escape such as `\\n`; for the character itself write `\\\\`".to_string())),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(doc: &Document, path: &str) -> String {
        let (section, key) = path.rsplit_once(' ').unwrap_or(("", path));
        let table = section.split(' ').filter(|s| !s.is_empty()).fold(&doc.root, |t, s| t.get(s).unwrap().value.table().unwrap());
        table.get(key).unwrap().value.text().unwrap().to_string()
    }

    fn wrong(src: &str) -> (usize, String) {
        let e = parse(src).err().unwrap_or_else(|| panic!("{:?} was accepted", src));
        (e.line, e.msg)
    }

    #[test]
    fn toml_values_and_sections() {
        let doc = parse(
            "\u{feff}top = 1\r\n[package] # one\nname = \"a # b\" # two\nword = src/main.snru\n\
             esc = \"\\\"\\\\\\t\\u00e9\\U0001F600\"\nraw = 'C:\\x'\n\n[ a . \"b.c\" ]\nx.y = true\n\
             t = { p = \"q, }\", l = [\"1\", \"2\",], }\nl = [\n  \"x\", # why\n  { z = \"]\" }\n]\n[package]\nmore = 1979-05-27\n",
        )
        .unwrap();
        assert_eq!(text(&doc, "top"), "1");
        assert_eq!(text(&doc, "package name"), "a # b");
        assert_eq!(text(&doc, "package word"), "src/main.snru");
        assert_eq!(text(&doc, "package esc"), "\"\\\té😀");
        assert_eq!(text(&doc, "package raw"), "C:\\x");
        assert_eq!(text(&doc, "package more"), "1979-05-27");
        assert_eq!(text(&doc, "a b.c x y"), "true");
        assert_eq!(text(&doc, "a b.c t p"), "q, }");
        assert_eq!(doc.root.get("a").unwrap().value.table().unwrap().get("b.c").unwrap().value.table().unwrap().get("l").unwrap().line, 11);
        let lists = parse("[[p]]\nn = \"1\"\n[[p]]\nn = \"2\"\n").unwrap();
        let Value::List(all) = &lists.root.get("p").unwrap().value else { panic!() };
        assert_eq!(all.iter().map(|t| t.table().unwrap().get("n").unwrap().value.text().unwrap()).collect::<String>(), "12");
    }

    #[test]
    fn toml_errors_name_the_line() {
        for (src, line, part) in [
            ("a = 1\nb", 2, "expected `key = value`, found `b`"),
            ("\n[x\n", 2, "a section begins with"),
            ("a = \"b\n", 1, "the string does not end"),
            ("a = \"\\q\"", 1, "write `\\\\`"),
            ("a = \"\\u12\"", 1, "needs the number"),
            ("a = \"\\uD800\"", 1, "needs the number"),
            ("a =\n", 1, "expected a value"),
            ("a = \"b\" c", 1, "expected the end of the line, found `c`"),
            ("a = [1,\n2\n", 3, "the list does not end"),
            ("a = { b = 1\n", 2, "the table does not end"),
            ("a = 1\n\na = 2", 3, "`a` is given twice, first in line 1"),
            ("a = 1\n[a]\n", 2, "`a` is given twice"),
            ("a = \"\"\"x\"\"\"", 1, "several lines"),
            ("= 1", 1, "expected `key = value`"),
        ] {
            let (at, msg) = wrong(src);
            assert!(at == line && msg.contains(part), "{:?}: {} {}", src, at, msg);
        }
        assert!(wrong(&format!("a = {}", "[".repeat(100_000))).1.contains("too deep"));
        // Whatever the text is, the answer is no panic.
        let odd = "[a.b]\nk = { x = \"é\\u00e9\", y = ['z', 1] } # é\n";
        for (i, _) in odd.char_indices() {
            let _ = parse(&odd[i..]);
            let _ = parse(&odd[..i]);
        }
    }

    #[test]
    fn toml_quote_is_read_back() {
        for s in ["", "a\"b\\c\n\t\r\u{1}é", "C:\\new"] {
            assert_eq!(text(&parse(&format!("k = {}", quote(s))).unwrap(), "k"), s);
        }
    }
}
