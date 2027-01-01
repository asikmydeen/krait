//! Optional reuse of local passing test verdicts for deterministic scalar Saanru.
//! Type checking, contract checking and evidence are independent of these records.
//! Any construct outside the allowlist executes normally.

use crate::ast::{Block, Expr, ExprKind, FnDecl, Item, Program, StmtKind, Type};
use crate::{cache, check::Checked, link::Linked, lock::sha256};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

fn scalar(t: &Type) -> bool {
    t.is_integer() || matches!(t, Type::Bool | Type::Unit)
}

struct Dependencies<'a> {
    functions: HashMap<&'a str, &'a FnDecl>,
    checked: &'a Checked,
    // A failed or cyclic lookup is ineligible. A successful digest covers the resolved callees.
    fingerprints: HashMap<String, Option<String>>,
}

impl Dependencies<'_> {
    fn function(&mut self, name: &str, depth: usize) -> Option<String> {
        if let Some(key) = self.fingerprints.get(name) { return key.clone(); }
        if depth > 64 { return None; }
        let f = *self.functions.get(name)?;
        self.fingerprints.insert(name.to_owned(), None);
        if f.is_extern || f.foreign.is_some() || f.is_async || !scalar(&f.ret) || !f.params.iter().all(|(_, t)| scalar(t)) {
            return None;
        }
        let mut reads = BTreeMap::new();
        let locals: HashSet<_> = f.params.iter().map(|(n, _)| n.clone()).collect();
        for e in f.requires.iter().chain(&f.decreases) {
            self.expr(e, &locals, &mut reads, depth)?;
        }
        if !f.ensures.is_empty() {
            let mut post = locals.clone();
            post.insert("result".to_string());
            for e in &f.ensures { self.expr(e, &post, &mut reads, depth)?; }
        }
        self.block(&f.body, locals, &mut reads, depth)?;
        // Debug includes the entire checked function and spans. Unrelated movements of
        // line numbers may cost a hit. This representation is scoped to this compiler binary.
        let key = sha256(format!("{f:?} {reads:?}").as_bytes());
        self.fingerprints.insert(name.to_owned(), Some(key.clone()));
        Some(key)
    }

    fn block(&mut self, b: &Block, mut locals: HashSet<String>, reads: &mut BTreeMap<String, String>, depth: usize) -> Option<()> {
        for s in &b.stmts {
            match &s.kind {
                StmtKind::Let { name, init, ty, .. } if ty.as_ref().is_none_or(scalar) => {
                    self.expr(init, &locals, reads, depth)?;
                    locals.insert(name.clone());
                }
                StmtKind::Assign { target, value } if matches!(&target.kind, ExprKind::Var(n) if locals.contains(n)) => {
                    self.expr(value, &locals, reads, depth)?;
                }
                StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => self.expr(e, &locals, reads, depth)?,
                StmtKind::Break | StmtKind::Continue | StmtKind::Return(None) => {}
                StmtKind::If { cond, then_block, else_block } => {
                    self.expr(cond, &locals, reads, depth)?;
                    self.block(then_block, locals.clone(), reads, depth)?;
                    if let Some(other) = else_block { self.block(other, locals.clone(), reads, depth)?; }
                }
                StmtKind::While { cond, invariants, decreases, body } => {
                    for e in std::iter::once(cond).chain(invariants).chain(decreases) {
                        self.expr(e, &locals, reads, depth)?;
                    }
                    self.block(body, locals.clone(), reads, depth)?;
                }
                StmtKind::Block(b) => self.block(b, locals.clone(), reads, depth)?,
                _ => return None,
            }
        }
        Some(())
    }

    fn expr(&mut self, e: &Expr, locals: &HashSet<String>, reads: &mut BTreeMap<String, String>, depth: usize) -> Option<()> {
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Bool(_) | ExprKind::Str(_) => {}
            ExprKind::Var(n) if locals.contains(n) => {}
            ExprKind::Var(n) => {
                let (ty, value) = self.checked.consts.get(n)?;
                if !scalar(ty) { return None; }
                reads.insert(format!("const {n}"), format!("{ty:?} {value:?}"));
            }
            ExprKind::Unary(_, _) | ExprKind::Binary(_, _, _) => {}
            ExprKind::Cast(_, t) | ExprKind::Check(_, t) if scalar(t) => {}
            ExprKind::TupleLit(items) if items.is_empty() => {}
            ExprKind::Call(name, _) if !locals.contains(name) => {
                if self.functions.contains_key(name.as_str()) {
                    reads.insert(name.clone(), self.function(name, depth + 1)?);
                } else if name != "assert" {
                    return None;
                }
            }
            ExprKind::Value(b) => return self.block(b, locals.clone(), reads, depth),
            _ => return None,
        }
        for child in e.children() { self.expr(child, locals, reads, depth)?; }
        Some(())
    }
}

