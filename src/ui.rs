//! `ui { }`: rewrites the elements of a window to calls of `std::ui::Frame`.
//!
//! This runs right after loading, before anything looks at types, so the checker, the prover
//! and both backends only see ordinary functions. One that gives a `Ui<M>` takes a
//! `&mut Frame<M>` and a slot instead, in types as well:
//!
//!     fn row(t: &Task) -> Ui<Msg> { ui { text(t.title) } }
//!
//!     fn row(__ui: &mut Frame<Msg>, __slot: i64, t: &Task) {
//!         let __b = __ui.enter(__slot, 7, 1, 0);
//!         let __n = __ui.nodes_of(__b);
//!         if __ui.is_new() { __ui.node(__n, -1, std::ui::TEXT); }
//!         __ui.set_text(__n, t.title);
//!     }
//!
//! The same code makes the nodes and brings them up to date, and says which message an event
//! is. Names that start with `__` cannot clash: programs have none. docs/UI_DESIGN.md says why
//! it is like this.

use std::collections::{HashMap, HashSet};

use crate::ast::*;

const UI: &str = "std::ui::Ui";
const FRAME: &str = "std::ui::Frame";
const MAYBE: &str = "std::result::Maybe";

struct Element {
    name: &'static str,
    /// The constant in `std::ui`.
    kind: &'static str,
    /// The property of an argument without a name.
    first: Option<&'static str>,
    properties: &'static [&'static str],
    /// The property, and the constant of the event.
    events: &'static [(&'static str, &'static str)],
    has_children: bool,
}

const ELEMENTS: &[Element] = &[
    Element { name: "column", kind: "COLUMN", first: None, properties: &["gap", "padding"], events: &[], has_children: true },
    Element { name: "row", kind: "ROW", first: None, properties: &["gap", "padding"], events: &[], has_children: true },
    Element { name: "grid", kind: "GRID", first: None, properties: &["columns", "gap", "padding"], events: &[], has_children: true },
    Element { name: "stack", kind: "STACK", first: None, properties: &["padding"], events: &[], has_children: true },
    Element { name: "scroll", kind: "SCROLL", first: None, properties: &["gap", "padding"], events: &[], has_children: true },
    Element { name: "text", kind: "TEXT", first: Some("text"), properties: &["text"], events: &[], has_children: false },
    Element { name: "button", kind: "BUTTON", first: None, properties: &["disabled"], events: &[("on_click", "CLICK")], has_children: true },
    Element { name: "input", kind: "INPUT", first: None, properties: &["value", "placeholder", "disabled"], events: &[("on_input", "INPUT_TEXT"), ("on_submit", "SUBMIT")], has_children: false },
    Element { name: "checkbox", kind: "CHECKBOX", first: None, properties: &["checked", "disabled"], events: &[("on_change", "CHANGE")], has_children: false },
];
const NESTED: &str = "a `ui { }` cannot stand in another one; its elements can, without the `ui { }` around them";
/// Properties of every element.
const COMMON: &[&str] = &["label", "hidden"];
/// The event of every element. It takes a function that gives a `Maybe` of a message.
const KEY: &str = "on_key";

/// Whether `ui { }` has an element of this name. The loader asks for a name that the program
/// itself does not have, and writes `std::ui::` before it.
pub fn is_element(name: &str) -> bool {
    ELEMENTS.iter().any(|e| e.name == name)
}

fn element(name: &str) -> Option<&'static Element> {
    let name = name.strip_prefix("std::ui::")?;
    ELEMENTS.iter().find(|e| e.name == name)
}

/// A handler is called where it stands.
fn lends(e: &mut Expr) {
    if let ExprKind::Closure(c) = &mut e.kind {
        c.lends = true;
    }
}

/// The `M` of a `Ui<M>`.
fn message_of(t: &Type) -> Option<&Type> {
    match t {
        Type::App(n, args) if n == UI => args.first(),
        _ => None,
    }
}

fn frame(m: &Type) -> Type {
    Type::Ref(Box::new(Type::App(FRAME.to_string(), vec![m.clone()])), true)
}

/// What a variable is, as far as it matters here.
#[derive(Clone, PartialEq)]
enum Known {
    /// A parameter of the type `Ui<M>`.
    Ui,
    /// A function that gives one.
    Component,
    /// Any other function.
    Function,
    Other,
}

type Scope = HashMap<String, Known>;

/// The code around an expression.
#[derive(Clone)]
struct Place {
    scope: Scope,
    /// The message type, in a function or closure that gives a `Ui`.
    message: Option<Type>,
}

struct Lower {
    /// All functions by name, and all types.
    functions: HashSet<String>,
    types: HashSet<String>,
    /// Those that give a `Ui`.
    fns: HashMap<String, FnDecl>,
    /// Methods that give a `Ui`, by name.
    methods: HashMap<String, FnDecl>,
    /// Variants of enums, and how many values they hold.
    variants: HashMap<String, usize>,
    errors: Vec<(Span, String)>,
    sites: i64,
    loops: usize,
}

/// What one `{ }` of elements has: how many nodes and slots, and the statements that make
/// what never changes.
#[derive(Default)]
struct Site {
    nodes: i64,
    slots: i64,
    make: Vec<Stmt>,
}

