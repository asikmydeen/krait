//! What packages of Saanru need of npm, PyPI and crates.io. A package lists that in the same
//! files as a project does (`interop/npm/package.json` and its relatives), and `saanru install`
//! adds it to those of the project. So the files of the project and the locks of the native
//! tools always say all that is installed.
//!
//! What a project lists itself stays as it is. `interop/packages.toml` has the rest: what is
//! only there because a package needs it, and goes with that package. The file is part of a
//! package too, where it tells what the package itself needs from what its packages do.

use super::{node, python, rust, Source, INPUTS};
use crate::lsp::{self, Json};
use crate::registry::edit::Section;
use crate::toml::{self, quote, Table, Value};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const RECORD: &str = "interop/packages.toml";
const FORMAT: &str = "1";

/// The files of a package that say what it needs.
pub const FILES: [&str; 4] = [super::NPM, super::PYPI, super::CARGO, RECORD];

/// A package that the project uses, also through others.
pub struct Package {
    pub name: String,
    /// Where it is, unless it is a copy: only there a path on this computer means something.
    pub folder: Option<PathBuf>,
    /// The texts of `FILES`, as far as it has them.
    pub texts: [Option<String>; FILES.len()],
}

/// One requirement, as a file lists it.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    name: String,
    /// The marker of Python, or the `target` of Cargo; empty when it always counts.
    when: String,
    /// The range of npm, the whole line of Python, or the value of Cargo in one spelling.
    text: String,
    line: usize,
}

/// A requirement of the project that came from packages alone.
#[derive(Clone, Debug, PartialEq)]
struct Added {
    source: Source,
    name: String,
    when: String,
    asked: String,
    /// What the native tool made of it in its file.
    written: String,
}

impl Added {
    fn is(&self, source: Source, e: &Entry) -> bool {
        self.source == source && self.name == e.name && self.when == e.when && same(source, &self.written, &e.text)
    }
}

/// What packages ask for under one name.
struct Want {
    name: String,
    when: String,
    /// Each package, and its text.
    by: Vec<(String, String)>,
}

/// What has to change in one source.
#[derive(Default)]
struct Plan {
    add: Vec<(Want, String)>,
    remove: Vec<Added>,
    keep: Vec<Added>,
    notes: Vec<String>,
}

impl Plan {
    fn is_empty(&self) -> bool {
        self.add.is_empty() && self.remove.is_empty()
    }
}

// ---- reading ----

/// A path on this computer in a requirement, however the source writes it.
fn is_local(text: &str) -> bool {
    let drive = text.as_bytes().get(1) == Some(&b':') && text.starts_with(|c: char| c.is_ascii_alphabetic());
    drive || text.starts_with(['.', '/', '\\']) || text.starts_with("~/")
}

/// The requirements in `text`. With `all` also those that somebody who uses the package does
/// not get, such as tools for its development. An error begins with the line.
fn list(source: Source, text: &str, all: bool) -> Result<Vec<Entry>, String> {
    let found = match source {
        Source::Npm => list_npm(text, all),
        Source::Pypi => list_pypi(text, all),
        Source::Rust => list_rust(text, all),
    }?;
    // What somebody else wrote is shown, and goes into files with one requirement in a line.
    match found.iter().find(|e| !all && [&e.when, &e.text].iter().any(|t| t.contains(char::is_control))) {
        Some(e) => Err(format!("{}: `{}` has a control character in it", e.line, e.name)),
        None => Ok(found),
    }
}

fn list_npm(text: &str, all: bool) -> Result<Vec<Entry>, String> {
    let json = lsp::parse(text.trim_start_matches('\u{feff}')).filter(|j| matches!(j, Json::Obj(_))).ok_or("1: it is no object of JSON")?;
    let mut found: Vec<Entry> = Vec::new();
    let sections = ["dependencies", "devDependencies", "optionalDependencies", "peerDependencies"];
    for section in &sections[..if all { 4 } else { 1 }] {
        let Some(Json::Obj(fields)) = json.get(section) else { continue };
        for (name, value) in fields {
            let line = text.lines().position(|l| l.trim_start().starts_with(&format!("\"{name}\""))).map_or(1, |i| i + 1);
            let odd = |c: char| !c.is_ascii_alphanumeric() && !"@/._~-".contains(c);
            let (Some(value), false) = (value.as_str(), name.is_empty() || name.starts_with(['-', '.']) || name.contains(odd)) else {
                return Err(format!("{line}: `{}` is no dependency of npm", name.escape_debug()));
            };
            if !found.iter().any(|e| e.name == *name) {
                found.push(Entry { name: name.clone(), when: String::new(), text: if value.trim().is_empty() { "*" } else { value.trim() }.to_string(), line });
            }
        }
    }
    Ok(found)
}

/// The requirement in a line of pip: without its comment, and without the options at its end.
fn requirement(line: &str) -> &str {
    let line = if line.trim_start().starts_with('#') { "" } else { line };
    let line = line.split(" #").next().unwrap_or_default();
    line.split(" --").next().unwrap_or_default().trim()
}

/// The lines of a file of pip with where they begin and end. One that ends with `\` goes on.
fn lines(text: &str) -> Vec<(usize, std::ops::Range<usize>, String)> {
    let mut found: Vec<(usize, std::ops::Range<usize>, String)> = Vec::new();
    let (mut at, mut open) = (0, false);
    for (i, line) in text.split_inclusive('\n').enumerate() {
        let bare = line.trim_end().replace('\t', " ");
        let (part, more) = bare.strip_suffix('\\').map_or((bare.as_str(), false), |p| (p, true));
        match found.last_mut().filter(|_| open) {
            Some((_, range, whole)) => {
                range.end = at + line.len();
                whole.push_str(part);
            }
            None => found.push((i + 1, at..at + line.len(), part.to_string())),
        }
        at += line.len();
        open = more;
    }
    found
}