/// A local test cache is an optimization requested by the developer. Records are
/// scoped by project, compiler contents, backend and resolved test implementation.
/// They never enter the checker or get published as evidence.
/// `native` is what a native program is linked with. The files that the linker reads for that are not known yet:
/// `runtime/test_cache.c` compares them.
pub fn records(file: &str, program: &Program, checked: &Checked, names: &[String], native: Option<&Linked>) -> Vec<Option<String>> {
    let prepare = || -> Option<(PathBuf, String)> {
        let root = cache::root()?;
        let dir = std::path::absolute(root).ok()?.join("test-verdicts-v1");
        let exe = std::env::current_exe().ok()?;
        let compiler = sha256(&std::fs::read(exe).ok()?);
        let project = Path::new(file).canonicalize().ok()?;
        let mut identity = format!("{compiler} {project:?} native={}", native.is_some());
        if let Some(linked) = native {
            // Include environments that alter native translation. Custom build flags
            // are handled by executing the selected tests normally.
            for n in ["CC", "CPATH", "C_INCLUDE_PATH", "LIBRARY_PATH", "SDKROOT", "DEVELOPER_DIR",
                      "MACOSX_DEPLOYMENT_TARGET", "DYLD_INSERT_LIBRARIES", "LD_PRELOAD"] {
                if std::env::var_os(n).is_some_and(|v| !v.is_empty()) { return None; }
            }
            let cc = crate::cc::compiler().ok()?;
            identity.push_str(&crate::cc::fingerprint(&cc)?);
            identity.push_str(&cache::parts_recipe(crate::parts::asked()));
            if !linked.is_empty() { identity.push_str(&format!(" {linked:?}")); }
        }
        cache::private_dir(&dir).ok()?;
        prune(&dir);
        Some((dir, identity))
    };
    let Some((dir, identity)) = prepare() else { return vec![None; names.len()] };
    let functions = program.items.iter().filter_map(|i| match i { Item::Fn(f) => Some((f.name.as_str(), f)), _ => None }).collect();
    let mut deps = Dependencies { functions, checked, fingerprints: HashMap::new() };
    names.iter().map(|n| {
        let closure = deps.function(n, 0)?;
        let key = sha256(format!("{identity} {closure}").as_bytes());
        dir.join(key).to_str().map(str::to_owned)
    }).collect()
}

/// A test has another record after each change above it, so the oldest go when there are many.
fn prune(dir: &Path) {
    const KEEP: usize = 4096;
    let Ok(all) = std::fs::read_dir(dir) else { return };
    let mut all: Vec<PathBuf> = all.flatten().map(|e| e.path()).collect();
    if all.len() < 2 * KEEP { return; }
    all.sort_by_cached_key(|p| p.metadata().and_then(|m| m.modified()).ok());
    all[..all.len() - KEEP].iter().for_each(|p| { let _ = std::fs::remove_file(p); });
}

pub fn hit(path: &str) -> bool {
    use std::io::Read;
    let path = Path::new(path);
    let (Some(key), Ok(mut file)) = (path.file_name(), std::fs::File::open(path)) else { return false };
    let mut data = [0; 64];
    let mut extra = [0];
    file.read_exact(&mut data).is_ok() && data == key.as_encoded_bytes() && matches!(file.read(&mut extra), Ok(0))
}

pub fn passed(path: &str) {
    use std::io::Write;
    let path = Path::new(path);
    if let Some(key) = path.file_name() {
        let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
        let Ok(mut file) = std::fs::File::create_new(&tmp) else { return };
        let complete = file.write_all(key.as_encoded_bytes()).is_ok();
        drop(file);
        if complete { let _ = std::fs::rename(&tmp, path); }
        let _ = std::fs::remove_file(tmp);
    }
}
