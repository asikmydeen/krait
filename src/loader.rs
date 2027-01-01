//! Module loading and name resolution.
//!
//! A crate is the root file plus every file reachable through `mod name;`.
//! Each module's items are renamed to their fully qualified path
//! (`outer::inner::item`) and `use` imports become aliases, so the rest of the
//! compiler only ever sees one flat program.
//!
//! A file is loaded once. Where else a `mod` leads to it, that name is one more name for
//! the same module, so that a type which two packages share is one type. The program, each
//! package and `std` are trees of their own: a path is looked up in the module it is in and
//! in those around it, and ends at the top of the tree.

use crate::ast::*;
use crate::lexer::{self, Tok};
use crate::parser::Parser;
use crate::registry::graph::Graph;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::rc::Rc;

#[derive(Clone)]
pub struct LoadError {
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub msg: String,
}

/// Where the modules compiled into the binary appear to live.
pub const BUNDLED: &str = "<saanru>";

pub const SOURCE_EXTENSION: &str = "snru";

const STD: &[(&str, &str)] = &[
    ("mod", include_str!("../std/mod.snru")),
    ("fs", include_str!("../std/fs.snru")),
    ("hash", include_str!("../std/hash.snru")),
    ("http", include_str!("../std/http.snru")),
    ("io", include_str!("../std/io.snru")),
    ("json", include_str!("../std/json.snru")),
    ("link", include_str!("../std/link.snru")),
    ("link_page", include_str!("../std/link_page.snru")),
    ("map", include_str!("../std/map.snru")),
    ("model", include_str!("../std/model.snru")),
    ("net", include_str!("../std/net.snru")),
    ("node", include_str!("../std/node.snru")),
    ("path", include_str!("../std/path.snru")),
    ("py", include_str!("../std/py.snru")),
    ("result", include_str!("../std/result.snru")),
    ("services", include_str!("../std/services.snru")),
    ("set", include_str!("../std/set.snru")),
    ("str", include_str!("../std/str.snru")),
    ("task", include_str!("../std/task.snru")),
    ("testing", include_str!("../std/testing.snru")),
    ("tls", include_str!("../std/tls.snru")),
    ("ui/mod", include_str!("../std/ui/mod.snru")),
    ("ui/app", include_str!("../std/ui/app.snru")),
    ("ui/edit", include_str!("../std/ui/edit.snru")),
    ("ui/gauge", include_str!("../std/ui/gauge.snru")),
    ("ui/moving", include_str!("../std/ui/moving.snru")),
    ("ui/space", include_str!("../std/ui/space.snru")),
    ("ui/layout", include_str!("../std/ui/layout.snru")),
    ("ui/matrix", include_str!("../std/ui/matrix.snru")),
    ("ui/canvas", include_str!("../std/ui/canvas.snru")),
    ("ui/fonts", include_str!("../std/ui/fonts.snru")),
    ("ui/menu", include_str!("../std/ui/menu.snru")),
    ("ui/motion", include_str!("../std/ui/motion.snru")),
    ("ui/style", include_str!("../std/ui/style.snru")),
    ("ui/pictures", include_str!("../std/ui/pictures.snru")),
    ("ui/pointer", include_str!("../std/ui/pointer.snru")),
    ("ui/tabs", include_str!("../std/ui/tabs.snru")),
    ("ui/test", include_str!("../std/ui/test.snru")),
    ("ui/tip", include_str!("../std/ui/tip.snru")),
    ("ui/reader", include_str!("../std/ui/reader.snru")),
    ("ui/select", include_str!("../std/ui/select.snru")),
    ("ui/rows", include_str!("../std/ui/rows.snru")),
    ("ui/stuck", include_str!("../std/ui/stuck.snru")),
    ("ui/sizes", include_str!("../std/ui/sizes.snru")),
    ("ui/preview", include_str!("../std/ui/preview.snru")),
    ("ui/tiles", include_str!("../std/ui/tiles.snru")),
    ("ui/clip", include_str!("../std/ui/clip.snru")),
    ("ui/window", include_str!("../std/ui/window.snru")),
    ("ui/web", include_str!("../std/ui/web.snru")),
    ("vec", include_str!("../std/vec.snru")),
    ("wire", include_str!("../std/wire.snru")),
    ("ui/drop", include_str!("../std/ui/drop.snru")),
    ("dirs", include_str!("../std/dirs.snru")),
    ("settings", include_str!("../std/settings.snru")),
    ("settings_disk", include_str!("../std/settings_disk.snru")),
    ("settings_page", include_str!("../std/settings_page.snru")),
];

/// A file sharing a standard module name can switch between project and std classification
/// when its contents change. Recheck those edits in their full project.
pub fn may_be_std(stem: &std::ffi::OsStr) -> bool {
    STD.iter().any(|(name, _)| Path::new(name).file_name() == Some(stem))
}

/// For every module file by id, whether it is no code of the program: the standard library
/// that this compiler was built with, of which a changed copy counts as the program's own, or
/// what `saanru install rust` wrote for a crate.
pub fn std_files() -> Vec<bool> {
    crate::ast::module_files()
        .iter()
        .map(|file| {
            let path = Path::new(file);
            path.starts_with(BUNDLED) || is_crate(path) || file.strip_suffix(".snru").is_some_and(|stem| {
                STD.iter().filter(|(name, _)| Path::new(stem).ends_with(name))
                    .any(|(_, src)| crate::watch::read_to_string(path).is_ok_and(|text| text == *src))
            })
        })
        .collect()
}

/// The files a check depends on, for `saanru check --watch`.
pub mod seen {
    use std::cell::RefCell;
    use std::path::{Path, PathBuf};
    use std::time::SystemTime;

    /// When the file was written and how long it is; `None` without a file.
    pub type Stamp = Option<(SystemTime, u64)>;

    thread_local!(static SEEN: RefCell<Option<Vec<(PathBuf, Stamp)>>> = const { RefCell::new(None) });

    pub fn stamp(path: &Path) -> Stamp {
        let m = std::fs::metadata(path).ok().filter(|m| m.is_file())?;
        Some((m.modified().ok()?, m.len()))
    }

    pub fn start() {
        SEEN.with(|s| *s.borrow_mut() = Some(Vec::new()));
    }

    /// Call this before reading the file or testing for it, so that a change
    /// in between is noticed.
    pub fn note(path: &Path) {
        crate::watch::note(path);
        SEEN.with(|s| {
            if let Some(seen) = s.borrow_mut().as_mut() {
                if !path.starts_with(super::BUNDLED) && !seen.iter().any(|(p, _)| p == path) {
                    seen.push((path.to_path_buf(), stamp(path)));
                }
            }
        });
    }

    pub fn take() -> Vec<(PathBuf, Stamp)> {
        SEEN.with(|s| s.borrow_mut().take()).unwrap_or_default()
    }

    /// Whether the file exists, which the result of a check may depend on.
    pub fn exists(path: &Path) -> bool {
        note(path);
        crate::watch::exists(path)
    }
}

/// Reads a module from disk, or from the compiler itself for a bundled one.
pub fn read_module(path: &Path) -> std::io::Result<String> {
    match path.strip_prefix(Path::new(BUNDLED).join("std")) {
        Ok(rest) => STD
            .iter()
            .find(|(name, _)| rest == Path::new(&format!("{}.{SOURCE_EXTENSION}", name)))
            .map(|(_, text)| text.to_string())
            .ok_or_else(|| std::io::ErrorKind::NotFound.into()),
        Err(_) => crate::watch::read_to_string(path),
    }
}

/// Where a project has the modules for its crates: `rust::regex` is `regex/mod.snru` in it.
pub const CRATES: &str = ".saanru/rust";

/// Whether the file is a module that `saanru install rust` wrote.
pub fn is_crate(file: &Path) -> bool {
    file.ancestors().any(|dir| dir.ends_with(CRATES))
}

/// The paths in a file that begin with `rust::`, without that, and where they are. With
/// `use rust::reqwest;`, those that begin with `reqwest::` do as well.
fn crate_paths(toks: &[lexer::Token], program: &Program) -> Vec<(Vec<String>, Span)> {
    if !toks.iter().any(|t| matches!(&t.tok, Tok::Ident(n) if n == RUST_PREFIX)) { return Vec::new(); }
    let mut paths = Vec::new();
    let mut names: HashMap<&str, &[String]> = HashMap::from([(RUST_PREFIX, &[][..])]);
    for item in &program.items {
        let Item::Use { path, alias, span, .. } = item else { continue };
        if let Some((_, path)) = path.split_first().filter(|(first, _)| *first == RUST_PREFIX) {
            paths.push((path.to_vec(), *span));
            names.extend(alias.as_ref().or(path.last()).map(|n| (n.as_str(), path)));
        }
    }
    let name = |i: usize| match toks.get(i).map(|t| &t.tok) {
        Some(Tok::Ident(n)) => Some(n.as_str()),
        _ => None,
    };
    let joins = |i: usize| toks.get(i).is_some_and(|t| t.tok == Tok::ColonColon);
    let starts = |i: usize| joins(i + 1) && !(i > 0 && matches!(toks[i - 1].tok, Tok::ColonColon | Tok::Dot));
    let rest = |i: usize| (i + 2..).step_by(2).map_while(move |i| name(i).filter(|_| joins(i - 1)).map(str::to_string));
    let path = |i: usize| name(i).filter(|_| starts(i)).and_then(|n| names.get(n)).map(|of| (of.iter().cloned().chain(rest(i)).collect(), toks[i].span));
    paths.extend((0..toks.len()).filter_map(path));
    paths
}

/// The modules for crates, which nothing declares: a path to one is enough.
struct Crates {
    dir: PathBuf,
    /// What Cargo.toml of the project says.
    manifest: String,
    /// The tree that they are in, once there is one.
    top: Option<usize>,
    known: HashMap<Vec<String>, usize>,
    wanted: Vec<(Vec<String>, Span, String)>,
}

impl Crates {
    fn new(root: &Path, cwd: &Path) -> Crates {
        let project = crate::packages::root(root).unwrap_or_default();
        let dir = project.strip_prefix(cwd).unwrap_or(&project).join(CRATES);
        let cargo = project.join("interop/rust/Cargo.toml");
        seen::note(&cargo);
        let manifest = crate::watch::read_to_string(&cargo).unwrap_or_default();
        Crates { dir, manifest, top: None, known: HashMap::new(), wanted: Vec::new() }
    }

