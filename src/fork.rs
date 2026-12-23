//! Parallel recursion for `build --parallel`.
//!
//! A pure function that calls itself several times, where no call needs the
//! result of another, gets a second version whose calls are tasks. Tasks share
//! nothing that anyone writes, so only the order of errors could tell the two
//! apart, and `kr_settle` keeps that order. See runtime/cpu/recurse.c for when
//! a task goes to another thread.

use super::*;

/// How deep tasks split: with the pool, and on one thread while the work is
/// still small. Below that the serial version runs.
const SPLIT: (u32, u32) = (14, 48);

/// Text the generated program needs once, before the types.
pub(super) fn runtime(own_stack: bool) -> String {
    let stack = if own_stack { "KRAIT_RUN_STACK" } else { "krait_main_stack()" };
    let mut code = String::from(
        "#define KRAIT_RUN_STACK ((size_t)256 << 20)\n\
         static size_t krait_main_stack(void) {\n\
         \x20   struct rlimit lim;\n\
         \x20   if (getrlimit(RLIMIT_STACK, &lim) != 0 || lim.rlim_cur == RLIM_INFINITY || lim.rlim_cur > KRAIT_RUN_STACK) return KRAIT_RUN_STACK;\n\
         \x20   size_t page = 65536, size = ((size_t)lim.rlim_cur + page - 1) / page * page;\n\
         \x20   return size < ((size_t)1 << 20) ? (size_t)1 << 20 : size;\n\
         }\n",
    );
    let _ = writeln!(code, "#define KR_WORKER_STACK {stack}\n#define KR_WORKER_START() krait_stack_guard(KR_WORKER_STACK)");
    code.push_str(&crate::split::runtime());
    let _ = writeln!(code, "#define KRAIT_SPLIT {}", SPLIT.0);
    code.push_str(include_str!("../runtime/cpu/recurse.c"));
    code.push('\n');
    code
}

impl<'a> CGen<'a> {
    /// Whether `f` gets a parallel version. Decided from its text alone, since
    /// callers may be generated first; the version may still fork nowhere.
    pub(super) fn forks(&self, f: &FnDecl) -> bool {
        self.opts.parallel
            && self.opts.library.is_none()
            && !self.opts.memoize
            && !f.is_extern
            && !f.params.is_empty()
            && !self.impure.contains(&f.name)
            && !f.params.iter().any(|(_, t)| matches!(t, Type::Ref(_, true)))
            && crate::split::Split::detect(f).is_none()
            && self.block_forks(&f.body, &f.name)
    }

    fn block_forks(&self, b: &Block, name: &str) -> bool {
        self.let_group(&b.stmts, name) > 1
            || b.stmts.iter().enumerate().any(|(i, s)| {
                value_of(s).is_some_and(|e| point(e, name).is_some())
                    || self.let_group(&b.stmts[i..], name) > 1
                    || match &s.kind {
                        StmtKind::If { then_block, else_block, .. } => {
                            self.block_forks(then_block, name) || else_block.as_ref().is_some_and(|b| self.block_forks(b, name))
                        }
                        StmtKind::While { body, .. } => self.block_forks(body, name),
                        StmtKind::Block(b) => self.block_forks(b, name),
                        StmtKind::Match { arms, .. } => arms.iter().any(|a| self.block_forks(&a.body, name)),
                        _ => false,
                    }
            })
    }

    /// How many `let`s at the start of `stmts` call `name` without needing each other.
    fn let_group(&self, stmts: &[Stmt], name: &str) -> usize {
        let mut names: Vec<&str> = Vec::new();
        for s in stmts {
            let StmtKind::Let { name: n, init, .. } = &s.kind else { break };
            if !calls(init, name) || names.contains(&n.as_str()) || free(init).iter().any(|v| names.contains(&v.as_str())) {
                break;
            }
            names.push(n);
        }
        names.len()
    }

