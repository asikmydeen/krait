//! Type checking, move checking and contract classification for Krait.

use crate::ast::*;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct CheckError {
    pub span: Span,
    pub msg: String,
}

#[derive(Clone, Debug)]
pub struct FnSig {
    pub params: Vec<Type>,
    pub ret: Type,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ContractStatus {
    /// Discharged at compile time (v0: by constant evaluation).
    Proved,
    /// Checked when the program runs (always in the interpreter).
    Runtime,
}

#[derive(Clone, Debug)]
pub struct ContractReport {
    pub span: Span,
    pub fn_name: String,
    pub kind: &'static str,
    pub text: String,
    pub status: ContractStatus,
    /// Which rule discharged it: "constant", "interval", "linear" or "runtime".
    pub rule: &'static str,
}

#[derive(Clone, Debug)]
pub struct Checked {
    /// Pointer identity of `Index` expressions the range analysis proved in
    /// bounds, so the backend can omit their checks.
    pub proved_bounds: std::collections::HashSet<usize>,
    /// Pointer identity of arithmetic expressions proved not to overflow.
    pub proved_arith: std::collections::HashSet<usize>,
    pub structs: HashMap<String, Vec<(String, Type)>>,
    /// enum name -> variants with payload types
    pub enums: HashMap<String, Vec<(String, Vec<Type>)>>,
    pub fns: HashMap<String, FnSig>,
    pub main_ret: Type,
    pub reports: Vec<ContractReport>,
    /// (concrete type name, trait name) pairs that have an impl.
    pub type_traits: std::collections::HashSet<(String, String)>,
    /// Trait method signatures, for `dyn Trait` method calls.
    pub traits: HashMap<String, Vec<crate::mono::TraitMethodSig>>,
    /// Top-level constants: name -> (type, value).
    pub consts: HashMap<String, (Type, ConstValue)>,
}

#[derive(Clone)]
struct VarInfo {
    ty: Type,
    moved: bool,
    mutable: bool,
}

#[derive(Clone)]
struct Borrow {
    root: String,
    mutable: bool,
    depth: usize,
    /// The reference variable holding this borrow, used to end it at the
    /// variable's last use. `None` means the borrow lasts to the end of the
    /// scope (e.g. a reference stored in a struct field).
    ref_var: Option<String>,
}

struct FnCtx<'a> {
    checked: &'a Checked,
    scopes: Vec<HashMap<String, VarInfo>>,
    /// Active borrows.
    borrows: Vec<Borrow>,
    /// Integer literal values by source position, for range checking.
    literal_at: HashMap<(usize, usize), i64>,
    ret: Type,
    errors: Vec<CheckError>,
    in_loop: usize,
}

impl<'a> FnCtx<'a> {
    fn err(&mut self, span: Span, msg: impl Into<String>) {
        self.errors.push(CheckError { span, msg: msg.into() });
    }

