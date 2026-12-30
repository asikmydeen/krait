//! Whether a function could keep a view of a text that it only gets for the call, when all that
//! outlives the call and could have one are functions: a closure that uses the text is the only
//! way there. A `&mut Window` with an `update` in it is no reason to refuse `w.click(name)`.
//!
//! This follows the text through the body and through what that calls. What it does not know
//! counts as keeping it.

use std::collections::HashSet;

use super::*;

/// Whether `f` may keep the text in its parameter `index`.
pub(super) fn keeps_text(f: &FnDecl, index: usize, decls: &HashMap<String, &FnDecl>, checked: &Checked) -> bool {
    let mut todo = vec![(f, index)];
    let mut seen: HashSet<(&str, usize)> = HashSet::new();
    while let Some((f, index)) = todo.pop() {
        if !seen.insert((&f.name, index)) {
            continue;
        }
        if f.is_extern || f.foreign.is_some() || f.is_async {
            return true;
        }
        let mut flow = Flow { decls, checked, own: f.params.iter().map(|(n, _)| n.clone()).collect(), views: HashSet::new(), keeps: false, calls: Vec::new() };
        flow.views.extend(f.params.get(index).map(|(n, _)| n.clone()));
        // A loop can use a variable before the line that puts the text there.
        loop {
            let before = flow.views.len() + flow.own.len();
            flow.calls.clear();
            flow.block(&f.body);
            if flow.keeps {
                return true;
            }
            if flow.views.len() + flow.own.len() == before {
                break;
            }
        }
        todo.append(&mut flow.calls);
    }
    false
}

struct Flow<'a> {
    decls: &'a HashMap<String, &'a FnDecl>,
    checked: &'a Checked,
    /// All variables, which hide functions with their names.
    own: HashSet<String>,
    /// Those that may have a view of the text.
    views: HashSet<String>,
    keeps: bool,
    /// Which parameters of other functions get one.
    calls: Vec<(&'a FnDecl, usize)>,
}