/// Rewrites every `ui { }` and every function that has to do with a `Ui`, and returns what is
/// wrong with them.
pub fn lower(program: &mut Program) -> Vec<(Span, String)> {
    let is_loaded = program.items.iter().any(|i| matches!(i, Item::Struct(s) if s.name == FRAME));
    if !is_loaded && !program.ui {
        return Vec::new();
    }
    let functions = program.items.iter().filter_map(|i| if let Item::Fn(f) = i { Some(f.name.clone()) } else { None }).collect();
    let types = program.items.iter().filter_map(|i| match i {
        Item::Struct(StructDecl { name, .. }) | Item::Enum(EnumDecl { name, .. }) => Some(name.clone()),
        _ => None,
    });
    let mut l = Lower { functions, types: types.collect(), fns: HashMap::new(), methods: HashMap::new(), variants: HashMap::new(), errors: Vec::new(), sites: 0, loops: 0 };
    for item in &program.items {
        match item {
            Item::Fn(f) if message_of(&f.ret).is_some() => {
                l.fns.insert(f.name.clone(), signature(f));
            }
            Item::Impl { ty, methods, .. } => {
                for f in methods.iter().filter(|f| message_of(&f.ret).is_some()) {
                    if f.params.first().is_some_and(|(n, _)| n == "self") {
                        l.methods.insert(f.name.clone(), signature(f));
                    } else {
                        let of = ty.to_string();
                        l.fns.insert(format!("{}::{}", of.split('<').next().unwrap_or(&of), f.name), signature(f));
                    }
                }
            }
            Item::Enum(e) => l.variants.extend(e.variants.iter().map(|(v, held)| (format!("{}::{}", e.name, v), held.len()))),
            _ => {}
        }
    }
    for item in &mut program.items {
        match item {
            Item::Fn(f) => l.function(f),
            Item::Impl { methods, .. } => methods.iter_mut().for_each(|f| l.function(f)),
            Item::Trait(t) => {
                for m in &mut t.methods {
                    l.signature_types(&mut m.params, &mut m.ret, m.span);
                }
            }
            Item::Struct(s) if s.name != UI => s.fields.iter_mut().for_each(|(_, t)| l.kept(t, s.span)),
            Item::Enum(e) => e.variants.iter_mut().flat_map(|(_, held)| held).for_each(|t| l.kept(t, e.span)),
            Item::Const(c) => {
                let place = Place { scope: Scope::new(), message: None };
                l.expr(&mut c.value, &place);
            }
            _ => {}
        }
    }
    l.errors
}

/// `f` without its body.
fn signature(f: &FnDecl) -> FnDecl {
    FnDecl { body: Block { stmts: Vec::new(), span: f.span }, requires: Vec::new(), ensures: Vec::new(), decreases: Vec::new(), ..f.clone() }
}

/// A message of the checker in the words of the program: with the elements it has, not the
/// calls that they became.
pub fn plain(msg: &str) -> String {
    let mut out = msg.to_string();
    // "argument 2 of `std::ui::Frame<Msg>::set_text`" is about a property.
    while let Some(at) = out.find("::set_") {
        let Some(from) = out[..at].rfind('`').filter(|from| out[*from..at].contains(FRAME)) else { break };
        let from = out[..from].rfind("argument ").filter(|a| out[*a..from].len() < 16).unwrap_or(from);
        let Some(end) = out[at..].find('`').map(|n| at + n) else { break };
        let property = out[at + "::set_".len()..end].to_string();
        out.replace_range(from..=end, &format!("`{}`", property));
    }
    for (method, words) in [("answers", "the message of an event"), ("replies", "what `on_key` gives"), ("row", "the `key` of a row")] {
        while let Some(at) = out.find(&format!("::{}`", method)) {
            let Some(from) = out[..at].rfind('`').filter(|from| out[*from..at].contains(FRAME)) else { break };
            let from = out[..from].rfind("argument ").filter(|a| out[*a..from].len() < 16).unwrap_or(from);
            out.replace_range(from..at + method.len() + 3, words);
        }
    }
    // `fn(&mut std::ui::Frame<Msg>, i64, &Model) -> ()` is `fn(&Model) -> Ui<Msg>`.
    let open = format!("fn(&mut {}<", FRAME);
    while let Some(from) = out.find(&open) {
        let inner = from + open.len();
        let Some(end) = closing(&out[inner..], '<', '>').map(|n| inner + n) else { break };
        let message = out[inner..end].to_string();
        let Some(rest) = out[end..].strip_prefix(">, i64") else { break };
        let start = out.len() - rest.len();
        let Some(close) = closing(rest, '(', ')').map(|n| start + n) else { break };
        let params = out[start..close].trim_start_matches(", ").to_string();
        let after = if out[close + 1..].starts_with(" -> ()") { close + 1 + " -> ()".len() } else { close + 1 };
        let text = if params.is_empty() && after == close + 1 { format!("Ui<{}>", message) } else { format!("fn({}) -> Ui<{}>", params, message) };
        out.replace_range(from..after, &text);
    }
    out
}

/// Where the bracket is closed that was open before `text`.
fn closing(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    let mut before = ' ';
    for (i, c) in text.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close && !(close == '>' && before == '-') {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
        before = c;
    }
    None
}

// --- pieces of code ---------------------------------------------------------

fn at(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

fn var(name: &str, span: Span) -> Expr {
    at(ExprKind::Var(name.to_string()), span)
}

fn int(n: i64, span: Span) -> Expr {
    at(ExprKind::Int(n), span)
}

fn plus(name: &str, n: i64, span: Span) -> Expr {
    if n == 0 {
        return var(name, span);
    }
    at(ExprKind::Binary(BinOp::Add, Box::new(var(name, span)), Box::new(int(n, span))), span)
}

/// `__ui.method(args)`
fn ask(method: &str, args: Vec<Expr>, span: Span) -> Expr {
    at(ExprKind::MethodCall(Box::new(var("__ui", span)), method.to_string(), args), span)
}

fn run(e: Expr) -> Stmt {
    Stmt { span: e.span, kind: StmtKind::Expr(e) }
}

fn bind(name: &str, mutable: bool, init: Expr) -> Stmt {
    let span = init.span;
    Stmt { kind: StmtKind::Let { name: name.to_string(), ty: None, mutable, init }, span }
}

fn block(stmts: Vec<Stmt>, span: Span) -> Block {
    Block { stmts, span }
}

fn nothing(span: Span) -> Expr {
    at(ExprKind::Bool(false), span)
}

/// Whether it is the same each time.
fn is_constant(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) => true,
        ExprKind::Unary(UnOp::Neg, x) => is_constant(x),
        _ => false,
    }
}

