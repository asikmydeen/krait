//! What a function or a piece of code does with storage it was lent.
//!
//! Copies of a `Buffer` share their elements, so code that holds one can write
//! what others read, even through `&`. This analysis finds variables that are
//! only read: nothing is written through them and no second handle to their
//! storage is made. Threads may then share that storage. It knows a fixed list
//! of harmless uses, and everything else counts as a write.

use crate::ast::*;
use crate::range::stmt_exprs;
use std::cell::RefCell;
use std::collections::HashMap;

pub struct Sharing<'a> {
    fns: HashMap<&'a str, &'a FnDecl>,
    structs: &'a HashMap<String, Vec<(String, Type)>>,
    enums: &'a HashMap<String, Vec<(String, Vec<Type>)>>,
    traits: &'a std::collections::HashSet<(String, String)>,
    /// Parameters looked at so far. One being looked at counts as only read:
    /// a write anywhere in the recursion is still found where it happens.
    params: RefCell<HashMap<(String, usize), bool>>,
}

impl<'a> Sharing<'a> {
    pub fn new(program: &'a Program, checked: &'a crate::check::Checked) -> Sharing<'a> {
        let fns = program.items.iter().filter_map(|i| match i {
            Item::Fn(f) if !f.is_extern => Some((f.name.as_str(), f)),
            _ => None,
        });
        Sharing {
            fns: fns.collect(),
            structs: &checked.structs,
            enums: &checked.enums,
            traits: &checked.type_traits,
            params: RefCell::new(HashMap::new()),
        }
    }

    /// Whether a value of type `t` can lead to a `Buffer`, or to code or data
    /// that the type does not tell.
    pub fn has_handle(&self, t: &Type) -> bool {
        self.finds(t, &mut Vec::new(), &|t| matches!(t, Type::App(..) | Type::Fn(..) | Type::Ptr) || matches!(t, Type::Named(n) if n == crate::check::port::PORT_END))
    }

    /// Whether a value of type `t` can lead to a `Buffer`, or to a port, of which each thread has an
    /// end of its own. Function values are left out: `spawn` does not take those that hide one.
    pub fn has_buffer(&self, t: &Type) -> bool {
        self.finds(t, &mut Vec::new(), &|t| matches!(t, Type::App(..)) || matches!(t, Type::Named(n) if n == crate::check::port::PORT_END))
    }

    fn finds(&self, t: &Type, seen: &mut Vec<String>, leaf: &dyn Fn(&Type) -> bool) -> bool {
        if leaf(t) {
            return true;
        }
        match t {
            Type::Array(x, _) | Type::Ref(x, _) => self.finds(x, seen, leaf),
            Type::Tuple(ts) => ts.iter().any(|t| self.finds(t, seen, leaf)),
            Type::Dyn(tr) => {
                self.traits.iter().filter(|(_, x)| x == tr).any(|(n, _)| self.finds(&Type::Named(n.clone()), seen, leaf))
            }
            Type::Named(n) if !seen.contains(n) => {
                seen.push(n.clone());
                self.structs.get(n).is_some_and(|fs| fs.iter().any(|(_, t)| self.finds(t, seen, leaf)))
                    || self.enums.get(n).is_some_and(|vs| vs.iter().any(|(_, p)| p.iter().any(|t| self.finds(t, seen, leaf))))
            }
            _ => false,
        }
    }

    /// Whether `stmts` only read what the variable `name`, of type `t`, leads to.
    pub fn only_reads(&self, stmts: &[Stmt], name: &str, t: &Type) -> bool {
        let root = Root { name, t: strip(t) };
        stmts.iter().all(|s| self.stmt(s, &root))
    }

    fn param(&self, f: &FnDecl, i: usize) -> bool {
        let Some((name, t)) = f.params.get(i) else { return false };
        if !matches!(t, Type::Ref(_, false)) {
            return false;
        }
        let key = (f.name.clone(), i);
        if let Some(known) = self.params.borrow().get(&key) {
            return *known;
        }
        self.params.borrow_mut().insert(key.clone(), true);
        let root = Root { name, t: strip(t) };
        let ok = f.requires.iter().chain(&f.ensures).all(|e| self.expr(e, &root)) && self.only_reads(&f.body.stmts, name, t);
        if !ok {
            // What was found meanwhile may have relied on this one.
            let mut params = self.params.borrow_mut();
            params.retain(|_, known| !*known);
            params.insert(key, false);
        }
        ok
    }

    fn stmt(&self, s: &Stmt, r: &Root) -> bool {
        let declares = match &s.kind {
            StmtKind::Let { name, .. } => name == r.name,
            StmtKind::Match { arms, .. } => arms.iter().any(|a| a.pattern.binding_names().iter().any(|n| n == r.name)),
            _ => false,
        };
        if declares || matches!(&s.kind, StmtKind::Assign { target, .. } if crate::check::root_name(target) == Some(r.name)) {
            return false;
        }
        let blocks: Vec<&Block> = match &s.kind {
            StmtKind::If { then_block, else_block, .. } => std::iter::once(then_block).chain(else_block).collect(),
            StmtKind::While { body, .. } => vec![body],
            StmtKind::Block(b) => vec![b],
            StmtKind::Match { arms, .. } => arms.iter().map(|a| &a.body).collect(),
            _ => Vec::new(),
        };
        // What an arm binds from an enum is another name for a part of it.
        if let StmtKind::Match { scrutinee, arms } = &s.kind {
            if self.on_root(scrutinee, r) {
                return self.indexes(scrutinee, r) && self.place(scrutinee, r).is_some_and(|t| arms.iter().all(|a| self.arm(a, &t, r)));
            }
        }
        let conditions: &[Expr] = if let StmtKind::While { invariants, .. } = &s.kind { invariants } else { &[] };
        stmt_exprs(s).into_iter().chain(conditions).all(|e| self.expr(e, r)) && blocks.iter().all(|b| self.block(b, r))
    }

    fn arm(&self, arm: &MatchArm, t: &Type, r: &Root) -> bool {
        self.block(&arm.body, r) && self.bindings(&arm.pattern, t).is_some_and(|all| {
            all.iter().all(|(name, t)| !self.has_handle(t) || self.only_reads(&arm.body.stmts, name, t))
        })
    }

    /// The names a pattern for a `t` binds, and their types.
    fn bindings(&self, p: &Pattern, t: &Type) -> Option<Vec<(String, Type)>> {
        match p {
            Pattern::Wildcard | Pattern::Lit(_) | Pattern::Range { .. } => Some(Vec::new()),
            Pattern::Name(name, inside) => {
                let mut all = vec![(name.clone(), t.clone())];
                if let Some(p) = inside {
                    all.extend(self.bindings(p, t)?);
                }
                Some(all)
            }
            Pattern::Or(alts) => alts.iter().try_fold(Vec::new(), |mut all, p| {
                all.extend(self.bindings(p, t)?);
                Some(all)
            }),
            Pattern::Tuple(parts) => {
                let Type::Tuple(ts) = strip(t) else { return parts.is_empty().then(Vec::new) };
                parts.iter().enumerate().try_fold(Vec::new(), |mut all, (i, p)| {
                    all.extend(self.bindings(p, ts.get(i)?)?);
                    Some(all)
                })
            }
            Pattern::Struct { fields, .. } => {
                let Type::Named(n) = strip(t) else { return None };
                let known = self.structs.get(n)?;
                fields.iter().try_fold(Vec::new(), |mut all, (f, p)| {
                    all.extend(self.bindings(p, &known.iter().find(|(g, _)| g == f)?.1)?);
                    Some(all)
                })
            }
            Pattern::Variant { variant, parts, .. } => {
                let Type::Named(n) = strip(t) else { return None };
                let (_, payload) = self.enums.get(n)?.iter().find(|(v, _)| v == variant)?;
                if payload.len() != parts.len() {
                    return None;
                }
                parts.iter().zip(payload).try_fold(Vec::new(), |mut all, (p, t)| {
                    all.extend(self.bindings(p, t)?);
                    Some(all)
                })
            }
        }
    }

    fn block(&self, b: &Block, r: &Root) -> bool {
        b.stmts.iter().all(|s| self.stmt(s, r))
    }

    fn expr(&self, e: &Expr, r: &Root) -> bool {
        if self.on_root(e, r) {
            // The value is copied: harmless, unless the copy is a handle.
            return self.indexes(e, r) && self.place(e, r).is_some_and(|t| !self.has_handle(&t));
        }
        match &e.kind {
            ExprKind::Var(_) => true,
            ExprKind::Closure(cl) => !free_vars(&cl.body, &cl.params).iter().any(|n| n == r.name),
            ExprKind::Value(b) => self.block(b, r),
            ExprKind::Borrow(x, _) => !self.on_root(x, r) && self.expr(x, r),
            ExprKind::Call(f, _) if f == r.name => false,
            ExprKind::Call(f, args) => match self.fns.get(f.as_str()) {
                Some(d) => args.iter().enumerate().all(|(i, a)| self.arg(d, i, a, r)),
                None => args.iter().enumerate().all(|(i, a)| self.builtin_arg(f, i, a, r)),
            },
            ExprKind::MethodCall(base, m, args) => {
                if !self.on_root(base, r) {
                    // Which function runs is unknown here, so `r` may only be
                    // passed as a plain value.
                    return self.expr(base, r) && args.iter().all(|a| self.expr(a, r));
                }
                let Some(t) = self.place(base, r) else { return false };
                let Some(d) = self.fns.get(format!("{}::{}", t, m).as_str()) else { return false };
                self.indexes(base, r) && self.param(d, 0) && args.iter().enumerate().all(|(i, a)| self.arg(d, i + 1, a, r))
            }
            _ => e.children().into_iter().all(|x| self.expr(x, r)),
        }
    }

    fn arg(&self, d: &FnDecl, i: usize, a: &Expr, r: &Root) -> bool {
        let place = if let ExprKind::Borrow(x, _) = &a.kind { x } else { a };
        if !self.on_root(place, r) {
            return self.expr(a, r);
        }
        match d.params.get(i) {
            Some((_, Type::Ref(..))) => self.indexes(place, r) && self.param(d, i),
            _ => self.expr(a, r),
        }
    }

    fn builtin_arg(&self, f: &str, i: usize, a: &Expr, r: &Root) -> bool {
        let place = if let ExprKind::Borrow(x, _) = &a.kind { x } else { a };
        if !self.on_root(place, r) {
            return self.expr(a, r);
        }
        let Some(t) = self.place(place, r) else { return false };
        let reads = match f {
            "len" | "buffer_len" | "print" | "println" => i == 0 || f.starts_with("print"),
            "buffer_get" => i == 0 && matches!(&t, Type::App(_, el) if !self.has_handle(&el[0])),
            _ => false,
        };
        self.indexes(place, r) && (reads || !matches!(a.kind, ExprKind::Borrow(..)) && !self.has_handle(&t))
    }

    fn on_root(&self, e: &Expr, r: &Root) -> bool {
        crate::check::root_name(e) == Some(r.name)
    }

    /// The expressions that choose the elements of a place.
    fn indexes(&self, e: &Expr, r: &Root) -> bool {
        match &e.kind {
            ExprKind::Index(b, i) => self.indexes(b, r) && self.expr(i, r),
            ExprKind::Field(b, _) => self.indexes(b, r),
            _ => true,
        }
    }

    fn place(&self, e: &Expr, r: &Root) -> Option<Type> {
        let t = match &e.kind {
            ExprKind::Var(_) => r.t.clone(),
            ExprKind::Index(b, _) => crate::check::indexable_elem(&self.place(b, r)?, self.structs)?,
            ExprKind::Field(b, f) => match self.place(b, r)? {
                Type::Named(n) => self.structs.get(&n)?.iter().find(|(x, _)| x == f)?.1.clone(),
                Type::Tuple(ts) => ts.get(f.parse::<usize>().ok()?)?.clone(),
                _ => return None,
            },
            _ => return None,
        };
        Some(strip(&t).clone())
    }
}

struct Root<'r> {
    name: &'r str,
    t: &'r Type,
}

fn strip(t: &Type) -> &Type {
    if let Type::Ref(x, _) = t { strip(x) } else { t }
}
