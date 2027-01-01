//! What functions with a `ui { }` must not do. Such a function runs as often as the window
//! needs it, and once more for each event, so what it does has to be the same whether that is
//! once or twice.
//!
//! This goes through what they call, from the program as it was checked last. It knows which
//! function each method call runs. A function that is handed on as a value counts as called: `mono.rs`
//! has made it a closure that calls it. So a variable is never a function, whatever its name is.
//! What a function out of a field of the model does is not known, and is not looked at.
//!
//! In the same way it finds what a page of a browser cannot do in a program for one.

use std::collections::{HashMap, HashSet, VecDeque};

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
    /// The function outside of Saanru, or the builtin.
    name: String,
    does: &'static str,
    /// Which function of the program calls that.
    inside: String,
}

/// What is wrong with functions and closures that give a `Ui`, and where.
pub fn of_views(program: &Program, checked: &Checked) -> Vec<(Span, String)> {
    let mut walk = Walk::new(program, checked);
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

/// The functions that `main` leads to. A page gets no others: a file that it shares with its server can have what no
/// page can do.
pub fn reached(program: &Program, checked: &Checked) -> HashSet<String> {
    let walk = Walk::new(program, checked);
    let mut names = HashSet::from(["main".to_string()]);
    walk.from_main(&mut |_, _, g| names.insert(g.name.clone()));
    names
}

/// What a program for a page uses of the network that a page does not have, and where.
pub fn of_pages(program: &Program, checked: &Checked) -> Vec<(Span, String)> {
    let std = crate::loader::std_files();
    let is_std = |f: &FnDecl| std.get(f.span.file as usize).copied().unwrap_or(false);
    let walk = Walk::new(program, checked);
    let mut errors: Vec<(Span, String)> = Vec::new();
    let mut seen = HashSet::from(["main".to_string()]);
    walk.from_main(&mut |f, at, g| {
        if is_std(g) && !is_std(f) {
            if let Some(instead) = walk.beyond_a_page(g) {
                let name = g.name.split('<').next().unwrap_or(&g.name);
                let error = (at, format!("a page of a browser cannot do what `{}` does: {}", name, instead));
                if !errors.contains(&error) { errors.push(error); }
            }
        }
        seen.insert(g.name.clone())
    });
    errors.sort_by_key(|(at, _)| (at.file, at.line, at.col));
    errors
}

/// What to do in place of a function of `net.c` or `tls.c` that no page has.
fn instead(symbol: &str) -> Option<&'static str> {
    Some(match symbol {
        "saanru_net_connect" => "it has no plain sockets; use `std::http::get`, or `std::http::connect` for messages in both directions",
        "saanru_net_listen" | "saanru_net_accept" | "saanru_net_folder" => "it is no server; put that into a program of its own, and ask it from here with `std::http`",
        n if n.starts_with("saanru_net_crowd_") => "it is no server; put that into a program of its own, and ask it from here with `std::http`",
        "saanru_disk_is_mac" => "it has no folders of the user; `std::settings` keeps values in the browser",
        "saanru_app_is_told" => "nobody opens files or links with it, or starts it again; `on_drop` takes files, and the address of the page can say what to show",
        "saanru_follow_start" => "its files are only its own, and nobody else changes them",
        n if n.starts_with("saanru_tls_") => "the browser encrypts by itself and decides whom to trust; use an address that starts with `https://` or `wss://`",
        _ => return None,
    })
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
    fn new(program: &'p Program, checked: &'p Checked) -> Self {
        let fns = program.items.iter().filter_map(|i| if let Item::Fn(f) = i { Some((f.name.as_str(), f)) } else { None }).collect();
        Walk { fns, checked, found: HashMap::new() }
    }

    /// Tells `visit` which function has which other one in it, and where, beginning with `main`. It says
    /// whether that one is to be looked at as well.
    fn from_main(&self, visit: &mut dyn FnMut(&'p FnDecl, Span, &'p FnDecl) -> bool) {
        let Some(main) = self.fns.get("main").copied() else { return };
        let mut todo = vec![main];
        while let Some(f) = todo.pop() {
            let mut calls = Vec::new();
            each_expr(&f.body, &mut |e| calls.extend(self.called(e).into_iter().map(|c| (e.span, c))));
            for c in f.requires.iter().chain(&f.ensures) {
                parts(c, &mut |e| calls.extend(self.called(e).into_iter().map(|c| (e.span, c))));
            }
            for (at, c) in calls {
                if let Called::Fn(g) = c { if visit(f, at, g) { todo.push(g); } }
            }
        }
    }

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

    /// What to do in place of a function of `std` that leads to one that no page has.
    fn beyond_a_page(&self, f: &'p FnDecl) -> Option<&'static str> {
        let mut seen = HashSet::from([f.name.as_str()]);
        let mut todo = VecDeque::from([f]);
        while let Some(f) = todo.pop_front() {
            if f.is_extern {
                match instead(f.c_symbol.as_deref().unwrap_or(&f.name)) {
                    None => continue,
                    found => return found,
                }
            }
            each_expr(&f.body, &mut |e| todo.extend(self.called(e).into_iter().filter_map(|c| if let Called::Fn(g) = c { seen.insert(&g.name).then_some(g) } else { None })));
        }
        None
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
        _ => "is no function of Saanru",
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
        "spawn" | "join" | "thread_await" => "has to do with threads",
        "task_start" | "task_attempt" | "task_finally" => "starts a task",
        "port_new" | "port_send" | "port_take" => "has to do with threads",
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

pub fn each_expr<'e>(b: &'e Block, see: &mut dyn FnMut(&'e Expr)) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => parts(e, see),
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
