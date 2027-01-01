//! `saanru run` on native code: the program is built once with the C compiler,
//! kept in a per-user cache, and replaces this process on every later run.
//!
//! An entry is a directory holding the executable and the exact C it came
//! from. The C starts with a comment naming the compiler, its flags and how the C is split, so
//! comparing that one file decides whether the entry still fits. A program that is
//! linked with more than its own C also has a list of the files that the linker read,
//! as `inputs.rs` writes it.

use crate::inputs::{self, Inputs};
use crate::link::{self, Linked};
use crate::objects::{self, Code};
use crate::parts::{self, Asked};
use std::collections::hash_map::DefaultHasher;
use std::ffi::OsString;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, SystemTime};

/// Entries kept; the least recently used go first.
const KEEP: usize = 200;
const HOUR: Duration = Duration::from_secs(3600);

pub struct Build<'a> {
    pub c: &'a str,
    pub cc_flags: Vec<String>,
    /// `[link]` of the packages, and `--link`.
    pub linked: &'a Linked,
    /// What it needs of other languages.
    pub packages: &'a crate::packages::Native,
}

pub struct Program {
    pub exe: PathBuf,
    /// The list of the files that it was linked with, if it has more than its own C and the linker says them.
    record: Option<PathBuf>,
}

/// Where everything that Saanru keeps between runs is.
pub fn root() -> Option<PathBuf> {
    let var = |n: &str| std::env::var_os(n).filter(|v| !v.is_empty()).map(PathBuf::from);
    if let Some(dir) = var("SAANRU_CACHE") {
        return Some(dir);
    }
    if let Some(dir) = var("XDG_CACHE_HOME") {
        return Some(dir.join("saanru"));
    }
    if cfg!(windows) {
        return var("LOCALAPPDATA").map(|dir| dir.join("saanru").join("cache"));
    }
    let home = var("HOME")?;
    Some(if cfg!(target_os = "macos") { home.join("Library/Caches/saanru") } else { home.join(".cache/saanru") })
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

pub fn age(path: &Path) -> Duration {
    SystemTime::now().duration_since(modified(path)).unwrap_or_default()
}

/// A name for a folder that no other build has.
pub fn unique() -> String {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let nanos = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_nanos();
    format!("{}-{}-{}", std::process::id(), nanos, NEXT.fetch_add(1, Ordering::Relaxed))
}

pub fn denied(root: &Path, e: &std::io::Error) -> String {
    format!("cannot write the cache in {}: {} (SAANRU_CACHE sets another place)", root.display(), e)
}

/// The time of this file says when its entry was last used, give or take `about`.
pub fn used(file: &Path, about: Duration) {
    if age(file) > about {
        if let Ok(f) = std::fs::File::options().append(true).open(file) {
            let _ = f.set_modified(SystemTime::now());
        }
    }
}

/// Moves files that were made in `work` into `entry`. What links an old object meanwhile
/// has that or the new one, and never none. The last file decides whether the entry fits, so it goes first and comes last.
pub fn settle(work: &Path, entry: &Path, files: &[&str]) -> bool {
    let Some(last) = files.last() else { return false };
    if private_dir(entry).is_err() { return false; }
    let _ = std::fs::remove_file(entry.join(last));
    files.iter().all(|f| std::fs::rename(work.join(f), entry.join(f)).is_ok())
}

/// Several runs of a new program wait for the first one, which builds it. A Mac kills a program whose file gives way to
/// another one while it starts.
fn alone(entry: &Path) -> Option<std::fs::File> {
    private_dir(entry).ok()?;
    let lock = std::fs::File::options().create(true).truncate(false).write(true).open(entry.join("lock")).ok()?;
    lock.lock().ok()?;
    Some(lock)
}

/// A development build can change how C is partitioned without changing the generated C or the package version.
pub fn parts_recipe(asked: Asked) -> String {
    static REVISION: std::sync::LazyLock<String> = std::sync::LazyLock::new(|| crate::lock::sha256(include_bytes!("parts.rs")));
    match asked {
        Asked::Off => "parts-v1/off".to_string(),
        Asked::Large => format!("parts-v1/auto/{}", *REVISION),
        Asked::All => format!("parts-v1/all/{}", *REVISION),
    }
}

/// Path of an executable for `b.c`, building it if the cache has none. The error is
/// what the user should hear about.
pub fn executable(b: &Build) -> Result<Program, String> {
    let cc = crate::cc::compiler()?;
    let root = root().ok_or("no cache directory: set HOME or SAANRU_CACHE")?;
    let (linux, apple) = (cfg!(target_os = "linux"), cfg!(target_os = "macos"));

    let toolchain = crate::cc::fingerprint(&cc);
    // A program that is nothing but its C depends on that and on the compiler alone.
    let plain = b.linked.is_empty() && b.cc_flags.is_empty();
    // Of others the files count that the compiler and the linker read. Some flags make that a matter of luck.
    let known = toolchain.as_ref().and_then(|_| link::take_sources(&b.cc_flags));
    let mut lasting = toolchain.as_deref().filter(|_| known.is_some());
    let (sources, cc_flags) = known.unwrap_or_else(|| (Vec::new(), b.cc_flags.clone()));
    let mut how: Vec<String> = ["-std=c11", "-w", "-O2", "-pthread"].map(str::to_string).into();
    let mut add = |flags: &[&str]| how.extend(flags.iter().map(|f| f.to_string()));
    add(if b.packages.addon { crate::cc::addon_flags(apple) } else { &[] });
    add(crate::cc::unused_sections(linux, "2", cc_flags.iter().map(String::as_str)));
    add(crate::cc::stack_guard(linux));
    add(crate::cc::unwinding(b.c));

    let asked = parts::asked();
    let mut stamp = format!("{} {} {}", env!("CARGO_PKG_VERSION"), toolchain.as_deref().unwrap_or("uncached"), parts_recipe(asked));
    // An archive can change while its name stays.
    for file in &b.packages.inputs {
        stamp.push_str(&format!(" {:?}", modified(file)));
    }
    for flag in &b.packages.flags {
        stamp.push_str(&format!(" {:?}", flag));
    }
    if !plain {
        stamp.push_str(&format!(" {:?} {:?}", b.cc_flags, b.linked));
    }
    let source = format!("/* saanru {} */\n{}", stamp.replace("*/", "* /"), b.c);
    let mut h = DefaultHasher::new();
    source.hash(&mut h);
    let entry = root.join(format!("{:016x}", h.finish()));
    let exe = entry.join("program");
    let record = entry.join("inputs");
    let fits = || {
        exe.is_file() && std::fs::read(entry.join("program.c")).is_ok_and(|have| have == source.as_bytes()) && (plain || inputs::same(&record))
    };
    let found = |exe: PathBuf| Program { exe, record: (!plain).then(|| record.clone()) };
    // It is looked for twice: another run may build it meanwhile.
    let mut lock = None;
    for waited in [false, true] {
        if lasting.is_none() { break; }
        if waited { lock = alone(&entry); }
        if fits() {
            used(&entry.join("program.c"), HOUR);
            return Ok(found(exe));
        }
    }

    // Build under a name nobody else uses, then move it into place, so that
    // another run never sees half an entry.
    let work = root.join(format!("tmp-{}", unique()));
    crate::private_dir(&work, true).map_err(|e| denied(&root, &e))?;
    let c_path = work.join("program.c");
    if let Err(e) = std::fs::write(&c_path, &source) {
        let _ = std::fs::remove_dir_all(&work);
        return Err(denied(&root, &e));
    }
    let built = work.join("program");
    let addon = work.join("program.node");
    let mut inputs = Inputs::default();
    b.packages.inputs.iter().for_each(|file| inputs.expect(file));
    let since = if plain { SystemTime::UNIX_EPOCH } else { inputs::begin(&work) };
    let was_in_parts = std::cell::Cell::new(false);
    let mut build = |may_be_in_parts: bool| {
        let flags: Vec<String> = how.iter().cloned().chain(link::for_sources(&cc_flags)).collect();
        // After an edit most parts of a large program are as they were.
        was_in_parts.set(may_be_in_parts);
        let parts = match lasting {
            Some(is) if may_be_in_parts && !b.packages.addon => objects::in_parts(&cc, is, &flags, b.c)?,
            _ => None,
        };
        let is_in_parts = parts.is_some();
        was_in_parts.set(is_in_parts);
        let mut objects = parts.unwrap_or_default();
        if !plain && lasting.is_some() {
            // A change in one of the files leaves the others as they are, and the C of the program too.
            if !is_in_parts { objects.push(objects::compile(&cc, lasting, &flags, &Code::Own(&[("program.c", b.c)], &[]))?); }
            objects.extend(objects::compile_all(&cc, lasting, sources.iter().map(|f| (f.clone(), flags.clone())).collect())?);
        }
        let theirs: Vec<String> = ["-O2", "-pthread"].iter().chain(crate::cc::unwinding(b.c)).copied().chain(b.packages.addon.then_some("-fPIC")).map(str::to_string).collect();
        objects.extend(b.linked.compile(&cc, lasting, &theirs, &cc_flags)?);
        let make = link::Make {
            cc: &cc,
            c: (!is_in_parts && (plain || lasting.is_none())).then_some(c_path.as_path()),
            out: if b.packages.addon { &addon } else { &built },
            object: work.join("program.o"),
            how: how.iter().map(OsString::from).collect(),
            linked: b.linked,
            objects: &objects,
            cc_flags: &cc_flags,
            last: b.packages.flags.iter().cloned().chain(b.linked.libraries()).chain(crate::cc::system_libraries(linux, b.c).iter().map(|l| l.to_string())).collect(),
        };
        let asks = !plain && lasting.is_some();
        let said = make.run(asks).or_else(|e| {
            if !asks || !link::knows_no_trace(&e) { return Err(e); }
            lasting = None;
            make.run(false)
        })?;
        if asks && lasting.is_some() {
            // Without a list of the files the program is linked every time, because one can change without it.
            let read = link::traced(&said, &[&work, &objects::home(&root)]);
            let sure = read.is_some_and(|read| {
                link::watched(&make.arguments(), &read, apple).into_iter().chain(read).for_each(|f| inputs.add(f));
                objects.iter().for_each(|o| inputs.add_all(o));
                let (text, sure) = inputs.record(since);
                sure && std::fs::write(work.join("inputs"), text).is_ok()
            });
            if !sure { lasting = None; }
        }
        if b.packages.addon {
            link::output(crate::cc::launcher(&cc, &c_path, &addon, &built))?;
            let _ = std::fs::remove_file(&addon);
        }
        objects.iter().for_each(|o| eprint!("{}", o.said));
        Ok(())
    };
    let mut made = build(asked != Asked::Off);
    if let (Err(why), true, false) = (&made, was_in_parts.get(), asked == Asked::All) {
        // Whatever the reason is: as one file it is what it always was.
        if std::env::var_os("SAANRU_DEBUG").is_some() { eprintln!("the C in parts: {why}"); }
        made = build(false);
    }
    if let Err(why) = made {
        let _ = std::fs::remove_dir_all(&work);
        if lock.is_some() && !entry.join("program.c").exists() {
            let _ = std::fs::remove_dir_all(&entry);
        }
        return Err(why);
    }
    // Nobody has started yet what was built a moment ago.
    prune(&root, KEEP, "program.c", Duration::from_secs(600));
    let files: &[&str] = if plain { &["program", "program.c"] } else { &["program", "inputs", "program.c"] };
    if lasting.is_some() && settle(&work, &entry, files) {
        let _ = std::fs::remove_dir_all(&work);
        return Ok(found(exe));
    }
    Ok(Program { exe: if built.is_file() { built } else { exe }, record: None })
}

/// Drops the least recently used entries and leftovers of builds: `marker` is the file whose time counts, and an entry
/// that was used less than `rest` ago stays. Only names this module and `objects.rs` make are touched, in case
/// SAANRU_CACHE points somewhere shared.
pub fn prune(root: &Path, keep: usize, marker: &str, rest: Duration) {
    let Ok(dir) = std::fs::read_dir(root) else { return };
    let mut entries = Vec::new();
    for path in dir.flatten().map(|e| e.path()) {
        let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
        if name.starts_with("tmp-") && (marker != "program.c" || path.join(marker).exists()) {
            if age(&path) > HOUR {
                let _ = std::fs::remove_dir_all(&path);
            }
        } else if [16, 64].contains(&name.len()) && name.bytes().all(|c| c.is_ascii_hexdigit()) {
            // One that somebody builds now has no marker yet.
            let used = Some(path.join(marker)).filter(|p| p.exists());
            entries.push((modified(used.as_ref().unwrap_or(&path)), path));
        }
    }
    if entries.len() > keep {
        entries.sort();
        let now = SystemTime::now();
        for (_, path) in entries[..entries.len() - keep].iter().filter(|(time, _)| now.duration_since(*time).unwrap_or_default() >= rest) {
            let _ = std::fs::remove_dir_all(path);
        }
    }
}

/// Replaces this process with the program; returns only when that failed. Tests whose results are kept hear
/// what they are linked with: see `runtime/test_cache.c`.
#[cfg(unix)]
pub fn exec(program: &Program, args: &[OsString], keeps_results: bool) -> std::io::Error {
    use std::os::unix::process::CommandExt;
    let mut cmd = Command::new(&program.exe);
    if let Some((name, rest)) = args.split_first() {
        cmd.arg0(name).args(rest);
    }
    if let Some(with) = program.record.as_ref().filter(|_| keeps_results).and_then(|r| inputs::digest(r)) {
        cmd.env("SAANRU_TEST_LINKED", with);
    }
    cmd.exec()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_in_use_stay_in_the_cache() {
        let root = std::env::temp_dir().join(format!("saanru-prune-{}", unique()));
        let ago = |file: &Path, seconds: u64| std::fs::File::options().write(true).open(file).unwrap().set_modified(SystemTime::now() - Duration::from_secs(seconds)).unwrap();
        for (i, seconds) in [9000, 8000, 7000, 30].into_iter().enumerate() {
            let entry = root.join(format!("{i:016x}"));
            std::fs::create_dir_all(&entry).unwrap();
            std::fs::write(entry.join("program.c"), "").unwrap();
            ago(&entry.join("program.c"), seconds);
        }
        // Being built: there is only its lock.
        let new = root.join(format!("{:016x}", 9));
        std::fs::create_dir_all(&new).unwrap();
        std::fs::write(new.join("lock"), "").unwrap();
        prune(&root, 1, "program.c", Duration::from_secs(600));
        let mut left: Vec<String> = std::fs::read_dir(&root).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        left.sort();
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(left, [3, 9].map(|i| format!("{i:016x}")));
    }
}
