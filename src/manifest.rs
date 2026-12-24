//! `krait.toml` - a package manifest.
//!
//! Only a small TOML subset is supported: `[section]` headers, `key = "value"`
//! pairs, comments and blank lines. Unknown keys are kept so that a manifest
//! written for a newer Krait still loads.

use std::path::{Path, PathBuf};

pub struct Manifest {
    pub dir: PathBuf,
    /// What `krait build` calls the program.
    pub name: Option<String>,
    #[allow(dead_code)]
    pub version: String,
    pub entry: PathBuf,
    /// Path dependencies: module name -> package directory.
    pub deps: Vec<(String, PathBuf)>,
    /// C libraries to link (`[link] libs = "sqlite3 m"`).
    pub links: Vec<String>,
}

impl Manifest {
    pub fn entry_path(&self) -> PathBuf {
        self.dir.join(&self.entry)
    }
}

/// Walks up from `start` looking for a `krait.toml`.
pub fn find(start: &Path) -> Option<PathBuf> {
    let absolute = if start.is_absolute() {
        start.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(start)
    };
    // Accept either a directory or a file to start the search from.
    let mut dir = if absolute.is_dir() {
        absolute
    } else {
        absolute.parent()?.to_path_buf()
    };
    loop {
        let candidate = dir.join("krait.toml");
        crate::loader::seen::note(&candidate);
        if candidate.is_file() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

pub fn parse(src: &str, path: &Path) -> Result<Manifest, String> {
    let dir = path.parent().unwrap_or(Path::new(".")).to_path_buf();
    let mut section = String::new();
    let mut name = None;
    let mut version = None;
    let mut entry = None;
    let mut deps: Vec<(String, PathBuf)> = Vec::new();
    let mut links: Vec<String> = Vec::new();

    for (n, raw) in src.lines().enumerate() {
        let line = strip_comment(raw).trim().to_string();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') {
                return Err(format!("krait.toml:{}: malformed section header `{}`", n + 1, line));
            }
            section = line.trim_matches(|c| c == '[' || c == ']').trim().to_string();
            continue;
        }
        let (key, value) = match line.split_once('=') {
            Some((k, v)) => (k.trim().to_string(), unquote(v.trim())),
            None => return Err(format!("krait.toml:{}: expected `key = value`, found `{}`", n + 1, line)),
        };
        if section == "package" {
            match key.as_str() {
                "name" => name = Some(value),
                "version" => version = Some(value),
                "entry" => entry = Some(value),
                _ => {}
            }
        } else if section == "link" && key == "libs" {
            for lib in value.split(|c: char| c == ',' || c.is_whitespace()) {
                if !lib.is_empty() {
                    links.push(lib.to_string());
                }
            }
        } else if section == "dependencies" {
            // `name = "../path"`, or as Cargo has it `name = { path = "../path" }`. The
            // dependency's entry is src/lib.kr.
            let path = match value.strip_prefix('{').and_then(|v| v.strip_suffix('}')) {
                Some(table) => table.split(',').filter_map(|p| p.split_once('=')).find(|(k, _)| k.trim() == "path").map(|(_, v)| unquote(v)),
                None => Some(value),
            };
            let Some(path) = path else {
                return Err(format!("krait.toml:{}: `{}` has no path, and there is no registry; write `{} = \"../{}\"`", n + 1, key, key, key));
            };
            deps.push((key, PathBuf::from(path)));
        }
    }

    let deps = deps
        .into_iter()
        .map(|(n, p)| if p.is_absolute() { (n, p) } else { (n, dir.join(p)) })
        .collect();
    Ok(Manifest {
        dir,
        name,
        version: version.unwrap_or_else(|| "0.0.0".to_string()),
        entry: PathBuf::from(entry.unwrap_or_else(|| "src/main.kr".to_string())),
        deps,
        links,
    })
}

pub fn load(path: &Path) -> Result<Manifest, String> {
    let src = std::fs::read_to_string(path).map_err(|e| format!("cannot read {}: {}", path.display(), e))?;
    parse(&src, path)
}

fn strip_comment(line: &str) -> &str {
    let mut in_str = false;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_str = !in_str,
            '#' if !in_str => return &line[..i],
            _ => {}
        }
    }
    line
}

fn unquote(v: &str) -> String {
    let v = v.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}
