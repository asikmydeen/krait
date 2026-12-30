//! What a `std::task::Port` takes. The builtins `port_new`, `port_send` and `port_take` are for that type
//! alone: they know what a value is, and `runtime/port.c` only how large it is.

use std::collections::HashSet;

use super::*;

/// The type, before its argument, and what is inside of it: the end that one thread has.
const PORT: &str = "std::task::Port<";
pub const PORT_END: &str = "std::task::PortEnd";
/// Runs its closure on another thread, as `spawn` does.
pub const ON_THREAD: &str = "std::task::on_thread";

/// Whether `name` is that function, for any type.
pub fn is_on_thread(name: &str) -> bool {
    name.strip_prefix(ON_THREAD).is_some_and(|rest| rest.is_empty() || rest.starts_with('<'))
}

/// Whether `t` is a port that C can send to, which has a function for each of these.
pub fn for_c(t: &Type) -> bool {
    matches!(t, Type::Ref(of, false) if matches!(&**of, Type::Named(n) if n.strip_prefix(PORT).is_some_and(|of| matches!(of, "i64>" | "f64>" | "String>"))))
}

/// What to write for a parameter of an `extern fn` that is a port, but none for C.
pub(super) fn hint(t: &Type) -> Option<String> {
    let of = if let Type::Ref(of, _) = t { of } else { t };
    let Type::Named(n) = of else { return None };
    n.starts_with(PORT).then(|| "; C can send to a `&Port<i64>`, `&Port<f64>` or `&Port<String>`".to_string())
}

/// Where the program calls `name`, a function of the library, or what in the library does so.
pub(super) fn called_from(program: &Program, name: &str) -> Option<Span> {
    let library = crate::loader::std_files();
    let mut todo = vec![name];
    let mut seen: HashSet<&str> = HashSet::new();
    while let Some(name) = todo.pop() {
        for item in &program.items {
            let Item::Fn(f) = item else { continue };
            let mut at = None;
            crate::effects::each_expr(&f.body, &mut |e| match &e.kind {
                ExprKind::Call(n, _) if n == name => at = at.or(Some(e.span)),
                _ => {}
            });
            match at {
                Some(_) if library.get(f.span.file as usize) == Some(&true) => if seen.insert(&f.name) { todo.push(&f.name) },
                Some(at) => return Some(at),
                None => {}
            }
        }
    }
    None
}

impl FnCtx<'_> {
    pub(super) fn port_builtin(&mut self, name: &str, args: &[Expr], span: Span) -> Type {
        let want = if name == "port_new" { 2 } else { 3 };
        if args.len() != want {
            self.err(span, self.wrong_count_for(name, want, args.len()));
            return Type::Never;
        }
        if name == "port_new" {
            let room = self.expr(&args[0]);
            self.unify(&room, &Type::I64, args[0].span, "port_new room");
            let none = self.expr(&args[1]);
            if let Some(of) = self.maybe_of(&none) {
                self.thread_values.push(ThreadValue { span, what: format!("a `{of}`"), ty: of, within: self.fn_name.clone() });
            }
            return Type::Ptr;
        }
        let end = match &args[0].kind {
            ExprKind::Borrow(place, _) => self.place_expr(place),
            _ => self.place_expr(&args[0]),
        };
        if !matches!(&end, Type::Named(n) if n == PORT_END) {
            self.err(args[0].span, format!("{} expects the end of a `std::task::Port`, found `{}`", name, end));
        }
        let given = self.expr(&args[1]);
        if name == "port_send" && self.keeps_borrow(&args[1], &given) {
            self.err(args[1].span, "cannot send a value that holds a borrow of a local".to_string());
        }
        let waits = self.expr(&args[2]);
        self.unify(&waits, &Type::Bool, args[2].span, name);
        if name == "port_send" { Type::Bool } else { given }
    }

    /// `T`, if `t` is a `Maybe<T>`.
    fn maybe_of(&self, t: &Type) -> Option<Type> {
        let Type::Named(n) = t else { return None };
        self.checked.enums.get(n)?.iter().find(|(v, _)| v == "Yes")?.1.first().cloned()
    }

    /// `a` runs on another thread. It is no value then: nobody else has it.
    pub(super) fn thread_closure(&mut self, a: &Expr) {
        let ExprKind::Closure(cl) = &a.kind else { return };
        self.closures.pop();
        for n in crate::ast::free_vars(&cl.body, &cl.params) {
            let Some(ty) = self.lookup(&n).map(|v| v.ty.clone()) else { continue };
            if let Type::Ref(_, false) = ty {
                self.thread_reads.push((a as *const Expr as usize, n.clone()));
            }
            let ty = if let Type::Ref(x, _) = ty { *x } else { ty };
            // What `on_thread` was given has been looked at where it was written.
            if !is_on_thread(&self.fn_name) {
                self.thread_values.push(ThreadValue { span: a.span, what: format!("`{}`", n), ty, within: String::new() });
            }
            // Two threads must not both write through one `&mut`.
            if let Some(v) = self.lookup_mut(&n) {
                if matches!(v.ty, Type::Ref(_, true)) {
                    v.moved = v.moved.or(Some(a.span));
                }
            }
        }
    }

    /// The argument of `on_thread`, which has been checked as that of any function.
    pub(super) fn on_thread(&mut self, a: &Expr) {
        if self.borrows_local(a) {
            self.err(a.span, "`on_thread` cannot wait for what this borrows; use `let t = spawn(...)` with `t.await` in the same block".to_string());
        }
        if matches!(a.kind, ExprKind::Closure(_)) {
            self.thread_closure(a);
        } else if let Some(ty) = self.declared_type(a) {
            self.thread_values.push(ThreadValue { span: a.span, what: "this".to_string(), ty, within: String::new() });
        }
    }
}
