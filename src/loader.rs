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
use crate::lexer;
use crate::parser::Parser;
use crate::registry::graph::Graph;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

pub struct LoadError {
    pub file: String,
    pub line: usize,
    pub col: usize,
    pub msg: String,
}

/// Where the modules compiled into the binary appear to live.
pub const BUNDLED: &str = "<krait>";

const STD: &[(&str, &str)] = &[
    ("mod", include_str!("../std/mod.kr")),
    ("fs", include_str!("../std/fs.kr")),
    ("json", include_str!("../std/json.kr")),
    ("map", include_str!("../std/map.kr")),
    ("node", include_str!("../std/node.kr")),
    ("path", include_str!("../std/path.kr")),
    ("py", include_str!("../std/py.kr")),
    ("result", include_str!("../std/result.kr")),
    ("set", include_str!("../std/set.kr")),
    ("str", include_str!("../std/str.kr")),
    ("task", include_str!("../std/task.kr")),
    ("vec", include_str!("../std/vec.kr")),
];

/// For every module file by id, whether it is the standard library this compiler
/// was built with. A changed copy counts as the program's own code.
pub fn std_files() -> Vec<bool> {
    crate::ast::module_files()
        .iter()
        .map(|file| {
            let path = Path::new(file);
            let stem = path.file_stem().map(|s| s.to_string_lossy());
            let bundled = STD.iter().find(|(name, _)| stem.as_deref() == Some(name));
            path.starts_with(BUNDLED) || bundled.is_some_and(|(_, src)| std::fs::read_to_string(path).is_ok_and(|text| text == *src))
        })
        .collect()
}

/// The files a check depends on, for `krait check --watch`.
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
        path.exists()
    }
}

/// Reads a module from disk, or from the compiler itself for a bundled one.
pub fn read_module(path: &Path) -> std::io::Result<String> {
    match path.strip_prefix(Path::new(BUNDLED).join("std")) {
        Ok(rest) => STD
            .iter()
            .find(|(name, _)| rest == Path::new(&format!("{}.kr", name)))
            .map(|(_, text)| text.to_string())
            .ok_or_else(|| std::io::ErrorKind::NotFound.into()),
        Err(_) => std::fs::read_to_string(path),
    }
}

