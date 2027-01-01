//! `packages.lock`: which version of each package a project uses, where it came from and
//! what its files hash to. (`saanru.lock` is another file, of `saanru lock`.)

use super::version::Version;
use crate::manifest::{string, GitRef};
use crate::toml::{self, quote, Table, Value};
use std::path::Path;

pub const FILE: &str = "packages.lock";
const FORMAT: &str = "2";

#[derive(Clone, Debug, PartialEq)]
pub struct Locked {
    pub name: String,
    /// What a package in a folder calls its version need not be one.
    pub version: String,
    pub source: Source,
    /// Over all files. A package in a folder has none: it changes while somebody works on it.
    pub sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Source {
    /// The location of the registry.
    Registry(String),
    Git { url: String, at: GitRef, commit: String },
    /// The folder, relative to the project.
    Path(String),
}

impl Locked {
    pub fn number(&self) -> Option<Version> {
        Version::parse(&self.version).ok()
    }

    /// The name of its folder in `.saanru/packages`.
    pub fn folder(&self) -> String {
        format!("{}-{}", self.name, self.version)
    }
}

/// The packages, sorted by name. `None` when the project has no lock.
pub fn read(project: &Path) -> Result<Option<Vec<Locked>>, String> {
    let path = project.join(FILE);
    crate::loader::seen::note(&path);
    let text = match crate::watch::read_to_string(&path) {
        Ok(text) => text,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(format!("cannot read {}: {}", path.display(), e)),
    };
    parse(&text).map(Some).map_err(|why| format!("cannot read {}: {}; delete it and run `saanru install`", path.display(), why))
}

fn parse(text: &str) -> Result<Vec<Locked>, String> {
    let doc = toml::parse(text).map_err(|e| format!("line {}: {}", e.line, e.msg))?;
    match doc.root.get("version").and_then(|e| e.value.text()) {
        Some(FORMAT) => {}
        Some(other) => return Err(format!("it has the format {}, and this Saanru writes {}", other, FORMAT)),
        None => return Err("it does not say its `version`".to_string()),
    }
    let mut all = Vec::new();
    if let Some(Value::List(packages)) = doc.root.get("package").map(|e| &e.value) {
        for table in packages.iter().filter_map(Value::table) {
            all.push(package(table)?);
        }
    }
    all.sort_by(|a: &Locked, b| a.name.cmp(&b.name));
    match all.windows(2).find(|w| w[0].name == w[1].name) {
        Some(w) => Err(format!("it has `{}` twice", w[0].name)),
        None => Ok(all),
    }
}

fn package(table: &Table) -> Result<Locked, String> {
    let get = |key: &str| string(table, key).map_err(|e| format!("line {}: {}", e.line, e.msg));
    let name = get("name")?.ok_or("a package has no `name`")?;
    let need = |value: Option<String>, key: &str| value.ok_or_else(|| format!("`{}` has no `{}`", name, key));
    let version = need(get("version")?, "version")?;
    let hex = |text: &String| text.bytes().all(|b| b.is_ascii_hexdigit());
    let source = match (get("registry")?, get("git")?, get("path")?) {
        (Some(at), None, None) => Source::Registry(at),
        (None, Some(url), None) => {
            let commit = Some(need(get("commit")?, "commit")?).filter(|c| [40, 64].contains(&c.len()) && hex(c));
            let at = GitRef::from(table).map_err(|e| format!("line {}: {}", e.line, e.msg))?;
            Source::Git { url, at, commit: need(commit, "commit")? }
        }
        (None, None, Some(path)) => return Ok(Locked { name, version, source: Source::Path(path), sha256: None }),
        _ => return Err(format!("`{}` needs one of `registry`, `git` and `path`", name)),
    };
    // These two are part of a path, and this file is as foreign as a package.
    super::package_name(&name)?;
    Version::parse(&version)?;
    let sha256 = Some(need(get("sha256")?, "sha256")?).filter(|h| h.len() == 64 && hex(h));
    Ok(Locked { version, source, sha256: Some(need(sha256, "sha256")?), name })
}

pub fn write(packages: &[Locked]) -> String {
    let mut out = format!("# `saanru install` writes this file. Commit it, and do not edit it.\nversion = {}\n", FORMAT);
    for p in packages {
        let mut line = |key: &str, value: &str| out.push_str(&format!("{} = {}\n", key, quote(value)));
        line("\n[[package]]\nname", &p.name);
        line("version", &p.version);
        match &p.source {
            Source::Registry(at) => line("registry", at),
            Source::Path(path) => line("path", path),
            Source::Git { url, at, commit } => {
                line("git", url);
                if let Some((key, name)) = at.key() {
                    line(key, name);
                }
                line("commit", commit);
            }
        }
        if let Some(hash) = &p.sha256 {
            line("sha256", hash);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lock_is_read_as_it_was_written() {
        let hash = Some("ab".repeat(32));
        let package = |name: &str, source, sha256| Locked { name: name.to_string(), version: "1.0.0".to_string(), source, sha256 };
        let git = |at| Source::Git { url: "https://h/\"x\".git".to_string(), at, commit: "0f".repeat(20) };
        let all = vec![
            package("a", Source::Registry("https://h/r#registry".to_string()), hash.clone()),
            package("b", git(GitRef::Newest), hash.clone()),
            package("c", git(GitRef::Branch("next/one".to_string())), hash.clone()),
            package("my-lib", Source::Path("../my lib".to_string()), None),
        ];
        let text = write(&all);
        assert_eq!(parse(&text).as_ref(), Ok(&all));
        for (from, to, why) in [
            ("version = 2\n", "version = 1\n", "it has the format 1, and this Saanru writes 2"),
            ("version = 2\n", "", "does not say its `version`"),
            ("name = \"a\"", "name = \"../a\"", "`../a` cannot be the name"),
            ("version = \"1.0.0\"\nregistry", "version = \"../1\"\nregistry", "`../1` is not a version"),
            ("name = \"b\"", "name = \"a\"", "`a` twice"),
            ("sha256 = \"abab", "sha256 = \"xxab", "`a` has no `sha256`"),
            ("commit = \"0f", "commit = \"--", "`b` has no `commit`"),
            ("registry = ", "<<<<<<< HEAD\nregistry = ", "line 7"),
        ] {
            let got = parse(&text.replacen(from, to, 1)).unwrap_err();
            assert!(got.contains(why), "{}: {}", why, got);
        }
    }
}
