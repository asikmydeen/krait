//! What functions with a `ui { }` must not do. Such a function runs as often as the window
//! needs it, and once more for each event, so what it does has to be the same whether that is
//! once or twice.
//!
//! This goes through what they call, from the program as it was checked last. It knows which
//! function each method call runs. A function that is handed on as a value counts as called: `mono.rs`
//! has made it a closure that calls it. So a variable is never a function, whatever its name is.
//! What a function out of a field of the model does is not known, and is not looked at.

use std::collections::HashMap;

use crate::ast::*;
use crate::check::Checked;

struct Walk<'p> {
    fns: HashMap<&'p str, &'p FnDecl>,
    checked: &'p Checked,
    /// What each function does that it should not, and in which function it is. One that is
    /// being looked at does nothing so far.
    found: HashMap<&'p str, Option<Found>>,
}

#[derive(Clone)]
struct Found {
    /// The function outside of Krait, or the builtin.
    name: String,
    does: &'static str,
    /// Which function of the program calls that.
    inside: String,
}

/// What is wrong with functions and closures that give a `Ui`, and where.
pub fn of_views(program: &Program, checked: &Checked) -> Vec<(Span, String)> {
    let fns = program.items.iter().filter_map(|i| if let Item::Fn(f) = i { Some((f.name.as_str(), f)) } else { None }).collect();
    let mut walk = Walk { fns, checked, found: HashMap::new() };
    let mut errors = Vec::new();
    for item in &program.items {
        let Item::Fn(f) = item else { continue };
        let mut bodies: Vec<(String, &Block)> = Vec::new();
        if gives_ui(&f.params) {
            bodies.push((format!("`{}`", f.name.split('<').next().unwrap_or(&f.name)), &f.body));
        } else {
            each_expr(&f.body, &mut |e| {
                if let ExprKind::Closure(c) = &e.kind {
                    if gives_ui(&c.params) {
                        bodies.push(("this closure".to_string(), &c.body));
                    }
                }
            });
        }
        for (who, body) in bodies {
            let mut calls = Vec::new();
            each_expr(body, &mut |e| calls.extend(walk.called(e).into_iter().map(|c| (e.span, c))));
            for (span, called) in calls {
                let Some(found) = walk.does(called) else { continue };
                let msg = if found.inside.is_empty() {
                    format!("{} shows the model and must not do more, but `{}` {}; do that in `update`", who, found.name, found.does)
                } else {
                    format!("{} shows the model and must not do more, but `{}` {}, which `{}` calls; do that in `update`", who, found.name, found.does, found.inside)
                };
                if !errors.contains(&(span, msg.clone())) {
                    errors.push((span, msg));
                }
            }
        }
    }
    errors
}

/// `ui.rs` has given it a frame.
fn gives_ui(params: &[(String, Type)]) -> bool {
    params.iter().take(2).any(|(n, _)| n == "__ui")
}

enum Called<'p> {
    Fn(&'p FnDecl),
    Builtin(String),
}

