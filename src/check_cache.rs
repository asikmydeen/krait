//! Ordinary successful CLI checks with no contract reports. The record contains the source
//! observations, a function count and eligible single-function module signatures. A changed
//! closed scalar body gets its own fresh check. No proof, policy decision or diagnostic is replayed.
use crate::ast::{Expr, ExprKind, FnDecl, Item, Program, StmtKind, Type};
use crate::{cache, lock::sha256, watch};
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

pub struct Entry(PathBuf);

impl Entry {
    // Bind the record to this compiler, configuration and project, so a record
    // displaced from another key cannot answer for this entry.
    fn checksum(&self, body: &str) -> Option<String> {
        let mut digest = crate::lock::Sha256::new();
        digest.update(self.0.file_name()?.as_encoded_bytes());
        digest.update(body.as_bytes());
        Some(digest.finish())
    }

    pub fn for_file(file: &str, need_main: bool) -> Option<Self> {
        if cfg!(not(unix)) || Path::new(file).starts_with(crate::loader::BUNDLED)
            || ["SAANRU_DEBUG", "SAANRU_WILD_GUESSES", "SAANRU_SMT"].iter().any(|v| std::env::var_os(v).is_some()) {
            return None;
        }
        let exe = std::env::current_exe().ok()?;
        let id = crate::cc::file_identity(&exe)?;
        let cwd = std::env::current_dir().ok()?;
        let solver_available = crate::range::has_solver();
        let key = sha256(format!("v2 {id} {cwd:?} {file:?} {need_main} {solver_available} {:?}", std::env::var_os("SAANRU_PATH")).as_bytes());
        Some(Self(cache::root()?.join("plain-check-v1").join(key)))
    }

    pub fn hit(&self) -> Option<usize> {
        let mut text = String::new();
        if !self.0.is_file() { return None; }
        let f = fs::File::open(&self.0).ok()?;
        if f.metadata().ok()?.len() > 1024 * 1024 { return None; }
        f.take(1024 * 1024 + 1).read_to_string(&mut text).ok()?;
        let (seal, body) = text.split_once('\n')?;
        if text.len() > 1024 * 1024 || self.checksum(body)? != seal { return None; }
        let (count, inputs) = body.split_once('\n')?;
        if inputs.is_empty() { return None; }
        let mut changed = None;
        for line in inputs.lines() {
            let mut fields = line.splitn(3, '\t');
            let (digest, leaf, path) = (fields.next()?, fields.next()?, Path::new(fields.next()?));
            if watch::current_digest(path)? != digest {
                if changed.is_some() || leaf == "-" { return None; }
                changed = Some((line, leaf, path));
            }
        }
        if let Some((line, leaf, path)) = changed {
            if path.file_stem().is_some_and(crate::loader::may_be_std) { return None; }
            let (target, source, digest) = watch::leaf_input(path)?;
            if !recheck_leaf(path, &target, &source, leaf) { return None; }
            let (_, rest) = line.split_once('\t')?;
            let mut updated = String::new();
            for record in body.lines() {
                if record == line { updated.push_str(&format!("{digest}\t{rest}")); }
                else { updated.push_str(record); }
                updated.push('\n');
            }
            self.write(&updated);
        }
        count.parse().ok()
    }

    pub fn save(&self, count: usize) {
        let Some(inputs) = watch::observations() else { return };
        let Some(dir) = self.0.parent() else { return };
        if cache::private_dir(dir).is_err() { return; }
        if !self.0.exists() {
            let Ok(all) = fs::read_dir(dir) else { return };
            let mut all: Vec<_> = all.flatten().filter(|e| e.file_name().to_str()
                .is_some_and(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))).collect();
            if all.len() >= 256 {
                all.sort_by_cached_key(|e| e.metadata().and_then(|m| m.modified()).ok());
                for old in &all[..all.len() - 192] { let _ = fs::remove_file(old.path()); }
            }
        }
        self.write(&format!("{count}\n{inputs}"));
    }

    fn write(&self, body: &str) {
        let tmp = self.0.with_extension(format!("{}.tmp", std::process::id()));
        let Some(sum) = self.checksum(body) else { return };
        let Ok(mut file) = fs::File::create_new(&tmp) else { return };
        let done = writeln!(file, "{sum}").and_then(|_| file.write_all(body.as_bytes()));
        drop(file);
        if done.is_ok() { let _ = fs::rename(&tmp, &self.0); }
        let _ = fs::remove_file(tmp);
    }
}

