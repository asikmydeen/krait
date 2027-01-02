//! Cargo owns the Rust project's dependencies and lock. rustc builds the selected
//! bindings and reports which native libraries the final C link needs, in order.

use crate::glue::{Glue, GlueFile};
use crate::lsp::{self, Json};
#[cfg(not(target_os = "wasi"))]
use super::crates;
use std::collections::{HashMap, HashSet};
#[cfg(not(target_os = "wasi"))]
use std::collections::VecDeque;
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANIFEST: &str = r#"[package]
name = "saanru_rust_packages"
version = "0.1.0"
edition = "2021"
publish = false

[lib]
path = "saanru.rs"
crate-type = ["staticlib"]

[workspace]
"#;

const CRATE_ROOT: &str = r#"// Saanru adds bindings for the current program when it builds this crate.
#![allow(unexpected_cfgs)]
#[path = "src/lib.rs"]
mod adapter;
#[allow(unused_imports)]
pub use adapter::*;

#[cfg(saanru_bindings)]
include!(env!("SAANRU_RUST_BINDINGS"));
"#;

fn prior(path: &Path) -> Result<Option<Vec<u8>>, String> {
    match fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(format!("cannot read {}: {e}", path.display())),
    }
}

fn write(path: &Path, bytes: &[u8]) -> Result<(), String> {
    fs::write(path, bytes).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

fn directory(path: &Path) -> Result<(), String> {
    fs::create_dir_all(path).map_err(|e| format!("cannot create {}: {e}", path.display()))
}

/// Keep another install or build from observing a partly updated Cargo.toml and lock.
fn cargo_lock(dir: &Path) -> Result<File, String> {
    directory(&dir.join("target"))?;
    super::ignore(dir, super::Source::Rust.ignored())?;
    let path = dir.join("target/saanru-cargo.lock");
    let f = File::options().read(true).write(true).create(true).truncate(false).open(&path)
        .map_err(|e| format!("cannot open {}: {e}", path.display()))?;
    f.lock().map_err(|e| format!("cannot lock {}: {e}", path.display()))?;
    Ok(f)
}

fn cargo(cmd: &mut Command, action: &str) -> Result<Output, String> {
    let result = cmd.output().map_err(|e| format!("cannot run `cargo {action}`: {e}"))?;
    if !result.status.success() {
        return Err(format!("`cargo {action}` failed with {}\n{}", result.status, String::from_utf8_lossy(&result.stderr).trim_end()));
    }
    Ok(result)
}

/// Whether the project has serde with its feature `derive`.
pub fn derives(root: &Path) -> bool {
    let text = fs::read_to_string(root.join("interop/rust/Cargo.toml")).unwrap_or_default();
    // `serde = { .. }` among the dependencies, or a table for it alone.
    let mut table = "";
    text.lines().map(str::trim).any(|line| {
        if line.starts_with('[') {
            table = line;
        }
        let entry = table == "[dependencies]" && line.split_once('=').is_some_and(|(name, _)| name.trim() == "serde");
        (entry || table == "[dependencies.serde]") && line.contains("\"derive\"")
    })
}

/// Gets what the lock names, and writes the modules for it.
#[cfg(not(target_os = "wasi"))]
fn restore(root: &Path, dir: &Path, offline: bool) -> Result<(), String> {
    cargo(tool(dir, offline).args(["fetch", "--locked"]), "fetch")?;
    bind(root, dir, &dependencies(dir, None)?)
}

#[cfg(target_os = "wasi")]
fn restore(_: &Path, _: &Path, _: bool) -> Result<(), String> {
    Err("installing Rust packages requires Cargo and rustdoc processes, which WASI does not provide".into())
}

/// Runs rustdoc for some crates at once. Its JSON is not stable yet, so stable compilers
/// want to be told that this is known, and only rustdoc is told.
#[cfg(not(target_os = "wasi"))]
fn describe(dir: &Path, deps: &[&Dependency]) -> Result<(), String> {
    let shared = dir.join("target/saanru");
    directory(&shared)?;
    let mut cmd = Command::new("cargo");
    cmd.current_dir(dir).args(["doc", "--no-deps", "--frozen", "--quiet", "--color", "never", "--target-dir"]).arg(shared.join("doc"));
    cmd.env("RUSTDOCFLAGS", "-Z unstable-options --output-format json --cap-lints allow");
    #[cfg(unix)]
    {
        let wrapper = shared.join("rustdoc.sh");
        write(&wrapper, b"#!/bin/sh\nRUSTC_BOOTSTRAP=1 exec \"${SAANRU_RUSTDOC:-rustdoc}\" \"$@\"\n")?;
        let runs = std::os::unix::fs::PermissionsExt::from_mode(0o755);
        fs::set_permissions(&wrapper, runs).map_err(|e| format!("cannot write {}: {e}", wrapper.display()))?;
        if let Some(own) = std::env::var_os("RUSTDOC") { cmd.env("SAANRU_RUSTDOC", own); }
        cmd.env("RUSTDOC", &wrapper);
    }
    #[cfg(not(unix))]
    cmd.env("RUSTC_BOOTSTRAP", "1");
    deps.iter().for_each(|d| { cmd.args(["-p", &d.id]); });
    cargo(&mut cmd, "doc").map(|_| ())
}

/// Writes the modules of Saanru for the crates that the project names.
#[cfg(not(target_os = "wasi"))]
fn bind(root: &Path, dir: &Path, graph: &Graph) -> Result<(), String> {
    let docs = dir.join("target/saanru/doc/doc");
    let mut texts: Vec<(String, Json)> = Vec::new();
    // The package of each one.
    let mut ids: Vec<String> = Vec::new();
    let mut described: HashSet<String> = HashSet::new();
    let mut add = |deps: &[&Dependency], ids: &mut Vec<String>, texts: &mut Vec<(String, Json)>| {
        let file = |d: &Dependency| docs.join(format!("{}.json", d.lib));
        deps.iter().for_each(|d| drop(fs::remove_file(file(d))));
        if describe(dir, deps).is_err() {
            // One that rustdoc cannot do keeps the others from it.
            for d in deps.iter().filter(|d| !file(d).is_file()) {
                if let Err(e) = describe(dir, &[d]) {
                    eprintln!("note: no module for the crate `{}`, so declare what you need of it with `extern rust fn`: {e}", d.name);
                }
            }
        }
        let done = texts.len();
        for d in deps {
            described.insert(d.id.clone());
            if let Some(json) = fs::read_to_string(file(d)).ok().and_then(|s| lsp::parse(&s)) {
                texts.push((d.name.clone(), json));
                ids.push(d.id.clone());
            }
        }
        crates::join(texts, done);
        described.clone()
    };
    let all: Vec<&Dependency> = graph.direct.iter().filter(|d| !d.dylib_only).collect();
    let mut known = add(&all, &mut ids, &mut texts);
    let direct = texts.len();
    // Crates show types of others, and those of others again.
    for _ in 0..3 {
        let wanted = crates::modules(&crates::Docs::read(&texts, direct), &HashSet::new()).1;
        let mut more: Vec<Dependency> = wanted.iter().filter_map(|(by, name)| graph.nearest(ids.get(*by)?, name)).filter(|d| !known.contains(&d.id)).collect();
        more.sort_by(|a, b| a.id.cmp(&b.id));
        more.dedup_by(|a, b| a.id == b.id);
        if more.is_empty() {
            break;
        }
        known = add(&more.iter().collect::<Vec<_>>(), &mut ids, &mut texts);
    }
    let docs = crates::Docs::read(&texts, direct);
    // What rustc has refused before is known for the same packages.
    let mut key = DefaultHasher::new();
    (env!("CARGO_PKG_VERSION"), CRATES, crate::glue::PRELUDE, &ids).hash(&mut key);
    let kept = dir.join(format!("target/saanru/refused-{:016x}", key.finish()));
    let mut refused: HashSet<String> = HashSet::new();
    let before = fs::read_to_string(&kept).ok();
    refused.extend(before.iter().flat_map(|t| t.lines()).map(str::to_string));
    // Each round of rustc finds errors that others have hidden.
    for round in 0.. {
        let files = crates::modules(&docs, &refused).0;
        put(root, &files)?;
        if before.is_some() || files.iter().all(|(_, text)| !text.contains("extern rust fn")) {
            break;
        }
        let bad = look(root, dir, &files)?;
        let known = refused.len();
        refused.extend(bad);
        if refused.len() == known || round == 12 {
            let mut all: Vec<&str> = refused.iter().map(String::as_str).collect();
            all.sort();
            // Without this the next install takes longer.
            let _ = fs::write(&kept, all.join("\n"));
            break;
        }
    }
    Ok(())
}

/// Part of what the modules depend on.
#[cfg(not(target_os = "wasi"))]
const CRATES: &str = include_str!("crates.rs");

/// Writes the modules, and nothing else is there.
#[cfg(not(target_os = "wasi"))]
fn put(root: &Path, files: &[(Vec<String>, String)]) -> Result<(), String> {
    let out = root.join(crate::loader::CRATES);
    let _ = fs::remove_dir_all(&out);
    for (path, text) in files {
        let dir = path.iter().fold(out.clone(), |d, n| d.join(n));
        directory(&dir)?;
        write(&dir.join("mod.snru"), crates::formatted(text.clone()).as_bytes())?;
    }
    Ok(())
}

/// Has rustc look at every function of the modules. The names of those that do not build.
#[cfg(not(target_os = "wasi"))]
fn look(root: &Path, dir: &Path, files: &[(Vec<String>, String)]) -> Result<Vec<String>, String> {
    let mut source = "mod std;\n".to_string();
    for (i, (path, _)) in files.iter().enumerate() {
        source.push_str(&format!("use rust::{} as x{i};\n", path.join("::")));
    }
    source.push_str("fn main() {}\n");
    let main = root.join("all.snru").display().to_string();
    let (program, checked) = match crate::analyze_whole(&main, &source) {
        Ok(all) => all,
        Err(errors) => return Ok(errors.iter().filter_map(|(file, line, _)| named_at(root, file, *line)).collect()),
    };
    let glue = crate::glue::generate(&main, &program, &checked, derives(root), |_| true);
    let source = sources(&dir.join("target/saanru"), Some(&glue), "")?;
    let mut cmd = Command::new("cargo");
    cmd.current_dir(dir).args(["rustc", "--lib", "--profile", "check", "--frozen", "--quiet", "--color", "never", "--target-dir"]).arg(dir.join("target/saanru/check"));
    cmd.args(["--", "--cfg", "saanru_bindings", "--cap-lints", "allow"]).args(renamed(&source, Some(&glue))).env("SAANRU_RUST_BINDINGS", &source);
    let result = cmd.output().map_err(|e| format!("cannot run `cargo rustc`: {e}"))?;
    let _ = fs::remove_dir_all(source.parent().unwrap_or(&source));
    if result.status.success() {
        return Ok(Vec::new());
    }
    let text = explained(&String::from_utf8_lossy(&result.stderr), &source, Some(&glue));
    let mut bad = Vec::new();
    for error in text.split("\nerror").map(|e| e.trim_start_matches("error")) {
        let places = error.lines().filter_map(|l| l.trim_start().strip_prefix("--> ").or(l.trim_start().strip_prefix("::: ")));
        let name = places.filter_map(|p| {
            let mut parts = p.rsplitn(3, ':').skip(1);
            let line = parts.next()?.parse().ok()?;
            named_at(root, parts.next()?, line)
        }).next();
        if std::env::var_os("SAANRU_DEBUG").is_some() {
            let what = error.lines().next().unwrap_or_default();
            eprintln!("debug: rustc refuses {}: {what}", name.as_deref().unwrap_or("something else"));
        }
        bad.extend(name);
    }
    Ok(bad)
}

/// The function or type of a module that is declared at a line of `file`.
#[cfg(not(target_os = "wasi"))]
fn named_at(root: &Path, file: &str, line: usize) -> Option<String> {
    let (_, path) = file.split_once(crate::loader::CRATES)?;
    let module: Vec<&str> = path.trim_end_matches("mod.snru").split('/').filter(|p| !p.is_empty()).collect();
    let text = fs::read_to_string(root.join(crate::loader::CRATES).join(path.trim_start_matches('/'))).ok()?;
    let lines: Vec<&str> = text.lines().take(line).collect();
    let words = |l: &str| -> Option<String> {
        let rest = l.trim_start().strip_prefix("extern rust ")?.split_once(' ')?.1;
        Some(rest.split(|c: char| !(c.is_alphanumeric() || c == '_')).next()?.to_string())
    };
    // A long one goes on in the next lines.
    let at = lines.iter().rposition(|l| l.trim_start().starts_with("extern rust "))?;
    let name = words(lines[at])?;
    let of = lines[..at].iter().rev().take_while(|l| **l != "}").find_map(|l| l.strip_prefix("impl ")?.strip_suffix(" {"));
    let parts = std::iter::once("rust").chain(module).chain(of.filter(|_| lines[at].starts_with(' '))).map(str::to_string);
    Some(parts.chain([name]).collect::<Vec<_>>().join("::"))
}

fn tool(dir: &Path, offline: bool) -> Command {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(dir);
    if offline { cmd.env("CARGO_NET_OFFLINE", "true"); }
    cmd
}

const ADAPTERS: &str = "// Add C ABI adapters here for APIs that need Rust types.\n";

/// What of a crate `saanru install` asks for besides its name.
#[derive(Default)]
pub struct Features<'a> {
    pub list: Option<&'a str>,
    pub no_default: bool,
}