    /// The next module that a path needs, if it was not loaded yet.
    fn next(&mut self, units: &mut Vec<Unit>, errors: &mut Vec<LoadError>) -> Option<Wanted> {
        while let Some((path, span, file)) = self.wanted.last() {
            for n in 1..=path.len() {
                if self.known.contains_key(&path[..n]) {
                    continue;
                }
                let module = self.dir.join(path[..n].join("/")).join("mod.snru");
                if !seen::exists(&module) {
                    if n == 1 {
                        // In a fresh copy of the project only the modules are missing.
                        let listed = self.manifest.lines().any(|l| l.split(['=', '.', ' ']).next().is_some_and(|w| w.replace('-', "_") == path[0]));
                        let what = if listed { String::new() } else { format!(" rust {}", path[0]) };
                        let msg = format!("cannot find the crate `{}`: run `saanru install{}`", path[0], what);
                        errors.push(LoadError { file: file.clone(), line: span.line, col: span.col, msg });
                    }
                    break;
                }
                let top = *self.top.get_or_insert_with(|| {
                    units.push(Unit { package: 0, prefix: RUST_PREFIX.to_string(), path: self.dir.clone(), program: Rc::default(), parent: None, children: Vec::new() });
                    units.len() - 1
                });
                let parent = if n == 1 { top } else { self.known[&path[..n - 1]] };
                units[parent].children.push((path[n - 1].clone(), canonical(&module)));
                self.known.insert(path[..n].to_vec(), units.len());
                let prefix = format!("{}::{}", RUST_PREFIX, path[..n].join("::"));
                return Some(Wanted { path: module, prefix, parent: Some(parent), package: 0 });
            }
            self.wanted.pop();
        }
        None
    }
}

struct Unit {
    package: usize,
    prefix: String,
    path: PathBuf,
    program: Rc<Program>,
    /// The module around this one; `None` at the top of the program, a package or `std`.
    parent: Option<usize>,
    /// What each `mod name;` leads to.
    children: Vec<(String, PathBuf)>,
}

/// A file that some `mod` asks for.
struct Wanted {
    path: PathBuf,
    prefix: String,
    parent: Option<usize>,
    /// Index into `Graph::packages`: whose dependencies the file can name.
    package: usize,
}

/// One file before names are resolved. Foreign bodies depend on the resolved path and file id.
#[derive(Clone)]
pub(crate) struct ParsedFile {
    pub(crate) program: Rc<Program>,
    crate_paths: Vec<(Vec<String>, Span)>,
    body_errors: Vec<LoadError>,
}

pub(crate) fn parse_file(file: &str, src: &str, id: u32, target: &Path) -> Result<ParsedFile, Vec<LoadError>> {
    let error = |span: Span, msg| LoadError { file: file.to_string(), line: span.line, col: span.col, msg };
    let mut tokens = lexer::lex(src).map_err(|es| es.into_iter().map(|e| error(e.span, e.msg)).collect::<Vec<_>>())?;
    if id != 0 {
        tokens.iter_mut().for_each(|t| t.span.file = id);
    }
    let mut parser = Parser::new(tokens);
    let mut program = parser.parse_program().map_err(|es| es.into_iter().map(|e| error(e.span, e.msg)).collect::<Vec<_>>())?;
    let crate_paths = if program.items.iter().any(|i| matches!(i, Item::Mod { name, .. } if name == RUST_PREFIX)) {
        Vec::new()
    } else {
        crate_paths(parser.tokens(), &program)
    };
    let mut body_errors = Vec::new();
    give_bodies(&mut program, file, id, target, &mut body_errors);
    Ok(ParsedFile { program: Rc::new(program), crate_paths, body_errors })
}

/// The name of the tree with the standard library in it, which the checker knows.
const STD_PREFIX: &str = "std";
/// Modules of the library in the compiler that no other module of it uses, and the words by which a
/// file asks for them: their names, and those of their traits, which need no path. They load when a
/// file of the program or of a package has one, or every program would wait until they are read.
const ON_DEMAND: [(&str, &[&str]); 9] = [
    ("hash", &["std::hash", "sha256"]),
    ("io", &["std::io", "Reader"]),
    ("model", &["model"]),
    ("services", &["services", "Clock", "TextFiles"]),
    ("testing", &["testing"]),
    ("ui", &["ui::", "Ui<", "ui {"]),
    // `settings` uses the other two.
    ("dirs", &["dirs", "settings"]),
    ("settings", &["settings"]),
    ("settings_place", &["settings"]),
];
/// That of the tree with the crates in it.
const RUST_PREFIX: &str = "rust";

/// Locations captured before desugaring loses source-level binding information.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SiteKind { Declaration, Path, Call, Import }

pub(crate) struct NameSite {
    pub file: PathBuf,
    pub span: Span,
    pub target: String,
    pub spelling: String,
    pub kind: SiteKind,
    pub alias: bool,
    pub renameable: bool,
}

#[derive(Default)]
pub(crate) struct NameIndex {
    pub sources: HashMap<PathBuf, String>,
    pub sites: Vec<NameSite>,
}

/// Loads the program that starts in `root`. Its text comes from memory when `source` is
/// given (an editor buffer), and so does that of the module in `overlay`, whose path must
/// be canonical: a proposed edit can be checked before it is written.
pub fn load(root: &Path, source: Option<&str>, graph: &Graph, overlay: Option<(&Path, &str)>) -> Result<Program, Vec<LoadError>> {
    load_sources(root, source, graph, overlay, None, None)
}

