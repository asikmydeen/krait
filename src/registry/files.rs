//! The files of a package. Registries and repositories are written by others: a path that
//! leads out of the package, a symbolic link and two names that some systems take for one
//! are refused, whatever the package is for.

use crate::lock::Sha256;
use crate::manifest::MANIFEST_FILE;
use std::collections::HashMap;
use std::fs;
use std::path::Path;

/// The files of a package by their path with `/`, sorted.
pub type Files = Vec<(String, Vec<u8>)>;

/// No package may be larger than this.
pub const LIMIT: u64 = 20 * 1024 * 1024;

/// What a package holds besides its manifest, `README*` and `LICENSE*`.
const FOLDERS: [&str; 4] = ["src", "examples", "tests", "interop"];

/// Which files of a folder are wanted.
#[derive(Clone, Copy, PartialEq)]
pub enum Take {
    /// All of them, as in a registry. A symbolic link is an error.
    All,
    /// What `saanru publish` packs. A symbolic link is left out.
    Packed,
}

/// Whether a file or folder is never part of a package, whoever put it there: hidden
/// files, and what npm, Cargo and Python make next to the sources. Python does that in an
/// installed package too, when a program runs, and the package is still the same.
fn is_left_out(name: &str) -> bool {
    name.starts_with('.') || ["node_modules", "target", "__pycache__"].contains(&name)
}

/// Whether `path` is among the files that a package is made of.
pub fn is_packed(path: &str) -> bool {
    match path.split_once('/') {
        Some((top, _)) => FOLDERS.contains(&top),
        None => path == MANIFEST_FILE || path.starts_with("README") || path.starts_with("LICENSE"),
    }
}

/// Whether the file is wanted; an error if no package may have it.
pub fn admit(path: &str) -> Result<bool, String> {
    let mut wanted = true;
    for part in path.split('/') {
        if part.is_empty() || part == "." || part == ".." || part.contains(['\\', ':']) || part.contains(char::is_control) {
            return Err(format!("`{}` is not a path inside of a package", path.escape_debug()));
        }
        wanted &= !is_left_out(part);
    }
    Ok(wanted)
}

/// Refuses names that differ only by case, of which some systems keep one.
pub fn no_twins<'p>(paths: impl Iterator<Item = &'p str>) -> Result<(), String> {
    let mut seen: HashMap<String, &str> = HashMap::new();
    for path in paths {
        for end in path.match_indices('/').map(|(i, _)| i).chain([path.len()]) {
            let part = &path[..end];
            if let Some(other) = seen.insert(part.to_lowercase(), part).filter(|other| *other != part) {
                return Err(format!("`{}` and `{}` differ only by case; some systems would keep one of them", other, part));
            }
        }
    }
    Ok(())
}

pub fn too_large() -> String {
    format!("it is larger than {} MB, which no package may be", LIMIT / 1024 / 1024)
}

/// The files in `dir` and how long they are, sorted.
pub fn list(dir: &Path, take: Take) -> Result<Vec<(String, u64)>, String> {
    let mut found = Vec::new();
    let mut folders = vec![String::new()];
    let mut total = 0;
    while let Some(folder) = folders.pop() {
        let at = dir.join(&folder);
        let denied = |e: std::io::Error| format!("cannot read {}: {}", at.display(), e);
        for entry in fs::read_dir(&at).map_err(denied)? {
            let entry = entry.map_err(denied)?;
            let name = entry.file_name();
            let name = name.to_str().ok_or_else(|| format!("the name of {} is not UTF-8", entry.path().display()))?;
            let path = if folder.is_empty() { name.to_string() } else { format!("{}/{}", folder, name) };
            let kind = entry.file_type().map_err(denied)?;
            let unpacked = || take == Take::Packed && !(if kind.is_dir() && folder.is_empty() { FOLDERS.contains(&name) } else { is_packed(&path) });
            if !admit(&path)? || unpacked() {
                continue;
            }
            if kind.is_dir() {
                folders.push(path);
            } else if kind.is_file() {
                let size = entry.metadata().map_err(denied)?.len();
                total += size;
                if total > LIMIT {
                    return Err(too_large());
                }
                found.push((path, size));
            } else if take == Take::All {
                return Err(format!("`{}` is a symbolic link or no file at all, which a package cannot have", path));
            }
        }
    }
    found.sort();
    no_twins(found.iter().map(|(p, _)| p.as_str()))?;
    Ok(found)
}