pub fn install(root: &Path, spec: Option<&str>, features: &Features, offline: bool) -> Result<(), String> {
    let dir = root.join("interop/rust");
    let Some(spec) = spec else {
        let _lock = cargo_lock(&dir)?;
        return restore(root, &dir, offline);
    };
    if spec.is_empty() || spec.starts_with('-') {
        return Err("expected a Cargo package name, name@version or local crate path".into());
    }
    let mut add = tool(&dir, offline);
    add.arg("add");
    let mut list: Vec<&str> = features.list.into_iter().flat_map(|l| l.split([',', ' '])).filter(|f| !f.is_empty()).collect();
    // Saanru reads and writes its structs with what this feature derives.
    let derive = spec.split('@').next() == Some("serde") && !list.contains(&"derive");
    if derive { list.push("derive"); }
    if !list.is_empty() { add.arg("--features").arg(list.join(",")); }
    if features.no_default { add.arg("--no-default-features"); }
    let path = Path::new(spec);
    if path.components().count() > 1 || matches!(spec, "." | "..") {
        let path = path.canonicalize().map_err(|e| format!("cannot find local Rust crate {spec}: {e}"))?;
        if !path.join("Cargo.toml").is_file() {
            return Err(format!("local Rust crate {} has no Cargo.toml", path.display()));
        }
        add.arg("--path").arg(path);
    } else {
        add.args(["--", spec]);
    }
    change(root, offline, |_| cargo(&mut add, "add").map(|_| ()))?;
    if derive { println!("added the feature `derive` of serde, with which structs of Saanru are read and written"); }
    Ok(())
}

