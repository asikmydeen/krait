//! `saanru.toml` - a package manifest. `toml.rs` reads the file, this says what is in it.
//! Unknown keys are accepted, so that a manifest written for a newer Saanru still loads. Only `[link]`
//! refuses them: `link.rs` says why.

use crate::link::Link;
use crate::registry::version::{is_requirement, Requirement};
use crate::toml::{self, Entry, Table, Value};
use std::fmt;
use std::path::{Path, PathBuf};

pub const MANIFEST_FILE: &str = "saanru.toml";

pub struct Manifest {
    pub dir: PathBuf,
    /// What `saanru build` calls the program.
    pub name: Option<String>,
    pub version: Option<String>,
    pub description: Option<String>,
    pub license: Option<String>,
    pub entry: PathBuf,
    pub explicit_entry: bool,
    /// Source declaration paths other packages can name. Missing preserves all names.
    pub exports: Option<std::collections::BTreeSet<String>>,
    /// Explicit paths to member packages, relative to this workspace's manifest.
    pub members: Option<Vec<PathBuf>>,
    /// Upper bound on reachable native effects for this package, including its callees.
    pub effects: Option<Vec<String>>,
    /// Native services a consumer must grant, also if this version does not call them.
    pub requires: Vec<String>,
    pub deps: Vec<Dependency>,
    /// What programs with this package are linked with.
    pub link: Link,
    /// `[registry] url`: where the packages of this project are, as it is written.
    pub registry: Option<String>,
    /// The CSS files with the classes of `ui { }`, each with the line that names it. What
    /// Tailwind writes is the first.
    pub styles: Vec<(String, usize)>,
    /// `[ui] tailwind`: what `saanru ui css` gives to Tailwind.
    pub tailwind: Option<String>,
    /// `[ui] icons`: the folder with the SVG files for `icon`, and the line that names it.
    pub icons: Option<(String, usize)>,
    /// `[app]`: what users see of the program, for `saanru bundle` and `std::ui::app`.
    pub app: Option<crate::bundle::App>,
}

/// One line of `[dependencies]`.
#[derive(Clone, Debug)]
pub struct Dependency {
    /// What `mod NAME;` calls it.
    pub alias: String,
    /// The name of the package, when `package = "..."` gives another one.
    pub package: Option<String>,
    pub from: Origin,
    pub line: usize,
}

#[derive(Clone, Debug)]
pub enum Origin {
    /// A folder, as it is written: relative to the manifest or absolute.
    Path(String),
    Registry(Requirement),
    Git { url: String, at: GitRef },
}

/// Which commit of a git repository.
#[derive(Clone, Debug, PartialEq)]
pub enum GitRef {
    Newest,
    Tag(String),
    Branch(String),
    Rev(String),
}

impl Dependency {
    /// The name of the package in the registry.
    pub fn package(&self) -> &str {
        self.package.as_deref().unwrap_or(&self.alias)
    }
}

impl GitRef {
    /// The key and the value that say it in a manifest or a lock.
    pub fn key(&self) -> Option<(&'static str, &str)> {
        match self {
            GitRef::Newest => None,
            GitRef::Tag(t) => Some(("tag", t)),
            GitRef::Branch(b) => Some(("branch", b)),
            GitRef::Rev(r) => Some(("rev", r)),
        }
    }

    pub fn from(table: &Table) -> Result<GitRef, Error> {
        let mut found = GitRef::Newest;
        for (key, make) in [("tag", GitRef::Tag as fn(String) -> GitRef), ("branch", GitRef::Branch), ("rev", GitRef::Rev)] {
            let Some(name) = string(table, key)? else { continue };
            let line = table.get(key).map_or(0, |e| e.line);
            if let Some((other, _)) = found.key() {
                return Err(Error { line, msg: format!("`{}` and `{}` both say which commit; keep one of them", other, key) });
            }
            // What git itself refuses in a name, before it is part of a command.
            let odd = |c: char| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c);
            if name.is_empty() || name.starts_with('-') || name.contains("..") || name.contains(odd) {
                return Err(Error { line, msg: format!("`{}` cannot be the name of a {}", name, key) });
            }
            found = make(name);
        }
        Ok(found)
    }
}

