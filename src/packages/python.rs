//! A project virtual environment managed by pip, and the flags for embedding its CPython.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn python(root: &Path) -> PathBuf {
    root.join(if cfg!(windows) { ".krait/python/Scripts/python.exe" } else { ".krait/python/bin/python" })
}

fn run(command: &mut Command, what: &str) -> Result<(), String> {
    let status = command.status().map_err(|e| format!("cannot run {}: {}", what, e))?;
    if status.success() { Ok(()) } else { Err(format!("{} failed ({})", what, status)) }
}

/// PEP 503 treats runs of '-', '_' and '.' in distribution names as interchangeable.
fn distribution(requirement: &str) -> String {
    if requirement.starts_with('-') { return String::new(); }
    let name = if requirement.ends_with(".whl") && !requirement.contains(" @ ") {
        Path::new(requirement).file_name().and_then(|s| s.to_str()).unwrap_or("").split('-').next().unwrap_or("")
    } else {
        requirement.split(|c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c)).next().unwrap_or("")
    };
    name.split(['-', '_', '.']).filter(|s| !s.is_empty()).collect::<Vec<_>>().join("-").to_ascii_lowercase()
}

fn marker(spec: &str) -> Option<&str> {
    spec.split_once(';').map(|(_, condition)| condition.trim())
}

fn requirement(root: &Path, spec: &str) -> Result<String, String> {
    if spec.is_empty() || spec.starts_with('-') || spec.contains(['\r', '\n', '\0']) || spec.ends_with('\\') {
        return Err("expected a PyPI requirement such as `requests==2.32.5` or a local wheel".into());
    }
    if spec.ends_with(".whl") && Path::new(spec).is_file() {
        let path = Path::new(spec).canonicalize().map_err(|e| e.to_string())?;
        let record = path.strip_prefix(root).map(|p| Path::new(".").join(p)).unwrap_or(path);
        return record.into_os_string().into_string().map_err(|_| "wheel path must be UTF-8".into());
    }
    if distribution(spec).is_empty() || spec.contains("://") && !spec.contains('@') {
        return Err("expected a named PyPI requirement or a local wheel".into());
    }
    Ok(spec.to_string())
}

pub fn install(root: &Path, spec: Option<&str>) -> Result<(), String> {
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let file = root.join("interop/python/requirements.txt");
    let old = match fs::read_to_string(&file) {
        Ok(src) => src,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && spec.is_some() => String::new(),
        Err(e) => return Err(format!("cannot read {}: {}", file.display(), e)),
    };
    let mut update = None;
    if let Some(spec) = spec {
        let spec = requirement(&root, spec.trim())?;
        let name = distribution(&spec);
        let mut new = String::new();
        let mut wrote = false;
        for line in old.split_inclusive('\n') {
            let (have, comment) = line.trim_end().split_once(" #").unwrap_or((line.trim_end(), ""));
            // Distinct environment markers can select different versions of one distribution.
            if distribution(have.trim()) == name && marker(have) == marker(&spec) {
                if !wrote {
                    new.push_str(&spec);
                    if !comment.is_empty() { new.push_str(" #"); new.push_str(comment); }
                    new.push('\n');
                    wrote = true;
                }
            } else {
                new.push_str(line);
            }
        }
        if !wrote {
            if !new.is_empty() && !new.ends_with('\n') { new.push('\n'); }
            new.push_str(&spec);
            new.push('\n');
        }
        if new != old { update = Some(new); }
    }
    let exe = python(&root);
    if !exe.is_file() || !root.join(".krait/python/pyvenv.cfg").is_file() {
        let mut create = Command::new(if cfg!(windows) { "python" } else { "python3" });
        create.args(["-I", "-m", "venv"]).arg(root.join(".krait/python"));
        run(&mut create, "Python venv (requires Python 3 with ensurepip)")?;
    } else {
        // If creating the venv was interrupted after writing pyvenv.cfg, pip may
        // still be missing. Use the venv's own Python to repair it.
        let probe = Command::new(&exe).args(["-I", "-c", "import pip"]).output()
            .map_err(|e| format!("cannot run {}: {}", exe.display(), e))?;
        if !probe.status.success() {
            run(Command::new(&exe).args(["-I", "-m", "ensurepip", "--upgrade"]), "Python ensurepip")?;
        }
    }
    let tmp = file.with_file_name(format!(".requirements-{}.txt", std::process::id()));
    if let Some(src) = &update {
        fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&tmp, src).map_err(|e| format!("cannot write {}: {}", tmp.display(), e))?;
    }
    let mut pip = Command::new(exe);
    pip.current_dir(&root).args(["-I", "-m", "pip", "--require-virtualenv", "--disable-pip-version-check", "--no-input", "install", "-r"])
        .arg(if update.is_some() { &tmp } else { &file }).env_remove("PIP_TARGET").env_remove("PIP_PREFIX").env_remove("PIP_USER");
    let result = run(&mut pip, "pip install");
    if update.is_some() {
        if result.is_ok() {
            if let Err(e) = fs::rename(&tmp, &file) {
                let _ = fs::remove_file(&tmp);
                return Err(format!("cannot update {}: {}", file.display(), e));
            }
        } else {
            let _ = fs::remove_file(&tmp);
        }
    }
    result
}