pub(crate) fn load_sources(root: &Path, source: Option<&str>, graph: &Graph, overlay: Option<(&Path, &str)>,
    buffers: Option<&HashMap<PathBuf, String>>, mut index: Option<&mut NameIndex>) -> Result<Program, Vec<LoadError>> {
    let mut errors = Vec::new();
    let mut units: Vec<Unit> = Vec::new();
    let mut by_file: HashMap<PathBuf, usize> = HashMap::new();
    let mut tops = Tops::new(root, graph, buffers);
    let mut file_packages = std::collections::BTreeMap::new();
    let mut crates = Crates::new(root, &tops.cwd);
    let mut queue = vec![Wanted { path: root.to_path_buf(), prefix: String::new(), parent: None, package: 0 }];
    // Those of `ON_DEMAND` that nothing has loaded yet, and which of them files have asked for.
    let mut waiting: Vec<(&str, Wanted)> = Vec::new();
    let mut wanted = [false; ON_DEMAND.len()];
    let library = Path::new(BUNDLED).join(STD_PREFIX).join("mod.snru");

    loop {
        let next = queue.pop().or_else(|| crates.next(&mut units, &mut errors)).or_else(|| {
            let at = waiting.iter().position(|(name, _)| ON_DEMAND.iter().zip(wanted).any(|((n, _), asked)| n == name && asked))?;
            let (name, module) = waiting.swap_remove(at);
            units[module.parent?].children.push((name.to_string(), canonical(&module.path)));
            Some(module)
        });
        let Some(Wanted { path, prefix, parent, package }) = next else { break };
        // Observe aliases before deduplication for cached CLI summaries. Overlay revisions
        // count only modules whose bytes actually came from disk.
        crate::watch::note(&path);
        let canonical = canonical(&path);
        if by_file.contains_key(&canonical) {
            continue;
        }
        let replacement = buffers.and_then(|b| b.get(&canonical).map(String::as_str)).or_else(|| overlay.filter(|(p, _)| *p == canonical).map(|(_, text)| text));
        let is_root = units.is_empty() && parent.is_none() && prefix.is_empty();
        let read = match if is_root { source.or(replacement) } else { replacement } {
            Some(text) => Ok(text.to_string()),
            None => {
                seen::note(&path);
                read_module(&path)
            }
        };
        let file_str = path.display().to_string();
        let src = match read {
            Ok(s) => s,
            Err(e) => {
                errors.push(LoadError { file: file_str, line: 0, col: 0, msg: format!("cannot read file: {}", e) });
                if is_root {
                    break;
                }
                continue;
            }
        };
        if !path.starts_with(BUNDLED) {
            ON_DEMAND.iter().zip(&mut wanted).for_each(|((_, words), asked)| *asked |= words.iter().any(|w| src.contains(w)));
        }
        let id = if is_root { 0 } else { file_id(&file_str) };
        file_packages.insert(id, package);
        if let Some(names) = index.as_deref_mut() { names.sources.insert(path.clone(), src.clone()); }
        let ParsedFile { program, crate_paths, mut body_errors } = match crate::watch::parse(&file_str, &canonical, src, id) {
            Ok(parsed) => parsed,
            Err(es) => { errors.extend(es); continue; }
        };
        errors.append(&mut body_errors);
        if is_root {
            tops.root_names(&program);
        }
        crates.wanted.extend(crate_paths.into_iter().map(|(path, span)| (path, span, file_str.clone())));
        let at = units.len();
        let mut children = Vec::new();
        for item in &program.items {
            let Item::Mod { name, span } = item else { continue };
            match tops.find(name, &path, is_root, package) {
                Ok(Found { path: child, own: true, package }) => {
                    let module = Wanted { path: child, prefix: qualify(&prefix, name), parent: Some(at), package };
                    if let Some((name, _)) = ON_DEMAND.iter().find(|(n, _)| *n == name && path == library) {
                        waiting.push((name, module));
                        continue;
                    }
                    children.push((name.clone(), self::canonical(&module.path)));
                    queue.push(module);
                }
                Ok(Found { path: child, own: false, package }) => {
                    children.push((name.clone(), self::canonical(&child)));
                    let prefix = tops.prefix(name, is_root, package);
                    // `std` is no package: what it can name is what the program can.
                    let package = if prefix == STD_PREFIX { 0 } else { package };
                    queue.push(Wanted { path: child, prefix, parent: None, package });
                }
                Err(msg) => errors.push(LoadError { file: file_str.clone(), line: span.line, col: span.col, msg }),
            }
        }
        by_file.insert(canonical, at);
        units.push(Unit { package, prefix, path, program, parent, children });
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    let mut program = resolve(units, &by_file, graph, index.map(|i| &mut i.sites))?;
    program.file_packages = file_packages;
    Ok(program)
}

/// Code of Python that is in braces as a file of its own has it: what indents its lines
/// there goes.
fn dedented(code: &str) -> String {
    let mut lines = crate::lexer::source_lines(code).take_while(|(at, _)| *at < code.len()).map(|(_, line)| line);
    let first = lines.next().unwrap_or_default().trim_start();
    let rest: Vec<&str> = lines.collect();
    let indent = rest.iter().find(|l| !l.trim().is_empty()).map_or("", |l| &l[..l.len() - l.trim_start().len()]);
    let rest = rest.iter().map(|l| l.strip_prefix(indent).unwrap_or(l));
    std::iter::once(first).chain(rest).collect::<Vec<_>>().join("\n")
}

/// How the name ends of the function of Rust that an `extern rust async fn` starts a task with.
pub const WAITS: &str = "'";

/// Makes an `extern rust async fn` one of Saanru, which starts a task that calls the function
/// of Rust. That one waits like any other function of Rust that gives a future.
fn split_async(f: &mut FnDecl, of: Option<&Type>) -> Option<FnDecl> {
    if !f.is_async || !f.is_rust() {
        return None;
    }
    let mut own = f.clone();
    own.is_async = false;
    own.name.push_str(WAITS);
    f.foreign = None;
    let span = f.span;
    let expr = |kind| Expr { kind, span };
    let mut args = f.params.iter().map(|(n, _)| expr(ExprKind::Var(n.clone())));
    let of = of.map(|t| t.to_string()).map(|t| t.split('<').next().unwrap_or(&t).to_string());
    let of_value = f.params.first().filter(|(n, _)| n == "self").and_then(|_| args.next());
    let types: Vec<Type> = f.type_params.iter().map(|(n, _)| Type::Named(n.clone())).collect();
    let args = args.collect();
    let name = own.name.clone();
    let path = of.map_or(name.clone(), |of| format!("{of}::{name}"));
    let call = expr(match of_value.map(Box::new) {
        Some(x) if types.is_empty() => ExprKind::MethodCall(x, name, args),
        Some(x) => ExprKind::GenericMethod(x, name, types, args),
        None if types.is_empty() => ExprKind::Call(path, args),
        None => ExprKind::GenericCall(path, types, args),
    });
    let kind = if f.ret == Type::Unit { StmtKind::Expr(call) } else { StmtKind::Return(Some(call)) };
    f.body = crate::parser::async_body(&f.params, &f.ret, Block { stmts: vec![Stmt { kind, span }], span });
    f.ret = Type::App(TASK.to_string(), vec![std::mem::replace(&mut f.ret, Type::Unit)]);
    Some(own)
}

/// Gives the functions of `file` that Python or JavaScript have a body that calls them.
/// The code that is written in the file itself goes to `guests`.
fn give_bodies(program: &mut Program, file: &str, id: u32, place: &Path, errors: &mut Vec<LoadError>) {
    let mut own = Vec::new();
    for item in &mut program.items {
        match item {
            Item::Fn(f) => own.extend(split_async(f, None).map(Item::Fn)),
            Item::Impl { ty, methods, .. } => {
                let more: Vec<FnDecl> = methods.iter_mut().filter_map(|f| split_async(f, Some(ty))).collect();
                methods.extend(more);
            }
            _ => {}
        }
    }
    program.items.extend(own);
    let mut pieces: Vec<(Lang, usize, String)> = Vec::new();
    let mut functions: Vec<(String, &mut FnDecl)> = Vec::new();
    let mut has_rust = false;
    for item in &mut program.items {
        match item {
            Item::Foreign { lang, code, span } => pieces.push((*lang, span.line, if *lang == Lang::Python { dedented(code) } else { code.clone() })),
            Item::Fn(f) => functions.push((String::new(), f)),
            Item::Impl { ty, methods, .. } => {
                let of = crate::codegen_c::mangle(&ty.to_string()) + "_";
                functions.extend(methods.iter_mut().map(|f| (of.clone(), f)));
            }
            _ => {}
        }
    }
    for (of, f) in functions {
        let Some(Foreign { lang, source, borrows, types }) = f.foreign.take() else { continue };
        let span = f.span;
        let expr = |kind| Expr { kind, span };
        let args = f.params.iter().map(|(n, t)| {
            let x = expr(ExprKind::Var(n.clone()));
            match t {
                Type::Ref(_, mutable) if lang != Lang::Rust => expr(ExprKind::Borrow(Box::new(x), *mutable)),
                _ => x,
            }
        });
        let args = args.collect();
        let call = match source {
            source if lang == Lang::Rust => {
                has_rust = true;
                f.foreign = Some(Foreign { lang, source, borrows, types });
                // Its name for the linker. Another file can have one of the same name.
                f.c_symbol = Some(format!("saanru_rust_{id}_{of}{}", crate::codegen_c::mangle(&f.name)));
                ExprKind::Call(lang.op("call"), args)
            }
            Source::Path(mut path) => {
                if lang == Lang::Js {
                    let root = if path.len() > 1 && crate::parser::is_js_root(&path[0]) { path.remove(0) } else { "js".to_string() };
                    path[0] = format!("{}:{}", root, path[0]);
                }
                object_call(lang, path, lang == Lang::Js, args, span)
            }
            Source::Code { text, at } => {
                let names: Vec<&str> = f.params.iter().map(|(n, _)| n.as_str()).collect();
                for n in names.iter().filter(|n| crate::raw::is_reserved(lang, n) && !matches!(**n, "exports" | "require" | "saanru")) {
                    let msg = format!("`{n}` means something else in {}; give the parameter another name", lang.name());
                    errors.push(LoadError { file: file.to_string(), line: span.line, col: span.col, msg });
                }
                let word = if f.is_async { "async " } else { "" };
                // It may be a word that means something else there.
                let name = if of.is_empty() && !crate::raw::is_reserved(lang, &f.name) { f.name.clone() } else { format!("{of}{}_", f.name) };
                pieces.push((lang, at.line, match lang {
                    Lang::Js => format!("exports.{name} = {word}function {name}({}) {{{text}}};", names.join(", ")),
                    _ => format!("{word}def {name}({}):{}", names.join(", "), if text.trim().is_empty() { " pass" } else { &text }),
                }));
                let own = [file, &name].map(|s| expr(ExprKind::Str(s.to_string()))).into();
                ExprKind::CallValue(Box::new(expr(ExprKind::Call(lang.op("own"), own))), args)
            }
        };
        let mut result = expr(call);
        if f.is_async {
            result = expr(ExprKind::MethodCall(Box::new(result), "await".to_string(), Vec::new()));
        }
        let kind = if f.ret == Type::Unit { StmtKind::Expr(result) } else { StmtKind::Return(Some(result)) };
        let body = Block { stmts: vec![Stmt { kind, span }], span };
        f.body = if f.is_async { crate::parser::async_body(&f.params, &f.ret, body) } else { body };
        if f.is_async {
            f.ret = Type::App(TASK.to_string(), vec![std::mem::replace(&mut f.ret, Type::Unit)]);
        }
    }
    // Each at its own line, so that the messages of that language are right.
    let mut guests: Vec<Guest> = Vec::new();
    let dir = place.parent().map(|p| p.display().to_string()).unwrap_or_default();
    pieces.sort_by_key(|(_, line, _)| *line);
    for (lang, line, code) in pieces {
        let i = guests.iter().position(|g| g.lang == lang).unwrap_or_else(|| {
            guests.push(Guest { lang, file: file.to_string(), id, dir: dir.clone(), source: String::new() });
            guests.len() - 1
        });
        let source = &mut guests[i].source;
        let next = crate::lexer::source_lines(source).count();
        source.push_str(&"\n".repeat(line.saturating_sub(next)));
        source.push_str(&code);
        source.push('\n');
    }
    program.foreign |= has_rust || !guests.is_empty();
    program.guests = guests;
}

/// The object that `way` leads to: `["numpy", "linalg"]`, or `["npm:lodash", "map"]`.
fn object_at(lang: Lang, way: &[String], span: Span) -> Expr {
    // Only running it tells the modules of a Python path from what is in them.
    let modules = if lang == Lang::Python { way.len() } else { 1 };
    let name = Expr { kind: ExprKind::Str(way[..modules].join(".")), span };
    let module = Expr { kind: ExprKind::Call(lang.op("module"), vec![name]), span };
    way[modules..].iter().fold(module, |x, name| Expr { kind: ExprKind::Field(Box::new(x), name.clone()), span })
}

/// A call of what `way` leads to, as a `method` of what comes before that if there is
/// something.
fn object_call(lang: Lang, mut way: Vec<String>, method: bool, args: Vec<Expr>, span: Span) -> ExprKind {
    match way.pop() {
        Some(name) if method && !way.is_empty() => ExprKind::MethodCall(Box::new(object_at(lang, &way, span)), name, args),
        last => {
            way.extend(last);
            ExprKind::CallValue(Box::new(object_at(lang, &way, span)), args)
        }
    }
}

fn canonical(path: &Path) -> PathBuf {
    crate::watch::canonical(path)
}

/// Where a `mod` leads.
struct Found {
    path: PathBuf,
    /// Whether the module is part of the tree that asked for it.
    own: bool,
    package: usize,
}

/// Finds modules, and names the trees they are the top of.
struct Tops<'a> {
    root: &'a Path,
    graph: &'a Graph,
    buffers: Option<&'a HashMap<PathBuf, String>>,
    cwd: PathBuf,
    /// The one `std` of the program, once it was looked for.
    std: Option<PathBuf>,
    /// The prefix of each package that was named so far.
    prefixes: HashMap<usize, String>,
    /// Names that a package cannot have as a prefix: those of the program itself.
    taken: HashSet<String>,
}

impl<'a> Tops<'a> {
    fn new(root: &'a Path, graph: &'a Graph, buffers: Option<&'a HashMap<PathBuf, String>>) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let taken = [STD_PREFIX, "self"].map(String::from).into();
        Tops { root, graph, buffers, cwd, std: None, prefixes: HashMap::new(), taken }
    }

    fn root_names(&mut self, program: &Program) {
        self.taken.extend(program.items.iter().filter_map(|item| match item {
            Item::Fn(FnDecl { name, .. }) | Item::Const(ConstDecl { name, .. }) | Item::Mod { name, .. } => Some(name.clone()),
            Item::Struct(StructDecl { name, .. }) | Item::Enum(EnumDecl { name, .. }) | Item::Trait(TraitDecl { name, .. }) => Some(name.clone()),
            Item::Impl { .. } | Item::Use { .. } | Item::Foreign { .. } => None,
        }));
    }

    /// Looks for `mod name;` of `file`: next to it, in the working directory, in the
    /// dependencies of its package, in `SAANRU_PATH`, in the compiler. A package skips the
    /// working directory, where the program that uses it is.
    fn find(&mut self, name: &str, file: &Path, is_root: bool, package: usize) -> Result<Found, String> {
        let dir = file.parent().unwrap_or(Path::new("."));
        // What shows the elements of `std::ui` is another file for a page, and what sends requests.
        let name = match name {
            "window" if crate::web::is_on() && file.ends_with("std/ui/mod.snru") => "web",
            "link" if crate::web::is_on() && file.ends_with("std/mod.snru") => "link_page",
            "settings_place" if file.ends_with("std/mod.snru") => if crate::web::is_on() { "settings_page" } else { "settings_disk" },
            _ => name,
        };
        let own = |path| Ok(Found { path, own: true, package });
        if dir.starts_with(BUNDLED) {
            let folder = dir.join(name).join("mod.snru");
            return own(if read_module(&folder).is_ok() { folder } else { dir.join(format!("{}.{SOURCE_EXTENSION}", name)) });
        }
        let near = [dir.join(format!("{}.{SOURCE_EXTENSION}", name)), dir.join(name).join("mod.snru")].into_iter()
            .find(|p| seen::exists(p) || self.buffers.is_some_and(|b| b.contains_key(&canonical(p))));
        if name == STD_PREFIX {
            let std = self.std();
            return match near {
                Some(near) if !is_root && canonical(&near) != canonical(&std) => own(near),
                _ => Ok(Found { path: std, own: false, package: 0 }),
            };
        }
        if let Some(path) = near {
            return own(path);
        }
        if let Some(path) = (package == 0).then(|| in_dir(&self.cwd, name)).flatten() {
            return own(path);
        }
        let dep = self.graph.packages[package].deps.iter().find(|(n, _)| n == name).map(|(_, p)| *p);
        if let Some(path) = dep.and_then(|p| library(&self.graph.packages[p].dir, name)) {
            return Ok(Found { path, own: false, package: dep.unwrap_or(0) });
        }
        if let Some(path) = in_saanru_path(name) {
            return own(path);
        }
        Err(match dep {
            Some(p) => format!(
                "cannot find module `{}`: saanru.toml says it is in `{}`, where there is no `src/lib.snru`",
                name,
                self.graph.packages[p].dir.display()
            ),
            None => format!(
                "cannot find module `{}`: expected `{}` or `{}` (or a dependency named `{}`{})",
                name,
                dir.join(format!("{}.{SOURCE_EXTENSION}", name)).display(),
                dir.join(name).join("mod.snru").display(),
                name,
                if package == 0 { String::new() } else { format!(" in `{}`", self.graph.packages[package].dir.join(crate::manifest::MANIFEST_FILE).display()) }
            ),
        })
    }

