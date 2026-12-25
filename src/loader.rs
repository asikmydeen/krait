//! Module loading and name resolution.
//!
//! A crate is the root file plus every file reachable through `mod name;`.
//! Each module's items are renamed to their fully qualified path
//! (`outer::inner::item`) and `use` imports become aliases, so the rest of the
//! compiler only ever sees one flat program.

use crate::ast::*;
use crate::lexer;
use crate::parser::Parser;
use std::collections::{HashMap, HashSet};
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
}

/// `deps` are path dependencies: a `mod name;` that is not found next to the
/// file or in the working directory is looked up as `<dep>/src/lib.kr`.
pub fn load_with_deps(root: &Path, deps: &[(String, PathBuf)]) -> Result<Program, Vec<LoadError>> {
    seen::note(root);
    let src = std::fs::read_to_string(root).map_err(|e| {
        vec![LoadError { file: root.display().to_string(), line: 0, col: 0, msg: format!("cannot read file: {}", e) }]
    })?;
    load_source_with_deps(root, &src, deps)
}

/// Like `load`, but the root file's contents come from memory (an editor
/// buffer). Modules it declares are still read from disk.
pub fn load_source_with_deps(
    root: &Path,
    root_src: &str,
    deps: &[(String, PathBuf)],
) -> Result<Program, Vec<LoadError>> {
    load_overlay(root, root_src, deps, None)
}

