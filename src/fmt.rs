//! `krait fmt`: canonical formatting.
//!
//! The AST has no trivia, so comments are recovered from the source text and
//! re-attached to the next node by line number. Formatting must never change
//! program behaviour: `tests/run.sh` formats every program, rebuilds it and
//! compares its output with the original's.

use crate::ast::*;
use crate::lexer::Tok;
use std::fmt::Write;

pub struct Formatter {
    out: String,
    indent: usize,
    comments: Vec<(usize, String)>,
    next_comment: usize,
    source: Vec<String>,
}

pub fn format_program(program: &Program, source: &str) -> String {
    let mut f = Formatter {
        out: String::new(),
        indent: 0,
        comments: collect_comments(source),
        next_comment: 0,
        source: source.lines().map(str::to_string).collect(),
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

/// Whether `text` parses to the same program. Positions do not count.
pub fn keeps_meaning(program: &Program, text: &str) -> bool {
    let again = crate::lexer::lex(text).ok().and_then(|t| crate::parser::Parser::new(t).parse_program().ok());
    again.is_some_and(|p| shape(&p) == shape(program))
}

fn shape(program: &Program) -> String {
    let text = format!("{:?}", program);
    let mut parts = text.split("Span { ");
    let mut out = parts.next().unwrap_or("").to_string();
    for part in parts {
        out.push_str(part.split_once('}').map_or(part, |(_, rest)| rest));
    }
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

    /// Emits the comments above the field or variant `name`, which is on line
    /// `from` or later. Returns its line.
    fn member(&mut self, from: usize, name: &str) -> usize {
        let is_it = |l: &String| {
            let rest = l.trim_start().strip_prefix(name);
            rest.is_some_and(|r| !r.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        };
        let found = self.source.iter().skip(from).position(is_it).map(|i| from + i + 1);
        if let Some(line) = found {
            self.flush_comments(line);
        }
        found.unwrap_or(from)
    }

    /// Emits the comments between the last member, on line `from`, and the `}`.
    fn last_comments(&mut self, from: usize) {
        let end = self.source.iter().skip(from).position(|l| l.trim_start().starts_with('}'));
        let blank_or_comment = |l: &String| l.trim().is_empty() || l.trim_start().starts_with("//");
        if let Some(n) = end.filter(|n| self.source[from..from + n].iter().all(blank_or_comment)) {
            self.flush_comments(from + n + 1);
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
                let kind = if s.is_extern { "extern struct" } else { "struct" };
                self.line(&format!("{} {}{} {{", kind, s.name, params));
                self.indent += 1;
                let mut at = s.span.line;
                for (name, ty) in &s.fields {
                    at = self.member(at, name);
                    self.line(&format!("{}: {},", name, ty));
                }
                self.last_comments(at);
                self.indent -= 1;
                self.line("}");
            }
            Item::Enum(e) => {
                self.flush_comments(e.span.line);
                let params = if e.type_params.is_empty() { String::new() } else { format!("<{}>", e.type_params.join(", ")) };
                self.line(&format!("enum {}{} {{", e.name, params));
                self.indent += 1;
                let mut at = e.span.line;
                for (name, payload) in &e.variants {
                    at = self.member(at, name);
                    if payload.is_empty() {
                        self.line(&format!("{},", name));
                    } else {
                        let ps: Vec<String> = payload.iter().map(|t| t.to_string()).collect();
                        self.line(&format!("{}({}),", name, ps.join(", ")));
                    }
                }
                self.last_comments(at);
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
        for (clause, &slot) in f.requires.iter().zip(&f.refined_params) {
            params[slot].push_str(&format!(" where {{ {} }}", self.expr(clause, 0)));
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
        let mut ret = if f.ret == Type::Unit { String::new() } else { format!(" -> {}", f.ret) };
        if f.refined_result {
            ret.push_str(&format!(" where {{ {} }}", self.expr(&f.ensures[0], 0)));
        }
        let head = if f.is_extern {
            format!("extern fn {}{}({}){};", f.name, generics, params.join(", "), ret)
        } else {
            format!("fn {}{}({}){}", f.name, generics, params.join(", "), ret)
        };
        if f.is_extern {
            self.line(&head);
            return;
        }
        if f.requires.is_empty() && f.ensures.is_empty() && f.decreases.is_empty() {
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
            for c in f.requires.iter().skip(f.refined_params.len()) {
                let text = self.expr(c, 0);
                self.line(&format!("requires {{ {} }}", text));
            }
            for c in f.ensures.iter().skip(usize::from(f.refined_result)) {
                let text = self.expr(c, 0);
                self.line(&format!("ensures {{ {} }}", text));
            }
            if !f.decreases.is_empty() {
                let all: Vec<String> = f.decreases.iter().map(|e| self.expr(e, 0)).collect();
                self.line(&format!("decreases {{ {} }}", all.join(", ")));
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

    fn stmts(&mut self, stmts: &[Stmt]) {
        self.indent += 1;
        for s in stmts {
            self.stmt(s);
        }
        self.indent -= 1;
    }

    /// Whether the source has `word` at `span`.
    fn written(&self, span: Span, word: &str) -> bool {
        let line = span.line.checked_sub(1).and_then(|l| self.source.get(l));
        line.is_some_and(|l| {
            let mut rest = l.chars().skip(span.col.saturating_sub(1));
            word.chars().all(|c| rest.next() == Some(c))
        })
    }

    /// Statements the parser builds out of shorter syntax are written back in
    /// that syntax. Everything made from one statement has that statement's
    /// span, which is how these are told from code the author wrote out.
    fn sugar(&mut self, s: &Stmt) -> bool {
        match &s.kind {
            StmtKind::Block(b) if b.span == s.span && !self.written(s.span, "{") => {
                if self.written(s.span, "for") {
                    return self.sugar_for(b).is_some();
                }
                // `xs[i + 1] += v`: hidden bindings, then the assignment.
                let Some((last, temps)) = b.stmts.split_last() else { return false };
                let StmtKind::Assign { target, value } = &last.kind else { return false };
                let ExprKind::Binary(op, _, v) = &value.kind else { return false };
                let mut target = target.clone();
                for t in temps.iter().rev() {
                    if let StmtKind::Let { name, init, .. } = &t.kind {
                        put_back(&mut target, name, init);
                    }
                }
                let line = format!("{} {}= {};", self.expr(&target, 0), crate::check::op_text(*op), self.expr(v, 0));
                self.line(&line);
                true
            }
            StmtKind::Assign { target, value } => match &value.kind {
                ExprKind::Binary(op, _, v) if value.span == s.span => {
                    let line = format!("{} {}= {};", self.expr(target, 0), crate::check::op_text(*op), self.expr(v, 0));
                    self.line(&line);
                    true
                }
                _ => false,
            },
            StmtKind::Match { scrutinee, arms } if self.written(s.span, "if") => {
                self.if_let(scrutinee, arms, "");
                true
            }
            StmtKind::While { cond, body, .. } if cond.span == s.span => {
                let Some(Stmt { kind: StmtKind::Match { scrutinee, arms }, .. }) = body.stmts.first() else { return false };
                let line = format!("while let {} = {} {{", self.pattern(&arms[0].pattern), self.header(scrutinee));
                self.line(&line);
                self.stmts(&arms[0].body.stmts);
                self.line("}");
                true
            }
            _ => false,
        }
    }

    fn sugar_for(&mut self, b: &Block) -> Option<()> {
        let [first, second, Stmt { kind: StmtKind::While { cond, body, .. }, .. }] = b.stmts.as_slice() else { return None };
        let (StmtKind::Let { name, init: a, .. }, StmtKind::Let { init: z, .. }) = (&first.kind, &second.kind) else { return None };
        let StmtKind::Let { name: var, .. } = &body.stmts.first()?.kind else { return None };
        let over = if name == "__for_arr" {
            self.header(a)
        } else {
            let dots = if matches!(cond.kind, ExprKind::Binary(BinOp::Le, ..)) { "..=" } else { ".." };
            format!("{}{}{}", self.header(a), dots, self.header(z))
        };
        self.line(&format!("for {} in {} {{", var, over));
        self.stmts(&body.stmts[2..]);
        self.line("}");
        Some(())
    }

    fn if_let(&mut self, scrutinee: &Expr, arms: &[MatchArm], lead: &str) {
        let line = format!("{}if let {} = {} {{", lead, self.pattern(&arms[0].pattern), self.header(scrutinee));
        self.line(&line);
        self.stmts(&arms[0].body.stmts);
        match arms.get(1) {
            Some(rest) => self.else_part(&rest.body, arms[1].span),
            None => self.line("}"),
        }
    }

    /// Everything after an `if`'s first block; `outer` is the `if`'s span.
    fn else_part(&mut self, b: &Block, outer: Span) {
        if b.span == outer {
            match b.stmts.as_slice() {
                [] => return self.line("}"),
                [s] => match &s.kind {
                    StmtKind::If { cond, then_block, else_block } => {
                        self.flush_comments(s.span.line);
                        return self.if_chain(cond, then_block, else_block.as_ref(), s.span, "} else ");
                    }
                    StmtKind::Match { scrutinee, arms } => return self.if_let(scrutinee, arms, "} else "),
                    _ => {}
                },
                _ => {}
            }
        }
        self.line("} else {");
        self.stmts(&b.stmts);
        self.line("}");
    }

    fn if_chain(&mut self, cond: &Expr, then_block: &Block, else_block: Option<&Block>, span: Span, lead: &str) {
        let line = format!("{}if {} {{", lead, self.header(cond));
        self.line(&line);
        self.stmts(&then_block.stmts);
        match else_block {
            Some(eb) => self.else_part(eb, span),
            None => self.line("}"),
        }
    }

    fn pattern(&mut self, p: &Pattern) -> String {
        match p {
            Pattern::Wildcard => "_".to_string(),
            Pattern::Lit(e) => self.expr(e, 0),
            Pattern::Or(alts) => alts.iter().map(|a| self.pattern(a)).collect::<Vec<_>>().join(" | "),
            Pattern::Variant { enum_name, variant, bindings } if bindings.is_empty() => format!("{}::{}", enum_name, variant),
            Pattern::Variant { enum_name, variant, bindings } => {
                format!("{}::{}({})", enum_name, variant, bindings.join(", "))
            }
        }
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
        if self.sugar(s) {
            return;
        }
        match &s.kind {
            // The rest of `let (a, b) = e;`, whose first part wrote it all.
            StmtKind::Let { init: Expr { kind: ExprKind::Field(base, _), .. }, .. }
                if matches!(&base.kind, ExprKind::Var(n) if n.starts_with("__tuple_let_")) => {}
            StmtKind::Let { name, init, .. } if name.starts_with("__tuple_let_") => {
                // The names are only in the source: `let mut (a, b) =`.
                let text = self.source[s.span.line - 1..].join(" ");
                let text: String = text.chars().skip(s.span.col - 1).collect();
                let names = text.split('=').next().unwrap_or("");
                let names = names.split_whitespace().collect::<Vec<_>>().join(" ");
                let line = format!("{} = {};", names, self.expr(init, 0));
                self.line(&line);
            }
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
            StmtKind::Give(e) => {
                let line = self.expr(e, 0);
                self.line(&line);
            }
            StmtKind::Expr(e) => {
                // Starting with `if`, it would read as a statement.
                let line = format!("{};", self.expr(e, 1));
                self.line(&line);
            }
            StmtKind::Return(v) => match v {
                Some(e) => {
                    let value = self.expr(e, 0);
                    let line = if self.written(s.span, "return") { format!("return {};", value) } else { value };
                    self.line(&line);
                }
                None => self.line("return;"),
            },
            StmtKind::If { cond, then_block, else_block } => self.if_chain(cond, then_block, else_block.as_ref(), s.span, ""),
            StmtKind::While { cond, invariants, decreases, body } => {
                let mut header = format!("while {}", self.header(cond));
                for inv in invariants {
                    header.push_str(&format!(" invariant {{ {} }}", self.expr(inv, 0)));
                }
                if !decreases.is_empty() {
                    let all: Vec<String> = decreases.iter().map(|e| self.expr(e, 0)).collect();
                    header.push_str(&format!(" decreases {{ {} }}", all.join(", ")));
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
                let line = format!("match {} {{", self.header(scrutinee));
                self.line(&line);
                self.indent += 1;
                for arm in arms {
                    self.flush_comments(arm.span.line);
                    let pat = self.pattern(&arm.pattern);
                    // `P => expr,`
                    if let [Stmt { kind, span }] = arm.body.stmts.as_slice() {
                        if arm.body.span == *span && (!self.written(*span, "{") || matches!(kind, StmtKind::Give(_))) {
                            let text = match kind {
                                StmtKind::Return(None) => Some("return".to_string()),
                                StmtKind::Return(Some(e)) if self.written(*span, "return") => Some(format!("return {}", self.expr(e, 0))),
                                StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Return(Some(e)) => Some(self.expr(e, 0)),
                                StmtKind::Break => Some("break".to_string()),
                                StmtKind::Continue => Some("continue".to_string()),
                                _ => None,
                            };
                            if let Some(text) = text {
                                self.line(&format!("{} => {},", pat, text));
                                continue;
                            }
                        }
                    }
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

    /// An expression before a `{`, where a struct literal or a block has to be
    /// in parentheses.
    fn header(&mut self, e: &Expr) -> String {
        fn braces(f: &Formatter, e: &Expr) -> bool {
            matches!(e.kind, ExprKind::StructLit(..))
                || (matches!(e.kind, ExprKind::Value(_)) && f.written(e.span, "{"))
                || e.children().into_iter().any(|x| braces(f, x))
        }
        let text = self.expr(e, 0);
        if braces(self, e) { format!("({})", text) } else { text }
    }

    /// `if c { a } else { b }`, when the source has it on one line.
    fn one_line(&mut self, s: &Stmt) -> Option<String> {
        let line = s.span.line;
        let (head, a, rest) = match &s.kind {
            StmtKind::If { cond, then_block, else_block: Some(eb) } => {
                (format!("if {}", self.header(cond)), then_block, eb)
            }
            StmtKind::Match { scrutinee, arms } if arms.len() == 2 && self.written(s.span, "if") => {
                (format!("if let {} = {}", self.pattern(&arms[0].pattern), self.header(scrutinee)), &arms[0].body, &arms[1].body)
            }
            _ => return None,
        };
        let a = self.one_line_block(a, line)?;
        let b = match rest.stmts.as_slice() {
            [inner] if rest.span == s.span => self.one_line(inner)?,
            _ => self.one_line_block(rest, line)?,
        };
        Some(format!("{} {} else {}", head, a, b)).filter(|t| !t.contains('\n'))
    }

    fn one_line_block(&mut self, b: &Block, line: usize) -> Option<String> {
        let [Stmt { kind, span }] = b.stmts.as_slice() else { return None };
        let text = match kind {
            _ if span.line != line => return None,
            StmtKind::Give(e) => self.expr(e, 0),
            StmtKind::Return(Some(e)) => format!("return {}", self.expr(e, 0)),
            StmtKind::Return(None) => "return".to_string(),
            StmtKind::Break => "break".to_string(),
            StmtKind::Continue => "continue".to_string(),
            _ => return None,
        };
        Some(format!("{{ {} }}", text))
    }

    /// Renders with `f` into a string, at the current indentation.
    fn nested(&mut self, f: impl FnOnce(&mut Self)) -> String {
        let outer = std::mem::take(&mut self.out);
        f(self);
        std::mem::replace(&mut self.out, outer).trim().to_string()
    }

    fn expr(&mut self, e: &Expr, parent: u8) -> String {
        let (prec, text) = self.expr_prec(e);
        if prec < parent {
            format!("({})", text)
        } else {
            text
        }
    }

    /// How the source writes the number at `span`, if it is `tok`.
    fn spelling(&self, span: Span, tok: &Tok) -> Option<String> {
        let line = self.source.get(span.line.checked_sub(1)?)?;
        let rest: Vec<char> = line.chars().skip(span.col.checked_sub(1)?).collect();
        // The longest prefix that lexes to exactly this number.
        let end = rest.iter().take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '+' | '-')).count();
        (1..=end).rev().map(|n| rest[..n].iter().collect::<String>()).find(|text| {
            matches!(crate::lexer::lex(text).as_deref(), Ok([t, _]) if t.tok == *tok)
        })
    }

    fn expr_prec(&mut self, e: &Expr) -> (u8, String) {
        match &e.kind {
            // Numbers keep the spelling they have in the source: 0xFF, 1_000.
            ExprKind::Int(n) => (13, self.spelling(e.span, &Tok::Int(*n as i128)).unwrap_or_else(|| n.to_string())),
            ExprKind::Big(n) => (13, self.spelling(e.span, &Tok::Int(*n as i128)).unwrap_or_else(|| n.to_string())),
            ExprKind::Float(x) => (13, self.spelling(e.span, &Tok::Float(*x)).unwrap_or_else(|| format!("{:?}", x))),
            ExprKind::Str(s) => (13, format!("{:?}", s)),
            ExprKind::Bool(b) => (13, b.to_string()),
            ExprKind::Var(n) => (13, n.clone()),
            ExprKind::Unary(op, inner) => {
                let t = match op {
                    UnOp::Neg => format!("-{}", self.expr(inner, 12)),
                    UnOp::Not => format!("!{}", self.expr(inner, 12)),
                };
                (12, t)
            }
            ExprKind::Borrow(inner, m) => {
                let t = if *m {
                    format!("&mut {}", self.expr(inner, 12))
                } else {
                    format!("&{}", self.expr(inner, 12))
                };
                (12, t)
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
                    BinOp::Add => (9, "+"),
                    BinOp::Sub => (9, "-"),
                    BinOp::Mul => (10, "*"),
                    BinOp::Div => (10, "/"),
                    BinOp::Rem => (10, "%"),
                    BinOp::BitOr => (5, "|"),
                    BinOp::BitXor => (6, "^"),
                    BinOp::BitAnd => (7, "&"),
                    BinOp::Shl => (8, "<<"),
                    BinOp::Shr => (8, ">>"),
                };
                let mut lt = self.expr(l, prec);
                // `x as u64 < y` would start type arguments.
                if matches!(op, BinOp::Lt | BinOp::Shl) && ends_in_type(l) && !lt.ends_with(')') {
                    lt = format!("({})", lt);
                }
                let rt = self.expr(r, prec + 1);
                (prec, format!("{} {} {}", lt, sym, rt))
            }
            // As an operand it goes in parentheses.
            ExprKind::Value(b) => {
                let text = match b.stmts.as_slice() {
                    [s] if !self.written(e.span, "{") => match self.one_line(s) {
                        Some(t) => t,
                        None => self.nested(|f| f.stmt(s)),
                    },
                    [Stmt { kind: StmtKind::Give(x), span }] if span.line == e.span.line => format!("{{ {} }}", self.expr(x, 0)),
                    _ => self.nested(|f| f.block(b)),
                };
                (0, text)
            }
            // Only exists after type checking; never formatted.
            ExprKind::Check(inner, _) => return self.expr_prec(inner),
            ExprKind::Cast(inner, ty) => (11, format!("{} as {}", self.expr(inner, 11), ty)),
            ExprKind::Call(name, args) => {
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (13, format!("{}({})", name, args.join(", ")))
            }
            ExprKind::GenericCall(name, targs, args) => {
                let ts: Vec<String> = targs.iter().map(|t| t.to_string()).collect();
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (13, format!("{}<{}>({})", name, ts.join(", "), args.join(", ")))
            }
            ExprKind::Index(base, idx) => (13, format!("{}[{}]", self.expr(base, 13), self.expr(idx, 0))),
            ExprKind::Try(x) => (13, format!("{}?", self.expr(x, 13))),
            ExprKind::Field(base, f) => (13, format!("{}.{}", self.expr(base, 13), f)),
            ExprKind::MethodCall(base, m, args) => {
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (13, format!("{}.{}({})", self.expr(base, 13), m, args.join(", ")))
            }
            ExprKind::CallValue(callee, args) => {
                let args: Vec<String> = args.iter().map(|a| self.expr(a, 0)).collect();
                (13, format!("{}({})", self.expr(callee, 13), args.join(", ")))
            }
            ExprKind::StructLit(name, targs, fields) => {
                let ts = if targs.is_empty() {
                    String::new()
                } else {
                    let t: Vec<String> = targs.iter().map(|t| t.to_string()).collect();
                    format!("<{}>", t.join(", "))
                };
                if fields.is_empty() {
                    (13, format!("{}{} {{}}", name, ts))
                } else {
                    let fs: Vec<String> = fields.iter().map(|(k, v)| format!("{}: {}", k, self.expr(v, 0))).collect();
                    (13, format!("{}{} {{ {} }}", name, ts, fs.join(", ")))
                }
            }
            ExprKind::ArrayLit(els) => {
                let es: Vec<String> = els.iter().map(|x| self.expr(x, 0)).collect();
                (13, format!("[{}]", es.join(", ")))
            }
            ExprKind::ArrayRepeat(el, n) => (13, format!("[{}; {}]", self.expr(el, 0), n)),
            ExprKind::TupleLit(items) => {
                let items: Vec<String> = items.iter().map(|x| self.expr(x, 0)).collect();
                (13, format!("({})", items.join(", ")))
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
                text.push_str(rendered.trim());
                (13, text)
            }
        }
    }
}

/// Replaces the hidden variable `name` with the index it stands for.
fn put_back(e: &mut Expr, name: &str, with: &Expr) {
    if matches!(&e.kind, ExprKind::Var(n) if n == name) {
        *e = with.clone();
        return;
    }
    if let ExprKind::Index(..) | ExprKind::Field(..) = e.kind {
        for c in e.children_mut() {
            put_back(c, name, with);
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

/// Whether the text of `e` ends with the type of a cast.
fn ends_in_type(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Cast(..) => true,
        ExprKind::Binary(_, _, x) | ExprKind::Unary(_, x) | ExprKind::Check(x, _) => ends_in_type(x),
        _ => false,
    }
}