    /// The `std` that the first file of the program gets; everything else gets the same.
    fn std(&mut self) -> PathBuf {
        if self.std.is_none() {
            let dir = self.root.parent().unwrap_or(Path::new("."));
            let dep = || self.graph.packages[0].deps.iter().find(|(n, _)| n == STD_PREFIX);
            let found = in_dir(dir, STD_PREFIX)
                .or_else(|| in_dir(&self.cwd, STD_PREFIX))
                .or_else(|| dep().and_then(|(_, p)| library(&self.graph.packages[*p].dir, STD_PREFIX)))
                .or_else(|| in_saanru_path(STD_PREFIX));
            self.std = Some(found.unwrap_or_else(|| Path::new(BUNDLED).join(STD_PREFIX).join("mod.snru")));
        }
        self.std.clone().unwrap_or_default()
    }

    /// What the names of a package begin with: the name that the program has for it, or
    /// else its own, unless the program uses that for something else.
    fn prefix(&mut self, name: &str, is_root: bool, package: usize) -> String {
        if name == STD_PREFIX {
            return STD_PREFIX.to_string();
        }
        if let Some(prefix) = self.prefixes.get(&package) {
            return prefix.clone();
        }
        let prefix = if is_root {
            name.to_string()
        } else {
            let own = self.graph.packages[package].name.as_str();
            let own = if crate::registry::is_module_name(own) { own } else { name };
            let others = (2..).map(|n| format!("{}_{}", own, n));
            std::iter::once(own.to_string()).chain(others).find(|n| !self.taken.contains(n)).unwrap_or_default()
        };
        self.taken.insert(prefix.clone());
        self.prefixes.insert(package, prefix.clone());
        prefix
    }
}

/// `name.snru` or `name/mod.snru` in `dir`.
fn in_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    [dir.join(format!("{}.{SOURCE_EXTENSION}", name)), dir.join(name).join("mod.snru")].into_iter().find(|p| seen::exists(p))
}

/// The file that `mod name;` loads of the package in `dir`.
pub(crate) fn library(dir: &Path, name: &str) -> Option<PathBuf> {
    [dir.join("src").join("lib.snru"), dir.join("src").join("main.snru"), dir.join("mod.snru"), dir.join(format!("{}.{SOURCE_EXTENSION}", name))]
        .into_iter()
        .find(|p| seen::exists(p))
}

/// `SAANRU_PATH` is a colon-separated list of module roots.
fn in_saanru_path(name: &str) -> Option<PathBuf> {
    std::env::var("SAANRU_PATH").ok().and_then(|v| v.split(':').find_map(|d| in_dir(Path::new(d), name)))
}

#[derive(Clone, PartialEq)]
struct ModuleInfo {
    /// Fully qualified declarations that another package may name. Only set on package roots.
    exports: Option<std::collections::BTreeSet<String>>,
    prefix: String,
    file: String,
    parent: Option<usize>,
    children: HashMap<String, usize>,
    items: HashMap<String, String>,
    /// Apart from `items`: what is looked up here is a trait and nothing else.
    traits: HashMap<String, String>,
    imports: HashMap<String, String>,
    /// The modules that `use` names.
    modules: HashMap<String, usize>,
    /// What `use` names of other languages: the way there from a module.
    foreign: HashMap<String, (Lang, Vec<String>)>,
}

/// The modules of a program, and what a path in one of them leads to.
#[derive(Clone, PartialEq)]
pub(crate) struct Modules {
    all: Vec<ModuleInfo>,
    std: Option<usize>,
    /// The tree with the crates.
    rust: Option<usize>,
    /// Whether the program itself has a `mod std;`, not only a package that it uses.
    declares_std: bool,
}

impl Modules {
    /// The synthetic root of generated Rust modules has no source file of its own.
    pub(crate) fn files(&self) -> impl Iterator<Item = &str> {
        self.all.iter().enumerate().filter(move |(i, m)| Some(*i) != self.rust || !Path::new(&m.file).ends_with(CRATES)).map(|(_, m)| m.file.as_str())
    }

    /// The module at the top of the tree that `at` is in.
    fn top(&self, mut at: usize) -> usize {
        while let Some(parent) = self.all[at].parent {
            at = parent;
        }
        at
    }

    /// `std`, if a module of the tree with `top` can name it without a `mod std;` around it.
    fn std_for(&self, top: usize) -> Option<usize> {
        self.std.filter(|_| top != 0 || self.declares_std)
    }

    /// A package with an export list cannot re-export a dependency through its internal
    /// `mod` edges. Its own modules retain their ordinary access to dependencies.
    fn can_descend(&self, from: usize, module: usize, child: usize) -> bool {
        let top = self.top(module);
        self.all[top].exports.is_none() || self.top(from) == top || self.top(child) == top
    }

    /// Where `segs` leads from `module` when named by `from`.
    fn below(&self, from: usize, module: usize, segs: &[String]) -> Option<usize> {
        segs.iter().try_fold(module, |m, s| {
            let child = *self.all[m].children.get(s)?;
            self.can_descend(from, m, child).then_some(child)
        })
    }

    /// Tries `look` with a module and the path from there: first in `from`, then in the
    /// modules that it names with `use`, in those around it, and in `std`.
    fn outwards<T>(&self, from: usize, segs: &[String], look: impl Fn(usize, &[String]) -> Option<T>) -> Option<T> {
        if let Some((m, rest)) = segs.split_first().and_then(|(first, rest)| Some((*self.all[from].modules.get(first)?, rest))) {
            if let Some(found) = look(from, segs).or_else(|| look(m, rest)) {
                return Some(found);
            }
        }
        let mut at = from;
        loop {
            if let Some(found) = look(at, segs) {
                return Some(found);
            }
            match self.all[at].parent {
                Some(parent) => at = parent,
                None => break,
            }
        }
        match segs {
            [first, rest @ ..] if first == STD_PREFIX => self.std_for(at).and_then(|std| look(std, rest)),
            [first, rest @ ..] if first == RUST_PREFIX => self.rust.and_then(|rust| look(rust, rest)),
            // The program's own `min` is `self::min`.
            [first, name] if first == "self" && at == 0 => look(at, std::slice::from_ref(name)).filter(|_| self.all[0].items.get(name).is_some_and(|q| q.starts_with("self::"))),
            _ => None,
        }
    }

    fn module(&self, from: usize, segs: &[String]) -> Option<usize> {
        self.outwards(from, segs, |m, segs| self.below(from, m, segs))
    }

    /// Where a path like `python::math::pi` leads that is no module of the program: the
    /// language, and the way from there.
    fn foreign(&self, from: usize, path: &[String]) -> Option<(Lang, Vec<String>)> {
        let (root, rest) = path.split_first()?;
        let lang = match root.as_str() {
            "python" => Lang::Python,
            "npm" | "node" | "js" => Lang::Js,
            _ => return None,
        };
        if rest.is_empty() || self.module(from, std::slice::from_ref(root)).is_some() {
            return None;
        }
        let mut rest = rest.to_vec();
        if lang == Lang::Js {
            rest[0] = format!("{}:{}", root, rest[0]);
        }
        Some((lang, rest))
    }

    fn allows(&self, from: usize, owner: usize, name: &str) -> bool {
        let top = self.top(owner);
        self.all[top].exports.as_ref().is_none_or(|names| self.top(from) == top || names.contains(name))
    }

    /// The full name of what `segs` means in the module `from`.
    fn item(&self, from: usize, segs: &[String], names: fn(&ModuleInfo) -> &HashMap<String, String>) -> Option<String> {
        let (last, path) = segs.split_last()?;
        let here = |m: usize, segs: &[String]| {
            let (last, path) = segs.split_last()?;
            let owner = self.below(from, m, path)?;
            names(&self.all[owner]).get(last).filter(|q| self.allows(from, owner, q)).cloned()
        };
        if let Some(found) = self.outwards(from, segs, here) {
            return Some(found);
        }
        // `Enum::Variant`: resolve the parent item, then append the rest.
        let parent = self.item(from, path, names)?;
        Some(format!("{}::{}", parent, last))
    }

    /// The modules that `from` has a path to, with that path from the top of its tree.
    fn visible(&self, from: usize) -> HashMap<usize, String> {
        let top = self.top(from);
        let mut found = HashMap::new();
        let mut queue = VecDeque::from([(top, String::new())]);
        queue.extend(self.std_for(top).map(|std| (std, STD_PREFIX.to_string())));
        queue.extend(self.rust.map(|rust| (rust, RUST_PREFIX.to_string())));
        while let Some((m, path)) = queue.pop_front() {
            if found.contains_key(&m) {
                continue;
            }
            let mut children: Vec<(&String, &usize)> = self.all[m].children.iter().filter(|(_, child)| self.can_descend(from, m, **child)).collect();
            children.sort();
            queue.extend(children.into_iter().map(|(name, child)| (*child, qualify(&path, name))));
            found.insert(m, path);
        }
        found
    }
}

