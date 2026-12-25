//! Install npm packages with npm and compile the adapter for the shared Node runtime.

use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

struct Node {
    bin: PathBuf,
    include: PathBuf,
    library: PathBuf,
    uv: Option<PathBuf>,
}

/// A standalone `node` binary may provide headers without a linkable libnode. Ask
/// the running Node which library it loaded, so its headers and addon ABI match.
fn development_node() -> Result<Node, String> {
    let candidates = if let Some(prefix) = env::var_os("KRAIT_NODE_PREFIX") {
        vec![PathBuf::from(prefix).join("bin/node")]
    } else {
        let mut paths = vec![PathBuf::from("node")];
        if cfg!(target_os = "macos") {
            paths.extend(["/opt/homebrew/opt/node/bin/node".into(), "/usr/local/opt/node/bin/node".into()]);
        } else {
            paths.push("/usr/bin/node".into());
        }
        paths
    };
    let probe = r#"const paths = process.report.getReport().sharedObjects;
        [process.execPath, ...['libnode', 'libuv'].map(name => paths.find(p =>
          require('node:path').basename(p).startsWith(name + '.')) || '')].join('\n')"#;
    for node in candidates {
        let Ok(out) = Command::new(node).args(["-p", probe]).output() else { continue };
        if !out.status.success() { continue }
        let output = String::from_utf8_lossy(&out.stdout);
        let mut lines = output.lines();
        let (Some(exe), Some(library)) = (lines.next(), lines.next()) else { continue };
        let Some(bin) = Path::new(exe).parent() else { continue };
        let Some(prefix) = bin.parent() else { continue };
        let include = prefix.join("include/node");
        let library = PathBuf::from(library);
        let uv = lines.next().filter(|s| !s.is_empty()).map(PathBuf::from);
        if include.join("node.h").is_file() && library.is_file() {
            return Ok(Node { bin: bin.into(), include, library, uv });
        }
    }
    Err("cannot find Node.js with matching headers and shared libnode; install libnode-dev on Debian/Ubuntu or Homebrew node on macOS, or set KRAIT_NODE_PREFIX to its installation prefix".into())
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
    match development_node() {
        Ok(node) => {
            let path = env::var_os("PATH").unwrap_or_default();
            let paths = std::iter::once(node.bin).chain(env::split_paths(&path));
            npm.env("PATH", env::join_paths(paths).map_err(|e| e.to_string())?);
        }
        Err(e) if env::var_os("KRAIT_NODE_PREFIX").is_some() => return Err(e),
        Err(_) => {}  // npm can install JavaScript packages without the development headers.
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
    result?;
    // Node resolves import() relative to its containing module. A real module here
    // gives the ESM loader the project's import conditions and package search path.
    let support = dir.join(".krait");
    fs::create_dir_all(&support).map_err(|e| format!("cannot create {}: {}", support.display(), e))?;
    let loader = support.join("import.cjs");
    let source = "module.exports = specifier => import(specifier);\n";
    if fs::read_to_string(&loader).ok().as_deref() != Some(source) {
        let temp = support.join(format!("import-{}.tmp", std::process::id()));
        fs::write(&temp, source).and_then(|_| fs::rename(&temp, &loader))
            .map_err(|e| format!("cannot install {}: {}", loader.display(), e))?;
    }
    Ok(())
}

pub fn flags(root: &Path, scratch: &Path) -> Result<Vec<String>, String> {
    let node = development_node()?;
    let manifest = root.join("interop/npm/package.json");
    let anchor = manifest.canonicalize().map_err(|e| format!("cannot open {}: {}; run `krait install npm <package>`", manifest.display(), e))?;
    let path = anchor.to_str().ok_or("the npm installation path must be UTF-8")?;
    // A C string literal, passed directly to the compiler as a single argument.
    let literal: String = path.bytes().map(|b| format!("\\{:03o}", b)).collect();
    let source = scratch.join("node_shim.cc");
    let object = scratch.join("node_shim.o");
    fs::write(&source, include_bytes!("../../examples/nodelib/node_shim.cc")).map_err(|e| format!("cannot write {}: {}", source.display(), e))?;
    let cxx = env::var_os("CXX").unwrap_or_else(|| "c++".into());
    let mut compiler = Command::new(cxx);
    if let Some(prefix) = node.uv.as_deref().and_then(Path::parent).and_then(Path::parent) {
        compiler.arg("-I").arg(prefix.join("include"));
    }
    let output = compiler.args(["-std=c++20", "-fPIC", "-c"]).arg(&source)
        .arg("-I").arg(&node.include).arg(format!("-DKRAIT_NPM_ANCHOR=\"{}\"", literal))
        .arg("-o").arg(&object).output().map_err(|e| format!("cannot start the C++ compiler for libnode: {}", e))?;
    if !output.status.success() {
        return Err(format!("cannot compile the Node.js adapter with {}: {}", node.include.display(), String::from_utf8_lossy(&output.stderr).trim_end()));
    }
    let lib_dir = node.library.parent().ok_or("invalid libnode path")?;
    let mut args = vec![object.display().to_string(), node.library.display().to_string(),
        "-Xlinker".into(), "-rpath".into(), "-Xlinker".into(), lib_dir.display().to_string(),
        if cfg!(target_os = "macos") { "-lc++".into() } else { "-lstdc++".into() }];
    if let Some(uv) = node.uv { args.push(uv.display().to_string()); }
    Ok(args)
}