/// Puts `text` in the place of the manifest, and gets what it asks for.
pub fn replace(root: &Path, edit: impl FnOnce(&str) -> Result<String, String>) -> Result<(), String> {
    change(root, false, |manifest| {
        let old = fs::read_to_string(manifest).map_err(|e| format!("cannot read {}: {e}", manifest.display()))?;
        write(manifest, edit(&old)?.as_bytes())?;
        // The lock keeps the versions that still fit.
        cargo(tool(manifest.parent().unwrap_or(root), false).arg("fetch"), "fetch").map(|_| ())
    })
}

/// Whether the project of Cargo is as the first `install` made it, but for its lock.
pub fn is_blank(dir: &Path) -> bool {
    let has = |file: &str, want: &str| fs::read_to_string(dir.join(file)).is_ok_and(|t| t.trim_end() == want.trim_end());
    let manifest = fs::read_to_string(dir.join("Cargo.toml")).unwrap_or_default();
    // Sections for dependencies stay when the last one goes.
    let is_empty_section = |l: &str| l.starts_with('[') && l.ends_with("dependencies]");
    let mut manifest = manifest.trim_end();
    while let Some((rest, _)) = manifest.rsplit_once('\n').filter(|(_, last)| is_empty_section(last)) {
        manifest = rest.trim_end();
    }
    manifest == MANIFEST.trim_end() && has("saanru.rs", CRATE_ROOT) && has("src/lib.rs", ADAPTERS)
}