/// Check a dependent root against a proposed edit without publishing the edit.
/// The path of the proposed module must already be canonical.
pub fn load_overlay(
    root: &Path,
    root_src: &str,
    deps: &[(String, PathBuf)],
    overlay: Option<(&Path, &str)>,
) -> Result<Program, Vec<LoadError>> {
    let mut errors = Vec::new();
    let mut units: Vec<Unit> = Vec::new();
    let mut seen: HashSet<PathBuf> = HashSet::new();
    let mut queue: Vec<(PathBuf, String)> = vec![(root.to_path_buf(), String::new())];

    while let Some((path, prefix)) = queue.pop() {
        let canonical = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        let replacement = overlay.filter(|(p, _)| *p == canonical);
        if !seen.insert(canonical) {
            continue;
        }
        let src = if path == root {
            root_src.to_string()
        } else if let Some((_, text)) = replacement {
            text.to_string()
        } else {
            match read_module(&path) {
            Ok(s) => s,
            Err(e) => {
                errors.push(LoadError {
                    file: path.display().to_string(),
                    line: 0,
                    col: 0,
                    msg: format!("cannot read file: {}", e),
                });
                continue;
            }
            }
        };
        let file_str = path.display().to_string();
        let toks = match lexer::lex(&src) {
            Ok(mut t) => {
                if path != root {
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

        let dir = path.parent().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."));
        for item in &program.items {
            if let Item::Mod { name, span } = item {
                let child_prefix =
                    if prefix.is_empty() { name.clone() } else { format!("{}::{}", prefix, name) };
                let flat = dir.join(format!("{}.kr", name));
                let nested = dir.join(name).join("mod.kr");
                // Search path: next to the file, then the working directory
                // (so `mod std;` finds ./std/mod.kr from anywhere in a project).
                let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));
                let cwd_flat = cwd.join(format!("{}.kr", name));
                let cwd_nested = cwd.join(name).join("mod.kr");
                let dep = deps.iter().find(|(n, _)| n == name);
                let dep_entry = dep.and_then(|(_, dir)| {
                    [
                        dir.join("src").join("lib.kr"),
                        dir.join("src").join("main.kr"),
                        dir.join("mod.kr"),
                        dir.join(format!("{}.kr", name)),
                    ]
                    .into_iter()
                    .find(|p| seen::exists(p))
                });
                // KRAIT_PATH is a colon-separated list of module roots.
                let path_entry = std::env::var("KRAIT_PATH").ok().and_then(|v| {
                    v.split(':')
                        .flat_map(|d| {
                            let d = PathBuf::from(d);
                            [d.join(format!("{}.kr", name)), d.join(name).join("mod.kr")]
                        })
                        .find(|p| seen::exists(p))
                });
                let bundled = Path::new(BUNDLED).join(name).join("mod.kr");
                let child = if dir.starts_with(BUNDLED) || seen::exists(&flat) {
                    flat
                } else if seen::exists(&nested) {
                    nested
                } else if seen::exists(&cwd_flat) {
                    cwd_flat
                } else if seen::exists(&cwd_nested) {
                    cwd_nested
                } else if let Some(dep) = dep_entry {
                    dep
                } else if let Some(p) = path_entry {
                    p
                } else if read_module(&bundled).is_ok() {
                    // The standard library ships inside the compiler.
                    bundled
                } else {
                    let msg = match dep {
                        Some((_, dir)) => {
                            format!("cannot find module `{}`: krait.toml says it is in `{}`, where there is no `src/lib.kr`", name, dir.display())
                        }
                        None => format!(
                            "cannot find module `{}`: expected `{}` or `{}` (or a dependency named `{}`)",
                            name,
                            flat.display(),
                            nested.display(),
                            name
                        ),
                    };
                    errors.push(LoadError { file: file_str.clone(), line: span.line, col: span.col, msg });
                    continue;
                };
                queue.push((child, child_prefix));
            }
        }
        units.push(Unit { prefix, path, program });
    }

    if !errors.is_empty() {
        return Err(errors);
    }
    resolve(units)
}

struct ModuleInfo {
    prefix: String,
    file: String,
    items: HashMap<String, String>,
    imports: HashMap<String, Vec<String>>,
}

fn resolve(units: Vec<Unit>) -> Result<Program, Vec<LoadError>> {
    let mut errors = Vec::new();
    let mut infos: Vec<ModuleInfo> = Vec::new();
    let mut all_items: HashSet<String> = HashSet::new();

    for unit in &units {
        let mut items = HashMap::new();
        let mut children = HashMap::new();
        for item in &unit.program.items {
            match item {
                Item::Fn(f) => {
                    let mut q = qualify(&unit.prefix, &f.name);
                    // The program's own `min` is another function than the builtin,
                    // which `std` and other modules go on using.
                    if unit.prefix.is_empty() && !f.is_extern && crate::check::is_builtin(&f.name) {
                        q = qualify("self", &f.name);
                    }
                    items.insert(f.name.clone(), q.clone());
                    all_items.insert(q);
                }
                Item::Struct(s) => {
                    let q = qualify(&unit.prefix, &s.name);
                    items.insert(s.name.clone(), q.clone());
                    all_items.insert(q);
                }
                Item::Enum(en) => {
                    let q = qualify(&unit.prefix, &en.name);
                    items.insert(en.name.clone(), q.clone());
                    all_items.insert(q);
                }
                Item::Const(c) => {
                    let q = qualify(&unit.prefix, &c.name);
                    items.insert(c.name.clone(), q.clone());
                    all_items.insert(q);
                }
                Item::Mod { name, .. } => {
                    let child = qualify(&unit.prefix, name);
                    children.insert(name.clone(), child);
                }
                Item::Impl { .. } | Item::Trait(_) => {}
                Item::Use { .. } => {}
            }
        }
        infos.push(ModuleInfo {
            prefix: unit.prefix.clone(),
            file: unit.path.display().to_string(),
            items,
            imports: HashMap::new(),
        });
    }

    // Resolve `use` paths.
    let by_prefix: HashMap<String, usize> = infos.iter().enumerate().map(|(i, m)| (m.prefix.clone(), i)).collect();
    let paths: Vec<(Vec<String>, Span, String)> = units
        .iter()
        .flat_map(|u| {
            u.program.items.iter().filter_map(move |item| match item {
                Item::Use { path, span } => Some((path.clone(), *span, u.prefix.clone())),
                _ => None,
            })
        })
        .collect();
    for (path, span, from) in paths {
        let file = by_prefix.get(&from).map(|i| infos[*i].file.clone()).unwrap_or_default();
        match resolve_path(&all_items, &from, &path) {
            Some(target) => {
                if let Some(i) = by_prefix.get(&from) {
                    infos[*i].imports.insert(path.last().cloned().unwrap_or_default(), vec![target]);
                }
            }
            None => {
                let path = path.join("::");
                let hint = if units.iter().any(|u| u.prefix == path) {
                    format!("; leave it out: `{}::name` works without it", path)
                } else {
                    crate::suggest::elsewhere("use", &path).map_or_else(|| no_path(&units, &path), |h| format!("; {}", h))
                };
                errors.push(LoadError { file, line: span.line, col: span.col, msg: format!("unresolved import `{}`{}", path, hint) })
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
        for i in &infos {
            eprintln!("[loader] module {:?} items={:?} imports={:?}", i.prefix, i.items, i.imports);
        }
    }
    // Twice, since a default can be a type that has defaults itself.
    let mut defaults = Defaults::new();
    for _ in 0..2 {
        let mut known = Defaults::new();
        for (unit, info) in units.iter().zip(infos.iter()) {
            let mut r = Rewriter { info, defaults: &defaults, units: &units, all_items: &all_items, locals: Vec::new(), errors: Vec::new() };
            for item in &unit.program.items {
                let (name, params, types) = match item {
                    Item::Struct(s) => (&s.name, s.type_params.len(), &s.defaults),
                    Item::Enum(e) => (&e.name, e.type_params.len(), &e.defaults),
                    _ => continue,
                };
                if !types.is_empty() {
                    let mut types = types.clone();
                    types.iter_mut().for_each(|t| r.rewrite_type(t));
                    known.insert(info.items[name].clone(), (params, types));
                }
            }
        }
        defaults = known;
    }
    let mut out = Program::default();
    for (unit, info) in units.iter().zip(infos.iter()) {
        let mut r = Rewriter { info, defaults: &defaults, units: &units, all_items: &all_items, locals: Vec::new(), errors: Vec::new() };
        let mut program = unit.program.clone();
        r.rewrite_program(&mut program);
        for e in r.errors {
            errors.push(LoadError { file: info.file.clone(), line: e.0.line, col: e.0.col, msg: e.1 });
        }
        for item in program.items {
            match item {
                Item::Mod { .. } | Item::Use { .. } => {}
                Item::Fn(mut f) => {
                    f.name = info.items.get(&f.name).cloned().unwrap_or(f.name);
                    out.items.push(Item::Fn(f));
                }
                Item::Struct(mut st) => {
                    st.name = info.items.get(&st.name).cloned().unwrap_or(st.name);
                    out.items.push(Item::Struct(st));
                }
                Item::Enum(mut en) => {
                    en.name = info.items.get(&en.name).cloned().unwrap_or(en.name);
                    out.items.push(Item::Enum(en));
                }
                Item::Const(mut c) => {
                    c.name = info.items.get(&c.name).cloned().unwrap_or(c.name);
                    out.items.push(Item::Const(c));
                }
                other @ Item::Impl { .. } => out.items.push(other),
                other @ Item::Trait(_) => out.items.push(other),
            }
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

fn resolve_path(all_items: &HashSet<String>, from: &str, segs: &[String]) -> Option<String> {
    if segs.is_empty() {
        return None;
    }
    let joined = segs.join("::");
    let mut candidates = vec![from.to_string()];
    let mut p = from;
    while let Some((parent, _)) = p.rsplit_once("::") {
        candidates.push(parent.to_string());
        p = parent;
    }
    candidates.push(String::new());
    for base in candidates {
        let cand = if base.is_empty() { joined.clone() } else { format!("{}::{}", base, joined) };
        if all_items.contains(&cand) {
            return Some(cand);
        }
    }
    // `Enum::Variant`: resolve the parent item, then append the rest.
    if segs.len() > 1 {
        if let Some(parent) = resolve_path(all_items, from, &segs[..segs.len() - 1]) {
            return Some(format!("{}::{}", parent, segs[segs.len() - 1]));
        }
    }
    None
}

/// The end of the message for a path that leads nowhere.
fn no_path(units: &[Unit], path: &str) -> String {
    use crate::suggest::{did_you_mean, elsewhere, signature};
    if let Some(hint) = elsewhere("fn", path) {
        return format!("; {}", hint);
    }
    let mut known: Vec<(String, String)> = Vec::new();
    for (unit, item) in units.iter().flat_map(|u| u.program.items.iter().map(move |i| (u, i))) {
        let shown = match item {
            Item::Fn(f) => {
                let generic: Vec<String> = f.type_params.iter().map(|(n, _)| n.clone()).collect();
                (qualify(&unit.prefix, &f.name), signature(&qualify(&unit.prefix, &f.name), &generic, &f.params, &f.ret))
            }
            Item::Struct(StructDecl { name, .. }) | Item::Enum(EnumDecl { name, .. }) | Item::Const(ConstDecl { name, .. }) => {
                (qualify(&unit.prefix, name), qualify(&unit.prefix, name))
            }
            _ => continue,
        };
        known.push(shown);
    }
    let has_std = units.iter().any(|u| u.prefix == "std");
    let (of, own) = path.rsplit_once("::").unwrap_or(("", path));
    // `Vec::new` without an import of `Vec`.
    let std_type = ["vec::Vec", "map::Map", "set::Set", "result::Maybe", "result::Result"].into_iter().find(|t| t.ends_with(&format!("::{}", of)));
    let import = known.iter().map(|(n, _)| n.as_str()).find(|n| n.ends_with(&format!("::{}", of)));
    match (import, std_type) {
        (Some(full), _) => return format!("; add `use {};`", full),
        (None, Some(t)) => return format!("; add `use std::{};`, and `mod std;` to the file with `main`", t),
        _ => {}
    }
    if path.starts_with("std::") && !has_std {
        return "; add `mod std;` to the file with `main`".to_string();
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
    info: &'a ModuleInfo,
    defaults: &'a Defaults,
    units: &'a [Unit],
    all_items: &'a HashSet<String>,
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
        if segs.len() == 1 {
            let n = &segs[0];
            if !type_position && self.is_local(n) {
                return n.clone();
            }
            if let Some(q) = self.info.items.get(n) {
                return q.clone();
            }
            if let Some(target) = self.info.imports.get(n) {
                return target.join("::");
            }
            return n.clone();
        }
        // The head of a path may be an imported name: `use m::E;` then E::V.
        let mut candidates: Vec<Vec<String>> = vec![segs.to_vec()];
        if let Some(target) = self.info.imports.get(&segs[0]) {
            let mut expanded = target.clone();
            expanded.extend_from_slice(&segs[1..]);
            candidates.push(expanded);
        }
        for candidate in candidates {
            if let Some(q) = resolve_path(self.all_items, &self.info.prefix, &candidate) {
                return q;
            }
        }
        let path = segs.join("::");
        self.errors.push((span, format!("unresolved path `{}`{}", path, no_path(self.units, &path))));
        path
    }

    fn rewrite_program(&mut self, program: &mut Program) {
        for item in &mut program.items {
            match item {
                Item::Fn(f) => {
                    self.locals.clear();
                    self.push();
                    for (p, _) in &mut f.params {
                        self.declare(p);
                    }
                    for t in f.params.iter_mut().map(|(_, t)| t) {
                        self.rewrite_type(t);
                    }
                    self.rewrite_type(&mut f.ret);
                    for c in f.requires.iter_mut().chain(f.ensures.iter_mut()).chain(f.decreases.iter_mut()) {
                        self.rewrite_expr(c);
                    }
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
                    }
                }
                Item::Const(c) => {
                    self.locals.clear();
                    self.push();
                    self.rewrite_type(&mut c.ty);
                    self.rewrite_expr(&mut c.value);
                    self.pop();
                }
                Item::Impl { ty, methods, .. } => {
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
                        for c in m.requires.iter_mut().chain(m.ensures.iter_mut()).chain(m.decreases.iter_mut()) {
                            self.rewrite_expr(c);
                        }
                        self.rewrite_block(&mut m.body);
                        self.pop();
                    }
                }
                Item::Mod { .. } | Item::Use { .. } => {}
            }
        }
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
                let segs: Vec<String> = name.split("::").map(|s| s.to_string()).collect();
                *name = self.name(&segs, Span::default(), true);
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
            ExprKind::Unary(_, x) | ExprKind::Cast(x, _) | ExprKind::Check(x, _) | ExprKind::ArrayRepeat(x, _) | ExprKind::Try(x) => self.rewrite_expr(x),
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