fn resolve(units: Vec<Unit>, by_file: &HashMap<PathBuf, usize>, graph: &Graph, mut sites: Option<&mut Vec<NameSite>>) -> Result<Program, Vec<LoadError>> {
    let mut errors = Vec::new();
    let mut all: Vec<ModuleInfo> = Vec::new();

    if crate::watch::recording_summary() {
        crate::check_cache::mark_leaves(units.iter().map(|u| (u.path.as_path(), &*u.program)));
    }
    for unit in &units {
        let mut items = HashMap::new();
        let mut traits = HashMap::new();
        for item in &unit.program.items {
            match item {
                Item::Fn(f) => {
                    let mut q = qualify(&unit.prefix, &f.name);
                    // The program's own `min` is another function than the builtin,
                    // which `std` and other modules go on using.
                    if unit.prefix.is_empty() && !f.is_extern && crate::check::is_builtin(&f.name) {
                        q = qualify("self", &f.name);
                    }
                    items.insert(f.name.clone(), q);
                }
                Item::Struct(StructDecl { name, .. }) | Item::Enum(EnumDecl { name, .. }) | Item::Const(ConstDecl { name, .. }) => {
                    items.insert(name.clone(), qualify(&unit.prefix, name));
                }
                Item::Trait(t) => {
                    traits.insert(t.name.clone(), qualify(&unit.prefix, &t.name));
                }
                Item::Impl { .. } | Item::Mod { .. } | Item::Use { .. } | Item::Foreign { .. } => {}
            }
        }
        let package = &graph.packages[unit.package];
        let exports = package.exports.as_ref().filter(|_| unit.parent.is_none() && (unit.package != 0 ||
            unit.prefix.is_empty() && library(&package.dir, &package.name).is_some_and(|p| canonical(&p) == canonical(&unit.path))))
            .map(|names| names.iter().map(|n| qualify(&unit.prefix, n)).collect());
        all.push(ModuleInfo {
            exports,
            prefix: unit.prefix.clone(),
            file: unit.path.display().to_string(),
            parent: unit.parent,
            children: unit.children.iter().filter_map(|(name, file)| Some((name.clone(), *by_file.get(file)?))).collect(),
            items,
            traits,
            imports: HashMap::new(),
            modules: HashMap::new(),
            foreign: HashMap::new(),
        });
    }
    let std = units.iter().position(|u| u.prefix == STD_PREFIX);
    let rust = units.iter().position(|u| u.prefix == RUST_PREFIX && u.parent.is_none());
    let mut modules = Modules { all, std, rust, declares_std: false };
    modules.declares_std = (0..units.len()).any(|m| modules.top(m) == 0 && std.is_some_and(|std| modules.all[m].children.values().any(|c| *c == std)));

    for (top, info) in modules.all.iter().enumerate() {
        let Some(exports) = &info.exports else { continue };
        let mut known = HashSet::new();
        for (at, m) in modules.all.iter().enumerate() {
            if modules.top(at) == top {
                known.extend(m.items.keys().chain(m.traits.keys()).map(|n| qualify(&m.prefix, n)));
            }
        }
        for name in exports.iter().filter(|n| !known.contains(*n)) {
            let package = &graph.packages[units[top].package];
            errors.push(LoadError { file: package.dir.join(crate::manifest::MANIFEST_FILE).display().to_string(), line: 0, col: 0,
                msg: format!("unknown package export `{name}`; list a function, constant, type or trait declared in the library") });
        }
    }

    // Resolve `use` paths.
    for (at, unit) in units.iter().enumerate() {
        for item in &unit.program.items {
            let Item::Use { path, alias, span, .. } = item else { continue };
            let name = alias.as_ref().or(path.last()).cloned().unwrap_or_default();
            if let Some(way) = modules.foreign(at, path) {
                modules.all[at].foreign.insert(name, way);
                continue;
            }
            let found = modules.item(at, path, |m| &m.items).or_else(|| modules.item(at, path, |m| &m.traits));
            match found {
                Some(target) => {
                    if let Some(sites) = sites.as_deref_mut() {
                        sites.push(NameSite { file: unit.path.clone(), span: *span, target: target.clone(),
                            spelling: path.last().cloned().unwrap_or_default(), kind: SiteKind::Import, alias: false, renameable: false });
                    }
                    modules.all[at].imports.insert(name, target);
                }
                None => {
                    if let Some(m) = modules.module(at, path) {
                        modules.all[at].modules.insert(name, m);
                        continue;
                    }
                    let shown = path.join("::");
                    let hint = crate::suggest::elsewhere("use", &shown).map_or_else(|| no_path(&units, &modules, at, &shown), |h| format!("; {}", h));
                    let hint = if matches!(shown.as_str(), "python" | "js" | "node" | "npm") {
                        format!("; name what you want from it, as in `use {}::NAME;`", shown)
                    } else if hint.is_empty() && !matches!(path[0].as_str(), "std" | "self" | "super" | "crate") && modules.module(at, &path[..1]).is_none() {
                        format!("; write `mod {};` for a file of the program, `use python::{};` for Python, `use npm::{};` for JavaScript, or `use rust::{};` for Rust", path[0], shown, shown, shown)
                    } else {
                        hint
                    };
                    let file = modules.all[at].file.clone();
                    errors.push(LoadError { file, line: span.line, col: span.col, msg: format!("unresolved import `{}`{}", shown, hint) })
                }
            }
        }
    }

    if !errors.is_empty() {
        return Err(errors);
    }

    if std::env::var("SAANRU_DEBUG").is_ok() {
        for u in &units {
            eprintln!("[loader] unit prefix={:?} file={}", u.prefix, u.path.display());
        }
        for i in &modules.all {
            eprintln!("[loader] module {:?} items={:?} imports={:?}", i.prefix, i.items, i.imports);
        }
    }
    // Twice, since a default can be a type that has defaults itself.
    let mut defaults = Defaults::new();
    for _ in 0..2 {
        let mut known = Defaults::new();
        for (at, unit) in units.iter().enumerate() {
            let mut r = Rewriter::new(at, &modules, &defaults, &units);
            for item in &unit.program.items {
                let (name, params, types) = match item {
                    Item::Struct(s) => (&s.name, s.type_params.len(), &s.defaults),
                    Item::Enum(e) => (&e.name, e.type_params.len(), &e.defaults),
                    _ => continue,
                };
                if !types.is_empty() {
                    let mut types = types.clone();
                    types.iter_mut().for_each(|t| r.rewrite_type(t));
                    known.insert(modules.all[at].items[name].clone(), (params, types));
                }
            }
        }
        defaults = known;
    }
    let reuse = sites.is_none() && crate::watch::resolve_with(&modules, &defaults);
    let mut out = Program::default();
    for (at, unit) in units.iter().enumerate() {
        let info = &modules.all[at];
        let saved = if reuse { crate::watch::qualified(&info.file, &unit.program) } else { None };
        let mut program = match saved {
            Some(program) => program,
            None => {
                let mut r = Rewriter::new(at, &modules, &defaults, &units);
                r.sites = sites.as_deref_mut();
                let mut program = (*unit.program).clone();
                r.rewrite_program(&mut program);
                program.foreign |= r.foreign;
                if reuse && r.errors.is_empty() && !r.suppressed {
                    crate::watch::remember_qualified(&info.file, &unit.program, &program);
                }
                for (span, msg) in r.errors {
                    errors.push(LoadError { file: info.file.clone(), line: span.line, col: span.col, msg });
                }
                program
            }
        };
        out.foreign |= program.foreign && !unit.path.starts_with(BUNDLED);
        out.ui |= program.ui;
        out.guests.append(&mut program.guests);
        for mut item in program.items {
            if let Some(sites) = sites.as_deref_mut() {
                let declaration = match &item {
                    Item::Fn(f) => Some((&f.name, f.span, !f.is_extern && !f.is_async && f.foreign.is_none() && f.name != "main")),
                    Item::Const(c) => Some((&c.name, c.span, true)),
                    _ => None,
                };
                if let Some((name, span, eligible)) = declaration {
                    sites.push(NameSite { file: unit.path.clone(), span, target: info.items[name].clone(),
                        spelling: name.clone(), kind: SiteKind::Declaration, alias: false,
                        renameable: eligible && unit.package == 0 && modules.top(at) == 0 });
                }
            }
            let (name, names) = match &mut item {
                Item::Mod { .. } | Item::Use { .. } | Item::Foreign { .. } => continue,
                Item::Impl { .. } => {
                    out.items.push(item);
                    continue;
                }
                Item::Fn(FnDecl { name, .. }) | Item::Const(ConstDecl { name, .. }) => (name, &info.items),
                Item::Struct(StructDecl { name, .. }) | Item::Enum(EnumDecl { name, .. }) => (name, &info.items),
                Item::Trait(TraitDecl { name, .. }) => (name, &info.traits),
            };
            if let Some(full) = names.get(name) {
                name.clone_from(full);
            }
            out.items.push(item);
        }
    }

    if errors.is_empty() {
        Ok(out)
    } else {
        Err(errors)
    }
}

fn qualify(prefix: &str, name: &str) -> String {
    if prefix.is_empty() {
        name.to_string()
    } else {
        format!("{}::{}", prefix, name)
    }
}

/// The end of the message for a path that leads nowhere.
fn no_path(units: &[Unit], modules: &Modules, at: usize, path: &str) -> String {
    use crate::suggest::{did_you_mean, elsewhere, signature};
    if let Some(hint) = elsewhere("fn", path) {
        return format!("; {}", hint);
    }
    // Only types get here: everything else is there when the program runs.
    let way: Vec<String> = path.split("::").map(str::to_string).collect();
    if let Some((lang, _)) = modules.foreign(at, &way) {
        return format!("; every object of {} has the type `{}`", lang.name(), Type::Foreign(lang));
    }
    let visible = modules.visible(at);
    let mut known: Vec<(String, String)> = Vec::new();
    for (m, unit) in units.iter().enumerate() {
        let Some(prefix) = visible.get(&m) else { continue };
        for item in &unit.program.items {
            let declared = match item {
                Item::Fn(f) => &f.name, Item::Const(c) => &c.name, Item::Enum(e) => &e.name, Item::Struct(s) => &s.name, _ => continue,
            };
            if !modules.allows(at, m, &qualify(&unit.prefix, declared)) { continue; }
            known.push(match item {
                Item::Fn(f) => {
                    let generic: Vec<String> = f.type_params.iter().map(|(n, _)| n.clone()).collect();
                    (qualify(prefix, &f.name), signature(&qualify(prefix, &f.name), &generic, &f.params, &f.ret))
                }
                Item::Struct(StructDecl { name, .. }) | Item::Enum(EnumDecl { name, .. }) | Item::Const(ConstDecl { name, .. }) => {
                    (qualify(prefix, name), qualify(prefix, name))
                }
                _ => continue,
            });
        }
    }
    let top = modules.top(at);
    let has_std = modules.std_for(top).is_some();
    let first_file = if top == 0 { "the file with `main`".to_string() } else { format!("`{}`", modules.all[top].file) };
    let (of, own) = path.rsplit_once("::").unwrap_or(("", path));
    // `Vec::new` without an import of `Vec`.
    let std_type = ["vec::Vec", "map::Map", "set::Set", "result::Maybe", "result::Result", "io::Reader", "task::Channel", "task::Shared"].into_iter().find(|t| t.ends_with(&format!("::{}", of)));
    let import = known.iter().map(|(n, _)| n.as_str()).find(|n| n.ends_with(&format!("::{}", of)));
    match (import, std_type) {
        (Some(full), _) => return format!("; add `use {};`", full),
        (None, Some(t)) => return format!("; add `use std::{};`, and `mod std;` to {}", t, first_file),
        _ => {}
    }
    if path.starts_with("std::") && !has_std {
        return format!("; add `mod std;` to {}", first_file);
    }
    let siblings: Vec<(String, String)> = known
        .iter()
        .filter_map(|(n, s)| n.rsplit_once("::").filter(|(m, _)| *m == of).map(|(_, n)| (n.to_string(), s.clone())))
        .collect();
    let near = if siblings.is_empty() { did_you_mean(path, &known) } else { did_you_mean(own, &siblings) };
    if near.is_empty() && siblings.is_empty() && path.starts_with("std::") {
        return "; input, files, time and threads need no path: `read_line()`, `file_read(path)`, `monotonic_ms()`, `spawn(f)`".to_string();
    }
    near
}

/// Of each generic type with defaults, by its full name: how many type parameters it has,
/// and the types for the last of them.
pub(crate) type Defaults = HashMap<String, (usize, Vec<Type>)>;

