//! Strict project laws are checked Krait functions in the root module.
use crate::ast::{
    BinOp, Block, Expr, ExprKind as E, FnDecl, Item, Program, Span, Stmt, StmtKind as S, Type, UnOp,
};
use crate::lsp::{self, Json};
use crate::{audit_program, evidence, ContractStatus};
use std::collections::HashMap;
use std::process::ExitCode;

const USAGE: &str =
    "krait laws [LAWS.kr] --require NAME[,NAME...] [--verify evidence.json] [--json]";

struct Options<'a> {
    file: &'a str,
    names: Vec<&'a str>,
    verify: Option<&'a str>,
}

fn options(args: &[String]) -> Option<Options<'_>> {
    let mut file = None;
    let mut verify = None;
    let mut names = Vec::new();
    let mut args = args.iter().map(String::as_str);
    while let Some(arg) = args.next() {
        match arg {
            "--json" => (),
            "--require" => {
                for name in args.next()?.split(',') {
                    if name.is_empty() || name.starts_with('-') || names.contains(&name) {
                        return None;
                    }
                    names.push(name);
                }
            }
            "--verify" if verify.is_none() => {
                verify = Some(args.next().filter(|p| !p.starts_with('-'))?)
            }
            p if !p.starts_with('-') && file.is_none() => file = Some(p),
            _ => return None,
        }
    }
    (!names.is_empty()).then_some(Options {
        file: file.unwrap_or("LAWS.kr"),
        names,
        verify,
    })
}

// Evaluate only a small, checked i64 fragment. A failed search rejects a law.
// These witnesses never provide evidence for the universal proof.
fn integer(e: &Expr, env: &HashMap<&str, i64>) -> Option<i64> {
    match &e.kind {
        E::Int(n) => i64::try_from(*n).ok(),
        E::Var(n) => env.get(n.as_str()).copied(),
        E::Unary(UnOp::Neg, a) => integer(a, env)?.checked_neg(),
        E::Binary(op, a, b) => {
            let (x, y) = (integer(a, env)?, integer(b, env)?);
            match op {
                BinOp::Add => x.checked_add(y),
                BinOp::Sub => x.checked_sub(y),
                BinOp::Mul => x.checked_mul(y),
                _ => None,
            }
        }
        _ => None,
    }
}

fn holds(e: &Expr, env: &HashMap<&str, i64>) -> Option<bool> {
    match &e.kind {
        E::Bool(b) => Some(*b),
        E::Unary(UnOp::Not, a) => Some(!holds(a, env)?),
        E::Binary(BinOp::And, a, b) => Some(holds(a, env)? && holds(b, env)?),
        E::Binary(BinOp::Or, a, b) => Some(holds(a, env)? || holds(b, env)?),
        E::Binary(op, a, b) => {
            let (x, y) = (integer(a, env)?, integer(b, env)?);
            Some(match op {
                BinOp::Eq => x == y,
                BinOp::Ne => x != y,
                BinOp::Gt => x > y,
                BinOp::Ge => x >= y,
                BinOp::Lt => x < y,
                BinOp::Le => x <= y,
                _ => return None,
            })
        }
        _ => None,
    }
}

fn nonvacuous(f: &FnDecl, claim: &Expr) -> bool {
    let samples = [0, 1, -1, 2, -2, 10, 100, i64::MIN, i64::MAX];
    let mut env = HashMap::new();
    samples.iter().any(|&base| {
        for step in [0, 1, -1] {
            env.clear();
            for (i, (name, _)) in f.params.iter().enumerate().filter(|(_, (_, t))| *t == Type::I64) {
                env.insert(name.as_str(), base.saturating_add(step * i as i64));
            }
            if f.requires.iter().all(|r| holds(r, &env) == Some(true))
                && samples.iter().any(|&value| {
                    env.insert("result", value);
                    holds(claim, &env) == Some(false)
                })
            {
                return true;
            }
        }
        false
    })
}

type Functions<'a> = HashMap<&'a str, &'a FnDecl>;