fn list_pypi(text: &str, all: bool) -> Result<Vec<Entry>, String> {
    let mut found = Vec::new();
    for (line, _, whole) in lines(text.trim_start_matches('\u{feff}')) {
        let text = requirement(&whole);
        if text.starts_with('-') {
            let word = text.split([' ', '=']).next().unwrap_or(text);
            let loads = ["-r", "-c", "-e", "--requirement", "--constraint", "--editable"].iter().any(|o| word == *o || o.len() == 2 && word.starts_with(o));
            if loads && !all {
                return Err(format!("{line}: `{text}` is not for a package; write the requirements themselves"));
            }
            continue;
        }
        if text.is_empty() {
            continue;
        }
        let direct = text.split_once('@').map(|(_, url)| url.trim());
        // A `;` can be part of an address.
        let marker = if direct.is_some() || text.contains("://") { text.split_once(" ;") } else { text.split_once(';') };
        let when: String = marker.map_or("", |(_, m)| m).split_whitespace().collect::<String>().replace('\'', "\"");
        let nameless = direct.is_none() && (text.contains(['/', '\\']) || [".whl", ".zip", ".tar.gz"].iter().any(|end| text.ends_with(end)));
        let name = python::distribution(text);
        if (name.is_empty() || nameless && !text.ends_with(".whl") || nameless && text.contains("://")) && !all {
            return Err(format!("{line}: `{text}` does not say its name; write `NAME @ ADDRESS`"));
        }
        found.push(Entry { name, when, text: text.to_string(), line });
    }
    Ok(found)
}

fn list_rust(text: &str, all: bool) -> Result<Vec<Entry>, String> {
    let doc = toml::parse(text).map_err(|e| format!("{}: {}", e.line, e.msg))?;
    let mut tables: Vec<(&str, &Table)> = Vec::new();
    tables.extend(doc.root.get("dependencies").and_then(|e| e.value.table()).map(|t| ("", t)));
    for target in doc.root.get("target").and_then(|e| e.value.table()).into_iter().flat_map(|t| &t.entries) {
        let deps = target.value.table().and_then(|t| t.get("dependencies")).and_then(|e| e.value.table());
        tables.extend(deps.map(|t| (target.key.as_str(), t)));
    }
    let mut found = Vec::new();
    for (when, table) in tables {
        for e in &table.entries {
            let wrong = |why: &str| format!("{}: `{}` {why}", e.line, e.key.escape_debug());
            if e.key.is_empty() || e.key.contains(|c: char| !c.is_ascii_alphanumeric() && !"_-".contains(c)) {
                return Err(wrong("is no name of a crate"));
            }
            let c = Crate::read(&e.value).ok_or_else(|| wrong("is no dependency of Cargo"))?;
            if !all && c.get("workspace").is_some() {
                return Err(wrong("asks for the one of a workspace, which others do not have; write its version"));
            }
            // Nothing can turn an optional one on.
            if all || c.get("optional") != Some("true") {
                found.push(Entry { name: e.key.clone(), when: when.to_string(), text: c.to_string(), line: e.line });
            }
        }
    }
    Ok(found)
}

/// A dependency of Cargo.
#[derive(Clone, Debug, PartialEq)]
struct Crate {
    /// All keys but the two below, sorted. A `version` is there also when it stands alone.
    keys: Vec<(String, String)>,
    features: Vec<String>,
    default: bool,
}

/// The keys of Cargo that are no strings.
const SWITCHES: [&str; 3] = ["optional", "workspace", "public"];

impl Crate {
    fn read(value: &Value) -> Option<Crate> {
        let mut c = Crate { keys: Vec::new(), features: Vec::new(), default: true };
        match value {
            Value::Text(version) => c.keys.push(("version".to_string(), version.clone())),
            Value::List(_) => return None,
            Value::Table(t) => {
                for e in &t.entries {
                    match (e.key.as_str(), &e.value) {
                        ("features", Value::List(all)) => c.features = all.iter().map(|v| v.text().map(str::to_string)).collect::<Option<_>>()?,
                        ("default-features" | "default_features", v) => c.default = v.text()? != "false",
                        (key, v) => c.keys.push((key.to_string(), v.text()?.to_string())),
                    }
                }
            }
        }
        c.keys.sort();
        c.features.sort();
        c.features.dedup();
        Some(c)
    }

    fn parse(text: &str) -> Option<Crate> {
        Crate::read(&toml::parse(&format!("x = {text}")).ok()?.root.get("x")?.value)
    }

    fn get(&self, key: &str) -> Option<&str> {
        self.keys.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    fn set(&mut self, key: &str, value: String) {
        match self.keys.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => {
                self.keys.push((key.to_string(), value));
                self.keys.sort();
            }
        }
    }
}

impl std::fmt::Display for Crate {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        if let ([(key, version)], [], true) = (&self.keys[..], &self.features[..], self.default) {
            if key == "version" {
                return f.write_str(&quote(version));
            }
        }
        let mut parts: Vec<String> = self.keys.iter().map(|(k, v)| format!("{k} = {}", if SWITCHES.contains(&k.as_str()) { v.clone() } else { quote(v) })).collect();
        if !self.default {
            parts.push("default-features = false".to_string());
        }
        if !self.features.is_empty() {
            parts.push(format!("features = [{}]", self.features.iter().map(|x| quote(x)).collect::<Vec<_>>().join(", ")));
        }
        write!(f, "{{ {} }}", parts.join(", "))
    }
}