impl<'p> Walk<'p> {
    /// The functions that `e` itself runs or hands on.
    fn called(&self, e: &Expr) -> Vec<Called<'p>> {
        let by_name = |n: &str| self.fns.get(n).map(|f| Called::Fn(f));
        match &e.kind {
            ExprKind::Call(n, _) => by_name(n).or_else(|| (crate::check::is_builtin(n) || Lang::of(n).is_some()).then(|| Called::Builtin(n.clone()))).into_iter().collect(),
            ExprKind::MethodCall(_, m, _) => {
                let Some(target) = self.checked.methods.get(&(e as *const Expr as usize)) else { return Vec::new() };
                if let Some(f) = by_name(target) {
                    return vec![f];
                }
                // Through a `dyn`: all that it can be.
                let of = target.strip_suffix(m.as_str()).and_then(|t| t.strip_suffix("::")).unwrap_or_default();
                let types = self.checked.type_traits.iter().filter(|(_, t)| t == of);
                types.filter_map(|(t, _)| by_name(&format!("{}::{}", t, m))).collect()
            }
            _ => Vec::new(),
        }
    }

    fn does(&mut self, called: Called<'p>) -> Option<Found> {
        let f = match called {
            Called::Builtin(name) => return builtin(&name).map(|does| Found { name, does, inside: String::new() }),
            Called::Fn(f) => f,
        };
        if f.is_extern {
            let symbol = f.c_symbol.as_deref().unwrap_or(&f.name);
            let does = effect(crate::audit::effect_of(symbol)?);
            return Some(Found { name: symbol.to_string(), does, inside: String::new() });
        }
        if let Some(known) = self.found.get(f.name.as_str()) {
            return known.clone();
        }
        self.found.insert(&f.name, None);
        let mut calls = Vec::new();
        each_expr(&f.body, &mut |e| calls.extend(self.called(e)));
        for c in f.requires.iter().chain(&f.ensures) {
            parts(c, &mut |e| calls.extend(self.called(e)));
        }
        let found = calls.into_iter().find_map(|c| self.does(c)).map(|mut found| {
            if found.inside.is_empty() {
                found.inside = f.name.clone();
            }
            found
        });
        self.found.insert(&f.name, found.clone());
        found
    }
}

fn effect(name: &str) -> &'static str {
    match name {
        "print" => "prints",
        "input" => "reads the input",
        "files" => "uses files",
        "network" => "uses the network",
        "env" => "reads the environment",
        "process" => "starts a program",
        "threads" => "starts a thread",
        "time" => "goes by the clock",
        "python" => "runs Python",
        "javascript" => "runs JavaScript",
        _ => "is no function of Krait",
    }
}

/// What a builtin does besides computing. One that is new counts until it is known.
fn builtin(name: &str) -> Option<&'static str> {
    Some(match name {
        "print" | "println" => "prints",
        "read_line" | "stdin_read_all" => "reads the input",
        "file_read" | "file_write" | "file_append" | "file_exists" | "file_size" | "is_file" | "is_dir" | "remove_file" | "create_dir" | "list_dir" => "uses files",
        "env" | "arg" | "arg_count" | "process_id" => "reads what the program was started with",
        "exec" | "exec_status" => "starts a program",
        "clock_ms" | "monotonic_ms" => "is different each time",
        "rand_i64" => "is different each time",
        "sleep_ms" => "waits",
        "spawn" | "join" => "has to do with threads",
        "task_start" | "task_attempt" | "task_finally" => "starts a task",
        "buffer_owns" => return None,
        n if crate::codegen_c::is_pure_builtin(n) => return None,
        _ => "does more than compute",
    })
}

/// `e` and all it consists of, also in blocks and closures.
fn parts<'e>(e: &'e Expr, see: &mut dyn FnMut(&'e Expr)) {
    see(e);
    match &e.kind {
        ExprKind::Closure(c) => each_expr(&c.body, see),
        ExprKind::Value(b) => each_expr(b, see),
        _ => e.children().into_iter().for_each(|x| parts(x, see)),
    }
}

fn each_expr<'e>(b: &'e Block, see: &mut dyn FnMut(&'e Expr)) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Return(Some(e)) => parts(e, see),
            StmtKind::Assign { target, value } => {
                parts(target, see);
                parts(value, see);
            }
            StmtKind::If { cond, then_block, else_block } => {
                parts(cond, see);
                each_expr(then_block, see);
                if let Some(b) = else_block {
                    each_expr(b, see);
                }
            }
            StmtKind::While { cond, body, .. } => {
                parts(cond, see);
                each_expr(body, see);
            }
            StmtKind::Block(b) => each_expr(b, see),
            StmtKind::Match { scrutinee, arms } => {
                parts(scrutinee, see);
                arms.iter().for_each(|a| each_expr(&a.body, see));
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}
