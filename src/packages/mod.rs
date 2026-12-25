//! Foreign packages keep their native package manager's manifest and installation.
//! The C linker gets the host runtime or Cargo archive at the last build step.

mod crates;
mod node;
mod python;
mod rust;

use crate::{ast::{Item, Program}, audit, check::Checked, manifest};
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

/// What the C of a program needs besides itself.
#[derive(Default)]
pub struct Native {
    pub flags: Vec<String>,
    /// Files among the flags, which can change without them.
    pub inputs: Vec<PathBuf>,
    /// Lines of C that go before the program: where this computer has the other languages.
    pub defines: String,
    /// Whether Node.js loads the program: see `runtime/launch.c`.
    pub addon: bool,
}

fn on_path(name: &Path) -> Option<PathBuf> {
    std::env::split_paths(&std::env::var_os("PATH")?).map(|d| d.join(name)).find(|p| p.is_file())
}

/// What an interpreter says about itself, which stays the same as long as `exe` does. Asking
/// it takes a while. `key` says what else the answer depends on.
fn remember(kind: &str, exe: &Path, key: &[&str], ask: impl FnOnce() -> Result<String, String>) -> Result<String, String> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let Ok(stamp) = fs::metadata(exe).and_then(|m| m.modified()) else { return ask() };
    let mut h = DefaultHasher::new();
    // Managers of versions choose one by the folder and by the environment.
    let chosen: Vec<_> = std::env::vars_os().filter(|(k, _)| k.to_str().is_some_and(|k| k.ends_with("_VERSION"))).collect();
    (exe, stamp, key, std::env::current_dir().ok(), chosen).hash(&mut h);
    let kept = crate::cache::root().map(|d| d.join(kind).join(format!("{:016x}", h.finish())));
    if let Some(text) = kept.as_ref().and_then(|p| fs::read_to_string(p).ok()) {
        // One of its files may have gone with an update.
        if text.split(['\0', '\n']).filter(|p| p.starts_with('/')).all(|p| Path::new(p).exists()) {
            return Ok(text);
        }
    }
    let text = ask()?;
    if let Some(p) = &kept {
        // Without a cache the next run asks again.
        let _ = crate::cache::private_dir(p.parent().unwrap_or(p)).and_then(|_| fs::write(p, &text));
    }
    Ok(text)
}

/// The folders with files of the program that starts in `main`, where its modules in other
/// languages are too.
fn source_dirs(main: &str) -> Vec<PathBuf> {
    let std = crate::loader::std_files();
    // The first entry stands for `main`.
    let modules = crate::ast::module_files().into_iter().zip(std).skip(1).filter(|(_, std)| !std).map(|(f, _)| f);
    let mut dirs: Vec<PathBuf> = Vec::new();
    for file in std::iter::once(main.to_string()).chain(modules) {
        let dir = Path::new(&file).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
        if let Some(dir) = dir.canonicalize().ok().filter(|d| !dirs.contains(d)) {
            dirs.push(dir);
        }
    }
    dirs
}

pub fn native(file: &str, program: &Program, checked: &Checked, c: &str, roots: &[String], target: Option<&str>, static_link: bool) -> Result<Native, String> {
    let root = root(Path::new(file))?;
    let mut native = Native::default();
    let python = c.contains(crate::codegen_c::foreign::PYTHON);
    native.addon = c.contains(crate::codegen_c::foreign::JS);
    if python || native.addon {
        let host = match std::env::consts::OS {
            "macos" => format!("{}-apple-darwin", std::env::consts::ARCH),
            os => format!("{}-unknown-{os}-{}", std::env::consts::ARCH, if cfg!(target_env = "musl") { "musl" } else { "gnu" }),
        };
        if static_link || target.is_some_and(|t| t.replace("arm64-", "aarch64-") != host) {
            return Err("a program that uses Python or JavaScript is built for the computer that has it, and not with `--static`".into());
        }
    }
    if python {
        native.defines.push_str(&python::defines(&root, &source_dirs(file))?);
    }
    if native.addon {
        native.defines.push_str(&node::defines(&root)?);
    }
    let cargo = root.join(CARGO).is_file();
    let calls = c.contains(crate::codegen_c::foreign::RUST);
    if !cargo && !calls {
        return Ok(native);
    }
    let imports = audit::native_imports(program, c, roots);
    let glue = crate::glue::generate(file, program, checked, |s| imports.contains(s) || std::env::var_os("KRAIT_ALL_RUST").is_some());
    // A user may also declare a C ABI function exported by their Rust adapter.
    let manual = cargo && program.items.iter().any(|i| matches!(i, Item::Fn(f)
        if f.foreign.is_none() && !f.name.starts_with("std::") && f.c_symbol.as_ref().is_some_and(|s| imports.contains(s))));
    if calls || manual {
        let (flags, archive) = rust::build(cargo.then_some(&root), target, calls.then_some(&glue), manual)?;
        native.flags.extend(flags);
        native.inputs.push(archive);
    }
    Ok(native)
}
