//! Plan a rename in the compiler's module graph. Token indices survive a change of identifier
//! length, so a second resolution can reject capture even when the edited program still checks.
//! A file can be part of several programs, so the plan covers every root of the project.
use super::{workspace::{self, Workspace}, Json, Lines};
use crate::lexer::{lex, Tok, Token};
use crate::loader::{self, NameIndex, NameSite, SiteKind};
use crate::watch::canonical;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

type Result<T> = std::result::Result<T, String>;
/// The text of each file by its canonical path. All roots see the same revision of a file.
type Texts = HashMap<PathBuf, String>;
/// Identifier tokens by canonical path and index, and whether each is an explicit alias.
type Refs = BTreeMap<(PathBuf, usize), bool>;

const UNLOCATED: &str = "the compiler could not locate every reference in source";

struct Source<'a> {
    text: &'a str,
    tokens: Vec<Token>,
    starts: Vec<usize>,
    lines: Lines,
}

impl<'a> Source<'a> {
    fn new(text: &'a str) -> Result<Self> {
        let tokens = lex(text).map_err(|_| "cannot read source tokens")?;
        let starts = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        Ok(Self { lines: Lines::new(text), text, tokens, starts })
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

/// The declaration to rename. Its module path can differ between roots, its place cannot.
struct Declaration {
    file: PathBuf,
    token: usize,
    name: String,
}

/// What one root loads.
struct Snapshot {
    root: PathBuf,
    /// The canonical path of each file by the path that the loader has for it.
    files: HashMap<PathBuf, PathBuf>,
    sites: Vec<NameSite>,
}

impl Snapshot {
    /// The files are complete only without an error. A program that does not load `needed` has
    /// no reference to what is declared there, so nothing but its names is resolved.
    fn checked(root: &Path, needed: Option<&Path>, texts: &mut Texts) -> (Self, Result<()>) {
        let mut index = NameIndex::default();
        let result = check(root, needed, texts, &mut index);
        let files = index.sources.into_iter().map(|(path, text)| {
            let file = canonical(&path);
            texts.entry(file.clone()).or_insert(text);
            (path, file)
        }).collect();
        (Self { root: root.to_owned(), files, sites: index.sites }, result)
    }

    /// The target that `decl` has in this root, if the root loads it.
    fn target(&self, decl: &Declaration, texts: &Texts) -> Result<Option<&str>> {
        let Some((path, _)) = self.files.iter().find(|(_, file)| **file == decl.file) else { return Ok(None) };
        let source = Source::new(&texts[&decl.file])?;
        self.sites.iter().find(|s| s.kind == SiteKind::Declaration && s.file == *path && source.token(s) == Some(decl.token))
            .map(|s| Some(s.target.as_str())).ok_or_else(|| UNLOCATED.into())
    }

    fn bindings(&self, target: &str, texts: &Texts) -> Result<Refs> {
        let mut sources = HashMap::new();
        let mut refs = Refs::new();
        for site in self.sites.iter().filter(|s| s.target == target) {
            let file = self.files.get(&site.file).ok_or(UNLOCATED)?;
            if !sources.contains_key(file) { sources.insert(file, Source::new(&texts[file])?); }
            let i = sources[file].token(site).ok_or(UNLOCATED)?;
            refs.insert((file.clone(), i), site.alias);
        }
        Ok(refs)
    }

    /// The declaration that the name at a position of `document` leads to, and the range of
    /// that name. There is none if this root does not load the document.
    fn select(&self, document: &Path, line: usize, col: usize, texts: &Texts) -> Result<Option<(Declaration, Json)>> {
        let Some((path, _)) = self.files.iter().find(|(_, file)| *file == document) else { return Ok(None) };
        let source = Source::new(&texts[document])?;
        let i = source.at(line, col).ok_or("select a function or constant name")?;
        let mut targets = self.sites.iter().filter(|s| !s.alias && s.file == *path && source.token(s) == Some(i))
            .map(|s| s.target.as_str()).collect::<BTreeSet<_>>();
        let target = targets.pop_first().filter(|_| targets.is_empty()).ok_or("cannot resolve this name uniquely")?;
        let mut decls = self.sites.iter().filter(|s| s.target == target && s.renameable);
        let decl = decls.next().filter(|_| decls.next().is_none()).ok_or("rename supports project functions and constants")?;
        let file = self.files.get(&decl.file).ok_or(UNLOCATED)?;
        let token = Source::new(&texts[file])?.token(decl).ok_or(UNLOCATED)?;
        Ok(Some((Declaration { file: file.clone(), token, name: decl.spelling.clone() }, source.range(i))))
    }
}

fn check(root: &Path, needed: Option<&Path>, texts: &Texts, index: &mut NameIndex) -> Result<()> {
    let graph = crate::registry::graph::of(root).map_err(|e| e.msg)?;
    let name = root.to_str().ok_or("expected a UTF-8 path")?;
    crate::range::reset_solver();
    let program = loader::load_sources(root, None, &graph, None, Some(texts), Some(index))
        .map_err(|e| e.into_iter().next().map_or_else(|| "cannot resolve program".to_string(), |d| d.msg))?;
    if needed.is_some_and(|file| !index.sources.keys().any(|p| canonical(p) == file)) { return Ok(()); }
    crate::check_loaded(name, program, false, &graph, &mut crate::Timings::default())
        .map_err(|e| e.into_iter().next().map_or_else(|| "cannot check program".to_string(), |d| d.msg))?;
    Ok(())
}

/// Whether a file may load others of the project. One that has no tokens may.
fn has_modules(text: &str) -> bool {
    text.contains("mod") && lex(text).map_or(true, |tokens| {
        tokens.windows(2).any(|t| t[0].tok == Tok::Mod && matches!(&t[1].tok, Tok::Ident(n) if n != "std"))
    })
}

fn mentions(text: &str, name: &str) -> bool {
    match lex(text) {
        Ok(tokens) => tokens.iter().any(|t| matches!(&t.tok, Tok::Ident(n) if n == name)),
        Err(_) => text.split(|c: char| !c.is_alphanumeric() && c != '_').any(|word| word == name),
    }
}

pub(super) fn request(params: &Json, docs: &HashMap<String, String>, workspace: &Workspace, prepare: bool,
    versions: Option<&HashMap<String, Json>>) -> Result<Json> {
    let uri = params.get("textDocument").and_then(|d| d.get("uri")).and_then(Json::as_str).ok_or("expected a document URI")?;
    let path = workspace::file_path(uri).ok_or("rename needs a local file")?;
    let pos = params.get("position").ok_or("expected a cursor position")?;
    let line = pos.get("line").and_then(Json::as_usize).ok_or("expected a line")?;
    let col = pos.get("character").and_then(Json::as_usize).ok_or("expected a character")?;
    let mut texts = Texts::new();
    let mut uris = HashMap::new();
    let mut open = Vec::new();
    for (uri, text) in docs {
        if let Some(p) = workspace::file_path(uri) {
            let file = canonical(&p);
            if uris.insert(file.clone(), uri).is_some() { return Err("two editor buffers name the same file".into()); }
            texts.insert(file, text.clone());
            open.push(p);
        }
    }
    // These have to check. Other files with modules count only if they have the name.
    let (main, project) = match crate::manifest::find(&path) {
        Some(manifest) => {
            let m = crate::manifest::load(&manifest).map_err(|e| e.to_string())?;
            let mut main = vec![m.entry_path(), m.dir.join("src/lib.kr")];
            main.retain(|p| p.is_file() || texts.contains_key(&canonical(p)));
            main.dedup_by_key(|p| canonical(p));
            (main, m.dir)
        }
        None => (vec![path.clone()], workspace.folder(&path).ok_or("document is outside the project sources")?.to_owned()),
    };
    if !workspace.may_rename(&path, &project) { return Err("document is outside the project sources".into()); }
    let others = std::iter::once_with(|| {
        let mut files = workspace::files_below(vec![project.clone()]);
        files.extend(open.iter().filter(|p| workspace.may_rename(p, &project)).cloned());
        files
    }).flatten();

    let document = canonical(&path);
    let mut roots = Vec::new();
    let mut failed = Vec::new();
    let mut loaded = HashSet::new();
    let mut selected = None;
    for (n, root) in main.iter().cloned().chain(others).enumerate() {
        let is_main = n < main.len();
        if !is_main {
            let file = canonical(&root);
            if loaded.contains(&file) || main.contains(&root) { continue; }
            if !texts.contains_key(&file) {
                let Ok(text) = std::fs::read_to_string(&root) else { continue };
                if !has_modules(&text) { continue; }
                texts.insert(file, text);
            } else if !has_modules(&texts[&file]) { continue; }
        }
        let needed = selected.as_ref().filter(|_| !is_main).map(|(decl, _): &(Declaration, Json)| decl.file.as_path());
        let (snapshot, result) = Snapshot::checked(&root, needed, &mut texts);
        if let Err(msg) = result {
            failed.push((snapshot, msg, is_main));
            continue;
        }
        if selected.is_none() { selected = snapshot.select(&document, line, col, &texts)?; }
        loaded.extend(snapshot.files.values().cloned());
        roots.push(snapshot);
        if prepare && selected.is_some() { break; }
    }
    // What a root with an error loads may still be fine as a part of another one.
    failed.retain(|(snapshot, ..)| !loaded.contains(&canonical(&snapshot.root)));
    let Some((decl, range)) = selected else {
        let reason = failed.into_iter().find(|(snapshot, _, is_main)| *is_main || snapshot.files.values().any(|f| *f == document));
        return Err(reason.map_or_else(|| "no program or library of the project loads this document".into(), |(_, msg, _)| msg));
    };
    let old = &decl.name;
    if prepare { return Ok(Json::obj(vec![("range", range), ("placeholder", Json::str(old))])); }
    let new = params.get("newName").and_then(Json::as_str).ok_or("expected a new name")?;
    if !crate::registry::is_module_name(new) || matches!(new, "main" | "self" | "result" | "super" | "crate")
        || crate::check::is_builtin(new) || crate::mono::is_builtin_generic(new) {
        return Err("choose a Krait identifier that is available for a declaration".into());
    }
    for (snapshot, msg, is_main) in failed {
        if is_main { return Err(msg); }
        let shown = |p: &Path| p.strip_prefix(&project).unwrap_or(p).display().to_string();
        let root = shown(&snapshot.root);
        if mentions(&texts[&canonical(&snapshot.root)], old) {
            return Err(format!("`{root}` also has `{old}` and does not check; fix it first, or rename by hand"));
        }
        let module = snapshot.files.iter().filter(|(p, file)| p.starts_with(&project) && !loaded.contains(*file) && mentions(&texts[*file], old))
            .map(|(p, _)| p).min();
        if let Some(module) = module {
            return Err(format!("`{}` also has `{old}` and `{root}`, which loads it, does not check; fix it first, or rename by hand", shown(module)));
        }
    }

    let mut refs = Refs::new();
    let mut bindings = Vec::new();
    for snapshot in &roots {
        let Some(target) = snapshot.target(&decl, &texts)? else { bindings.push(Refs::new()); continue };
        // `self` is only in front of the name of a builtin, which `new` is not.
        let new_target = target.rsplit_once("::").filter(|(m, _)| *m != "self").map_or_else(|| new.to_owned(), |(m, _)| format!("{m}::{new}"));
        if target != new_target && snapshot.sites.iter().any(|s| s.kind == SiteKind::Declaration && s.target == new_target) {
            return Err("a declaration already has that name".into());
        }
        let own = snapshot.bindings(target, &texts)?;
        refs.extend(own.iter().map(|(at, alias)| (at.clone(), *alias)));
        bindings.push(own);
    }
    let mut edits = BTreeMap::<&Path, Vec<usize>>::new();
    for ((file, i), alias) in &refs {
        if !alias { edits.entry(file).or_default().push(*i); }
    }
    let mut paths = HashMap::<&Path, &Path>::new();
    for (snapshot, own) in roots.iter().zip(&bindings) {
        let files: HashSet<_> = snapshot.files.values().collect();
        // An edit for one root must not touch a name that is something else in another.
        if !refs.iter().filter(|((file, _), _)| files.contains(file)).eq(own) {
            return Err("programs of the project disagree on what a reference names; rename by hand".into());
        }
        for (path, file) in snapshot.files.iter().filter(|(_, file)| edits.contains_key(file.as_path())) {
            if !paths.contains_key(file.as_path()) || workspace.may_rename(path, &project) { paths.insert(file, path); }
        }
    }
    let mut changes = Vec::new();
    for (file, items) in &edits {
        let path = paths[file];
        if !workspace.may_rename(path, &project) { return Err("a required edit is outside the project sources".into()); }
        let uri = uris.get(*file).map(|u| (*u).clone()).or_else(|| workspace::file_uri(path)).ok_or("cannot form a file URI")?;
        let source = Source::new(&texts[*file])?;
        let mut text = source.text.to_owned();
        let mut replacements = Vec::new();
        for i in items.iter().rev().copied() {
            let start = source.offset(i).ok_or("source position is invalid")?;
            if text.get(start..start + old.len()) != Some(old.as_str()) { return Err("source differs from its resolved spelling".into()); }
            text.replace_range(start..start + old.len(), new);
            replacements.push(Json::obj(vec![("range", source.range(i)), ("newText", Json::str(new))]));
        }
        texts.insert(file.to_path_buf(), text);
        changes.push((uri, Json::Arr(replacements)));
    }
    // A root without references has no edited file.
    for (before, own) in roots.iter().zip(&bindings).filter(|(_, own)| !own.is_empty()) {
        let (after, result) = Snapshot::checked(&before.root, None, &mut texts);
        result?;
        let target = after.target(&decl, &texts)?.ok_or(UNLOCATED)?;
        if *own != after.bindings(target, &texts)? {
            return Err("rename would change which declaration a reference uses".into());
        }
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
