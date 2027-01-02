//! Files and folders as wholes, for `std::fs` and `std::dirs`: the same steps as in
//! `runtime/disk.c`, which says why they are like this, and the same reasons when one fails.

use std::cell::RefCell;
use std::fs::{File, OpenOptions};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use super::{os_text, str_of, text, Value};

/// Why it did not work, as the program sees it.
type Done = Result<(), String>;

thread_local! {
    /// Why the last file could not be read, or nothing.
    static WHY: RefCell<String> = const { RefCell::new(String::new()) };
}

const NO_NAME: &str = "the name has a zero byte in it";

pub fn call(symbol: &str, args: &[Value]) -> Option<Value> {
    let done = |d: Done| Some(text(d.err().unwrap_or_default()));
    let name = |i: usize| str_of(args.get(i)?);
    match (symbol, args) {
        ("saanru_disk_is_mac", []) => Some(Value::Bool(cfg!(target_os = "macos"))),
        ("saanru_disk_create_dirs", [_, Value::Bool(is_own)]) => done(create_dirs(name(0)?, *is_own)),
        ("saanru_disk_rename", [_, _]) => done(rename(name(0)?, name(1)?)),
        ("saanru_disk_replace", [_, _, Value::Bool(is_own)]) => {
            let (path, mut bytes) = (name(0)?, name(1)?);
            done(is_name(path).and_then(|()| put(path, &mut bytes, 0o666, *is_own, true)))
        }
        ("saanru_disk_copy", [_, _]) => done(copy(name(0)?, name(1)?)),
        ("saanru_disk_modified", [_]) => Some(Value::Int(modified(name(0)?))),
        ("saanru_disk_read", [_]) => {
            let path = name(0)?;
            let read = if path.contains(&0) { Err(io::Error::from_raw_os_error(22)) } else { std::fs::read(os_text(path)) };
            let (bytes, why) = match read {
                Ok(bytes) => (bytes, String::new()),
                Err(e) => (Vec::new(), why(e)),
            };
            WHY.set(why);
            Some(text(bytes))
        }
        ("saanru_disk_why", []) => Some(text(WHY.take())),
        _ => None,
    }
}

fn is_name(path: &[u8]) -> Done {
    if path.contains(&0) { Err(NO_NAME.to_string()) } else { Ok(()) }
}

fn why(e: io::Error) -> String {
    e.to_string()
}

/// What the system says by itself, also where nothing asks it.
fn of(kind: io::ErrorKind) -> String {
    let code = match kind {
        io::ErrorKind::NotFound => 2,
        io::ErrorKind::NotADirectory => 20,
        _ => 21, // it is a folder
    };
    why(io::Error::from_raw_os_error(code))
}

fn create_dirs(path: &[u8], is_own: bool) -> Done {
    is_name(path)?;
    if path.is_empty() { return Err(of(io::ErrorKind::NotFound)); }
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut how = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut how, if is_own { 0o700 } else { 0o777 });
    #[cfg(not(unix))]
    let _ = is_own;
    for i in 1..=path.len() {
        if path.get(i).is_some_and(|b| *b != b'/') || path[i - 1] == b'/' { continue; }
        let part = os_text(&path[..i]);
        let Err(e) = how.create(&part) else { continue };
        match std::fs::metadata(&part) {
            Ok(m) if m.is_dir() => {}
            Ok(_) => return Err(of(io::ErrorKind::NotADirectory)),
            Err(_) => return Err(why(e)),
        }
    }
    Ok(())
}

fn rename(from: &[u8], to: &[u8]) -> Done {
    is_name(from)?;
    is_name(to)?;
    std::fs::rename(os_text(from), os_text(to)).map_err(why)
}

/// `from` is the bytes themselves, or a file that is open.
fn put(path: &[u8], from: &mut dyn Read, mode: u32, is_own: bool, sync: bool) -> Done {
    let given = PathBuf::from(os_text(path));
    let at = std::fs::canonicalize(&given).unwrap_or(given);
    let there = std::fs::metadata(&at).ok();
    if there.as_ref().is_some_and(|m| m.is_dir()) { return Err(of(io::ErrorKind::IsADirectory)); }
    if there.as_ref().is_some_and(|m| !m.is_file()) { return Err("it is no file on a disk".to_string()); }
    // `parent` of a name alone is empty. With nothing in it `path` has none.
    let folder = at.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mode = if is_own { 0o600 } else { there.as_ref().map_or(mode, rights) };
    let mut made = None;
    for i in 0.. {
        let fresh = folder.join(format!(".saanru-{}-{}", super::process_id(), i));
        let mut how = OpenOptions::new();
        how.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut how, if there.is_some() { 0o600 } else { mode });
        match how.open(&fresh) {
            Ok(f) => { made = Some((fresh, f)); break; }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(why(e)),
        }
    }
    let Some((fresh, mut file)) = made else { return Ok(()) };
    let done = io::copy(from, &mut file).map(drop)
        .and_then(|()| if there.is_some() { set_rights(&file, mode) } else { Ok(()) })
        .and_then(|()| if sync { synced(&file) } else { Ok(()) })
        .and_then(|()| { drop(file); std::fs::rename(&fresh, &at) });
    if let Err(e) = done {
        let _ = std::fs::remove_file(&fresh);
        return Err(why(e));
    }
    if sync { let _ = File::open(folder).and_then(|d| synced(&d)); }
    Ok(())
}

/// Not every disk can do all that Rust asks of it.
fn synced(f: &File) -> io::Result<()> {
    f.sync_all().or_else(|e| if matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput) || e.raw_os_error() == Some(25) { Ok(()) } else { Err(e) })
}

#[cfg(unix)]
fn rights(m: &std::fs::Metadata) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&m.permissions()) & 0o777
}
#[cfg(unix)]
fn set_rights(f: &File, mode: u32) -> io::Result<()> {
    f.set_permissions(std::os::unix::fs::PermissionsExt::from_mode(mode))
}
#[cfg(not(unix))]
fn rights(_: &std::fs::Metadata) -> u32 { 0 }
#[cfg(not(unix))]
fn set_rights(_: &File, _: u32) -> io::Result<()> { Ok(()) }

fn copy(from: &[u8], to: &[u8]) -> Done {
    is_name(from)?;
    is_name(to)?;
    let mut file = File::open(os_text(from)).map_err(why)?;
    let m = file.metadata().map_err(why)?;
    if m.is_dir() { return Err(of(io::ErrorKind::IsADirectory)); }
    put(to, &mut file, rights(&m), false, false)
}

fn modified(path: &[u8]) -> i64 {
    if path.contains(&0) { return -1; }
    let Ok(at) = std::fs::metadata(os_text(path)).and_then(|m| m.modified()) else { return -1 };
    match at.duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_millis() as i64,
        // Down to a whole number, as for later times.
        Err(e) => -(e.duration().as_nanos().div_ceil(1_000_000) as i64),
    }
}