/// Whether a text of `src/lib.rs` has code in it.
pub fn has_adapters(text: &str) -> bool {
    text.lines().map(str::trim).any(|l| !l.is_empty() && !l.starts_with("//"))
}

/// Changes the manifest with `step`, makes the modules of its crates, and takes all of it
/// back if something fails.
fn change(root: &Path, offline: bool, step: impl FnOnce(&Path) -> Result<(), String>) -> Result<(), String> {
    let dir = root.join("interop/rust");
    let manifest = dir.join("Cargo.toml");
    let _lock = cargo_lock(&dir)?;
    directory(&dir.join("src"))?;
    let lockfile = dir.join("Cargo.lock");
    let snapshots = [(&manifest, prior(&manifest)?), (&lockfile, prior(&lockfile)?)];
    let mut created = Vec::new();
    let result = (|| {
        for (path, content) in [(dir.join("saanru.rs"), CRATE_ROOT), (dir.join("src/lib.rs"), ADAPTERS), (manifest.clone(), MANIFEST)] {
            match File::create_new(&path) {
                Ok(mut f) => {
                    created.push(path.clone());
                    f.write_all(content.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("cannot create {}: {e}", path.display())),
            }
        }
        step(&manifest)?;
        restore(root, &dir, offline)
    })();
    if result.is_err() {
        for path in created {
            fs::remove_file(&path).map_err(|e| format!("cannot remove incomplete {}: {e}", path.display()))?;
        }
        for (path, bytes) in snapshots {
            if prior(path)? != bytes {
                match bytes {
                    Some(bytes) => write(path, &bytes)?,
                    None => fs::remove_file(path).map_err(|e| format!("cannot remove incomplete {}: {e}", path.display()))?,
                }
            }
        }
    }
    result
}

/// The folder for one set of functions, with what rustc has to compile for them. Different
/// Saanru entries can use different ones of the same crate, so each set has its own archive
/// and a concurrent build cannot relink the other entry. The path of the crate root in it.
fn sources(dir: &Path, glue: Option<&Glue>, more: &str) -> Result<PathBuf, String> {
    let mut h = DefaultHasher::new();
    let empty = Glue { root: String::new(), files: Vec::new(), places: Vec::new() };
    let glue = glue.unwrap_or(&empty);
    (&glue.root, more).hash(&mut h);
    glue.files.iter().for_each(|f| (&f.path, &f.text).hash(&mut h));
    let build = dir.join(format!("{:016x}", h.finish()));
    let mut root = format!("{}{more}", glue.root);
    for (i, f) in glue.files.iter().enumerate() {
        let file = place(&build, i, f);
        root = root.replace(&Glue::place(i), &file.display().to_string().escape_default().to_string());
        if prior(&file)?.as_deref() != Some(f.text.as_bytes()) {
            directory(file.parent().unwrap_or(&build))?;
            write(&file, f.text.as_bytes())?;
        }
    }
    let file = build.join("bindings.rs");
    if prior(&file)?.as_deref() != Some(root.as_bytes()) {
        directory(&build)?;
        write(&file, root.as_bytes())?;
    }
    Ok(file)
}

/// Where `sources` puts the file `i`. The messages of rustc name it, so it has the name that
/// the user knows.
fn place(build: &Path, i: usize, f: &GlueFile) -> PathBuf {
    build.join(i.to_string()).join(Path::new(&f.path).file_name().unwrap_or("program.snru".as_ref()))
}

/// Has rustc call the files in `sources` by the paths that the user knows, also in the
/// messages of panics.
fn renamed(root: &Path, glue: Option<&Glue>) -> Vec<String> {
    let files = glue.map_or(&[][..], |g| &g.files);
    let build = root.parent().unwrap_or(root);
    files.iter().enumerate().map(|(i, f)| format!("--remap-path-prefix={}={}", place(build, i, f).display(), f.path)).collect()
}

/// What may be wrong when rustc has refused the code for `glue`.
fn hint(text: &str) -> &'static str {
    if ["E0432", "E0433", "E0463"].iter().any(|code| text.contains(code)) {
        "\na crate has to be in the project first: `saanru install rust CRATE`"
    } else if text.contains("must outlive `'static`") || text.contains("variable `call`") || text.contains("`call` does not live long enough") {
        "\nthe result refers to a parameter: give its type a lifetime, as in `extern rust type Found = regex::Match<'static>;`, and name the parameter if there is a `borrows { }`"
    } else {
        ""
    }
}