fn target<'a>(f: &'a FnDecl, functions: &Functions) -> Option<&'a str> {
    let [stmt] = f.body.stmts.as_slice() else {
        return None;
    };
    let S::Return(Some(expr)) = &stmt.kind else {
        return None;
    };
    let E::Call(name, args) = &expr.kind else {
        return None;
    };
    let callee = functions.get(name.as_str())?;
    (callee.span.file != 0
        && !callee.is_extern
        && args.len() == f.params.len()
        && args
            .iter()
            .zip(&f.params)
            .all(|(a, (n, _))| matches!(&a.kind,E::Var(v) if v==n)))
    .then_some(name)
}

/// Why everything a law reaches ends. Calls take only scalars, so what can run
/// for ever is recursion and loops. Every function on a cycle of calls needs a
/// `decreases`, and so does a loop that is not plain counting: the assertions
/// made of those have to be proved like everything else.
struct Ends<'a> {
    functions: &'a Functions<'a>,
    checked: &'a crate::check::Checked,
    /// The functions that the one being checked can get back to itself through.
    cycle: std::collections::HashSet<String>,
}

type Unending = (Span, &'static str);
const SHAPE: &str = "unsupported expression or control flow";

impl Ends<'_> {
    fn function(&self, f: &FnDecl) -> Result<(), Unending> {
        if !self.cycle.is_empty() && f.decreases.is_empty() && !self.takes_apart(f) {
            return Err((f.span, "recursion without `decreases`, and not on a part of the same argument in every call"));
        }
        for c in f.requires.iter().chain(&f.ensures) {
            self.expr(c)?;
            // Clauses run as well, and nothing measures the calls in them.
            if calls_any(c, &self.cycle) {
                return Err((c.span, "a contract that takes part in the recursion"));
            }
        }
        self.block(&f.body)
    }

    /// Whether the functions of this recursion hand down one value that gets
    /// smaller. Each has a parameter for it, and every call from one to another
    /// passes something from inside an enum in the argument the caller got, or
    /// that argument itself, but the calls of the second kind never lead back to
    /// where they began. Values are finite, nothing can put one inside itself,
    /// and what a `match` binds is a copy, so that comes to an end.
    fn takes_apart(&self, f: &FnDecl) -> bool {
        if !self.cycle.contains(&f.name) {
            return false;
        }
        let mut group: Vec<&FnDecl> = self.cycle.iter().filter_map(|n| self.functions.get(n.as_str()).copied()).collect();
        group.sort_by(|a, b| a.name.cmp(&b.name));
        let choices: Vec<Vec<usize>> =
            group.iter().map(|f| (0..f.params.len()).filter(|i| is_data(&f.params[*i].1, self.checked)).collect()).collect();
        let all = choices.iter().try_fold(1usize, |n, c| n.checked_mul(c.len())).unwrap_or(usize::MAX);
        if group.len() != self.cycle.len() || all > 4096 {
            return false;
        }
        (0..all).any(|mut k| {
            let mut at = HashMap::new();
            for (f, c) in group.iter().zip(&choices) {
                at.insert(f.name.as_str(), c[k % c.len()]);
                k /= c.len();
            }
            let mut same: HashMap<String, std::collections::HashSet<String>> = HashMap::new();
            group.iter().all(|f| {
                let whole = std::cell::RefCell::new(Default::default());
                let name = f.params[at[f.name.as_str()]].0.clone();
                let ok = Parts { of: f, at: &at, whole: &whole }.block(&f.body, &HashMap::from([(name, false)]));
                same.insert(f.name.clone(), whole.into_inner());
                ok
            }) && group.iter().all(|f| crate::decreases::cycle(&f.name, &same).is_empty())
        })
    }

    fn expr(&self, e: &Expr) -> Result<(), Unending> {
        match &e.kind {
            E::Borrow(_, false) | E::Field(..) | E::TupleLit(_) | E::StructLit(..) => (),
            E::Call(n, _) if self.variant(n) => (),
            E::Int(_) | E::Bool(_) | E::Var(_) | E::Unary(..) | E::Binary(..) => (),
            E::Call(n, _) if self.functions.contains_key(n.as_str()) => (),
            E::Call(n, args) if matches!(n.as_str(), "abs" | "min" | "max" | "assert") => {
                let message = usize::from(n == "assert");
                return args[..args.len() - message].iter().try_for_each(|a| self.expr(a));
            }
            E::Value(b) => return self.block(b),
            _ => return Err((e.span, SHAPE)),
        }
        e.children().into_iter().try_for_each(|x| self.expr(x))
    }

    fn block(&self, block: &Block) -> Result<(), Unending> {
        for (index, stmt) in block.stmts.iter().enumerate() {
            match &stmt.kind {
                S::Let { init: e, .. } | S::Return(Some(e)) | S::Expr(e) | S::Give(e) => self.expr(e)?,
                S::Assign { target, value } if matches!(target.kind, E::Var(_)) => self.expr(value)?,
                S::Return(None) | S::Break | S::Continue => (),
                S::Block(b) => self.block(b)?,
                S::While { cond, invariants, decreases, body } => {
                    if decreases.is_empty() && !counts(cond, body, &block.stmts[..index]) {
                        return Err((cond.span, "a loop that neither counts to a bound nor has `decreases`"));
                    }
                    self.expr(cond)?;
                    invariants.iter().try_for_each(|e| self.expr(e))?;
                    self.block(body)?;
                }
                S::If { cond, then_block, else_block } => {
                    self.expr(cond)?;
                    self.block(then_block)?;
                    if let Some(b) = else_block {
                        self.block(b)?;
                    }
                }
                S::Match { scrutinee, arms } => {
                    self.expr(scrutinee)?;
                    arms.iter().try_for_each(|a| self.block(&a.body))?;
                }
                _ => return Err((stmt.span, SHAPE)),
            }
        }
        Ok(())
    }

    fn variant(&self, name: &str) -> bool {
        name.rsplit_once("::").is_some_and(|(en, v)| self.checked.enums.get(en).is_some_and(|vs| vs.iter().any(|(n, _)| n == v)))
    }
}

