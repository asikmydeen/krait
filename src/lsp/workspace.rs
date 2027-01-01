//! Workspace outlines depend on file contents and editor overlays. They carry no type or proof facts.
use super::{document_symbols, Json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(super) fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let raw = rest.strip_prefix("localhost").filter(|p| p.starts_with('/')).unwrap_or(rest);
    if !raw.starts_with('/') || raw.starts_with("//") || raw.contains(['?', '#']) { return None; }
    let (bytes, valid) = unescape(raw);
    let text = String::from_utf8(bytes).ok().filter(|_| valid)?;
    if text.contains('\0') { return None; }
    #[cfg(windows)]
    let text = text.strip_prefix('/').filter(|p| p.as_bytes().get(1) == Some(&b':')).unwrap_or(&text);
    let p = PathBuf::from(text);
    (p.is_absolute() && !p.components().any(|c| c == Component::ParentDir)).then_some(p)
}

/// The bytes of a path in a URI, and whether every `%` in it starts an escape. One that does
/// not stays as it is.
pub(super) fn unescape(raw: &str) -> (Vec<u8>, bool) {
    let digit = |b: Option<&u8>| b.and_then(|b| (*b as char).to_digit(16)).map(|n| n as u8);
    let (mut bytes, mut valid) = (Vec::with_capacity(raw.len()), true);
    let mut rest = raw.as_bytes();
    while let Some((&b, tail)) = rest.split_first() {
        rest = tail;
        if b != b'%' { bytes.push(b); continue; }
        match (digit(tail.first()), digit(tail.get(1))) {
            (Some(high), Some(low)) => {
                bytes.push(high * 16 + low);
                rest = &tail[2..];
            }
            _ => {
                bytes.push(b);
                valid = false;
            }
        }
    }
    (bytes, valid)
}

pub(super) fn file_uri(path: &Path) -> Option<String> {
    let mut uri = String::from("file://");
    let text = path.to_str()?;
    #[cfg(windows)]
    let text = text.replace('\\', "/");
    if !text.starts_with('/') { uri.push('/'); }
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~:".contains(&b) { uri.push(b as char); }
        else { use std::fmt::Write; write!(uri, "%{b:02X}").ok()?; }
    }
    Some(uri)
}

fn ignored_dir(path: &Path) -> bool {
    path.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with('.') || matches!(n, "node_modules" | "target"))
}

fn source(path: &Path) -> bool {
    path.extension().is_some_and(|e| e == crate::loader::SOURCE_EXTENSION)
}

fn folders(value: Option<&Json>) -> impl Iterator<Item = PathBuf> + '_ {
    let items = match value { Some(Json::Arr(items)) => items.as_slice(), _ => &[] };
    items.iter().filter_map(|f| file_path(f.get("uri")?.as_str()?))
}

/// The source files that a walk from `dirs` finds. It follows no symbolic links.
pub(super) fn files_below(mut dirs: Vec<PathBuf>) -> BTreeSet<PathBuf> {
    let mut files = BTreeSet::new();
    let mut visited = BTreeSet::new();
    while let Some(dir) = dirs.pop() {
        if !visited.insert(dir.clone()) { continue; }
        let Ok(entries) = fs::read_dir(dir) else { continue };
        for entry in entries.flatten() {
            let Ok(kind) = entry.file_type() else { continue };
            let p = entry.path();
            if kind.is_dir() && !ignored_dir(&p) { dirs.push(p); }
            else if kind.is_file() && source(&p) { files.insert(p); }
        }
    }
    files
}

// An unsaved file is absent from the directory listing. Check the same directory
// exclusions and symbolic links the disk walk would encounter before admitting it.
fn reaches(root: &Path, path: &Path) -> bool {
    let Ok(relative) = path.strip_prefix(root) else { return false };
    let mut p = root.to_path_buf();
    relative.components().all(|c| {
        p.push(c);
        (p == path || !ignored_dir(&p)) && !fs::symlink_metadata(&p).is_ok_and(|m| m.is_symlink())
    })
}

struct Outline {
    text: String,
    uri: String,
    symbols: Vec<Json>,
}

#[derive(Default)]
pub(super) struct Workspace {
    roots: BTreeSet<PathBuf>,
    single_file: bool,
    outlines: HashMap<PathBuf, Outline>,
}

impl Workspace {
    pub fn initialize(&mut self, params: &Json) {
        self.roots = folders(params.get("workspaceFolders")).collect();
        // Some editors send an empty list when they open a single file.
        let listed = matches!(params.get("workspaceFolders"), Some(Json::Arr(items)) if !items.is_empty());
        if !listed {
            if let Some(p) = params.get("rootUri").and_then(Json::as_str).and_then(file_path) {
                self.roots.insert(p);
            }
        }
        self.single_file = self.roots.is_empty() && !listed;
    }

    pub fn change(&mut self, params: &Json) {
        if let Some(event) = params.get("event") {
            for p in folders(event.get("removed")) { self.roots.remove(&p); }
            self.roots.extend(folders(event.get("added")));
            self.single_file = false;
        }
    }

    fn includes(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| reaches(root, path))
    }

    /// Where the programs are that can load `path` when no manifest says so.
    pub fn folder<'a>(&'a self, path: &'a Path) -> Option<&'a Path> {
        if self.single_file { return path.parent(); }
        self.roots.iter().find(|root| reaches(root, path)).map(PathBuf::as_path)
    }

    pub fn may_rename(&self, path: &Path, project: &Path) -> bool {
        source(path) && (self.single_file || self.includes(path)) && reaches(project, path)
    }

    pub fn search(&mut self, query: &str, docs: &HashMap<String, String>) -> Vec<Json> {
        let mut files: BTreeMap<_, _> = files_below(self.roots.iter().cloned().collect()).into_iter().map(|p| (p, None)).collect();
        for (uri, text) in docs {
            if let Some(p) = file_path(uri) {
                if source(&p) && (self.single_file || self.includes(&p)) {
                    files.insert(p, Some((uri, text)));
                }
            }
        }
        let mut previous = std::mem::take(&mut self.outlines);
        let mut retained = 0;
        // Keep only the first 200 matches even for an empty query on a large tree.
        // BTreeMap traversal supplies the file/source tiebreaker for equal names.
        let mut matches = BTreeMap::new();
        let mut sequence = 0;
        let query = query.trim().to_lowercase();
        for (path, overlay) in files {
            let (uri, text) = match overlay {
                Some((uri, text)) => (uri.clone(), text.clone()),
                None => {
                    let (Some(uri), Ok(text)) = (file_uri(&path), fs::read_to_string(&path)) else { continue };
                    (uri, text)
                }
            };
            let outline = previous.remove(&path).filter(|old| old.text == text && old.uri == uri)
                .unwrap_or_else(|| Outline { symbols: document_symbols(&uri, &text), uri, text });
            for symbol in &outline.symbols {
                let name = symbol.get("name").and_then(Json::as_str).unwrap_or("");
                if name.to_lowercase().contains(&query) {
                    matches.insert((name.to_string(), sequence), symbol.clone());
                    if matches.len() > 200 { matches.pop_last(); }
                    sequence += 1usize;
                }
            }
            // Large workspaces are still searched in full. Limit only what stays between requests.
            if self.outlines.len() < 1024 && retained + outline.text.len() <= 8 * 1024 * 1024 {
                retained += outline.text.len();
                self.outlines.insert(path, outline);
            }
        }
        matches.into_values().collect()
    }
}
