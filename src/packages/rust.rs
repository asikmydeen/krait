//! Cargo owns the Rust project's dependencies and lock. rustc builds the selected
//! bindings and reports which native libraries the final C link needs, in order.

use crate::lsp::{self, Json};
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANIFEST: &str = r#"[package]
name = "krait_rust_packages"
version = "0.1.0"
edition = "2021"
publish = false

[lib]
path = "krait.rs"
crate-type = ["staticlib"]

[workspace]
"#;

const CRATE_ROOT: &str = r#"// Krait adds bindings for the current program when it builds this crate.
#![allow(unexpected_cfgs)]
#[path = "src/lib.rs"]
mod adapter;
#[allow(unused_imports)]
pub use adapter::*;

#[cfg(krait_bindings)]
include!(env!("KRAIT_RUST_BINDINGS"));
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
    let path = dir.join("target/krait-cargo.lock");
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

fn fetch(dir: &Path) -> Result<(), String> {
    cargo(Command::new("cargo").current_dir(dir).args(["fetch", "--locked"]), "fetch")?;
    dependencies(dir, None)?;
    Ok(())
}

pub fn install(root: &Path, spec: Option<&str>) -> Result<(), String> {
    let dir = root.join("interop/rust");
    let manifest = dir.join("Cargo.toml");
    let Some(spec) = spec else {
        if !manifest.is_file() {
            return Err("no interop/rust/Cargo.toml to restore; install a crate first".into());
        }
        let _lock = cargo_lock(&dir)?;
        return fetch(&dir);
    };
    if spec.is_empty() || spec.starts_with('-') {
        return Err("expected a Cargo package name, name@version or local crate path".into());
    }
    let mut add = Command::new("cargo");
    add.current_dir(&dir).arg("add");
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

    let _lock = cargo_lock(&dir)?;
    directory(&dir.join("src"))?;
    let lockfile = dir.join("Cargo.lock");
    let snapshots = [(&manifest, prior(&manifest)?), (&lockfile, prior(&lockfile)?)];
    let mut created = Vec::new();
    let result = (|| {
        for (path, content) in [
            (dir.join("krait.rs"), CRATE_ROOT),
            (dir.join("src/lib.rs"), "// Add C ABI adapters here for APIs that need Rust types.\n"),
            (manifest.clone(), MANIFEST),
        ] {
            match File::create_new(&path) {
                Ok(mut f) => {
                    created.push(path.clone());
                    f.write_all(content.as_bytes()).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
                }
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(format!("cannot create {}: {e}", path.display())),
            }
        }
        cargo(&mut add, "add")?;
        fetch(&dir)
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

/// Different Krait entries can generate different symbols for this crate. Give
/// each set its own archive so a concurrent build cannot relink the other entry.
fn bindings_dir(dir: &Path, bindings: &str) -> Result<PathBuf, String> {
    let mut h = DefaultHasher::new();
    bindings.hash(&mut h);
    let hash = h.finish();
    for n in 0.. {
        let build = dir.join("target/krait").join(format!("{hash:016x}-{n}"));
        let path = build.join("bindings.rs");
        match prior(&path)? {
            Some(bytes) if bytes == bindings.as_bytes() => return Ok(build),
            Some(_) => continue,
            None => {
                directory(&build)?;
                write(&path, bindings.as_bytes())?;
                return Ok(build);
            }
        }
    }
    unreachable!()
}

struct Dependency {
    name: String,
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

/// Use Cargo's resolved direct dependencies. A package can rename its library,
/// and the project can rename the same package again in its dependency table.
fn dependencies(dir: &Path, target: Option<&str>) -> Result<Vec<Dependency>, String> {
    let result = cargo(Command::new("cargo").current_dir(dir).args(["metadata", "--frozen", "--format-version", "1",
        "--filter-platform", target.unwrap_or("host-tuple")]), "metadata")?;
    let meta = lsp::parse(&String::from_utf8_lossy(&result.stdout)).ok_or("invalid Cargo metadata")?;
    let resolve = meta.get("resolve").ok_or("Cargo did not resolve the project's Rust packages")?;
    let root = field(resolve, "root")?;
    let node = array(resolve, "nodes").iter().find(|n| n.get("id").and_then(Json::as_str) == Some(root)).ok_or("missing Cargo project")?;
    let packages: HashMap<_, _> = array(&meta, "packages").iter().map(|p| Ok((field(p, "id")?, p))).collect::<Result<_, String>>()?;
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
                deps.push(Dependency { name: field(edge, "name")?.into(), id: id.into(), needs_rlib: !has_rlib && !dylib_only, dylib_only });
                break;
            }
        }
    }
    // Cargo accepts a binary-only package in [dependencies] and omits it from
    // the resolved graph. It has no module or C symbol that Krait can import.
    let owner = packages.get(root).ok_or("missing Cargo project manifest")?;
    for d in array(owner, "dependencies") {
        if d.get("kind") == Some(&Json::Null) && d.get("target") == Some(&Json::Null) && d.get("optional") == Some(&Json::Bool(false)) {
            let name = field(d, "name")?;
            if !names.contains(name) { return Err(format!("Cargo package `{name}` has no library target to import")); }
        }
    }
    Ok(deps)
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
        let copy = build.join(format!("libkrait_dependency_{}.rlib", dep.name));
        if copy.exists() { fs::remove_file(&copy).map_err(|e| format!("cannot replace {}: {e}", copy.display()))?; }
        fs::hard_link(file, &copy).or_else(|_| fs::copy(file, &copy).map(|_| ()))
            .map_err(|e| format!("cannot prepare {}: {e}", copy.display()))?;
        return Ok(copy);
    }
    Err(format!("Cargo did not produce an rlib for `{}`", dep.name))
}