    fn declare(&mut self, name: &str, ty: Type, mutable: bool, span: Span) {
        let duplicate = self.scopes.last().map(|s| s.contains_key(name)).unwrap_or(false);
        if duplicate {
            self.err(span, format!("`{}` is already declared in this scope", name));
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_string(), VarInfo { ty, moved: false, mutable });
        }
    }

    fn lookup(&self, name: &str) -> Option<&VarInfo> {
        for scope in self.scopes.iter().rev() {
            if let Some(v) = scope.get(name) {
                return Some(v);
            }
        }
        None
    }

    fn declared_type(&self, e: &Expr) -> Option<Type> {
        match &e.kind {
            ExprKind::Var(n) => self.lookup(n).map(|v| v.ty.clone()),
            _ => None,
        }
    }

    fn lookup_mut(&mut self, name: &str) -> Option<&mut VarInfo> {
        for scope in self.scopes.iter_mut().rev() {
            if scope.contains_key(name) {
                return scope.get_mut(name);
            }
        }
        None
    }

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        let depth = self.scopes.len();
        self.scopes.pop();
        // A borrow ends with the scope of the reference that holds it.
        self.borrows.retain(|b| b.depth < depth);
    }

    /// `Some(mutable)` when `name` is currently borrowed.
    fn active_borrow(&self, name: &str) -> Option<bool> {
        self.borrows.iter().find(|b| b.root == name).map(|b| b.mutable)
    }

    fn check_read(&mut self, name: &str, span: Span) {
        if self.active_borrow(name) == Some(true) {
            self.err(span, format!("cannot use `{}` while it is mutably borrowed", name));
        }
    }

    fn check_write(&mut self, name: &str, span: Span) {
        if self.active_borrow(name).is_some() {
            self.err(span, format!("cannot modify `{}` while it is borrowed", name));
        }
    }

    fn add_borrow(&mut self, root: &str, mutable: bool, ref_var: Option<String>) {
        let depth = self.scopes.len();
        self.borrows.push(Borrow { root: root.to_string(), mutable, depth, ref_var });
    }

    /// Checks an expression and returns its type.
    fn expr(&mut self, e: &Expr) -> Type {
        self.expr_inner(e)
    }

    /// Checks an expression used as the base of a field access or index.
    /// Reading through a place borrows it: the base is not moved.
    fn place_expr(&mut self, e: &Expr) -> Type {
        match &e.kind {
            ExprKind::Var(name) => {
                self.check_read(name, e.span);
                if let Some((en, variant)) = name.rsplit_once("::") {
                    if let Some(variants) = self.checked.enums.get(en).cloned() {
                        if let Some((_, payload)) = variants.iter().find(|(v, _)| v == variant) {
                            if !payload.is_empty() {
                                self.err(
                                    e.span,
                                    format!("`{}` needs {} payload value(s)", name, payload.len()),
                                );
                            }
                            return Type::Named(en.to_string());
                        }
                    }
                }
                match self.lookup(name).cloned() {
                Some(v) => {
                    if v.moved {
                        self.err(e.span, format!("use of moved value `{}`", name));
                    }
                    match v.ty {
                        Type::Ref(inner, _) => *inner,
                        other => other,
                    }
                }
                None => {
                    if let Some((ty, _)) = self.checked.consts.get(name) {
                        return ty.clone();
                    }
                    self.err(e.span, format!("unknown variable `{}`", name));
                    Type::Never
                }
                }
            }
            ExprKind::Field(base, field) => {
                let bt = self.place_expr(base);
                match bt {
                    Type::Named(n) => match self.checked.structs.get(&n).and_then(|fs| {
                        fs.iter().find(|(f, _)| f == field).map(|(_, t)| t.clone())
                    }) {
                        Some(Type::Ref(inner, _)) => *inner,
                        Some(t) => t,
                        None => {
                            self.err(e.span, format!("struct `{}` has no field `{}`", n, field));
                            Type::Never
                        }
                    },
                    Type::Tuple(items) => match field.parse::<usize>() {
                        Ok(i) if i < items.len() => items[i].clone(),
                        _ => {
                            self.err(e.span, format!("tuple has no field `{}`", field));
                            Type::Never
                        }
                    },
                    Type::Never => Type::Never,
                    other => {
                        self.err(e.span, format!("cannot access field `{}` on `{}`", field, other));
                        Type::Never
                    }
                }
            }
            ExprKind::Index(base, idx) => {
                let bt = self.place_expr(base);
                let it = self.expr(idx);
                if !it.is_integer() && it != Type::Never {
                    self.err(idx.span, format!("array index must be an integer, found `{}`", it));
                }
                match indexable_elem(&bt, &self.checked.structs) {
                    Some(elem) => elem,
                    None if bt == Type::Never => Type::Never,
                    None => {
                        self.err(e.span, format!("cannot index value of type `{}`", bt));
                        Type::Never
                    }
                }
            }
            _ => self.expr(e),
        }
    }

    /// Checks a call argument against its parameter type.
    /// A `str` parameter is a borrowed view (`compatible` lets `String` coerce
    /// to it), so passing a `String` variable does not move it.
    /// Every other
    /// parameter type is checked as a value, which moves non-`Copy` arguments.
    fn arg_expr(&mut self, a: &Expr, param: &Type) -> Type {
        if *param == Type::Str {
            self.place_expr(a)
        } else {
            self.expr(a)
        }
    }

    fn expr_inner(&mut self, e: &Expr) -> Type {
        match &e.kind {
            ExprKind::Int(n) => {
                self.literal_at.insert((e.span.line, e.span.col), *n);
                Type::IntLit
            }
            ExprKind::Float(_) => Type::F64,
            ExprKind::Str(_) => Type::Str,
            ExprKind::Bool(_) => Type::Bool,
            ExprKind::Var(name) => {
                self.check_read(name, e.span);
                if let Some((en, variant)) = name.rsplit_once("::") {
                    if let Some(variants) = self.checked.enums.get(en).cloned() {
                        if let Some((_, payload)) = variants.iter().find(|(v, _)| v == variant) {
                            if !payload.is_empty() {
                                self.err(
                                    e.span,
                                    format!("`{}` needs {} payload value(s)", name, payload.len()),
                                );
                            }
                            return Type::Named(en.to_string());
                        }
                    }
                }
                match self.lookup(name).cloned() {
                Some(v) => {
                    if v.moved {
                        self.err(e.span, format!("use of moved value `{}`", name));
                    } else if let Type::Ref(inner, _) = v.ty {
                        // Reading a reference yields its referent; the
                        // reference itself is Copy and stays usable.
                        return *inner;
                    } else if !is_copy(&v.ty) {
                        if let Some(info) = self.lookup_mut(name) {
                            info.moved = true;
                        }
                    }
                    v.ty
                }
                None => {
                    if let Some((ty, _)) = self.checked.consts.get(name) {
                        return ty.clone();
                    }
                    self.err(e.span, format!("unknown variable `{}`", name));
                    Type::Never
                }
                }
            }
            ExprKind::Unary(op, inner) => {
                let t = self.expr(inner);
                if let (UnOp::Neg, ExprKind::Int(n)) = (op, &inner.kind) {
                    self.literal_at.insert((e.span.line, e.span.col), n.wrapping_neg());
                }
                match op {
                    UnOp::Neg => {
                        if !t.is_numeric() && t != Type::Never {
                            self.err(e.span, format!("cannot negate value of type `{}`", t));
                        }
                        // Keep a negated literal polymorphic: `-1` must be able
                        // to fill an i32 ABI slot.
                        t
                    }
                    UnOp::Not => {
                        if t != Type::Bool && t != Type::Never {
                            self.err(e.span, format!("cannot apply `!` to `{}`", t));
                        }
                        Type::Bool
                    }
                }
            }
            ExprKind::Binary(op, l, r) => {
                // Comparisons borrow: comparing must not consume a String.
                if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
                    let lt = self.place_expr(l);
                    let rt = self.place_expr(r);
                    // Equality needs matching types (either direction: a String
                    // and a str literal compare as text). Ordering only needs
                    // two numbers, or two strings.
                    if matches!(op, BinOp::Eq | BinOp::Ne) && !compatible(&lt, &rt) && !compatible(&rt, &lt) {
                        self.err(e.span, format!("cannot compare `{}` with `{}`", lt, rt));
                    }
                    if !matches!(op, BinOp::Eq | BinOp::Ne) {
                        let numeric = lt.is_numeric() && rt.is_numeric();
                        let both_str =
                            matches!(lt, Type::Str | Type::String) && matches!(rt, Type::Str | Type::String);
                        if !numeric && !both_str && lt != Type::Never && rt != Type::Never {
                            self.err(e.span, format!("cannot order `{}` and `{}`", lt, rt));
                        }
                    }
                    if !is_comparable(&lt) {
                        self.err(l.span, format!("cannot compare values of type `{}`", lt));
                    } else if !is_comparable(&rt) {
                        self.err(r.span, format!("cannot compare values of type `{}`", rt));
                    }
                    return Type::Bool;
                }
                let lt = self.expr(l);
                let rt = self.expr(r);
                match op {
                    BinOp::And | BinOp::Or => {
                        if lt != Type::Bool && lt != Type::Never {
                            self.err(l.span, format!("`{:?}` expects bool, found `{}`", op, lt));
                        }
                        if rt != Type::Bool && rt != Type::Never {
                            self.err(r.span, format!("`{:?}` expects bool, found `{}`", op, rt));
                        }
                        Type::Bool
                    }
                    BinOp::Eq | BinOp::Ne => {
                        if !compatible(&lt, &rt) {
                            self.err(e.span, format!("cannot compare `{}` with `{}`", lt, rt));
                        }
                        Type::Bool
                    }
                    BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                        let numeric = lt.is_numeric() && rt.is_numeric();
                        // Strings order lexicographically by bytes.
                        let both_str = matches!(lt, Type::Str | Type::String) && matches!(rt, Type::Str | Type::String);
                        if !numeric && !both_str && lt != Type::Never && rt != Type::Never {
                            self.err(e.span, format!("cannot order `{}` and `{}`", lt, rt));
                        }
                        Type::Bool
                    }
                    _ => {
                        if !(lt.is_numeric() && rt.is_numeric()) && lt != Type::Never && rt != Type::Never {
                            self.err(e.span, format!("cannot apply `{:?}` to `{}` and `{}`", op, lt, rt));
                            return Type::Never;
                        }
                        arith_result(&lt, &rt)
                    }
                }
            }
            ExprKind::Call(name, args) => self.call(name, args, e.span),
            // Monomorphization expands generic calls before checking.
            ExprKind::GenericCall(name, _, _) => {
                self.err(e.span, format!("generic call `{}` was not monomorphized", name));
                Type::Never
            }
            ExprKind::Index(base, idx) => {
                let bt = self.place_expr(base);
                let it = self.expr(idx);
                if !it.is_integer() && it != Type::Never {
                    self.err(idx.span, format!("array index must be an integer, found `{}`", it));
                }
                match indexable_elem(&bt, &self.checked.structs) {
                    Some(elem) => elem,
                    None if bt == Type::Never => Type::Never,
                    None => {
                        self.err(e.span, format!("cannot index value of type `{}`", bt));
                        Type::Never
                    }
                }
            }
            ExprKind::Field(base, field) => {
                let bt = self.place_expr(base);
                match bt {
                    Type::Named(n) => {
                        let fields = self.checked.structs.get(&n).cloned();
                        match fields {
                            Some(fs) => match fs.iter().find(|(fname, _)| fname == field) {
                                Some((_, ty)) => match ty {
                                    // Reading a reference field yields its referent.
                                    Type::Ref(inner, _) => (**inner).clone(),
                                    other => other.clone(),
                                },
                                None => {
                                    self.err(e.span, format!("struct `{}` has no field `{}`", n, field));
                                    Type::Never
                                }
                            },
                            None => {
                                self.err(e.span, format!("unknown struct `{}`", n));
                                Type::Never
                            }
                        }
                    }
                    Type::Tuple(items) => match field.parse::<usize>() {
                        Ok(i) if i < items.len() => items[i].clone(),
                        _ => {
                            self.err(e.span, format!("tuple has no field `{}`", field));
                            Type::Never
                        }
                    },
                    Type::Never => Type::Never,
                    other => {
                        self.err(e.span, format!("cannot access field `{}` on `{}`", field, other));
                        Type::Never
                    }
                }
            }
            ExprKind::StructLit(name, _, fields) => {
                let decl = self.checked.structs.get(name).cloned();
                match decl {
                    None => {
                        self.err(e.span, format!("unknown struct `{}`", name));
                        Type::Never
                    }
                    Some(decl) => {
                        for (fname, fexpr) in fields {
                            let field_ty = decl.iter().find(|(n, _)| n == fname).map(|(_, t)| t.clone());
                            match (&fexpr.kind, &field_ty) {
                                (ExprKind::Borrow(place, is_mut), Some(Type::Ref(inner, want_mut))) => {
                                    if *want_mut && !*is_mut {
                                        self.err(fexpr.span, format!("field `{}`: expected `&mut {}`, found `&{}`", fname, inner, inner));
                                    }
                                    self.borrow_place(place, *is_mut, fexpr.span);
                                    let place_ty = self.place_expr(place);
                                    self.unify(&place_ty, inner, place.span, &format!("struct field `{}`", fname));
                                    if let Some(root) = root_name(place) {
                                        let root = root.to_string();
                                        self.add_borrow(&root, *is_mut, None);
                                    }
                                }
                                (_, Some(Type::Ref(..))) => {
                                    self.err(
                                        fexpr.span,
                                        format!("field `{}` is a reference: pass `&place` or `&mut place`", fname),
                                    );
                                    self.expr(fexpr);
                                }
                                _ => {
                                    let ft = self.expr(fexpr);
                                    match &field_ty {
                                        Some(ty) => self.unify(&ft, ty, fexpr.span, "struct field"),
                                        None => self.err(fexpr.span, format!("struct `{}` has no field `{}`", name, fname)),
                                    }
                                }
                            }
                        }
                        for (fname, _) in &decl {
                            if !fields.iter().any(|(f, _)| f == fname) {
                                self.err(e.span, format!("missing field `{}` in `{}` literal", fname, name));
                            }
                        }
                        Type::Named(name.clone())
                    }
                }
            }
            ExprKind::ArrayRepeat(elem, n) => {
                if *n == 0 {
                    self.err(e.span, "array repeat count must be at least 1".to_string());
                }
                let t = self.expr(elem);
                let t = if t == Type::IntLit { Type::I64 } else { t };
                Type::Array(Box::new(t), *n)
            }
            ExprKind::Borrow(_, _) => {
                self.err(e.span, "a borrow can only be passed directly as a function argument".to_string());
                Type::Never
            }
            ExprKind::MethodCall(base, method, args) => self.method_call(base, method, args, e.span),
            ExprKind::Closure(cl) => {
                self.push_scope();
                for (pname, pty) in &cl.params {
                    self.declare(pname, pty.clone(), false, e.span);
                }
                let saved_ret = std::mem::replace(&mut self.ret, cl.ret.clone());
                let saved_loop = std::mem::replace(&mut self.in_loop, 0);
                self.block(&cl.body);
                if cl.ret != Type::Unit && !always_returns(&cl.body) {
                    self.err(cl.span, format!("closure must return a value of type `{}`", cl.ret));
                }
                self.ret = saved_ret;
                self.in_loop = saved_loop;
                self.pop_scope();
                // Captures are by value: non-Copy captures move.
                for name in crate::ast::free_vars(&cl.body, &cl.params) {
                    if let Some(v) = self.lookup(&name).cloned() {
                        if !is_copy(&v.ty) {
                            if let Some(i) = self.lookup_mut(&name) {
                                i.moved = true;
                            }
                        }
                    }
                    // A closure may be called after its captures' last syntactic
                    // use, so a borrow held by a captured reference stays
                    // lexical (until the end of the scope).
                    for br in self.borrows.iter_mut() {
                        if br.ref_var.as_deref() == Some(name.as_str()) {
                            br.ref_var = None;
                        }
                    }
                }
                Type::Fn(cl.params.iter().map(|(_, t)| t.clone()).collect(), Box::new(cl.ret.clone()))
            }
            ExprKind::CallValue(callee, args) => {
                let ct = self.expr(callee);
                match ct {
                    Type::Fn(params, ret) => {
                        if params.len() != args.len() {
                            self.err(
                                e.span,
                                format!("function expects {} argument(s), found {}", params.len(), args.len()),
                            );
                        }
                        for (i, a) in args.iter().enumerate() {
                            let at = match params.get(i) {
                                Some(pt) => self.arg_expr(a, pt),
                                None => self.expr(a),
                            };
                            if let Some(pt) = params.get(i) {
                                self.unify(&at, pt, a.span, &format!("argument {}", i + 1));
                            }
                        }
                        *ret
                    }
                    Type::Never => {
                        for a in args {
                            self.expr(a);
                        }
                        Type::Never
                    }
                    other => {
                        self.err(e.span, format!("cannot call a value of type `{}`", other));
                        Type::Never
                    }
                }
            }
            ExprKind::Cast(inner, ty) => {
                let t = self.expr(inner);
                if !(t.is_numeric() && ty.is_numeric()) && t != Type::Never {
                    self.err(e.span, format!("cannot cast `{}` to `{}`", t, ty));
                }
                ty.clone()
            }
            ExprKind::TupleLit(items) => Type::Tuple(items.iter().map(|e| self.expr(e)).collect()),
            ExprKind::ArrayLit(elems) => {
                if elems.is_empty() {
                    self.err(e.span, "empty array literal needs a type annotation".to_string());
                    return Type::Never;
                }
                let first = self.expr(&elems[0]);
                let mut elem_ty = if first == Type::IntLit { Type::I64 } else { first };
                for el in &elems[1..] {
                    let t = self.expr(el);
                    if !compatible(&t, &elem_ty) {
                        self.err(el.span, format!("array elements differ: `{}` vs `{}`", t, elem_ty));
                    }
                    elem_ty = join(&elem_ty, &t);
                }
                Type::Array(Box::new(elem_ty), elems.len())
            }
        }
    }

    fn call(&mut self, name: &str, args: &[Expr], span: Span) -> Type {
        // Enum variant construction: `Enum::Variant(payload...)`.
        if let Some((enum_name, variant)) = name.rsplit_once("::") {
            if let Some(variants) = self.checked.enums.get(enum_name).cloned() {
                if let Some((_, payload)) = variants.iter().find(|(v, _)| v == variant) {
                    if payload.len() != args.len() {
                        self.err(
                            span,
                            format!("`{}` expects {} payload value(s), found {}", name, payload.len(), args.len()),
                        );
                    }
                    for (i, a) in args.iter().enumerate() {
                        let at = match payload.get(i) {
                            Some(pt) => self.arg_expr(a, pt),
                            None => self.expr(a),
                        };
                        if let Some(pt) = payload.get(i) {
                            self.unify(&at, pt, a.span, &format!("payload {} of `{}`", i + 1, name));
                        }
                    }
                    return Type::Named(enum_name.to_string());
                }
            }
        }
        // A local variable of function type is an indirect call.
        if let Some(Type::Fn(params, ret)) = self.lookup(name).map(|v| v.ty.clone()) {
            if params.len() != args.len() {
                self.err(span, format!("function expects {} argument(s), found {}", params.len(), args.len()));
            }
            for (i, a) in args.iter().enumerate() {
                let at = match params.get(i) {
                    Some(pt) => self.arg_expr(a, pt),
                    None => self.expr(a),
                };
                if let Some(pt) = params.get(i) {
                    self.unify(&at, pt, a.span, &format!("argument {}", i + 1));
                }
            }
            return *ret;
        }
        // Builtins first.
        match name {
            "print" | "println" => {
                for a in args {
                    self.place_expr(a);
                }
                if name == "println" && args.len() > 1 {
                    self.err(span, "println takes at most one argument".to_string());
                }
                if name == "print" && args.len() != 1 {
                    self.err(span, "print takes one argument".to_string());
                }
                return Type::Unit;
            }
            "len" => {
                if args.len() != 1 {
                    self.err(span, "len takes one argument".to_string());
                    return Type::Never;
                }
                let t = self.place_expr(&args[0]);
                if indexable_elem(&t, &self.checked.structs).is_some() || matches!(t, Type::Str | Type::String) {
                    return Type::I64;
                }
                if t != Type::Never {
                    self.err(args[0].span, format!("len expects an array, Vec or str, found `{}`", t));
                }
                return Type::Never;
            }
            "sqrt" | "floor" | "sin" | "cos" => {
                if args.len() != 1 {
                    self.err(span, format!("{} takes one argument", name));
                    return Type::Never;
                }
                let t = self.expr(&args[0]);
                if !(t.is_numeric() || t == Type::Never) {
                    self.err(args[0].span, format!("{} expects a number, found `{}`", name, t));
                }
                return Type::F64;
            }
            "pow" => {
                if args.len() != 2 {
                    self.err(span, "pow takes two arguments".to_string());
                    return Type::Never;
                }
                for a in args {
                    let t = self.expr(a);
                    if !(t.is_numeric() || t == Type::Never) {
                        self.err(a.span, format!("pow expects numbers, found `{}`", t));
                    }
                }
                return Type::F64;
            }
            "abs" | "min" | "max" => {
                let want = if name == "abs" { 1 } else { 2 };
                if args.len() != want {
                    self.err(span, format!("{} takes {} argument(s)", name, want));
                    return Type::Never;
                }
                let mut t = Type::Never;
                for a in args {
                    let at = self.expr(a);
                    if !(at.is_numeric() || at == Type::Never) {
                        self.err(a.span, format!("{} expects numbers, found `{}`", name, at));
                    }
                    t = join(&t, &at);
                }
                return if t == Type::IntLit { Type::I64 } else { t };
            }
            "str_new" => return self.string_builtin(name, args, span, &[], Type::String),
            "str_from" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "str_push" => return self.string_builtin(name, args, span, &[Type::String, Type::Str], Type::String),
            "str_concat" => return self.string_builtin(name, args, span, &[Type::String, Type::String], Type::String),
            "str_slice" => return self.string_builtin(name, args, span, &[Type::Str, Type::I64, Type::I64], Type::String),
            "str_upper" | "str_lower" | "str_trim" => {
                return self.string_builtin(name, args, span, &[Type::Str], Type::String)
            }
            "str_len" => return self.string_builtin(name, args, span, &[Type::Str], Type::I64),
            "str_find" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::I64),
            "str_contains" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::Bool),
            "str_eq" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::Bool),
            "str_parse_int" => return self.string_builtin(name, args, span, &[Type::Str], Type::I64),
            "int_to_str" => return self.string_builtin(name, args, span, &[Type::I64], Type::String),
            "format" => {
                if args.len() != 2 {
                    self.err(span, "format expects 2 arguments".to_string());
                    return Type::String;
                }
                let t0 = self.place_expr(&args[0]);
                self.unify(&t0, &Type::Str, args[0].span, "format template");
                let t1 = self.place_expr(&args[1]);
                match t1 {
                    Type::Array(el, _) if matches!(*el, Type::String) => {}
                    Type::Never => {}
                    other => self.err(args[1].span, format!("format expects an array of String, found `{}`", other)),
                }
                return Type::String;
            }
            "cstr_from" => return self.string_builtin(name, args, span, &[Type::Str], Type::CStr),
            "cstr_from_string" => return self.string_builtin(name, args, span, &[Type::String], Type::CStr),
            "null_ptr" => return self.string_builtin(name, args, span, &[], Type::Ptr),
            "ptr_offset" => return self.string_builtin(name, args, span, &[Type::Ptr, Type::I64], Type::Ptr),
            "ptr_read_i64" => return self.string_builtin(name, args, span, &[Type::Ptr], Type::I64),
            "ptr_read_ptr" => return self.string_builtin(name, args, span, &[Type::Ptr], Type::Ptr),
            "ptr_read_str" => return self.string_builtin(name, args, span, &[Type::Ptr], Type::Str),
            "ptr_is_null" => return self.string_builtin(name, args, span, &[Type::Ptr], Type::Bool),
            "buffer_ptr" => {
                if args.len() != 1 {
                    self.err(span, "buffer_ptr expects one argument".to_string());
                    return Type::Ptr;
                }
                let t = self.place_expr(&args[0]);
                let elem = match &args[0].kind {
                    ExprKind::Borrow(place, _) => match self.place_expr(place) {
                        Type::App(_, a) if a.len() == 1 => Some(a[0].clone()),
                        _ => None,
                    },
                    _ => Self::buffer_elem(&t),
                };
                if elem.is_none() {
                    self.err(args[0].span, format!("buffer_ptr expects a Buffer, found `{}`", t));
                }
                return Type::Ptr;
            }
            "buffer_filled" | "buffer_len" | "buffer_get" | "buffer_set" => {
                return self.buffer_builtin(name, args, span)
            }
            "env" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "spawn" => {
                return self.string_builtin(name, args, span, &[Type::Fn(Vec::new(), Box::new(Type::Unit))], Type::Thread)
            }
            "join" => return self.string_builtin(name, args, span, &[Type::Thread], Type::Unit),
            "process_id" => return self.string_builtin(name, args, span, &[], Type::I64),
            "stdin_read_all" => return self.string_builtin(name, args, span, &[], Type::String),
            "clock_ms" | "monotonic_ms" => return self.string_builtin(name, args, span, &[], Type::I64),
            "sleep_ms" => return self.string_builtin(name, args, span, &[Type::I64], Type::Unit),
            "rand_i64" => return self.string_builtin(name, args, span, &[Type::I64, Type::I64], Type::I64),
            "exec" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "exec_status" => return self.string_builtin(name, args, span, &[Type::Str], Type::I64),
            "assert" => return self.string_builtin(name, args, span, &[Type::Bool, Type::Str], Type::Unit),
            "arg_count" => return self.string_builtin(name, args, span, &[], Type::I64),
            "arg" => return self.string_builtin(name, args, span, &[Type::I64], Type::Str),
            "file_read" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "list_dir" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "remove_file" | "is_file" | "is_dir" => return self.string_builtin(name, args, span, &[Type::Str], Type::Bool),
            "file_size" => return self.string_builtin(name, args, span, &[Type::Str], Type::I64),
            "create_dir" => return self.string_builtin(name, args, span, &[Type::Str], Type::Bool),
            "file_append" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::Bool),
            "file_write" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::Bool),
            "file_exists" => return self.string_builtin(name, args, span, &[Type::Str], Type::Bool),
            "read_line" => return self.string_builtin(name, args, span, &[], Type::String),
            "float_to_str" => return self.string_builtin(name, args, span, &[Type::F64], Type::String),
            _ => {}
        }

        let sig = self.checked.fns.get(name).cloned();
        match sig {
            None => {
                self.err(span, format!("unknown function `{}`", name));
                Type::Never
            }
            Some(sig) => {
                if sig.params.len() != args.len() {
                    self.err(
                        span,
                        format!("`{}` expects {} argument(s), found {}", name, sig.params.len(), args.len()),
                    );
                }
                // Aliasing: a mutable borrow may not overlap another argument.
                let mut mut_roots: Vec<(usize, String)> = Vec::new();
                for (i, a) in args.iter().enumerate() {
                    match &a.kind {
                        ExprKind::Borrow(place, true) => {
                            if let Some(r) = root_name(place) {
                                mut_roots.push((i, r.to_string()));
                            }
                        }
                        ExprKind::Var(n) => {
                            if let Some(v) = self.lookup(n) {
                                if matches!(v.ty, Type::Ref(_, true)) {
                                    mut_roots.push((i, n.clone()));
                                }
                            }
                        }
                        _ => {}
                    }
                }
                for (i, root) in &mut_roots {
                    for (j, other) in args.iter().enumerate() {
                        if j != *i && expr_mentions(other, root) {
                            self.err(
                                other.span,
                                format!("cannot borrow `{}` as mutable while it is also used here", root),
                            );
                        }
                    }
                }
                for (i, a) in args.iter().enumerate() {
                    let pt = match sig.params.get(i) {
                        Some(t) => t.clone(),
                        None => {
                            self.expr(a);
                            continue;
                        }
                    };
                    match &pt {
                        Type::Ref(inner, want_mut) => match &a.kind {
                            ExprKind::Borrow(place, is_mut) => {
                                if *want_mut && !*is_mut {
                                    self.err(
                                        a.span,
                                        format!(
                                            "argument {} of `{}`: expected `&mut {}`, found `&{}`",
                                            i + 1, name, inner, inner
                                        ),
                                    );
                                }
                                self.borrow_place(place, *is_mut, a.span);
                                let place_ty = self.place_expr(place);
                                if !compatible(&place_ty, inner) && !self.coerces_to(&place_ty, inner) {
                                    self.err(
                                        place.span,
                                        format!("argument {} of `{}`: expected `{}`, found `{}`", i + 1, name, inner, place_ty),
                                    );
                                }
                                if *is_mut {
                                    self.require_mutable_root(place);
                                }
                            }
                            _ => {
                                let declared = self.declared_type(a);
                                let ok = match &declared {
                                    Some(Type::Ref(ai, am)) => compatible(ai, inner) && !(*want_mut && !*am),
                                    _ => false,
                                };
                                if !ok {
                                    let shown = declared.map(|t| t.to_string()).unwrap_or_else(|| "non-reference".to_string());
                                    self.err(
                                        a.span,
                                        format!("argument {} of `{}`: expected `{}`, found `{}`", i + 1, name, pt, shown),
                                    );
                                }
                            }
                        },
                        _ => {
                            if matches!(a.kind, ExprKind::Borrow(..)) {
                                self.err(
                                    a.span,
                                    format!("argument {} of `{}` is a borrow, but the parameter is not a reference", i + 1, name),
                                );
                                continue;
                            }
                            let at = self.arg_expr(a, &pt);
                            self.unify(&at, &pt, a.span, &format!("argument {} of `{}`", i + 1, name));
                        }
                    }
                }
                sig.ret
            }
        }
    }

    /// Read-only builtins borrow their arguments (like `&self` methods in
    /// Rust), so `println(s)` or `str_len(s)` does not consume `s`.
    /// Element type of a `Buffer<T>`, if `t` is one.
    fn buffer_elem(t: &Type) -> Option<Type> {
        match t {
            Type::App(name, args) if name == "Buffer" && args.len() == 1 => Some(args[0].clone()),
            _ => None,
        }
    }

    fn buffer_builtin(&mut self, name: &str, args: &[Expr], span: Span) -> Type {
        match name {
            "buffer_filled" => {
                if args.len() != 2 {
                    self.err(span, "buffer_filled expects (count, seed)".to_string());
                    return Type::Never;
                }
                let n = self.expr(&args[0]);
                self.unify(&n, &Type::I64, args[0].span, "buffer_filled count");
                let mut elem = self.expr(&args[1]);
                if elem == Type::IntLit {
                    elem = Type::I64;
                }
                Type::App("Buffer".to_string(), vec![elem])
            }
            "buffer_len" | "buffer_get" | "buffer_set" => {
                let want = if name == "buffer_set" { 3 } else if name == "buffer_get" { 2 } else { 1 };
                if args.len() != want {
                    self.err(span, format!("{} expects {} argument(s)", name, want));
                    return Type::Never;
                }
                // The buffer can be borrowed or a plain value.
                let bt = match &args[0].kind {
                    ExprKind::Borrow(place, m) => {
                        let t = self.place_expr(place);
                        if name == "buffer_set" && *m {
                            self.require_mutable_root(place);
                        }
                        t
                    }
                    _ => self.place_expr(&args[0]),
                };
                let elem = match Self::buffer_elem(&bt) {
                    Some(e) => e,
                    None => {
                        self.err(args[0].span, format!("{} expects a Buffer, found `{}`", name, bt));
                        Type::Never
                    }
                };
                match name {
                    "buffer_len" => Type::I64,
                    "buffer_get" => {
                        let i = self.expr(&args[1]);
                        self.unify(&i, &Type::I64, args[1].span, "buffer index");
                        elem
                    }
                    _ => {
                        let i = self.expr(&args[1]);
                        self.unify(&i, &Type::I64, args[1].span, "buffer index");
                        let v = self.expr(&args[2]);
                        self.unify(&v, &elem, args[2].span, "buffer value");
                        Type::Unit
                    }
                }
            }
            _ => Type::Never,
        }
    }

    fn string_builtin(&mut self, name: &str, args: &[Expr], span: Span, params: &[Type], ret: Type) -> Type {
        if args.len() != params.len() {
            self.err(span, format!("{} expects {} argument(s), found {}", name, params.len(), args.len()));
        }
        let consumes: &[usize] = match name {
            "str_push" => &[0],
            "str_concat" => &[0, 1],
            _ => &[],
        };
        for (i, a) in args.iter().enumerate() {
            let at = if consumes.contains(&i) { self.expr(a) } else { self.place_expr(a) };
            if let Some(pt) = params.get(i) {
                self.unify(&at, pt, a.span, &format!("argument {} of `{}`", i + 1, name));
            }
        }
        ret
    }

    /// Validates one match pattern, recording covered variants/literals and
    /// returning the bindings (name, type) it introduces.
    #[allow(clippy::too_many_arguments)]
    fn check_pattern(
        &mut self,
        pat: &Pattern,
        enum_name: &Option<String>,
        variants: &[(String, Vec<Type>)],
        scrutinee_ty: &Type,
        covered: &mut Vec<String>,
        seen_literals: &mut Vec<String>,
        has_wildcard: &mut bool,
        arm_span: Span,
    ) -> Vec<(String, Type)> {
        match pat {
            Pattern::Wildcard => {
                *has_wildcard = true;
                Vec::new()
            }
            Pattern::Lit(lit) => {
                if enum_name.is_some() {
                    self.err(arm_span, "a literal pattern cannot match an enum".to_string());
                }
                let key = expr_source(lit);
                if seen_literals.contains(&key) {
                    self.err(arm_span, format!("duplicate match arm for `{}`", key));
                }
                seen_literals.push(key);
                let lt = self.expr(lit);
                if !compatible(&lt, scrutinee_ty) && !compatible(scrutinee_ty, &lt) {
                    self.err(lit.span, format!("match pattern: expected `{}`, found `{}`", scrutinee_ty, lt));
                }
                Vec::new()
            }
            Pattern::Variant { enum_name: penum, variant, bindings } => {
                if enum_name.is_none() {
                    self.err(arm_span, format!("variant pattern `{}::{}` needs an enum value", penum, variant));
                }
                // A generic enum's variants are patterns on its
                // specialization: Maybe::Yes on Maybe<i64>.
                let en = enum_name.clone().unwrap_or_default();
                let base_matches = en == *penum || en.starts_with(&format!("{}<", penum));
                if !en.is_empty() && !base_matches {
                    self.err(arm_span, format!("pattern for enum `{}` used on a value of `{}`", penum, en));
                }
                let mut out = Vec::new();
                match variants.iter().find(|(v, _)| v == variant) {
                    Some((_, payload)) => {
                        if bindings.len() != payload.len() {
                            self.err(
                                arm_span,
                                format!(
                                    "`{}::{}` has {} payload value(s), pattern binds {}",
                                    penum,
                                    variant,
                                    payload.len(),
                                    bindings.len()
                                ),
                            );
                        }
                        for (b, t) in bindings.iter().zip(payload.iter()) {
                            out.push((b.clone(), t.clone()));
                        }
                    }
                    None => self.err(arm_span, format!("enum `{}` has no variant `{}`", penum, variant)),
                }
                if covered.contains(variant) {
                    self.err(arm_span, format!("duplicate match arm for `{}`", variant));
                }
                covered.push(variant.clone());
                out
            }
            Pattern::Or(alts) => {
                let mut agreed: Option<Vec<(String, Type)>> = None;
                for alt in alts {
                    let bindings = self.check_pattern(
                        alt,
                        enum_name,
                        variants,
                        scrutinee_ty,
                        covered,
                        seen_literals,
                        has_wildcard,
                        arm_span,
                    );
                    match &agreed {
                        None => agreed = Some(bindings),
                        Some(first) => {
                            if first.len() != bindings.len()
                                || first.iter().zip(bindings.iter()).any(|((n1, t1), (n2, t2))| n1 != n2 || t1 != t2)
                            {
                                self.err(
                                    arm_span,
                                    "or-pattern alternatives must bind the same names with the same types".to_string(),
                                );
                            }
                        }
                    }
                }
                agreed.unwrap_or_default()
            }
        }
    }

    fn method_call(&mut self, base: &Expr, method: &str, args: &[Expr], span: Span) -> Type {
        let bt = self.place_expr(base);
        if let Type::Dyn(trait_name) = &bt {
            let sigs = self.checked.traits.get(trait_name).cloned().unwrap_or_default();
            let sig = match sigs.iter().find(|m| m.name == method) {
                Some(s) => s.clone(),
                None => {
                    self.err(span, format!("trait `{}` has no method `{}`", trait_name, method));
                    return Type::Never;
                }
            };
            match sig.self_mut {
                Some(true) => {
                    if root_name(base).is_none() {
                        self.err(span, "a `&mut self` method needs a variable as its receiver".to_string());
                    }
                    self.require_mutable_root(base);
                }
                Some(false) => {}
                None => {
                    let _ = self.expr(base);
                }
            }
            if sig.params.len() != args.len() {
                self.err(
                    span,
                    format!("`{}::{}({})` expects {} argument(s), found {}", trait_name, method, "", sig.params.len(), args.len()),
                );
            }
            for (i, a) in args.iter().enumerate() {
                let at = match sig.params.get(i) {
                    Some(pt) => self.arg_expr(a, pt),
                    None => self.expr(a),
                };
                if let Some(pt) = sig.params.get(i) {
                    self.unify(&at, pt, a.span, &format!("argument {} of `{}`", i + 1, method));
                }
            }
            return sig.ret.clone();
        }
        let type_name = match &bt {
            Type::Named(n) => n.clone(),
            // String methods also apply to borrowed str literals.
            Type::String | Type::Str => "String".to_string(),
            Type::Never => String::new(),
            other => {
                self.err(span, format!("type `{}` has no methods", other));
                String::new()
            }
        };
        if type_name.is_empty() {
            for a in args {
                self.expr(a);
            }
            return Type::Never;
        }
        let fn_name = format!("{}::{}", type_name, method);
        let sig = match self.checked.fns.get(&fn_name).cloned() {
            Some(s) => s,
            None => {
                self.err(span, format!("type `{}` has no method `{}`", type_name, method));
                for a in args {
                    self.expr(a);
                }
                return Type::Never;
            }
        };
        // A `str` is an immutable borrowed view: it can only be used with
        // `&self` methods. A by-value `self` would try to own/free the view,
        // and `&mut self` would mutate a temporary instead of the source.
        if bt == Type::Str {
            match sig.params.first() {
                Some(Type::Ref(_, true)) => {
                    self.err(
                        span,
                        format!("`{}` takes `&mut self`, but a `str` is an immutable borrowed view", fn_name),
                    );
                }
                Some(Type::Ref(_, false)) => {}
                _ => {
                    self.err(
                        span,
                        format!("`{}` takes `self` by value, but a `str` is a borrowed view", fn_name),
                    );
                }
            }
        }
        // Receiver: by value moves, `&self` reads, `&mut self` needs a mutable place.
        match sig.params.first() {
            Some(Type::Ref(_, true)) => {
                if root_name(base).is_none() {
                    self.err(span, "a `&mut self` method needs a variable as its receiver".to_string());
                }
                self.require_mutable_root(base);
            }
            Some(Type::Ref(_, false)) => {}
            _ => {
                let _ = self.expr(base);
            }
        }
        if sig.params.len() != args.len() + 1 {
            self.err(
                span,
                format!("`{}` expects {} argument(s), found {}", fn_name, sig.params.len() - 1, args.len()),
            );
        }
        for (i, a) in args.iter().enumerate() {
            let pt = match sig.params.get(i + 1) {
                Some(t) => t.clone(),
                None => {
                    self.expr(a);
                    continue;
                }
            };
            match &pt {
                Type::Ref(inner, want_mut) => match &a.kind {
                    ExprKind::Borrow(place, is_mut) => {
                        if *want_mut && !*is_mut {
                            self.err(a.span, format!("argument {} of `{}`: expected `&mut {}`", i + 1, fn_name, inner));
                        }
                        let place_ty = self.place_expr(place);
                        if !compatible(&place_ty, inner) && !self.coerces_to(&place_ty, inner) {
                            self.err(
                                place.span,
                                format!("argument {} of `{}`: expected `{}`, found `{}`", i + 1, fn_name, inner, place_ty),
                            );
                        }
                        if *is_mut {
                            self.require_mutable_root(place);
                        }
                    }
                    _ => {
                        let declared = self.declared_type(a);
                        let ok = match &declared {
                            Some(Type::Ref(ai, am)) => compatible(ai, inner) && !(*want_mut && !*am),
                            _ => false,
                        };
                        if !ok {
                            self.err(a.span, format!("argument {} of `{}`: expected `{}`", i + 1, fn_name, pt));
                        }
                    }
                },
                _ => {
                    if matches!(a.kind, ExprKind::Borrow(..)) {
                        self.err(a.span, format!("argument {} of `{}` is a borrow, but the parameter is not a reference", i + 1, fn_name));
                        continue;
                    }
                    let at = self.arg_expr(a, &pt);
                    self.unify(&at, &pt, a.span, &format!("argument {} of `{}`", i + 1, fn_name));
                }
            }
        }
        sig.ret
    }

    /// A concrete type coerces to `dyn Trait` when it implements the trait.
    fn coerces_to(&self, actual: &Type, expected: &Type) -> bool {
        match expected {
            Type::Dyn(trait_name) => match actual {
                Type::Dyn(t) => t == trait_name,
                other => self.checked.type_traits.contains(&(other.to_string(), trait_name.clone())),
            },
            Type::Ref(inner, want_mut) => match actual {
                Type::Ref(actual_inner, actual_mut) => (!*want_mut || *actual_mut) && self.coerces_to(actual_inner, inner),
                _ => false,
            },
            _ => false,
        }
    }

    fn unify(&mut self, actual: &Type, expected: &Type, span: Span, what: &str) {
        if let Type::Dyn(t) = expected {
            if !self.checked.traits.contains_key(t) && *actual != Type::Never {
                self.err(span, format!("unknown trait `{}`", t));
            }
        }
        if !compatible(actual, expected) && !self.coerces_to(actual, expected) {
            self.err(span, format!("{}: expected `{}`, found `{}`", what, expected, actual));
        }
        if *actual == Type::IntLit {
            if let Some(v) = self.literal_at.get(&(span.line, span.col)).copied() {
                self.check_literal_range(v, expected, span);
            }
        }
    }

    /// Rejects an integer literal that does not fit the target type.
    fn check_literal_range(&mut self, value: i64, expected: &Type, span: Span) {
        let (lo, hi) = match expected {
            Type::I8 => (-128, 127),
            Type::I16 => (-32768, 32767),
            Type::I32 => (-2147483648, 2147483647),
            Type::I64 => (i64::MIN, i64::MAX),
            Type::U8 => (0, 255),
            Type::U16 => (0, 65535),
            Type::U32 => (0, 4294967295),
            // The lexer only produces i64-sized literals.
            Type::U64 => (0, i64::MAX),
            _ => return,
        };
        if value < lo || value > hi {
            self.err(span, format!("literal {} does not fit in `{}`", value, expected));
        }
    }

    fn block(&mut self, b: &Block) {
        self.push_scope();
        let depth = self.scopes.len();
        // Last statement of this block that mentions each name.
        let mut last_use: HashMap<String, usize> = HashMap::new();
        for (i, s) in b.stmts.iter().enumerate() {
            let mut names: Vec<String> = Vec::new();
            collect_stmt_names(s, &mut names);
            for n in names {
                last_use.insert(n, i);
            }
        }
        for (i, s) in b.stmts.iter().enumerate() {
            // A borrow held by a reference variable ends after its last use.
            self.borrows.retain(|br| {
                if br.depth == depth {
                    if let Some(rv) = &br.ref_var {
                        if let Some(&last) = last_use.get(rv) {
                            return last >= i;
                        }
                    }
                }
                true
            });
            self.stmt(s);
        }
        self.pop_scope();
    }

    fn stmt(&mut self, s: &Stmt) -> bool {
        // returns whether this statement always transfers control (return/break/continue)
        match &s.kind {
            StmtKind::Let { name, ty, mutable, init } => {
                let mut borrow_of: Option<(String, bool)> = None;
                let it = match &init.kind {
                    ExprKind::Borrow(place, m) => {
                        self.borrow_place(place, *m, s.span);
                        if let Some(root) = root_name(place) {
                            borrow_of = Some((root.to_string(), *m));
                        }
                        Type::Ref(Box::new(self.place_expr(place)), *m)
                    }
                    _ => self.expr(init),
                };
                let final_ty = match ty {
                    Some(declared) => {
                        self.unify(&it, declared, init.span, &format!("`let {}`", name));
                        declared.clone()
                    }
                    None => {
                        if it == Type::IntLit {
                            Type::I64
                        } else {
                            it
                        }
                    }
                };
                self.declare(name, final_ty, *mutable, s.span);
                if let Some((root, m)) = borrow_of {
                    self.add_borrow(&root, m, Some(name.clone()));
                }
                false
            }
            StmtKind::Assign { target, value } => {
                let vt = self.expr(value);
                match &target.kind {
                    ExprKind::Var(name) => {
                        self.check_write(name, s.span);
                        let info = self.lookup(name).cloned();
                        match info {
                            Some(v) => match &v.ty {
                                Type::Ref(inner, true) => {
                                    let inner = (**inner).clone();
                                    self.unify(&vt, &inner, value.span, "assignment through reference");
                                }
                                Type::Ref(_, false) => {
                                    self.err(s.span, format!("cannot assign through shared reference `{}`", name));
                                }
                                ty => {
                                    if !v.mutable {
                                        self.err(s.span, format!("cannot assign to immutable `{}`; declare it with `let mut`", name));
                                    }
                                    self.unify(&vt, ty, value.span, "assignment");
                                    if let Some(i) = self.lookup_mut(name) {
                                        i.moved = false;
                                    }
                                }
                            },
                            None => {
                                if self.checked.consts.contains_key(name) {
                                    self.err(target.span, format!("cannot assign to constant `{}`", name));
                                } else {
                                    self.err(target.span, format!("unknown variable `{}`", name));
                                }
                            }
                        }
                    }
                    ExprKind::Index(base, idx) => {
                        let bt = self.place_expr(base);
                        let it = self.expr(idx);
                        if !it.is_integer() && it != Type::Never {
                            self.err(idx.span, "array index must be an integer".to_string());
                        }
                        match indexable_elem(&bt, &self.checked.structs) {
                            Some(elem) => self.unify(&vt, &elem, value.span, "assignment"),
                            None if bt == Type::Never => {}
                            None => self.err(target.span, format!("cannot index `{}`", bt)),
                        }
                        self.require_mutable_root(base);
                    }
                    ExprKind::Field(base, field) => {
                        let bt = self.place_expr(base);
                        let ft = match &bt {
                            Type::Named(n) => self
                                .checked
                                .structs
                                .get(n)
                                .and_then(|fs| fs.iter().find(|(f, _)| f == field).map(|(_, t)| t.clone()))
                                .unwrap_or(Type::Never),
                            Type::Never => Type::Never,
                            other => {
                                self.err(target.span, format!("cannot access field on `{}`", other));
                                Type::Never
                            }
                        };
                        match ft {
                            Type::Ref(_, false) => {
                                self.err(
                                    s.span,
                                    format!("cannot assign through shared reference field `{}`", field),
                                );
                            }
                            Type::Ref(inner, true) => {
                                // Writing through the reference does not mutate the struct itself.
                                self.unify(&vt, &inner, value.span, "assignment through reference field");
                            }
                            other => {
                                self.unify(&vt, &other, value.span, "assignment");
                                self.require_mutable_root(base);
                            }
                        }
                    }
                    _ => self.err(target.span, "invalid assignment target".to_string()),
                }
                false
            }
            StmtKind::Expr(e) => {
                self.expr(e);
                false
            }
            StmtKind::Return(v) => {
                let t = match v {
                    Some(e) => self.expr(e),
                    None => Type::Unit,
                };
                let ret = self.ret.clone();
                self.unify(&t, &ret, s.span, "return");
                true
            }
            StmtKind::If { cond, then_block, else_block } => {
                let ct = self.expr(cond);
                if ct != Type::Bool && ct != Type::Never {
                    self.err(cond.span, format!("`if` condition must be bool, found `{}`", ct));
                }
                let before = self.scopes.clone();
                self.block(then_block);
                let after_then = self.scopes.clone();
                self.scopes = before.clone();
                if let Some(eb) = else_block {
                    self.block(eb);
                }
                let after_else = self.scopes.clone();
                let then_returns = always_returns(then_block);
                let else_returns = else_block.as_ref().map(always_returns).unwrap_or(false);
                // A branch that always returns never reaches the code after the
                // `if`, so its moves and borrows do not affect that code.
                self.scopes = if then_returns && !else_returns {
                    after_else
                } else if else_returns && !then_returns {
                    after_then
                } else {
                    merge_scopes(&before, &after_then, &after_else, else_block.is_some())
                };
                then_returns && else_returns
            }
            StmtKind::While { cond, invariants, body } => {
                let ct = self.expr(cond);
                if ct != Type::Bool && ct != Type::Never {
                    self.err(cond.span, format!("`while` condition must be bool, found `{}`", ct));
                }
                for inv in invariants {
                    let it = self.expr(inv);
                    if it != Type::Bool && it != Type::Never {
                        self.err(inv.span, format!("loop invariant must be bool, found `{}`", it));
                    }
                }
                let before = self.scopes.clone();
                self.in_loop += 1;
                self.block(body);
                self.in_loop -= 1;
                let after_body = self.scopes.clone();
                self.scopes = merge_scopes(&before, &after_body, &before, true);
                false
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.in_loop == 0 {
                    self.err(s.span, "`break`/`continue` outside of a loop".to_string());
                }
                true
            }
            StmtKind::Block(b) => {
                self.block(b);
                always_returns(b)
            }
            StmtKind::Match { scrutinee, arms } => {
                let st = self.expr(scrutinee);
                // Enum matches are checked per variant; scalar matches need a
                // `_` arm to be exhaustive.
                let enum_name = match &st {
                    Type::Named(n) if self.checked.enums.contains_key(n) => Some(n.clone()),
                    Type::Named(n) => {
                        self.err(scrutinee.span, format!("cannot match on `{}`: only enums and scalars", n));
                        None
                    }
                    Type::Never => None,
                    other if other.is_integer() || *other == Type::Bool || *other == Type::Str || *other == Type::String => None,
                    other => {
                        self.err(scrutinee.span, format!("cannot match on `{}`", other));
                        None
                    }
                };
                let variants = enum_name
                    .as_ref()
                    .and_then(|n| self.checked.enums.get(n))
                    .cloned()
                    .unwrap_or_default();
                let mut seen_literals: Vec<String> = Vec::new();
                let mut covered: Vec<String> = Vec::new();
                let mut has_wildcard = false;
                let mut all_return = !arms.is_empty();
                for arm in arms {
                    self.push_scope();
                    let bindings = self.check_pattern(
                        &arm.pattern,
                        &enum_name,
                        &variants,
                        &st,
                        &mut covered,
                        &mut seen_literals,
                        &mut has_wildcard,
                        arm.span,
                    );
                    for (b, t) in bindings {
                        self.declare(&b, t, false, arm.span);
                    }
                    self.block(&arm.body);
                    if !always_returns(&arm.body) {
                        all_return = false;
                    }
                    self.pop_scope();
                }
                if !has_wildcard {
                    match &enum_name {
                        Some(_) => {
                            let missing: Vec<String> =
                                variants.iter().map(|(v, _)| v.clone()).filter(|v| !covered.contains(v)).collect();
                            if !missing.is_empty() {
                                self.err(s.span, format!("non-exhaustive match; missing: {}", missing.join(", ")));
                            }
                        }
                        None if st != Type::Never => {
                            // `true` and `false` together cover a bool.
                            let bool_complete = st == Type::Bool
                                && seen_literals.iter().any(|l| l == "true")
                                && seen_literals.iter().any(|l| l == "false");
                            if !bool_complete {
                                self.err(s.span, "non-exhaustive match; add a `_` arm".to_string());
                            }
                        }
                        None => {}
                    }
                }
                all_return
            }
        }
    }

    /// Checks that `place` can be borrowed with the requested mutability.
    fn borrow_place(&mut self, place: &Expr, mutable: bool, span: Span) {
        let _ = span;
        // A borrow needs storage to point at.
        if !is_place_expr(place) {
            self.err(place.span, "cannot borrow a temporary value; bind it to a variable first".to_string());
        }
        if let Some(root) = root_name(place) {
            match self.active_borrow(root) {
                Some(_) if mutable => self.err(place.span, format!("cannot borrow `{}` as mutable while it is already borrowed", root)),
                Some(true) => self.err(place.span, format!("cannot borrow `{}` while it is mutably borrowed", root)),
                _ => {}
            }
        }
        if mutable {
            self.require_mutable_root(place);
        }
    }

    fn require_mutable_root(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Var(name) => {
                self.check_write(name, e.span);
                if self.lookup(name).is_none() && self.checked.consts.contains_key(name) {
                    self.err(e.span, format!("cannot mutate constant `{}`", name));
                    return;
                }
                if let Some(v) = self.lookup(name) {
                    match &v.ty {
                        Type::Ref(_, true) => {}
                        Type::Ref(_, false) => {
                            self.err(e.span, format!("cannot mutate `{}` through a shared reference", name));
                        }
                        _ if !v.mutable => {
                            self.err(e.span, format!("cannot mutate `{}`; declare it with `let mut`", name));
                        }
                        _ => {}
                    }
                }
            }
            ExprKind::Index(base, _) | ExprKind::Field(base, _) => self.require_mutable_root(base),
            _ => {}
        }
    }
}