/// A message of rustc about the files in `sources`, with the places in the program instead.
/// One about what the compiler wrote is about the declaration that it was written for.
fn explained(text: &str, root: &Path, glue: Option<&Glue>) -> String {
    let Some(glue) = glue else { return text.to_string() };
    let build = root.parent().unwrap_or(root);
    let mut out = text.to_string();
    let whole = GlueFile { path: root.display().to_string(), text: glue.root.clone(), own: 0 };
    for (i, f) in glue.files.iter().chain([&whole]).enumerate() {
        out = out.replace(&place(build, i, f).display().to_string(), &f.path);
        let lines: Vec<&str> = f.text.lines().collect();
        let symbol = |l: &&str| glue.places.iter().find(|(s, _)| l.contains(&format!("fn {s}(")));
        let start = format!("{}:", f.path);
        let (mut done, mut rest) = (String::new(), out.as_str());
        while let Some((before, after)) = rest.split_once(&start) {
            let end = after.find(|c: char| !c.is_ascii_digit() && c != ':').unwrap_or(after.len());
            let line: usize = after[..end].split(':').next().and_then(|n| n.parse().ok()).unwrap_or(0);
            done.push_str(before);
            match lines.get(line.wrapping_sub(1)).filter(|_| line > f.own).and_then(symbol) {
                Some((_, place)) => done.push_str(place),
                None => done.push_str(&format!("{start}{}", &after[..end])),
            }
            rest = &after[end..];
        }
        out = done + rest;
    }
    out
}

/// What the last build of the same sources gave, if nothing that it was made of has changed.
fn finished(build: &Path) -> Option<(Vec<String>, PathBuf)> {
    let text = fs::read_to_string(build.join("linked")).ok()?;
    let (inputs, flags) = text.split_once("\n\n")?;
    let made = fs::metadata(build.join("linked")).and_then(|m| m.modified()).ok()?;
    let same = |p: &str| fs::metadata(p).and_then(|m| m.modified()).is_ok_and(|t| t <= made);
    if !inputs.lines().all(same) {
        return None;
    }
    let flags: Vec<String> = flags.lines().map(str::to_string).collect();
    let archive = PathBuf::from(flags.first()?);
    archive.is_file().then_some((flags, archive))
}

fn finish(build: &Path, inputs: &[PathBuf], flags: Vec<String>) -> Result<(Vec<String>, PathBuf), String> {
    let archive = PathBuf::from(&flags[0]);
    let inputs: Vec<String> = inputs.iter().map(|p| p.display().to_string()).collect();
    // A name with a line break in it is only slow.
    if inputs.iter().chain(&flags).all(|s| !s.contains('\n')) {
        write(&build.join("linked"), format!("{}\n\n{}", inputs.join("\n"), flags.join("\n")).as_bytes())?;
    }
    Ok((flags, archive))
}

/// The files that rustc read, from the list that it writes for `make`.
fn read_by(list: &Path) -> Vec<PathBuf> {
    let text = fs::read_to_string(list).unwrap_or_default();
    let line = text.lines().next().unwrap_or_default();
    let files = line.split_once(": ").map_or("", |(_, files)| files).replace("\\ ", "\0");
    files.split(' ').filter(|f| !f.is_empty()).map(|f| PathBuf::from(f.replace('\0', " "))).collect()
}

struct Dependency {
    /// What the project calls it.
    name: String,
    /// What it calls itself.
    #[cfg(not(target_os = "wasi"))]
    lib: String,
    id: String,
    needs_rlib: bool,
    dylib_only: bool,
}

fn array<'a>(obj: &'a Json, field: &str) -> &'a [Json] {
    match obj.get(field) {
        Some(Json::Arr(items)) => items,
        _ => &[],
    }
}

fn field<'a>(obj: &'a Json, key: &str) -> Result<&'a str, String> {
    obj.get(key).and_then(Json::as_str).ok_or_else(|| format!("Cargo metadata is missing `{key}`"))
}

/// The packages that Cargo has chosen.
struct Graph {
    direct: Vec<Dependency>,
    /// What each one uses.
    uses: HashMap<String, Vec<String>>,
    /// What the library of each one is called.
    libs: HashMap<String, String>,
}

impl Graph {
    /// The version 1 of tokio, if one of the packages uses it.
    fn tokio(&self) -> Option<&str> {
        self.libs.iter().find(|(id, lib)| *lib == "tokio" && id.rsplit(['@', '#']).next().is_some_and(|v| v.starts_with("1."))).map(|(id, _)| id.as_str())
    }

    /// Whether the package `from` is `to` or uses it, also through others.
    fn reaches(&self, from: &str, to: &str) -> bool {
        let mut seen = HashSet::from([from]);
        let mut open = vec![from];
        while let Some(id) = open.pop() {
            if id == to {
                return true;
            }
            open.extend(self.uses.get(id).into_iter().flatten().map(String::as_str).filter(|id| seen.insert(id)));
        }
        false
    }