    /// Statements of a block. In a parallel version, neighbours may be tasks.
    pub(super) fn stmts_into(&mut self, stmts: &'a [Stmt], out: &mut String) -> Result<(), String> {
        let mut i = 0;
        while i < stmts.len() {
            if self.forking {
                let n = self.let_group(&stmts[i..], &self.cur_fn);
                let inits: Vec<&'a Expr> = stmts[i..i + n].iter().filter_map(value_of).collect();
                if n > 1 && inits.iter().all(|e| self.task_ok(e)) {
                    let names = self.fork(&inits, out)?;
                    for (k, name) in names.into_iter().enumerate() {
                        let s = with_value(&stmts[i + k], var(name, inits[k].span));
                        self.following = &stmts[i + k + 1..];
                        self.stmt_into(Box::leak(Box::new(s)), out)?;
                    }
                    i += n;
                    continue;
                }
            }
            self.following = &stmts[i + 1..];
            match self.forked_stmt(&stmts[i], out)? {
                Some(s) => self.stmt_into(s, out)?,
                None => self.stmt_into(&stmts[i], out)?,
            }
            i += 1;
        }
        Ok(())
    }

    /// Computes the value of `s` with tasks, and returns the statement that uses it.
    fn forked_stmt(&mut self, s: &'a Stmt, out: &mut String) -> Result<Option<&'a Stmt>, String> {
        let Some(e) = value_of(s).filter(|e| self.forking && self.fork_point(e).is_some()) else { return Ok(None) };
        let ty = self.type_of(e);
        let code = self.task_code(e, &ty)?;
        let name = self.task_name();
        let _ = writeln!(out, "        {} v_{} = {};", self.reg.ctype(&ty), name, code);
        self.declare_local(&name, ty);
        Ok(Some(Box::leak(Box::new(with_value(s, var(name, e.span))))))
    }

    fn task_name(&mut self) -> String {
        self.tmp_counter += 1;
        format!("__task_{}", self.tmp_counter)
    }

    fn fork_point(&self, e: &Expr) -> Option<Vec<Vec<usize>>> {
        point(e, &self.cur_fn).filter(|paths| paths.iter().all(|p| self.task_ok(at(e, p))))
    }

    /// Whether `e` may run beside other tasks: it has no effects and only reads
    /// storage that existed before it.
    fn task_ok(&self, e: &Expr) -> bool {
        fn plain(e: &Expr) -> bool {
            !matches!(
                e.kind,
                ExprKind::Closure(_) | ExprKind::CallValue(..) | ExprKind::Try(_) | ExprKind::Borrow(_, true)
            ) && e.children().into_iter().all(plain)
                && !matches!(&e.kind, ExprKind::Value(b) if !contained(b))
        }
        // A block that ends where it began: nothing but `let`s, checks and a value.
        fn contained(b: &Block) -> bool {
            b.stmts.iter().all(|s| match &s.kind {
                StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) => plain(e),
                _ => false,
            })
        }
        let mut names = Vec::new();
        collect_calls_expr(e, &mut names);
        let acts = |c: &String| {
            if c.starts_with("::") {
                return self.impure.iter().any(|f| f.ends_with(c.as_str()));
            }
            let known = self.checked.fns.contains_key(c) || self.variants.contains_key(c);
            self.local_ty(c).is_some() || self.impure.contains(c) || is_effectful_builtin(c) || !known && !is_pure_builtin(c)
        };
        if !plain(e) || names.iter().any(acts) {
            return false;
        }
        let whole = [Stmt { kind: StmtKind::Expr(e.clone()), span: e.span }];
        free(e).iter().all(|name| match self.local_ty(name) {
            None => true,
            Some(Type::Ref(_, true)) => false,
            Some(t) => !self.bulky(&t) && self.sharing.only_reads(&whole, name, &t),
        })
    }

    /// A task gets copies of the variables it reads, so they had better be small.
    fn bulky(&self, t: &Type) -> bool {
        match t {
            Type::Array(_, n) => *n > 32,
            Type::Tuple(ts) => ts.iter().any(|t| self.bulky(t)),
            Type::Named(n) => {
                self.checked.structs.get(n).is_some_and(|fs| fs.iter().any(|(_, t)| self.bulky(t)))
                    || self.enums.get(n).is_some_and(|vs| {
                        vs.iter().any(|(v, p)| p.iter().enumerate().any(|(j, t)| !self.is_boxed(n, v, j) && self.bulky(t)))
                    })
            }
            _ => false,
        }
    }

