//! Rewrites a loaded program before anything looks at types: spellings that
//! mean the same as a plainer one, and names of types that do not exist.

use std::collections::{HashMap, HashSet};

use crate::ast::*;

/// Builtins that only look at these arguments, so `&x` there means `x`.
fn reads(name: &str) -> &'static [usize] {
    match name {
        "len" | "hash" | "no_entry" | "str_len" | "str_from" | "str_upper" | "str_lower" | "str_trim" | "str_parse_int" | "str_parse_float" | "str_slice" | "str_raw_slice" | "str_byte" | "str_bytes" | "str_from_bytes" | "str_valid_up_to"
        | "int_to_str" | "float_to_str" | "float_shortest" | "abs" | "sqrt" | "floor" | "sin" | "cos" | "buffer_len" | "buffer_get" | "buffer_set"
        | "file_exists" | "file_size" | "is_file" | "is_dir" | "list_dir" | "remove_file" | "create_dir" | "env"
        | "exec" | "exec_status" => &[0],
        "str_push" | "assert" => &[1],
        "file_read" => &[0, 3],
        "str_eq" | "str_find" | "str_contains" | "str_positions" | "file_write" | "file_append" | "min" | "max" | "pow" => &[0, 1],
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
    let mut drops = false;
    for item in &mut program.items {
        match item {
            Item::Fn(f) => drops |= function(f, &own),
            Item::Impl { methods, .. } => methods.iter_mut().for_each(|f| drops |= function(f, &own)),
            _ => {}
        }
    }
    if !drops {
        idle_drops(program, &mut errors);
    }
    errors
}

/// In a program that never calls `x.drop()`, a method of that name is meant to run by itself.
fn idle_drops(program: &Program, errors: &mut Vec<(Span, String)>) {
    for item in &program.items {
        let Item::Impl { methods, ty, .. } = item else { continue };
        for f in methods.iter().filter(|f| f.name == "drop" && !f.is_extern && matches!(f.params.as_slice(), [(this, _)] if this == "self")) {
            errors.push((f.span, format!("nothing calls `{}::drop`, and no code of the program runs by itself when a value goes; {}", ty, crate::suggest::DROP)));
        }
    }
}

struct Sugar<'a> {
    /// Both a program function and a binding here can hide a builtin.
    functions: &'a HashSet<String>,
    bindings: HashSet<String>,
    unnamed: usize,
    /// Whether something calls a method `drop`.
    drops: bool,
}

/// Rewrites `f`, and says whether it calls a method `drop`.
fn function(f: &mut FnDecl, own: &HashSet<String>) -> bool {
    let mut s = Sugar { functions: own, bindings: f.params.iter().map(|(n, _)| n.clone()).collect(), unnamed: 0, drops: false };
    for e in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
        s.expr(e);
    }
    s.block(&mut f.body);
    s.drops
}

impl Sugar<'_> {
    fn shadows(&self, name: &str) -> bool {
        self.functions.contains(name) || self.bindings.contains(name)
    }

    fn block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            self.stmt(s);
        }
        // `match &x { .. }` is `let r = &x; match r { .. }`. The last one can be the value of the block, so it stays where
        // it is. Any other gets a block around it, where the borrow ends.
        let last = b.stmts.len().wrapping_sub(1);
        for i in (0..b.stmts.len()).rev() {
            let Some(borrow) = self.name_borrow(&mut b.stmts[i]) else { continue };
            if i == last {
                b.stmts.insert(i, borrow);
            } else {
                let span = b.stmts[i].span;
                let choice = std::mem::replace(&mut b.stmts[i].kind, StmtKind::Break);
                b.stmts[i].kind = StmtKind::Block(Block { stmts: vec![borrow, Stmt { kind: choice, span }], span });
            }
        }
    }

    /// Takes the borrow out of a `match &x`, as a `let` with the name that is there instead. An element of a `Vec` is lent
    /// to no variable; a `match` only reads it, so nothing but the `&` goes.
    fn name_borrow(&mut self, s: &mut Stmt) -> Option<Stmt> {
        let StmtKind::Match { scrutinee, .. } = &mut s.kind else { return None };
        let ExprKind::Borrow(place, is_mut) = &mut scrutinee.kind else { return None };
        if !*is_mut && of_element(place) {
            *scrutinee = std::mem::replace(place, Expr { kind: ExprKind::Bool(false), span: scrutinee.span });
            return None;
        }
        self.unnamed += 1;
        let (name, span) = (format!("__of_{}", self.unnamed), scrutinee.span);
        let init = std::mem::replace(scrutinee, Expr { kind: ExprKind::Var(name.clone()), span });
        self.bindings.insert(name.clone());
        Some(Stmt { kind: StmtKind::Let { name, mutable: false, ty: None, init }, span })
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
                // `let P { x, .. } = &p;` lends `p` to all that follows, not to a `match`.
                let is_plain = crate::ast::let_pattern(name, init).is_some_and(|(_, arm)| arm.body.stmts.is_empty());
                match &mut init.kind {
                    ExprKind::Value(b) if is_plain => b.stmts.iter_mut().for_each(|s| self.stmt(s)),
                    _ => self.expr(init),
                }
                // `let _ = e;` names nothing, so there may be several.
                if name == "_" {
                    self.unnamed += 1;
                    *name = format!("_{}_", self.unnamed);
                }
                self.bindings.insert(name.clone());
            }
            StmtKind::Expr(e) => {
                self.expr(e);
                self.append(s);
            }
            StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => self.expr(e),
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
                    self.bindings.extend(a.pattern.binding_names());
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
        if name != "str_push" || args.len() != 2 || self.shadows(name) {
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
                self.bindings.extend(c.params.iter().map(|(n, _)| n.clone()));
                self.block(&mut c.body);
            }
            ExprKind::Value(b) => self.block(b),
            ExprKind::MethodCall(_, name, _) => self.drops |= name == "drop",
            ExprKind::Call(name, args) if !self.shadows(name) => {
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

/// Makes a `return` of what each branch of a value gives.
pub fn gives_return(b: &mut Block) {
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

fn of_element(place: &Expr) -> bool {
    match &place.kind {
        ExprKind::Index(..) => true,
        ExprKind::Field(x, _) => of_element(x),
        _ => false,
    }
}

/// A place that can be written twice without computing anything twice.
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
            if known.contains(n) || crate::mono::is_builtin_generic(n) || params.iter().any(|p| p == n) {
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
                    _ => crate::suggest::other_type(n).to_string(),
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
            Item::Struct(s) => {
                s.defaults.iter().for_each(|t| check(t, &[], s.span));
                s.fields.iter().for_each(|(_, t)| check(t, &s.type_params, s.span));
            }
            Item::Enum(e) => {
                e.defaults.iter().for_each(|t| check(t, &[], e.span));
                e.variants.iter().flat_map(|(_, ts)| ts).for_each(|t| check(t, &e.type_params, e.span));
            }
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
