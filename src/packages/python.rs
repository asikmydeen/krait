//! A project virtual environment managed by pip, and what a program has to know to start its
//! CPython.

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn python(root: &Path) -> PathBuf {
    root.join(if cfg!(windows) { ".saanru/python/Scripts/python.exe" } else { ".saanru/python/bin/python" })
}

fn run(command: &mut Command, what: &str) -> Result<(), String> {
    let status = command.status().map_err(|e| format!("cannot run {}: {}", what, e))?;
    if status.success() { Ok(()) } else { Err(format!("{} failed ({})", what, status)) }
}

/// PEP 503 treats runs of '-', '_' and '.' in distribution names as interchangeable.
pub fn distribution(requirement: &str) -> String {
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

pub fn install(root: &Path, spec: Option<&str>, offline: bool) -> Result<(), String> {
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
    pip(&root, &file, update.as_deref(), &[], offline)
}

pub fn has_python(root: &Path) -> bool {
    python(root).is_file() || configured().is_some() || super::on_path(Path::new(PYTHON)).is_some()
}

const PYTHON: &str = if cfg!(windows) { "python.exe" } else { "python3" };

fn configured() -> Option<OsString> {
    std::env::var_os("SAANRU_PYTHON").filter(|v| !v.is_empty())
}

/// Makes the environment of the project what its requirements ask for, or what `text` does,
/// which is then the text of the file. `gone` are packages that it does not name any more.
pub fn change(root: &Path, text: &str, gone: &[String]) -> Result<(), String> {
    pip(root, &root.join(super::PYPI), Some(text), gone, false)
}

fn pip(root: &Path, file: &Path, update: Option<&str>, gone: &[String], offline: bool) -> Result<(), String> {
    let exe = python(root);
    if !exe.is_file() || !root.join(".saanru/python/pyvenv.cfg").is_file() {
        let mut create = Command::new(configured().unwrap_or_else(|| PYTHON.into()));
        create.args(["-I", "-m", "venv"]).arg(root.join(".saanru/python"));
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
    if let Some(src) = update {
        fs::create_dir_all(file.parent().unwrap()).map_err(|e| e.to_string())?;
        fs::write(&tmp, src).map_err(|e| format!("cannot write {}: {}", tmp.display(), e))?;
    }
    let pip = |command: &str| {
        let mut pip = Command::new(&exe);
        pip.current_dir(root).args(["-I", "-m", "pip", "--require-virtualenv", "--disable-pip-version-check", "--no-input", command])
            .env_remove("PIP_TARGET").env_remove("PIP_PREFIX").env_remove("PIP_USER");
        if offline { pip.env("PIP_NO_INDEX", "1"); }
        pip
    };
    let install = || run(pip("install").arg("-r").arg(if update.is_some() { &tmp } else { file }), "pip install");
    let result = install().and_then(|_| {
        if gone.is_empty() { return Ok(()); }
        run(pip("uninstall").arg("-y").args(gone), "pip uninstall")?;
        // One of them may be what another package needs, which pip does not look at.
        install()
    });
    if update.is_some() {
        if result.is_ok() {
            if let Err(e) = fs::rename(&tmp, file) {
                let _ = fs::remove_file(&tmp);
                return Err(format!("cannot update {}: {}", file.display(), e));
            }
        } else {
            let _ = fs::remove_file(&tmp);
        }
    }
    result
}

/// The interpreter whose libpython and packages a program gets: the one that the user names,
/// that of the project, or the first one on `PATH`.
fn interpreter(root: &Path) -> Result<PathBuf, String> {
    if let Some(exe) = configured() {
        return Ok(PathBuf::from(exe));
    }
    let own = python(root);
    if own.is_file() {
        return Ok(own);
    }
    if root.join(super::PYPI).is_file() {
        return Err("the Python packages of the project are not installed here; run `saanru install pypi`".into());
    }
    let found = super::on_path(Path::new("python3")).or_else(|| super::on_path(Path::new("python")));
    found.ok_or_else(|| "the program uses Python, and there is no `python3` on PATH; install Python 3.9 or newer, or set SAANRU_PYTHON to one".into())
}

// What the runtime has to know to start the interpreter without running it: the library,
// where its own modules are, the executable for child processes, and the packages. Those of
// the interpreter itself it finds alone.
const CONFIG: &str = r#"
import os, sys, sysconfig
if sys.implementation.name != 'cpython' or sys.version_info < (3, 9):
    sys.exit('Saanru needs CPython 3.9 or newer, and this is ' + sys.version.split()[0])
var = lambda key: sysconfig.get_config_var(key) or ''
version = var('LDVERSION') or var('VERSION')
names = [var('INSTSONAME'), var('LDLIBRARY'), 'libpython' + version + '.dylib', 'libpython' + version + '.so', 'libpython' + version + '.so.1.0']
dirs = [var('LIBDIR'), os.path.join(sys.base_prefix, 'lib'), os.path.join(var('LIBDIR'), var('MULTIARCH')), var('PYTHONFRAMEWORKPREFIX')]
found = [p for d in dirs for n in names if d and n for p in [os.path.join(d, n)] if os.path.isfile(p) and not p.endswith('.a')]
if not found:
    sys.exit('it has no shared library; on Debian and Ubuntu that is the package libpython' + var('VERSION') + ', and the Pythons of uv, Homebrew and python.org have it')
venv = sys.prefix != sys.base_prefix
site = [p for p in dict.fromkeys(sysconfig.get_path(k) for k in ('purelib', 'platlib')) if p] if venv else []
print('\0'.join([found[0], sys.base_prefix, sys.executable, *site]), end='')
"#;

/// Lines of C that tell the runtime about the interpreter, and in which folders the modules
/// are that come with the program.
pub fn defines(root: &Path, modules: &[PathBuf]) -> Result<String, String> {
    let exe = interpreter(root)?;
    let text = super::remember("python", &exe, &[CONFIG], || {
        let out = Command::new(&exe).args(["-I", "-c", CONFIG]).output().map_err(|e| format!("cannot run {}: {}", exe.display(), e))?;
        if !out.status.success() {
            return Err(format!("cannot use {}: {}", exe.display(), String::from_utf8_lossy(&out.stderr).trim()));
        }
        String::from_utf8(out.stdout).map_err(|_| "the paths of Python must be UTF-8".to_string())
    })?;
    let parts: Vec<&str> = text.split('\0').collect();
    let [library, home, exe, sites @ ..] = parts.as_slice() else { return Err("Python gave no answer about its installation".into()) };
    let joined = |paths: Vec<PathBuf>| -> Result<String, String> {
        let all = std::env::join_paths(paths).map_err(|e| format!("Python cannot look for modules there: {}", e))?;
        all.into_string().map_err(|_| "the path of the program must be UTF-8".to_string())
    };
    let sites = joined(sites.iter().map(PathBuf::from).collect())?;
    let modules = joined(modules.to_vec())?;
    let mut code = String::new();
    for (name, value) in [("LIBRARY", *library), ("HOME", home), ("EXE", exe), ("SITE", &sites), ("MODULES", &modules)] {
        code.push_str(&format!("#define SAANRU_PY_{} {}\n", name, crate::codegen_c::c_string(value)));
    }
    Ok(code)
}
