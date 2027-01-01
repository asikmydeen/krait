//! Parallel recursion for `build --parallel`.
//!
//! A pure function that calls itself several times, also by way of others, where
//! no call needs the result of another, gets a second version whose calls are
//! tasks. What one task writes no other touches, so only the order of errors
//! could tell the two apart, and `saanru_cpu_settle` keeps that order. See runtime/cpu/recurse.c for when
//! a task goes to another thread.

use super::*;

/// How deep tasks split: with the pool, and on one thread while the work is
/// still small. Below that the serial version runs.
const SPLIT: (u32, u32) = (14, 48);

/// Text the generated program needs once, before the types.
pub(super) fn runtime() -> String {
    let mut code = String::from("#define SAANRU_CPU_WORKER_STACK SAANRU_THREAD_STACK\n#define SAANRU_CPU_WORKER_START() SAANRU_THREAD_GUARD()\n");
    code.push_str(&crate::split::runtime());
    let _ = writeln!(code, "#define SAANRU_SPLIT {}", SPLIT.0);
    code.push_str(include_str!("../runtime/cpu/recurse.c"));
    code.push('\n');
    code
}

impl<'a> CGen<'a> {
    /// The functions that get a parallel version, each with all that it calls
    /// itself by way of. Decided from the text alone, since callers may be
    /// generated first; a version may still fork nowhere.
    pub(super) fn families(&self, program: &Program) -> HashMap<String, Rc<Vec<String>>> {
        if !self.opts.parallel || self.opts.library.is_some() || self.opts.memoize {
            return HashMap::new();
        }
        let fns: Vec<&FnDecl> = program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Fn(f) if !f.is_extern && !f.params.is_empty() && !self.impure.contains(&f.name) && crate::split::Split::detect(f).is_none() => Some(f),
                _ => None,
            })
            .collect();
        let at: HashMap<&str, usize> = fns.iter().enumerate().map(|(i, f)| (f.name.as_str(), i)).collect();
        let next: Vec<Vec<usize>> = fns
            .iter()
            .map(|f| {
                let mut all = Vec::new();
                collect_calls_block(&f.body, &mut all);
                // A method is written without its type.
                let mut to: Vec<usize> = all
                    .iter()
                    .flat_map(|c| match at.get(c.as_str()) {
                        Some(i) => vec![*i],
                        None if c.starts_with("::") => (0..fns.len()).filter(|i| fns[*i].name.ends_with(c.as_str())).collect(),
                        None => Vec::new(),
                    })
                    .collect();
                to.sort_unstable();
                to.dedup();
                to
            })
            .collect();
        let mut out = HashMap::new();
        for group in rings(&next) {
            let names: Rc<Vec<String>> = Rc::new(group.iter().map(|i| fns[*i].name.clone()).collect());
            if group.iter().any(|i| self.block_forks(&fns[*i].body, &names)) {
                out.extend(names.iter().map(|n| (n.clone(), names.clone())));
            }
        }
        out
    }

    /// The functions that call the current one and are called by it.
    fn family(&self) -> Rc<Vec<String>> {
        self.forked.get(&self.cur_fn).cloned().unwrap_or_default()
    }

    fn block_forks(&self, b: &Block, names: &[String]) -> bool {
        self.group(&b.stmts, names) > 1
            || b.stmts.iter().enumerate().any(|(i, s)| {
                value_of(s).is_some_and(|e| point(e, names).is_some())
                    || self.group(&b.stmts[i..], names) > 1
                    || match &s.kind {
                        StmtKind::If { then_block, else_block, .. } => {
                            self.block_forks(then_block, names) || else_block.as_ref().is_some_and(|b| self.block_forks(b, names))
                        }
                        StmtKind::While { body, .. } => self.block_forks(body, names),
                        StmtKind::Block(b) => self.block_forks(b, names),
                        StmtKind::Match { arms, .. } => arms.iter().any(|a| self.block_forks(&a.body, names)),
                        _ => false,
                    }
            })
    }

    /// How many `let`s and calls at the start of `stmts` call one of `names`
    /// without needing each other.
    fn group(&self, stmts: &[Stmt], names: &[String]) -> usize {
        let (mut made, mut read, mut written) = (Vec::new(), Vec::new(), Vec::new());
        let mut n = 0;
        for s in stmts {
            let (StmtKind::Let { init: e, .. } | StmtKind::Expr(e)) = &s.kind else { break };
            let (reads, writes) = (free(e), self.changes(e));
            let meets = |a: &[String], b: &[String]| a.iter().any(|x| b.contains(x));
            if !calls(e, names) || meets(&reads, &made) || meets(&reads, &written) || meets(&writes, &read) {
                break;
            }
            if let StmtKind::Let { name, .. } = &s.kind {
                // A later one must not hide what an earlier one uses.
                if made.contains(name) || read.contains(name) {
                    break;
                }
                made.push(name.clone());
            }
            read.extend(reads);
            written.extend(writes);
            n += 1;
        }
        n
    }

    /// Statements of `b` that make the only call of `names` on every way through
    /// the function, by address. `others` counts the calls outside `b`.
    pub(super) fn lone_calls(&self, b: &Block, names: &[String], others: usize, out: &mut HashSet<usize>) {
        let each: Vec<usize> = b.stmts.iter().map(|s| most_calls(s, names)).collect();
        let all: usize = each.iter().sum();
        for (s, own) in b.stmts.iter().zip(each) {
            let others = others + all - own;
            if others + own == 1 {
                out.insert(s as *const Stmt as usize);
            }
            let asked: usize = guards(s).into_iter().map(|e| count(e, names)).sum();
            for inner in blocks(s) {
                let twice = matches!(s.kind, StmtKind::While { .. }) as usize;
                self.lone_calls(inner, names, others + twice + asked, out);
            }
        }
    }

    /// Variables from outside `e` that it may change: what it lends as `&mut`,
    /// and what the function itself was lent, if it is used at all.
    fn changes(&self, e: &Expr) -> Vec<String> {
        let mut out = Vec::new();
        self.checked.writes(e, &mut out);
        out.extend(free(e).into_iter().filter(|n| matches!(self.local_ty(n), Some(Type::Ref(_, true)))));
        out
    }

    /// Statements of a block. In a parallel version, neighbours may be tasks.
    pub(super) fn stmts_into(&mut self, stmts: &'a [Stmt], out: &mut String) -> Result<(), String> {
        let mut i = 0;
        while i < stmts.len() {
            if self.forking {
                let n = self.group(&stmts[i..], &self.family());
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
        let paths = point(e, &self.family())?;
        if !paths.iter().all(|p| self.task_ok(at(e, p))) {
            return None;
        }
        // What one changes, neither the others nor the rest of `e` may use.
        let mut rest = e.clone();
        for p in &paths {
            let slot = at_mut(&mut rest, p);
            *slot = Expr { kind: ExprKind::Bool(true), span: slot.span };
        }
        let users: Vec<Vec<String>> = paths.iter().map(|p| free(at(e, p))).chain([free(&rest)]).collect();
        let apart = paths.iter().enumerate().all(|(i, p)| {
            let changed = self.changes(at(e, p));
            users.iter().enumerate().all(|(j, u)| i == j || !u.iter().any(|n| changed.contains(n)))
        });
        apart.then_some(paths)
    }

    /// Whether `e` may run beside other tasks: it has no effects and only reads
    /// storage that existed before it, or changes plain variables through `&mut`.
    fn task_ok(&self, e: &Expr) -> bool {
        fn plain(e: &Expr) -> bool {
            !matches!(
                e.kind,
                ExprKind::Closure(_) | ExprKind::CallValue(..) | ExprKind::Try(_)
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
        let changed = self.changes(e);
        if (!changed.is_empty() || lends(e)) && (has_block(e) || !lent(e).iter().all(|n| n.as_ref().is_some_and(|n| changed.contains(n)))) {
            return false;
        }
        let whole = [Stmt { kind: StmtKind::Expr(e.clone()), span: e.span }];
        free(e).iter().all(|name| match self.local_ty(name) {
            None => true,
            Some(t) if changed.contains(name) => {
                let t = if let Type::Ref(x, true) = &t { x } else { &t };
                !self.holds(t, true, &mut HashSet::new(), &|t| {
                    matches!(t, Type::Ref(..) | Type::String | Type::Str | Type::App(..) | Type::Fn(..) | Type::Dyn(_))
                })
            }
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
        let _ = writeln!(code, "        {} __all{} = {};", self.reg.ctype(ty), self.owner(ty)?, value);
        self.emit_scope_end(&mut code, "        ")?;
        self.pop_scope();
        let _ = write!(code, "        {}; }})", self.handed(ty, "__all"));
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
        for t in &frame.decls {
            let _ = write!(code, "{} ", t.declared());
        }
        let _ = write!(code, "{} __r{} = {}; ", self.reg.ctype(ty), self.owner(ty)?, value);
        for end in frame.drops.iter().rev() {
            let _ = write!(code, "{} ", end);
        }
        let _ = write!(code, "{}; }})", self.handed(ty, "__r"));
        Ok(code)
    }

    /// Runs `parts` as tasks and declares a variable for the value of each.
    fn fork(&mut self, parts: &[&'a Expr], out: &mut String) -> Result<Vec<String>, String> {
        let mut jobs = Vec::new();
        let mut names = Vec::new();
        let mut after = String::new();
        for &e in parts {
            let ty = self.type_of(e);
            let outside = std::mem::replace(&mut self.in_task, true);
            // It gets the address of what it changes, and copies of the rest.
            let changed = self.changes(e);
            let mut e = e;
            let mut vars: Vec<(String, String, String)> = Vec::new();
            self.push_scope();
            for n in free(e) {
                let Some(t) = self.local_ty(&n) else { continue };
                if !changed.contains(&n) || matches!(t, Type::Ref(..)) {
                    vars.push((n.clone(), self.reg.ctype(&t), format!("v_{n}")));
                    continue;
                }
                let t = Type::Ref(Box::new(t), true);
                vars.push((n.clone(), self.reg.ctype(&t), format!("&v_{n}")));
                self.declare_local(&n, t);
                let mut inside = e.clone();
                pass_on(&mut inside, &n);
                e = Box::leak(Box::new(inside));
            }
            let one = count(e, &self.family()) == 1;
            let alone = std::mem::replace(&mut self.alone, one);
            let code = self.task_code(e, &ty);
            self.alone = alone;
            self.pop_scope();
            let code = code?;
            self.in_task = outside;
            let ct = self.reg.ctype(&ty);
            let name = self.task_name();
            // Local task numbers restart in each function. Workers and their argument types have file scope.
            let job = format!("saanru_job{}_{}", name, mangle(&self.cur_fn));
            let mut w = String::from("typedef struct {");
            for (n, t, _) in &vars {
                let _ = write!(w, " {t} v_{n};");
            }
            // An error of one job leaves the results of those before it here.
            let owner = self.owner(&ty)?;
            let kept = if owner.is_empty() { "" } else { "*" };
            let _ = writeln!(w, " {ct} {kept}result; }} {job}_t;");
            let _ = writeln!(w, "static void {job}(saanru_cpu_scope* saanru_s, int saanru_d, void* arg) {{\n    {job}_t* t = ({job}_t*)arg;\n    (void)saanru_s; (void)saanru_d;");
            for (n, t, _) in &vars {
                let _ = writeln!(w, "    {t} v_{n} = t->v_{n};");
            }
            let _ = writeln!(w, "    {kept}t->result = {code};\n}}\n");
            self.workers.push_str(&w);
            let mut fields: Vec<String> = vars.iter().map(|(n, _, v)| format!(".v_{n} = {v}")).collect();
            if kept.is_empty() {
                let _ = writeln!(after, "        {ct} v_{name} = a{name}.result;");
            } else {
                let _ = writeln!(out, "        {ct} v_{name}{owner} = {{0}};");
                fields.push(format!(".result = &v_{name}"));
            }
            if fields.is_empty() {
                fields.push("0".to_string());
            }
            let _ = writeln!(out, "        {job}_t a{name} = {{ {} }};", fields.join(", "));
            jobs.push(job);
            names.push((name, ty));
        }
        let args: Vec<String> = names.iter().map(|(n, _)| format!("&a{n}")).collect();
        let _ = writeln!(
            out,
            "        saanru_fork(saanru_s, saanru_d + {}, {}, (const saanru_job[]){{ {} }}, (void* const[]){{ {} }});",
            self.levels,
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
        if self.gpu.contains(name) && !self.gpu_family.contains(&self.cur_fn) {
            return format!("{}_gpu(", self.fn_c(name));
        }
        // The serial version stays serial.
        let related = self.forked.get(name).is_some_and(|f| f.contains(&self.cur_fn));
        if !self.forked.contains_key(name) || related && !self.forking {
            return format!("{}(", self.fn_c(name));
        }
        // A call beside others counts as a split, or there would be no end of tasks.
        let scope = match (self.forking && related, self.alone) {
            (false, _) => "NULL, 0",
            (_, true) => "saanru_s, saanru_d",
            (_, false) => return format!("{}_par(saanru_s, saanru_d + {}, ", self.fn_c(name), self.levels),
        };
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
    pub(super) fn fork_guard(&mut self, f: &FnDecl) -> String {
        let args: Vec<String> = f.params.iter().map(|(n, t)| self.handed(t, &format!("v_{n}"))).collect();
        format!(
            "    if (saanru_d >= (saanru_s ? {} : {}) || (!saanru_s && saanru_cpu_pool_inside)) return {}({});\n",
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

fn calls(e: &Expr, names: &[String]) -> bool {
    count(e, names) > 0
}

fn count(e: &Expr, names: &[String]) -> usize {
    let mut all = Vec::new();
    collect_calls_expr(e, &mut all);
    all.iter().filter(|c| names.iter().any(|name| *c == name || c.starts_with("::") && name.ends_with(c.as_str()))).count()
}

/// How many levels of two calls each make as many calls as a round of `b` does.
pub(super) fn levels(b: &Block, names: &[String]) -> u32 {
    let most: usize = b.stmts.iter().map(|s| most_calls(s, names)).sum();
    most.max(2).next_power_of_two().ilog2()
}

/// How many calls of `names` a statement makes at most, a loop counting as two rounds.
fn most_calls(s: &Stmt, names: &[String]) -> usize {
    let own: usize = crate::range::stmt_exprs(s).into_iter().chain(guards(s)).map(|e| count(e, names)).sum();
    let inner = blocks(s).into_iter().map(|b| b.stmts.iter().map(|s| most_calls(s, names)).sum()).max().unwrap_or(0);
    if matches!(s.kind, StmtKind::While { .. }) { 2 * (own + inner) } else { own + inner }
}

/// The guards of a `match`: before one arm runs, all of them may.
fn guards(s: &Stmt) -> Vec<&Expr> {
    if let StmtKind::Match { arms, .. } = &s.kind { arms.iter().filter_map(MatchArm::guard).collect() } else { Vec::new() }
}

fn blocks(s: &Stmt) -> Vec<&Block> {
    match &s.kind {
        StmtKind::If { then_block, else_block, .. } => std::iter::once(then_block).chain(else_block).collect(),
        StmtKind::While { body, .. } | StmtKind::Block(body) => vec![body],
        StmtKind::Match { arms, .. } => arms.iter().map(|a| &a.body).collect(),
        _ => Vec::new(),
    }
}

/// The variables that `e` lends as `&mut`, `None` for anything else it lends.
fn lent(e: &Expr) -> Vec<Option<String>> {
    let own = if let ExprKind::Borrow(x, true) = &e.kind { Some(root_var(x).map(str::to_string)) } else { None };
    own.into_iter().chain(e.children().into_iter().flat_map(lent)).collect()
}

fn lends(e: &Expr) -> bool {
    !lent(e).is_empty()
}

fn has_block(e: &Expr) -> bool {
    matches!(e.kind, ExprKind::Value(_)) || e.children().into_iter().any(has_block)
}

/// Writes `n` for `&mut n`, where `n` has become a reference itself.
fn pass_on(e: &mut Expr, n: &str) {
    if matches!(&e.kind, ExprKind::Borrow(x, true) if matches!(&x.kind, ExprKind::Var(m) if m == n)) {
        e.kind = ExprKind::Var(n.to_string());
    }
    e.children_mut().into_iter().for_each(|x| pass_on(x, n));
}

/// Groups of functions that call each other, or themselves: `next` says which
/// ones each calls.
fn rings(next: &[Vec<usize>]) -> Vec<Vec<usize>> {
    let mut back = vec![Vec::new(); next.len()];
    for (i, to) in next.iter().enumerate() {
        to.iter().for_each(|j| back[*j].push(i));
    }
    let reach = |from: usize, next: &[Vec<usize>]| {
        let mut seen = HashSet::new();
        let mut todo = next[from].clone();
        while let Some(i) = todo.pop() {
            if seen.insert(i) {
                todo.extend(&next[i]);
            }
        }
        seen
    };
    let mut done = vec![false; next.len()];
    let mut out = Vec::new();
    for i in 0..next.len() {
        // Most functions call only what is before them.
        if done[i] || next[i].is_empty() || back[i].is_empty() {
            continue;
        }
        let (to, from) = (reach(i, next), reach(i, &back));
        let mut ring: Vec<usize> = to.intersection(&from).copied().collect();
        ring.sort_unstable();
        if ring.contains(&i) {
            ring.iter().for_each(|j| done[*j] = true);
            out.push(ring);
        }
    }
    out
}

pub(super) fn value_of(s: &Stmt) -> Option<&Expr> {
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

/// Where in `e` calls of `names` can become tasks: paths to two or more
/// expressions that are evaluated one after the other, with nothing before or
/// between them that could be noticed.
fn point(e: &Expr, names: &[String]) -> Option<Vec<Vec<usize>>> {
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
    let heavy: Vec<usize> = (0..children.len()).filter(|i| calls(children[*i], names)).collect();
    let last = *heavy.last()?;
    if (0..last).any(|i| !heavy.contains(&i) && !quiet(children[i])) {
        return None;
    }
    if heavy.len() == 1 {
        let inner = point(children[last], names)?;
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