/// Whether two texts of one source ask for the same.
fn same(source: Source, a: &str, b: &str) -> bool {
    let plain = |t: &str| match source {
        Source::Pypi => {
            let name = t.find(|c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c)).unwrap_or(t.len());
            let rest: String = t[name..].split_whitespace().collect();
            python::distribution(t) + &rest.replace('\'', "\"")
        }
        _ => t.to_string(),
    };
    a == b || plain(a) == plain(b)
}

/// A requirement as a message shows it.
fn shown(source: Source, name: &str, when: &str, text: &str) -> String {
    match source {
        Source::Npm => format!("{name}@{text}"),
        Source::Pypi => text.to_string(),
        Source::Rust if when.is_empty() => format!("{name} = {text}"),
        Source::Rust => format!("{name} = {text} for {when}"),
    }
}

// ---- what only works on one computer ----

/// The path in a requirement that leads to a file on this computer, and what comes before
/// and after it.
fn local(source: Source, text: &str) -> Option<(String, String, String)> {
    let parts = |before: &str, path: &str, after: &str| Some((before.to_string(), path.to_string(), after.to_string()));
    match source {
        Source::Npm => match text.split_once(':') {
            Some((kind @ ("file" | "link" | "portal" | "workspace" | "git+file"), path)) => parts(&format!("{kind}:"), path, ""),
            _ if is_local(text) => parts("file:", text, ""),
            _ => None,
        },
        Source::Pypi => {
            let (before, address) = text.split_once('@').map_or(("", text), |(_, url)| (&text[..text.len() - url.len()], url));
            let (address, after) = address.split_once(" ;").map_or((address, ""), |(a, _)| (a, &address[a.len()..]));
            let path = address.trim();
            let is_file = path.starts_with("file:") || path.starts_with("git+file:") || is_local(path) || before.is_empty() && !path.contains("://") && (path.contains(['/', '\\']) || path.ends_with(".whl"));
            if is_file { parts(before, path, after) } else { None }
        }
        Source::Rust => {
            let c = Crate::parse(text)?;
            let git = c.get("git").filter(|g| g.starts_with("file:") || is_local(g));
            c.get("path").or(git).and_then(|path| parts("", path, ""))
        }
    }
}

fn no_file(source: Source, e: &Entry, path: &str) -> String {
    let file = source.file();
    let (place, add) = match source {
        Source::Npm => ("npm", format!("saanru install npm {}@VERSION", e.name)),
        Source::Pypi => ("PyPI", format!("saanru install pypi {}==VERSION", e.name)),
        Source::Rust => ("crates.io", format!("saanru install rust {}@VERSION", e.name)),
    };
    format!("{file}:{}: `{}` comes from {path}, which is only on this computer; publish it to {place} or a git repository, then ask for that, as in `{add}`", e.line, e.name)
}

/// The requirement for a project in `root`. A path of a package that is in a folder leads
/// there from the project too.
fn portable(source: Source, e: &Entry, folder: Option<&Path>, root: &Path) -> Result<String, String> {
    let Some((before, path, after)) = local(source, &e.text) else { return Ok(e.text.clone()) };
    let (Some(folder), false) = (folder, path.contains("://") || path.starts_with('~') || before == "workspace:") else {
        return Err(no_file(source, e, &path));
    };
    // pip starts in the project, the others next to their file.
    let from = |root: &Path| if source == Source::Pypi { root.to_path_buf() } else { root.join(source.file()).parent().unwrap_or(root).to_path_buf() };
    let plain = path.strip_prefix("file:").unwrap_or(&path);
    let full = from(folder).join(plain);
    let there = full.canonicalize().map_err(|_| format!("{}:{}: `{}` should be in {}, where there is nothing", source.file(), e.line, e.name, full.display()))?;
    let mut path = crate::lock::relative(&from(root), &there)?;
    if !path.starts_with("../") && path != ".." {
        path.insert_str(0, "./");
    }
    Ok(match source {
        // An address of a file has no relative path.
        Source::Pypi if !before.is_empty() => format!("{before}file://{}{after}", there.display()),
        Source::Rust => {
            let mut c = Crate::parse(&e.text).ok_or("internal: a crate that is none")?;
            c.set("path", path);
            c.to_string()
        }
        _ => format!("{before}{path}{after}"),
    })
}

/// Refuses what would not work for somebody else, for `saanru publish`, and says what others
/// do not get. `texts` are those of `FILES` as they are published.
pub fn publishable(texts: &[Option<String>; FILES.len()], adapters: Option<&str>) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    for source in Source::ALL {
        let Some(text) = &texts[source as usize] else { continue };
        let file = source.file();
        for e in list(source, text, false).map_err(|e| format!("{file}:{e}"))? {
            if let Some((_, path, _)) = local(source, &e.text) {
                return Err(no_file(source, &e, &path));
            }
        }
        match source {
            Source::Npm => {}
            Source::Pypi => {
                let options = lines(text).into_iter().filter(|(_, _, l)| l.trim_start().starts_with('-'));
                notes.extend(options.map(|(n, _, l)| format!("{file}:{n}: `{}` stays here: who uses the package has options of pip of their own", l.trim())));
            }
            Source::Rust => {
                let doc = toml::parse(text).map_err(|e| format!("{file}:{}: {}", e.line, e.msg))?;
                let own = ["patch", "replace"].into_iter().filter_map(|k| doc.root.get(k));
                notes.extend(own.map(|e| format!("{file}:{}: `[{}]` stays here: Cargo only looks at that of the project which uses the package", e.line, e.key)));
            }
        }
    }
    if adapters.is_some_and(rust::has_adapters) {
        notes.push("interop/rust/src/lib.rs has code, which programs that use the package do not get; put it into a `.snru` file, between the braces of an `extern rust fn`".to_string());
    }
    Ok(notes)
}

