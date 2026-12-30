//! Type arguments that a later use decides: `let mut v = std::vec::empty();` says
//! nothing about the elements, `v.push(1)` does.
//!
//! What a use decides goes into the next expansion of the program, which is then
//! checked with the real types. So this only has to find types, not judge them, and
//! what it finds must follow from a use: nothing here may guess.

use super::*;
use crate::mono::{is_builtin_generic, lent, Generic, TraitRegistry, LENT};

#[derive(Default)]
struct Hole {
    /// What it turned out to be, which can have holes itself. An integer literal
    /// leaves the kind of number to later uses.
    is: Option<Type>,
    /// What it is when no use decides it.
    default: Option<Type>,
    /// The use that decided it.
    at: Span,
    /// A use that would have decided it has no type, because of another error.
    failed: bool,
}

#[derive(Default)]
pub(super) struct Holes {
    list: Vec<Hole>,
    /// Type arguments with holes, by the position of what needs them.
    uses: Vec<(Span, Vec<Type>)>,
}

/// `base<args>` under the name of its specialization, if the program has that already.
pub(super) fn applied(base: &str, args: Vec<Type>, reg: &TraitRegistry) -> Type {
    if let (LENT, [of]) = (base, args.as_slice()) {
        if !mentions(of, &|t| matches!(t, Type::Open(_) | Type::Never | Type::Param(_))) {
            return lent(of.clone());
        }
    }
    let name = crate::mono::spec_name(base, &args);
    if !is_builtin_generic(base) && reg.specialized.contains_key(&name) {
        return Type::Named(name);
    }
    Type::App(base.to_string(), args)
}

/// The type `T` whose `Lent<T>` takes a `t`.
pub(super) fn owner(t: &Type) -> Type {
    match t {
        Type::Str => Type::String,
        Type::Ref(t, _) => owner(t),
        Type::App(b, ts) if b == LENT && ts.len() == 1 => ts[0].clone(),
        t => t.clone(),
    }
}

/// Whether `t` is a generic struct or enum the program has no specialization of yet.
pub(super) fn unexpanded(t: &Type) -> bool {
    matches!(t, Type::App(b, _) if !is_builtin_generic(b))
}

/// Whether `leaf` holds for `t` or a type it is written with.
fn mentions(t: &Type, leaf: &dyn Fn(&Type) -> bool) -> bool {
    let any = |ts: &[Type]| ts.iter().any(|t| mentions(t, leaf));
    leaf(t)
        || match t {
            Type::App(_, ts) | Type::Tuple(ts) => any(ts),
            Type::Ref(t, _) | Type::Array(t, _) => mentions(t, leaf),
            Type::Fn(ps, r) => any(ps) || mentions(r, leaf),
            _ => false,
        }
}

/// `t` with `i64` for integer literals, as `let x = 1;` has it.
pub(super) fn pinned(t: &Type) -> Type {
    replaced(t, &mut |t| (*t == Type::IntLit).then_some(Type::I64))
}

/// `t` with the types it is written with replaced where `by` gives another.
fn replaced(t: &Type, by: &mut dyn FnMut(&Type) -> Option<Type>) -> Type {
    if let Some(other) = by(t) {
        return other;
    }
    match t {
        Type::App(b, ts) => Type::App(b.clone(), ts.iter().map(|t| replaced(t, by)).collect()),
        Type::Tuple(ts) => Type::Tuple(ts.iter().map(|t| replaced(t, by)).collect()),
        Type::Ref(t, m) => Type::Ref(Box::new(replaced(t, by)), *m),
        Type::Array(t, n) => Type::Array(Box::new(replaced(t, by)), *n),
        Type::Fn(ps, r) => Type::Fn(ps.iter().map(|t| replaced(t, by)).collect(), Box::new(replaced(r, by))),
        t => t.clone(),
    }
}

