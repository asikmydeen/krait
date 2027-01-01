//! Files of C, C++ and Objective-C that are compiled alone and kept in the cache: `[link] sources` of
//! packages, those in `--cc-flags` of `saanru run`, and the window of Saanru. The key of one is how it is
//! compiled, and it is used as long as the files that it was made from stay the same.

use crate::inputs::{self, Inputs};
use crate::{cache, lock::sha256, parts, Scratch};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

/// Headers that a source file can include, by these names: what Saanru offers to C. They are found last, so a
/// package can have its own. The files are in `runtime/include/`.
pub const HEADERS: &[(&str, &str)] = &[
    ("saanru_port.h", crate::codegen_c::port::HEADER),
    #[cfg(test)]
    ("saanru_sample.h", "#define SAANRU_SAMPLE 42\n"),
];

/// Kept; the least recently used go first. A program with a window has about 20 of its own.
const KEEP: usize = 800;

/// What is compiled.
pub enum Code<'a> {
    File(&'a Path),
    /// Files of Saanru itself. The first one includes the others, by these names, and the bytes by their numbers.
    Own(&'a [(&'a str, &'a str)], &'a [&'a [u8]]),
}

pub struct Object {
    pub path: PathBuf,
    /// What the compiler said, which are warnings.
    pub said: String,
    /// The list of these files.
    pub record: PathBuf,
    _work: Option<Scratch>,
}

impl Object {
    /// The files that it was made from. Of an SDK only one is among them.
    pub fn files(&self) -> Vec<PathBuf> {
        inputs::named(&self.record).0
    }

    /// The frameworks with the headers that it was made from, those that a source file imports itself first.
    pub fn frameworks(&self) -> Vec<PathBuf> {
        let (files, mut all) = inputs::named(&self.record);
        let mut imports = Vec::new();
        for text in files.iter().filter_map(|f| std::fs::read(f).ok()) {
            for line in String::from_utf8_lossy(&text).lines() {
                let line = line.trim_start();
                let module = line.strip_prefix("@import ").and_then(|m| m.split([';', '.']).next());
                let header = || line.strip_prefix('#').map(str::trim_start).filter(|l| l.starts_with("import") || l.starts_with("include"));
                let named = module.or_else(|| Some(header()?.split_once('<')?.1.split_once('/')?.0));
                imports.extend(named.map(|n| n.trim().to_string()));
            }
        }
        all.sort_by_key(|f| !imports.iter().any(|i| f.file_stem().is_some_and(|s| s == i.as_str())));
        all
    }
}

/// Where they are in the cache.
pub fn home(root: &Path) -> PathBuf {
    root.join("objects")
}

/// The folder with `HEADERS`.
fn shipped(root: &Path) -> std::io::Result<PathBuf> {
    let home = root.join("include");
    let dir = home.join(&sha256(format!("{HEADERS:?}").as_bytes())[..16]);
    if !dir.is_dir() {
        // Whole or not at all, since another build may want them.
        let new = Scratch(home.join(format!("tmp-{}", cache::unique())));
        cache::private_dir(&new.0)?;
        for (name, text) in HEADERS {
            std::fs::write(new.0.join(name), text)?;
        }
        if let Err(e) = std::fs::rename(&new.0, &dir) {
            if !dir.is_dir() { return Err(e); }
        }
    }
    Ok(dir)
}

/// Flags that let a source file find them; none if there is no cache to put them.
pub fn include_flags() -> Vec<String> {
    let dir = cache::root().and_then(|root| shipped(&root).ok());
    dir.map_or(Vec::new(), |d| vec!["-idirafter".to_string(), d.display().to_string()])
}

/// Compiles `code` alone, unless the cache has what comes out. `toolchain` says which compiler this is; without
/// it nobody can tell, and nothing is kept.
pub fn compile(cc: &Path, toolchain: Option<&str>, flags: &[String], code: &Code) -> Result<Object, String> {
    let root = cache::root().ok_or("no cache directory: set HOME or SAANRU_CACHE")?;
    let (what, main) = match code {
        Code::File(path) => (format!("{path:?}"), *path),
        Code::Own(files, bytes) => (format!("{files:?} {:?}", bytes.iter().map(|b| sha256(b)).collect::<Vec<_>>()), Path::new(files[0].0)),
    };
    // Messages of the linker have this name.
    let object = format!("{}.o", main.file_stem().unwrap_or_default().to_string_lossy());
    let home = home(&root);
    let entry = home.join(sha256(format!("{cc:?} {toolchain:?} {flags:?} {what}").as_bytes()));
    let (path, record) = (entry.join(&object), entry.join("inputs"));
    if toolchain.is_some() && path.is_file() && inputs::same(&record) {
        cache::used(&record, Duration::from_secs(60));
        return Ok(Object { path, said: String::new(), record, _work: None });
    }

    let work = Scratch(home.join(format!("tmp-{}", cache::unique())));
    let denied = |e: std::io::Error| cache::denied(&root, &e);
    cache::private_dir(&work.0).map_err(denied)?;
    let source = match code {
        Code::File(path) => path.to_path_buf(),
        Code::Own(files, bytes) => {
            for (name, text) in files.iter() {
                let path = work.0.join(name);
                std::fs::create_dir_all(path.parent().unwrap_or(&work.0)).and_then(|_| std::fs::write(path, text)).map_err(denied)?;
            }
            bytes.iter().enumerate().try_for_each(|(i, b)| std::fs::write(work.0.join(i.to_string()), b)).map_err(denied)?;
            work.0.join(files[0].0)
        }
    };
    let made = work.0.join(&object);
    let rule = work.0.join("rule");
    let since = inputs::begin(&work.0);
    let mut cmd = Command::new(cc);
    cmd.args(flags);
    if let Code::File(_) = code {
        let dir = shipped(&root).map_err(denied)?;
        cmd.arg("-idirafter").arg(dir);
    } else if matches!(code, Code::Own(_, [_, ..])) {
        cmd.arg("-I").arg(&work.0);
    }
    cmd.arg("-c").arg(&source).arg("-o").arg(&made).args(["-MD", "-MT", "o", "-MF"]).arg(&rule);
    let name = cc.display();
    let out = cmd.stdin(std::process::Stdio::null()).output().map_err(|e| format!("cannot run `{name}`: {e}"))?;
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    if !out.status.success() {
        return Err(format!("`{name}` failed with {}\n{}", out.status, said.trim_end()));
    }

    let mut inputs = Inputs::default();
    let rule = std::fs::read(&rule).unwrap_or_default();
    let read = inputs::headers(&String::from_utf8_lossy(&rule));
    earlier(flags, &source, &read).into_iter().chain(read.iter().cloned()).filter(|p| !p.starts_with(&work.0)).for_each(|p| inputs.add(p));
    let (text, sure) = inputs.record(since);
    std::fs::write(work.0.join("inputs"), text).map_err(denied)?;
    // A compiler that says nothing about what it read may have read anything.
    let kept = toolchain.is_some() && sure && !read.is_empty() && cache::settle(&work.0, &entry, &[&object, "inputs"]);
    if !kept {
        return Ok(Object { path: made, said, record: work.0.join("inputs"), _work: Some(work) });
    }
    // The other files of the same program have to stay.
    cache::prune(&home, KEEP, "inputs", Duration::from_secs(600));
    Ok(Object { path, said, record, _work: None })
}

/// Where the compiler would have found the headers that it read before, if they were there: in the folder of the source
/// and in those of the flags.
fn earlier(flags: &[String], source: &Path, read: &[PathBuf]) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = source.parent().map(Path::to_path_buf).into_iter().collect();
    let mut it = flags.iter();
    while let Some(f) = it.next() {
        for name in ["-I", "-iquote", "-isystem"] {
            if let Some(dir) = f.strip_prefix(name) {
                dirs.extend(if dir.is_empty() { it.next().map(PathBuf::from) } else { Some(PathBuf::from(dir)) });
                break;
            }
        }
    }
    let ours: Vec<&Path> = read.iter().flat_map(|f| dirs.iter().filter(|d| !d.as_os_str().is_empty()).filter_map(|d| f.strip_prefix(d).ok())).collect();
    ours.iter().flat_map(|name| dirs.iter().map(move |d| d.join(name))).filter(|p| !p.exists()).collect()
}

/// Compiles files with the flags of each, on several cores.
pub fn compile_all(cc: &Path, toolchain: Option<&str>, jobs: Vec<(PathBuf, Vec<String>)>) -> Result<Vec<Object>, String> {
    at_once(&jobs, |(path, flags)| compile(cc, toolchain, flags, &Code::File(path)))
}

/// The C of a program as several objects, or `None` if it is better off as one: see `parts.rs`. After an edit most of them are in the cache.
pub fn in_parts(cc: &Path, toolchain: &str, flags: &[String], c: &str) -> Result<Option<Vec<Object>>, String> {
    let Some(all) = parts::of(c, parts::asked() == parts::Asked::All)? else { return Ok(None) };
    at_once(&all, |part| compile(cc, Some(toolchain), flags, &Code::Own(&[(&format!("{}.c", part.name), &part.c)], &[]))).map(Some)
}

fn at_once<T: Sync>(jobs: &[T], one: impl Fn(&T) -> Result<Object, String> + Sync) -> Result<Vec<Object>, String> {
    let next = AtomicUsize::new(0);
    let work = || {
        let mut done = Vec::new();
        while let Some((i, job)) = Some(next.fetch_add(1, Ordering::Relaxed)).and_then(|i| Some((i, jobs.get(i)?))) {
            done.push((i, one(job)));
        }
        done
    };
    let cores = crate::cores::most().min(jobs.len());
    let mut done = if cores < 2 {
        work()
    } else {
        std::thread::scope(|s| {
            let all: Vec<_> = (0..cores).map(|_| s.spawn(work)).collect();
            all.into_iter().flat_map(|t| t.join().expect("a thread that compiles")).collect()
        })
    };
    // Of several errors, the first in the order of the files.
    done.sort_by_key(|(i, _)| *i);
    done.into_iter().map(|(_, object)| object).collect()
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    /// A source finds what Saanru ships, by both ways to write it, and its own header of the same name first.
    #[test]
    fn sources_find_shipped_headers() {
        let Ok(cc) = crate::cc::compiler() else { return };
        let dir = std::env::temp_dir().join(format!("saanru-headers-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("own")).unwrap();
        let file = |name: &str, text: &str| {
            std::fs::write(dir.join(name), text).unwrap();
            dir.join(name)
        };
        let wants = |n: u32| format!("_Static_assert(SAANRU_SAMPLE == {n}, \"which one\");\n");
        let near = file("near.c", &format!("#include \"saanru_sample.h\"\n{}", wants(42)));
        let far = file("far.c", &format!("#include <saanru_sample.h>\n{}", wants(42)));
        file("own/saanru_sample.h", "#define SAANRU_SAMPLE 7\n");
        let own = file("own/own.c", &format!("#include \"saanru_sample.h\"\n{}", wants(7)));
        let made = compile_all(&cc, None, [near, far, own].map(|f| (f, Vec::new())).into()).unwrap_or_else(|e| panic!("{e}"));
        assert!(made.iter().all(|o| o.path.is_file()));
        assert!(made[0].files().iter().any(|f| f.ends_with("saanru_sample.h")));
        let gone = made[0].path.clone();
        drop(made);
        assert!(!gone.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