    /// The package with the library `lib` that is next to the package `from`.
    #[cfg(not(target_os = "wasi"))]
    fn nearest(&self, from: &str, lib: &str) -> Option<Dependency> {
        let mut seen = HashSet::from([from]);
        let mut open = VecDeque::from([from]);
        while let Some(id) = open.pop_front() {
            if id != from && self.libs.get(id).is_some_and(|l| l == lib) {
                return Some(Dependency { name: lib.into(), lib: lib.into(), id: id.into(), needs_rlib: false, dylib_only: false });
            }
            open.extend(self.uses.get(id).into_iter().flatten().map(String::as_str).filter(|id| seen.insert(id)));
        }
        None
    }
}

/// Use Cargo's resolved direct dependencies. A package can rename its library,
/// and the project can rename the same package again in its dependency table.
fn dependencies(dir: &Path, target: Option<&str>) -> Result<Graph, String> {
    let result = cargo(Command::new("cargo").current_dir(dir).args(["metadata", "--frozen", "--format-version", "1",
        "--filter-platform", target.unwrap_or("host-tuple")]), "metadata")?;
    let meta = lsp::parse(&String::from_utf8_lossy(&result.stdout)).ok_or("invalid Cargo metadata")?;
    let resolve = meta.get("resolve").ok_or("Cargo did not resolve the project's Rust packages")?;
    let root = field(resolve, "root")?;
    let node = array(resolve, "nodes").iter().find(|n| n.get("id").and_then(Json::as_str) == Some(root)).ok_or("missing Cargo project")?;
    let packages: HashMap<_, _> = array(&meta, "packages").iter().map(|p| Ok((field(p, "id")?, p))).collect::<Result<_, String>>()?;
    let library = |p: &Json| array(p, "targets").iter().find(|t| array(t, "kind").iter().filter_map(Json::as_str).any(|k| matches!(k, "lib" | "rlib" | "staticlib" | "cdylib" | "dylib"))).and_then(|t| Some(field(t, "name").ok()?.replace('-', "_")));
    let libs = packages.iter().filter_map(|(id, p)| Some((id.to_string(), library(p)?))).collect();
    let edges = |n: &Json| array(n, "deps").iter().filter_map(|d| Some(field(d, "pkg").ok()?.to_string())).collect();
    let uses = array(resolve, "nodes").iter().filter_map(|n| Some((field(n, "id").ok()?.to_string(), edges(n)))).collect();
    let mut names = HashSet::new();
    let mut deps = Vec::new();
    for edge in array(node, "deps") {
        if !array(edge, "dep_kinds").iter().any(|k| k.get("kind") == Some(&Json::Null)) { continue; }
        let id = field(edge, "pkg")?;
        let package = packages.get(id).ok_or("missing package in Cargo dependency graph")?;
        names.insert(field(package, "name")?);
        for t in array(package, "targets") {
            let types: Vec<_> = array(t, "kind").iter().filter_map(Json::as_str).collect();
            let has_rlib = types.iter().any(|s| matches!(*s, "lib" | "rlib"));
            if has_rlib || types.iter().any(|s| matches!(*s, "staticlib" | "cdylib" | "dylib")) {
                let dylib_only = !has_rlib && types.contains(&"dylib");
                deps.push(Dependency {
                    name: field(edge, "name")?.into(),
                    #[cfg(not(target_os = "wasi"))]
                    lib: field(t, "name")?.replace('-', "_"),
                    id: id.into(),
                    needs_rlib: !has_rlib && !dylib_only,
                    dylib_only,
                });
                break;
            }
        }
    }
    // Cargo accepts a binary-only package in [dependencies] and omits it from
    // the resolved graph. It has no module or C symbol that Saanru can import.
    let owner = packages.get(root).ok_or("missing Cargo project manifest")?;
    for d in array(owner, "dependencies") {
        if d.get("kind") == Some(&Json::Null) && d.get("target") == Some(&Json::Null) && d.get("optional") == Some(&Json::Bool(false)) {
            let name = field(d, "name")?;
            if !names.contains(name) { return Err(format!("Cargo package `{name}` has no library target to import")); }
        }
    }
    Ok(Graph { direct: deps, uses, libs })
}

fn compiler(dir: &Path, build: &Path, target: Option<&str>) -> Command {
    let mut cmd = Command::new("cargo");
    cmd.current_dir(dir).args(["rustc", "--release", "--lib", "--frozen", "--quiet", "--color", "never",
        "--message-format=json-render-diagnostics", "--target-dir"]).arg(build);
    if let Some(t) = target {
        cmd.args(["--target", t]);
    }
    cmd
}

