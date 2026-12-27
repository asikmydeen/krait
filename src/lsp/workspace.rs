//! Workspace outlines depend on file contents and editor overlays. They carry no type or proof facts.
use super::{document_symbols, Json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};

pub(super) fn file_path(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let raw = rest.strip_prefix("localhost").filter(|p| p.starts_with('/')).unwrap_or(rest);
    if !raw.starts_with('/') || raw.starts_with("//") || raw.contains(['?', '#']) { return None; }
    let mut bytes = Vec::new();
    let mut iter = raw.bytes();
    while let Some(b) = iter.next() {
        bytes.push(if b == b'%' {
            let next = |ch: u8| (ch as char).to_digit(16).map(|n| n as u8);
            next(iter.next()?)? * 16 + next(iter.next()?)?
        } else { b });
    }
    let text = String::from_utf8(bytes).ok()?;
    if text.contains('\0') { return None; }
    #[cfg(windows)]
    let text = text.strip_prefix('/').filter(|p| p.as_bytes().get(1) == Some(&b':')).unwrap_or(&text);
    let p = PathBuf::from(text);
    (p.is_absolute() && !p.components().any(|c| c == Component::ParentDir)).then_some(p)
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
    path.extension().is_some_and(|e| e == "kr")
}

fn folders(value: Option<&Json>) -> impl Iterator<Item = PathBuf> + '_ {
    let items = match value { Some(Json::Arr(items)) => items.as_slice(), _ => &[] };
    items.iter().filter_map(|f| file_path(f.get("uri")?.as_str()?))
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
        if !matches!(params.get("workspaceFolders"), Some(Json::Arr(_))) {
            if let Some(p) = params.get("rootUri").and_then(Json::as_str).and_then(file_path) {
                self.roots.insert(p);
            }
        }
        self.single_file = self.roots.is_empty() && !matches!(params.get("workspaceFolders"), Some(Json::Arr(_)));
    }

    pub fn change(&mut self, params: &Json) {
        if let Some(event) = params.get("event") {
            for p in folders(event.get("removed")) { self.roots.remove(&p); }
            self.roots.extend(folders(event.get("added")));
            self.single_file = false;
        }
    }

    fn files(&self) -> BTreeSet<PathBuf> {
        let mut files = BTreeSet::new();
        let mut dirs: Vec<_> = self.roots.iter().cloned().collect();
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
    fn includes(&self, path: &Path) -> bool {
        self.roots.iter().any(|root| {
            let Ok(relative) = path.strip_prefix(root) else { return false };
            let mut p = root.clone();
            relative.components().all(|c| {
                p.push(c);
                (p == path || !ignored_dir(&p)) && !fs::symlink_metadata(&p).is_ok_and(|m| m.is_symlink())
            })
        })
    }

    pub fn may_rename(&self, path: &Path, project: &Path) -> bool {
        let Ok(relative) = path.strip_prefix(project) else { return false };
        let mut p = project.to_path_buf();
        source(path) && (self.single_file || self.includes(path)) && relative.components().all(|part| {
            p.push(part);
            (p == path || !ignored_dir(&p)) && !fs::symlink_metadata(&p).is_ok_and(|m| m.is_symlink())
        })
    }

    pub fn search(&mut self, query: &str, docs: &HashMap<String, String>) -> Vec<Json> {
        let mut files: BTreeMap<_, _> = self.files().into_iter().map(|p| (p, None)).collect();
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