/// The variable whose type decides the type of `e`.
fn holder(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Index(x, _) | ExprKind::Field(x, _) | ExprKind::Borrow(x, _) | ExprKind::MethodCall(x, _, _) => holder(x),
        _ => None,
    }
}

impl FnCtx<'_> {
    pub(super) fn has_open(&self) -> bool {
        !self.holes.list.is_empty()
    }

    /// The argument for the type parameter `p` of what gives a `ret`, which later uses have
    /// to decide.
    pub(super) fn leave_open(&mut self, p: &str, ret: &Type) -> Type {
        let default = if let Type::App(base, ts) = ret {
            let types = self.registry.defaults.get(base).map_or(&[][..], Vec::as_slice);
            let at = ts.iter().position(|t| matches!(t, Type::Param(n) if n == p));
            at.and_then(|at| types.get((at + types.len()).checked_sub(ts.len())?)).cloned()
        } else {
            None
        };
        self.holes.list.push(Hole { default, ..Hole::default() });
        Type::Open(self.holes.list.len() - 1)
    }

    /// Records the type arguments of what is at `span`, now or once they are known.
    pub(super) fn record(&mut self, span: Span, targs: Vec<Type>) {
        if targs.iter().any(|t| mentions(t, &|t| matches!(t, Type::Open(_)))) {
            self.holes.uses.push((span, targs));
        } else {
            self.infers.found.insert((self.fn_name.clone(), span), targs);
        }
    }

    /// `t` with everything decided so far.
    pub(super) fn known(&self, t: &Type) -> Type {
        let all = |ts: &[Type]| ts.iter().map(|t| self.known(t)).collect::<Vec<_>>();
        match t {
            Type::Open(n) => match &self.holes.list[*n].is {
                None | Some(Type::IntLit) => t.clone(),
                Some(t) => self.known(t),
            },
            Type::App(b, ts) => applied(b, all(ts), self.registry),
            Type::Ref(t, m) => Type::Ref(Box::new(self.known(t)), *m),
            Type::Array(t, n) => Type::Array(Box::new(self.known(t)), *n),
            Type::Tuple(ts) => Type::Tuple(all(ts)),
            Type::Fn(ps, r) => Type::Fn(all(ps), Box::new(self.known(r))),
            t => t.clone(),
        }
    }

    /// Lets a use at `at`, which needs `a` and `b` to be the same type, decide what
    /// either leaves open. Gives both as they are then, or `None` if nothing is open.
    pub(super) fn settle(&mut self, a: &Type, b: &Type, at: Span) -> Option<(Type, Type)> {
        if !self.has_open() {
            return None;
        }
        let (x, y) = (self.known(a), self.known(b));
        self.meet(&x, &y, at);
        Some((self.known(a), self.known(b)))
    }

    /// `t` after `settle` with `want`.
    pub(super) fn settled(&mut self, t: Type, want: &Type, at: Span) -> Type {
        self.settle(&t, want, at).map_or(t, |(t, _)| t)
    }

    fn meet(&mut self, a: &Type, b: &Type, at: Span) {
        match (a, b) {
            (Type::App(l, ts), t) | (t, Type::App(l, ts)) if l == LENT && ts.len() == 1 => self.meet(&ts[0], &owner(t), at),
            // Reading a reference gives what it refers to.
            (Type::Ref(a, _), b) | (b, Type::Ref(a, _)) => self.meet(a, b, at),
            (Type::Open(n), Type::Open(m)) if n == m => {}
            (Type::Open(n), Type::Open(m)) => {
                let (from, to) = if self.holes.list[*n].is.is_none() { (n, m) } else { (m, n) };
                let (failed, default) = (self.holes.list[*from].failed, self.holes.list[*from].default.take());
                let hole = &mut self.holes.list[*to];
                (hole.failed, hole.default) = (hole.failed || failed, hole.default.take().or(default));
                self.decide(*from, Type::Open(*to), at);
            }
            (Type::Open(n), Type::Never) | (Type::Never, Type::Open(n)) => self.holes.list[*n].failed = true,
            (Type::Open(n), t) | (t, Type::Open(n)) => {
                let fits = match &self.holes.list[*n].is {
                    None => !mentions(t, &|t| matches!(t, Type::Never) || *t == Type::Open(*n)),
                    Some(is) => *is == Type::IntLit && *t != Type::IntLit && t.is_numeric(),
                };
                if fits && *t == Type::IntLit {
                    self.decide(*n, Type::IntLit, at);
                } else if fits {
                    // The numbers in `(1, "a")` are as open as one alone.
                    let t = replaced(t, &mut |t| (*t == Type::IntLit).then(|| self.literal(at)));
                    self.decide(*n, t, at);
                }
            }
            (Type::App(b, xs), Type::App(c, ys)) if b == c => self.meet_all(xs, ys, at),
            (Type::App(b, xs), Type::Named(n)) | (Type::Named(n), Type::App(b, xs)) => {
                if let Some((_, ys)) = self.registry.specialized.get(n).filter(|(c, _)| b == c) {
                    self.meet_all(xs, ys, at);
                }
            }
            (Type::Tuple(xs), Type::Tuple(ys)) => self.meet_all(xs, ys, at),
            (Type::Array(x, _), Type::Array(y, _)) => self.meet(x, y, at),
            (Type::Fn(xs, x), Type::Fn(ys, y)) => {
                self.meet_all(xs, ys, at);
                self.meet(x, y, at);
            }
            _ => {}
        }
    }

    fn decide(&mut self, n: usize, is: Type, at: Span) {
        let hole = &mut self.holes.list[n];
        (hole.is, hole.at) = (Some(is), at);
    }

    /// The type of an integer literal, for later uses to decide.
    fn literal(&mut self, at: Span) -> Type {
        self.holes.list.push(Hole { is: Some(Type::IntLit), at, ..Hole::default() });
        Type::Open(self.holes.list.len() - 1)
    }

    fn meet_all(&mut self, xs: &[Type], ys: &[Type], at: Span) {
        xs.iter().zip(ys).for_each(|(x, y)| self.meet(x, y, at));
    }

    /// The type of `e` for the code around it, which may decide it. A type that is
    /// still open is no type there, so that nothing complains about it.
    pub(super) fn seen(&mut self, e: &Expr, t: Type) -> Type {
        if !self.has_open() {
            return t;
        }
        // What wants a `dyn` takes many types.
        let want = self.wanted.get(&(e as *const Expr as usize)).filter(|w| !matches!(w, Type::Dyn(_)));
        if let Some(want) = want.cloned() {
            self.settle(&t, &want, e.span);
        }
        match self.known(&t) {
            Type::Open(n) if self.holes.list[n].is.is_none() => Type::Never,
            Type::Open(_) => Type::IntLit,
            t => t,
        }
    }

    /// The type of an argument for a parameter of type `p`.
    pub(super) fn argument(&mut self, a: &Expr, p: Option<&Type>) -> Type {
        match (&a.kind, p) {
            (ExprKind::Borrow(place, m), p) => {
                if let Some(Type::Ref(p, _)) = p {
                    self.expect(place, p, true);
                }
                Type::Ref(Box::new(self.place_expr(place)), *m)
            }
            (_, Some(p)) => self.arg_expr(a, p),
            (_, None) => self.expr(a),
        }
    }

    /// `base<ts>.method(args)` before the program has that specialization, for what
    /// the arguments say about `ts`.
    pub(super) fn open_method(&mut self, base: &str, ts: &[Type], method: &str, args: &[Expr]) -> Type {
        let reg = self.registry;
        let mut templates = reg.templates.iter().filter_map(|t| Some((t, t.fits(base, ts)?)));
        let declared = templates.find_map(|(t, with)| Some((with, t.methods.iter().find(|m| m.name == method)?)));
        let Some((with, m)) = declared else {
            args.iter().for_each(|a| {
                self.argument(a, None);
            });
            // The method of one specialization, or none at all: the next round tells.
            return if method == "clone" { Type::App(base.to_string(), ts.to_vec()) } else { Type::Never };
        };
        for (a, (_, p)) in args.iter().zip(m.params.iter().skip(1)) {
            let p = fill(p, &with, reg);
            let before = std::mem::replace(&mut self.unsure, true);
            let t = self.argument(a, Some(&p));
            self.unsure = before;
            self.settle(&p, &t, a.span);
        }
        fill(&m.ret, &with, reg)
    }

    /// The signature of a method of `impl<T> Vec<T>` that the type `of` has no copy of yet. The
    /// next round makes it.
    pub(super) fn uncopied(&self, of: &str, method: &str) -> Option<FnSig> {
        let reg = self.registry;
        let (base, ts) = reg.specialized.get(of)?;
        let mut templates = reg.templates.iter().filter(|t| t.trait_name.is_none()).filter_map(|t| Some((t, t.fits(base, ts)?)));
        let (with, m) = templates.find_map(|(t, with)| Some((with, t.methods.iter().find(|m| m.name == method && m.type_params.is_empty())?)))?;
        self.missing.borrow_mut().insert((of.to_string(), method.to_string()));
        let filled = |t: &Type| match fill(t, &with, reg) {
            Type::Ref(t, false) if *t == Type::Str => Type::Str,
            t => t,
        };
        Some(FnSig { params: m.params.iter().map(|(_, t)| filled(t)).collect(), ret: filled(&m.ret) })
    }

    /// The type of a field of `base<ts>` before the program has that specialization.
    pub(super) fn open_field(&self, base: &str, ts: &[Type], field: &str) -> Type {
        match self.registry.generics.get(base) {
            Some((params, Generic::Struct(fields))) => {
                let with = params.iter().cloned().zip(ts.iter().cloned()).collect();
                let declared = fields.iter().find(|(f, _)| f == field);
                declared.map_or(Type::Never, |(_, t)| fill(t, &with, self.registry))
            }
            _ => Type::Never,
        }
    }

    /// All fields of the struct `base<ts>`, if it is one.
    pub(super) fn open_fields(&self, base: &str, ts: &[Type]) -> Option<Vec<(String, Type)>> {
        let (params, Generic::Struct(fields)) = self.registry.generics.get(base)? else { return None };
        let with = params.iter().cloned().zip(ts.iter().cloned()).collect();
        Some(fields.iter().map(|(f, t)| (f.clone(), fill(t, &with, self.registry))).collect())
    }

    /// The variants of the enum `base<ts>` before the program has that specialization.
    pub(super) fn open_variants(&self, base: &str, ts: &[Type]) -> Option<Vec<(String, Vec<Type>)>> {
        let (params, Generic::Enum(variants)) = self.registry.generics.get(base)? else { return None };
        let with = params.iter().cloned().zip(ts.iter().cloned()).collect();
        let filled = |ts: &Vec<Type>| ts.iter().map(|t| fill(t, &with, self.registry)).collect();
        Some(variants.iter().map(|(v, ts)| (v.clone(), filled(ts))).collect())
    }

    /// The use that decided `t`, a type argument that was left open.
    fn decided_at(&self, t: &Type) -> Option<Span> {
        let Type::Open(n) = t else { return None };
        match &self.holes.list[*n].is {
            Some(t @ Type::Open(_)) => self.decided_at(t),
            is => is.as_ref().map(|_| self.holes.list[*n].at),
        }
    }

    /// Hands what is decided at the end of the function to the next round. True if
    /// there is no point in looking further at this one.
    pub(super) fn close(&mut self) -> bool {
        let reg = self.registry;
        let uses = std::mem::take(&mut self.holes.uses);
        let open = |t: &Type| matches!(t, Type::Open(_));
        let mut infers = std::mem::take(&mut self.infers);
        let hand_over = |this: &Self, rest: Vec<(Span, Vec<Type>)>, to: &mut crate::mono::Inferred, decided: &mut HashMap<(String, Span), Span>| {
            let mut left = Vec::new();
            for (span, targs) in rest {
                let known: Vec<Type> = targs.iter().map(|t| unnamed(&this.known(t), reg)).collect();
                if known.iter().any(|t| mentions(t, &open)) {
                    left.push((span, targs));
                    continue;
                }
                let key = (this.fn_name.clone(), span);
                if let Some(at) = targs.iter().find_map(|t| this.decided_at(t)) {
                    decided.insert(key.clone(), at);
                }
                to.entry(key).or_insert(known);
            }
            left
        };
        let left = hand_over(self, uses, &mut infers.found, &mut infers.decided);
        // An integer literal is an `i64` when nothing asks for another number.
        self.holes.list.iter_mut().filter(|h| h.is == Some(Type::IntLit)).for_each(|h| h.is = Some(Type::I64));
        self.holes.list.iter_mut().filter(|h| h.is.is_none() && !h.failed).for_each(|h| h.is = h.default.take());
        let left = hand_over(self, left, &mut infers.literals, &mut infers.decided);
        self.infers = infers;
        // The type of `v.push(x)` with an unknown `x` is not what is wrong there.
        let failed = |t: &Type| matches!(self.known(t), Type::Open(n) if self.holes.list[n].failed);
        let lost: Vec<Span> = left.iter().filter(|(_, ts)| ts.iter().any(failed)).map(|(span, _)| *span).collect();
        let about_types = |e: &CheckError| e.msg.starts_with("cannot infer type parameter");
        if self.errors.iter().any(|e| !about_types(e)) {
            self.errors.retain(|e| !about_types(e) || !lost.contains(&e.span));
        }
        let again = self.infers.finds();
        if let (Some((span, _)), true, false) = (left.first(), self.errors.is_empty(), again) {
            self.err(*span, "cannot infer the type arguments of this; write them".to_string());
        }
        again || self.has_open()
    }

    /// The use that decided the type of a variable declared with `init`, in an
    /// earlier round.
    pub(super) fn decided(&self, init: &Expr) -> Option<Span> {
        let of = if let ExprKind::Borrow(place, _) = &init.kind { place } else { init };
        if let ExprKind::Var(n) = &of.kind {
            if let Some(v) = self.lookup(n) {
                return v.decided;
            }
        }
        let decided = &self.registry.decided;
        if decided.is_empty() {
            return None;
        }
        decided.get(&(self.fn_name.clone(), init.span)).copied()
    }

    /// Says in the mismatches at `value` reported since `from` where the variable that
    /// `e` reads got its type, when that was a use of it.
    pub(super) fn explain(&mut self, from: usize, value: &Expr, e: &Expr) {
        if self.errors.len() == from {
            return;
        }
        let Some((name, v)) = holder(e).and_then(|n| Some((n, self.lookup(n)?))) else { return };
        let Some(at) = v.decided else { return };
        let note = format!("; `{}` became a `{}` at line {}, column {}", name, v.ty, at.line, at.col);
        let mut places = vec![value.span];
        match &value.kind {
            ExprKind::Borrow(place, _) => places.push(place.span),
            // `m = Maybe::Yes("x")` is wrong at the `"x"`.
            ExprKind::Call(n, args) if n.rsplit_once("::").is_some_and(|(of, _)| self.registry.specialized.contains_key(of)) => {
                places.extend(args.iter().map(|a| a.span));
            }
            _ => {}
        }
        let mismatch = |msg: &str| ["expected `", "cannot compare `", "cannot order `", "cannot apply `"].iter().any(|m| msg.contains(m));
        for err in &mut self.errors[from..] {
            // A missing `&` has nothing to do with the type.
            let missing = err.msg.contains("; write `&");
            if places.contains(&err.span) && mismatch(&err.msg) && !missing && !err.msg.contains(&note) {
                err.msg.push_str(&note);
            }
        }
    }
}
