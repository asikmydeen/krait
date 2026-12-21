//! `krait fmt`: canonical formatting.
//!
//! The AST has no trivia, so comments are recovered from the source text and
//! re-attached to the next node by line number. Formatting must never change
//! program behaviour: `tests/run.sh` formats every program, rebuilds it and
//! compares its output with the original's.

use crate::ast::*;
use std::fmt::Write;

pub struct Formatter {
    out: String,
    indent: usize,
    comments: Vec<(usize, String)>,
    next_comment: usize,
}

pub fn format_program(program: &Program, source: &str) -> String {
    let mut f = Formatter {
        out: String::new(),
        indent: 0,
        comments: collect_comments(source),
        next_comment: 0,
    };
    for (i, item) in program.items.iter().enumerate() {
        if i > 0 {
            f.out.push('\n');
        }
        f.item(item);
    }
    // Any comment after the last node.
    while f.next_comment < f.comments.len() {
        let (_, text) = f.comments[f.next_comment].clone();
        f.line(&text);
        f.next_comment += 1;
    }
    let mut out = f.out;
    while out.ends_with('\n') {
        out.pop();
    }
    out.push('\n');
    out
}

/// Line comments in the source, in order, ignoring `//` inside strings.
fn collect_comments(src: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (i, raw) in src.lines().enumerate() {
        let mut in_str = false;
        let bytes: Vec<char> = raw.chars().collect();
        let mut j = 0;
        while j < bytes.len() {
            match bytes[j] {
                '"' => in_str = !in_str,
                '\\' if in_str => j += 1,
                '/' if !in_str && j + 1 < bytes.len() && bytes[j + 1] == '/' => {
                    out.push((i + 1, raw.chars().skip(j).collect::<String>().trim_end().to_string()));
                    break;
                }
                _ => {}
            }
            j += 1;
        }
    }
    out
}

impl Formatter {
    fn line(&mut self, text: &str) {
        for _ in 0..self.indent {
            self.out.push_str("    ");
        }
        self.out.push_str(text);
        self.out.push('\n');
    }

    /// Emits comments that appear before `line` in the original source.
    fn flush_comments(&mut self, line: usize) {
        while self.next_comment < self.comments.len() && self.comments[self.next_comment].0 < line {
            let (_, text) = self.comments[self.next_comment].clone();
            self.line(&text);
            self.next_comment += 1;
        }
    }