/// Conservative merge after a branch: a variable counts as moved if any path moved it.
fn merge_scopes(
    before: &[HashMap<String, VarInfo>],
    a: &[HashMap<String, VarInfo>],
    b: &[HashMap<String, VarInfo>],
    both: bool,
) -> Vec<HashMap<String, VarInfo>> {
    let depth = before.len();
    let mut out = before.to_vec();
    for d in 0..depth {
        for (name, info) in out[d].iter_mut() {
            let moved_a = a.get(d).and_then(|s| s.get(name)).map(|v| v.moved).unwrap_or(info.moved);
            let moved_b = if both {
                b.get(d).and_then(|s| s.get(name)).map(|v| v.moved).unwrap_or(info.moved)
            } else {
                info.moved
            };
            info.moved = info.moved || moved_a || moved_b;
        }
    }
    out
}

pub fn always_returns(b: &Block) -> bool {
    match b.stmts.last() {
        None => false,
        Some(s) => match &s.kind {
            StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => true,
            StmtKind::If { then_block, else_block, .. } => {
                always_returns(then_block) && else_block.as_ref().map(always_returns).unwrap_or(false)
            }
            StmtKind::Block(inner) => always_returns(inner),
            StmtKind::Match { arms, .. } => !arms.is_empty() && arms.iter().all(|a| always_returns(&a.body)),
            _ => false,
        },
    }
}