/// Whether a `t` is made of integers, booleans, structs and enums only: a value
/// that nothing else shares or changes.
fn is_data(t: &Type, checked: &crate::check::Checked) -> bool {
    fn walk(t: &Type, checked: &crate::check::Checked, seen: &mut Vec<String>) -> bool {
        match t {
            Type::I64 | Type::Bool | Type::Unit => true,
            Type::Tuple(ts) => ts.iter().all(|t| walk(t, checked, seen)),
            Type::Named(n) if seen.contains(n) => true,
            Type::Named(n) => {
                seen.push(n.clone());
                match (checked.enums.get(n), checked.structs.get(n)) {
                    (Some(vs), _) => vs.iter().flat_map(|(_, p)| p).all(|t| walk(t, checked, seen)),
                    (_, Some(fs)) => fs.iter().all(|(_, t)| walk(t, checked, seen)),
                    _ => false,
                }
            }
            _ => false,
        }
    }
    walk(if let Type::Ref(x, false) = t { x } else { t }, checked, &mut Vec::new())
}

/// Finds out where the calls that `of` makes to the functions in `at` take the
/// argument from that has the number given there. Known variables hold (part of)
/// that argument of `of`: true for a part from inside an enum, false for one that
/// may be all of it. `whole` collects who gets one of those.
struct Parts<'a> {
    of: &'a FnDecl,
    at: &'a HashMap<&'a str, usize>,
    whole: &'a std::cell::RefCell<std::collections::HashSet<String>>,
}

type Known = HashMap<String, bool>;

