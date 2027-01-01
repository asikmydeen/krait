//! Inputs observed by one check. A save with identical bytes at the same resolved path
//! leaves that check valid. A real edit always runs the ordinary checker again.

use crate::ast::Program;
use crate::loader::{Defaults, Modules};
use std::cell::RefCell;
use std::collections::HashMap;
use std::fs::{self, Metadata};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, SystemTime};

thread_local!(static INPUTS: RefCell<Option<Vec<Input>>> = const { RefCell::new(None) });
thread_local!(static SYNTAX: RefCell<Option<SyntaxCache>> = const { RefCell::new(None) });

#[derive(Default)]
struct SyntaxCache {
    files: HashMap<String, Syntax>,
    names: Option<(Modules, Defaults)>,
}

/// Compare exactly what successful name resolution can observe outside a module:
/// the module graph, item and trait names, imports and generic defaults. The syntax entry
/// holding its qualified tree also checks the module's own source, path and file id.
pub fn resolve_with(modules: &Modules, defaults: &Defaults) -> bool {
    SYNTAX.with(|s| {
        let mut cache = s.borrow_mut();
        let Some(cache) = cache.as_mut() else { return false };
        let retain = modules.files().all(|file| cache.files.contains_key(file));
        if retain && cache.names.as_ref().is_some_and(|(m, d)| m == modules && d == defaults) {
            return true;
        }
        cache.files.values_mut().for_each(|f| f.qualified = None);
        cache.names = retain.then(|| (modules.clone(), defaults.clone()));
        retain
    })
}

pub fn qualified(file: &str, parsed: &Rc<Program>) -> Option<Program> {
    SYNTAX.with(|s| {
        let cache = s.borrow();
        let entry = cache.as_ref()?.files.get(file)?;
        if Rc::ptr_eq(&entry.parsed.program, parsed) { entry.qualified.clone() } else { None }
    })
}

pub fn remember_qualified(file: &str, parsed: &Rc<Program>, program: &Program) {
    SYNTAX.with(|s| {
        if let Some(entry) = s.borrow_mut().as_mut().and_then(|cache| cache.files.get_mut(file)) {
            if Rc::ptr_eq(&entry.parsed.program, parsed) { entry.qualified = Some(program.clone()); }
        }
    });
}

pub fn observe_inputs() {
    INPUTS.with(|s| *s.borrow_mut() = Some(Vec::new()));
    SUMMARY_INPUTS.with(|s| s.set(true));
}

thread_local!(static SUMMARY_INPUTS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) });

pub fn recording_summary() -> bool {
    SUMMARY_INPUTS.with(|s| s.get()) && INPUTS.with(|s| s.borrow().is_some())
}

pub fn mark_leaf(path: &Path, signature: &str) {
    INPUTS.with(|s| {
        let mut inputs = s.borrow_mut();
        if let Some(i) = inputs.as_mut().and_then(|v| v.iter_mut().find(|i| i.path == path)) {
            if let State::File(target, _) = &i.state {
                i.leaf = Some(crate::check_cache::leaf_key(target, signature));
            }
        }
    });
}

pub fn outside_summary() {
    if SUMMARY_INPUTS.with(|s| s.get()) { INPUTS.with(|s| *s.borrow_mut() = None); }
}

pub fn start() {
    observe_inputs();
    SUMMARY_INPUTS.with(|s| s.set(false));
    SYNTAX.with(|s| {
        s.borrow_mut().get_or_insert_with(SyntaxCache::default).files.retain(|_, f| std::mem::take(&mut f.used));
    });
}

struct Syntax {
    target: PathBuf,
    id: u32,
    source: String,
    parsed: crate::loader::ParsedFile,
    qualified: Option<Program>,
    used: bool,
}

/// Spans carry the numeric file id (zero for the
/// root), and foreign module loading also distinguishes the spelling and resolved path.
pub fn parse(file: &str, target: &Path, source: String, id: u32) -> Result<crate::loader::ParsedFile, Vec<crate::loader::LoadError>> {
    SYNTAX.with(|s| {
        let mut cache = s.borrow_mut();
        let Some(cache) = cache.as_mut() else { return crate::loader::parse_file(file, &source, id, target) };
        let files = &mut cache.files;
        if let Some(old) = files.get_mut(file) {
            if old.target == target && old.id == id && old.source == source {
                old.used = true;
                return Ok(old.parsed.clone());
            }
        }
        files.remove(file);
        let parsed = crate::loader::parse_file(file, &source, id, target)?;
        // Bound retained syntax by file count and total source size. Oversized projects
        // still parse everything beyond the limit normally.
        if files.len() < 128 && files.values().map(|f| f.source.len()).sum::<usize>() + source.len() <= 1024 * 1024 {
            let entry = Syntax { target: target.to_path_buf(), id, source, parsed: parsed.clone(), qualified: None, used: true };
            files.insert(file.to_string(), entry);
        }
        Ok(parsed)
    })
}