pub fn is_copy(t: &Type) -> bool {
    match t {
        Type::Ref(_, _) => true,
        Type::Tuple(items) => items.iter().all(is_copy),
        Type::Array(elem, _) => is_copy(elem),
        Type::Named(_) => false,
        Type::String => false,
        Type::CStr => false,
        Type::Dyn(_) => false,
        Type::Thread => false,
        // Heap arrays are a handle to shared storage.
        Type::App(..) => false,
        // A closure is a code pointer plus captured values; copying it is
        // safe because calls never mutate the capture environment in place.
        Type::Fn(_, _) => true,
        Type::Never | Type::IntLit => true,
        _ => true,
    }
}

/// Element type of a value that can be indexed: an array, or a struct laid out
/// like `std::vec::Vec` (a `buf: Buffer<T>` field). After monomorphization a
/// `Vec<i64>` is a `Type::Named` specialization, so the check is structural.
pub fn indexable_elem(t: &Type, structs: &HashMap<String, Vec<(String, Type)>>) -> Option<Type> {
    match t {
        Type::Array(elem, _) => Some((**elem).clone()),
        Type::App(name, args) if crate::ast::is_vec_name(name) && args.len() == 1 => Some(args[0].clone()),
        Type::Named(n) => {
            for (fname, fty) in structs.get(n)? {
                if fname == "buf" {
                    if let Type::App(bn, bargs) = fty {
                        if bn == "Buffer" && bargs.len() == 1 {
                            return Some(bargs[0].clone());
                        }
                    }
                }
            }
            None
        }
        _ => None,
    }
}