impl Parts<'_> {
    /// What `e` is of the argument, when it is a known variable or a field of one.
    fn part(&self, e: &Expr, known: &Known) -> Option<bool> {
        match &e.kind {
            // A variable that changes could be anything.
            E::Var(n) => known.get(n).copied().filter(|_| !assigns(&self.of.body, n)),
            E::Field(x, _) | E::Borrow(x, false) => self.part(x, known),
            _ => None,
        }
    }

    fn block(&self, b: &Block, known: &Known) -> bool {
        let mut known = known.clone();
        b.stmts.iter().all(|s| match &s.kind {
            S::Let { name, init, .. } => {
                let ok = self.expr(init, &known);
                match self.part(init, &known) {
                    Some(part) => known.insert(name.clone(), part),
                    None => known.remove(name),
                };
                ok
            }
            S::Return(Some(e)) | S::Expr(e) | S::Give(e) => self.expr(e, &known),
            S::Assign { target, value } => self.expr(target, &known) && self.expr(value, &known),
            S::Return(None) | S::Break | S::Continue => true,
            S::Block(b) => self.block(b, &known),
            S::If { cond, then_block, else_block } => {
                self.expr(cond, &known) && self.block(then_block, &known) && else_block.as_ref().map_or(true, |b| self.block(b, &known))
            }
            S::While { cond, invariants, decreases, body } => {
                self.expr(cond, &known) && invariants.iter().chain(decreases).all(|e| self.expr(e, &known)) && self.block(body, &known)
            }
            S::Match { scrutinee, arms } => {
                let part = self.part(scrutinee, &known);
                self.expr(scrutinee, &known)
                    && arms.iter().all(|a| {
                        let mut known = known.clone();
                        for name in a.pattern.binding_names() {
                            match part {
                                Some(_) => known.insert(name.to_string(), true),
                                None => known.remove(name.as_str()),
                            };
                        }
                        self.block(&a.body, &known)
                    })
            }
        })
    }

    fn expr(&self, e: &Expr, known: &Known) -> bool {
        match &e.kind {
            E::Closure(_) => return false,
            E::Value(b) => return self.block(b, known),
            E::Call(n, args) => {
                if let Some(at) = self.at.get(n.as_str()) {
                    match args.get(*at).and_then(|a| self.part(a, known)) {
                        Some(true) => (),
                        Some(false) => {
                            self.whole.borrow_mut().insert(n.clone());
                        }
                        None => return false,
                    }
                }
            }
            _ => (),
        }
        e.children().into_iter().all(|x| self.expr(x, known))
    }
}

/// Whether a loop steps an i64 by one towards a bound that stays, in every pass.
/// The guarded distance is then a natural number that gets smaller.
fn counts(cond: &Expr, body: &Block, before: &[Stmt]) -> bool {
    let E::Binary(cmp, left, right) = &cond.kind else { return false };
    let E::Var(counter) = &left.kind else { return false };
    let step = match cmp {
        BinOp::Lt => BinOp::Add,
        BinOp::Gt => BinOp::Sub,
        _ => return false,
    };
    let declared = |name: &str| {
        before.iter().rev().find_map(|s| match &s.kind {
            S::Let { name: n, ty, mutable, .. } if n == name => Some((ty.clone(), *mutable)),
            _ => None,
        })
    };
    let hidden = crate::range::declared_names(body);
    let stays = match &right.kind {
        E::Int(_) => true,
        E::Var(n) => !hidden.contains(n) && declared(n).is_some_and(|(_, mutable)| !mutable),
        _ => false,
    };
    // A `for` keeps its counter in a variable no program can write.
    let whole = declared(counter).is_some_and(|(ty, mutable)| mutable && (ty == Some(Type::I64) || counter.starts_with("__for")));
    let steps = |s: &Stmt| {
        let S::Assign { target, value } = &s.kind else { return false };
        let E::Binary(op, a, b) = &value.kind else { return false };
        *op == step
            && matches!(&target.kind, E::Var(n) if n == counter)
            && matches!(&a.kind, E::Var(n) if n == counter)
            && matches!(b.kind, E::Int(1))
    };
    let Some(at) = body.stmts.iter().position(steps) else { return false };
    let rest = |s: &[Stmt]| Block { stmts: s.to_vec(), span: body.span };
    let (first, last) = (rest(&body.stmts[..at]), rest(&body.stmts[at + 1..]));
    stays && whole && !hidden.contains(counter) && !assigns(&first, counter) && !assigns(&last, counter) && !skips(&first)
}

fn any_stmt(b: &Block, test: &mut dyn FnMut(&Stmt) -> bool) -> bool {
    let inside = |e: &Expr, test: &mut dyn FnMut(&Stmt) -> bool| e.values().into_iter().any(|b| any_stmt(b, test));
    b.stmts.iter().any(|s| {
        let head = match &s.kind {
            S::If { cond: e, .. } | S::While { cond: e, .. } | S::Match { scrutinee: e, .. } | S::Assign { target: e, .. } => Some(e),
            _ => None,
        };
        test(s)
            || head.is_some_and(|e| inside(e, test))
            || match &s.kind {
                S::If { then_block, else_block, .. } => any_stmt(then_block, test) || else_block.as_ref().is_some_and(|b| any_stmt(b, test)),
                S::While { body, .. } => any_stmt(body, test),
                S::Block(b) => any_stmt(b, test),
                S::Match { arms, .. } => arms.iter().any(|a| any_stmt(&a.body, test)),
                S::Let { init: e, .. } | S::Return(Some(e)) | S::Expr(e) | S::Give(e) | S::Assign { value: e, .. } => {
                    inside(e, test)
                }
                _ => false,
            }
    })
}

