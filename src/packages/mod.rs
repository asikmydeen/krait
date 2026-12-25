//! Foreign packages keep their native package manager's manifest and installation.
//! The C linker gets the host runtime or Cargo archive at the last build step.

pub mod bindings;
mod node;
mod python;
mod rust;

use crate::{ast::{Item, Program}, audit, manifest, Scratch};
use std::fs;
use std::path::{Path, PathBuf};

const NPM: &str = "interop/npm/package.json";
const PYPI: &str = "interop/python/requirements.txt";
const CARGO: &str = "interop/rust/Cargo.toml";
const MANAGERS: [(&str, &str); 3] = [("npm", NPM), ("pypi", PYPI), ("rust", CARGO)];

/// Whether `krait install NAME` is about the packages of another language.
pub fn is_source(name: &str) -> bool {
    matches!(name, "node" | "nodejs" | "npm" | "python" | "python-pypi" | "pypi" | "cargo" | "rust")
}

pub const HELP: &str = "krait install [npm|pypi|rust [PACKAGE]]
  krait install npm lodash@4.17.21
  krait install pypi 'packaging==24.2'
  krait install rust 'libm@=0.2.15'

With just a package source, restore its saved dependencies. With no arguments,
restore all sources recorded for this project. See `krait guide packages` for calls from Krait.";

/// Project-owned inputs to record in the offline inventory, before resolution.
pub const INPUTS: &[(&str, &str)] = &[
    ("npm", NPM), ("npm", "interop/npm/package-lock.json"), ("pypi", PYPI),
    ("rust", CARGO), ("rust", "interop/rust/Cargo.lock"), ("rust", "interop/rust/krait.rs"), ("rust", "interop/rust/src/lib.rs"),
];

/// The nearest manifest owns its whole source tree. A standalone source uses
/// its own directory, including when the compiler is started elsewhere.
pub fn root(start: &Path) -> Result<PathBuf, String> {
    let dir = match manifest::find(start) {
        Some(path) => path.parent().unwrap().to_owned(),
        None if start.is_dir() => start.to_owned(),
        None => start.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_owned(),
    };
    dir.canonicalize().map_err(|e| format!("cannot find {}: {e}", dir.display()))
}

pub fn install(args: &[String]) -> Result<(), String> {
    let usage = HELP.lines().next().unwrap();
    let (manager, spec) = match args {
        [] => (None, None),
        [manager] => (Some(manager.as_str()), None),
        [manager, spec] if !spec.trim().is_empty() && !spec.starts_with('-') && !spec.contains(['\n','\r','\0']) =>
            (Some(manager.as_str()), Some(spec.as_str())),
        _ => return Err(format!("expected `{usage}`; install one package per command")),
    };
    let root = root(Path::new("."))?;
    let managers: Vec<&str> = match manager {
        Some("node" | "nodejs" | "npm") => vec!["npm"],
        Some("python" | "python-pypi" | "pypi") => vec!["pypi"],
        Some("cargo" | "rust") => vec!["rust"],
        Some(name) => return Err(format!("unknown package source `{name}`; use npm, pypi or rust")),
        None => MANAGERS.iter().filter(|(_, path)| root.join(path).is_file()).map(|(name, _)| *name).collect(),
    };
    if managers.is_empty() {
        return Err(format!("no foreign packages to restore in {}; use {usage}", root.display()));
    }
    let state = root.join(".krait");
    fs::create_dir_all(&state).map_err(|e| format!("cannot create {}: {e}", state.display()))?;
    // The OS releases this lock on exit, including when an install is interrupted.
    let file = state.join("install.lock");
    let lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&file)
        .map_err(|e| format!("cannot open {}: {e}", file.display()))?;
    lock.lock().map_err(|e| format!("cannot lock {}: {e}", file.display()))?;
    for manager in managers {
        match manager {
            "npm" => node::install(&root, spec)?,
            "pypi" => python::install(&root, spec)?,
            _ => rust::install(&root, spec)?,
        }
        if let Some(s) = spec {
            println!("installed {s} ({manager}) in {}", root.display());
        } else {
            println!("restored {manager} packages in {}", root.display());
        }
    }
    Ok(())
}

/// Keep generated C and C++ inputs until the linker has finished reading them.
#[derive(Default)]
pub struct Native {
    pub flags: Vec<String>,
    _scratch: Option<Scratch>,
}

pub fn native(file: &str, program: &Program, c: &str, roots: &[String], target: Option<&str>, static_link: bool) -> Result<Native, String> {
    let root = root(Path::new(file))?;
    let cargo = root.join(CARGO).is_file();
    if !cargo && !program.items.iter().any(|i| matches!(i, Item::Fn(f)
        if f.rust_path.is_some() || matches!(f.c_symbol.as_deref(), Some("krait_py_package_call" | "krait_node_call")))) {
        return Ok(Native::default());
    }
    let imports = audit::native_imports(program, c, roots);
    let wrappers = bindings::source(program, &imports);
    if !wrappers.is_empty() && !cargo {
        return Err("Rust bindings need a Cargo project; run `krait install rust CRATE`".into());
    }
    let py = imports.contains("krait_py_package_call");
    let js = imports.contains("krait_node_call");
    let mut native = Native::default();
    if js || py {
        if py && !root.join(PYPI).is_file() {
            return Err("Python package calls need a project environment; run `krait install pypi PACKAGE`".into());
        }
        if js && !root.join(NPM).is_file() {
            return Err("Node package calls need a project installation; run `krait install npm PACKAGE`".into());
        }
        let host = match std::env::consts::OS {
            "macos" => format!("{}-apple-darwin", std::env::consts::ARCH),
            os => format!("{}-unknown-{os}-{}", std::env::consts::ARCH, if cfg!(target_env = "musl") { "musl" } else { "gnu" }),
        };
        if static_link || target.is_some_and(|t| t.replace("arm64-", "aarch64-") != host) {
            return Err("embedded Python and Node packages need a dynamically linked build for the host".into());
        }
        let scratch = Scratch::temporary("packages")?;
        if py { native.flags.extend(python::flags(&root, &scratch.0)?); }
        if js { native.flags.extend(node::flags(&root, &scratch.0)?); }
        native._scratch = Some(scratch);
    }
    // A user may also declare a C ABI function exported by their Rust adapter.
    let manual = cargo && program.items.iter().any(|i| matches!(i, Item::Fn(f)
        if f.rust_path.is_none() && !f.name.starts_with("std::") && f.c_symbol.as_ref().is_some_and(|s| imports.contains(s))));
    if !wrappers.is_empty() || manual {
        native.flags.extend(rust::flags(&root, target, &wrappers, manual)?);
    }
    Ok(native)
}