pub fn flags(root: &Path, target: Option<&str>, bindings: &str, manual: bool) -> Result<Vec<String>, String> {
    let dir = root.join("interop/rust");
    let _lock = cargo_lock(&dir)?;
    let dir = dir.canonicalize().map_err(|e| format!("cannot find {}: {e}", dir.display()))?;
    let target = target.map(|t| if t == "arm64-apple-darwin" { "aarch64-apple-darwin" } else { t });
    let deps = dependencies(&dir, target)?;
    let mut source = bindings.to_string();
    if manual {
        // A C declaration names a symbol, not the crate that provides it.
        for dep in deps.iter().filter(|d| !d.dylib_only) { source.push_str(&format!("extern crate r#{} as _;\n", dep.name)); }
    }
    let build = bindings_dir(&dir, &source)?;
    let mut cmd = compiler(&dir, &build, target);
    cmd.args(["--", "--cfg", "krait_bindings", "--print", "native-static-libs"]).env("KRAIT_RUST_BINDINGS", build.join("bindings.rs"));
    for dep in deps.iter().filter(|d| d.needs_rlib) {
        let file = rlib(&dir, &build, target, dep)?;
        cmd.arg("--extern").arg(format!("{}={}", dep.name, file.display()));
    }
    let result = cargo(&mut cmd, "rustc").map_err(|e| {
        if deps.iter().any(|d| d.dylib_only) && e.contains("required to be available in rlib format") {
            format!("{e}\na Rust dylib cannot be embedded in Krait's static archive; add \"rlib\" to the dependency's [lib] crate-type")
        } else { e }
    })?;
    let manifest = dir.join("Cargo.toml");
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
    let mut flags = vec![archive.ok_or("Cargo did not produce a static library; set crate-type = [\"staticlib\"] in interop/rust/Cargo.toml")?];
    flags.extend(search);
    let stderr = String::from_utf8_lossy(&result.stderr);
    let libs = stderr.lines().find_map(|l| l.strip_prefix("note: native-static-libs:"));
    if let Some(libs) = libs {
        flags.extend(libs.split_whitespace().map(str::to_owned));
    }
    Ok(flags)
}