/// Called before a read or a resolution probe, including probes that find nothing.
pub fn note(path: &Path) {
    INPUTS.with(|s| {
        let mut recording = s.borrow_mut();
        if let Some(inputs) = recording.as_mut() {
            if path.starts_with(crate::loader::BUNDLED) {
                // Normally these are embedded modules. A relative SAANRU_PATH can
                // also put a genuine disk probe under the same spelling.
                if SUMMARY_INPUTS.with(|s| s.get()) { *recording = None; }
                return;
            }
            if !inputs.iter().any(|i| i.path == path) {
                let metadata = fs::metadata(path);
                if SUMMARY_INPUTS.with(|s| s.get()) && (inputs.len() >= 1024
                    || metadata.as_ref().is_ok_and(|m| !m.is_file() || m.len() > 4 * 1024 * 1024
                        || path.file_name().is_some_and(|n| n == crate::manifest::MANIFEST_FILE)
                        || m.len() + inputs.iter().map(|i| match &i.state {
                            State::File(_, Ok(b)) => b.len() as u64, _ => 0
                        }).sum::<u64>() > 16 * 1024 * 1024)) {
                    *recording = None;
                    return;
                }
                inputs.push(Input {
                    path: path.to_path_buf(), state: state(path, &metadata), leaf: None,
                    #[cfg(unix)]
                    stamp: stamp(&metadata),
                });
            }
        }
    });
}

/// Consult the same observation for lookup and reading. A file can appear and disappear
/// again while the checker resolves its imports, even when the next poll sees no change.
fn observed<T>(path: &Path, read: impl FnOnce(&State) -> Option<T>) -> Option<T> {
    INPUTS.with(|s| {
        let inputs = s.borrow();
        let input = inputs.as_ref()?.iter().find(|i| i.path == path)?;
        read(&input.state)
    })
}

pub fn exists(path: &Path) -> bool {
    observed(path, |s| Some(!matches!(s, State::Missing(_)))).unwrap_or_else(|| path.exists())
}

pub fn is_file(path: &Path) -> bool {
    observed(path, |s| Some(matches!(s, State::File(..)))).unwrap_or_else(|| path.is_file())
}

pub fn canonical(path: &Path) -> PathBuf {
    observed(path, |s| Some(match s {
        State::File(target, _) | State::Other(target) => target.clone(),
        State::Missing(_) => path.to_path_buf(),
    })).unwrap_or_else(|| path.canonicalize().unwrap_or_else(|_| path.to_path_buf()))
}

/// Read the bytes recorded for change detection. This also avoids a second disk read.
pub fn read_to_string(path: &Path) -> std::io::Result<String> {
    observed(path, |state| {
        match state {
            State::File(_, Ok(bytes)) => Some(String::from_utf8(bytes.clone()).map_err(|_| {
                std::io::Error::new(ErrorKind::InvalidData, "stream did not contain valid UTF-8")
            })),
            State::File(_, Err((_, Some(code)))) => Some(Err(std::io::Error::from_raw_os_error(*code))),
            State::Missing((_, Some(code))) => Some(Err(std::io::Error::from_raw_os_error(*code))),
            _ => None,
        }
    }).unwrap_or_else(|| fs::read_to_string(path))
}

type Stat = Result<Metadata, std::io::Error>;

type Failure = (ErrorKind, Option<i32>);

fn failure(e: &std::io::Error) -> Failure { (e.kind(), e.raw_os_error()) }

#[derive(PartialEq)]
enum State {
    Missing(Failure),
    Other(PathBuf),
    File(PathBuf, Result<Vec<u8>, Failure>),
}

fn state(path: &Path, metadata: &Stat) -> State {
    let m = match metadata { Ok(m) => m, Err(e) => return State::Missing(failure(e)) };
    // Resolution deduplicates modules by canonical path, so redirecting a symlink can
    // change the program even when its old and new targets contain identical bytes.
    let target = path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    if m.is_file() {
        let bytes = fs::read(&target).map_err(|e| failure(&e));
        State::File(target, bytes)
    } else { State::Other(target) }
}

#[cfg(unix)]
#[derive(PartialEq)]
struct Stamp {
    dev: u64, ino: u64, mode: u32, len: u64, modified: (i64, i64), changed: (i64, i64),
}

#[cfg(unix)]
fn stamp(metadata: &Stat) -> Option<Stamp> {
    use std::os::unix::fs::MetadataExt;
    let m = metadata.as_ref().ok()?;
    Some(Stamp { dev: m.dev(), ino: m.ino(), mode: m.mode(), len: m.len(),
                 modified: (m.mtime(), m.mtime_nsec()), changed: (m.ctime(), m.ctime_nsec()) })
}

struct Input {
    path: PathBuf,
    leaf: Option<String>,
    state: State,
    #[cfg(unix)]
    stamp: Option<Stamp>,
}

impl Input {
    fn changed(&mut self, full: bool) -> Option<SystemTime> {
        let metadata = fs::metadata(&self.path);
        #[cfg(unix)]
        {
            let now = stamp(&metadata);
            if !full && now == self.stamp { return None; }
            self.stamp = now;
        }
        #[cfg(not(unix))]
        let _ = full;
        if state(&self.path, &metadata) == self.state { return None; }
        Some(metadata.ok().and_then(|m| m.modified().ok()).unwrap_or_else(SystemTime::now))
    }
}