// ---- what came from packages ----

fn parse_record(text: &str) -> Result<Vec<Added>, String> {
    let doc = toml::parse(text).map_err(|e| format!("{}: {}", e.line, e.msg))?;
    if doc.root.get("version").and_then(|e| e.value.text()) != Some(FORMAT) {
        return Err(format!("1: it has another format than {FORMAT}, which this Saanru writes"));
    }
    let mut all = Vec::new();
    for source in Source::ALL {
        let Some(Value::List(tables)) = doc.root.get(source.name()).map(|e| &e.value) else { continue };
        for t in tables.iter().filter_map(Value::table) {
            let get = |key: &str| t.get(key).and_then(|e| e.value.text()).map(str::to_string);
            let (Some(name), Some(asked)) = (get("name"), get("asked")) else { return Err(format!("1: a package of {} has no `name` or no `asked`", source.name())) };
            all.push(Added { source, when: get("when").unwrap_or_default(), written: get("written").unwrap_or_else(|| asked.clone()), name, asked });
        }
    }
    Ok(all)
}

fn record(root: &Path) -> Result<Vec<Added>, String> {
    let Some(text) = read(root, RECORD)? else { return Ok(Vec::new()) };
    parse_record(&text).map_err(|e| format!("{RECORD}:{e}; delete it, and what it lists counts as your own"))
}

fn write_record(root: &Path, all: &[Added]) -> Result<(), String> {
    let path = root.join(RECORD);
    if all.is_empty() {
        return match fs::remove_file(&path) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(format!("cannot remove {}: {e}", path.display())),
            _ => Ok(()),
        };
    }
    let mut out = format!(
        "# `saanru install` writes this file. Commit it, and do not edit it. What it lists is in\n\
         # the files next to it because packages of Saanru need it, and goes when they do.\nversion = {FORMAT}\n"
    );
    for a in all {
        out.push_str(&format!("\n[[{}]]\nname = {}\n", a.source.name(), quote(&a.name)));
        if !a.when.is_empty() {
            out.push_str(&format!("when = {}\n", quote(&a.when)));
        }
        out.push_str(&format!("asked = {}\n", quote(&a.asked)));
        if a.written != a.asked {
            out.push_str(&format!("written = {}\n", quote(&a.written)));
        }
    }
    if fs::read_to_string(&path).is_ok_and(|have| have == out) {
        return Ok(());
    }
    fs::write(&path, out).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// Makes `name` a requirement of the user, who has just asked for it.
pub fn adopt(root: &Path, source: Source, spec: &str) -> Result<(), String> {
    let name = match source {
        Source::Pypi => python::distribution(spec),
        // The name can begin with `@`.
        _ => spec[..spec.char_indices().skip(1).find(|(_, c)| *c == '@').map_or(spec.len(), |(i, _)| i)].to_string(),
    };
    let mut all = record(root)?;
    let before = all.len();
    all.retain(|a| a.source != source || a.name != name);
    if all.len() < before { write_record(root, &all) } else { Ok(()) }
}

// ---- choosing ----

fn read(root: &Path, file: &str) -> Result<Option<String>, String> {
    match fs::read_to_string(root.join(file)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", root.join(file).display())),
    }
}

fn wants(source: Source, root: &Path, packages: &[Package]) -> Result<Vec<Want>, String> {
    let mut all: Vec<Want> = Vec::new();
    for p in packages {
        let Some(text) = &p.texts[source as usize] else { continue };
        let of = |e: String| format!("the package `{}` is refused: {e}", p.name);
        // What its own packages need comes with them.
        let others = p.texts[FILES.len() - 1].as_deref().and_then(|t| parse_record(t).ok()).unwrap_or_default();
        for e in list(source, text, false).map_err(|e| of(format!("{}:{e}", source.file())))? {
            if others.iter().any(|a| a.is(source, &e)) {
                continue;
            }
            let by = (p.name.clone(), portable(source, &e, p.folder.as_deref(), root).map_err(of)?);
            // pip takes several lines for one name.
            let known = |w: &&mut Want| w.name == e.name && w.when == e.when && (source != Source::Pypi || same(source, &w.by[0].1, &by.1));
            match all.iter_mut().find(known) {
                Some(w) => w.by.push(by),
                None => all.push(Want { name: e.name, when: e.when, by: vec![by] }),
            }
        }
    }
    Ok(all)
}

/// The comparators of a range of npm, for each `||` in it. `None` for what is no range.
fn ranges(text: &str) -> Option<Vec<String>> {
    if text.contains([':', '/', '@']) {
        return None;
    }
    let one = |part: &str| {
        let words: Vec<&str> = part.split_whitespace().collect();
        if let [from, "-", to] = words[..] {
            return Some(format!(">={from} <={to}"));
        }
        let good = |w: &&str| w.trim_start_matches(['^', '~', '<', '>', '=', 'v']).starts_with(|c: char| c.is_ascii_digit() || "*xX".contains(c)) || w.chars().all(|c| "^~<>=".contains(c));
        words.iter().all(good).then(|| words.join(" ")).map(|w| if w == "*" { String::new() } else { w })
    };
    text.split("||").map(one).collect()
}