    /// C for the value of `e`, which the surrounding code then owns.
    fn task_code(&mut self, e: &'a Expr, ty: &Type) -> Result<String, String> {
        let Some(paths) = self.fork_point(e) else { return self.owned_alone(e, ty) };
        let parts: Vec<&'a Expr> = paths.iter().map(|p| at(e, p)).collect();
        let mut code = String::from("({\n");
        self.push_scope();
        let names = self.fork(&parts, &mut code)?;
        let mut rest = e.clone();
        for (p, name) in paths.iter().zip(names) {
            let slot = at_mut(&mut rest, p);
            *slot = var(name, slot.span);
        }
        let value = self.owned_alone(Box::leak(Box::new(rest)), ty)?;
        let _ = writeln!(code, "        {} __all = {};", self.reg.ctype(ty), value);
        self.emit_scope_end(&mut code, "        ")?;
        self.pop_scope();
        code.push_str("        __all; })");
        Ok(code)
    }

    fn owned_alone(&mut self, e: &'a Expr, ty: &Type) -> Result<String, String> {
        self.hoist_stack.push(HoistFrame::default());
        let saved = std::mem::replace(&mut self.hoist_enabled, true);
        let value = self.owned_expr(e, ty);
        self.hoist_enabled = saved;
        let frame = self.hoist_stack.pop().unwrap();
        let value = value?;
        let mut code = String::from("({ ");
        for (ct, name, init) in &frame.decls {
            let _ = write!(code, "{} {} = {}; ", ct, name, init);
        }
        let _ = write!(code, "{} __r = {}; ", self.reg.ctype(ty), value);
        for end in frame.drops.iter().rev() {
            let _ = write!(code, "{} ", end);
        }
        code.push_str("__r; })");
        Ok(code)
    }