struct Rewriter<'a, 's> {
    sites: Option<&'s mut Vec<NameSite>>,
    /// The module that is rewritten, as an index into `modules`.
    at: usize,
    modules: &'a Modules,
    defaults: &'a Defaults,
    units: &'a [Unit],
    locals: Vec<HashSet<String>>,
    errors: Vec<(Span, String)>,
    /// Even a suppressed diagnostic may have consulted signatures for suggestions.
    suppressed: bool,
    /// The item or statement that is being rewritten. Types have no place of their own.
    place: Span,
    /// Whether anything of another language came up.
    foreign: bool,
    /// Inside of a `ui { }`, where elements have names as well.
    in_ui: bool,
}

impl<'a> Rewriter<'a, '_> {
    fn new(at: usize, modules: &'a Modules, defaults: &'a Defaults, units: &'a [Unit]) -> Self {
        Rewriter { sites: None, at, modules, defaults, units, locals: Vec::new(), errors: Vec::new(), suppressed: false, place: Span::default(), foreign: false, in_ui: false }
    }

    /// Writes a name or path that leads into another language as what it means there:
    /// `np::mean(x)` calls the method `mean` of the module.
    fn enter_foreign(&mut self, e: &mut Expr) {
        let (ExprKind::Var(n) | ExprKind::Call(n, _)) = &e.kind else { return };
        let (first, rest) = n.split_once("::").map_or((n.as_str(), None), |(a, b)| (a, Some(b)));
        let info = &self.modules.all[self.at];
        if rest.is_none() && self.is_local(first) {
            return;
        }
        if info.items.contains_key(first) {
            // Nothing can be inside of a function or a constant.
            let inside = |item: &Item| matches!(item, Item::Fn(FnDecl { name, .. }) | Item::Const(ConstDecl { name, .. }) if name == first);
            if rest.is_none() || !self.units[self.at].program.items.iter().any(inside) {
                return;
            }
        }
        let way = match info.foreign.get(first) {
            Some((lang, way)) => Some((*lang, way.iter().cloned().chain(rest.iter().flat_map(|r| r.split("::")).map(str::to_string)).collect())),
            None => self.modules.foreign(self.at, &n.split("::").map(str::to_string).collect::<Vec<_>>()),
        };
        let Some((lang, way)) = way else { return };
        // A method of JavaScript has to know what it belongs to.
        let method = rest.is_some() || lang == Lang::Js;
        self.foreign = true;
        e.kind = match std::mem::replace(&mut e.kind, ExprKind::Bool(false)) {
            ExprKind::Call(_, args) => object_call(lang, way, method, args, e.span),
            _ => object_at(lang, &way, e.span).kind,
        };
    }

    fn is_local(&self, name: &str) -> bool {
        self.locals.iter().any(|s| s.contains(name))
    }

    fn declare(&mut self, name: &str) {
        if let Some(s) = self.locals.last_mut() {
            s.insert(name.to_string());
        }
    }

    fn push(&mut self) {
        self.locals.push(HashSet::new());
    }

    fn pop(&mut self) {
        self.locals.pop();
    }

    /// Resolves a name that appears in value or type position.
    fn name(&mut self, segs: &[String], span: Span, type_position: bool) -> String {
        let [n] = segs else { return self.path(segs, span, |m| &m.items) };
        if !type_position && self.is_local(n) {
            return n.clone();
        }
        let all = &self.modules.all;
        let info = &all[self.at];
        if let Some(q) = info.items.get(n).or_else(|| info.imports.get(n)) {
            return q.clone();
        }
        if crate::check::is_builtin(n) || crate::mono::is_builtin_generic(n) {
            return n.clone();
        }
        let mut top = self.at;
        while let Some(parent) = all[top].parent {
            top = parent;
            if let Some(q) = all[top].items.get(n) {
                return q.clone();
            }
        }
        if self.in_ui && crate::ui::is_known(n) {
            return format!("std::ui::{}", n);
        }
        // Left as it is, the name would mean what the program has under it.
        if top != 0 && all[0].items.contains_key(n) {
            self.errors.push((span, format!("unresolved name `{}`: neither this package nor the language has it", n)));
        }
        n.clone()
    }

    /// Resolves a path of several names, of which the first may be imported: `use m::E;`
    /// then `E::V`.
    fn path(&mut self, segs: &[String], span: Span, names: fn(&ModuleInfo) -> &HashMap<String, String>) -> String {
        if let Some(q) = self.modules.item(self.at, segs, names) {
            return q;
        }
        if let Some(target) = self.modules.all[self.at].imports.get(&segs[0]) {
            return format!("{}::{}", target, segs[1..].join("::"));
        }
        let path = segs.join("::");
        self.errors.push((span, format!("unresolved path `{}`{}", path, no_path(self.units, self.modules, self.at, &path))));
        path
    }

    /// Resolves the name of a trait. A plain one also means a trait of another module, if
    /// only one has it: first in the program or package that this is in, then in what that
    /// can name.
    fn trait_name(&mut self, name: &str, span: Span) -> String {
        let segs: Vec<String> = name.split("::").map(str::to_string).collect();
        if segs.len() > 1 {
            return self.path(&segs, span, |m| &m.traits);
        }
        let (at, modules) = (self.at, self.modules);
        let info = &modules.all[at];
        if let Some(q) = info.traits.get(name).or_else(|| info.imports.get(name)) {
            return q.clone();
        }
        let top = modules.top(at);
        let (own, others): (Vec<usize>, Vec<usize>) = (0..modules.all.len()).partition(|m| modules.top(*m) == top);
        let named = |among: &[usize]| among.iter().filter_map(|m| modules.all[*m].traits.get(name).filter(|q| modules.allows(at, *m, q))).cloned().collect::<Vec<_>>();
        let mut found = named(&own);
        if found.is_empty() {
            let visible = modules.visible(at);
            // `std` comes last: it gets new traits, which must not stand in the way of others.
            let (std, packages): (Vec<usize>, Vec<usize>) =
                others.into_iter().filter(|m| visible.contains_key(m)).partition(|m| Some(modules.top(*m)) == modules.std);
            found = named(&packages);
            if found.is_empty() {
                found = named(&std);
            }
        }
        if found.len() > 1 {
            let list = found.iter().map(|q| format!("`{}`", q)).collect::<Vec<_>>().join(" and ");
            self.errors.push((span, format!("unresolved trait `{}`: there are {}; write the module too", name, list)));
        }
        found.into_iter().next().unwrap_or_else(|| name.to_string())
    }

    fn rewrite_program(&mut self, program: &mut Program) {
        for item in &mut program.items {
            match item {
                Item::Fn(FnDecl { span, .. }) | Item::Const(ConstDecl { span, .. }) | Item::Struct(StructDecl { span, .. }) | Item::Enum(EnumDecl { span, .. })
                | Item::Trait(TraitDecl { span, .. }) | Item::Impl { span, .. } => self.place = *span,
                Item::Mod { .. } | Item::Use { .. } | Item::Foreign { .. } => {}
            }
            match item {
                Item::Fn(f) => {
                    for bound in f.type_params.iter_mut().flat_map(|(_, bounds)| bounds) {
                        *bound = self.trait_name(bound, f.span);
                    }
                    self.locals.clear();
                    self.push();
                    for (p, _) in &mut f.params {
                        self.declare(p);
                    }
                    for t in f.params.iter_mut().map(|(_, t)| t) {
                        self.rewrite_type(t);
                    }
                    self.rewrite_result(f);
                    self.rewrite_contracts(&mut f.requires, &mut f.ensures, &mut f.decreases);
                    self.rewrite_block(&mut f.body);
                    self.pop();
                }
                Item::Struct(s) => {
                    for t in s.fields.iter_mut().map(|(_, t)| t).chain(&mut s.defaults) {
                        self.rewrite_type(t);
                    }
                }
                Item::Enum(en) => {
                    for t in &mut en.defaults {
                        self.rewrite_type(t);
                    }
                    for (_, payload) in &mut en.variants {
                        for t in payload {
                            self.rewrite_type(t);
                        }
                    }
                }
                Item::Trait(tr) => {
                    for m in &mut tr.methods {
                        for t in m.params.iter_mut().map(|(_, t)| t) {
                            self.rewrite_type(t);
                        }
                        self.rewrite_type(&mut m.ret);
                        if let Some(body) = &mut m.default {
                            self.locals.clear();
                            self.push();
                            m.params.iter().for_each(|(p, _)| self.declare(p));
                            self.rewrite_block(body);
                            self.pop();
                        }
                    }
                }
                Item::Const(c) => {
                    self.locals.clear();
                    self.push();
                    self.rewrite_type(&mut c.ty);
                    self.rewrite_expr(&mut c.value);
                    self.pop();
                }
                Item::Impl { trait_name, ty, methods, span, .. } => {
                    if let Some(name) = trait_name {
                        *name = self.trait_name(name, *span);
                    }
                    self.rewrite_type(ty);
                    for m in methods {
                        self.place = m.span;
                        self.locals.clear();
                        self.push();
                        for (p, _) in &mut m.params {
                            self.declare(p);
                        }
                        for t in m.params.iter_mut().map(|(_, t)| t) {
                            self.rewrite_type(t);
                        }
                        self.rewrite_result(m);
                        self.rewrite_contracts(&mut m.requires, &mut m.ensures, &mut m.decreases);
                        self.rewrite_block(&mut m.body);
                        self.pop();
                    }
                }
                Item::Mod { .. } | Item::Use { .. } | Item::Foreign { .. } => {}
            }
        }
    }

    fn rewrite_contracts(&mut self, requires: &mut [Expr], ensures: &mut [Expr], decreases: &mut [Expr]) {
        requires.iter_mut().chain(decreases).for_each(|c| self.rewrite_expr(c));
        self.push();
        self.declare("result");
        ensures.iter_mut().for_each(|c| self.rewrite_expr(c));
        self.pop();
    }

    /// The type arguments of `name` after the `given` first ones, if all of them have a
    /// default.
    fn left_out(&self, name: &str, given: usize) -> Vec<Type> {
        let Some((params, types)) = self.defaults.get(name) else { return Vec::new() };
        let from = (types.len() + given).checked_sub(*params);
        from.and_then(|from| types.get(from..)).unwrap_or_default().to_vec()
    }

    /// The type of the result of `f`. That of an `async fn` is a `Task` that nobody has
    /// written, and its body starts one, where a program without `std` gets the message.
    fn rewrite_result(&mut self, f: &mut FnDecl) {
        let before = self.errors.len();
        self.rewrite_type(&mut f.ret);
        if f.is_async && self.errors.get(before).is_some_and(|(_, msg)| msg.contains(TASK)) {
            self.errors.remove(before);
            self.suppressed = true;
        }
    }

    fn rewrite_type(&mut self, t: &mut Type) {
        match t {
            Type::Named(n) => {
                let segs: Vec<String> = n.split("::").map(|s| s.to_string()).collect();
                let span = self.place;
                let own = self.modules.all[self.at].items.contains_key(n);
                *n = self.name(&segs, span, true);
                if let Some(lang) = Lang::OF_OBJECTS.into_iter().find(|l| !own && Type::Foreign(*l).to_string() == *n) {
                    self.foreign = true;
                    *t = Type::Foreign(lang);
                    return;
                }
                let args = self.left_out(n, 0);
                if !args.is_empty() {
                    *t = Type::App(std::mem::take(n), args);
                }
            }
            Type::Array(el, _) => self.rewrite_type(el),
            Type::App(name, args) => {
                let segs: Vec<String> = name.split("::").map(|s| s.to_string()).collect();
                *name = self.name(&segs, self.place, true);
                for a in args.iter_mut() {
                    self.rewrite_type(a);
                }
                args.extend(self.left_out(name, args.len()));
            }
            Type::Ref(inner, _) => self.rewrite_type(inner),
            Type::Fn(args, ret) => {
                for a in args {
                    self.rewrite_type(a);
                }
                self.rewrite_type(ret);
            }
            Type::Tuple(items) => {
                for t in items {
                    self.rewrite_type(t);
                }
            }
            Type::Dyn(name) => {
                *name = self.trait_name(name, Span::default());
            }
            _ => {}
        }
    }

    fn rewrite_block(&mut self, b: &mut Block) {
        self.push();
        for s in &mut b.stmts {
            self.rewrite_stmt(s);
        }
        self.pop();
    }

    fn rewrite_stmt(&mut self, s: &mut Stmt) {
        self.place = s.span;
        match &mut s.kind {
            StmtKind::Let { name, ty, init, .. } => {
                self.rewrite_expr(init);
                if let Some(t) = ty {
                    self.rewrite_type(t);
                }
                self.declare(name);
            }
            StmtKind::Assign { target, value } => {
                self.rewrite_expr(target);
                self.rewrite_expr(value);
            }
            StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => self.rewrite_expr(e),
            StmtKind::Return(v) => {
                if let Some(e) = v {
                    self.rewrite_expr(e);
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                self.rewrite_expr(cond);
                self.rewrite_block(then_block);
                if let Some(eb) = else_block {
                    self.rewrite_block(eb);
                }
            }
            StmtKind::While { cond, invariants, decreases, body } => {
                self.rewrite_expr(cond);
                for inv in invariants.iter_mut().chain(decreases) {
                    self.rewrite_expr(inv);
                }
                self.rewrite_block(body);
            }
            StmtKind::Block(b) => self.rewrite_block(b),
            StmtKind::Match { scrutinee, arms } => {
                self.rewrite_expr(scrutinee);
                for arm in arms {
                    self.push();
                    let arm_span = arm.span;
                    self.rewrite_pattern(&mut arm.pattern, arm_span);
                    self.rewrite_block(&mut arm.body);
                    self.pop();
                }
            }
            StmtKind::Break | StmtKind::Continue => {}
        }
    }

    fn rewrite_pattern(&mut self, pattern: &mut crate::ast::Pattern, span: Span) {
        match pattern {
            crate::ast::Pattern::Wildcard | crate::ast::Pattern::Lit(_) | crate::ast::Pattern::Range { .. } => {}
            crate::ast::Pattern::Name(name, inside) => {
                self.declare(name);
                if let Some(p) = inside {
                    self.rewrite_pattern(p, span);
                }
            }
            crate::ast::Pattern::Variant { enum_name, parts, .. } => {
                let segs: Vec<String> = enum_name.split("::").map(|s| s.to_string()).collect();
                *enum_name = self.name(&segs, span, true);
                for p in parts {
                    self.rewrite_pattern(p, span);
                }
            }
            crate::ast::Pattern::Struct { name, fields, .. } => {
                let segs: Vec<String> = name.split("::").map(|s| s.to_string()).collect();
                *name = self.name(&segs, span, true);
                for (_, p) in fields {
                    self.rewrite_pattern(p, span);
                }
            }
            crate::ast::Pattern::Or(alts) | crate::ast::Pattern::Tuple(alts) => {
                for alt in alts {
                    self.rewrite_pattern(alt, span);
                }
            }
        }
    }

    fn value_name(&mut self, name: &mut String, span: Span, kind: SiteKind) {
        if self.sites.is_none() && !name.contains("::") {
            if !self.is_local(name) { *name = self.name(std::slice::from_ref(name), span, false); }
            return;
        }
        let segs: Vec<_> = name.split("::").map(str::to_owned).collect();
        let target = self.name(&segs, span, false);
        if self.sites.is_some() && !self.is_local(name) {
            let unit = &self.units[self.at];
            let info = &self.modules.all[self.at];
            // An explicit alias has its own spelling, even in `use m::f as f;`.
            let alias = !info.items.contains_key(name) && info.imports.contains_key(name)
                && unit.program.items.iter().rev().find_map(|item| match item {
                    Item::Use { alias, path, .. } if alias.as_ref().or(path.last()) == Some(name) => Some(alias.is_some()),
                    _ => None,
                }).unwrap_or(false);
            if let Some(sites) = &mut self.sites {
                sites.push(NameSite { file: unit.path.clone(), span, target: target.clone(),
                    spelling: segs.last().cloned().unwrap_or_default(), kind, alias, renameable: false });
            }
        }
        *name = target;
    }

    fn rewrite_expr(&mut self, e: &mut Expr) {
        let span = e.span;
        self.enter_foreign(e);
        match &mut e.kind {
            // An argument with a name, which nothing here has.
            ExprKind::StructLit(n, _, fields) if n == NAMED => fields.iter_mut().for_each(|(_, v)| self.rewrite_expr(v)),
            ExprKind::Var(n) => {
                self.value_name(n, span, SiteKind::Path);
            }
            ExprKind::Call(n, args) => {
                self.value_name(n, span, SiteKind::Call);
                for a in args {
                    self.rewrite_expr(a);
                }
            }
            ExprKind::GenericCall(n, targs, args) => {
                self.value_name(n, span, SiteKind::Path);
                for t in targs {
                    self.rewrite_type(t);
                }
                for a in args {
                    self.rewrite_expr(a);
                }
            }
            ExprKind::StructLit(n, targs, fields) => {
                let segs: Vec<String> = n.split("::").map(|s| s.to_string()).collect();
                *n = self.name(&segs, span, true);
                for t in targs {
                    self.rewrite_type(t);
                }
                for (_, v) in fields {
                    self.rewrite_expr(v);
                }
            }
            ExprKind::Cast(x, t) => {
                self.rewrite_expr(x);
                self.rewrite_type(t);
            }
            ExprKind::Unary(_, x) | ExprKind::Check(x, _) | ExprKind::ArrayRepeat(x, _) | ExprKind::Try(x) => self.rewrite_expr(x),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
                self.rewrite_expr(a);
                self.rewrite_expr(b);
            }
            ExprKind::Field(a, _) => self.rewrite_expr(a),
            ExprKind::Borrow(x, _) => self.rewrite_expr(x),
            ExprKind::MethodCall(base, _, args) => {
                self.rewrite_expr(base);
                for a in args {
                    self.rewrite_expr(a);
                }
            }
            ExprKind::GenericMethod(base, _, targs, args) => {
                self.rewrite_expr(base);
                for t in targs {
                    self.rewrite_type(t);
                }
                for a in args {
                    self.rewrite_expr(a);
                }
            }
            ExprKind::TupleLit(items) => {
                for t in items {
                    self.rewrite_expr(t);
                }
            }
            ExprKind::CallValue(callee, args) => {
                self.rewrite_expr(callee);
                for a in args {
                    self.rewrite_expr(a);
                }
            }
            ExprKind::Closure(cl) => {
                self.push();
                for (pname, pty) in &mut cl.params {
                    self.declare(pname);
                    self.rewrite_type(pty);
                }
                self.rewrite_type(&mut cl.ret);
                self.rewrite_block(&mut cl.body);
                self.pop();
            }
            ExprKind::Value(b) => self.rewrite_block(b),
            ExprKind::Ui(ui) => match &mut **ui {
                Ui::Nodes(b) => {
                    let outer = std::mem::replace(&mut self.in_ui, true);
                    self.rewrite_block(b);
                    self.in_ui = outer;
                }
                Ui::Rows(r) => {
                    self.rewrite_expr(&mut r.over);
                    if let Some((end, _)) = &mut r.end {
                        self.rewrite_expr(end);
                    }
                    self.push();
                    self.declare(&r.name);
                    if let Some(k) = &mut r.key {
                        self.rewrite_expr(k);
                    }
                    self.rewrite_block(&mut r.body);
                    self.pop();
                }
            },
            ExprKind::ArrayLit(es) => {
                for x in es {
                    self.rewrite_expr(x);
                }
            }
            ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) => {}
        }
    }
}

