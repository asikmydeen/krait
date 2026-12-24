//! Rewrites a loaded program before anything looks at types: spellings that
//! mean the same as a plainer one, and names of types that do not exist.

use std::collections::{HashMap, HashSet};

use crate::ast::*;

/// Builtins that only look at these arguments, so `&x` there means `x`.
fn reads(name: &str) -> &'static [usize] {
    match name {
        "len" | "str_len" | "str_from" | "str_upper" | "str_lower" | "str_trim" | "str_parse_int" | "str_slice" | "str_byte"
        | "int_to_str" | "float_to_str" | "abs" | "sqrt" | "floor" | "sin" | "cos" | "buffer_len" | "buffer_get" | "buffer_set"
        | "file_read" | "file_exists" | "file_size" | "is_file" | "is_dir" | "list_dir" | "remove_file" | "create_dir" | "env"
        | "exec" | "exec_status" => &[0],
        "str_push" | "assert" => &[1],
        "str_eq" | "str_find" | "str_contains" | "file_write" | "file_append" | "min" | "max" | "pow" => &[0, 1],
        "print" | "println" | "format" => &[0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
        _ => &[],
    }
}

/// Applies the rewrites and returns what is wrong with type names.
pub fn desugar(program: &mut Program) -> Vec<(Span, String)> {
    let mut errors = unknown_types(program);
    crate::decreases::apply(program, &mut errors);
    let mut own = HashSet::new();
    for item in &program.items {
        if let Item::Fn(f) = item {
            own.insert(f.name.clone());
        }
    }
    for item in &mut program.items {
        match item {
            Item::Fn(f) => function(f, &own),
            Item::Impl { methods, .. } => methods.iter_mut().for_each(|f| function(f, &own)),
            _ => {}
        }
    }
    errors
}

struct Sugar {
    /// Names that are not builtins here.
    own: HashSet<String>,
    unnamed: usize,
}

fn function(f: &mut FnDecl, own: &HashSet<String>) {
    let mut s = Sugar { own: own.clone(), unnamed: 0 };
    s.own.extend(f.params.iter().map(|(n, _)| n.clone()));
    for e in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
        s.expr(e);
    }
    s.block(&mut f.body);
}

impl Sugar {
    fn block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            self.stmt(s);
        }
    }

    fn stmt(&mut self, s: &mut Stmt) {
        // `return if c { a } else { b };` returns from each branch: what holds in
        // one is then not lost where they meet.
        if let StmtKind::Return(Some(Expr { kind: ExprKind::Value(b), .. })) = &mut s.kind {
            let mut b = std::mem::replace(&mut **b, Block { stmts: Vec::new(), span: s.span });
            gives_return(&mut b);
            s.kind = StmtKind::Block(b);
        }
        match &mut s.kind {
            StmtKind::Let { name, init, .. } => {
                self.expr(init);
                // `let _ = e;` names nothing, so there may be several.
                if name == "_" {
                    self.unnamed += 1;
                    *name = format!("_{}_", self.unnamed);
                }
                self.own.insert(name.clone());
            }
            StmtKind::Expr(e) => {
                self.expr(e);
                self.append(s);
            }
            StmtKind::Give(e) | StmtKind::Return(Some(e)) => self.expr(e),
            StmtKind::Assign { target, value } => {
                self.expr(target);
                self.expr(value);
            }
            StmtKind::If { cond, then_block, else_block } => {
                self.expr(cond);
                self.block(then_block);
                if let Some(b) = else_block {
                    self.block(b);
                }
            }
            StmtKind::While { cond, invariants, body, .. } => {
                self.expr(cond);
                invariants.iter_mut().for_each(|e| self.expr(e));
                self.block(body);
            }
            StmtKind::Match { scrutinee, arms } => {
                self.expr(scrutinee);
                for a in arms {
                    self.own.extend(a.pattern.binding_names());
                    self.block(&mut a.body);
                }
            }
            StmtKind::Block(b) => self.block(b),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }

    /// `str_push(out, s);` as a statement appends in place: `out = str_push(out, s);`.
    fn append(&mut self, s: &mut Stmt) {
        let StmtKind::Expr(Expr { kind: ExprKind::Call(name, args), .. }) = &mut s.kind else { return };
        if name != "str_push" || args.len() != 2 || self.own.contains(name) {
            return;
        }
        if let ExprKind::Borrow(place, true) = &args[0].kind {
            args[0] = (**place).clone();
        }
        if !simple_place(&args[0]) {
            return;
        }
        let target = args[0].clone();
        let StmtKind::Expr(value) = std::mem::replace(&mut s.kind, StmtKind::Break) else { unreachable!() };
        s.kind = StmtKind::Assign { target, value };
    }

    fn expr(&mut self, e: &mut Expr) {
        match &mut e.kind {
            ExprKind::Closure(c) => {
                self.own.extend(c.params.iter().map(|(n, _)| n.clone()));
                self.block(&mut c.body);
            }
            ExprKind::Value(b) => self.block(b),
            ExprKind::Call(name, args) if !self.own.contains(name) => {
                for i in reads(name) {
                    let Some(a) = args.get_mut(*i) else { break };
                    if let ExprKind::Borrow(x, _) = &mut a.kind {
                        *a = std::mem::replace(x, Expr { kind: ExprKind::Bool(false), span: a.span });
                    }
                }
            }
            _ => {}
        }
        for x in e.children_mut() {
            self.expr(x);
        }
    }
}