    /// Runs `parts` as tasks and declares a variable for the value of each.
    fn fork(&mut self, parts: &[&'a Expr], out: &mut String) -> Result<Vec<String>, String> {
        let mut jobs = Vec::new();
        let mut names = Vec::new();
        let mut after = String::new();
        for e in parts {
            let ty = self.type_of(e);
            let outside = std::mem::replace(&mut self.in_task, true);
            let code = self.task_code(e, &ty)?;
            self.in_task = outside;
            let ct = self.reg.ctype(&ty);
            let vars: Vec<(String, String)> =
                free(e).into_iter().filter_map(|n| self.local_ty(&n).map(|t| (n, self.reg.ctype(&t)))).collect();
            let name = self.task_name();
            let job = format!("krait_job{}", name);
            let mut w = String::from("typedef struct {");
            for (n, t) in &vars {
                let _ = write!(w, " {t} v_{n};");
            }
            let _ = writeln!(w, " {ct} result; }} {job}_t;");
            let _ = writeln!(w, "static void {job}(kr_scope* krait_s, int krait_d, void* arg) {{\n    {job}_t* t = ({job}_t*)arg;\n    (void)krait_s; (void)krait_d;");
            for (n, t) in &vars {
                let _ = writeln!(w, "    {t} v_{n} = t->v_{n};");
            }
            let _ = writeln!(w, "    t->result = {code};\n}}\n");
            self.workers.push_str(&w);
            let mut fields: Vec<String> = vars.iter().map(|(n, _)| format!(".v_{n} = v_{n}")).collect();
            if fields.is_empty() {
                fields.push("0".to_string());
            }
            let _ = writeln!(out, "        {job}_t a{name} = {{ {} }};", fields.join(", "));
            let _ = writeln!(after, "        {ct} v_{name} = a{name}.result;");
            jobs.push(job);
            names.push((name, ty));
        }
        let args: Vec<String> = names.iter().map(|(n, _)| format!("&a{n}")).collect();
        let _ = writeln!(
            out,
            "        krait_fork(krait_s, krait_d + 1, {}, (const krait_job[]){{ {} }}, (void* const[]){{ {} }});",
            jobs.len(),
            jobs.join(", "),
            args.join(", ")
        );
        out.push_str(&after);
        for (n, t) in &names {
            self.declare_local(n, t.clone());
        }
        Ok(names.into_iter().map(|(n, _)| n).collect())
    }

    /// What to call for `name`, up to and including the first arguments.
    pub(super) fn callee(&self, name: &str) -> String {
        // The serial version stays serial.
        if !self.forked.contains(name) || name == self.cur_fn && !self.forking {
            return format!("{}(", self.fn_c(name));
        }
        let scope = if self.forking && name == self.cur_fn { "krait_s, krait_d" } else { "NULL, 0" };
        format!("{}_par({}, ", self.fn_c(name), scope)
    }

    /// The same from code that is not part of a task.
    pub(super) fn callee_alone(&mut self, name: &str) -> String {
        let forking = std::mem::replace(&mut self.forking, false);
        let code = self.callee(name);
        self.forking = forking;
        code
    }

    /// The start of a parallel version: small or deep calls are serial.
    pub(super) fn fork_guard(&self, f: &FnDecl) -> String {
        let args: Vec<String> = f.params.iter().map(|(n, _)| format!("v_{n}")).collect();
        format!(
            "    if (krait_d >= (krait_s ? {} : {}) || (!krait_s && kr_pool_inside)) return {}({});\n",
            SPLIT.0,
            SPLIT.1,
            self.fn_c(&f.name),
            args.join(", ")
        )
    }
}

fn var(name: String, span: Span) -> Expr {
    Expr { kind: ExprKind::Var(name), span }
}

fn free(e: &Expr) -> Vec<String> {
    free_vars(&Block { stmts: vec![Stmt { kind: StmtKind::Expr(e.clone()), span: e.span }], span: e.span }, &[])
}

fn calls(e: &Expr, name: &str) -> bool {
    let mut all = Vec::new();
    collect_calls_expr(e, &mut all);
    all.iter().any(|c| c == name || c.starts_with("::") && name.ends_with(c.as_str()))
}

fn value_of(s: &Stmt) -> Option<&Expr> {
    match &s.kind {
        StmtKind::Let { init: e, .. } | StmtKind::Return(Some(e)) | StmtKind::Give(e) | StmtKind::Expr(e) => Some(e),
        StmtKind::Assign { target, value } if matches!(target.kind, ExprKind::Var(_)) => Some(value),
        _ => None,
    }
}

fn with_value(s: &Stmt, v: Expr) -> Stmt {
    let mut s = s.clone();
    match &mut s.kind {
        StmtKind::Let { init: e, .. } | StmtKind::Return(Some(e)) | StmtKind::Give(e) | StmtKind::Expr(e) => *e = v,
        StmtKind::Assign { value, .. } => *value = v,
        _ => {}
    }
    s
}

/// Where in `e` calls of `name` can become tasks: paths to two or more
/// expressions that are evaluated one after the other, with nothing before or
/// between them that could be noticed.
fn point(e: &Expr, name: &str) -> Option<Vec<Vec<usize>>> {
    let strict = match &e.kind {
        ExprKind::Binary(op, ..) => !matches!(op, BinOp::And | BinOp::Or),
        ExprKind::Check(..)
        | ExprKind::Cast(..)
        | ExprKind::Unary(..)
        | ExprKind::Borrow(_, false)
        | ExprKind::Call(..)
        | ExprKind::MethodCall(..)
        | ExprKind::TupleLit(_)
        | ExprKind::ArrayLit(_)
        | ExprKind::StructLit(..) => true,
        _ => false,
    };
    if !strict {
        return None;
    }
    let children = e.children();
    let heavy: Vec<usize> = (0..children.len()).filter(|i| calls(children[*i], name)).collect();
    let last = *heavy.last()?;
    if (0..last).any(|i| !heavy.contains(&i) && !quiet(children[i])) {
        return None;
    }
    if heavy.len() == 1 {
        let inner = point(children[last], name)?;
        return Some(inner.into_iter().map(|p| [vec![last], p].concat()).collect());
    }
    let lent = |i: usize| if matches!(children[i].kind, ExprKind::Borrow(..)) { vec![i, 0] } else { vec![i] };
    Some(heavy.into_iter().map(lent).collect())
}

/// Whether evaluating `e` can neither fail nor take long.
fn quiet(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) | ExprKind::Var(_) => true,
        ExprKind::Field(x, _) | ExprKind::Borrow(x, _) => quiet(x),
        _ => false,
    }
}

fn at<'e>(e: &'e Expr, path: &[usize]) -> &'e Expr {
    path.iter().fold(e, |e, i| e.children()[*i])
}

fn at_mut<'e>(e: &'e mut Expr, path: &[usize]) -> &'e mut Expr {
    path.iter().fold(e, |e, i| e.children_mut().into_iter().nth(*i).unwrap())
}