/// Leaves out the functions and types of the standard library that the program cannot reach, so that
/// what the library offers costs nothing where it is not used. The types of expressions are
/// not known yet: a method counts as used when something calls one of its name, and there can
/// be a value of its type, because something that is used mentions that.
pub fn prune(program: &mut Program, file: &str) {
    let mut index = crate::incremental::Index::open(file, program);
    let std = std_files();
    let library = |span: Span| std.get(span.file as usize).copied().unwrap_or(false);
    let is_method = |f: &FnDecl| f.params.first().is_some_and(|(n, _)| n == "self");
    // Of each type of the library, those that its fields and variants mention.
    let mut inside: HashMap<&str, Vec<String>> = HashMap::new();
    for item in &program.items {
        let mut names = Vec::new();
        let name = match item {
            Item::Struct(s) if library(s.span) => {
                s.fields.iter().for_each(|(_, t)| uses_type(t, &mut names));
                &s.name
            }
            Item::Enum(e) if library(e.span) => {
                e.variants.iter().flat_map(|(_, p)| p).for_each(|t| uses_type(t, &mut names));
                &e.name
            }
            Item::Trait(t) if library(t.span) => {
                trait_uses(t, &mut names);
                &t.name
            }
            _ => continue,
        };
        inside.entry(name).or_default().extend(names);
    }
    // A trait impl supplies the entire vtable once its concrete type becomes reachable.
    let mut vtables: HashMap<String, Vec<(&str, &[FnDecl])>> = HashMap::new();
    let mut functions: HashMap<String, Vec<&FnDecl>> = HashMap::new();
    let mut methods: HashMap<(String, String), Vec<&FnDecl>> = HashMap::new();
    let mut open: Vec<&FnDecl> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    let mut types: HashSet<String> = HashSet::new();
    for item in &program.items {
        match item {
            Item::Fn(f) if library(f.span) => functions.entry(f.name.clone()).or_default().push(f),
            Item::Fn(f) => open.push(f),
            Item::Impl { trait_name: None, ty, methods: all, span, .. } if library(*span) => {
                let of = type_name(ty);
                if !inside.contains_key(of.as_str()) {
                    types.insert(of.clone());
                }
                for f in all {
                    if is_method(f) {
                        methods.entry((of.clone(), f.name.clone())).or_default().push(f);
                    } else {
                        functions.entry(format!("{}::{}", of, f.name)).or_default().push(f);
                    }
                }
            }
            Item::Impl { trait_name: Some(tr), ty, methods, span, .. }
                if library(*span) && inside.contains_key(type_name(ty).as_str()) =>
            {
                vtables.entry(type_name(ty)).or_default().push((tr, methods));
            }
            Item::Impl { trait_name, ty, methods, .. } => {
                uses_type(ty, &mut names);
                names.extend(trait_name.iter().cloned());
                open.extend(methods);
            }
            Item::Trait(t) if !library(t.span) => trait_uses(t, &mut names),
            Item::Const(c) => uses_expr(&c.value, &mut names),
            Item::Struct(s) if !library(s.span) => s.fields.iter().for_each(|(_, t)| uses_type(t, &mut names)),
            Item::Enum(e) if !library(e.span) => e.variants.iter().flat_map(|(_, p)| p).for_each(|t| uses_type(t, &mut names)),
            _ => {}
        }
    }
    let mut called: HashSet<String> = HashSet::new();
    // What makes a `Map` of entries that another language gave.
    let tables = [".index", ".settle"].map(str::to_string);
    let mut foreign = program.foreign;
    if foreign {
        names.extend(tables.clone());
    }
    while !open.is_empty() || !names.is_empty() {
        if let Some(f) = open.pop() {
            if let Some(index) = &mut index { index.reads(f, &mut names, function_reads); }
            else { function_reads(f, &mut names); }
        }
        if !foreign && names.iter().any(|n| Lang::of(n).is_some()) {
            foreign = true;
            names.extend(tables.clone());
        }
        while let Some(name) = names.pop() {
            if let Some(m) = name.strip_prefix('.') {
                if called.insert(m.to_string()) {
                    types.iter().for_each(|t| open.extend(methods.remove(&(t.clone(), m.to_string())).unwrap_or_default()));
                }
                continue;
            }
            open.extend(functions.remove(&name).unwrap_or_default());
            // The type itself, or the one before `::Yes` or `::new`.
            let base = name.rsplit_once("::").map_or("", |(t, _)| t);
            for t in [name.as_str(), base] {
                if let Some(more) = inside.get(t).filter(|_| types.insert(t.to_string())) {
                    names.extend(more.iter().cloned());
                    for (tr, all) in vtables.remove(t).unwrap_or_default() {
                        names.push(tr.to_string());
                        open.extend(all);
                    }
                    called.iter().for_each(|m| open.extend(methods.remove(&(t.to_string(), m.clone())).unwrap_or_default()));
                }
            }
        }
    }
    if let Some(index) = index { index.save(); }
    program.foreign = foreign;
    let unused_vtables: HashSet<String> = vtables.into_keys().collect();
    let unused: HashSet<(String, String)> = methods.into_keys().collect();
    let idle: HashSet<String> = functions.into_keys().collect();
    let simple: HashSet<&String> = program
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Struct(s) if library(s.span) && s.type_params.is_empty() => Some(&s.name),
            Item::Enum(e) if library(e.span) && e.type_params.is_empty() => Some(&e.name),
            _ => None,
        })
        .collect();
    // Generic ones cost nothing until they are used, and the language itself knows some. They
    // go with what is in them, as `Task` does, and then those that they are in.
    let mut gone: HashSet<String> = inside.keys().filter(|name| !types.contains(**name) && simple.contains(&name.to_string())).map(|name| name.to_string()).collect();
    loop {
        let more: Vec<String> = inside
            .iter()
            .filter(|(name, parts)| !types.contains(**name) && !gone.contains(**name) && parts.iter().any(|p| gone.contains(p)))
            .map(|(name, _)| name.to_string())
            .collect();
        if more.is_empty() {
            break;
        }
        gone.extend(more);
    }
    program.items.retain_mut(|item| match item {
        Item::Fn(f) => !library(f.span) || !idle.contains(&f.name),
        Item::Impl { trait_name: None, ty, methods, span, .. } if library(*span) => {
            let of = type_name(ty);
            if gone.contains(&of) {
                return false;
            }
            methods.retain(|f| if is_method(f) { !unused.contains(&(of.clone(), f.name.clone())) } else { !idle.contains(&format!("{}::{}", of, f.name)) });
            true
        }
        Item::Struct(s) => !gone.contains(&s.name),
        Item::Enum(e) => !gone.contains(&e.name),
        Item::Trait(t) => !library(t.span) || types.contains(&t.name),
        Item::Impl { trait_name: Some(_), ty, span, .. } if library(*span) => !unused_vtables.contains(&type_name(ty)),
        _ => true,
    });
}