/// Types whose values can be compared with `==` / `!=`.
pub fn is_comparable(t: &Type) -> bool {
    match t {
        t if t.is_numeric() => true,
        Type::Bool | Type::Str | Type::String | Type::Never => true,
        Type::Dyn(_) | Type::Thread => false,
        Type::Array(el, _) => is_comparable(el),
        Type::Tuple(items) => items.iter().all(is_comparable),
        Type::Named(_) => true,
        _ => false,
    }
}

/// Types that can cross the C ABI in the current FFI subset.
fn is_ffi_scalar(t: &Type) -> bool {
    match t {
        Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::U8 | Type::U16 | Type::U32 | Type::U64 | Type::F32
        | Type::F64 | Type::Bool | Type::CStr | Type::Ptr => true,
        // `&mut Ptr` lets a C function hand back a handle.
        Type::Ref(inner, _) => matches!(**inner, Type::Ptr),
        // A callback: a C function pointer that calls back into Krait.
        Type::Fn(params, ret) => params.iter().all(is_ffi_scalar) && (**ret == Type::Unit || is_ffi_scalar(ret)),
        _ => false,
    }
}

/// Whether an expression denotes storage (a variable, or a field or element of one).
fn is_place_expr(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Var(_) => true,
        ExprKind::Index(base, _) | ExprKind::Field(base, _) => is_place_expr(base),
        _ => false,
    }
}