pub fn read(dir: &Path, paths: impl IntoIterator<Item = String>) -> Result<Files, String> {
    paths
        .into_iter()
        .map(|path| {
            let at = dir.join(&path);
            let bytes = fs::read(&at).map_err(|e| format!("cannot read {}: {}", at.display(), e))?;
            Ok((path, bytes))
        })
        .collect()
}

/// All files of the package in `dir`, as a registry or a project has them.
pub fn read_all(dir: &Path) -> Result<Files, String> {
    read(dir, list(dir, Take::All)?.into_iter().map(|(p, _)| p))
}

/// Writes the files into `dir`, which is new.
pub fn write(dir: &Path, files: &Files) -> Result<(), String> {
    for (path, bytes) in files {
        let at = dir.join(path);
        let denied = |e: std::io::Error| format!("cannot write {}: {}", at.display(), e);
        fs::create_dir_all(at.parent().unwrap_or(dir)).map_err(denied)?;
        fs::write(&at, bytes).map_err(denied)?;
    }
    Ok(())
}

/// SHA-256 over the path, the length and the bytes of each file.
pub fn hash(files: &Files) -> String {
    let mut all = Sha256::new();
    for (path, bytes) in files {
        all.update(path.as_bytes());
        all.update(format!("\0{}\0", bytes.len()).as_bytes());
        all.update(bytes);
    }
    all.finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_of_a_package() {
        for (path, want) in [
            ("src/lib.snru", Some(true)),
            ("src/.hidden/x", Some(false)),
            (".git/config", Some(false)),
            ("interop/js/node_modules/x/index.js", Some(false)),
            ("target/x", Some(false)),
            ("src/__pycache__/x.pyc", Some(false)),
            ("src/targets.snru", Some(true)),
            ("../x", None),
            ("src/../../x", None),
            ("/etc/x", None),
            ("src//x", None),
            ("src/", None),
            ("C:/x", None),
            ("src\\..\\x", None),
            ("src/a\nb", None),
            ("", None),
        ] {
            assert_eq!(admit(path).ok(), want, "{:?}", path);
        }
        assert!(no_twins(["a/b", "a/c", "ab"].into_iter()).is_ok());
        assert!(no_twins(["a/b", "A/c"].into_iter()).is_err());
        assert!(no_twins(["src/É.snru", "src/é.snru"].into_iter()).is_err());
        assert!(is_packed("README.md") && is_packed("LICENSE-MIT") && is_packed("src/a/b.snru") && !is_packed("notes.txt") && !is_packed("src"));
    }

    #[test]
    fn hash_tells_files_apart() {
        let files = |list: &[(&str, &str)]| list.iter().map(|(p, t)| (p.to_string(), t.as_bytes().to_vec())).collect::<Files>();
        let one = hash(&files(&[("a", "bc")]));
        assert_eq!(one, crate::lock::sha256(b"a\x002\x00bc"));
        for other in [&[("ab", "c")][..], &[("a", "b"), ("c", "")], &[("a", "bd")], &[]] {
            assert_ne!(one, hash(&files(other)));
        }
        // Whatever the pieces are, it is the hash of all of it.
        let data: Vec<u8> = (0..1000u32).map(|i| (i * 7) as u8).collect();
        for cut in [0, 1, 55, 63, 64, 65, 127, 128, 999, 1000] {
            let mut h = Sha256::new();
            h.update(&data[..cut]);
            h.update(&data[cut..]);
            assert_eq!(h.finish(), crate::lock::sha256(&data));
        }
        assert_eq!(crate::lock::sha256(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
