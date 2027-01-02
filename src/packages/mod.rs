//! Foreign packages keep their native package manager's manifest and installation.
//! The C linker gets the host runtime or Cargo archive at the last build step.

#[cfg(not(target_os = "wasi"))]
mod crates;
pub mod needs;
mod node;
mod python;
mod rust;
pub mod tailwind;
mod window;

use crate::{ast::{Item, Program}, audit, check::Checked, manifest};
use std::fs;
use std::path::{Path, PathBuf};

const NPM: &str = "interop/npm/package.json";
const PYPI: &str = "interop/python/requirements.txt";
const CARGO: &str = "interop/rust/Cargo.toml";

/// Where packages of other languages come from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Source { Npm, Pypi, Rust }

impl Source {
    const ALL: [Source; 3] = [Source::Npm, Source::Pypi, Source::Rust];

    /// The one that `saanru install NAME` means.
    fn named(name: &str) -> Option<Source> {
        match name {
            "node" | "nodejs" | "npm" => Some(Source::Npm),
            "python" | "python-pypi" | "pypi" => Some(Source::Pypi),
            "cargo" | "rust" => Some(Source::Rust),
            _ => None,
        }
    }

    fn name(self) -> &'static str {
        ["npm", "pypi", "rust"][self as usize]
    }

    /// What people call it.
    fn place(self) -> &'static str {
        ["npm", "PyPI", "crates.io"][self as usize]
    }

    /// The file of a project with what it needs of it.
    fn file(self) -> &'static str {
        [NPM, PYPI, CARGO][self as usize]
    }

    /// The `.gitignore` next to that file: what `saanru install` can make again.
    fn ignored(self) -> &'static str {
        ["node_modules/\n", "", "target/\n"][self as usize]
    }

    /// An error if the program that installs its packages is not there.
    fn tool(self, root: &Path) -> Result<(), String> {
        let (found, name, get) = match self {
            Source::Npm => (node::has_npm(), "npm", "install Node.js, which has it"),
            Source::Pypi => (python::has_python(root), "python3", "install Python 3.9 or newer"),
            Source::Rust => (on_path(Path::new(if cfg!(windows) { "cargo.exe" } else { "cargo" })).is_some(), "cargo", "install Rust from https://rustup.rs"),
        };
        if found { Ok(()) } else { Err(format!("there is no `{name}` on the PATH, and it installs packages of {}; {get}", self.place())) }
    }
}

/// Whether `saanru install NAME` is about the packages of another language.
pub fn is_source(name: &str) -> bool {
    Source::named(name).is_some()
}

pub const HELP: &str = "saanru install [PACKAGE...] [--offline]
saanru install npm|pypi|rust [PACKAGE] [--offline]
  saanru install router                      a package of Saanru, see docs/PACKAGES.md
  saanru install npm lodash@4.17.21
  saanru install pypi 'packaging==24.2'
  saanru install rust 'libm@=0.2.15'
  saanru install rust tokio --features rt,net --no-default-features

With no arguments, install the packages of saanru.toml, what they need of npm, PyPI and
crates.io, and what is listed under interop/. With just a package source, only what is listed
for that. See `saanru guide packages` for calls from Saanru.";

const USAGE: &str = "saanru install npm|pypi|rust [PACKAGE]";

/// Project-owned inputs to record in the offline inventory, before resolution.
pub const INPUTS: &[(&str, &str)] = &[
    ("npm", NPM), ("npm", "interop/npm/package-lock.json"), ("pypi", PYPI),
    ("rust", CARGO), ("rust", "interop/rust/Cargo.lock"), ("rust", "interop/rust/saanru.rs"), ("rust", "interop/rust/src/lib.rs"),
];

/// The nearest manifest owns its whole source tree. A standalone source uses
/// its own directory, including when the compiler is started elsewhere.
pub fn root(start: &Path) -> Result<PathBuf, String> {
    let dir = match manifest::find(start) {
        // An installed package uses what the project around it has.
        Some(path) => crate::registry::graph::project(path.parent().unwrap()).to_owned(),
        None if start.is_dir() => start.to_owned(),
        None => start.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new(".")).to_owned(),
    };
    dir.canonicalize().map_err(|e| format!("cannot find {}: {e}", dir.display()))
}

/// Writes a `.gitignore`. One that is there already is the user's.
fn ignore(dir: &Path, text: &str) -> Result<(), String> {
    let file = dir.join(".gitignore");
    if file.exists() {
        return Ok(());
    }
    fs::write(&file, text).map_err(|e| format!("cannot write {}: {e}", file.display()))
}