/// Whether it is a variable or something in one, which can be written twice.
fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Var(_) => true,
        ExprKind::Field(x, _) => is_place(x),
        ExprKind::Index(x, i) => is_place(x) && (is_constant(i) || is_place(i)),
        _ => false,
    }
}

/// `gap = 8` in the arguments of a call, or a value without a name.
fn named(e: Expr) -> (Option<String>, Expr) {
    match e.kind {
        ExprKind::StructLit(n, _, mut fields) if n == NAMED && fields.len() == 1 => {
            let (name, value) = fields.remove(0);
            (Some(name), value)
        }
        kind => (None, Expr { kind, span: e.span }),
    }
}

/// Whether somebody can see or hear what is in these elements.
fn has_text(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::If { then_block, else_block, .. } => has_text(then_block) || else_block.as_ref().is_some_and(has_text),
        StmtKind::Match { arms, .. } => arms.iter().any(|a| has_text(&a.body)),
        StmtKind::Expr(Expr { kind: ExprKind::Ui(ui), .. }) => matches!(&**ui, Ui::Rows(r) if has_text(&r.body)),
        StmtKind::Expr(Expr { kind: ExprKind::Call(name, args), .. }) => match element(name) {
            Some(e) if e.has_children => args.iter().any(|a| matches!(&a.kind, ExprKind::Ui(ui) if matches!(&**ui, Ui::Nodes(b) if has_text(b)))),
            // A component says what it has.
            Some(e) => e.name == "text",
            None => true,
        },
        StmtKind::Expr(_) => true,
        _ => false,
    })
}

impl Lower {
    fn is_type(&self, name: &str) -> bool {
        self.types.contains(name)
    }

    fn error(&mut self, span: Span, msg: String) {
        self.errors.push((span, msg));
    }

    // --- types --------------------------------------------------------------

    /// The types of the parameters and of the result of a function. Returns the message type
    /// of what gives a `Ui`.
    fn signature_types(&mut self, params: &mut Vec<(String, Type)>, ret: &mut Type, span: Span) -> Option<Type> {
        params.iter_mut().for_each(|(_, t)| self.parameter(t, span));
        let Some(message) = message_of(ret).cloned() else {
            self.kept(ret, span);
            return None;
        };
        *ret = Type::Unit;
        let own = params.first().is_some_and(|(n, _)| n == "self") as usize;
        params.splice(own..own, [("__ui".to_string(), frame(&message)), ("__slot".to_string(), Type::I64)]);
        Some(message)
    }

    fn parameter(&mut self, t: &mut Type, span: Span) {
        match t {
            Type::App(n, args) if n == UI && args.len() == 1 => *t = Type::Fn(vec![frame(&args[0]), Type::I64], Box::new(Type::Unit)),
            _ => self.kept(t, span),
        }
    }

    /// A type of something that stays, which a `Ui` does not.
    fn kept(&mut self, t: &mut Type, span: Span) {
        match t {
            Type::Fn(params, ret) => {
                params.iter_mut().for_each(|p| self.parameter(p, span));
                match message_of(ret).cloned() {
                    Some(message) => {
                        params.splice(0..0, [frame(&message), Type::I64]);
                        **ret = Type::Unit;
                    }
                    None => self.kept(ret, span),
                }
            }
            Type::App(n, _) if n == UI => {
                self.error(span, "a `Ui` cannot be kept; it is only the result or a parameter of a function".to_string());
                *t = Type::Unit;
            }
            Type::App(_, args) | Type::Tuple(args) => args.iter_mut().for_each(|a| self.kept(a, span)),
            Type::Array(x, _) | Type::Ref(x, _) => self.kept(x, span),
            _ => {}
        }
    }

    // --- functions ----------------------------------------------------------

    fn function(&mut self, f: &mut FnDecl) {
        match &f.ret {
            Type::App(n, _) if n == "Ui" && !self.is_type("Ui") => return self.error(f.span, "unknown type `Ui`; add `use std::ui::Ui;`".to_string()),
            Type::App(_, held) if f.is_async && held.first().is_some_and(|t| message_of(t).is_some()) => {
                return self.error(f.span, format!("`{}` gives a `Ui`, so it cannot be `async`; load what it shows in a task, and keep that in the model", f.name));
            }
            _ => {}
        }
        let gives = message_of(&f.ret).is_some();
        if gives {
            if f.is_extern || f.foreign.is_some() {
                self.error(f.span, format!("`{}` gives a `Ui`, so it cannot be `extern`", f.name));
            }
            if !f.ensures.is_empty() {
                self.error(f.span, format!("`{}` gives a `Ui`, which `ensures` cannot say anything about", f.name));
                f.ensures.clear();
            }
            self.returns(&f.body, &format!("`{}`", f.name), f.span);
        }
        let scope = parameters(&f.params);
        let message = self.signature_types(&mut f.params, &mut f.ret, f.span);
        let mut place = Place { scope, message };
        self.body(&mut f.body, &mut place);
    }

    fn returns(&mut self, body: &Block, what: &str, span: Span) {
        if !crate::check::always_returns(body) {
            self.error(span, format!("{} has to end with a `ui {{ }}`, or another `Ui`, on every path", what));
        }
    }

    fn closure(&mut self, c: &mut ClosureExpr, place: &Place) {
        if message_of(&c.ret).is_some() {
            self.returns(&c.body, "this closure", c.span);
        }
        let mut scope = place.scope.clone();
        scope.extend(parameters(&c.params));
        let message = self.signature_types(&mut c.params, &mut c.ret, c.span);
        self.body(&mut c.body, &mut Place { scope, message });
    }