fn assigns(b: &Block, name: &str) -> bool {
    any_stmt(b, &mut |s| matches!(&s.kind, S::Assign { target, .. } if crate::check::root_name(&target) == Some(name)))
}

fn skips(b: &Block) -> bool {
    any_stmt(b, &mut |s| matches!(s.kind, S::Continue))
}

fn calls_any(e: &Expr, names: &std::collections::HashSet<String>) -> bool {
    let mut e = e.clone();
    let mut found = false;
    let mut b = Block { stmts: Vec::new(), span: e.span };
    b.stmts.push(Stmt { span: e.span, kind: S::Expr(std::mem::replace(&mut e, Expr { kind: E::Bool(false), span: b.span })) });
    crate::decreases::block(&mut b, &mut |e| found |= matches!(&e.kind, E::Call(n, _) if names.contains(n)));
    found
}

/// Who calls whom, contracts included.
fn call_graph(program: &Program) -> HashMap<String, std::collections::HashSet<String>> {
    let mut graph = HashMap::new();
    for item in &program.items {
        let Item::Fn(f) = item else { continue };
        let mut body = f.body.clone();
        body.stmts.extend(f.requires.iter().chain(&f.ensures).map(|c| Stmt { kind: S::Expr(c.clone()), span: c.span }));
        let mut names = std::collections::HashSet::new();
        crate::decreases::block(&mut body, &mut |e| {
            if let E::Call(n, _) = &e.kind {
                names.insert(n.clone());
            }
        });
        graph.insert(f.name.clone(), names);
    }
    graph
}

struct Law {
    name: String,
    target: Option<String>,
    failure: Option<&'static str>,
}

impl Law {
    fn json(self, accepted: bool) -> Json {
        let status = self
            .failure
            .unwrap_or(if accepted { "proved" } else { "rejected" });
        Json::obj(vec![
            ("name", Json::str(self.name)),
            ("target", self.target.map(Json::str).unwrap_or(Json::Null)),
            ("status", Json::str(status)),
        ])
    }
}

#[derive(Default)]
struct Report {
    errors: Vec<Json>,
    laws: Vec<Law>,
    obligations: Vec<Json>,
}

impl Report {
    fn error(&mut self, file: &str, span: Span, message: impl Into<String>) {
        self.errors.push(Json::obj(vec![
            ("file", Json::str(span.file_name(file))),
            ("line", Json::Num(span.line as f64)),
            ("col", Json::Num(span.col as f64)),
            ("message", Json::str(message)),
        ]));
    }

