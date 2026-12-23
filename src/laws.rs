//! Strict project laws are checked Krait functions in the root module.
use crate::ast::{
    BinOp, Block, Expr, ExprKind as E, FnDecl, Item, Span, StmtKind as S, Type, UnOp,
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
            for (i, (name, _)) in f.params.iter().enumerate() {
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

// The audit rejects recursive call cycles. Calls here take only scalars.
fn finite_expr(e: &Expr, functions: &Functions) -> Result<(), Span> {
    match &e.kind {
        E::Int(_) | E::Bool(_) | E::Var(_) | E::Unary(..) | E::Binary(..) => (),
        E::Call(n, _) if functions.contains_key(n.as_str()) => (),
        _ => return Err(e.span),
    }
    for child in e.children() {
        finite_expr(child, functions)?;
    }
    Ok(())
}

fn finite_block(block: &Block, functions: &Functions) -> Result<(), Span> {
    for (index, stmt) in block.stmts.iter().enumerate() {
        match &stmt.kind {
            S::Let { init, .. } | S::Return(Some(init)) | S::Expr(init) => {
                finite_expr(init, functions)?
            }
            S::Return(None) => (),
            S::Block(b) => finite_block(b, functions)?,
            S::While {
                cond,
                invariants,
                body,
            } => {
                // The guarded distance to a fixed bound is a natural number.
                // Only the last statement can change it. No aliases, implicit
                // float steps, rebinding, continue or jumps past the update.
                let E::Binary(cmp, left, right) = &cond.kind else {
                    return Err(cond.span);
                };
                let (E::Var(counter), E::Int(_)) = (&left.kind, &right.kind) else {
                    return Err(cond.span);
                };
                let update = match cmp {
                    BinOp::Gt => BinOp::Sub,
                    BinOp::Lt => BinOp::Add,
                    _ => return Err(cond.span),
                };
                let decl = block.stmts[..index]
                    .iter()
                    .rev()
                    .find_map(|s| match &s.kind {
                        S::Let {
                            name, ty, mutable, ..
                        } if name == counter => Some(*mutable && *ty == Some(Type::I64)),
                        _ => None,
                    });
                if decl != Some(true) {
                    return Err(cond.span);
                }
                for inv in invariants {
                    finite_expr(inv, functions)?;
                }
                let Some((last, steps)) = body.stmts.split_last() else {
                    return Err(body.span);
                };
                for step in steps {
                    match &step.kind {
                        S::Expr(e) => finite_expr(e, functions)?,
                        S::Let {
                            name,
                            mutable: false,
                            init,
                            ..
                        } if name != counter => finite_expr(init, functions)?,
                        _ => return Err(step.span),
                    }
                }
                let S::Assign { target, value } = &last.kind else {
                    return Err(last.span);
                };
                let E::Binary(op, a, b) = &value.kind else {
                    return Err(value.span);
                };
                if *op != update
                    || !matches!(&target.kind,E::Var(n) if n==counter)
                    || !matches!(&a.kind,E::Var(n) if n==counter)
                    || !matches!(b.kind, E::Int(1))
                {
                    return Err(last.span);
                }
            }
            S::If {
                cond,
                then_block,
                else_block,
            } => {
                finite_expr(cond, functions)?;
                finite_block(then_block, functions)?;
                if let Some(b) = else_block {
                    finite_block(b, functions)?;
                }
            }
            _ => return Err(stmt.span),
        }
    }
    Ok(())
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
                    .any(|(n, t)| *t != Type::I64 || n == "result")
                || f.ensures.is_empty()
            {
                self.error(
                    file,
                    f.span,
                    format!("`{name}` needs an i64 signature and at least one ensures clause"),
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
        for item in &program.items {
            let Item::Fn(f) = item else { continue };
            if f.is_extern
                || f.params
                    .iter()
                    .any(|(_, t)| !matches!(t, Type::I64 | Type::Bool))
                || !matches!(f.ret, Type::I64 | Type::Bool | Type::Unit)
            {
                self.error(
                    file,
                    f.span,
                    format!("unsupported signature or extern `{}`", f.name),
                );
            }
            if let Err(span) = f
                .requires
                .iter()
                .chain(&f.ensures)
                .try_for_each(|e| finite_expr(e, &functions))
                .and_then(|_| finite_block(&f.body, &functions))
            {
                let reason = "unsupported expression or control flow";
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
                for t in a.traps {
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
