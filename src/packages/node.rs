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
    let named = env::var_os("KRAIT_NODE").filter(|v| !v.is_empty());
    let what = named.clone().map_or("node".into(), PathBuf::from);
    // The name on `PATH` may belong to a manager of versions, which takes its time.
    let ask = |node: &Path| -> Result<String, String> {
        let missing = |e: std::io::Error| match named {
            Some(_) => format!("cannot run {}, which KRAIT_NODE names: {}", node.display(), e),
            None => "the program uses JavaScript, and there is no `node` on PATH; install Node.js 20.12 or newer, or set KRAIT_NODE to one".to_string(),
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
        return Err(format!("Krait needs Node.js {}.{} or newer, and {} is {}", OLDEST.0, OLDEST.1, exe, version));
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
        code.push_str(&format!("#define KRAIT_JS_{} {}\n", name, crate::codegen_c::c_string(value)));
    }
    Ok(code)
}

pub fn install(root: &Path, spec: Option<&str>) -> Result<(), String> {
    if spec.is_some_and(|s| s.trim().is_empty() || s.starts_with('-') || s.contains(['\r', '\n', '\0'])) {
        return Err("expected an npm package name, versioned spec or local package path".into());
    }
    let dir = root.canonicalize().map_err(|e| e.to_string())?.join("interop/npm");
    if spec.is_none() && !dir.join("package.json").is_file() {
        return Err("no interop/npm/package.json; install an npm package first".into());
    }
    let mut npm = Command::new(if cfg!(windows) { "npm.cmd" } else { "npm" });
    if let Some(node) = env::var_os("KRAIT_NODE").filter(|v| !v.is_empty()) {
        // Its npm, so that packages with native code are for the same one.
        let path = env::var_os("PATH").unwrap_or_default();
        let dirs = Path::new(&node).parent().map(Path::to_path_buf).into_iter().chain(env::split_paths(&path));
        npm.env("PATH", env::join_paths(dirs).map_err(|e| e.to_string())?);
    }
    let restore = spec.is_none() && dir.join("package-lock.json").is_file();
    npm.current_dir(&dir).arg(if restore { "ci" } else { "install" }).arg("--prefix").arg(&dir)
        .args(["--global=false", "--workspaces=false", "--package-lock=true", "--no-audit", "--no-fund"]);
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
    fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {}", dir.display(), e))?;
    let manifest = dir.join("package.json");
    let new = !manifest.exists();
    if new {
        fs::write(&manifest, "{\"private\":true}\n").map_err(|e| format!("cannot write {}: {}", manifest.display(), e))?;
    }
    let result = npm.status().map_err(|e| format!("cannot run npm: {}", e))
        .and_then(|s| if s.success() { Ok(()) } else { Err(format!("npm failed with {}", s)) });
    if new && result.is_err() { let _ = fs::remove_file(&manifest); }
    result
}