/// One text that says what all of `texts` do. `None` if there is none.
fn together(source: Source, texts: &[&str]) -> Option<String> {
    let first = texts.first()?.to_string();
    if texts.iter().all(|t| same(source, t, &first)) {
        return Some(first);
    }
    match source {
        Source::Pypi => None,
        Source::Npm => {
            let mut all = vec![String::new()];
            for t in texts {
                let more = ranges(t)?;
                all = all.iter().flat_map(|a| more.iter().map(move |b| both(a, b, " "))).collect();
            }
            all.dedup();
            Some(all.iter().map(|r| if r.is_empty() { "*" } else { r }).collect::<Vec<_>>().join(" || "))
        }
        Source::Rust => {
            let mut c = Crate::parse(&first)?;
            for t in &texts[1..] {
                let o = Crate::parse(t)?;
                let rest = |c: &Crate| c.keys.iter().filter(|(k, _)| k != "version").cloned().collect::<Vec<_>>();
                if rest(&c) != rest(&o) {
                    return None;
                }
                match (c.get("version").map(str::to_string), o.get("version")) {
                    // Cargo refuses `*` next to another one.
                    (Some(a), Some(b)) => c.set("version", if a == "*" { b.to_string() } else if b == "*" { a } else { both(&a, b, ", ") }),
                    (None, Some(b)) => c.set("version", b.to_string()),
                    _ => {}
                }
                c.features.extend(o.features);
                c.default |= o.default;
            }
            c.features.sort();
            c.features.dedup();
            Some(c.to_string())
        }
    }
}

/// Two lists of comparators as one, without what is in both.
fn both(a: &str, b: &str, between: &str) -> String {
    let parts = |t: &str| t.split(between).map(str::to_string).filter(|p| !p.is_empty()).collect::<Vec<_>>();
    // `> 1` is one comparator in two words.
    let apart = |t: &str| !t.split(between).any(|w| w.chars().all(|c| "^~<>=".contains(c)));
    if a.is_empty() || b.is_empty() || a == b || !apart(a) || !apart(b) {
        return if a == b { a.to_string() } else { [a, b].into_iter().filter(|t| !t.is_empty()).collect::<Vec<_>>().join(between) };
    }
    let mut all = parts(a);
    for p in parts(b) {
        if !all.contains(&p) {
            all.push(p);
        }
    }
    all.join(between)
}

fn plan(source: Source, root: &Path, packages: &[Package], record: &[Added]) -> Result<Plan, String> {
    let wants = wants(source, root, packages)?;
    let mut plan = Plan::default();
    if wants.is_empty() && !record.iter().any(|a| a.source == source) {
        return Ok(plan);
    }
    let have = match read(root, source.file())? {
        Some(text) => list(source, &text, true).map_err(|e| format!("{}:{e}", source.file()))?,
        None => Vec::new(),
    };
    let ours: Vec<&Added> = record.iter().filter(|a| have.iter().any(|e| a.is(source, e))).collect();
    let own: Vec<&Entry> = have.iter().filter(|e| !ours.iter().any(|a| a.is(source, e))).collect();
    for w in wants {
        // One that counts everywhere counts there too.
        if let Some(e) = own.iter().find(|e| e.name == w.name && (e.when.is_empty() || e.when == w.when)) {
            for (package, text) in w.by.iter().filter(|(_, t)| !same(source, t, &e.text)) {
                let (asks, has) = (shown(source, &w.name, &w.when, text), shown(source, &e.name, &e.when, &e.text));
                plan.notes.push(format!("`{package}` asks for {asks} and this project has {has}; it gets the one of the project"));
            }
            continue;
        }
        let texts: Vec<&str> = w.by.iter().map(|(_, t)| t.as_str()).collect();
        let Some(text) = together(source, &texts) else {
            let all: Vec<String> = w.by.iter().map(|(p, t)| format!("\n  `{p}` asks for {}", shown(source, &w.name, &w.when, t))).collect();
            return Err(format!("nothing suits everybody who needs `{}`; choose one yourself with `saanru install {} ...`:{}", w.name, source.name(), all.concat()));
        };
        match ours.iter().find(|a| a.name == w.name && a.when == w.when && same(source, &a.asked, &text)) {
            Some(a) => plan.keep.push((*a).clone()),
            None => plan.add.push((w, text)),
        }
    }
    let replaced = |a: &Added| source != Source::Pypi && plan.add.iter().any(|(w, _)| w.name == a.name && w.when == a.when);
    plan.remove = ours.iter().filter(|a| !plan.keep.contains(a) && !replaced(a)).map(|a| (*a).clone()).collect();
    Ok(plan)
}

// ---- changing ----

/// What the files were before a change, and which folders were not there.
#[derive(Default)]
struct Before {
    files: Vec<(PathBuf, Option<Vec<u8>>)>,
    new: Vec<PathBuf>,
}

impl Before {
    fn of(root: &Path) -> Result<Before, String> {
        let mut files = Vec::new();
        for file in INPUTS.iter().map(|(_, file)| *file).chain([RECORD, "interop/npm/.gitignore", "interop/rust/.gitignore"]) {
            let path = root.join(file);
            let bytes = match fs::read(&path) {
                Ok(bytes) => Some(bytes),
                Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => None,
                Err(e) => return Err(format!("cannot read {}: {e}", path.display())),
            };
            files.push((path, bytes));
        }
        let folders = ["interop", "interop/npm", "interop/npm/node_modules", "interop/python", "interop/rust", "interop/rust/target", "interop/rust/src", ".saanru/python", ".saanru/rust"];
        Ok(Before { files, new: folders.iter().map(|d| root.join(d)).filter(|d| !d.exists()).collect() })
    }

    fn put_back(&self) -> Result<(), String> {
        for (path, bytes) in &self.files {
            if fs::read(path).ok() == *bytes {
                continue;
            }
            let done = match bytes {
                Some(bytes) => fs::create_dir_all(path.parent().unwrap_or(path)).and_then(|_| fs::write(path, bytes)),
                None => fs::remove_file(path),
            };
            done.map_err(|e| format!("cannot put back {}: {e}", path.display()))?;
        }
        for dir in &self.new {
            let _ = fs::remove_dir_all(dir);
        }
        Ok(())
    }
}