/// The files under `interop/` and `.saanru` for this process alone.
fn alone(root: &Path) -> Result<fs::File, String> {
    let state = root.join(".saanru");
    fs::create_dir_all(&state).map_err(|e| format!("cannot create {}: {e}", state.display()))?;
    ignore(&state, "*\n")?;
    // The OS releases this lock on exit, including when an install is interrupted.
    let file = state.join("install.lock");
    let lock = fs::OpenOptions::new().create(true).truncate(false).read(true).write(true).open(&file)
        .map_err(|e| format!("cannot open {}: {e}", file.display()))?;
    lock.lock().map_err(|e| format!("cannot lock {}: {e}", file.display()))?;
    Ok(lock)
}

/// Whether the project in `root` lists packages of another language.
pub fn has_any(root: &Path) -> bool {
    Source::ALL.iter().any(|s| root.join(s.file()).is_file())
}

/// Installs what the project lists for `source`.
fn restore(source: Source, root: &Path, offline: bool) -> Result<(), String> {
    match source {
        Source::Npm => node::install(root, None, offline),
        Source::Pypi => python::install(root, None, offline),
        Source::Rust => rust::install(root, None, &rust::Features::default(), offline),
    }
}

/// `saanru install npm|pypi|rust [PACKAGE]`.
pub fn install(line: &crate::flags::Line, offline: bool) -> Result<(), String> {
    let (name, spec) = match &line.files[..] {
        [source] => (source, None),
        [source, spec] if !spec.trim().is_empty() && !spec.starts_with('-') && !spec.contains(['\n','\r','\0']) => (source, Some(spec.as_str())),
        [_, _] => return Err(format!("expected `{USAGE}`")),
        _ => return Err(format!("expected `{USAGE}`; install one package per command")),
    };
    let source = Source::named(name).ok_or_else(|| format!("unknown package source `{name}`; use npm, pypi or rust"))?;
    let features = rust::Features { list: line.value("--features"), no_default: line.has("--no-default-features") };
    only_rust(line, source == Source::Rust && spec.is_some())?;
    let root = root(Path::new("."))?;
    if spec.is_none() && !root.join(source.file()).is_file() {
        return Err(format!("`{name}` has nothing to restore here, there is no {}; add a package with `saanru install {name} PACKAGE`", source.file()));
    }
    source.tool(&root)?;
    let _alone = alone(&root)?;
    let Some(spec) = spec else {
        restore(source, &root, offline)?;
        println!("restored {} packages in {}", source.name(), root.display());
        return Ok(());
    };
    match source {
        Source::Npm => node::install(&root, Some(spec), offline)?,
        Source::Pypi => python::install(&root, Some(spec), offline)?,
        Source::Rust => rust::install(&root, Some(spec), &features, offline)?,
    }
    needs::adopt(&root, source, spec)?;
    println!("installed {spec} ({}) in {}", source.name(), root.display());
    Ok(())
}

/// Refuses the flags for crates where there is none.
pub fn only_rust(line: &crate::flags::Line, is_crate: bool) -> Result<(), String> {
    match ["--features", "--no-default-features"].into_iter().find(|f| line.has(f)) {
        Some(flag) if !is_crate => Err(format!("`{flag}` is about one crate of Rust; write `saanru install rust CRATE {flag}{}`", if flag == "--features" { " a,b" } else { "" })),
        _ => Ok(()),
    }
}

/// Installs what the folder of a program without a `saanru.toml` lists under `interop/`.
pub fn restore_all(root: &Path, offline: bool) -> Result<(), String> {
    let done = needs::settle(root, &[], true, offline)?;
    done.report();
    done.restore()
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
    /// Those of a window, and of what a phone does by itself. They are among the flags, and may be there for this build only.
    window: Vec<crate::objects::Object>,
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
    if c.contains(crate::codegen_c::WINDOW) {
        let (object, flags) = window::build(target, static_link)?;
        native.flags.push(object.path.display().to_string());
        native.flags.extend(flags);
        native.inputs.push(object.path.clone());
        native.window.push(object);
        let files = crate::ui::files::take();
        if !files.is_empty() {
            let object = window::files(&files, target)?;
            native.defines.push_str("#define SAANRU_WINDOW_FILES
");
            native.flags.push(object.path.display().to_string());
            native.inputs.push(object.path.clone());
            native.window.push(object);
        }
    }
    if c.contains(crate::codegen_c::TLS_PHONE) {
        let (object, flags) = window::wire(target)?;
        native.flags.push(object.path.display().to_string());
        native.flags.extend(flags);
        native.inputs.push(object.path.clone());
        native.window.push(object);
    }
    if c.contains(crate::codegen_c::FOLLOW) && cfg!(target_os = "macos") && target.is_none_or(|t| t.ends_with("-darwin")) {
        native.flags.extend(["-framework".to_string(), "CoreServices".to_string()]);
    }
    let cargo = root.join(CARGO).is_file();
    let calls = c.contains(crate::codegen_c::foreign::RUST);
    if !cargo && !calls {
        return Ok(native);
    }
    let imports = audit::native_imports(program, c, roots);
    let glue = crate::glue::generate(file, program, checked, cargo && rust::derives(&root), |s| imports.contains(s));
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