/// Ordinary check records cover readable input bytes, their canonical paths and missing probes.
/// A manifest, a non-file input or an unusual I/O error falls outside this cache.
fn input_digest(path: &Path, state: &State) -> Option<String> {
    match state {
        State::Missing((ErrorKind::NotFound, _)) => Some("-".into()),
        State::File(target, Ok(bytes)) if path.file_name()? != crate::manifest::MANIFEST_FILE && bytes.len() <= 4 * 1024 * 1024 => {
            let mut hash = crate::lock::Sha256::new();
            let name = target.as_os_str().as_encoded_bytes();
            hash.update(&(name.len() as u64).to_le_bytes());
            hash.update(name);
            hash.update(bytes);
            Some(hash.finish())
        }
        _ => None,
    }
}

pub fn observations() -> Option<String> {
    INPUTS.with(|s| {
        let observed = s.borrow();
        let inputs = observed.as_ref()?;
        if inputs.is_empty() || inputs.len() > 1024 { return None; }
        let mut out = String::new();
        for i in inputs {
            let path = i.path.to_str()?;
            if path.contains(['\n', '\r', '\t']) { return None; }
            out.push_str(&input_digest(&i.path, &i.state)?);
            out.push('\t'); out.push_str(i.leaf.as_deref().unwrap_or("-"));
            out.push('\t'); out.push_str(path); out.push('\n');
        }
        Some(out)
    })
}

pub fn leaf_input(path: &Path) -> Option<(PathBuf, String, String)> {
    let metadata = fs::metadata(path);
    if !metadata.as_ref().is_ok_and(|m| m.is_file() && m.len() <= 4 * 1024 * 1024) { return None; }
    let input = state(path, &metadata);
    let digest = input_digest(path, &input)?;
    match input {
        State::File(target, Ok(bytes)) => Some((target, String::from_utf8(bytes).ok()?, digest)),
        _ => None,
    }
}

pub fn current_digest(path: &Path) -> Option<String> {
    let metadata = fs::metadata(path);
    if metadata.as_ref().is_ok_and(|m| !m.is_file() || m.len() > 4 * 1024 * 1024) { return None; }
    input_digest(path, &state(path, &metadata))
}

pub fn wait_for_change() -> SystemTime {
    let mut inputs = INPUTS.with(|s| s.borrow_mut().take()).unwrap_or_default();
    let mut next_scan = std::time::Instant::now() + Duration::from_secs(1);
    loop {
        // Coarse timestamps and metadata-preserving edits can defeat any stat shortcut.
        // Periodically compare every observed path, including missing module candidates.
        let full = std::time::Instant::now() >= next_scan;
        for input in &mut inputs {
            if let Some(time) = input.changed(full) { return time; }
        }
        if full { next_scan = std::time::Instant::now() + Duration::from_secs(1); }
        std::thread::sleep(Duration::from_millis(20));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepared_syntax_depends_on_bytes_target_and_file_id() {
        let file = "edge.snru";
        let input = "fn value() -> i64 { 1 }";
        let first = Path::new("one/edge.snru");
        let second = Path::new("two/edge.snru");
        start();
        let original = parse(file, first, input.into(), 0).unwrap_or_else(|_| panic!("valid module"));
        let same = parse(file, first, input.into(), 0).unwrap_or_else(|_| panic!("valid module"));
        assert!(Rc::ptr_eq(&original.program, &same.program));

        let mut previous = same.program;
        for (target, id, source) in [(first, 1, input), (second, 1, input), (second, 1, "fn value() -> i64 { 2 }")] {
            let parsed = parse(file, target, source.into(), id).unwrap_or_else(|_| panic!("valid module"));
            assert!(!Rc::ptr_eq(&previous, &parsed.program));
            assert!(qualified(file, &parsed.program).is_none());
            remember_qualified(file, &parsed.program, &parsed.program);
            assert!(qualified(file, &previous).is_none());
            assert!(qualified(file, &parsed.program).is_some());
            previous = parsed.program;
        }
        assert!(parse(file, second, "fn (".into(), 1).is_err());
        assert!(qualified(file, &previous).is_none());
    }

    #[test]
    fn lookup_and_read_use_one_observation() {
        let root = std::env::temp_dir().join(format!("saanru-watch-observation-{}", std::process::id()));
        fs::create_dir_all(&root).unwrap();
        let path = root.join("module.snru");
        start();
        note(&path);
        fs::write(&path, "first").unwrap();
        assert!(!exists(&path));
        assert!(!is_file(&path));
        assert_eq!(read_to_string(&path).unwrap_err().kind(), ErrorKind::NotFound);
        start();
        note(&path);
        fs::remove_file(&path).unwrap();
        assert!(exists(&path));
        assert!(is_file(&path));
        assert_eq!(read_to_string(&path).unwrap(), "first");
        fs::remove_dir(&root).unwrap();
    }
}