/// What was done, for as long as something else can still go wrong.
#[derive(Default)]
pub struct Done {
    root: PathBuf,
    before: Before,
    /// Where the native tool has done its work.
    changed: Vec<Source>,
    /// What to say about it, once all of it has worked.
    notes: Vec<String>,
    lines: Vec<String>,
    /// What is only listed by the project, and still has to be installed.
    rest: Vec<Source>,
    alone: Option<fs::File>,
}

impl Done {
    pub fn report(&self) {
        self.notes.iter().for_each(|n| eprintln!("note: {n}"));
        self.lines.iter().for_each(|l| println!("{l}"));
    }

    /// Installs what the project lists of the sources in which nothing changed. That one of
    /// them does not work is no reason to leave out the others.
    pub fn restore(&self) -> Result<(), String> {
        let root = &self.root;
        let mut errors = Vec::new();
        for source in &self.rest {
            match source.tool(root).and_then(|_| super::restore(*source, root, false)) {
                Ok(()) => println!("restored {} packages in {}", source.name(), root.display()),
                Err(e) => errors.push(e),
            }
        }
        if errors.is_empty() { Ok(()) } else { Err(errors.join("\nerror: ")) }
    }

    /// Puts back the files, and what they list. Gives the error that was the reason.
    pub fn undo(&self, error: String) -> String {
        if let Err(e) = self.before.put_back() {
            return format!("{error}\n{e}");
        }
        for source in self.changed.iter().filter(|s| self.root.join(s.file()).is_file()) {
            if let Err(e) = super::restore(*source, &self.root, false) {
                return format!("{error}\n{e}\nthe files are as they were; `saanru install {}` installs what they list", source.name());
            }
        }
        error
    }
}

/// Gives the project in `root` what `packages`, which are all that it uses, need of the three
/// sources, and takes away what none of them needs any more. With `all`, `Done::restore` is to
/// install what the project lists itself.
pub fn settle(root: &Path, packages: &[Package], all: bool, offline: bool) -> Result<Done, String> {
    let root = &root.canonicalize().map_err(|e| format!("cannot find {}: {e}", root.display()))?;
    let restores = |source: Source| all && root.join(source.file()).is_file();
    let mut done = Done { root: root.clone(), ..Done::default() };
    let asked = packages.iter().any(|p| p.texts.iter().any(Option::is_some));
    if !asked && !root.join(RECORD).is_file() && !Source::ALL.into_iter().any(restores) {
        return Ok(done);
    }
    done.alone = Some(super::alone(root)?);
    let record = record(root)?;
    let mut plans = Vec::new();
    for source in Source::ALL {
        plans.push((source, plan(source, root, packages, &record)?));
    }
    let busy: Vec<Source> = plans.iter().filter(|(_, p)| !p.is_empty()).map(|(s, _)| *s).collect();
    let rest: Vec<Source> = Source::ALL.into_iter().filter(|s| restores(*s) && !busy.contains(s)).collect();
    for (_, p) in &mut plans {
        done.notes.append(&mut p.notes);
    }
    if offline {
        if !busy.is_empty() || !rest.is_empty() {
            let names: Vec<&str> = busy.iter().chain(&rest).map(|s| s.place()).collect();
            done.notes.push(format!("packages of {} were left out, because they need the network; run `saanru install` without `--offline`", names.join(" and ")));
        }
        return Ok(done);
    }
    done.rest = rest;
    if busy.is_empty() && record.len() == plans.iter().map(|(_, p)| p.keep.len()).sum::<usize>() {
        return Ok(done);
    }
    for source in &busy {
        source.tool(root)?;
    }
    done.before = Before::of(root)?;
    let result = (|| {
        let mut now = Vec::new();
        for (source, plan) in &plans {
            if !plan.is_empty() {
                change(*source, root, plan).map_err(|e| who_asked(*source, plan, e))?;
                done.changed.push(*source);
                done.lines.push(line(*source, plan));
            }
            now.extend(plan.keep.iter().cloned());
            let written = match read(root, source.file())? {
                Some(text) if !plan.add.is_empty() => list(*source, &text, true).map_err(|e| format!("{}:{e}", source.file()))?,
                _ => Vec::new(),
            };
            for (w, text) in &plan.add {
                let is = |e: &&Entry| e.name == w.name && e.when == w.when && (*source != Source::Pypi || same(*source, &e.text, text));
                let written = written.iter().find(is).ok_or_else(|| format!("{} does not have `{}` after it was installed", source.file(), w.name))?;
                now.push(Added { source: *source, name: w.name.clone(), when: w.when.clone(), asked: text.clone(), written: written.text.clone() });
            }
        }
        now.sort_by(|a, b| (a.source as usize, &a.name, &a.when, &a.asked).cmp(&(b.source as usize, &b.name, &b.when, &b.asked)));
        write_record(root, &now)?;
        for (source, _) in plans.iter().filter(|(_, p)| !p.remove.is_empty()) {
            tidy(*source, root)?;
        }
        Ok(())
    })();
    match result {
        Ok(()) => Ok(done),
        Err(e) => Err(done.undo(e)),
    }
}

/// The message of a native tool says which version it wants, and not for whom.
fn who_asked(source: Source, plan: &Plan, error: String) -> String {
    let asks = plan.add.iter().flat_map(|(w, _)| w.by.iter().map(|(p, t)| format!("\n  `{p}` asks for {}", shown(source, &w.name, &w.when, t))));
    let asks: String = asks.collect();
    if asks.is_empty() { error } else { format!("{error}\nnothing was changed; what the packages need of {} and this project did not have:{asks}", source.place()) }
}

