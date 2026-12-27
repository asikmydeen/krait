//! Plan a rename in the compiler's module graph. Token indices survive a change of identifier
//! length, so a second resolution can reject capture even when the edited program still checks.
use super::{workspace::{self, Workspace}, Json, Lines};
use crate::lexer::{lex, Tok, Token};
use crate::loader::{self, NameIndex, NameSite, SiteKind};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;

struct Source {
    text: String,
    tokens: Vec<Token>,
    starts: Vec<usize>,
    lines: Lines,
}

impl Source {
    fn new(text: String) -> Result<Self> {
        let tokens = lex(&text).map_err(|_| "cannot read source tokens")?;
        let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        Ok(Self { lines: Lines::new(&text), text, tokens, starts })
    }

    fn ident(&self, i: usize) -> Option<&str> {
        match &self.tokens.get(i)?.tok { Tok::Ident(s) => Some(s), _ => None }
    }

    fn range(&self, i: usize) -> Json {
        self.lines.range(self.tokens[i].span, self.ident(i).unwrap_or("").chars().count())
    }

    fn offset(&self, i: usize) -> Option<usize> {
        let span = self.tokens[i].span;
        let start = *self.starts.get(span.line.checked_sub(1)?)?;
        self.text.get(start..)?.char_indices().nth(span.col.checked_sub(1)?).map(|(n, _)| start + n)
    }

    fn token(&self, site: &NameSite) -> Option<usize> {
        let mut i = self.tokens.binary_search_by_key(&(site.span.line, site.span.col), |t| (t.span.line, t.span.col)).ok()?;
        match site.kind {
            SiteKind::Declaration => {
                if !matches!(self.tokens[i].tok, Tok::Fn | Tok::Const) { return None; }
                // The loader has already generated an ordinary function body for extern JS/Python.
                if i >= 2 && self.tokens[i - 2].tok == Tok::Extern { return None; }
                i += 1;
            }
            SiteKind::Call => {
                if self.tokens[i].tok != Tok::LParen { return None; }
                i = i.checked_sub(1)?;
                while self.tokens[i].tok == Tok::RParen { i = i.checked_sub(1)?; }
            }
            SiteKind::Path | SiteKind::Import => {
                if site.kind == SiteKind::Import && self.tokens[i].tok == Tok::Use { i += 1; }
                while self.tokens.get(i + 1).is_some_and(|t| t.tok == Tok::ColonColon)
                    && self.ident(i + 2).is_some() { i += 2; }
            }
        }
        (self.ident(i)? == site.spelling).then_some(i)
    }

    fn at(&self, line: usize, col: usize) -> Option<usize> {
        self.tokens.iter().enumerate().find_map(|(i, t)| {
            if t.span.line.checked_sub(1)? != line { return None; }
            let length = self.ident(i)?.encode_utf16().count();
            let start = self.lines.0.get(line)?.units(t.span.col.checked_sub(1)?);
            (col >= start && col - start < length).then_some(i)
        })
    }
}

struct Snapshot {
    sources: HashMap<PathBuf, Source>,
    sites: Vec<NameSite>,
}

impl Snapshot {
    fn checked(entry: &Path, graph: &crate::registry::graph::Graph, buffers: &HashMap<PathBuf, String>) -> Result<Self> {
        let mut index = NameIndex::default();
        crate::range::reset_solver();
        let program = loader::load_sources(entry, None, graph, None, Some(buffers), Some(&mut index))
            .map_err(|e| e.into_iter().next().map_or_else(|| "cannot resolve program".to_string(), |d| d.msg))?;
        let name = entry.to_str().ok_or("expected a UTF-8 path")?;
        crate::check_loaded(name, program, false, graph, &mut crate::Timings::default())
            .map_err(|e| e.into_iter().next().map_or_else(|| "cannot check program".to_string(), |d| d.msg))?;
        let mut sources = HashMap::new();
        for (path, text) in index.sources { sources.insert(path, Source::new(text)?); }
        Ok(Self { sources, sites: index.sites })
    }

    fn bindings(&self, target: &str) -> Result<BTreeMap<(PathBuf, usize), bool>> {
        let mut refs = BTreeMap::new();
        for site in self.sites.iter().filter(|s| s.target == target) {
            let i = self.sources.get(&site.file).and_then(|s| s.token(site))
                .ok_or("the compiler could not locate every reference in source")?;
            refs.insert((site.file.clone(), i), site.alias);
        }
        Ok(refs)
    }
}