/// Build an rlib from a crate that normally produces a final library. The
/// adapter can then link all dependencies against one Rust runtime.
fn rlib(dir: &Path, build: &Path, target: Option<&str>, dep: &Dependency) -> Result<PathBuf, String> {
    let result = cargo(compiler(dir, build, target).args(["-p", &dep.id, "--crate-type", "rlib"]), "rustc")?;
    for line in String::from_utf8_lossy(&result.stdout).lines() {
        let Some(obj) = lsp::parse(line) else { continue };
        if obj.get("package_id").and_then(Json::as_str) != Some(&dep.id) { continue; }
        let Some(file) = array(&obj, "filenames").iter().filter_map(Json::as_str).find(|f| f.ends_with(".rlib")) else { continue; };
        // Two aliased versions may have the same library filename.
        let copy = build.join(format!("libsaanru_dependency_{}.rlib", dep.name));
        if copy.exists() { fs::remove_file(&copy).map_err(|e| format!("cannot replace {}: {e}", copy.display()))?; }
        fs::hard_link(file, &copy).or_else(|_| fs::copy(file, &copy).map(|_| ()))
            .map_err(|e| format!("cannot prepare {}: {e}", copy.display()))?;
        return Ok(copy);
    }
    Err(format!("Cargo did not produce an rlib for `{}`", dep.name))
}

/// The flags with which the functions of the program can give what waits a runtime of tokio.
/// It has to be the very library that the crates of the project use, and only Cargo knows
/// which file that is. None if it cannot make one.
fn tokio(dir: &Path, shared: &Path, target: Option<&str>, id: &str, externs: &[String]) -> Vec<String> {
    let mut key = DefaultHasher::new();
    (id, target, fs::read(dir.join("Cargo.lock")).ok(), fs::read(dir.join("Cargo.toml")).ok()).hash(&mut key);
    let kept = shared.join(format!("tokio-{:016x}", key.finish()));
    let before: Option<Vec<String>> = fs::read_to_string(&kept).ok().map(|t| t.lines().map(str::to_string).collect());
    if let Some(flags) = before.filter(|f| f.last().and_then(|f| f.split_once('=')).is_none_or(|(_, file)| Path::new(file).is_file())) {
        return flags;
    }
    // The project alone, without anything for a program.
    let Ok(result) = compiler(dir, shared, target).args(["--crate-type", "rlib", "--", "--cap-lints", "allow"]).args(externs).output() else { return Vec::new() };
    let mut flags = Vec::new();
    for line in String::from_utf8_lossy(&result.stdout).lines() {
        let Some(obj) = lsp::parse(line) else { continue };
        if obj.get("package_id").and_then(Json::as_str) != Some(id) { continue; }
        let has = |name: &str| array(&obj, "features").iter().any(|f| f.as_str() == Some(name));
        let Some(file) = array(&obj, "filenames").iter().filter_map(Json::as_str).find(|f| f.ends_with(".rlib")).filter(|_| has("rt")) else { continue };
        flags = vec!["--cfg".to_string(), "saanru_tokio".to_string()];
        if has("rt-multi-thread") { flags.extend(["--cfg".to_string(), "saanru_tokio_threads".to_string()]); }
        flags.extend(["--extern".to_string(), format!("tokio={file}")]);
    }
    if result.status.success() {
        // Without this the next build takes longer.
        let _ = fs::write(&kept, flags.join("\n"));
    }
    flags
}

/// The libraries of the system that rustc says an archive needs. Every program has those of
/// C, and the linker of macOS warns when it is told twice.
fn libraries(stderr: &str) -> Vec<String> {
    let libs = stderr.lines().find_map(|l| l.split_once("native-static-libs: "));
    let apple = |libs: &str| libs.contains("-lSystem");
    let own = |l: &&str| !matches!(*l, "-lSystem" | "-lc" | "-lm");
    libs.map_or(Vec::new(), |(_, libs)| libs.split_whitespace().filter(|l| !apple(libs) || own(l)).map(str::to_owned).collect())
}