/// A place that can be written twice without computing anything twice.
fn gives_return(b: &mut Block) {
    let Some(last) = b.stmts.last_mut() else { return };
    match &mut last.kind {
        StmtKind::Give(e) => {
            let e = std::mem::replace(e, Expr { kind: ExprKind::Bool(false), span: last.span });
            last.kind = StmtKind::Return(Some(e));
        }
        StmtKind::If { then_block, else_block, .. } => {
            gives_return(then_block);
            if let Some(b) = else_block {
                gives_return(b);
            }
        }
        StmtKind::Match { arms, .. } => arms.iter_mut().for_each(|a| gives_return(&mut a.body)),
        StmtKind::Block(b) => gives_return(b),
        _ => {}
    }
}

fn simple_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Var(_) => true,
        ExprKind::Field(x, _) => simple_place(x),
        ExprKind::Index(x, i) => simple_place(x) && matches!(i.kind, ExprKind::Var(_) | ExprKind::Int(_)),
        _ => false,
    }
}

fn unknown_types(program: &Program) -> Vec<(Span, String)> {
    let mut known: HashSet<&str> = HashSet::new();
    let mut ends: HashMap<&str, &str> = HashMap::new();
    for item in &program.items {
        let name = match item {
            Item::Struct(s) => &s.name,
            Item::Enum(e) => &e.name,
            Item::Trait(t) => &t.name,
            _ => continue,
        };
        known.insert(name);
        ends.insert(name.rsplit("::").next().unwrap_or(name), name);
    }
    let mut errors = Vec::new();
    let mut check = |t: &Type, params: &[String], span: Span| {
        let mut names = Vec::new();
        type_names(t, &mut names);
        for n in names {
            if known.contains(n) || crate::mono::is_builtin_generic(n) || n == "Self" || params.iter().any(|p| p == n) {
                continue;
            }
            let hint = match ends.get(n) {
                Some(full) => format!("; add `use {};`", full),
                None => match n {
                    "Vec" | "Map" | "Set" | "Maybe" | "Result" => {
                        let module = match n {
                            "Vec" => "vec",
                            "Map" => "map",
                            "Set" => "set",
                            _ => "result",
                        };
                        format!("; add `use std::{}::{};`, and `mod std;` in the file with `main`", module, n)
                    }
                    "Option" => "; use `Maybe` from `std::result`".to_string(),
                    "HashMap" | "BTreeMap" => "; use `Map` from `std::map`, a map from `String` to `i64`".to_string(),
                    "HashSet" | "BTreeSet" => "; use `Set` from `std::set`, a set of `String`".to_string(),
                    "Box" => "; leave out the box: an `enum` can hold itself".to_string(),
                    "char" => "; use `u8` for a byte, or a `String`".to_string(),
                    "int" | "isize" | "usize" => "; use `i64`".to_string(),
                    "float" | "double" => "; use `f64`".to_string(),
                    "string" => "; use `String`, or `str` for a borrowed one".to_string(),
                    _ => String::new(),
                },
            };
            let e = (span, format!("unknown type `{}`{}", n, hint));
            if !errors.contains(&e) {
                errors.push(e);
            }
        }
    };
    let function = |f: &FnDecl, outer: &[String], check: &mut dyn FnMut(&Type, &[String], Span)| {
        let params: Vec<String> = outer.iter().chain(f.type_params.iter().map(|(p, _)| p)).cloned().collect();
        f.params.iter().map(|(_, t)| t).chain([&f.ret]).for_each(|t| check(t, &params, f.span));
        lets(&f.body, &mut |t, span| check(t, &params, span));
    };
    for item in &program.items {
        match item {
            Item::Fn(f) => function(f, &[], &mut check),
            Item::Impl { methods, type_params, .. } => methods.iter().for_each(|f| function(f, type_params, &mut check)),
            Item::Struct(s) => s.fields.iter().for_each(|(_, t)| check(t, &s.type_params, s.span)),
            Item::Enum(e) => e.variants.iter().flat_map(|(_, ts)| ts).for_each(|t| check(t, &e.type_params, e.span)),
            _ => {}
        }
    }
    errors
}

/// The written types of the `let`s in a block.
fn lets(b: &Block, see: &mut dyn FnMut(&Type, Span)) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Let { ty: Some(t), .. } => see(t, s.span),
            StmtKind::If { then_block, else_block, .. } => {
                lets(then_block, see);
                if let Some(b) = else_block {
                    lets(b, see);
                }
            }
            StmtKind::While { body, .. } => lets(body, see),
            StmtKind::Block(b) => lets(b, see),
            StmtKind::Match { arms, .. } => arms.iter().for_each(|a| lets(&a.body, see)),
            _ => {}
        }
    }
}

fn type_names<'t>(t: &'t Type, out: &mut Vec<&'t str>) {
    match t {
        Type::Named(n) => out.push(n),
        Type::App(n, ts) => {
            out.push(n);
            ts.iter().for_each(|t| type_names(t, out));
        }
        Type::Array(t, _) | Type::Ref(t, _) => type_names(t, out),
        Type::Tuple(ts) => ts.iter().for_each(|t| type_names(t, out)),
        Type::Fn(ps, r) => {
            ps.iter().for_each(|t| type_names(t, out));
            type_names(r, out);
        }
        _ => {}
    }
}