pub(super) fn request(params: &Json, docs: &HashMap<String, String>, workspace: &Workspace, prepare: bool,
    versions: Option<&HashMap<String, Json>>) -> Result<Json> {
    let uri = params.get("textDocument").and_then(|d| d.get("uri")).and_then(Json::as_str).ok_or("expected a document URI")?;
    let path = workspace::file_path(uri).ok_or("rename needs a local file")?;
    let pos = params.get("position").ok_or("expected a cursor position")?;
    let line = pos.get("line").and_then(Json::as_usize).ok_or("expected a line")?;
    let col = pos.get("character").and_then(Json::as_usize).ok_or("expected a character")?;
    let mut buffers = HashMap::new();
    let mut uris = HashMap::new();
    for (uri, text) in docs {
        if let Some(p) = workspace::file_path(uri) {
            let canonical = crate::watch::canonical(&p);
            if uris.insert(canonical.clone(), uri).is_some() { return Err("two editor buffers name the same file".into()); }
            buffers.insert(canonical, text.clone());
        }
    }
    let (entry, project) = match crate::manifest::find(&path) {
        Some(manifest) => {
            let m = crate::manifest::load(&manifest).map_err(|e| e.to_string())?;
            let entry = m.entry_path();
            let lib = m.dir.join("src/lib.kr");
            let exists = |p: &Path| p.is_file() || buffers.contains_key(&crate::watch::canonical(p));
            (if exists(&entry) || !exists(&lib) { entry } else { lib }, m.dir)
        }
        None => (path.clone(), path.parent().ok_or("document has no directory")?.to_owned()),
    };
    if !workspace.may_rename(&path, &project) { return Err("document is outside the project sources".into()); }
    let graph = crate::registry::graph::of(&entry).map_err(|e| e.msg)?;
    let before = Snapshot::checked(&entry, &graph, &buffers)?;
    let selected = before.sources.keys().find(|p| crate::watch::canonical(p) == crate::watch::canonical(&path))
        .ok_or("document is outside the entry's module graph")?;
    let source = &before.sources[selected];
    let i = source.at(line, col).ok_or("select a function or constant name")?;
    let mut targets = before.sites.iter().filter(|s| !s.alias && &s.file == selected && source.token(s) == Some(i))
        .map(|s| s.target.as_str()).collect::<BTreeSet<_>>();
    let target = targets.pop_first().filter(|_| targets.is_empty()).ok_or("cannot resolve this name uniquely")?;
    let mut decls = before.sites.iter().filter(|s| s.target == target && s.renameable);
    let decl = decls.next().filter(|_| decls.next().is_none()).ok_or("rename supports project functions and constants")?;
    let refs = before.bindings(target)?;
    for ((file, _), alias) in &refs {
        if !alias && !workspace.may_rename(file, &project) { return Err("a required edit is outside the project sources".into()); }
    }
    let old = &decl.spelling;
    if prepare { return Ok(Json::obj(vec![("range", source.range(i)), ("placeholder", Json::str(old))])); }
    let new = params.get("newName").and_then(Json::as_str).ok_or("expected a new name")?;
    if !crate::registry::is_module_name(new) || matches!(new, "main" | "self" | "result" | "super" | "crate")
        || crate::check::is_builtin(new) || crate::mono::is_builtin_generic(new) {
        return Err("choose a Krait identifier that is available for a declaration".into());
    }

    let new_target = target.rsplit_once("::").map_or_else(|| new.to_owned(), |(m, _)| format!("{m}::{new}"));
    if target != new_target && before.sites.iter().any(|s| s.kind == SiteKind::Declaration && s.target == new_target) {
        return Err("a declaration already has that name".into());
    }
    let mut edits = BTreeMap::<&Path, Vec<usize>>::new();
    for ((path, i), alias) in &refs {
        if !alias { edits.entry(path).or_default().push(*i); }
    }
    // Keep even closed files at the revision we just checked.
    for (p, s) in &before.sources { buffers.insert(crate::watch::canonical(p), s.text.clone()); }
    let mut changes = Vec::new();
    for (path, items) in &edits {
        let source = &before.sources[*path];
        let key = crate::watch::canonical(path);
        let uri = uris.get(&key).map(|u| (*u).clone()).or_else(|| workspace::file_uri(path)).ok_or("cannot form a file URI")?;
        let text = buffers.get_mut(&key).ok_or("source is missing")?;
        let mut replacements = Vec::new();
        for i in items.iter().rev().copied() {
            let start = source.offset(i).ok_or("source position is invalid")?;
            if text.get(start..start + old.len()) != Some(old.as_str()) { return Err("source differs from its resolved spelling".into()); }
            text.replace_range(start..start + old.len(), new);
            replacements.push(Json::obj(vec![("range", source.range(i)), ("newText", Json::str(new))]));
        }
        changes.push((uri, Json::Arr(replacements)));
    }
    let after = Snapshot::checked(&entry, &graph, &buffers)?;
    if refs != after.bindings(&new_target)? {
        return Err("rename would change which declaration a reference uses".into());
    }
    match versions {
        None => Ok(Json::obj(vec![("changes", Json::Obj(changes))])),
        Some(versions) => {
            let docs = changes.into_iter().map(|(uri, edits)| {
                let version = versions.get(&uri).cloned().unwrap_or(Json::Null);
                Json::obj(vec![("textDocument", Json::obj(vec![("uri", Json::str(uri)), ("version", version)])), ("edits", edits)])
            }).collect();
            Ok(Json::obj(vec![("documentChanges", Json::Arr(docs))]))
        }
    }
}