// Ask the interpreter in the project's venv for its own ABI. Pass the library's full
// path, since several incompatible installations may share a linker search path.
const CONFIG: &str = r#"
import json, sys, sysconfig
from pathlib import Path
if sys.implementation.name != 'cpython' or sys.version_info < (3, 8):
    sys.exit('embedding requires CPython 3.8 or newer')
def var(key): return sysconfig.get_config_var(key) or ''
libdir = Path(var('LIBDIR'))
framework = var('PYTHONFRAMEWORK')
version = var('LDVERSION') or var('VERSION')
candidates = [libdir / var('LDLIBRARY'), libdir / ('libpython' + version + '.dylib'),
              libdir / ('libpython' + version + '.so')]
if framework:
    candidates.append(Path(var('PYTHONFRAMEWORKINSTALLDIR')) / 'Versions' / var('VERSION') / framework)
lib = next((p for p in candidates if p.is_file() and p.suffix != '.a'), None)
includes = list(dict.fromkeys(d for d in (sysconfig.get_path('include'), sysconfig.get_path('platinclude'), var('INCLUDEPY')) if d))
if lib is None or not any((Path(d) / 'Python.h').is_file() for d in includes):
    sys.exit('install matching CPython development headers and shared libpython, then recreate the project venv')
# With -S, sys.prefix on older Pythons names the base installation, even in a venv.
base = str(Path(sys.executable).parent.parent)
scheme = 'venv' if 'venv' in sysconfig.get_scheme_names() else 'posix_prefix'
paths = [sysconfig.get_path(k, scheme, vars={'base': base, 'platbase': base}) for k in ('purelib', 'platlib')]
flags = [*paths, *('-I' + d for d in includes), str(lib), '-Xlinker', '-rpath', '-Xlinker', str(lib.parent)]
sys.stdout.buffer.write(json.dumps(flags, ensure_ascii=False).encode('utf-8'))
"#;

pub fn flags(root: &Path, scratch: &Path) -> Result<Vec<String>, String> {
    let exe = python(&root.canonicalize().map_err(|e| e.to_string())?);
    if !exe.is_file() {
        return Err("project Python environment is missing; run `krait install pypi` to restore it".into());
    }
    let out = Command::new(&exe).args(["-I", "-S", "-c", CONFIG]).output().map_err(|e| format!("cannot run {}: {}", exe.display(), e))?;
    if !out.status.success() { return Err(format!("cannot embed CPython: {}", String::from_utf8_lossy(&out.stderr).trim())); }
    let Some(crate::lsp::Json::Arr(entries)) = crate::lsp::parse(&String::from_utf8_lossy(&out.stdout)) else {
        return Err("invalid CPython build configuration".into());
    };
    let flags = entries.iter().map(|j| j.as_str().map(str::to_owned)).collect::<Option<Vec<_>>>()
        .filter(|args| args.len() >= 4).ok_or("missing CPython build configuration")?;
    let mut source = String::new();
    // Octal escapes preserve path bytes, including quotes, backslashes and newlines.
    for (name, path) in [("PROGRAM", exe.to_str().ok_or("Python path must be UTF-8")?), ("PURELIB", &flags[0]), ("PLATLIB", &flags[1])] {
        use std::fmt::Write;
        let _ = write!(source, "#define KRAIT_PY_{} \"", name);
        for b in path.bytes() { let _ = write!(source, "\\{:03o}", b); }
        source.push_str("\"\n");
    }
    source.push_str(include_str!("../../runtime/python_packages.c"));
    let path = scratch.join("python_packages.c");
    fs::write(&path, source).map_err(|e| format!("cannot write {}: {}", path.display(), e))?;
    let mut args = vec![path.to_str().ok_or("build path must be UTF-8")?.to_string()];
    args.extend_from_slice(&flags[2..]);
    Ok(args)
}