    fn check(&mut self, opts: Options, edit: Option<(&std::path::Path, &str, &str)>) {
        let file = opts.file;
        let analyzed = if let Some((path, text, _)) = edit {
            crate::loader::seen::note(std::path::Path::new(file));
            let Ok(root) = std::fs::read_to_string(file) else {
                self.error(file, Span::default(), "cannot read project laws");
                return;
            };
            crate::analyze_overlay(file, Some(&root), false, Some((path, text)))
        } else {
            crate::analyze_inner(file, None, false)
        };
        let crate::Compiled { program, checked } = match analyzed {
            Ok(c) => c,
            Err(ds) => {
                for d in ds {
                    self.error(&d.file, Span::new(d.line, d.col), d.msg);
                }
                return;
            }
        };
        let functions: Functions = program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Fn(f) => Some((f.name.as_str(), f)),
                _ => None,
            })
            .collect();
        let mut covered = false;
        for name in opts.names {
            let Some(f) = functions
                .get(name)
                .filter(|f| f.span.file == 0 && !f.is_extern && name != "main")
            else {
                self.error(
                    file,
                    Span::default(),
                    format!("missing required law `{name}`"),
                );
                self.laws.push(Law {
                    name: name.into(),
                    target: None,
                    failure: Some("missing"),
                });
                continue;
            };
            let before = self.errors.len();
            let called = target(f, &functions);
            if let (Some((path, _, symbol)), Some(name)) = (edit, called) {
                if let Some(function) = functions.get(name) {
                    let target = std::path::PathBuf::from(function.span.file_name(file));
                    covered |= name.rsplit("::").next() == Some(symbol)
                        && target.canonicalize().is_ok_and(|p| p == path);
                }
            }
            if called.is_none() {
                let reason =
                    "must return a direct imported call forwarding all parameters in order";
                self.error(file, f.span, format!("`{name}` {reason}"));
            }
            if f.ret != Type::I64
                || f.params
                    .iter()
                    .any(|(n, t)| !is_data(t, &checked) || matches!(t, Type::Bool | Type::Unit) || n == "result")
                || f.ensures.is_empty()
            {
                self.error(
                    file,
                    f.span,
                    format!("`{name}` needs parameters of type i64 or plain data, an i64 result and at least one ensures clause"),
                );
            }
            for c in &f.ensures {
                if !checked
                    .reports
                    .iter()
                    .any(|r| r.fn_name == name && r.kind == "ensures" && r.span == c.span)
                {
                    self.error(
                        file,
                        c.span,
                        format!("missing proof obligation for `{name}`"),
                    );
                }
                if !nonvacuous(f, c) {
                    self.error(
                        file,
                        c.span,
                        format!(
                            "`{name}`: no non-vacuity witness for `{}` under requires",
                            crate::check::expr_source(c)
                        ),
                    );
                }
            }
            self.laws.push(Law {
                name: name.into(),
                target: called.map(str::to_owned),
                failure: (self.errors.len() != before).then_some("invalid"),
            });
        }
        let graph = call_graph(&program);
        let mut measured = std::collections::HashSet::new();
        for item in &program.items {
            let Item::Fn(f) = item else { continue };
            if f.is_extern
                || f.params
                    .iter()
                    .any(|(_, t)| !is_data(t, &checked))
                || matches!(f.ret, Type::Ref(..))
                || !is_data(&f.ret, &checked)
            {
                self.error(
                    file,
                    f.span,
                    format!("unsupported signature or extern `{}`", f.name),
                );
            }
            let ends = Ends { functions: &functions, checked: &checked, cycle: crate::decreases::cycle(&f.name, &graph) };
            let ended = ends.function(f);
            if !ends.cycle.is_empty() && ended.is_ok() {
                measured.insert(f.name.clone());
            }
            if let Err((span, reason)) = ended {
                self.error(
                    file,
                    span,
                    format!("termination not established for `{}`: {reason}", f.name),
                );
            }
        }
        if edit.is_some() && !covered {
            self.error(
                file,
                Span::default(),
                "no required law directly covers the edited function",
            );
        }
        match audit_program(file, &program, &checked) {
            Err(e) => self.error(file, Span::default(), e),
            Ok(a) => {
                // Values are finite, so freeing one ends.
                let freed: std::collections::HashSet<String> = program
                    .items
                    .iter()
                    .filter_map(|i| match i {
                        Item::Struct(s) => Some(format!("freeing `{}`", s.name)),
                        Item::Enum(e) => Some(format!("freeing `{}`", e.name)),
                        _ => None,
                    })
                    .collect();
                // Recursion with a proved measure ends. That the stack is deep
                // enough for it is not among the claims.
                for t in a.traps.into_iter().filter(|t| t.kind != "stack" || !measured.contains(&t.fn_name) && !freed.contains(&t.fn_name)) {
                    self.error(
                        file,
                        t.span,
                        format!("`{}` may trap ({})", t.fn_name, t.kind),
                    );
                }
                for e in a.effects {
                    self.error(
                        file,
                        e.span,
                        format!("`{}` has effect {}", e.fn_name, e.effect),
                    );
                }
            }
        }
        let fresh = evidence::collect(&program, &checked, file);
        for function in entries(&fresh, "functions") {
            for o in entries(function, "obligations") {
                if o.get("status").and_then(Json::as_str) != Some("proved")
                    || entries(o, "parts").is_empty()
                {
                    let at = Span::new(
                        o.get("line").and_then(Json::as_usize).unwrap_or(0),
                        o.get("col").and_then(Json::as_usize).unwrap_or(0),
                    );
                    self.error(
                        o.get("file").and_then(Json::as_str).unwrap_or(file),
                        at,
                        format!(
                            "no replayable proof for {} `{}`",
                            o.get("kind").and_then(Json::as_str).unwrap_or("obligation"),
                            o.get("text").and_then(Json::as_str).unwrap_or("")
                        ),
                    );
                }
            }
        }
        let saved = match opts.verify {
            None => None,
            Some(path) => match std::fs::read_to_string(path)
                .ok()
                .and_then(|s| lsp::parse(&s))
            {
                Some(j) => Some(j),
                None => {
                    self.error(
                        file,
                        Span::default(),
                        format!("cannot read evidence JSON from {path}"),
                    );
                    None
                }
            },
        };
        if saved.as_ref().is_some_and(|j| j != &fresh) {
            self.error(
                file,
                Span::default(),
                "stale evidence: differs from current proof record",
            );
        }
        let replay = evidence::verify(&program, &checked, saved.as_ref().unwrap_or(&fresh));
        let replayed = replay.is_ok();
        if let Err(errors) = replay {
            for e in errors {
                self.error(file, Span::default(), e);
            }
        }
        for r in &checked.reports {
            let status = if r.kind == "requires" {
                "assumed"
            } else if r.status == ContractStatus::Runtime {
                "runtime-checked"
            } else if replayed && !r.id.is_empty() && proved(&fresh, &r.id) {
                "proved"
            } else {
                "unproved"
            };
            if !matches!(status, "proved" | "assumed") {
                self.error(
                    file,
                    r.span,
                    format!("{} {} `{}` is {status}", r.fn_name, r.kind, r.text),
                );
            }
            self.obligations.push(Json::obj(vec![
                ("function", Json::str(&r.fn_name)),
                ("kind", Json::str(r.kind)),
                ("text", Json::str(&r.text)),
                ("id", Json::str(&r.id)),
                ("status", Json::str(status)),
                ("file", Json::str(r.span.file_name(file))),
                ("line", Json::Num(r.span.line as f64)),
                ("col", Json::Num(r.span.col as f64)),
            ]));
        }
    }
}