pub fn root_name(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Index(b, _) | ExprKind::Field(b, _) => root_name(b),
        _ => None,
    }
}

fn expr_mentions(e: &Expr, name: &str) -> bool {
    match &e.kind {
        ExprKind::Var(n) => n == name,
        ExprKind::Unary(_, x) | ExprKind::Cast(x, _) | ExprKind::ArrayRepeat(x, _) | ExprKind::Borrow(x, _) => {
            expr_mentions(x, name)
        }
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => expr_mentions(a, name) || expr_mentions(b, name),
        ExprKind::MethodCall(base, _, args) => expr_mentions(base, name) || args.iter().any(|a| expr_mentions(a, name)),
        ExprKind::Field(a, _) => expr_mentions(a, name),
        ExprKind::Call(_, args) | ExprKind::ArrayLit(args) => args.iter().any(|a| expr_mentions(a, name)),
        ExprKind::GenericCall(_, _, args) => args.iter().any(|a| expr_mentions(a, name)),
        ExprKind::StructLit(_, _, fs) => fs.iter().any(|(_, v)| expr_mentions(v, name)),
        _ => false,
    }
}

fn contains_ref(t: &Type) -> bool {
    match t {
        Type::Ref(_, _) => true,
        Type::Array(el, _) => contains_ref(el),
        Type::App(_, args) => args.iter().any(contains_ref),
        _ => false,
    }
}

fn compatible(a: &Type, b: &Type) -> bool {
    if a == b {
        return true;
    }
    if let (Type::Ref(ai, _), Type::Ref(bi, false)) = (a, b) {
        return compatible(ai, bi);
    }
    // An owned String can be used where a borrowed str is expected: the
    // callee only reads it, and it cannot outlive the call.
    if matches!((a, b), (Type::String, Type::Str)) {
        return true;
    }
    match (a, b) {
        (Type::Never, _) | (_, Type::Never) => true,
        (Type::IntLit, t) => t.is_numeric(),
        (t, Type::IntLit) => t.is_numeric(),
        (Type::Tuple(xs), Type::Tuple(ys)) => {
            xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| compatible(x, y))
        }
        (Type::Array(x, n), Type::Array(y, m)) => n == m && compatible(x, y),
        (Type::App(an, aa), Type::App(bn, ba)) => {
            an == bn && aa.len() == ba.len() && aa.iter().zip(ba).all(|(x, y)| compatible(x, y))
        }
        _ => false,
    }
}

fn join(a: &Type, b: &Type) -> Type {
    match (a, b) {
        (Type::Never, x) | (x, Type::Never) => x.clone(),
        (Type::IntLit, x) | (x, Type::IntLit) => x.clone(),
        (Type::F64, _) | (_, Type::F64) => Type::F64,
        (Type::F32, _) | (_, Type::F32) => Type::F32,
        (Type::I64, _) | (_, Type::I64) => Type::I64,
        (Type::U64, _) | (_, Type::U64) => Type::U64,
        (x, _) => x.clone(),
    }
}

pub fn arith_result(a: &Type, b: &Type) -> Type {
    let j = join(a, b);
    if j == Type::IntLit {
        Type::I64
    } else {
        j
    }
}

/// Constant-evaluates a contract expression using only literals.
/// Returns `Some(true)` when the expression is statically `true`.
pub fn const_eval(e: &Expr) -> Option<bool> {
    match &e.kind {
        ExprKind::Bool(b) => Some(*b),
        ExprKind::Unary(UnOp::Not, inner) => const_eval(inner).map(|b| !b),
        ExprKind::Binary(op, l, r) => {
            let a = const_eval(l)?;
            let b = const_eval(r)?;
            match op {
                BinOp::And => Some(a && b),
                BinOp::Or => Some(a || b),
                BinOp::Eq => Some(a == b),
                BinOp::Ne => Some(a != b),
                _ => None,
            }
        }
        _ => None,
    }
}