fn line(source: Source, plan: &Plan) -> String {
    let mut parts = Vec::new();
    let add = plan.add.iter().map(|(w, text)| {
        let mut by: Vec<&str> = Vec::new();
        w.by.iter().for_each(|(p, _)| if !by.contains(&p.as_str()) { by.push(p) });
        format!("{} (for {})", shown(source, &w.name, &w.when, text), by.join(", "))
    });
    let remove = plan.remove.iter().map(|a| if source == Source::Rust { a.name.clone() } else { shown(source, &a.name, &a.when, &a.written) });
    for (what, all) in [("added", add.collect::<Vec<_>>()), ("removed", remove.collect())] {
        if !all.is_empty() {
            parts.push(format!("{what} {}", all.join(", ")));
        }
    }
    format!("{}: {}", source.name(), parts.join("; "))
}

fn change(source: Source, root: &Path, plan: &Plan) -> Result<(), String> {
    match source {
        Source::Npm => {
            let add: Vec<String> = plan.add.iter().map(|(w, text)| format!("{}@{text}", w.name)).collect();
            let remove: Vec<String> = plan.remove.iter().map(|a| a.name.clone()).collect();
            node::change(root, &add, &remove)
        }
        Source::Pypi => {
            let old = read(root, source.file())?.unwrap_or_default();
            let mut new = old.clone();
            for (_, range, whole) in lines(&old).into_iter().rev() {
                let text = requirement(&whole);
                if !text.is_empty() && plan.remove.iter().any(|a| same(source, &a.written, text)) {
                    new.replace_range(range, "");
                }
            }
            for (_, text) in &plan.add {
                if !new.is_empty() && !new.ends_with('\n') {
                    new.push('\n');
                }
                new.push_str(text);
                new.push('\n');
            }
            let left = list(source, &new, true)?;
            let mut gone: Vec<String> = plan.remove.iter().map(|a| a.name.clone()).filter(|n| !left.iter().any(|e| e.name == *n)).collect();
            gone.dedup();
            python::change(root, &new, &gone)
        }
        Source::Rust => rust::replace(root, |old| {
            let mut text = old.to_string();
            for a in &plan.remove {
                text = in_section(&a.when, |s| s.remove(&text, &a.name))?;
            }
            for (w, value) in &plan.add {
                text = in_section(&w.when, |s| s.set(&text, &w.name, value))?;
            }
            Ok(text)
        }),
    }
}

fn in_section<T>(when: &str, run: impl FnOnce(&Section) -> T) -> T {
    let all = ["target", when, "dependencies"];
    run(&Section { file: super::CARGO, path: if when.is_empty() { &all[2..] } else { &all } })
}