impl<'a> Flow<'a> {
    fn block(&mut self, b: &Block) {
        for s in &b.stmts {
            match &s.kind {
                StmtKind::Let { name, init, .. } => {
                    self.own.insert(name.clone());
                    if self.expr(init) {
                        self.views.insert(name.clone());
                    }
                }
                StmtKind::Assign { target, value } => {
                    self.expr(target);
                    if self.expr(value) {
                        self.taint(target);
                    }
                }
                StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => {
                    self.expr(e);
                }
                StmtKind::If { cond, then_block, else_block } => {
                    self.expr(cond);
                    self.block(then_block);
                    else_block.iter().for_each(|b| self.block(b));
                }
                StmtKind::While { cond, body, .. } => {
                    self.expr(cond);
                    self.block(body);
                }
                StmtKind::Block(b) => self.block(b),
                StmtKind::Match { scrutinee, arms } => {
                    let has = self.expr(scrutinee);
                    for a in arms {
                        let names = a.pattern.binding_names();
                        self.own.extend(names.iter().cloned());
                        if has {
                            self.views.extend(names);
                        }
                        self.block(&a.body);
                    }
                }
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }

    /// The variable that `place` is a part of has a view of the text from now on.
    fn taint(&mut self, place: &Expr) {
        match &place.kind {
            ExprKind::Var(n) => {
                self.views.insert(n.clone());
            }
            // The place that a call gives can be in any of its arguments.
            _ => place.children().into_iter().for_each(|x| self.taint(x)),
        }
    }

    /// Whether the value of `e` may have a view of the text.
    fn expr(&mut self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Var(n) => self.views.contains(n),
            ExprKind::Closure(c) => {
                self.keeps |= free_vars(&c.body, &c.params).iter().any(|n| self.views.contains(n));
                self.own.extend(c.params.iter().map(|(n, _)| n.clone()));
                self.block(&c.body);
                false
            }
            ExprKind::Value(b) => {
                self.block(b);
                free_vars(b, &[]).iter().any(|n| self.views.contains(n))
            }
            ExprKind::Unary(_, x) => {
                self.expr(x);
                false
            }
            ExprKind::Binary(_, a, b) => {
                self.expr(a);
                self.expr(b);
                false
            }
            ExprKind::Call(name, args) => {
                let has: Vec<bool> = args.iter().map(|a| self.expr(a)).collect();
                let targets = match self.decls.get(name) {
                    _ if self.own.contains(name) => Vec::new(),
                    Some(f) => vec![*f],
                    None if is_builtin(name) => return self.builtin(name, args, &has),
                    None => Vec::new(),
                };
                self.call(&targets, &args.iter().collect::<Vec<_>>(), &has)
            }
            ExprKind::MethodCall(base, m, args) => {
                let all: Vec<&Expr> = std::iter::once(&**base).chain(args).collect();
                let has: Vec<bool> = all.iter().map(|a| self.expr(a)).collect();
                // Whose method it is only the checker knows.
                let is_it = |f: &&&FnDecl| before_types(&f.name).ends_with(&format!("::{}", m));
                let targets: Vec<&FnDecl> = if has.contains(&true) { self.decls.values().filter(is_it).copied().collect() } else { return false };
                if m == "clone" && targets.is_empty() {
                    return true;
                }
                self.call(&targets, &all, &has)
            }
            ExprKind::GenericCall(..) | ExprKind::GenericMethod(..) | ExprKind::CallValue(..) => {
                let has = self.children(e);
                self.keeps |= has;
                has
            }
            _ => self.children(e),
        }
    }

    fn children(&mut self, e: &Expr) -> bool {
        e.children().into_iter().fold(false, |has, x| self.expr(x) | has)
    }

    /// Calls one of `targets`, or something unknown if there is none. `has` says which
    /// arguments have a view of the text.
    fn call(&mut self, targets: &[&'a FnDecl], args: &[&Expr], has: &[bool]) -> bool {
        if !has.contains(&true) {
            return false;
        }
        self.keeps |= targets.is_empty();
        let mut gives = false;
        for f in targets {
            // A function that it gives has no text, or a closure here had it.
            gives |= self.contains(&f.ret, &|t| matches!(t, Type::Ref(..)) || is_view(t));
            for (i, (_, t)) in f.params.iter().enumerate() {
                let inner = if let Type::Ref(t, _) = t { t } else { t };
                if !self.holds(inner) {
                    continue;
                }
                if has.get(i) == Some(&true) {
                    self.calls.push((f, i));
                } else if let Some(a) = args.get(i).filter(|_| self.shows(inner)) {
                    // It can get the text from the others.
                    self.taint(a);
                }
            }
        }
        gives
    }

    fn builtin(&mut self, name: &str, args: &[Expr], has: &[bool]) -> bool {
        if !has.contains(&true) {
            return false;
        }
        if name == "buffer_set" {
            args.iter().take(1).for_each(|a| self.taint(a));
        }
        let gives = BUILTINS.iter().find(|(n, _)| *n == name).and_then(|(_, takes)| takes.rsplit_once(") -> ")).map_or("", |(_, ret)| ret);
        !matches!(gives, "" | "String" | "i64" | "f64" | "bool" | "u8" | "CStr" | "Buffer<u8>" | "Buffer<i64>")
    }

    /// Whether a value of type `t` can have a view of a text in it, also as far as `t` is
    /// not known.
    fn holds(&self, t: &Type) -> bool {
        self.contains(t, &|t| matches!(t, Type::Fn(..) | Type::Ref(..)) || is_view(t))
    }

    /// The same without functions, which only get one from a closure.
    fn shows(&self, t: &Type) -> bool {
        self.contains(t, &is_view)
    }

    fn contains(&self, t: &Type, leaf: &dyn Fn(&Type) -> bool) -> bool {
        type_contains(t, &self.checked.structs, &self.checked.enums, leaf)
    }
}

fn is_view(t: &Type) -> bool {
    matches!(t, Type::Str | Type::Dyn(_) | Type::Param(_) | Type::Open(_)) || matches!(t, Type::App(n, _) if n != "Buffer")
}

/// `a::B<i64>::name` for `a::B<i64>::name<str>`.
fn before_types(name: &str) -> &str {
    if !name.ends_with('>') {
        return name;
    }
    let mut depth = 0;
    for (i, c) in name.char_indices().rev() {
        match c {
            '>' if !name[..i].ends_with('-') => depth += 1,
            '<' => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return &name[..i];
        }
    }
    name
}