/// Leaves out the modules of the standard library that the program has nothing to do with, not
/// even through others. What is left is whole, so that messages can mention all of it.
pub fn drop_modules(program: &mut Program) {
    // Without this the library's own functions in other languages are errors as well.
    program.foreign = true;
    let std = std_files();
    let library = |span: Span| std.get(span.file as usize).copied().unwrap_or(false);
    let place = |item: &Item| match item {
        Item::Fn(f) => f.span,
        Item::Struct(s) => s.span,
        Item::Enum(e) => e.span,
        Item::Const(c) => c.span,
        Item::Impl { span, .. } => *span,
        Item::Trait(t) => t.span,
        Item::Mod { span, .. } | Item::Use { span, .. } | Item::Foreign { span, .. } => *span,
    };
    // Which file has a name, and which names a file mentions.
    let mut home: HashMap<String, u32> = HashMap::new();
    let mut mentioned: HashMap<Option<u32>, Vec<String>> = HashMap::new();
    for item in &program.items {
        let at = place(item);
        let file = library(at).then_some(at.file);
        let out = mentioned.entry(file).or_default();
        let mut function = |f: &FnDecl| {
            f.type_params.iter().for_each(|(_, bounds)| out.extend(bounds.iter().cloned()));
            f.params.iter().for_each(|(_, t)| uses_type(t, out));
            uses_type(&f.ret, out);
            f.requires.iter().chain(&f.ensures).chain(&f.decreases).for_each(|e| uses_expr(e, out));
            uses_block(&f.body, out);
        };
        let name = match item {
            Item::Fn(f) => {
                function(f);
                &f.name
            }
            Item::Impl { methods, trait_name, ty, .. } => {
                methods.iter().for_each(function);
                out.extend(trait_name.iter().cloned());
                // Methods of text can be called without a name that leads to them. Those of a trait need its name.
                if file.is_some() && trait_name.is_none() && !matches!(ty, Type::Named(_) | Type::App(..)) {
                    mentioned.entry(None).or_default().push(format!(".{}", type_name(ty)));
                    home.insert(format!(".{}", type_name(ty)), at.file);
                }
                continue;
            }
            Item::Struct(s) => {
                s.fields.iter().for_each(|(_, t)| uses_type(t, out));
                &s.name
            }
            Item::Enum(e) => {
                e.variants.iter().flat_map(|(_, p)| p).for_each(|t| uses_type(t, out));
                &e.name
            }
            Item::Trait(t) => {
                trait_uses(t, out);
                &t.name
            }
            Item::Const(c) => {
                uses_expr(&c.value, out);
                &c.name
            }
            _ => continue,
        };
        if file.is_some() {
            home.insert(name.clone(), at.file);
        }
    }
    let mut kept: HashSet<u32> = HashSet::new();
    let mut names = mentioned.remove(&None).unwrap_or_default();
    while let Some(name) = names.pop() {
        let base = name.rsplit_once("::").map_or("", |(t, _)| t);
        for n in [name.as_str(), base] {
            if let Some(file) = home.get(n).filter(|f| kept.insert(**f)) {
                names.extend(mentioned.remove(&Some(*file)).unwrap_or_default());
            }
        }
    }
    program.items.retain(|item| !library(place(item)) || kept.contains(&place(item).file));
}

/// What the methods of a type are listed under.
fn type_name(t: &Type) -> String {
    match t {
        Type::Named(n) | Type::App(n, _) => n.clone(),
        t => t.to_string(),
    }
}

/// The names in a type.
fn uses_type(t: &Type, out: &mut Vec<String>) {
    match t {
        Type::Named(n) | Type::Dyn(n) => out.push(n.clone()),
        Type::App(n, ts) => {
            out.push(n.clone());
            ts.iter().for_each(|t| uses_type(t, out));
        }
        Type::Tuple(ts) => ts.iter().for_each(|t| uses_type(t, out)),
        Type::Ref(t, _) | Type::Array(t, _) => uses_type(t, out),
        Type::Fn(ps, r) => ps.iter().chain([&**r]).for_each(|t| uses_type(t, out)),
        // As an operation on such an object, which needs the same runtime.
        Type::Foreign(lang) => out.push(lang.op("object")),
        _ => {}
    }
}

fn trait_uses(t: &TraitDecl, out: &mut Vec<String>) {
    for m in &t.methods {
        m.params.iter().for_each(|(_, ty)| uses_type(ty, out));
        uses_type(&m.ret, out);
        if let Some(body) = &m.default { uses_block(body, out); }
    }
}

fn function_reads(f: &FnDecl, out: &mut Vec<String>) {
    f.type_params.iter().for_each(|(_, bounds)| out.extend(bounds.iter().cloned()));
    f.params.iter().for_each(|(_, t)| uses_type(t, out));
    uses_type(&f.ret, out);
    f.requires.iter().chain(&f.ensures).chain(&f.decreases).for_each(|e| uses_expr(e, out));
    uses_block(&f.body, out);
}

/// The functions and types that a block mentions, methods as `.name`.
fn uses_block(b: &Block, out: &mut Vec<String>) {
    for s in &b.stmts {
        crate::range::stmt_exprs(s).into_iter().for_each(|e| uses_expr(e, out));
        match &s.kind {
            StmtKind::Let { ty: Some(t), .. } => uses_type(t, out),
            StmtKind::If { then_block, else_block, .. } => {
                uses_block(then_block, out);
                else_block.iter().for_each(|b| uses_block(b, out));
            }
            StmtKind::While { invariants, decreases, body, .. } => {
                invariants.iter().chain(decreases).for_each(|e| uses_expr(e, out));
                uses_block(body, out);
            }
            StmtKind::Match { arms, .. } => arms.iter().for_each(|a| uses_block(&a.body, out)),
            StmtKind::Block(b) => uses_block(b, out),
            _ => {}
        }
    }
}

fn uses_expr(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Var(n) | ExprKind::Call(n, _) => out.push(n.clone()),
        ExprKind::GenericCall(n, ts, _) | ExprKind::StructLit(n, ts, _) => {
            out.push(n.clone());
            ts.iter().for_each(|t| uses_type(t, out));
        }
        ExprKind::Cast(_, t) => uses_type(t, out),
        ExprKind::MethodCall(_, m, _) => out.push(format!(".{}", m)),
        ExprKind::GenericMethod(_, m, ts, _) => {
            out.push(format!(".{}", m));
            ts.iter().for_each(|t| uses_type(t, out));
        }
        ExprKind::Closure(c) => {
            c.params.iter().for_each(|(_, t)| uses_type(t, out));
            uses_type(&c.ret, out);
            uses_block(&c.body, out);
        }
        ExprKind::Value(b) => uses_block(b, out),
        _ => {}
    }
    e.children().into_iter().for_each(|x| uses_expr(x, out));
}
