//! `krait run` on native code: the program is built once with the C compiler,
//! kept in a per-user cache, and replaces this process on every later run.
//!
//! An entry is a directory holding the executable and the exact C it came
//! from. The C starts with a comment naming the compiler and its flags, so
//! comparing that one file decides whether the entry still fits.

use std::collections::hash_map::DefaultHasher;
#[cfg(unix)]
use std::ffi::OsString;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime};

/// Entries kept; the least recently used go first.
const KEEP: usize = 200;
const HOUR: Duration = Duration::from_secs(3600);

pub struct Build<'a> {
    pub c: &'a str,
    pub cc_flags: Vec<String>,
    pub links: Vec<String>,
    /// What it needs of other languages.
    pub packages: &'a crate::packages::Native,
}

/// Where everything that Krait keeps between runs is.
pub fn root() -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = var("KRAIT_CACHE") {
        return Some(dir);
    }
    if let Some(dir) = var("XDG_CACHE_HOME") {
        return Some(dir.join("krait"));
    }
    if cfg!(windows) {
        return var("LOCALAPPDATA").map(|dir| dir.join("krait").join("cache"));
    }
    let home = var("HOME")?;
    Some(if cfg!(target_os = "macos") { home.join("Library/Caches/krait") } else { home.join(".cache/krait") })
}

pub fn private_dir(path: &Path) -> std::io::Result<()> {
    let mut b = std::fs::DirBuilder::new();
    b.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
    b.create(path)
}

fn modified(path: &Path) -> SystemTime {
    std::fs::metadata(path).and_then(|m| m.modified()).unwrap_or(SystemTime::UNIX_EPOCH)
}

fn age(path: &Path) -> Duration {
    SystemTime::now().duration_since(modified(path)).unwrap_or_default()
}

/// Path of an executable for `b.c`, building it if the cache has none. The error is
/// what the user should hear about.
pub fn executable(b: &Build) -> Result<PathBuf, String> {
    let cc = crate::cc::compiler()?;
    let root = root().ok_or("no cache directory: set HOME or KRAIT_CACHE")?;

    let mut stamp = format!("{} {} {:?}", env!("CARGO_PKG_VERSION"), cc.display(), modified(&cc));
    for name in ["CPATH", "C_INCLUDE_PATH", "LIBRARY_PATH", "SDKROOT", "DEVELOPER_DIR", "MACOSX_DEPLOYMENT_TARGET"] {
        if let Some(v) = std::env::var_os(name) {
            stamp.push_str(&format!(" {}={:?}", name, v));
        }
    }
    // An archive can change while its name stays.
    for file in &b.packages.inputs {
        stamp.push_str(&format!(" {:?}", modified(file)));
    }
    for flag in &b.packages.flags {
        stamp.push_str(&format!(" {:?}", flag));
    }
    let source = format!("/* krait {} */\n{}", stamp.replace("*/", "* /"), b.c);
    let mut h = DefaultHasher::new();
    source.hash(&mut h);
    let entry = root.join(format!("{:016x}", h.finish()));
    let exe = entry.join("program");
    let fits = || exe.is_file() && std::fs::read(entry.join("program.c")).is_ok_and(|have| have == source.as_bytes());

    // A linked library can change without the program changing, so programs
    // with libraries or extra flags are linked every time.
    let reusable = b.links.is_empty() && b.cc_flags.is_empty();
    if reusable && fits() {
        // The C file's time says when the entry was last used.
        if age(&entry.join("program.c")) > HOUR {
            if let Ok(f) = std::fs::File::options().append(true).open(entry.join("program.c")) {
                let _ = f.set_modified(SystemTime::now());
            }
        }
        return Ok(exe);
    }

    // Build under a name nobody else uses, then move it into place, so that
    // another run never sees half an entry.
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    let work = root.join(format!("tmp-{}-{}", std::process::id(), nanos));
    let denied = |e: std::io::Error| format!("cannot write the cache in {}: {} (KRAIT_CACHE sets another place)", root.display(), e);
    crate::private_dir(&work, true).map_err(denied)?;
    let c_path = work.join("program.c");
    if let Err(e) = std::fs::write(&c_path, &source) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(denied(e));
    }
    let built = work.join("program");
    let addon = work.join("program.node");
    let mut out = Command::new(&cc)
        .args(["-std=c11", "-w", "-O2", "-o"])
        .arg(if b.packages.addon { &addon } else { &built })
        .arg(&c_path)
        .args(if b.packages.addon { crate::cc::addon_flags(cfg!(target_os = "macos")) } else { &[] })
        .arg("-pthread")
        .args(crate::cc::unused_sections(cfg!(target_os = "linux"), "2", b.cc_flags.iter().map(String::as_str)))
        .args(crate::cc::stack_guard(cfg!(target_os = "linux")))
        .args(crate::cc::unwinding(b.c))
        .args(&b.cc_flags)
        .args(&b.packages.flags)
        .args(b.links.iter().map(|l| format!("-l{}", l)))
        .args(crate::cc::system_libraries(cfg!(target_os = "linux"), b.c))
        .stdin(std::process::Stdio::null())
        .output();
    if b.packages.addon && out.as_ref().is_ok_and(|o| o.status.success()) {
        out = crate::cc::launcher(&cc, &c_path, &addon, &built).stdin(std::process::Stdio::null()).output();
        let _ = std::fs::remove_file(&addon);
    }
    let failure = match out {
        Ok(o) if o.status.success() => None,
        Ok(o) => Some(format!("`{}` failed with {}\n{}", cc.display(), o.status, String::from_utf8_lossy(&o.stderr).trim_end())),
        Err(e) => Some(format!("cannot run `{}`: {}", cc.display(), e)),
    };
    if let Some(msg) = failure {
        let _ = std::fs::remove_dir_all(&work);
        return Err(msg);
    }
    prune(&root);
    if !reusable {
        return Ok(built);
    }
    if std::fs::rename(&work, &entry).is_ok() {
        return Ok(exe);
    }
    // Another run got there first, or the old entry does not fit.
    if fits() {
        let _ = std::fs::remove_dir_all(&work);
        return Ok(exe);
    }
    let _ = std::fs::remove_dir_all(&entry);
    if std::fs::rename(&work, &entry).is_ok() {
        return Ok(exe);
    }
    Ok(built)
}

/// Drops the least recently used entries and leftovers of builds. Only names
/// this module makes are touched, in case KRAIT_CACHE points somewhere shared.
fn prune(root: &Path) {
    let Ok(dir) = std::fs::read_dir(root) else { return };
    let mut entries = Vec::new();
    for path in dir.flatten().map(|e| e.path()) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with("tmp-") && path.join("program.c").exists() {
            if age(&path) > HOUR {
                let _ = std::fs::remove_dir_all(&path);
            }
        } else if name.len() == 16 && name.bytes().all(|c| c.is_ascii_hexdigit()) {
            entries.push((modified(&path.join("program.c")), path));
        }
    }
    if entries.len() > KEEP {
        entries.sort();
        for (_, path) in &entries[..entries.len() - KEEP] {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Replaces this process with the program; returns only when that failed.
#[cfg(unix)]
pub fn exec(exe: &Path, args: &[OsString]) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(exe);
    if let Some((name, rest)) = args.split_first() {
        cmd.arg0(name).args(rest);
    }
    cmd.exec()
}