/// A changed leaf cannot affect its callers' checking in this subset. All modules contain
/// only scalar free functions and module declarations. Bodies have no contracts, loops,
/// borrowing, type inference across functions, assertions, or calls through values.
pub fn mark_leaves<'a>(modules: impl Iterator<Item = (&'a Path, &'a Program)> + Clone) {
    let declarations: usize = modules.clone().map(|(_, p)| p.items.len()).sum();
    // Small programs cost less to recheck than to index for body edits.
    if declarations < 64 || modules.clone().any(|(_, p)| p.foreign || p.ui || p.items.iter().any(|i| match i {
        Item::Mod { .. } => false,
        Item::Fn(f) => !scalar_function(f, false),
        _ => true,
    })) { return; }
    for (path, program) in modules {
        if let [Item::Fn(f)] = program.items.as_slice() {
            if scalar_function(f, true) { watch::mark_leaf(path, &signature(f)); }
        }
    }
}

fn scalar_function(f: &FnDecl, closed: bool) -> bool {
    fn scalar(t: &Type) -> bool { t.is_integer() || *t == Type::Bool }
    fn expr(e: &Expr, f: &FnDecl, closed: bool) -> bool {
        match &e.kind {
            ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Bool(_) => true,
            ExprKind::Var(n) => !closed || f.params.iter().any(|(name, _)| name == n),
            ExprKind::Unary(_, x) => expr(x, f, closed),
            ExprKind::Binary(_, l, r) => expr(l, f, closed) && expr(r, f, closed),
            ExprKind::Call(n, args) if !closed && !crate::check::is_builtin(n) => args.iter().all(|a| expr(a, f, false)),
            _ => false,
        }
    }
    if f.is_async || f.is_extern || f.c_symbol.is_some() || f.foreign.is_some() || !f.type_params.is_empty()
        || !f.requires.is_empty() || !f.ensures.is_empty() || !f.decreases.is_empty()
        || f.refined_result || !f.refined_params.is_empty() || !f.params.iter().all(|(_, t)| scalar(t))
        || !scalar(&f.ret) && (closed || f.ret != Type::Unit) { return false; }
    if closed {
        return f.name != "main" && !f.name.starts_with("test_")
            && matches!(&f.body.stmts[..], [s] if matches!(&s.kind, StmtKind::Return(Some(e)) if expr(e, f, true)));
    }
    f.body.stmts.iter().all(|s| match &s.kind {
        StmtKind::Return(Some(e)) | StmtKind::Expr(e) => expr(e, f, false),
        StmtKind::Let { ty, init, .. } => ty.as_ref().is_none_or(scalar) && expr(init, f, false),
        StmtKind::Return(None) => true,
        _ => false,
    })
}

fn signature(f: &FnDecl) -> String { format!("{:?} {:?} {:?}", f.name, f.params, f.ret) }

pub fn leaf_key(target: &Path, signature: &str) -> String {
    sha256(format!("{target:?} {signature}").as_bytes())
}

fn recheck_leaf(path: &Path, target: &Path, src: &str, expected: &str) -> bool {
    // Parse the entire edited module before accepting it as the same closed function.
    // Never infer this from string comparisons or cached body types. A failure goes back
    // through the original project's resolver and checker for exact diagnostics.
    let Ok(tokens) = crate::lexer::lex(src) else { return false };
    let Ok(mut program) = crate::parser::Parser::new(tokens).parse_program() else { return false };
    if program.ui || !program.doc.is_empty() { return false; }
    let [Item::Fn(f)] = program.items.as_slice() else { return false };
    if !scalar_function(f, true) || leaf_key(target, &signature(f)) != expected { return false; }
    let Some(file) = path.to_str() else { return false };
    // Preserve the original function header. With no calls, globals, effects, or
    // ownership-bearing shapes, only its scalar parameters can affect this check.
    program.items.push(Item::Fn(crate::empty_main()));
    crate::finish(file, program, &mut crate::Timings::default())
        .is_ok_and(|c| c.checked.reports.is_empty() && !crate::range::used_solver())
}