impl fmt::Display for GitRef {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.key() {
            None => f.write_str("the newest commit"),
            Some((key, name)) => write!(f, "{} `{}`", key, name),
        }
    }
}

/// What is wrong, and in which line: 0 when it is the whole file.
#[derive(Debug)]
pub struct Error {
    pub line: usize,
    pub msg: String,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self.line {
            0 => f.write_str(&self.msg),
            line => write!(f, "saanru.toml:{}: {}", line, self.msg),
        }
    }
}

impl From<toml::Error> for Error {
    fn from(e: toml::Error) -> Self {
        Error { line: e.line, msg: e.msg }
    }
}

impl Manifest {
    pub fn entry_path(&self) -> PathBuf {
        self.dir.join(&self.entry)
    }
}

/// Walks up from `start` looking for a `saanru.toml`.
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
        let candidate = dir.join(MANIFEST_FILE);
        crate::loader::seen::note(&candidate);
        if crate::watch::is_file(&candidate) {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// The string under `key`, if there is one.
pub fn string(table: &Table, key: &str) -> Result<Option<String>, Error> {
    let Some(entry) = table.get(key) else { return Ok(None) };
    match entry.value.text() {
        Some(text) => Ok(Some(text.to_string())),
        None => Err(Error { line: entry.line, msg: format!("`{}` takes a string, as in `{} = \"...\"`", key, key) }),
    }
}

/// The compiler that `[toolchain]` asks for, and its line. The rest of the manifest may be for
/// that one only.
pub fn toolchain(doc: &toml::Document) -> Result<Option<(String, usize)>, Error> {
    let Some(entry) = doc.root.get("toolchain") else { return Ok(None) };
    let table = entry.value.table().ok_or_else(|| Error { line: entry.line, msg: "write the compiler version under [toolchain]".into() })?;
    let Some(pin) = string(table, "version")? else { return Ok(None) };
    let line = table.get("version").unwrap().line;
    crate::registry::version::Version::parse(&pin).map_err(|msg| Error { line, msg })?;
    Ok(Some((pin, line)))
}

pub fn parse(src: &str, path: &Path) -> Result<Manifest, Error> {
    let doc = toml::parse(src)?;
    let nothing = Table::default();
    let section = |name: &str| match doc.root.get(name) {
        None => Ok(&nothing),
        Some(e) => e.value.table().ok_or_else(|| Error { line: e.line, msg: format!("`{}` is a section; write `[{}]`", name, name) }),
    };
    let package = section("package")?;
    let exports = package.get("exports").map(|e| {
        let invalid = || Error { line: e.line, msg: "`exports` takes an array of declaration paths, as in `exports = [\"read\", \"units::Meter\"]`".into() };
        let Value::List(paths) = &e.value else { return Err(invalid()) };
        let mut names = std::collections::BTreeSet::new();
        for value in paths {
            let path = value.text().filter(|p| p.split("::").all(crate::registry::is_module_name)).ok_or_else(invalid)?;
            if !names.insert(path.to_owned()) { return Err(Error { line: e.line, msg: format!("duplicate export `{path}`") }); }
        }
        Ok(names)
    }).transpose()?;
    let capabilities = section("capabilities")?;
    let names = |key: &str| capabilities.get(key).map(|e| {
        let Value::List(names) = &e.value else {
            return Err(Error { line: e.line, msg: format!("`{key}` takes an array of effect names") });
        };
        names.iter().map(|v| match v.text() {
            Some(name) if crate::audit::EFFECTS.contains(&name) => Ok(name.to_owned()),
            _ => Err(Error { line: e.line, msg: format!("unknown package effect; choose from {}", crate::audit::EFFECTS.join(", ")) }),
        }).collect::<Result<Vec<_>, _>>()
    }).transpose();
    let effects = names("allow")?;
    let requires = names("requires")?.unwrap_or_default();
    let members = section("workspace")?.get("members").map(|e| {
        let invalid = || Error { line: e.line, msg: "`members` takes a nonempty array of relative paths to packages".into() };
        let Value::List(paths) = &e.value else { return Err(invalid()) };
        if paths.is_empty() { return Err(invalid()); }
        paths.iter().map(|v| {
            let path = Path::new(v.text().ok_or_else(invalid)?);
            if path.as_os_str().is_empty() || !path.is_relative() { return Err(invalid()); }
            Ok(path.to_owned())
        }).collect::<Result<Vec<_>, Error>>()
    }).transpose()?;
    let link = doc.root.get("link").map(Link::read).transpose()?.unwrap_or_default();
    let mut requires = requires;
    // A source file can do anything, and not only when somebody calls it.
    if link.sources().next().is_some() && !requires.iter().any(|r| r == "extern") {
        requires.push("extern".to_string());
    }
    let is_inside = |f: &&str| Path::new(f).is_relative() && !f.is_empty();
    let tailwind = section("ui")?.get("tailwind");
    let tailwind_line = tailwind.map_or(0, |e| e.line);
    let tailwind = tailwind.map(|e| {
        let source = e.value.text().filter(is_inside).filter(|f| f.ends_with(".css") && !f.ends_with(".tailwind.css"));
        source.map(str::to_string).ok_or_else(|| Error { line: e.line, msg: "`tailwind` takes the CSS file that Tailwind reads, as in `tailwind = \"src/app.css\"`".into() })
    }).transpose()?;
    let mut styles: Vec<(String, usize)> = section("ui")?.get("styles").map(|e| {
        let invalid = || Error { line: e.line, msg: "`styles` takes an array of CSS files in this folder, as in `styles = [\"src/app.css\"]`".into() };
        let Value::List(files) = &e.value else { return Err(invalid()) };
        files.iter().map(|v| v.text().filter(is_inside).map(|f| (f.to_string(), e.line)).ok_or_else(invalid)).collect::<Result<Vec<_>, _>>()
    }).transpose()?.unwrap_or_default();
    if let Some(source) = &tailwind {
        styles.insert(0, (crate::packages::tailwind::output(source), tailwind_line));
    }
    let icons = section("ui")?.get("icons").map(|e| {
        let folder = e.value.text().filter(is_inside).map(|f| (f.to_string(), e.line));
        folder.ok_or_else(|| Error { line: e.line, msg: "`icons` takes a folder in this one with SVG files, as in `icons = \"src/icons\"`".into() })
    }).transpose()?;
    Ok(Manifest {
        styles,
        icons,
        tailwind,
        dir: path.parent().unwrap_or(Path::new(".")).to_path_buf(),
        name: string(package, "name")?,
        version: string(package, "version")?,
        description: string(package, "description")?,
        license: string(package, "license")?,
        explicit_entry: package.get("entry").is_some(),
        entry: PathBuf::from(string(package, "entry")?.unwrap_or_else(|| "src/main.snru".to_string())),
        exports,
        members,
        effects,
        requires,
        deps: section("dependencies")?.entries.iter().map(dependency).collect::<Result<_, _>>()?,
        link,
        registry: string(section("registry")?, "url")?,
        app: doc.root.get("app").map(|e| crate::bundle::app(section("app")?, e.line)).transpose()?,
    })
}

/// `x = "../x"`, `x = "1.2"`, or a table with `path`, `git` or `version`.
fn dependency(entry: &Entry) -> Result<Dependency, Error> {
    let at = |msg: String| Error { line: entry.line, msg };
    let alias = entry.key.clone();
    let requirement = |text: &str| Requirement::parse(text).map(Origin::Registry).map_err(at);
    let mut package = None;
    let from = match &entry.value {
        Value::Text(text) if is_requirement(text) => requirement(text)?,
        Value::Text(path) => Origin::Path(path.clone()),
        Value::Table(table) => {
            package = string(table, "package")?;
            let (path, git, version) = (string(table, "path")?, string(table, "git")?, string(table, "version")?);
            match (path, git, version) {
                (Some(path), _, _) => Origin::Path(path),
                (None, Some(url), _) => {
                    if url.is_empty() || url.starts_with('-') || url.contains(char::is_control) {
                        return Err(at(format!("`{}` is not the address of a git repository", url)));
                    }
                    Origin::Git { url, at: GitRef::from(table)? }
                }
                (None, None, Some(version)) => requirement(&version)?,
                (None, None, None) => {
                    return Err(at(format!("`{}` does not say where it comes from; write `{} = \"1.2\"`, or give it a `path` or a `git`", alias, alias)));
                }
            }
        }
        Value::List(_) => return Err(at(format!("`{}` takes a version, a path or a table, as in `{} = \"1.2\"`", alias, alias))),
    };
    if let Origin::Registry(_) = from {
        crate::registry::package_name(package.as_deref().unwrap_or(&alias)).map_err(at)?;
    }
    if !matches!(from, Origin::Path(_)) && (alias == "std" || !crate::registry::is_module_name(&alias)) {
        return Err(at(format!("`mod {};` cannot be written for a package; give it another name, and say which package it is with `package = \"...\"`", alias)));
    }
    Ok(Dependency { alias, package, from, line: entry.line })
}

fn read(path: &Path) -> Result<String, Error> {
    crate::watch::read_to_string(path).map_err(|e| Error { line: 0, msg: format!("cannot read {}: {}", path.display(), e) })
}

/// The manifest of a package that is used. Which compiler its authors work with is no matter:
/// whoever uses it may have another one.
pub fn load(path: &Path) -> Result<Manifest, Error> {
    parse(&read(path)?, path)
}

/// The manifest of the project that somebody works on, unless it asks for another compiler.
pub fn load_own(path: &Path) -> Result<Manifest, Error> {
    parse_own(&read(path)?, path)
}

pub fn parse_own(src: &str, path: &Path) -> Result<Manifest, Error> {
    match toolchain(&toml::parse(src)?)? {
        Some((wanted, line)) if wanted != env!("CARGO_PKG_VERSION") => Err(Error {
            line,
            msg: format!("this project requires Saanru {wanted}, running {}; use `saanru toolchain exec` with the project's compiler installed", env!("CARGO_PKG_VERSION")),
        }),
        _ => parse(src, path),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn deps(lines: &str) -> Result<String, String> {
        let m = parse(&format!("[dependencies]\n{}", lines), Path::new("p/saanru.toml")).map_err(|e| e.to_string())?;
        let shown = m.deps.iter().map(|d| {
            let from = match &d.from {
                Origin::Path(p) => format!("path {}", p),
                Origin::Registry(r) => format!("registry {}", r),
                Origin::Git { url, at } => format!("git {} {}", url, at),
            };
            format!("{}={} {}", d.alias, d.package(), from)
        });
        Ok(shown.collect::<Vec<_>>().join("; "))
    }

    #[test]
    fn manifest_dependencies() {
        for (line, want) in [
            ("x = \"../x\"", "x=x path ../x"),
            ("x = { path = \"../x\", version = \"1\" }", "x=x path ../x"),
            ("x = { path = ../x }", "x=x path ../x"),
            ("x = \"1.2\"", "x=x registry 1.2"),
            ("x = \">=1.2, <1.5\"", "x=x registry >=1.2, <1.5"),
            ("a = { package = \"x\", version = \"*\" }", "a=x registry *"),
            ("x = { git = \"https://h/x.git\", tag = \"v1\" }", "x=x git https://h/x.git tag `v1`"),
            ("x = { git = \"https://h/x.git\" }", "x=x git https://h/x.git the newest commit"),
            ("[dependencies.x]\ngit = \"g\"\nrev = \"abc\"", "x=x git g rev `abc`"),
            ("my-lib = \"../my-lib\"", "my-lib=my-lib path ../my-lib"),
        ] {
            assert_eq!(deps(line).as_deref(), Ok(want), "{}", line);
        }
        for (line, want) in [
            ("x = { }", "saanru.toml:2: `x` does not say where it comes from; write"),
            ("x = \"^\"", "saanru.toml:2: `^` is no requirement"),
            ("\nx = { git = \"g\", tag = \"a\", branch = \"b\" }", "saanru.toml:3: `tag` and `branch` both"),
            ("x = { git = \"--upload-pack=x\" }", "saanru.toml:2: `--upload-pack=x` is not the address"),
            ("x = { git = \"g\", tag = \"a:b\" }", "saanru.toml:2: `a:b` cannot be the name of a tag"),
            ("My-X = \"1\"", "saanru.toml:2: `My-X` cannot be the name of a package"),
            ("my-x = { package = \"x\", version = \"1\" }", "saanru.toml:2: `mod my-x;` cannot be written for a package"),
            ("npm = \"1\"", "saanru.toml:2: `npm` is a reserved name"),
            ("x = [\"1\"]", "saanru.toml:2: `x` takes a version, a path or a table"),
            ("x = { path = [] }", "saanru.toml:2: `path` takes a string"),
        ] {
            let got = deps(line).unwrap_err();
            assert!(got.starts_with(want), "{}: {}", line, got);
        }
    }

    #[test]
    fn manifest_package_and_link() {
        let m = parse(
            "[package]\nname = \"a\"\ndescription = \"what \\\"it\\\" does\"\nnew = [1, { x = 2 }]\n[link]\nlibs = [\"m\", \"z, q\"]\n[registry]\nurl = \"../r\"\n",
            Path::new("p/saanru.toml"),
        )
        .unwrap();
        assert_eq!((m.name.as_deref(), m.version.as_deref(), m.description.as_deref()), (Some("a"), None, Some("what \"it\" does")));
        assert_eq!((m.link.told().join(" "), m.registry.as_deref(), m.entry_path()), ("links m, z, q".to_string(), Some("../r"), PathBuf::from("p/src/main.snru")));
        assert_eq!(m.requires, Vec::<String>::new());
        let m = parse("[link.linux]\nsources = [\"interop/a.c\"]\n", Path::new("p/saanru.toml")).unwrap();
        assert_eq!(m.requires, ["extern"]);
    }

    #[test]
    fn styles_of_a_package() {
        let of = |text: &str| parse(&format!("[package]\nname = \"p\"\n[ui]\n{}", text), Path::new("p/saanru.toml")).map(|m| m.styles).map_err(|e| e.to_string());
        assert_eq!(of("styles = [\"src/a.css\", \"src/b.css\"]"), Ok(vec![("src/a.css".to_string(), 4), ("src/b.css".to_string(), 4)]));
        assert_eq!(of("styles = [\"src/b.css\"]\ntailwind = \"src/app.css\""), Ok(vec![("src/app.tailwind.css".to_string(), 5), ("src/b.css".to_string(), 4)]));
        for wrong in ["tailwind = [\"a.css\"]", "tailwind = \"a.scss\"", "tailwind = \"/a.css\"", "tailwind = \"a.tailwind.css\""] {
            assert!(of(wrong).unwrap_err().starts_with("saanru.toml:4: `tailwind` takes the CSS file"), "{}", wrong);
        }
        let icons = |text: &str| parse(&format!("[ui]\n{}", text), Path::new("p/saanru.toml")).map(|m| m.icons).map_err(|e| e.to_string());
        assert_eq!(icons("icons = \"src/icons\""), Ok(Some(("src/icons".to_string(), 2))));
        for wrong in ["icons = [\"a\"]", "icons = \"/a\"", "icons = \"\""] {
            assert!(icons(wrong).unwrap_err().starts_with("saanru.toml:2: `icons` takes a folder"), "{}", wrong);
        }
        assert_eq!(of(""), Ok(Vec::new()));
        for wrong in ["styles = \"src/a.css\"", "styles = [\"/a.css\"]", "styles = [\"\"]"] {
            assert!(of(wrong).unwrap_err().starts_with("saanru.toml:4: `styles` takes an array of CSS files"), "{}", wrong);
        }
    }
}
