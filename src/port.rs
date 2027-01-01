//! C for the values that go through a `std::task::Port`. `runtime/port.c` moves them as bytes, so all that
//! needs their type is here: what a thread may not share, what is given back, and the `Maybe` around one.

use super::*;
use crate::check::port::{for_c, PORT_END};

/// What C includes, and is part of every program with a port, so that the two agree.
pub const HEADER: &str = include_str!("../runtime/include/saanru_port.h");
pub const RUNTIME: &str = include_str!("../runtime/port.c");
/// What says that a program has them.
pub const PORTS: &str = "#define SAANRU_PORTS 1\n";

/// Whether the program can have a port.
pub fn has_ports(program: &Program) -> bool {
    program.items.iter().any(|i| matches!(i, Item::Struct(s) if s.name == PORT_END))
}

impl<'a> CGen<'a> {
    /// One of the builtins of `check/port.rs`.
    pub(super) fn port_op(&mut self, e: &'a Expr, name: &str, args: &'a [Expr]) -> Result<String, String> {
        if name == "port_new" {
            let of = self.port_value(&args[1])?;
            let room = self.expr(&args[0], Some(&Type::I64))?;
            let kind = match of {
                Type::I64 => 'i',
                Type::F64 => 'f',
                Type::String => 't',
                _ => '0',
            };
            let kind = if kind == '0' { "0".to_string() } else { format!("'{kind}'") };
            let drop = match self.drop_fn(&of)? {
                Some(drop) => self.port_drop(&of, &drop),
                None => "NULL".to_string(),
            };
            return Ok(format!("saanru_port_new({room}, sizeof({}), {kind}, {drop})", self.reg.ctype(&of)));
        }
        let end = match &args[0].kind {
            ExprKind::Borrow(place, _) => self.lvalue(place)?,
            _ => self.expr(&args[0], None)?,
        };
        if name == "port_take" {
            let waits = self.expr(&args[2], Some(&Type::Bool))?;
            let maybe = self.type_of(e);
            return Ok(format!("{}(({end}).p, {waits})", self.port_take_fn(&args[1], &maybe)?));
        }
        let mut of = self.type_of(&args[1]);
        if of == Type::IntLit {
            of = Type::I64;
        }
        let put = self.port_put_fn(&of)?;
        let value = self.owned_expr(&args[1], &of)?;
        let waits = self.expr(&args[2], Some(&Type::Bool))?;
        Ok(format!("{put}(({end}).p, {value}, {waits})"))
    }

    /// `T`, for an expression of the type `Maybe<T>`.
    fn port_value(&self, e: &Expr) -> Result<Type, String> {
        let t = self.type_of(e);
        let yes = match &t {
            Type::Named(n) => self.enums.get(n).and_then(|vs| vs.iter().find(|(v, _)| v == "Yes")).and_then(|(_, p)| p.first().cloned()),
            _ => None,
        };
        yes.ok_or_else(|| format!("internal: a port of `{t}`"))
    }

    fn port_drop(&mut self, of: &Type, drop: &str) -> String {
        let name = format!("saanru_port_drop_{}", mangle(&of.to_string()));
        if self.emitted_drop.insert(name.clone()) {
            let ct = self.reg.ctype(of);
            let _ = writeln!(self.protos, "static void {name}(void* v);");
            let _ = writeln!(self.closures, "static void {name}(void* v) {{ {drop}(({ct}*)v); }}");
        }
        name
    }

    /// Moves a value into the queue, or gives it back if it does not fit.
    fn port_put_fn(&mut self, of: &Type) -> Result<String, String> {
        let name = format!("saanru_port_put_{}", mangle(&of.to_string()));
        if !self.emitted_buffer_helpers.insert(name.clone()) {
            return Ok(name);
        }
        let (own, entry) = self.parameter(of, "x")?;
        let alone = self.own_fn(of)?.map_or(String::new(), |own| format!("    {own}(&x);\n"));
        let drop = self.drop_of(of, "x")?.map_or(String::new(), |drop| format!("    if (!done) {{ {drop} }}\n"));
        let code = format!("static bool {name}(void* end, {own}, bool waits) {{\n{entry}{alone}    bool done = saanru_port_put(end, &x, waits);\n{drop}    return done;\n}}\n");
        self.closures.push_str(&code);
        Ok(name)
    }

    fn port_take_fn(&mut self, none: &Expr, maybe: &Type) -> Result<String, String> {
        let of = self.port_value(none)?;
        let name = format!("saanru_port_take_{}", mangle(&of.to_string()));
        if !self.emitted_buffer_helpers.insert(name.clone()) {
            return Ok(name);
        }
        let Type::Named(n) = maybe else { return Err(format!("internal: a port gives `{maybe}`")) };
        let (ct, mt, tag) = (self.reg.ctype(&of), self.reg.ctype(maybe), format!("saanru_tag_{}_", mangle(n)));
        let value = if self.is_boxed(n, "Yes", 0) { format!("{}(x)", self.box_fn("new", &of)?) } else { "x".to_string() };
        let code = format!(
            "static {mt} {name}(void* end, bool waits) {{\n    {ct} x;\n    if (!saanru_port_get(end, &x, waits)) return ({mt}){{ .tag = {tag}No }};\n    return ({mt}){{ .tag = {tag}Yes, .u.Yes = {{ .f0 = {value} }} }};\n}}\n"
        );
        self.closures.push_str(&code);
        Ok(name)
    }

    /// A port as C gets it, if that is what the parameter wants.
    pub(super) fn port_arg(&mut self, pt: &Type, a: &'a Expr) -> Result<Option<String>, String> {
        let (true, Type::Ref(of, _)) = (for_c(pt), pt) else { return Ok(None) };
        let value = match &a.kind {
            ExprKind::Borrow(value, false) => self.borrowed_expr(value, Some(of))?,
            _ => self.expr(a, Some(pt))?,
        };
        Ok(Some(format!("saanru_port_of(({value}).v_end.p)")))
    }
}