pub fn check(
    program: &Program,
    registry: &crate::mono::TraitRegistry,
) -> Result<(Checked, Vec<CheckError>), Vec<CheckError>> {
    let mut structs: HashMap<String, Vec<(String, Type)>> = HashMap::new();
    let mut fns: HashMap<String, FnSig> = HashMap::new();
    let mut errors: Vec<CheckError> = Vec::new();

    let mut enums: HashMap<String, Vec<(String, Vec<Type>)>> = HashMap::new();
    let mut extern_structs: std::collections::HashSet<String> = std::collections::HashSet::new();
    for item in &program.items {
        if let Item::Struct(sd) = item {
            if sd.is_extern {
                extern_structs.insert(sd.name.clone());
            }
        }
    }
    for item in &program.items {
        match item {
            Item::Enum(en) => {
                if enums.contains_key(&en.name) {
                    errors.push(CheckError { span: en.span, msg: format!("duplicate enum `{}`", en.name) });
                }
                let mut seen = Vec::new();
                for (vname, payload) in &en.variants {
                    if seen.contains(vname) {
                        errors.push(CheckError {
                            span: en.span,
                            msg: format!("duplicate variant `{}` in enum `{}`", vname, en.name),
                        });
                    }
                    seen.push(vname.clone());
                    for t in payload {
                        validate_type(t, &en.name, en.span, &mut errors);
                        if contains_ref(t) {
                            errors.push(CheckError {
                                span: en.span,
                                msg: format!("enum `{}`: references in enum payloads are not supported yet", en.name),
                            });
                        }
                    }
                }
                enums.insert(en.name.clone(), en.variants.clone());
            }
            Item::Struct(s) => {
                if structs.contains_key(&s.name) {
                    errors.push(CheckError { span: s.span, msg: format!("duplicate struct `{}`", s.name) });
                }
                let mut seen = Vec::new();
                for (fname, fty) in &s.fields {
                    if seen.contains(fname) {
                        errors.push(CheckError {
                            span: s.span,
                            msg: format!("duplicate field `{}` in struct `{}`", fname, s.name),
                        });
                    }
                    seen.push(fname.clone());
                    validate_type(fty, &s.name, s.span, &mut errors);
                    if s.is_extern && !is_ffi_scalar(fty) {
                        errors.push(CheckError {
                            span: s.span,
                            msg: format!(
                                "extern struct `{}` field `{}`: only C-compatible scalars are allowed, found `{}`",
                                s.name, fname, fty
                            ),
                        });
                    }
                }
                structs.insert(s.name.clone(), s.fields.clone());
            }
            // The loader resolves modules and imports before checking, and
            // `impl` blocks are desugared to functions before monomorphization.
            Item::Mod { .. } | Item::Use { .. } | Item::Impl { .. } | Item::Trait(_) => {}
            Item::Const(_) => {}
            Item::Fn(f) => {
                let params: Vec<Type> = f.params.iter().map(|(_, t)| t.clone()).collect();
                if fns.insert(f.name.clone(), FnSig { params, ret: f.ret.clone() }).is_some() {
                    errors.push(CheckError { span: f.span, msg: format!("duplicate function `{}`", f.name) });
                }
            }
        }
    }

    // Top-level constants are evaluated once, in dependency order.
    let mut consts: HashMap<String, (Type, ConstValue)> = HashMap::new();
    {
        let mut pending: Vec<&ConstDecl> = program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Const(c) => Some(c),
                _ => None,
            })
            .collect();
        loop {
            let mut progressed = false;
            let mut still: Vec<&ConstDecl> = Vec::new();
            for c in pending {
                if consts.contains_key(&c.name) {
                    errors.push(CheckError { span: c.span, msg: format!("duplicate constant `{}`", c.name) });
                    continue;
                }
                if !matches!(
                    c.ty,
                    Type::I8
                        | Type::I16
                        | Type::I32
                        | Type::I64
                        | Type::U8
                        | Type::U16
                        | Type::U32
                        | Type::U64
                        | Type::F32
                        | Type::F64
                        | Type::Bool
                        | Type::Str
                ) {
                    errors.push(CheckError {
                        span: c.span,
                        msg: format!(
                            "constant `{}`: only integer, float, bool and str constants are supported, found `{}`",
                            c.name, c.ty
                        ),
                    });
                    continue;
                }
                match eval_const_value(&c.value, &consts) {
                    Ok(v) => match fit_const_value(&v, &c.ty) {
                        Ok(fitted) => {
                            consts.insert(c.name.clone(), (c.ty.clone(), fitted));
                            progressed = true;
                        }
                        Err(msg) => errors.push(CheckError {
                            span: c.span,
                            msg: format!("constant `{}`: {}", c.name, msg),
                        }),
                    },
                    Err(ConstEvalErr::Unresolved) => still.push(c),
                    Err(ConstEvalErr::Msg(msg)) => errors.push(CheckError {
                        span: c.span,
                        msg: format!("constant `{}`: {}", c.name, msg),
                    }),
                }
            }
            if still.is_empty() {
                break;
            }
            if !progressed {
                for c in still {
                    errors.push(CheckError {
                        span: c.span,
                        msg: format!(
                            "constant `{}`: value is not a constant expression (or depends on a cycle)",
                            c.name
                        ),
                    });
                }
                break;
            }
            pending = still;
        }
    }

    // Struct field types may name other structs, so validate after collection.
    for item in &program.items {
        if let Item::Fn(f) = item {
            let mut names = Vec::new();
            for (pname, pty) in &f.params {
                if names.contains(pname) {
                    errors.push(CheckError { span: f.span, msg: format!("duplicate parameter `{}`", pname) });
                }
                names.push(pname.clone());
                validate_type(pty, &f.name, f.span, &mut errors);
            }
            validate_type(&f.ret, &f.name, f.span, &mut errors);
            if f.is_extern {
                let points_at_extern_struct = |t: &Type| match t {
                    Type::Ref(inner, _) => match &**inner {
                        Type::Named(n) => extern_structs.contains(n),
                        _ => false,
                    },
                    _ => false,
                };
                let returns_extern_struct = |t: &Type| match t {
                    Type::Named(n) => extern_structs.contains(n),
                    _ => false,
                };
                for (pname, pty) in &f.params {
                    if !is_ffi_scalar(pty) && !points_at_extern_struct(pty) {
                        errors.push(CheckError {
                            span: f.span,
                            msg: format!("extern `{}` parameter `{}`: only integers, floats and bool can cross the C boundary, found `{}`", f.name, pname, pty),
                        });
                    }
                }
                if f.ret == Type::CStr {
                    errors.push(CheckError {
                        span: f.span,
                        msg: format!("extern `{}`: returning CStr is not supported yet (the returned pointer is borrowed, not owned)", f.name),
                    });
                }
                if f.ret != Type::Unit && !is_ffi_scalar(&f.ret) && !returns_extern_struct(&f.ret) {
                    errors.push(CheckError {
                        span: f.span,
                        msg: format!("extern `{}`: only integers, floats, bool or () can be returned, found `{}`", f.name, f.ret),
                    });
                }
                if !f.requires.is_empty() || !f.ensures.is_empty() {
                    errors.push(CheckError {
                        span: f.span,
                        msg: format!("extern `{}`: contracts on extern functions are not supported yet", f.name),
                    });
                }
            }
            if contains_ref(&f.ret) {
                errors.push(CheckError {
                    span: f.span,
                    msg: format!("`{}`: returning a reference is not supported yet", f.name),
                });
            }
        }
    }

    let mut checked = Checked {
        consts: consts.clone(),
        proved_bounds: std::collections::HashSet::new(),
        proved_arith: std::collections::HashSet::new(),
        type_traits: registry.type_traits.clone(),
        traits: registry.traits.clone(),
        structs: structs.clone(),
        enums: enums.clone(),
        fns: fns.clone(),
        main_ret: Type::Unit,
        reports: Vec::new(),
    };

    let mut has_main = false;

    // Every function, so call-site precondition checks can look up callees.
    let fn_decls: HashMap<String, &FnDecl> = program
        .items
        .iter()
        .filter_map(|i| match i {
            Item::Fn(f) => Some((f.name.clone(), f)),
            _ => None,
        })
        .collect();

    for item in &program.items {
        if let Item::Fn(f) = item {
            if f.name == "main" {
                has_main = true;
                checked.main_ret = f.ret.clone();
            }
            let mut pending_reports: Vec<ContractReport> = Vec::new();
            let range_facts = crate::range::analyze(f, &fn_decls, &consts);
            for (span, msg) in &range_facts.invariant_errors {
                errors.push(CheckError { span: *span, msg: msg.clone() });
            }
            for ob in &range_facts.call_obligations {
                if ob.violated {
                    errors.push(CheckError {
                        span: ob.span,
                        msg: format!("precondition of `{}` cannot hold here: `{}` is false", ob.callee, ob.clause),
                    });
                }
                pending_reports.push(ContractReport {
                    span: ob.span,
                    fn_name: format!("{} -> {}", f.name, ob.callee),
                    kind: "call",
                    text: ob.clause.clone(),
                    status: if ob.proved { ContractStatus::Proved } else { ContractStatus::Runtime },
                    rule: if ob.proved { ob.rule } else { "runtime" },
                });
            }
            let range_proved = range_facts.ensures.clone();
            let proved_bounds: Vec<usize> = range_facts.in_bounds.iter().cloned().collect();
            let proved_arith: Vec<usize> = range_facts.safe_arith.iter().cloned().collect();
            let mut ctx = FnCtx {
                checked: &checked,
                scopes: vec![HashMap::new()],
                borrows: Vec::new(),
                literal_at: HashMap::new(),
                ret: f.ret.clone(),
                errors: Vec::new(),
                in_loop: 0,
            };
            for (pname, pty) in &f.params {
                let mutable = matches!(pty, Type::Ref(_, true));
                ctx.declare(pname, pty.clone(), mutable, f.span);
            }

            // Contracts: requires sees parameters; ensures also sees `result`.
            for c in &f.requires {
                let t = ctx.expr(c);
                if t != Type::Bool && t != Type::Never {
                    ctx.err(c.span, format!("`requires` must be bool, found `{}`", t));
                }
                let req_proved = const_eval(c) == Some(true);
                pending_reports.push(ContractReport {
                    span: c.span,
                    fn_name: f.name.clone(),
                    kind: "requires",
                    text: expr_source(c),
                    status: if req_proved { ContractStatus::Proved } else { ContractStatus::Runtime },
                    rule: if req_proved { "constant" } else { "runtime" },
                });
                // Re-declare params: checking a contract may have "moved" them.
                for (pname, pty) in &f.params {
                    if let Some(v) = ctx.lookup_mut(pname) {
                        v.moved = false;
                        let _ = pty;
                    }
                }
            }
            for (ci, c) in f.ensures.iter().enumerate() {
                ctx.push_scope();
                ctx.declare("result", f.ret.clone(), false, f.span);
                let t = ctx.expr(c);
                if t != Type::Bool && t != Type::Never {
                    ctx.err(c.span, format!("`ensures` must be bool, found `{}`", t));
                }
                ctx.pop_scope();
                let (status, rule) = if const_eval(c) == Some(true) {
                    (ContractStatus::Proved, "constant")
                } else if range_proved.get(ci).copied().unwrap_or(false) {
                    (ContractStatus::Proved, range_facts.ensures_rules.get(ci).copied().unwrap_or("interval"))
                } else {
                    (ContractStatus::Runtime, "runtime")
                };
                pending_reports.push(ContractReport {
                    span: c.span,
                    fn_name: f.name.clone(),
                    kind: "ensures",
                    text: expr_source(c),
                    status,
                    rule,
                });
                for (pname, pty) in &f.params {
                    if let Some(v) = ctx.lookup_mut(pname) {
                        v.moved = false;
                        let _ = pty;
                    }
                }
            }

            if f.is_extern {
                errors.extend(ctx.errors);
                continue;
            }
            ctx.block(&f.body);
            if f.ret != Type::Unit && !always_returns(&f.body) {
                ctx.err(f.body.span, format!("function `{}` must return a value of type `{}`", f.name, f.ret));
            }
            errors.extend(ctx.errors);
            checked.reports.extend(pending_reports);
            checked.proved_bounds.extend(proved_bounds);
            checked.proved_arith.extend(proved_arith);
        }
    }

    if !has_main {
        errors.push(CheckError { span: Span::default(), msg: "no `main` function".to_string() });
    }

    if errors.is_empty() {
        Ok((checked, errors))
    } else {
        Err(errors)
    }
}

fn validate_type(t: &Type, owner: &str, span: Span, errors: &mut Vec<CheckError>) {
    if let Type::Array(elem, n) = t {
        if *n == 0 {
            errors.push(CheckError { span, msg: format!("`{}`: zero-length arrays are not supported", owner) });
        }
        validate_type(elem, owner, span, errors);
    }
}

/// Renders an expression back to source for contract reports.
pub fn expr_source(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Float(x) => format!("{}", x),
        ExprKind::Str(s) => format!("{:?}", s),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Var(n) => n.clone(),
        ExprKind::Unary(op, inner) => match op {
            UnOp::Neg => format!("-{}", expr_source(inner)),
            UnOp::Not => format!("!{}", expr_source(inner)),
        },
        ExprKind::Binary(op, l, r) => {
            let sym = match op {
                BinOp::Add => "+",
                BinOp::Sub => "-",
                BinOp::Mul => "*",
                BinOp::Div => "/",
                BinOp::Rem => "%",
                BinOp::Eq => "==",
                BinOp::Ne => "!=",
                BinOp::Lt => "<",
                BinOp::Le => "<=",
                BinOp::Gt => ">",
                BinOp::Ge => ">=",
                BinOp::And => "&&",
                BinOp::Or => "||",
            };
            format!("{} {} {}", expr_source(l), sym, expr_source(r))
        }
        ExprKind::Call(name, args) => {
            let args: Vec<String> = args.iter().map(expr_source).collect();
            format!("{}({})", name, args.join(", "))
        }
        ExprKind::GenericCall(name, targs, args) => {
            let t: Vec<String> = targs.iter().map(|t| t.to_string()).collect();
            let a: Vec<String> = args.iter().map(expr_source).collect();
            format!("{}<{}>({})", name, t.join(", "), a.join(", "))
        }
        ExprKind::Index(b, i) => format!("{}[{}]", expr_source(b), expr_source(i)),
        ExprKind::Field(b, f) => format!("{}.{}", expr_source(b), f),
        ExprKind::StructLit(n, _, fs) => {
            let fs: Vec<String> = fs.iter().map(|(k, v)| format!("{}: {}", k, expr_source(v))).collect();
            format!("{} {{ {} }}", n, fs.join(", "))
        }
        ExprKind::ArrayRepeat(elem, n) => format!("[{}; {}]", expr_source(elem), n),
        ExprKind::TupleLit(items) => {
            let items: Vec<String> = items.iter().map(expr_source).collect();
            format!("({})", items.join(", "))
        }
        ExprKind::Closure(cl) => {
            let params: Vec<String> = cl.params.iter().map(|(n, t)| format!("{}: {}", n, t)).collect();
            format!("|{}| -> {} {{ ... }}", params.join(", "), cl.ret)
        }
        ExprKind::CallValue(callee, args) => {
            let args: Vec<String> = args.iter().map(expr_source).collect();
            format!("{}({})", expr_source(callee), args.join(", "))
        }
        ExprKind::MethodCall(base, m, args) => {
            let args: Vec<String> = args.iter().map(expr_source).collect();
            format!("{}.{}({})", expr_source(base), m, args.join(", "))
        }
        ExprKind::Borrow(inner, m) => {
            format!("&{}{}", if *m { "mut " } else { "" }, expr_source(inner))
        }
        ExprKind::Cast(inner, ty) => format!("{} as {}", expr_source(inner), ty),
        ExprKind::ArrayLit(es) => {
            let es: Vec<String> = es.iter().map(expr_source).collect();
            format!("[{}]", es.join(", "))
        }
    }
}