/// Takes away the files of a source that say nothing any more, and were made for packages.
fn tidy(source: Source, root: &Path) -> Result<(), String> {
    let file = root.join(source.file());
    let dir = file.parent().unwrap_or(root);
    let text = read(root, source.file())?.unwrap_or_default();
    let (blank, files, folders): (bool, &[&str], &[&str]) = match source {
        Source::Npm => {
            let no_dependency = |(k, v): &(String, Json)| k == "private" || k == "dependencies" && matches!(v, Json::Obj(all) if all.is_empty());
            let blank = matches!(lsp::parse(&text), Some(Json::Obj(all)) if all.iter().all(no_dependency));
            (blank, &["package.json", "package-lock.json"], &["interop/npm/node_modules"])
        }
        Source::Pypi => (text.trim().is_empty(), &["requirements.txt"], &[".saanru/python"]),
        Source::Rust => (rust::is_blank(dir), &["Cargo.toml", "Cargo.lock", "saanru.rs", "src/lib.rs"], &["interop/rust/target", ".saanru/rust"]),
    };
    if !blank {
        return Ok(());
    }
    for file in files.iter().map(|f| dir.join(f)) {
        match fs::remove_file(&file) {
            Err(e) if e.kind() != ErrorKind::NotFound => return Err(format!("cannot remove {}: {e}", file.display())),
            _ => {}
        }
    }
    let ignore = dir.join(".gitignore");
    if fs::read_to_string(&ignore).is_ok_and(|text| text == source.ignored()) {
        let _ = fs::remove_file(&ignore);
    }
    // Only what others put there keeps the rest.
    folders.iter().for_each(|d| drop(fs::remove_dir_all(root.join(d))));
    [dir.join("src"), dir.to_path_buf(), root.join("interop")].iter().for_each(|d| drop(fs::remove_dir(d)));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all(source: Source, text: &str) -> Vec<(String, String, String)> {
        list(source, text, false).unwrap().into_iter().map(|e| (e.name, e.when, e.text)).collect()
    }

    #[test]
    fn needs_are_read() {
        let s = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        let npm = "{\n  \"dependencies\": { \"@a/b\": \"^1\" },\n  \"devDependencies\": { \"tool\": \"1\" }\n}";
        assert_eq!(all(Source::Npm, npm), [s("@a/b", "", "^1")]);
        assert_eq!(list(Source::Npm, npm, true).unwrap().len(), 2);
        let pip = "# x\nNum_Py >= 1.2 , <2  # why\nuvicorn[standard]==1 ; python_version < '3.9'\n\nhashed==1 \\\n\t--hash=sha256:00\n--index-url https://x\nd @ https://h/d.zip#a=b\n";
        assert_eq!(all(Source::Pypi, pip), [
            s("num-py", "", "Num_Py >= 1.2 , <2"), s("uvicorn", "python_version<\"3.9\"", "uvicorn[standard]==1 ; python_version < '3.9'"),
            s("hashed", "", "hashed==1"), s("d", "", "d @ https://h/d.zip#a=b"),
        ]);
        let cargo = "[dependencies]\na = \"1\"\nb = { package = \"c\", version = \"1\", features = [\"y\", \"x\"], default-features = false }\noff = { version = \"1\", optional = true }\n[dependencies.g]\ngit = \"https://h/g\"\nbranch = \"m\"\n[target.'cfg(unix)'.dependencies]\nl = \"0.2\"\n";
        assert_eq!(all(Source::Rust, cargo), [
            s("a", "", "\"1\""), s("b", "", "{ package = \"c\", version = \"1\", default-features = false, features = [\"x\", \"y\"] }"),
            s("g", "", "{ branch = \"m\", git = \"https://h/g\" }"), s("l", "cfg(unix)", "\"0.2\""),
        ]);
        for (source, text, line) in [
            (Source::Npm, "[]", "1: "), (Source::Npm, "{\n\"dependencies\": {\n\"--global\": \"1\"}}", "3: "), (Source::Npm, "{\"dependencies\": {\"x\": 1}}", "1: "),
            (Source::Pypi, "a\n-r more.txt\n", "2: "), (Source::Pypi, "-e ./x\n", "1: "), (Source::Pypi, "https://h/x.whl\n", "1: "), (Source::Pypi, "./dir\n", "1: "),
            (Source::Pypi, "a==1\u{1b}[31m\n", "1: "), (Source::Rust, "[dependencies]\nx = [\"1\"]\n", "2: "), (Source::Rust, "[dependencies]\nx = { workspace = true }\n", "2: "),
        ] {
            let e = list(source, text, false).unwrap_err();
            assert!(e.starts_with(line), "{text:?}: {e}");
        }
    }

    #[test]
    fn needs_of_two_packages() {
        for (source, texts, want) in [
            (Source::Npm, ["^3", "^3"], Some("^3")),
            (Source::Npm, ["^3", "^3.10"], Some("^3 ^3.10")),
            (Source::Npm, ["*", "^3.10"], Some("^3.10")),
            (Source::Npm, ["1 - 2", "^1 || ^2"], Some(">=1 <=2 ^1 || >=1 <=2 ^2")),
            (Source::Npm, ["> 1", "< 3"], Some("> 1 < 3")),
            (Source::Npm, ["^3", "github:a/b"], None),
            (Source::Npm, ["^3", "latest"], None),
            (Source::Rust, ["\"1\"", "{ version = \"1\", features = [\"b\"] }"], Some("{ version = \"1\", features = [\"b\"] }")),
            (Source::Rust, ["{ version = \"1\", features = [\"b\"], default-features = false }", "{ version = \"1.2\", features = [\"a\"] , default-features = false }"],
                Some("{ version = \"1, 1.2\", default-features = false, features = [\"a\", \"b\"] }")),
            (Source::Rust, ["{ version = \"*\", default-features = false }", "\"2\""], Some("\"2\"")),
            (Source::Rust, ["{ git = \"https://h/x\" }", "\"2\""], None),
            (Source::Rust, ["{ package = \"y\", version = \"1\" }", "\"1\""], None),
        ] {
            assert_eq!(together(source, &texts).as_deref(), want, "{texts:?}");
        }
        assert!(same(Source::Pypi, "Num_Py>=1; a<'2'", "num-py >= 1 ; a < \"2\""));
        assert!(!same(Source::Pypi, "a[x]>=1", "a>=1"));
    }

    #[test]
    fn needs_that_stay_on_this_computer() {
        for (source, text, is) in [
            (Source::Npm, "file:../x", true), (Source::Npm, "../x", true), (Source::Npm, "/x.tgz", true), (Source::Npm, "~/x", true), (Source::Npm, "C:\\x", true),
            (Source::Npm, "workspace:*", true), (Source::Npm, "~1.2", false), (Source::Npm, "github:a/b", false), (Source::Npm, "a/b", false), (Source::Npm, "npm:y@1", false),
            (Source::Npm, "git+https://h/x.git#v1", false), (Source::Npm, "https://h/x.tgz", false),
            (Source::Pypi, "./x-1-py3-none-any.whl", true), (Source::Pypi, "wheels/x-1.whl", true), (Source::Pypi, "x @ file:///x.whl", true), (Source::Pypi, "x@/x.whl ; a<'1'", true),
            (Source::Pypi, "x~=1.2", false), (Source::Pypi, "x @ git+https://h/x@v1", false), (Source::Pypi, "x @ https://h/x.whl", false),
            (Source::Rust, "{ path = \"../x\" }", true), (Source::Rust, "{ git = \"file:///x\" }", true), (Source::Rust, "{ git = \"https://h/x\" }", false), (Source::Rust, "\"~1\"", false),
        ] {
            assert_eq!(local(source, text).is_some(), is, "{text}");
        }
    }

    #[test]
    fn record_is_read_as_it_was_written() {
        let added = |source, name: &str, when: &str, asked: &str, written: &str| Added { source, name: name.into(), when: when.into(), asked: asked.into(), written: written.into() };
        let dir = std::env::temp_dir().join(format!("saanru-needs-{}", std::process::id()));
        fs::create_dir_all(dir.join("interop")).unwrap();
        let all = [added(Source::Npm, "@a/b", "", "^3", "^3.1.0"), added(Source::Npm, "x", "", "*", "*"), added(Source::Rust, "c", "cfg(unix)", "{ version = \"1\" }", "{ version = \"1\" }")];
        write_record(&dir, &all).unwrap();
        let got = record(&dir);
        write_record(&dir, &[]).unwrap();
        let left = dir.join(RECORD).exists();
        fs::remove_dir_all(&dir).unwrap();
        assert_eq!(got.unwrap(), all);
        assert!(!left);
        assert!(parse_record("version = 2\n").is_err());
    }
}