/// The flags that link the functions in `glue`, and the archive with them. `root` is that of
/// a project with a Cargo manifest; without one there is only the standard library of Rust.
pub fn build(root: Option<&PathBuf>, target: Option<&str>, glue: Option<&Glue>, manual: bool) -> Result<(Vec<String>, PathBuf), String> {
    let target = target.map(|t| if t == "arm64-apple-darwin" { "aarch64-apple-darwin" } else { t });
    let Some(root) = root else { return alone(target, glue) };
    let dir = root.join("interop/rust");
    let _lock = cargo_lock(&dir)?;
    let dir = dir.canonicalize().map_err(|e| format!("cannot find {}: {e}", dir.display()))?;
    let manifest = dir.join("Cargo.toml");
    let own = [manifest.clone(), dir.join("Cargo.lock"), dir.join("saanru.rs"), dir.join("src/lib.rs")];
    let mut more = format!("// {target:?}\n");
    let mut known = None;
    if manual {
        // A C declaration names a symbol, not the crate that provides it.
        let graph = dependencies(&dir, target)?;
        for dep in graph.direct.iter().filter(|d| !d.dylib_only) { more.push_str(&format!("extern crate r#{} as _;\n", dep.name)); }
        known = Some(graph);
    }
    let source = sources(&dir.join("target/saanru"), glue, &more)?;
    let build = source.parent().unwrap_or(&dir).to_path_buf();
    if let Some(linked) = finished(&build) { return Ok(linked) }
    let graph = match known {
        Some(graph) => graph,
        None => dependencies(&dir, target)?,
    };
    let deps = &graph.direct;
    // All sets share what Cargo made of the dependencies. The lock keeps another build from
    // replacing the archive before it is copied.
    let shared = dir.join("target/saanru/cargo");
    let mut externs = Vec::new();
    for dep in deps.iter().filter(|d| d.needs_rlib) {
        let file = rlib(&dir, &shared, target, dep)?;
        externs.extend(["--extern".to_string(), format!("{}={}", dep.name, file.display())]);
    }
    if let Some(id) = graph.tokio() {
        let flags = tokio(&dir, &shared, target, id, &externs);
        // Those that need it, also when they do not wait.
        if !flags.is_empty() {
            deps.iter().filter(|d| graph.reaches(&d.id, id)).for_each(|d| externs.extend(["--cfg".to_string(), format!("saanru_tokio_{}", d.name)]));
        }
        externs.extend(flags);
    }
    let mut cmd = compiler(&dir, &shared, target);
    cmd.args(["--", "--cfg", "saanru_bindings", "--print", "native-static-libs"]).args(renamed(&source, glue)).args(&externs).env("SAANRU_RUST_BINDINGS", &source);
    let result = cargo(&mut cmd, "rustc").map_err(|e| {
        let e = explained(&e, &source, glue);
        if deps.iter().any(|d| d.dylib_only) && e.contains("required to be available in rlib format") {
            format!("{e}\na Rust dylib cannot be embedded in Saanru's static archive; add \"rlib\" to the dependency's [lib] crate-type")
        } else { format!("{e}{}", hint(&e)) }
    })?;
    let mut archive = None;
    let mut search = Vec::new();
    for line in String::from_utf8_lossy(&result.stdout).lines() {
        let Some(obj) = lsp::parse(line) else { continue };
        match obj.get("reason").and_then(Json::as_str) {
            Some("compiler-artifact") if obj.get("manifest_path").and_then(Json::as_str).map(Path::new) == Some(&manifest) => {
                if let Some(Json::Arr(files)) = obj.get("filenames") {
                    archive = files.iter().filter_map(Json::as_str).find(|p| p.ends_with(".a") || p.ends_with(".lib")).map(str::to_owned);
                }
            }
            Some("build-script-executed") => {
                if let Some(Json::Arr(paths)) = obj.get("linked_paths") {
                    for path in paths.iter().filter_map(Json::as_str) {
                        let (kind, name) = path.split_once('=')
                            .filter(|(kind, _)| matches!(*kind, "framework" | "native" | "all" | "crate" | "dependency"))
                            .unwrap_or(("all", path));
                        match kind {
                            "framework" => search.push(format!("-F{name}")),
                            "native" | "all" => search.push(format!("-L{name}")),
                            _ => {}
                        }
                    }
                }
            }
            _ => {}
        }
    }
    let archive = archive.ok_or("Cargo did not produce a static library; set crate-type = [\"staticlib\"] in interop/rust/Cargo.toml")?;
    // Files of packages from a registry do not change, and are not in the list.
    let mut inputs = read_by(&Path::new(&archive).with_extension("d"));
    let copy = build.join("libsaanru_glue.a");
    fs::copy(&archive, &copy).map_err(|e| format!("cannot copy {archive}: {e}"))?;
    let archive = copy.display().to_string();
    inputs.extend(own.into_iter().filter(|p| p.is_file()));
    let mut flags = vec![archive];
    flags.extend(search);
    flags.extend(libraries(&String::from_utf8_lossy(&result.stderr)));
    finish(&build, &inputs, flags)
}

/// Functions that need no crate, which rustc compiles without Cargo.
fn alone(target: Option<&str>, glue: Option<&Glue>) -> Result<(Vec<String>, PathBuf), String> {
    let dir = crate::cache::root().ok_or("no cache directory: set HOME or SAANRU_CACHE")?.join("rust");
    let source = sources(&dir, glue, &format!("// {target:?}\n"))?;
    let build = source.parent().unwrap_or(&dir).to_path_buf();
    if let Some(linked) = finished(&build) { return Ok(linked) }
    let archive = build.join("libsaanru_glue.a");
    // Another run may want the same one.
    let temp = build.join(format!("glue-{}.a", std::process::id()));
    let mut cmd = Command::new("rustc");
    cmd.args(["--edition", "2021", "--crate-type", "staticlib", "--crate-name", "saanru_glue", "-Copt-level=3", "-Cpanic=unwind", "--color", "never", "--print", "native-static-libs", "-o"]);
    cmd.arg(&temp).arg(&source).args(renamed(&source, glue));
    if let Some(t) = target { cmd.args(["--target", t]); }
    let result = cmd.output().map_err(|e| match e.kind() {
        ErrorKind::NotFound => "the program has functions of Rust, and there is no `rustc` on PATH; install Rust from https://rustup.rs".to_string(),
        _ => format!("cannot run `rustc`: {e}"),
    })?;
    let stderr = String::from_utf8_lossy(&result.stderr);
    if !result.status.success() {
        let text = explained(stderr.trim_end(), &source, glue);
        return Err(format!("`rustc` failed with {}\n{text}{}", result.status, hint(&text)));
    }
    fs::rename(&temp, &archive).map_err(|e| format!("cannot write {}: {e}", archive.display()))?;
    let mut flags = vec![archive.display().to_string()];
    flags.extend(libraries(&stderr));
    finish(&build, &[], flags)
}
