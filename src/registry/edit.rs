//! Changes one dependency in the text of a `saanru.toml` or a `Cargo.toml`, and leaves every
//! other byte as it is: comments, order and spacing belong to whoever wrote them.

use crate::manifest::{Dependency, Origin, MANIFEST_FILE};
use crate::toml::{self, quote, Document, Entry, Table};

/// Where a dependency stands: in which file, and in which section of it.
pub struct Section<'a> {
    pub file: &'a str,
    pub path: &'a [&'a str],
}

const SAANRU: Section = Section { file: MANIFEST_FILE, path: &["dependencies"] };

/// How a manifest says where `dep` is from.
pub fn value(dep: &Dependency) -> String {
    let mut parts: Vec<(&str, String)> = Vec::new();
    match &dep.from {
        Origin::Registry(r) if dep.package.is_none() => return quote(&r.to_string()),
        // A path that looks like a version has to say that it is one.
        Origin::Path(p) if dep.package.is_none() && !super::version::is_requirement(p) => return quote(p),
        Origin::Registry(r) => parts.push(("version", r.to_string())),
        Origin::Path(p) => parts.push(("path", p.clone())),
        Origin::Git { url, at } => {
            parts.push(("git", url.clone()));
            parts.extend(at.key().map(|(key, name)| (key, name.to_string())));
        }
    }
    if let Some(package) = &dep.package {
        parts.insert(0, ("package", package.clone()));
    }
    let parts: Vec<String> = parts.into_iter().map(|(key, v)| format!("{} = {}", key, quote(&v))).collect();
    format!("{{ {} }}", parts.join(", "))
}

fn line_end(text: &str, from: usize) -> usize {
    text[from..].find('\n').map_or(text.len(), |i| from + i + 1)
}

fn line_start(text: &str, from: usize) -> usize {
    text[..from].rfind('\n').map_or(0, |i| i + 1)
}

/// Where a section `[dependencies.NAME]` ends: before the next one and the comment above it.
fn section_end(text: &str, doc: &Document, start: usize) -> usize {
    let mut end = doc.headers.iter().copied().find(|h| *h > start).map_or(text.len(), |h| line_start(text, h));
    let mut before = end;
    while before > start {
        let line = line_start(text, before - 1);
        match text[line..before].trim() {
            "" => {}
            comment if comment.starts_with('#') => end = line,
            _ => break,
        }
        before = line;
    }
    end
}

/// Whether the entry is a `key = value` of the section itself.
fn is_line(entry: &Entry) -> bool {
    entry.end > entry.value_start && entry.value_start > entry.start
}

impl Section<'_> {
    /// As a header has it.
    fn name(&self) -> String {
        let plain = |s: &str| s.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'));
        self.path.iter().map(|s| if plain(s) { s.to_string() } else { quote(s) }).collect::<Vec<_>>().join(".")
    }

    fn parse(&self, text: &str) -> Result<Document, String> {
        toml::parse(text).map_err(|e| format!("{}:{}: {}", self.file, e.line, e.msg))
    }

    fn table<'d>(&self, doc: &'d Document) -> Result<Option<&'d Table>, String> {
        let mut table = &doc.root;
        for key in self.path {
            table = match table.get(key) {
                Some(e) if is_line(e) => return Err(format!("{}:{}: `{}` is written in one line; make it a section `[{}]` first", self.file, e.line, key, self.name())),
                Some(Entry { value: toml::Value::Table(t), .. }) => t,
                _ => return Ok(None),
            };
        }
        Ok(Some(table))
    }

    /// `text` with `name = value` in the section, in the place of what `name` was before.
    pub fn set(&self, text: &str, name: &str, value: &str) -> Result<String, String> {
        let doc = self.parse(text)?;
        let end = if text.contains("\r\n") { "\r\n" } else { "\n" };
        let table = self.table(&doc)?;
        let mut out = text.to_string();
        if let Some(entry) = table.and_then(|t| t.get(name)) {
            if is_line(entry) {
                out.replace_range(entry.value_start..entry.end, value);
                return Ok(out);
            }
            return self.set(&self.remove(text, name)?, name, value);
        }
        let at = table.and_then(|t| {
            let last = t.entries.iter().filter(|e| is_line(e)).map(|e| line_end(text, e.end)).max();
            last.or_else(|| t.header.map(|h| line_end(text, h)))
        });
        let new = format!("{} = {}{}", name, value, end);
        match at {
            Some(at) => {
                let gap = if text[..at].ends_with('\n') { "" } else { end };
                out.insert_str(at, &format!("{}{}", gap, new));
            }
            None => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push_str(end);
                }
                let gap = if out.is_empty() { "" } else { end };
                out.push_str(&format!("{}[{}]{}{}", gap, self.name(), end, new));
            }
        }
        Ok(out)
    }

    /// `text` without the dependency `name`, which it has.
    pub fn remove(&self, text: &str, name: &str) -> Result<String, String> {
        let doc = self.parse(text)?;
        let entry = self.table(&doc)?.and_then(|t| t.get(name)).ok_or_else(|| format!("{} has no dependency `{}`", self.file, name))?;
        let mut out = text.to_string();
        if is_line(entry) {
            out.replace_range(line_start(text, entry.start)..line_end(text, entry.end), "");
        } else if entry.end > 0 && text[entry.start..].starts_with('[') {
            out.replace_range(entry.start..section_end(text, &doc, entry.start), "");
        } else {
            return Err(format!("{}:{}: `{}` has a key with dots; write it as `{} = {{ ... }}` first", self.file, entry.line, name, name));
        }
        Ok(out)
    }
}

