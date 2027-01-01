//! npm packages, which npm installs, and the Node.js that runs a program which uses them.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

/// The oldest one in which `import()` works everywhere.
const OLDEST: (u32, u32) = (20, 12);

/// The Node.js that a program starts with: the one that the user names, or the first one on
/// `PATH`. A program that is moved to another computer looks for one there.
fn interpreter() -> Result<PathBuf, String> {
    let named = env::var_os("SAANRU_NODE").filter(|v| !v.is_empty());
    let what = named.clone().map_or("node".into(), PathBuf::from);
    // The name on `PATH` may belong to a manager of versions, which takes its time.
    let ask = |node: &Path| -> Result<String, String> {
        let missing = |e: std::io::Error| match named {
            Some(_) => format!("cannot run {}, which SAANRU_NODE names: {}", node.display(), e),
            None => "the program uses JavaScript, and there is no `node` on PATH; install Node.js 20.12 or newer, or set SAANRU_NODE to one".to_string(),
        };
        let out = Command::new(node).args(["-p", "process.versions.node + '\\n' + process.execPath"]).output().map_err(missing)?;
        if !out.status.success() {
            return Err(format!("cannot use {}: {}", node.display(), String::from_utf8_lossy(&out.stderr).trim()));
        }
        String::from_utf8(out.stdout).map_err(|_| "the path of Node.js must be UTF-8".to_string())
    };
    let found = if what.components().count() > 1 { Some(what.clone()) } else { super::on_path(&what) };
    let text = super::remember("node", found.as_deref().unwrap_or(&what), &["node"], || ask(&what))?;
    let (version, exe) = text.trim_end().split_once('\n').ok_or("Node.js gave no answer about its version")?;
    let mut parts = version.split('.').map(|n| n.parse().unwrap_or(0));
    if (parts.next().unwrap_or(0), parts.next().unwrap_or(0)) < OLDEST {
        return Err(format!("Saanru needs Node.js {}.{} or newer, and {} is {}", OLDEST.0, OLDEST.1, exe, version));
    }
    Ok(exe.into())
}

/// Lines of C that tell the program which Node.js to start, and where its packages are.
pub fn defines(root: &Path) -> Result<String, String> {
    let node = interpreter()?;
    let packages = root.join("interop/npm");
    let mut code = String::new();
    for (name, value) in [("NODE", &node), ("ROOT", &packages)] {
        let value = value.to_str().ok_or("the path of the program must be UTF-8")?;
        code.push_str(&format!("#define SAANRU_JS_{} {}\n", name, crate::codegen_c::c_string(value)));
    }
    Ok(code)
}

/// A program of Node.js, which finds the one that `SAANRU_NODE` names first.
pub fn with_own_node(program: &Path) -> Result<Command, String> {
    let mut c = Command::new(program);
    if let Some(own) = beside_node() {
        let path = env::var_os("PATH").unwrap_or_default();
        c.env("PATH", env::join_paths(std::iter::once(own).chain(env::split_paths(&path))).map_err(|e| e.to_string())?);
    }
    Ok(c)
}

pub fn is_there() -> bool {
    let name = if cfg!(windows) { "node.exe" } else { "node" };
    beside_node().is_some_and(|dir| dir.join(name).is_file()) || super::on_path(Path::new(name)).is_some()
}

/// npm for the packages in `dir`. `SAANRU_NODE` comes with its own npm, so that packages with
/// native code are for the same one.
fn npm(dir: &Path, command: &str, offline: bool) -> Result<Command, String> {
    let mut npm = with_own_node(Path::new(NPM))?;
    if offline {
        npm.env("npm_config_offline", "true");
    }
    npm.current_dir(dir).arg(command).arg("--prefix").arg(dir)
        .args(["--global=false", "--workspaces=false", "--package-lock=true", "--no-audit", "--no-fund"]);
    Ok(npm)
}

const NPM: &str = if cfg!(windows) { "npm.cmd" } else { "npm" };

fn beside_node() -> Option<PathBuf> {
    let node = env::var_os("SAANRU_NODE").filter(|v| !v.is_empty())?;
    Path::new(&node).parent().map(Path::to_path_buf)
}

pub fn has_npm() -> bool {
    beside_node().is_some_and(|dir| dir.join(NPM).is_file()) || super::on_path(Path::new(NPM)).is_some()
}

fn run(npm: &mut Command) -> Result<(), String> {
    let status = npm.status().map_err(|e| format!("cannot run npm: {}", e))?;
    if status.success() { Ok(()) } else { Err(format!("npm failed with {}", status)) }
}

/// Writes the first `package.json`, and says whether it did.
fn begin(dir: &Path) -> Result<bool, String> {
    fs::create_dir_all(dir).map_err(|e| format!("cannot create {}: {}", dir.display(), e))?;
    super::ignore(dir, super::Source::Npm.ignored())?;
    let manifest = dir.join("package.json");
    let new = !manifest.exists();
    if new {
        fs::write(&manifest, "{\"private\":true}\n").map_err(|e| format!("cannot write {}: {}", manifest.display(), e))?;
    }
    Ok(new)
}

/// Takes the packages `remove` out of the project, and installs what `add` names, such as
/// `lodash@^3`. The caller puts the files back if this fails.
pub fn change(root: &Path, add: &[String], remove: &[String]) -> Result<(), String> {
    let dir = root.join("interop/npm");
    begin(&dir)?;
    for (command, what) in [("uninstall", remove), ("install", add)] {
        if !what.is_empty() {
            run(npm(&dir, command, false)?.args(["--save", "--"]).args(what))?;
        }
    }
    Ok(())
}

pub fn install(root: &Path, spec: Option<&str>, offline: bool) -> Result<(), String> {
    if spec.is_some_and(|s| s.trim().is_empty() || s.starts_with('-') || s.contains(['\r', '\n', '\0'])) {
        return Err("expected an npm package name, versioned spec or local package path".into());
    }
    let dir = root.canonicalize().map_err(|e| e.to_string())?.join("interop/npm");
    let restore = spec.is_none() && dir.join("package-lock.json").is_file();
    let mut npm = npm(&dir, if restore { "ci" } else { "install" }, offline)?;
    if let Some(spec) = spec {
        // npm runs under interop/npm. Resolve local specs at the caller, including tarballs.
        let local = spec.strip_prefix("file:").unwrap_or(spec);
        let path = Path::new(local);
        npm.args(["--save", "--"]);
        if spec.starts_with("file:") || path.is_absolute() || local == "." || local == ".." ||
                local.starts_with("./") || local.starts_with("../") || local.ends_with(".tgz") && path.is_file() {
            let full = path.canonicalize().map_err(|e| format!("cannot open npm package {}: {}", path.display(), e))?;
            npm.arg(format!("file:{}", full.display()));
        } else {
            npm.arg(spec);
        }
    }
    let new = begin(&dir)?;
    let result = run(&mut npm);
    if new && result.is_err() { let _ = fs::remove_file(dir.join("package.json")); }
    result
}