// ---------------------------------------------------------------------------
// Variable mentions per statement (for last-use borrow expiry)
// ---------------------------------------------------------------------------

fn collect_stmt_names(s: &Stmt, out: &mut Vec<String>) {
    match &s.kind {
        StmtKind::Let { name, init, .. } => {
            out.push(name.clone());
            collect_expr_names(init, out);
        }
        StmtKind::Assign { target, value } => {
            collect_expr_names(target, out);
            collect_expr_names(value, out);
        }
        StmtKind::Expr(e) => collect_expr_names(e, out),
        StmtKind::Return(v) => {
            if let Some(e) = v {
                collect_expr_names(e, out);
            }
        }
        StmtKind::If { cond, then_block, else_block } => {
            collect_expr_names(cond, out);
            for st in &then_block.stmts {
                collect_stmt_names(st, out);
            }
            if let Some(eb) = else_block {
                for st in &eb.stmts {
                    collect_stmt_names(st, out);
                }
            }
        }
        StmtKind::While { cond, invariants, body } => {
            collect_expr_names(cond, out);
            for inv in invariants {
                collect_expr_names(inv, out);
            }
            for st in &body.stmts {
                collect_stmt_names(st, out);
            }
        }
        StmtKind::Match { scrutinee, arms } => {
            collect_expr_names(scrutinee, out);
            for arm in arms {
                for st in &arm.body.stmts {
                    collect_stmt_names(st, out);
                }
            }
        }
        StmtKind::Block(b) => {
            for st in &b.stmts {
                collect_stmt_names(st, out);
            }
        }
        StmtKind::Break | StmtKind::Continue => {}
    }
}

fn collect_expr_names(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Var(n) | ExprKind::Call(n, _) => out.push(n.clone()),
        ExprKind::Unary(_, x)
        | ExprKind::Cast(x, _)
        | ExprKind::ArrayRepeat(x, _)
        | ExprKind::Borrow(x, _)
        | ExprKind::Field(x, _) => collect_expr_names(x, out),
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) => {
            collect_expr_names(a, out);
            collect_expr_names(b, out);
        }
        ExprKind::StructLit(_, _, fs) => {
            for (_, v) in fs {
                collect_expr_names(v, out);
            }
        }
        ExprKind::ArrayLit(items) => {
            for it in items {
                collect_expr_names(it, out);
            }
        }
        ExprKind::TupleLit(items) => {
            for it in items {
                collect_expr_names(it, out);
            }
        }
        ExprKind::GenericCall(n, _, args) => {
            out.push(n.clone());
            for a in args {
                collect_expr_names(a, out);
            }
        }
        ExprKind::MethodCall(base, _, args) => {
            collect_expr_names(base, out);
            for a in args {
                collect_expr_names(a, out);
            }
        }
        ExprKind::CallValue(callee, args) => {
            collect_expr_names(callee, out);
            for a in args {
                collect_expr_names(a, out);
            }
        }
        ExprKind::Closure(cl) => {
            for st in &cl.body.stmts {
                collect_stmt_names(st, out);
            }
        }
        ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) => {}
    }
}

// ---------------------------------------------------------------------------
// Constant expression evaluation
// ---------------------------------------------------------------------------

pub enum ConstEvalErr {
    /// Refers to a constant not evaluated yet.
    Unresolved,
    /// Not a constant expression.
    Msg(String),
}

/// Evaluates a constant expression from literals and already-known constants.
pub fn eval_const_value(
    e: &Expr,
    consts: &HashMap<String, (Type, ConstValue)>,
) -> Result<ConstValue, ConstEvalErr> {
    let num = |v: &ConstValue| -> Result<f64, ConstEvalErr> {
        match v {
            ConstValue::Int(n) => Ok(*n as f64),
            ConstValue::Float(x) => Ok(*x),
            other => Err(ConstEvalErr::Msg(format!("expected a number, found {:?}", other))),
        }
    };
    match &e.kind {
        ExprKind::Int(n) => Ok(ConstValue::Int(*n)),
        ExprKind::Float(x) => Ok(ConstValue::Float(*x)),
        ExprKind::Bool(b) => Ok(ConstValue::Bool(*b)),
        ExprKind::Str(s) => Ok(ConstValue::Str(s.clone())),
        ExprKind::Var(name) => match consts.get(name) {
            Some((_, v)) => Ok(v.clone()),
            None => Err(ConstEvalErr::Unresolved),
        },
        ExprKind::Unary(op, inner) => {
            let v = eval_const_value(inner, consts)?;
            match (op, v) {
                (UnOp::Neg, ConstValue::Int(n)) => n
                    .checked_neg()
                    .map(ConstValue::Int)
                    .ok_or_else(|| ConstEvalErr::Msg("integer overflow in constant".to_string())),
                (UnOp::Neg, ConstValue::Float(x)) => Ok(ConstValue::Float(-x)),
                (UnOp::Not, ConstValue::Bool(b)) => Ok(ConstValue::Bool(!b)),
                (op, other) => Err(ConstEvalErr::Msg(format!("cannot apply {:?} to {:?}", op, other))),
            }
        }
        ExprKind::Binary(op, l, r) => {
            let a = eval_const_value(l, consts)?;
            let b = eval_const_value(r, consts)?;
            match op {
                BinOp::And => match (a, b) {
                    (ConstValue::Bool(x), ConstValue::Bool(y)) => Ok(ConstValue::Bool(x && y)),
                    _ => Err(ConstEvalErr::Msg("`&&` needs bool constants".to_string())),
                },
                BinOp::Or => match (a, b) {
                    (ConstValue::Bool(x), ConstValue::Bool(y)) => Ok(ConstValue::Bool(x || y)),
                    _ => Err(ConstEvalErr::Msg("`||` needs bool constants".to_string())),
                },
                BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                    let outcome = match (&a, &b) {
                        (ConstValue::Int(x), ConstValue::Int(y)) => match op {
                            BinOp::Eq => x == y,
                            BinOp::Ne => x != y,
                            BinOp::Lt => x < y,
                            BinOp::Le => x <= y,
                            BinOp::Gt => x > y,
                            _ => x >= y,
                        },
                        (ConstValue::Float(_), ConstValue::Float(_))
                        | (ConstValue::Float(_), ConstValue::Int(_))
                        | (ConstValue::Int(_), ConstValue::Float(_)) => {
                            let (x, y) = (num(&a)?, num(&b)?);
                            match op {
                                BinOp::Eq => x == y,
                                BinOp::Ne => x != y,
                                BinOp::Lt => x < y,
                                BinOp::Le => x <= y,
                                BinOp::Gt => x > y,
                                _ => x >= y,
                            }
                        }
                        (ConstValue::Bool(x), ConstValue::Bool(y)) => match op {
                            BinOp::Eq => x == y,
                            BinOp::Ne => x != y,
                            _ => return Err(ConstEvalErr::Msg("bools can only be compared with == or !=".to_string())),
                        },
                        (ConstValue::Str(x), ConstValue::Str(y)) => match op {
                            BinOp::Eq => x == y,
                            BinOp::Ne => x != y,
                            _ => return Err(ConstEvalErr::Msg("strings can only be compared with == or !=".to_string())),
                        },
                        _ => return Err(ConstEvalErr::Msg("cannot compare these constants".to_string())),
                    };
                    Ok(ConstValue::Bool(outcome))
                }
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                    if let (ConstValue::Int(x), ConstValue::Int(y)) = (&a, &b) {
                        let (x, y) = (*x, *y);
                        let v = match op {
                            BinOp::Add => x.checked_add(y),
                            BinOp::Sub => x.checked_sub(y),
                            BinOp::Mul => x.checked_mul(y),
                            BinOp::Div => {
                                if y == 0 {
                                    return Err(ConstEvalErr::Msg("division by zero in constant".to_string()));
                                }
                                x.checked_div(y)
                            }
                            _ => {
                                if y == 0 {
                                    return Err(ConstEvalErr::Msg("remainder by zero in constant".to_string()));
                                }
                                x.checked_rem(y)
                            }
                        };
                        v.map(ConstValue::Int)
                            .ok_or_else(|| ConstEvalErr::Msg("integer overflow in constant".to_string()))
                    } else {
                        let (x, y) = (num(&a)?, num(&b)?);
                        let v = match op {
                            BinOp::Add => x + y,
                            BinOp::Sub => x - y,
                            BinOp::Mul => x * y,
                            BinOp::Div => x / y,
                            _ => x % y,
                        };
                        Ok(ConstValue::Float(v))
                    }
                }
            }
        }
        ExprKind::Cast(inner, ty) => {
            let v = eval_const_value(inner, consts)?;
            fit_const_value(&v, ty).map_err(ConstEvalErr::Msg)
        }
        _ => Err(ConstEvalErr::Msg("not a constant expression".to_string())),
    }
}

/// The inclusive range of an integer type, if `t` is one.
pub fn int_type_range(t: &Type) -> Option<(i64, i64)> {
    match t {
        Type::I8 => Some((i8::MIN as i64, i8::MAX as i64)),
        Type::I16 => Some((i16::MIN as i64, i16::MAX as i64)),
        Type::I32 => Some((i32::MIN as i64, i32::MAX as i64)),
        Type::I64 => Some((i64::MIN, i64::MAX)),
        Type::U8 => Some((0, u8::MAX as i64)),
        Type::U16 => Some((0, u16::MAX as i64)),
        Type::U32 => Some((0, u32::MAX as i64)),
        // The front end only produces i64-sized literals, so u64 tops out at i64::MAX.
        Type::U64 => Some((0, i64::MAX)),
        _ => None,
    }
}

/// Checks a constant value against a declared type and converts it (e.g.
/// integer to float).
pub fn fit_const_value(v: &ConstValue, ty: &Type) -> Result<ConstValue, String> {
    if let Some((lo, hi)) = int_type_range(ty) {
        return match v {
            ConstValue::Int(n) => {
                if *n < lo || *n > hi {
                    Err(format!("value {} does not fit in `{}`", n, ty))
                } else {
                    Ok(ConstValue::Int(*n))
                }
            }
            other => Err(format!("expected an integer for `{}`, found {:?}", ty, other)),
        };
    }
    match (ty, v) {
        (Type::F32 | Type::F64, ConstValue::Int(n)) => Ok(ConstValue::Float(*n as f64)),
        (Type::F32 | Type::F64, ConstValue::Float(x)) => Ok(ConstValue::Float(*x)),
        (Type::Bool, ConstValue::Bool(b)) => Ok(ConstValue::Bool(*b)),
        (Type::Str, ConstValue::Str(s)) => Ok(ConstValue::Str(s.clone())),
        (_, other) => Err(format!("value {:?} does not match type `{}`", other, ty)),
    }
}