struct Unit {
    prefix: String,
    path: PathBuf,
    program: Program,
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

/// The name of the tree with the standard library in it, which the checker knows.
const STD_PREFIX: &str = "std";

/// Loads the program that starts in `root`. Its text comes from memory when `source` is
/// given (an editor buffer), and so does that of the module in `overlay`, whose path must
/// be canonical: a proposed edit can be checked before it is written.
pub fn load(root: &Path, source: Option<&str>, graph: &Graph, overlay: Option<(&Path, &str)>) -> Result<Program, Vec<LoadError>> {
    let mut errors = Vec::new();
    let mut units: Vec<Unit> = Vec::new();
    let mut by_file: HashMap<PathBuf, usize> = HashMap::new();
    let mut tops = Tops::new(root, graph);
    let mut queue = vec![Wanted { path: root.to_path_buf(), prefix: String::new(), parent: None, package: 0 }];

    while let Some(Wanted { path, prefix, parent, package }) = queue.pop() {
        let canonical = canonical(&path);
        if by_file.contains_key(&canonical) {
            continue;
        }
        let replacement = overlay.filter(|(p, _)| *p == canonical).map(|(_, text)| text);
        let is_root = units.is_empty() && parent.is_none() && prefix.is_empty();
        let read = match if is_root { source } else { replacement } {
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
        let toks = match lexer::lex(&src) {
            Ok(mut t) => {
                if !is_root {
                    let file = file_id(&file_str);
                    t.iter_mut().for_each(|t| t.span.file = file);
                }
                t
            }
            Err(es) => {
                for e in es {
                    errors.push(LoadError { file: file_str.clone(), line: e.span.line, col: e.span.col, msg: e.msg });
                }
                continue;
            }
        };
        let mut parser = Parser::new(toks);
        let program = match parser.parse_program() {
            Ok(p) => p,
            Err(es) => {
                for e in es {
                    errors.push(LoadError { file: file_str.clone(), line: e.span.line, col: e.span.col, msg: e.msg });
                }
                continue;
            }
        };

        if is_root {
            tops.root_names(&program);
        }
        let at = units.len();
        let mut children = Vec::new();
        for item in &program.items {
            let Item::Mod { name, span } = item else { continue };
            match tops.find(name, &path, is_root, package) {
                Ok(Found { path: child, own: true, package }) => {
                    children.push((name.clone(), self::canonical(&child)));
                    queue.push(Wanted { path: child, prefix: qualify(&prefix, name), parent: Some(at), package });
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
        units.push(Unit { prefix, path, program, parent, children });
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    resolve(units, &by_file)
}

fn canonical(path: &Path) -> PathBuf {
    std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf())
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
    cwd: PathBuf,
    /// The one `std` of the program, once it was looked for.
    std: Option<PathBuf>,
    /// The prefix of each package that was named so far.
    prefixes: HashMap<usize, String>,
    /// Names that a package cannot have as a prefix: those of the program itself.
    taken: HashSet<String>,
}

impl<'a> Tops<'a> {
    fn new(root: &'a Path, graph: &'a Graph) -> Self {
        let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
        let taken = [STD_PREFIX, "self"].map(String::from).into();
        Tops { root, graph, cwd, std: None, prefixes: HashMap::new(), taken }
    }

    fn root_names(&mut self, program: &Program) {
        self.taken.extend(program.items.iter().filter_map(|item| match item {
            Item::Fn(FnDecl { name, .. }) | Item::Const(ConstDecl { name, .. }) | Item::Mod { name, .. } => Some(name.clone()),
            Item::Struct(StructDecl { name, .. }) | Item::Enum(EnumDecl { name, .. }) | Item::Trait(TraitDecl { name, .. }) => Some(name.clone()),
            Item::Impl { .. } | Item::Use { .. } => None,
        }));
    }

    /// Looks for `mod name;` of `file`: next to it, in the working directory, in the
    /// dependencies of its package, in `KRAIT_PATH`, in the compiler. A package skips the
    /// working directory, where the program that uses it is.
    fn find(&mut self, name: &str, file: &Path, is_root: bool, package: usize) -> Result<Found, String> {
        let dir = file.parent().unwrap_or(Path::new("."));
        let own = |path| Ok(Found { path, own: true, package });
        if dir.starts_with(BUNDLED) {
            return own(dir.join(format!("{}.kr", name)));
        }
        let near = in_dir(dir, name);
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
        if let Some(path) = in_krait_path(name) {
            return own(path);
        }
        Err(match dep {
            Some(p) => format!(
                "cannot find module `{}`: krait.toml says it is in `{}`, where there is no `src/lib.kr`",
                name,
                self.graph.packages[p].dir.display()
            ),
            None => format!(
                "cannot find module `{}`: expected `{}` or `{}` (or a dependency named `{}`{})",
                name,
                dir.join(format!("{}.kr", name)).display(),
                dir.join(name).join("mod.kr").display(),
                name,
                if package == 0 { String::new() } else { format!(" in `{}`", self.graph.packages[package].dir.join("krait.toml").display()) }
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
                .or_else(|| in_krait_path(STD_PREFIX));
            self.std = Some(found.unwrap_or_else(|| Path::new(BUNDLED).join(STD_PREFIX).join("mod.kr")));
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

/// `name.kr` or `name/mod.kr` in `dir`.
fn in_dir(dir: &Path, name: &str) -> Option<PathBuf> {
    [dir.join(format!("{}.kr", name)), dir.join(name).join("mod.kr")].into_iter().find(|p| seen::exists(p))
}

/// The file that `mod name;` loads of the package in `dir`.
fn library(dir: &Path, name: &str) -> Option<PathBuf> {
    [dir.join("src").join("lib.kr"), dir.join("src").join("main.kr"), dir.join("mod.kr"), dir.join(format!("{}.kr", name))]
        .into_iter()
        .find(|p| seen::exists(p))
}

/// `KRAIT_PATH` is a colon-separated list of module roots.
fn in_krait_path(name: &str) -> Option<PathBuf> {
    std::env::var("KRAIT_PATH").ok().and_then(|v| v.split(':').find_map(|d| in_dir(Path::new(d), name)))
}

struct ModuleInfo {
    prefix: String,
    file: String,
    parent: Option<usize>,
    children: HashMap<String, usize>,
    items: HashMap<String, String>,
    /// Apart from `items`: what is looked up here is a trait and nothing else.
    traits: HashMap<String, String>,
    imports: HashMap<String, String>,
}

/// The modules of a program, and what a path in one of them leads to.
struct Modules {
    all: Vec<ModuleInfo>,
    std: Option<usize>,
    /// Whether the program itself has a `mod std;`, not only a package that it uses.
    declares_std: bool,
}

impl Modules {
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

    /// The module that `segs` leads to from `from` itself.
    fn below(&self, from: usize, segs: &[String]) -> Option<usize> {
        segs.iter().try_fold(from, |m, s| self.all[m].children.get(s).copied())
    }

    /// Tries `look` with a module and the path from there: first in `from`, then in the
    /// modules around it, then in `std`.
    fn outwards<T>(&self, from: usize, segs: &[String], look: impl Fn(usize, &[String]) -> Option<T>) -> Option<T> {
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
            // The program's own `min` is `self::min`.
            [first, name] if first == "self" && at == 0 => look(at, std::slice::from_ref(name)).filter(|_| self.all[0].items.get(name).is_some_and(|q| q.starts_with("self::"))),
            _ => None,
        }
    }

    fn module(&self, from: usize, segs: &[String]) -> Option<usize> {
        self.outwards(from, segs, |m, segs| self.below(m, segs))
    }

    /// The full name of what `segs` means in the module `from`.
    fn item(&self, from: usize, segs: &[String], names: fn(&ModuleInfo) -> &HashMap<String, String>) -> Option<String> {
        let (last, path) = segs.split_last()?;
        let here = |m: usize, segs: &[String]| {
            let (last, path) = segs.split_last()?;
            names(&self.all[self.below(m, path)?]).get(last).cloned()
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
        while let Some((m, path)) = queue.pop_front() {
            if found.contains_key(&m) {
                continue;
            }
            let mut children: Vec<(&String, &usize)> = self.all[m].children.iter().collect();
            children.sort();
            queue.extend(children.into_iter().map(|(name, child)| (*child, qualify(&path, name))));
            found.insert(m, path);
        }
        found
    }
}

fn resolve(units: Vec<Unit>, by_file: &HashMap<PathBuf, usize>) -> Result<Program, Vec<LoadError>> {
    let mut errors = Vec::new();
    let mut all: Vec<ModuleInfo> = Vec::new();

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
                Item::Impl { .. } | Item::Mod { .. } | Item::Use { .. } => {}
            }
        }
        all.push(ModuleInfo {
            prefix: unit.prefix.clone(),
            file: unit.path.display().to_string(),
            parent: unit.parent,
            children: unit.children.iter().filter_map(|(name, file)| Some((name.clone(), *by_file.get(file)?))).collect(),
            items,
            traits,
            imports: HashMap::new(),
        });
    }
    let std = units.iter().position(|u| u.prefix == STD_PREFIX);
    let mut modules = Modules { all, std, declares_std: false };
    modules.declares_std = (0..units.len()).any(|m| modules.top(m) == 0 && std.is_some_and(|std| modules.all[m].children.values().any(|c| *c == std)));

    // Resolve `use` paths.
    for (at, unit) in units.iter().enumerate() {
        for item in &unit.program.items {
            let Item::Use { path, span } = item else { continue };
            let found = modules.item(at, path, |m| &m.items).or_else(|| modules.item(at, path, |m| &m.traits));
            match found {
                Some(target) => {
                    modules.all[at].imports.insert(path.last().cloned().unwrap_or_default(), target);
                }
                None => {
                    let shown = path.join("::");
                    let hint = if modules.module(at, path).is_some() {
                        format!("; leave it out: `{}::name` works without it", shown)
                    } else {
                        crate::suggest::elsewhere("use", &shown).map_or_else(|| no_path(&units, &modules, at, &shown), |h| format!("; {}", h))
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

    if std::env::var("KRAIT_DEBUG").is_ok() {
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
            let mut r = Rewriter { at, modules: &modules, defaults: &defaults, units: &units, locals: Vec::new(), errors: Vec::new() };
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
    let mut out = Program::default();
    for (at, unit) in units.iter().enumerate() {
        let info = &modules.all[at];
        let mut r = Rewriter { at, modules: &modules, defaults: &defaults, units: &units, locals: Vec::new(), errors: Vec::new() };
        let mut program = unit.program.clone();
        r.rewrite_program(&mut program);
        for e in r.errors {
            errors.push(LoadError { file: info.file.clone(), line: e.0.line, col: e.0.col, msg: e.1 });
        }
        for mut item in program.items {
            let (name, names) = match &mut item {
                Item::Mod { .. } | Item::Use { .. } => continue,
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
    let visible = modules.visible(at);
    let mut known: Vec<(String, String)> = Vec::new();
    for (m, unit) in units.iter().enumerate() {
        let Some(prefix) = visible.get(&m) else { continue };
        for item in &unit.program.items {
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
    let std_type = ["vec::Vec", "map::Map", "set::Set", "result::Maybe", "result::Result"].into_iter().find(|t| t.ends_with(&format!("::{}", of)));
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
type Defaults = HashMap<String, (usize, Vec<Type>)>;

struct Rewriter<'a> {
    /// The module that is rewritten, as an index into `modules`.
    at: usize,
    modules: &'a Modules,
    defaults: &'a Defaults,
    units: &'a [Unit],
    locals: Vec<HashSet<String>>,
    errors: Vec<(Span, String)>,
}

impl<'a> Rewriter<'a> {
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
        let named = |among: &[usize]| among.iter().filter_map(|m| modules.all[*m].traits.get(name)).cloned().collect::<Vec<_>>();
        let mut found = named(&own);
        if found.is_empty() {
            let visible = modules.visible(at);
            found = named(&others.into_iter().filter(|m| visible.contains_key(m)).collect::<Vec<_>>());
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
                    self.rewrite_type(&mut f.ret);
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
                        self.locals.clear();
                        self.push();
                        for (p, _) in &mut m.params {
                            self.declare(p);
                        }
                        for t in m.params.iter_mut().map(|(_, t)| t) {
                            self.rewrite_type(t);
                        }
                        self.rewrite_type(&mut m.ret);
                        self.rewrite_contracts(&mut m.requires, &mut m.ensures, &mut m.decreases);
                        self.rewrite_block(&mut m.body);
                        self.pop();
                    }
                }
                Item::Mod { .. } | Item::Use { .. } => {}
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

    fn rewrite_type(&mut self, t: &mut Type) {
        match t {
            Type::Named(n) => {
                let segs: Vec<String> = n.split("::").map(|s| s.to_string()).collect();
                let span = Span::default();
                *n = self.name(&segs, span, true);
                let args = self.left_out(n, 0);
                if !args.is_empty() {
                    *t = Type::App(std::mem::take(n), args);
                }
            }
            Type::Array(el, _) => self.rewrite_type(el),
            Type::App(name, args) => {
                let segs: Vec<String> = name.split("::").map(|s| s.to_string()).collect();
                *name = self.name(&segs, Span::default(), true);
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
            StmtKind::Expr(e) | StmtKind::Give(e) => self.rewrite_expr(e),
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
            crate::ast::Pattern::Wildcard => {}
            crate::ast::Pattern::Lit(e) => self.rewrite_expr(e),
            crate::ast::Pattern::Variant { enum_name, bindings, .. } => {
                let segs: Vec<String> = enum_name.split("::").map(|s| s.to_string()).collect();
                *enum_name = self.name(&segs, span, true);
                for b in bindings {
                    self.declare(b);
                }
            }
            crate::ast::Pattern::Or(alts) => {
                for alt in alts {
                    self.rewrite_pattern(alt, span);
                }
            }
        }
    }

    fn rewrite_expr(&mut self, e: &mut Expr) {
        let span = e.span;
        match &mut e.kind {
            ExprKind::Var(n) => {
                let segs: Vec<String> = n.split("::").map(|s| s.to_string()).collect();
                *n = self.name(&segs, span, false);
            }
            ExprKind::Call(n, args) => {
                let segs: Vec<String> = n.split("::").map(|s| s.to_string()).collect();
                *n = self.name(&segs, span, false);
                for a in args {
                    self.rewrite_expr(a);
                }
            }
            ExprKind::GenericCall(n, targs, args) => {
                let segs: Vec<String> = n.split("::").map(|s| s.to_string()).collect();
                *n = self.name(&segs, span, false);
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
            ExprKind::ArrayLit(es) => {
                for x in es {
                    self.rewrite_expr(x);
                }
            }
            ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) => {}
        }
    }
}

/// Leaves out the functions of the standard library that the program cannot reach, so that
/// what the library offers costs nothing where it is not used. Types are not known yet: a
/// method counts as used when something calls one of its name.
pub fn prune(program: &mut Program) {
    let std = std_files();
    let library = |span: Span| std.get(span.file as usize).copied().unwrap_or(false);
    let method_key = |ty: &Type, f: &FnDecl| match f.params.first() {
        Some((n, _)) if n == "self" => format!(".{}", f.name),
        _ => match ty {
            Type::Named(n) | Type::App(n, _) => format!("{}::{}", n, f.name),
            t => format!("{}::{}", t, f.name),
        },
    };
    // Everything the program itself has counts as used, and so do implementations of traits.
    let mut waiting: HashMap<String, Vec<&FnDecl>> = HashMap::new();
    let mut open: Vec<&FnDecl> = Vec::new();
    let mut names: Vec<String> = Vec::new();
    for item in &program.items {
        match item {
            Item::Fn(f) if library(f.span) => waiting.entry(f.name.clone()).or_default().push(f),
            Item::Fn(f) => open.push(f),
            Item::Impl { trait_name: None, ty, methods, span, .. } if library(*span) => {
                methods.iter().for_each(|f| waiting.entry(method_key(ty, f)).or_default().push(f));
            }
            Item::Impl { methods, .. } => open.extend(methods),
            Item::Trait(t) => t.methods.iter().filter_map(|m| m.default.as_ref()).for_each(|b| uses_block(b, &mut names)),
            Item::Const(c) => uses_expr(&c.value, &mut names),
            _ => {}
        }
    }
    while !open.is_empty() || !names.is_empty() {
        if let Some(f) = open.pop() {
            f.requires.iter().chain(&f.ensures).chain(&f.decreases).for_each(|e| uses_expr(e, &mut names));
            uses_block(&f.body, &mut names);
        }
        for name in names.drain(..) {
            open.extend(waiting.remove(&name).unwrap_or_default());
        }
    }
    let unused: HashSet<String> = waiting.into_keys().collect();
    program.items.retain_mut(|item| match item {
        Item::Fn(f) => !library(f.span) || !unused.contains(&f.name),
        Item::Impl { trait_name: None, ty, methods, span, .. } if library(*span) => {
            methods.retain(|f| !unused.contains(&method_key(ty, f)));
            true
        }
        _ => true,
    });
}

/// The functions that a block mentions, methods as `.name`.
fn uses_block(b: &Block, out: &mut Vec<String>) {
    for s in &b.stmts {
        crate::range::stmt_exprs(s).into_iter().for_each(|e| uses_expr(e, out));
        match &s.kind {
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
        ExprKind::Var(n) | ExprKind::Call(n, _) | ExprKind::GenericCall(n, ..) => out.push(n.clone()),
        ExprKind::MethodCall(_, m, _) => out.push(format!(".{}", m)),
        ExprKind::Closure(c) => uses_block(&c.body, out),
        ExprKind::Value(b) => uses_block(b, out),
        _ => {}
    }
    e.children().into_iter().for_each(|x| uses_expr(x, out));
}