fn entries<'a>(j: &'a Json, key: &str) -> &'a [Json] {
    match j.get(key) {
        Some(Json::Arr(a)) => a,
        _ => &[],
    }
}

fn proved(j: &Json, id: &str) -> bool {
    entries(j, "functions")
        .iter()
        .flat_map(|f| entries(f, "obligations"))
        .any(|o| {
            o.get("id").and_then(Json::as_str) == Some(id)
                && o.get("status").and_then(Json::as_str) == Some("proved")
                && !entries(o, "parts").is_empty()
        })
}

pub fn check_candidate(
    file: &str,
    required: &str,
    path: &std::path::Path,
    symbol: &str,
    candidate: &str,
) -> Result<(), String> {
    let args = vec![file.to_owned(), "--require".to_owned(), required.to_owned()];
    let opts = options(&args).ok_or("expected a law file and required names")?;
    let mut report = Report::default();
    report.check(opts, Some((path, candidate, symbol)));
    if report.errors.is_empty() {
        Ok(())
    } else {
        Err(lsp::to_string(&Json::Arr(report.errors)))
    }
}

pub fn run(args: &[String]) -> ExitCode {
    let mut report = Report::default();
    let opts = options(args);
    let usage = opts.is_none();
    if let Some(opts) = opts {
        report.check(opts, None);
    } else {
        report.error("", Span::default(), USAGE);
    }
    let ok = report.errors.is_empty();
    if args.iter().any(|a| a == "--json") {
        println!(
            "{}",
            lsp::to_string(&Json::obj(vec![
                ("ok", Json::Bool(ok)),
                (
                    "laws",
                    Json::Arr(report.laws.into_iter().map(|law| law.json(ok)).collect())
                ),
                ("obligations", Json::Arr(report.obligations)),
                ("tested", Json::Arr(vec![])),
                ("errors", Json::Arr(report.errors))
            ]))
        );
    } else {
        for e in report.errors {
            eprintln!(
                "{}:{}:{}: {}",
                e.get("file").and_then(Json::as_str).unwrap_or(""),
                e.get("line").and_then(Json::as_usize).unwrap_or(0),
                e.get("col").and_then(Json::as_usize).unwrap_or(0),
                e.get("message").and_then(Json::as_str).unwrap_or("")
            );
        }
        if ok {
            println!("{} required laws proved", report.laws.len());
        }
    }
    if usage {
        ExitCode::from(2)
    } else if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