    /// Statements of Krait. `return` gives the `Ui` of the function, if it has one.
    fn body(&mut self, b: &mut Block, place: &mut Place) {
        let outer = place.scope.clone();
        for s in &mut b.stmts {
            self.stmt(s, place);
        }
        place.scope = outer;
    }

    fn stmt(&mut self, s: &mut Stmt, place: &mut Place) {
        match &mut s.kind {
            StmtKind::Return(Some(e)) if place.message.is_some() => {
                // `return if a { x } else { y };` returns from each branch.
                if let ExprKind::Value(b) = &mut e.kind {
                    let mut b = std::mem::replace(&mut **b, block(Vec::new(), s.span));
                    crate::sugar::gives_return(&mut b);
                    self.body(&mut b, place);
                    s.kind = StmtKind::Block(b);
                    return;
                }
                let e = std::mem::replace(e, nothing(s.span));
                let mut stmts = Vec::new();
                self.render(e, var("__slot", s.span), place, &mut stmts);
                stmts.push(Stmt { kind: StmtKind::Return(None), span: s.span });
                s.kind = StmtKind::Block(block(stmts, s.span));
            }
            StmtKind::Let { name, ty, init, .. } => {
                self.expr(init, place);
                if let Some(t) = ty {
                    self.kept(t, s.span);
                }
                place.scope.insert(name.clone(), ty.as_ref().map_or(Known::Other, known));
            }
            StmtKind::Assign { target, value } => {
                self.expr(target, place);
                self.expr(value, place);
            }
            StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Return(Some(e)) => self.expr(e, place),
            StmtKind::If { cond, then_block, else_block } => {
                self.expr(cond, place);
                self.body(then_block, place);
                if let Some(b) = else_block {
                    self.body(b, place);
                }
            }
            StmtKind::While { cond, body, .. } => {
                self.expr(cond, place);
                self.body(body, place);
            }
            StmtKind::Block(b) => self.body(b, place),
            StmtKind::Match { scrutinee, arms } => {
                self.expr(scrutinee, place);
                for a in arms {
                    let outer = place.scope.clone();
                    place.scope.extend(a.pattern.binding_names().into_iter().map(|n| (n, Known::Other)));
                    self.body(&mut a.body, place);
                    place.scope = outer;
                }
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }

    /// An expression that is no element. What gives a `Ui` has no place here.
    fn expr(&mut self, e: &mut Expr, place: &Place) {
        let misplaced = match &mut e.kind {
            ExprKind::Ui(_) if place.message.is_none() => Some("`ui { }` can only be the result of a function or closure that returns a `Ui<M>`; write that type behind `->`".to_string()),
            ExprKind::Ui(_) => Some("`ui { }` can only be the result of the function, or an argument of a component".to_string()),
            ExprKind::Var(n) if place.scope.get(n) == Some(&Known::Ui) => Some(format!("`{}` is a `Ui`, which can only stand between elements, or be handed on to a component", n)),
            ExprKind::Call(n, _) | ExprKind::GenericCall(n, ..) if self.gives_ui(n, place) => {
                Some(format!("`{}` gives a `Ui`, which can only stand between elements, or be the result of a function", n))
            }
            ExprKind::Closure(c) => {
                self.closure(c, place);
                None
            }
            ExprKind::Value(b) => {
                self.body(b, &mut place.clone());
                None
            }
            ExprKind::Cast(_, t) => {
                self.kept(t, e.span);
                None
            }
            _ => None,
        };
        if let Some(msg) = misplaced {
            self.error(e.span, msg);
            *e = nothing(e.span);
            return;
        }
        for x in e.children_mut() {
            self.expr(x, place);
        }
    }

    fn gives_ui(&self, name: &str, place: &Place) -> bool {
        match place.scope.get(name) {
            Some(k) => *k == Known::Component,
            None => self.fns.contains_key(name),
        }
    }

    // --- what gives a `Ui` --------------------------------------------------

    /// The statements that put what `e` gives into `slot`.
    fn render(&mut self, mut e: Expr, slot: Expr, place: &Place, out: &mut Vec<Stmt>) {
        let span = e.span;
        let lead = |slot: Expr| [var("__ui", span), slot];
        match &mut e.kind {
            ExprKind::Ui(ui) => {
                if let Ui::Nodes(b) = std::mem::replace(&mut **ui, Ui::Nodes(block(Vec::new(), span))) {
                    out.push(self.nodes(b, slot, place));
                }
            }
            ExprKind::Var(n) if place.scope.get(n) == Some(&Known::Ui) => {
                out.push(run(at(ExprKind::Call(n.clone(), lead(slot).into()), span)));
            }
            ExprKind::Call(n, args) if place.scope.get(n) == Some(&Known::Component) => {
                args.iter_mut().for_each(|a| self.expr(a, place));
                args.splice(0..0, lead(slot));
                out.push(run(e));
            }
            ExprKind::Call(n, args) | ExprKind::GenericCall(n, _, args) if self.gives_ui(n, place) => {
                let decl = self.fns[n.as_str()].clone();
                let given = self.arguments(&decl, std::mem::take(args), span, place);
                *args = lead(slot).into_iter().chain(given).collect();
                out.push(run(e));
            }
            ExprKind::MethodCall(base, m, args) | ExprKind::GenericMethod(base, m, _, args) if self.methods.contains_key(m.as_str()) => {
                self.expr(base, place);
                let decl = self.methods[m.as_str()].clone();
                let given = self.arguments(&decl, std::mem::take(args), span, place);
                *args = lead(slot).into_iter().chain(given).collect();
                out.push(run(e));
            }
            // A function in a field: the checker knows what it gives.
            ExprKind::CallValue(callee, args) => {
                self.expr(callee, place);
                args.iter_mut().for_each(|a| self.expr(a, place));
                args.splice(0..0, lead(slot));
                out.push(run(e));
            }
            ExprKind::Call(n, _) | ExprKind::Var(n) if is_element(n) && !place.scope.contains_key(n.as_str()) => {
                self.error(span, format!("`{}` is an element, which stands in a `ui {{ }}`; write `ui {{ {}(...) }}`", n, n));
            }
            ExprKind::Call(n, _) | ExprKind::GenericCall(n, ..) => {
                let close: Vec<&str> = ELEMENTS.iter().map(|e| e.name).collect();
                let shown: Vec<String> = close.iter().map(|c| format!("`{}`", c)).collect();
                let msg = format!("`{}` is no element, and no function that returns a `Ui`; there are {}", n, shown.join(", "));
                self.error(span, msg);
            }
            ExprKind::Var(n) => self.error(span, format!("`{}` is no `Ui`; an element that shows it is `text({})`", n, n)),
            ExprKind::Str(_) => self.error(span, "a text is no element; write `text(\"...\")`".to_string()),
            _ => self.error(span, "this is no `Ui`; an element, a component or `ui { }` has to stand here".to_string()),
        }
    }

    /// The arguments of a component in the order of its parameters.
    fn arguments(&mut self, f: &FnDecl, args: Vec<Expr>, span: Span, place: &Place) -> Vec<Expr> {
        let name = f.name.rsplit("::").next().unwrap_or(&f.name);
        let params: Vec<&(String, Type)> = f.params.iter().filter(|(n, _)| n != "self").collect();
        let mut found: Vec<Option<Expr>> = params.iter().map(|_| None).collect();
        let mut next = 0;
        for a in args {
            let here = a.span;
            let (label, value) = named(a);
            // The block behind the call is for the last parameter that is a `Ui`.
            let is_block = label.is_none() && matches!(&value.kind, ExprKind::Ui(ui) if matches!(&**ui, Ui::Nodes(b) if b.span == value.span));
            let to = match &label {
                Some(l) => params.iter().position(|(n, _)| n == l),
                None if is_block => params.iter().rposition(|(_, t)| message_of(t).is_some()),
                None => {
                    next += 1;
                    Some(next - 1).filter(|i| *i < params.len())
                }
            };
            match (to, label) {
                (Some(i), _) if found[i].is_none() => found[i] = Some(value),
                (Some(i), _) => self.error(here, format!("duplicate argument `{}` of `{}`", params[i].0, name)),
                (None, Some(l)) => self.error(here, format!("`{}` has no parameter `{}`; it has {}", name, l, listed(params.iter().map(|(n, _)| n.as_str())))),
                (None, None) if is_block => self.error(here, format!("`{}` takes no block; it has no parameter of the type `Ui`", name)),
                (None, None) => self.error(here, format!("`{}` takes {} argument(s)", name, params.len())),
            }
        }
        let mut out = Vec::new();
        for ((param, ty), value) in params.into_iter().zip(found) {
            out.push(match (value, message_of(ty)) {
                (Some(v), Some(_)) => self.lent(v, place),
                (Some(mut v), None) => {
                    self.expr(&mut v, place);
                    v
                }
                (None, _) => match left_out(ty, f, place) {
                    Some(no) => at(no, span),
                    None => {
                        self.error(span, format!("`{}` needs its argument `{}`", name, param));
                        nothing(span)
                    }
                },
            });
        }
        out
    }

    /// A `Ui` as an argument: a closure that puts it where the component says.
    fn lent(&mut self, e: Expr, place: &Place) -> Expr {
        let span = e.span;
        if matches!(&e.kind, ExprKind::Var(n) if place.scope.get(n) == Some(&Known::Ui)) {
            return e;
        }
        let Some(message) = place.message.clone() else { return nothing(span) };
        let mut stmts = Vec::new();
        self.render(e, var("__slot", span), place, &mut stmts);
        let params = vec![("__ui".to_string(), frame(&message)), ("__slot".to_string(), Type::I64)];
        at(ExprKind::Closure(ClosureExpr { params, ret: Type::Unit, body: block(stmts, span), span, lends: true }), span)
    }

    // --- elements -----------------------------------------------------------

    /// `{ ... }` of elements in `slot`.
    fn nodes(&mut self, b: Block, slot: Expr, place: &Place) -> Stmt {
        let span = b.span;
        self.sites += 1;
        let number = self.sites;
        let mut site = Site::default();
        let mut each = Vec::new();
        self.children(b.stmts, -1, &mut site, &mut each, place);
        let mut stmts = vec![
            bind("__b", false, ask("enter", vec![slot, int(number, span), int(site.nodes, span), int(site.slots, span)], span)),
            bind("__n", false, ask("nodes_of", vec![var("__b", span)], span)),
            bind("__s", false, ask("slots_of", vec![var("__b", span)], span)),
        ];
        if !site.make.is_empty() {
            stmts.push(Stmt { kind: StmtKind::If { cond: ask("is_new", Vec::new(), span), then_block: block(site.make, span), else_block: None }, span });
        }
        stmts.extend(each);
        Stmt { kind: StmtKind::Block(block(stmts, span)), span }
    }

    fn children(&mut self, stmts: Vec<Stmt>, parent: i64, site: &mut Site, each: &mut Vec<Stmt>, place: &Place) {
        let mut place = place.clone();
        // Its variables are not those of the elements around it.
        let has_let = stmts.iter().any(|s| matches!(s.kind, StmtKind::Let { .. }));
        let span = stmts.first().map_or_else(Span::default, |s| s.span);
        let mut own = Vec::new();
        let out = if has_let { &mut own } else { &mut *each };
        for mut s in stmts {
            match s.kind {
                StmtKind::Let { .. } => {
                    self.stmt(&mut s, &mut place);
                    out.push(s);
                }
                StmtKind::Expr(e) => self.node(e, parent, site, out, &place),
                _ => {
                    let slot = self.hole("hole", parent, site, s.span);
                    out.push(self.choice(s, slot, &place));
                }
            }
        }
        if has_let {
            each.push(Stmt { kind: StmtKind::Block(block(own, span)), span });
        }
    }

    /// A place among the elements where something can change. Returns its slot.
    fn hole(&mut self, kind: &str, parent: i64, site: &mut Site, span: Span) -> Expr {
        let slot = plus("__s", site.slots, span);
        let args = vec![plus("__n", site.nodes, span), above(parent, span), slot.clone()];
        site.make.push(run(ask(kind, args, span)));
        site.nodes += 1;
        site.slots += 1;
        slot
    }

    /// An `if` or `match` whose branches go to `slot`.
    fn choice(&mut self, mut s: Stmt, slot: Expr, place: &Place) -> Stmt {
        let span = s.span;
        match &mut s.kind {
            StmtKind::If { cond, then_block, else_block } => {
                self.expr(cond, place);
                self.branch(then_block, &slot, place);
                self.branch(else_block.get_or_insert_with(|| block(Vec::new(), span)), &slot, place);
            }
            StmtKind::Match { scrutinee, arms } => {
                self.expr(scrutinee, place);
                for a in arms {
                    let mut place = place.clone();
                    place.scope.extend(a.pattern.binding_names().into_iter().map(|n| (n, Known::Other)));
                    self.branch(&mut a.body, &slot, &place);
                }
            }
            _ => self.error(span, "this cannot stand between elements".to_string()),
        }
        s
    }

    fn branch(&mut self, b: &mut Block, slot: &Expr, place: &Place) {
        let span = b.span;
        let mut stmts = std::mem::take(&mut b.stmts);
        let stmt = match stmts.as_slice() {
            [] => run(ask("clear", vec![slot.clone()], span)),
            // `else if`
            [Stmt { kind: StmtKind::If { .. } | StmtKind::Match { .. }, .. }] => self.choice(stmts.remove(0), slot.clone(), place),
            _ => self.nodes(block(stmts, span), slot.clone(), place),
        };
        b.stmts = vec![stmt];
    }

    fn node(&mut self, e: Expr, parent: i64, site: &mut Site, out: &mut Vec<Stmt>, place: &Place) {
        let span = e.span;
        match e.kind {
            ExprKind::Ui(ui) => match *ui {
                Ui::Rows(r) => {
                    let slot = self.hole("list", parent, site, span);
                    let stmt = self.rows(r, slot, span, place);
                    out.push(stmt);
                }
                // Only a `(` in front of it makes this more than a name and its block.
                Ui::Nodes(_) => self.error(span, NESTED.to_string()),
            },
            ExprKind::Call(name, _) if name == "ui" && !place.scope.contains_key("ui") => self.error(span, NESTED.to_string()),
            ExprKind::Call(name, args) => match element(&name) {
                Some(kind) => self.element(kind, args, span, parent, site, out, place),
                None => {
                    let slot = self.hole("hole", parent, site, span);
                    self.render(at(ExprKind::Call(name, args), span), slot, place, out);
                }
            },
            kind => {
                let slot = self.hole("hole", parent, site, span);
                self.render(at(kind, span), slot, place, out);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn element(&mut self, el: &'static Element, args: Vec<Expr>, span: Span, parent: i64, site: &mut Site, out: &mut Vec<Stmt>, place: &Place) {
        let own = site.nodes;
        site.nodes += 1;
        site.make.push(run(ask("node", vec![plus("__n", own, span), above(parent, span), var(&format!("std::ui::{}", el.kind), span)], span)));
        let mut inside = None;
        let mut is_named = false;
        let mut seen = HashSet::new();
        for a in args {
            let here = a.span;
            let (label, mut value) = named(a);
            if let (None, ExprKind::Ui(ui)) = (&label, &mut value.kind) {
                if let Ui::Nodes(b) = std::mem::replace(&mut **ui, Ui::Nodes(block(Vec::new(), here))) {
                    inside = Some(b);
                }
                continue;
            }
            let Some(property) = label.or(el.first.filter(|f| !seen.contains(*f)).map(str::to_string)) else {
                self.error(here, format!("`{}` takes {} argument(s) without a name; its properties are written `name = value`", el.name, usize::from(el.first.is_some())));
                continue;
            };
            if property == KEY {
                let reply = self.reply(value, place);
                let asked = ask("asks_key", vec![plus("__n", own, here)], here);
                let then_block = block(vec![run(ask("replies", vec![reply], here))], here);
                out.push(Stmt { kind: StmtKind::If { cond: asked, then_block, else_block: None }, span: here });
            } else if let Some((_, event)) = el.events.iter().find(|(p, _)| *p == property) {
                let node = plus("__n", own, here);
                let message = self.message(value, event, place);
                let asked = ask("asks", vec![node, var(&format!("std::ui::{}", event), here)], here);
                let then_block = block(vec![run(ask("answers", vec![message], here))], here);
                out.push(Stmt { kind: StmtKind::If { cond: asked, then_block, else_block: None }, span: here });
            } else if el.properties.contains(&property.as_str()) || COMMON.contains(&property.as_str()) {
                is_named |= property == "label";
                let constant = is_constant(&value);
                self.expr(&mut value, place);
                let set = run(ask(&format!("set_{}", property), vec![plus("__n", own, here), value], here));
                if constant { site.make.push(set) } else { out.push(set) }
            } else {
                let has = el.properties.iter().chain(COMMON).copied().chain(el.events.iter().map(|(p, _)| *p)).chain([KEY]);
                let msg = match property.as_str() {
                    "class" | "style" => format!("`{}` is not supported yet; `{}` has {}", property, el.name, listed(has)),
                    _ => format!("`{}` has no property `{}`; it has {}", el.name, property, listed(has)),
                };
                self.error(here, msg);
            }
            seen.insert(property);
        }
        if let Some(first) = el.first.filter(|f| !seen.contains(*f)) {
            self.error(span, format!("`{}` needs its {}; write `{}(...)`", el.name, first, el.name));
        }
        let needs_name = match el.name {
            "input" | "checkbox" => !is_named,
            "button" => !is_named && !inside.as_ref().is_some_and(has_text),
            _ => false,
        };
        if needs_name {
            let or = if el.name == "button" { "a `text` in it or " } else { "" };
            self.error(span, format!("`{}` needs {}a `label`, which is what a screen reader says; write `label = \"...\"`", el.name, or));
        }
        match inside {
            Some(b) if el.has_children => self.children(b.stmts, own, site, out, place),
            Some(b) => self.error(b.span, format!("`{}` takes no block; nothing can be in it", el.name)),
            None => {}
        }
    }

    /// What `on_key` makes of the key that is pressed.
    fn reply(&mut self, mut e: Expr, place: &Place) -> Expr {
        let span = e.span;
        let is_function = match &e.kind {
            ExprKind::Var(n) => match place.scope.get(n) {
                Some(k) => *k == Known::Function,
                None => self.functions.contains(n),
            },
            _ => false,
        };
        lends(&mut e);
        self.expr(&mut e, place);
        let key = ask("pressed", Vec::new(), span);
        match e.kind {
            ExprKind::Var(n) if is_function => at(ExprKind::Call(n, vec![key]), span),
            ExprKind::Closure(_) => at(ExprKind::CallValue(Box::new(e), vec![key]), span),
            _ => {
                self.error(span, "`on_key` takes a function; write `on_key = |k: Key| -> Maybe<Msg> { ... }`, which gives `Maybe::No` for other keys".to_string());
                e
            }
        }
    }

    /// The message that an event of `kind` is, from what the program gives for it: that, or
    /// what a variant or a function makes of the value of the event.
    fn message(&mut self, mut e: Expr, kind: &str, place: &Place) -> Expr {
        let span = e.span;
        let value = match kind {
            "INPUT_TEXT" => Some("typed"),
            "CHANGE" => Some("checked_now"),
            _ => None,
        };
        let takes = match &e.kind {
            ExprKind::Var(n) => match place.scope.get(n) {
                Some(k) => *k == Known::Function,
                None => self.functions.contains(n) || self.variants.get(n).is_some_and(|held| *held > 0),
            },
            ExprKind::Closure(_) => true,
            _ => false,
        };
        lends(&mut e);
        self.expr(&mut e, place);
        let Some(value) = value.filter(|_| takes) else { return e };
        let value = ask(value, Vec::new(), span);
        match e.kind {
            ExprKind::Var(n) => at(ExprKind::Call(n, vec![value]), span),
            _ => at(ExprKind::CallValue(Box::new(e), vec![value]), span),
        }
    }

    /// `for t in m.tasks key t.id { ... }`: a loop over indexes, in which `t` is
    /// `m.tasks[i]`. It cannot be a variable: a borrow of an element cannot be kept, and a
    /// copy would cost something for each row.
    fn rows(&mut self, r: Rows, slot: Expr, span: Span, place: &Place) -> Stmt {
        self.loops += 1;
        let id = self.loops;
        let (index, list, kept, row) = (format!("__i{}", id), format!("__l{}", id), format!("__v{}", id), format!("__r{}", id));
        let Rows { name, mut over, end, mut key, mut body } = r;
        let mut place = place.clone();
        let mut stmts = Vec::new();
        let is_range = end.is_some();
        let cond = match end {
            Some((mut end, inclusive)) => {
                self.expr(&mut over, &place);
                self.expr(&mut end, &place);
                stmts.push(bind(&index, true, over));
                stmts.push(bind(&kept, false, end));
                let op = if inclusive { BinOp::Le } else { BinOp::Lt };
                at(ExprKind::Binary(op, Box::new(var(&index, span)), Box::new(var(&kept, span))), span)
            }
            None => {
                if let ExprKind::Borrow(x, false) = over.kind {
                    over = *x;
                }
                self.expr(&mut over, &place);
                if !is_place(&over) {
                    stmts.push(bind(&kept, false, over));
                    over = var(&kept, span);
                }
                stmts.push(bind(&index, true, int(0, span)));
                let element = at(ExprKind::Index(Box::new(over.clone()), Box::new(var(&index, span))), span);
                let mut swap = Swap { name: &name, with: &element, inside: Vec::new(), clashes: Vec::new() };
                roots(&element, &mut swap.inside);
                if let Some(k) = &mut key {
                    swap.expr(k);
                }
                swap.block(&mut body);
                for (at, n) in swap.clashes {
                    self.error(at, format!("`{}` is already declared outside of this `for`, which needs it; give this one another name", n));
                }
                let length = at(ExprKind::Call("len".to_string(), vec![over]), span);
                at(ExprKind::Binary(BinOp::Lt, Box::new(var(&index, span)), Box::new(length)), span)
            }
        };
        stmts.push(bind(&list, false, ask("rows", vec![slot], span)));
        place.scope.insert(name.clone(), Known::Other);
        let mut inner = Vec::new();
        if is_range {
            inner.push(bind(&name, false, var(&index, span)));
        }
        let key = match key {
            Some(mut k) => {
                self.expr(&mut k, &place);
                at(ExprKind::Call("hash".to_string(), vec![k]), span)
            }
            None => var(&index, span),
        };
        inner.push(bind(&row, false, ask("row", vec![var(&list, span), key], span)));
        inner.push(self.nodes(body, var(&row, span), &place));
        let more = at(ExprKind::Binary(BinOp::Add, Box::new(var(&index, span)), Box::new(int(1, span))), span);
        inner.push(Stmt { kind: StmtKind::Assign { target: var(&index, span), value: more }, span });
        stmts.push(Stmt { kind: StmtKind::While { cond, invariants: Vec::new(), decreases: Vec::new(), body: block(inner, span) }, span });
        stmts.push(run(ask("end_rows", vec![var(&list, span)], span)));
        Stmt { kind: StmtKind::Block(block(stmts, span)), span }
    }
}

fn above(parent: i64, span: Span) -> Expr {
    if parent < 0 { int(-1, span) } else { plus("__n", parent, span) }
}

fn listed<'n>(names: impl Iterator<Item = &'n str>) -> String {
    let all: Vec<String> = names.map(|n| format!("`{}`", n)).collect();
    if all.is_empty() { "none".to_string() } else { all.join(", ") }
}

fn known(t: &Type) -> Known {
    match t {
        Type::Fn(_, r) if message_of(r).is_some() => Known::Component,
        Type::Fn(..) => Known::Function,
        t if message_of(t).is_some() => Known::Ui,
        _ => Known::Other,
    }
}

fn parameters(params: &[(String, Type)]) -> Scope {
    params.iter().map(|(n, t)| (n.clone(), known(t))).collect()
}

/// `Maybe::No` for a parameter of `f` that is left out. Its type is written, because what is
/// inferred goes by place, and the call has the same one.
fn left_out(t: &Type, f: &FnDecl, place: &Place) -> Option<ExprKind> {
    let Type::App(n, args) = t else { return None };
    let mut held = args.first().filter(|_| n == MAYBE)?.clone();
    if let (Some(message), Some(own)) = (&place.message, message_of(&f.ret)) {
        if held == *own {
            held = message.clone();
        }
    }
    let open = |t: &Type| f.type_params.iter().any(|(p, _)| mentions(t, p));
    (!open(&held) || Some(&held) == place.message.as_ref()).then(|| ExprKind::GenericCall(format!("{}::No", MAYBE), vec![held], Vec::new()))
}

/// Whether the type parameter `p` is in `t`.
fn mentions(t: &Type, p: &str) -> bool {
    match t {
        Type::Param(n) | Type::Named(n) => n == p,
        Type::App(_, ts) | Type::Tuple(ts) => ts.iter().any(|t| mentions(t, p)),
        Type::Array(t, _) | Type::Ref(t, _) => mentions(t, p),
        Type::Fn(ps, r) => ps.iter().any(|t| mentions(t, p)) || mentions(r, p),
        _ => false,
    }
}

/// The variables that `e` mentions.
fn roots(e: &Expr, out: &mut Vec<String>) {
    if let ExprKind::Var(n) = &e.kind {
        out.push(n.clone());
    }
    e.children().into_iter().for_each(|x| roots(x, out));
}

/// Puts an expression where the variable `name` was.
struct Swap<'s> {
    name: &'s str,
    with: &'s Expr,
    /// The variables in `with`: nothing may hide them where it goes.
    inside: Vec<String>,
    clashes: Vec<(Span, String)>,
}

impl Swap<'_> {
    /// Whether what follows still means the same variable after this one is declared.
    fn goes_on(&mut self, declared: &str, span: Span) -> bool {
        if declared != self.name && self.inside.iter().any(|n| n == declared) {
            self.clashes.push((span, declared.to_string()));
        }
        declared != self.name
    }

    fn block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            let span = s.span;
            match &mut s.kind {
                StmtKind::Let { name, init, .. } => {
                    self.expr(init);
                    if !self.goes_on(name, span) {
                        return;
                    }
                }
                StmtKind::Assign { target, value } => {
                    self.expr(target);
                    self.expr(value);
                }
                StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Return(Some(e)) => self.expr(e),
                StmtKind::If { cond, then_block, else_block } => {
                    self.expr(cond);
                    self.block(then_block);
                    if let Some(b) = else_block {
                        self.block(b);
                    }
                }
                StmtKind::While { cond, invariants, decreases, body } => {
                    self.expr(cond);
                    invariants.iter_mut().chain(decreases).for_each(|e| self.expr(e));
                    self.block(body);
                }
                StmtKind::Block(b) => self.block(b),
                StmtKind::Match { scrutinee, arms } => {
                    self.expr(scrutinee);
                    for a in arms {
                        let names = a.pattern.binding_names();
                        if names.iter().fold(true, |on, n| self.goes_on(n, a.span) && on) {
                            self.block(&mut a.body);
                        }
                    }
                }
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        let span = e.span;
        match &mut e.kind {
            ExprKind::Var(n) if n == self.name => {
                *e = self.with.clone();
                e.span = span;
                return;
            }
            ExprKind::Call(n, args) if n == self.name => {
                let args = std::mem::take(args);
                e.kind = ExprKind::CallValue(Box::new(Expr { span, ..self.with.clone() }), args);
                if let ExprKind::CallValue(_, args) = &mut e.kind {
                    args.iter_mut().for_each(|a| self.expr(a));
                }
                return;
            }
            ExprKind::Closure(c) => {
                if c.params.iter().fold(true, |on, (n, _)| self.goes_on(n, span) && on) {
                    self.block(&mut c.body);
                }
            }
            ExprKind::Value(b) => self.block(b),
            ExprKind::Ui(ui) => match &mut **ui {
                Ui::Nodes(b) => self.block(b),
                Ui::Rows(r) => {
                    self.expr(&mut r.over);
                    r.end.iter_mut().for_each(|(e, _)| self.expr(e));
                    if self.goes_on(&r.name, span) {
                        r.key.iter_mut().for_each(|k| self.expr(k));
                        self.block(&mut r.body);
                    }
                }
            },
            _ => {}
        }
        for x in e.children_mut() {
            self.expr(x);
        }
    }
}