    fn item(&mut self, item: &Item) {
        match item {
            Item::Const(c) => {
                self.flush_comments(c.span.line);
                let value = self.expr(&c.value, 0);
                self.line(&format!("const {}: {} = {};", c.name, c.ty, value));
            }
            Item::Fn(f) => self.fn_decl(f),
            Item::Struct(s) => {
                self.flush_comments(s.span.line);
                let params = if s.type_params.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", s.type_params.join(", "))
                };
                self.line(&format!("struct {}{} {{", s.name, params));
                self.indent += 1;
                for (name, ty) in &s.fields {
                    self.line(&format!("{}: {},", name, ty));
                }
                self.indent -= 1;
                self.line("}");
            }
            Item::Enum(e) => {
                self.flush_comments(e.span.line);
                self.line(&format!("enum {} {{", e.name));
                self.indent += 1;
                for (name, payload) in &e.variants {
                    if payload.is_empty() {
                        self.line(&format!("{},", name));
                    } else {
                        let ps: Vec<String> = payload.iter().map(|t| t.to_string()).collect();
                        self.line(&format!("{}({}),", name, ps.join(", ")));
                    }
                }
                self.indent -= 1;
                self.line("}");
            }
            Item::Impl { trait_name, ty, methods, type_params, span } => {
                self.flush_comments(span.line);
                let generics = if type_params.is_empty() {
                    String::new()
                } else {
                    format!("<{}>", type_params.join(", "))
                };
                match trait_name {
                    Some(t) => self.line(&format!("impl{} {} for {} {{", generics, t, ty)),
                    None => self.line(&format!("impl{} {} {{", generics, ty)),
                }
                self.indent += 1;
                for (i, m) in methods.iter().enumerate() {
                    if i > 0 {
                        self.out.push('\n');
                    }
                    self.fn_decl(m);
                }
                self.indent -= 1;
                self.line("}");
            }
            Item::Trait(t) => {
                self.flush_comments(t.span.line);
                self.line(&format!("trait {} {{", t.name));
                self.indent += 1;
                for m in &t.methods {
                    let ps: Vec<String> = m
                        .params
                        .iter()
                        .enumerate()
                        .map(|(i, (n, t))| {
                            if n == "self" && i == 0 {
                                match t {
                                    Type::Ref(_, true) => "&mut self".to_string(),
                                    Type::Ref(_, false) => "&self".to_string(),
                                    _ => "self".to_string(),
                                }
                            } else {
                                format!("{}: {}", n, t)
                            }
                        })
                        .collect();
                    let ret = if m.ret == Type::Unit { String::new() } else { format!(" -> {}", m.ret) };
                    match &m.default {
                        None => self.line(&format!("fn {}({}){};", m.name, ps.join(", "), ret)),
                        Some(body) => {
                            self.line(&format!("fn {}({}){} {{", m.name, ps.join(", "), ret));
                            self.indent += 1;
                            for stmt in &body.stmts {
                                self.stmt(stmt);
                            }
                            self.indent -= 1;
                            self.line("}");
                        }
                    }
                }
                self.indent -= 1;
                self.line("}");
            }
            Item::Mod { name, span } => {
                self.flush_comments(span.line);
                self.line(&format!("mod {};", name));
            }
            Item::Use { path, span } => {
                self.flush_comments(span.line);
                self.line(&format!("use {};", path.join("::")));
            }
        }
    }

    fn fn_decl(&mut self, f: &FnDecl) {
        self.flush_comments(f.span.line);
        let mut params: Vec<String> = Vec::new();
        for (i, (name, ty)) in f.params.iter().enumerate() {
            // `self`, `&self`, `&mut self` keep their short form.
            if name == "self" && i == 0 {
                match ty {
                    Type::Ref(_, true) => params.push("&mut self".to_string()),
                    Type::Ref(_, false) => params.push("&self".to_string()),
                    _ => params.push("self".to_string()),
                }
            } else {
                params.push(format!("{}: {}", name, ty));
            }
        }
        let generics = if f.type_params.is_empty() {
            String::new()
        } else {
            let ps: Vec<String> = f
                .type_params
                .iter()
                .map(|(n, bounds)| {
                    if bounds.is_empty() {
                        n.clone()
                    } else {
                        format!("{}: {}", n, bounds.join(" + "))
                    }
                })
                .collect();
            format!("<{}>", ps.join(", "))
        };
        let ret = if f.ret == Type::Unit { String::new() } else { format!(" -> {}", f.ret) };
        let head = if f.is_extern {
            format!("extern fn {}{}({}){};", f.name, generics, params.join(", "), ret)
        } else {
            format!("fn {}{}({}){}", f.name, generics, params.join(", "), ret)
        };
        if f.is_extern {
            self.line(&head);
            return;
        }
        if f.requires.is_empty() && f.ensures.is_empty() {
            self.line(&format!("{} {{", head));
            self.indent += 1;
            for stmt in &f.body.stmts {
                self.stmt(stmt);
            }
            self.indent -= 1;
            self.line("}");
        } else {
            self.line(&head);
            self.indent += 1;
            for c in &f.requires {
                let text = self.expr(c, 0);
                self.line(&format!("requires {{ {} }}", text));
            }
            for c in &f.ensures {
                let text = self.expr(c, 0);
                self.line(&format!("ensures {{ {} }}", text));
            }
            self.indent -= 1;
            self.block(&f.body);
        }
    }

    fn block(&mut self, b: &Block) {
        self.line("{");
        self.indent += 1;
        for s in &b.stmts {
            self.stmt(s);
        }
        self.indent -= 1;
        self.line("}");
    }

    fn block_inline(&mut self, b: &Block) {
        self.line("{");
        self.indent += 1;
        for s in &b.stmts {
            self.stmt(s);
        }
        self.indent -= 1;
        self.line("}");
    }

    fn stmt(&mut self, s: &Stmt) {
        self.flush_comments(s.span.line);
        match &s.kind {
            StmtKind::Let { name, ty, mutable, init } => {
                let m = if *mutable { "mut " } else { "" };
                let value = self.expr(init, 0);
                match ty {
                    Some(t) => self.line(&format!("let {}{}: {} = {};", m, name, t, value)),
                    None => self.line(&format!("let {}{} = {};", m, name, value)),
                }
            }
            StmtKind::Assign { target, value } => {
                let line = format!("{} = {};", self.expr(target, 0), self.expr(value, 0));
                self.line(&line);
            }
            StmtKind::Expr(e) => {
                let line = format!("{};", self.expr(e, 0));
                self.line(&line);
            }
            StmtKind::Return(v) => match v {
                Some(e) => {
                    let line = format!("return {};", self.expr(e, 0));
                    self.line(&line);
                }
                None => self.line("return;"),
            },
            StmtKind::If { cond, then_block, else_block } => {
                let line = format!("if {} {{", self.expr(cond, 0));
                self.line(&line);
                self.indent += 1;
                for s in &then_block.stmts {
                    self.stmt(s);
                }
                self.indent -= 1;
                match else_block {
                    None => self.line("}"),
                    Some(eb) => {
                        self.line("} else {");
                        self.indent += 1;
                        for s in &eb.stmts {
                            self.stmt(s);
                        }
                        self.indent -= 1;
                        self.line("}");
                    }
                }
            }
            StmtKind::While { cond, invariants, body } => {
                let mut header = format!("while {}", self.expr(cond, 0));
                for inv in invariants {
                    header.push_str(&format!(" invariant {{ {} }}", self.expr(inv, 0)));
                }
                let line = format!("{} {{", header);
                self.line(&line);
                self.indent += 1;
                for s in &body.stmts {
                    self.stmt(s);
                }
                self.indent -= 1;
                self.line("}");
            }
            StmtKind::Break => self.line("break;"),
            StmtKind::Continue => self.line("continue;"),
            StmtKind::Block(b) => self.block(b),
            StmtKind::Match { scrutinee, arms } => {
                let line = format!("match {} {{", self.expr(scrutinee, 0));
                self.line(&line);
                self.indent += 1;
                for arm in arms {
                    let pat = match &arm.pattern {
                        Pattern::Wildcard => "_".to_string(),
                        Pattern::Lit(e) => self.expr(e, 0),
                        Pattern::Or(alts) => {
                            let parts: Vec<String> = alts
                                .iter()
                                .map(|a| match a {
                                    Pattern::Wildcard => "_".to_string(),
                                    Pattern::Lit(e) => self.expr(e, 0),
                                    Pattern::Variant { enum_name, variant, bindings } => {
                                        if bindings.is_empty() {
                                            format!("{}::{}", enum_name, variant)
                                        } else {
                                            format!("{}::{}({})", enum_name, variant, bindings.join(", "))
                                        }
                                    }
                                    Pattern::Or(_) => String::new(),
                                })
                                .collect();
                            parts.join(" | ")
                        }
                        Pattern::Variant { enum_name, variant, bindings } => {
                            if bindings.is_empty() {
                                format!("{}::{}", enum_name, variant)
                            } else {
                                format!("{}::{}({})", enum_name, variant, bindings.join(", "))
                            }
                        }
                    };
                    self.line(&format!("{} => {{", pat));
                    self.indent += 1;
                    for s in &arm.body.stmts {
                        self.stmt(s);
                    }
                    self.indent -= 1;
                    self.line("}");
                }
                self.indent -= 1;
                self.line("}");
            }
        }
    }

    fn expr(&mut self, e: &Expr, parent: u8) -> String {
        let (prec, text) = self.expr_prec(e);
        if prec < parent {
            format!("({})", text)
        } else {
            text
        }
    }

    fn expr_prec(&mut self, e: &Expr) -> (u8, String) {
        match &e.kind {
            ExprKind::Int(n) => (10, n.to_string()),
            ExprKind::Float(x) => (10, format!("{:?}", x)),
            ExprKind::Str(s) => (10, format!("{:?}", s)),
            ExprKind::Bool(b) => (10, b.to_string()),
            ExprKind::Var(n) => (10, n.clone()),
            ExprKind::Unary(op, inner) => {
                let t = match op {
                    UnOp::Neg => format!("-{}", self.expr(inner, 8)),
                    UnOp::Not => format!("!{}", self.expr(inner, 8)),
                };
                (8, t)
            }
            ExprKind::Borrow(inner, m) => {
                let t = if *m {
                    format!("&mut {}", self.expr(inner, 8))
                } else {
                    format!("&{}", self.expr(inner, 8))
                };
                (8, t)
            }
            ExprKind::Binary(op, l, r) => {
                let (prec, sym) = match op {
                    BinOp::Or => (1, "||"),
                    BinOp::And => (2, "&&"),
                    BinOp::Eq => (3, "=="),
                    BinOp::Ne => (3, "!="),
                    BinOp::Lt => (4, "<"),
                    BinOp::Le => (4, "<="),
                    BinOp::Gt => (4, ">"),
                    BinOp::Ge => (4, ">="),
                    BinOp::Add => (5, "+"),
                    BinOp::Sub => (5, "-"),
                    BinOp::Mul => (6, "*"),
                    BinOp::Div => (6, "/"),
                    BinOp::Rem => (6, "%"),
                };
                let lt = self.expr(l, prec);
                let rt = self.expr(r, prec + 1);
                (prec, format!("{} {} {}", lt, sym, rt))
            }
            ExprKind::Cast(inner, ty) => (7, format!("{} as {}", self.expr(inner, 7), ty)),
            ExprKind::Call(name, args) => {
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (10, format!("{}({})", name, args.join(", ")))
            }
            ExprKind::GenericCall(name, targs, args) => {
                let ts: Vec<String> = targs.iter().map(|t| t.to_string()).collect();
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (10, format!("{}<{}>({})", name, ts.join(", "), args.join(", ")))
            }
            ExprKind::Index(base, idx) => (10, format!("{}[{}]", self.expr(base, 10), self.expr(idx, 0))),
            ExprKind::Field(base, f) => (10, format!("{}.{}", self.expr(base, 10), f)),
            ExprKind::MethodCall(base, m, args) => {
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (10, format!("{}.{}({})", self.expr(base, 10), m, args.join(", ")))
            }
            ExprKind::CallValue(callee, args) => {
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (10, format!("{}({})", self.expr(callee, 10), args.join(", ")))
            }
            ExprKind::StructLit(name, targs, fields) => {
                let ts = if targs.is_empty() {
                    String::new()
                } else {
                    let t: Vec<String> = targs.iter().map(|t| t.to_string()).collect();
                    format!("<{}>", t.join(", "))
                };
                if fields.is_empty() {
                    (10, format!("{}{} {{}}", name, ts))
                } else {
                    let fs: Vec<String> = fields.iter().map(|(k, v)| format!("{}: {}", k, self.expr(v, 0))).collect();
                    (10, format!("{}{} {{ {} }}", name, ts, fs.join(", ")))
                }
            }
            ExprKind::ArrayLit(els) => {
                let es: Vec<String> = els.iter().map(|x| self.expr(x, 0)).collect();
                (10, format!("[{}]", es.join(", ")))
            }
            ExprKind::ArrayRepeat(el, n) => (10, format!("[{}; {}]", self.expr(el, 0), n)),
            ExprKind::TupleLit(items) => {
                let items: Vec<String> = items.iter().map(|x| self.expr(x, 0)).collect();
                (10, format!("({})", items.join(", ")))
            }
            ExprKind::Closure(cl) => {
                let ps: Vec<String> = cl.params.iter().map(|(n, t)| format!("{}: {}", n, t)).collect();
                let ret = if cl.ret == Type::Unit { String::new() } else { format!(" -> {}", cl.ret) };
                let mut text = format!("|{}|{} ", ps.join(", "), ret);
                let mut body = String::new();
                std::mem::swap(&mut self.out, &mut body);
                let saved_indent = self.indent;
                self.block_inline(&cl.body);
                let rendered = std::mem::replace(&mut self.out, body);
                self.indent = saved_indent;
                text.push_str(rendered.trim_end());
                (10, text)
            }
        }
    }
}

#[allow(dead_code)]
fn join(items: &[String], sep: &str) -> String {
    let mut out = String::new();
    for (i, it) in items.iter().enumerate() {
        if i > 0 {
            out.push_str(sep);
        }
        let _ = write!(out, "{}", it);
    }
    out
}
