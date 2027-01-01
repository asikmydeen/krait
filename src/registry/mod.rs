//! Packages of other people: `saanru install`, `remove`, `update`, `search` and `publish`.
//!
//! `source.rs` reads a registry and `git.rs` a repository, `resolve.rs` chooses the versions,
//! `project.rs` writes `packages.lock` and `.saanru/packages`. Everything else in the compiler
//! only sees `graph.rs`, which reads those two. Nothing that a package brings along runs
//! here.

pub mod edit;
mod files;
mod git;
pub mod graph;
mod lock;
mod project;
mod publish;
mod resolve;
mod source;
pub mod version;

pub use git::is_url;
pub use graph::installed;

use crate::flags;
use std::ffi::OsString;
use std::process::ExitCode;

/// Names that no package can have: they are the language's own, or begin the path to
/// something of another language.
const RESERVED: [&str; 5] = ["std", "saanru", "self", "js", "python"];

/// Whether `mod NAME;` can be written.
pub fn is_module_name(name: &str) -> bool {
    use crate::lexer::Tok;
    let toks = crate::lexer::lex(name).unwrap_or_default();
    matches!(toks.first().map(|t| &t.tok), Some(Tok::Ident(n)) if n == name)
}

/// Whether a package can have the name: it is that of a folder and of a module too.
pub fn package_name(name: &str) -> Result<(), String> {
    if RESERVED.contains(&name) || crate::packages::is_source(name) {
        return Err(format!("`{}` is a reserved name, which no package can have", name));
    }
    let letters = name.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !letters || !name.starts_with(|c: char| c.is_ascii_lowercase()) || name.len() > 64 {
        return Err(format!("`{}` cannot be the name of a package; use up to 64 small letters, digits and `_`, with a letter first", name));
    }
    if !is_module_name(name) {
        return Err(format!("`{}` is a word of the language, so no package can have it as its name", name));
    }
    Ok(())
}

/// Whether nothing may be fetched.
pub fn is_offline(line: &flags::Line) -> bool {
    line.has("--offline") || std::env::var("SAANRU_OFFLINE").is_ok_and(|v| !v.is_empty() && v != "0")
}

/// Whether `path` leads to something inside of a package.
pub fn is_inside(path: &str) -> bool {
    files::admit(path).is_ok()
}

/// Runs one of the commands in this file.
pub fn command(name: &str, args: &[OsString]) -> ExitCode {
    let line = match flags::read(name, args) {
        Ok(line) => line,
        Err(e) => return crate::refuse(false, &e),
    };
    if name == "why" {
        let json = line.has("--json");
        let Some(target) = line.files.first() else { return crate::refuse(json, "`saanru why` needs a dependency name") };
        let graph = match graph::of(std::path::Path::new(".")) {
            Ok(graph) => graph,
            Err(e) => {
                crate::emit(json, &e.file.to_string_lossy(), e.line, 1, "load", &e.msg);
                return ExitCode::FAILURE;
            }
        };
        let Some(path) = graph.why(target) else {
            return crate::refuse(json, &format!("no Saanru dependency named `{}` in this project", target));
        };
        if json {
            let names: Vec<_> = path.iter().map(|n| crate::json_str(n)).collect();
            println!("{{\"path\":[{}]}}", names.join(","));
        } else { println!("{}", path.join(" -> ")); }
        return ExitCode::SUCCESS;
    }
    let offline = is_offline(&line);
    let done = match name {
        "install" => crate::packages::only_rust(&line, false).and_then(|_| project::install(&line.files, offline)),
        "remove" => project::remove(&line.files, offline),
        "update" => project::update(&line.files, offline),
        "search" => project::search(&line.files.join(" "), offline, line.has("--json")),
        _ => publish::run(line.value("--registry"), line.has("--dry-run"), offline),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {}", e);
            ExitCode::from(1)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_of_packages() {
        for name in ["a", "router", "http_2", &"a".repeat(64)] {
            assert_eq!(package_name(name), Ok(()));
        }
        for name in ["", "A", "2d", "_a", "my-lib", "é", "a.b", "..", "a/b", "fn", "true", "std", "npm", "cargo", &"a".repeat(65)] {
            assert!(package_name(name).is_err(), "{}", name);
        }
    }
}