/// `text` with `name = value` in `[dependencies]`, in the place of what `name` was before.
pub fn set(text: &str, name: &str, value: &str) -> Result<String, String> {
    SAANRU.set(text, name, value)
}

/// `text` without the dependency `name`, which it has.
pub fn remove(text: &str, name: &str) -> Result<String, String> {
    SAANRU.remove(text, name)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXT: &str = "# top\n[package]\nname = \"a\"\n\n[dependencies]   # what we use\n# the router\nrouter = \"1.2\"   # keep\nlibx = { path = \"../libx\" }\n\n# links\n[link]\nlibs = \"m\"\n";

    #[test]
    fn edit_keeps_the_rest() {
        let replaced = set(TEXT, "router", "\"2\"").unwrap();
        assert_eq!(replaced, TEXT.replace("\"1.2\"", "\"2\""));
        let added = set(TEXT, "json", "\"1\"").unwrap();
        assert_eq!(added, TEXT.replace("libx\" }\n", "libx\" }\njson = \"1\"\n"));
        assert_eq!(remove(&added, "json").unwrap(), TEXT);
        assert_eq!(remove(TEXT, "router").unwrap(), TEXT.replace("router = \"1.2\"   # keep\n", ""));
        assert!(remove(TEXT, "json").is_err());
    }

    #[test]
    fn edit_other_layouts() {
        assert_eq!(set("", "x", "\"1\"").unwrap(), "[dependencies]\nx = \"1\"\n");
        assert_eq!(set("[package]\r\nname = \"a\"", "x", "\"1\"").unwrap(), "[package]\r\nname = \"a\"\r\n\r\n[dependencies]\r\nx = \"1\"\r\n");
        assert_eq!(set("[dependencies]", "x", "\"1\"").unwrap(), "[dependencies]\nx = \"1\"\n");
        assert_eq!(set("[dependencies]\ny = \"1\"", "x", "\"1\"").unwrap(), "[dependencies]\ny = \"1\"\nx = \"1\"\n");
        let long = "[dependencies.x]\ngit = \"g\"\n\n[dependencies.y]\npath = \"../y\"\n\n# last\n[link]\nlibs = \"m\"\n";
        assert_eq!(remove(long, "x").unwrap(), &long[long.find("[dependencies.y]").unwrap()..]);
        assert_eq!(remove(long, "y").unwrap(), long.replace("[dependencies.y]\npath = \"../y\"\n\n", ""));
        assert_eq!(set(long, "x", "\"1\"").unwrap(), format!("{}\n[dependencies]\nx = \"1\"\n", remove(long, "x").unwrap()));
        assert!(set("dependencies = { x = \"1\" }", "y", "\"1\"").is_err());
        assert!(remove("[dependencies]\nx.path = \"../x\"\n", "x").is_err());
        let unix = Section { file: "Cargo.toml", path: &["target", "cfg(unix)", "dependencies"] };
        let added = unix.set("[workspace]\n", "x", "\"1\"").unwrap();
        assert_eq!(added, "[workspace]\n\n[target.\"cfg(unix)\".dependencies]\nx = \"1\"\n");
        assert_eq!(unix.set(&added, "y", "\"2\"").unwrap(), format!("{}y = \"2\"\n", added));
        assert_eq!(unix.remove(&added, "x").unwrap(), added.replace("x = \"1\"\n", ""));
    }
}
