//! Type checking, move checking and contract classification for Saanru.

use crate::ast::*;
use crate::ast::whole as literal_int;
use crate::range::LocalTypes;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

mod foreign;
mod keeps;
mod names;
mod open;
mod origin;
pub mod port;
mod patterns;
mod texts;
pub use foreign::Known;
use open::{applied, owner, pinned, unexpanded};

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
    /// Which rule discharged it: "constant", "interval", "linear", "smt" or "runtime".
    pub rule: &'static str,
    /// Stays the same while the function, the clause and the ones like it do. Empty
    /// for `requires`, which is assumed.
    pub id: String,
}

#[derive(Clone, Debug)]
pub struct Checked {
    /// Pointer identity of `Index` expressions the range analysis proved in
    /// bounds, so the backend can omit their checks.
    pub proved_bounds: std::collections::HashSet<usize>,
    /// Index expressions of a `Vec`: their elements are in storage that copies
    /// of the `Vec` share.
    pub vec_reads: std::collections::HashSet<usize>,
    /// The receivers of method calls that leave them as they are.
    pub steady: HashSet<usize>,
    /// The function that each method call runs, by address of the call. Through a `dyn Trait`
    /// that is `Trait::method`.
    pub methods: HashMap<usize, String>,
    /// Variables, by address of the expression, whose value goes elsewhere
    /// here: nothing reads them until they get a new one.
    pub moves: std::collections::HashSet<usize>,
    /// Pointer identity of arithmetic expressions proved not to overflow.
    pub proved_arith: std::collections::HashSet<usize>,
    pub structs: HashMap<String, Vec<(String, Type)>>,
    /// Which of these are an `extern type`.
    pub opaque: HashMap<String, Opaque>,
    /// enum name -> variants with payload types
    pub enums: HashMap<String, Vec<(String, Vec<Type>)>>,
    pub fns: HashMap<String, FnSig>,
    pub main_ret: Type,
    /// `main` returns a `Result`: its `Err` is the program's failure.
    pub main_fails: bool,
    pub reports: Vec<ContractReport>,
    /// (concrete type name, trait name) pairs that have an impl.
    pub type_traits: std::collections::HashSet<(String, String)>,
    /// Trait method signatures, for `dyn Trait` method calls.
    pub traits: HashMap<String, Vec<crate::mono::TraitMethodSig>>,
    /// Top-level constants: name -> (type, value).
    pub consts: HashMap<String, (Type, ConstValue)>,
    /// Expressions (by address) that need a node wrapped around them now that
    /// their types are known. See `apply_rewrites`.
    pub rewrites: HashMap<usize, Rewrite>,
    /// Expressions (by address) that are an operation on an object of another language, and
    /// the name of that: see `check/foreign.rs`. `apply_rewrites` writes the calls.
    pub ops: HashMap<usize, String>,
    /// `Vec<i64>` -> (`Vec`, [`i64`]) for the generic types that the program uses.
    pub specialized: HashMap<String, (String, Vec<Type>)>,
    /// Types of `ExprKind::Value` expressions, by address.
    pub values: HashMap<usize, Type>,
    /// For each function, what is needed to derive its obligations again.
    pub analysis: HashMap<String, std::sync::Arc<(LocalTypes, crate::evidence::Guesses)>>,
    /// Shared references that threads capture: the address of the closure
    /// given to `spawn`, and the variable.
    pub thread_reads: std::collections::HashSet<(usize, String)>,
    /// Calls of `buffer_grow`, by address, whose new places are empty, with the type of the
    /// elements. See `has_empty`.
    pub vacant: HashMap<usize, Type>,
}

impl Checked {
    /// Whether some method of this name takes `&mut self`.
    pub fn may_change_self(&self, method: &str) -> bool {
        let suffix = format!("::{}", method);
        self.fns.iter().any(|(n, s)| n.ends_with(&suffix) && matches!(s.params.first(), Some(Type::Ref(_, true))))
            || self.traits.values().flatten().any(|m| m.name == method && m.self_mut == Some(true))
    }

    /// Variables evaluating `e` can write, or give away in a block: nothing is in them then,
    /// and the block comes before the rest of its statement in C.
    pub fn writes(&self, e: &Expr, out: &mut Vec<String>) {
        self.writes_in(e, &self.steady, &mut Vec::new(), out);
    }

    /// `hidden` holds the names declared inside `e` so far, which stand for
    /// other variables than the same names outside.
    fn writes_in(&self, e: &Expr, steady: &HashSet<usize>, hidden: &mut Vec<String>, out: &mut Vec<String>) {
        let mut note = |x: &Expr| {
            if let Some(n) = root_name(x).filter(|n| !hidden.iter().any(|h| h == n)) {
                out.push(n.to_string());
            }
        };
        match &e.kind {
            ExprKind::Borrow(x, true) => note(x),
            ExprKind::MethodCall(base, m, _) if !steady.contains(&(&**base as *const Expr as usize)) && self.may_change_self(m) => note(base),
            ExprKind::Value(b) => self.block_writes(b, steady, hidden, out),
            _ => {}
        }
        for x in e.children() {
            self.writes_in(x, steady, hidden, out);
        }
    }

    fn gives_in(&self, e: &Expr, hidden: &[String], out: &mut Vec<String>) {
        match &e.kind {
            ExprKind::Var(n) if self.moves.contains(&(e as *const Expr as usize)) && !hidden.contains(n) => out.push(n.clone()),
            _ => e.children().into_iter().for_each(|x| self.gives_in(x, hidden, out)),
        }
    }

    fn block_writes(&self, b: &Block, steady: &HashSet<usize>, hidden: &mut Vec<String>, out: &mut Vec<String>) {
        let outside = hidden.len();
        for s in &b.stmts {
            for x in crate::range::stmt_exprs(s) {
                self.writes_in(x, steady, hidden, out);
                self.gives_in(x, hidden, out);
            }
            match &s.kind {
                StmtKind::Let { name, .. } => hidden.push(name.clone()),
                StmtKind::Assign { target, .. } => {
                    out.extend(root_name(target).filter(|n| !hidden.iter().any(|h| h == n)).map(str::to_string));
                }
                StmtKind::If { then_block, else_block, .. } => {
                    self.block_writes(then_block, steady, hidden, out);
                    if let Some(eb) = else_block {
                        self.block_writes(eb, steady, hidden, out);
                    }
                }
                StmtKind::While { body, .. } => self.block_writes(body, steady, hidden, out),
                StmtKind::Block(inner) => self.block_writes(inner, steady, hidden, out),
                StmtKind::Match { arms, .. } => {
                    for a in arms {
                        let arm = hidden.len();
                        hidden.extend(a.pattern.binding_names());
                        self.block_writes(&a.body, steady, hidden, out);
                        hidden.truncate(arm);
                    }
                }
                _ => {}
            }
        }
        hidden.truncate(outside);
    }
}

/// What the branches of a value checked so far agreed on.
struct Gives {
    /// The type the context asks for.
    want: Option<Type>,
    /// What the branches so far have, where an integer literal decides nothing yet.
    ty: Option<Type>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Rewrite {
    /// Arithmetic in a type narrower than the machine's: trap when the result
    /// does not fit.
    Check(Type),
    /// A literal inside a larger literal that takes its type from the context,
    /// such as `[1, 2]` for a `[u8; 2]`.
    Cast(Type),
    /// A question about a type, which has its answer now.
    Answer(bool),
    /// What is not in a map of numbers.
    Zero,
    /// The text itself, of which `SHOW` makes nothing else.
    Bare,
    /// `a + b` of two texts: see `ADD`.
    Joined,
    /// `s + x` and the like, which goes to `s`: what follows the first part is appended to that.
    Appended,
    /// A `let` whose pattern has been looked at: only the value of its `match` is left. See `LET`.
    Matched,
    /// `&text` where a `str` is wanted, which is `text`.
    Lend,
    /// The value goes to this function, which gives what is wanted.
    Around(String),
    /// The same for a function that only looks at the value.
    Lent(String),
    /// A call of a variable, `f(x)`, becomes one of its value. Where a function has the name of the
    /// variable, nothing after the checker may take one for the other: the kernel would believe
    /// the contract of the wrong one.
    Indirect,
}

#[derive(Clone)]
struct VarInfo {
    ty: Type,
    origin: Option<origin::Origin>,
    /// Where the value was given away.
    moved: Option<Span>,
    mutable: bool,
    /// The value holds a reference to a local (in a field or a closure's
    /// captures), so it must not outlive this scope.
    borrows: bool,
    /// There may be a `str` in it that shows text of somebody else, unlike one that comes
    /// from a literal.
    shows: bool,
    /// See `veils_text`.
    veils: bool,
    /// The use that decided its type, if the declaration left that open.
    decided: Option<Span>,
}

/// Branches share the enclosing scopes until one changes a binding.
type Scopes = Vec<Rc<HashMap<String, VarInfo>>>;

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
    decls: &'a HashMap<String, &'a FnDecl>,
    refinements: &'a HashMap<String, usize>,
    refined_calls: Vec<(String, usize, Span)>,
    checked: &'a Checked,
    scopes: Scopes,
    /// Active borrows.
    borrows: Vec<Borrow>,
    /// Integer literal values by source position, for range checking.
    literal_at: HashMap<Span, i128>,
    ret: Type,
    /// The direct call whose returned borrow is being bound or forwarded.
    view_site: usize,
    errors: Vec<CheckError>,
    in_loop: usize,
    /// The statement being checked is `let t = spawn(...)` with its `join(t)`
    /// further down the same block.
    spawn_joined: bool,
    /// Every closure that is a value, with the types it captures.
    closures: Vec<(Type, Vec<Type>)>,
    /// The closures around what is being checked, outermost first: how many scopes are
    /// outside of each, and where it is.
    around: Vec<(usize, Span)>,
    /// Where each closure is, with what it writes to that is declared outside of it.
    writes: HashMap<Span, Vec<String>>,
    /// Where tasks start: the closures there are `async { ... }`.
    tasks: std::collections::HashSet<Span>,
    thread_values: Vec<ThreadValue>,
    thread_reads: Vec<(usize, String)>,
    /// Per enclosing loop: scopes at each `break`, then at each `continue`.
    loop_exits: Vec<(Vec<Scopes>, Vec<Scopes>)>,
    locals: LocalTypes,
    /// Literals that take their type from the context they appear in.
    literal_as: HashMap<usize, Type>,
    rewrites: HashMap<usize, Rewrite>,
    /// Whether the program has objects of other languages, what expressions with such an
    /// object are, and the types that expressions should have where they stand.
    foreign: bool,
    ops: HashMap<usize, String>,
    asked: HashMap<usize, Type>,
    moves: std::collections::HashSet<usize>,
    steady: HashSet<usize>,
    methods: HashMap<usize, String>,
    vec_reads: std::collections::HashSet<usize>,
    fn_name: String,
    registry: &'a crate::mono::TraitRegistry,
    infers: Infers,
    /// `Infers::missing`, which is found where nothing else changes.
    missing: std::cell::RefCell<std::collections::BTreeSet<(String, String)>>,
    /// Whether what was found depends on the bodies of other functions.
    looked_around: std::cell::Cell<bool>,
    /// The type the context wants of an expression, for inference.
    wanted: HashMap<usize, Type>,
    /// What the last builtin called takes and gives, for `fn_value`.
    builtin: Option<(Vec<Type>, Type)>,
    /// Values being checked, innermost last.
    gives: Vec<Gives>,
    /// Type arguments that later uses decide.
    holes: open::Holes,
    /// Whether this is an argument of a method of a type that is not known yet.
    unsure: bool,
    /// See `Checked::vacant`.
    vacant: HashMap<usize, Type>,
    /// What the last `for` loop goes through, by address.
    looped: usize,
    /// The `match` of a `let`, whose pattern has to take every value.
    certain: usize,
}

/// What frees an `extern type` that keeps a function: `f as Name` puts it in, and
/// `name as fn(i64) -> bool` gives it back. The type has to be the one it had.
pub const FUNCTION_FREE: &str = "saanru_net_function_free";

/// Whether `base` is `Maybe` or `Result` from `std::result`.
fn is_std_enum(base: &str, name: &str) -> bool {
    base.strip_suffix(name).is_some_and(|module| module.ends_with("std::result::"))
}

/// Every function that needs no declaration, with what it takes and gives, for
/// messages. `tests/names_test.py` compares that with what `call` accepts.
pub const BUILTINS: &[(&str, &str)] = &[
    ("abs", "(x: number) -> number"),
    ("arg", "(i: i64) -> str"),
    ("arg_count", "() -> i64"),
    ("assert", "(ok: bool, message: str)"),
    ("buffer_empty", "() -> Buffer<T>"),
    ("buffer_filled", "(n: i64, seed: T) -> Buffer<T>"),
    ("buffer_get", "(b: Buffer<T>, i: i64) -> T"),
    ("buffer_grow", "(b: Buffer<T>, n: i64, x: T) -> Buffer<T>"),
    ("buffer_len", "(b: Buffer<T>) -> i64"),
    ("buffer_owns", "(b: Buffer<T>) -> bool"),
    ("buffer_ptr", "(b: Buffer<T>) -> Ptr"),
    ("buffer_set", "(b: Buffer<T>, i: i64, x: T)"),
    ("clock_ms", "() -> i64"),
    ("cos", "(x: f64) -> f64"),
    ("create_dir", "(path: str) -> bool"),
    ("cstr_from", "(s: str) -> CStr"),
    ("cstr_from_string", "(s: String) -> CStr"),
    ("env", "(name: str) -> String"),
    ("exec", "(command: str) -> String"),
    ("exec_status", "(command: str) -> i64"),
    ("file_append", "(path: str, text: str) -> bool"),
    ("file_exists", "(path: str) -> bool"),
    ("file_read", "(path: str, from: i64 = 0, size: i64 = all, end: str = \"\\n\") -> String"),
    ("file_size", "(path: str) -> i64"),
    ("file_write", "(path: str, text: str) -> bool"),
    ("float_shortest", "(x: f64) -> String"),
    ("float_to_str", "(x: f64, decimals: i64 = 6) -> String"),
    ("floor", "(x: f64) -> f64"),
    ("format", "(template: str, values: [String; N]) -> String"),
    ("hash", "(x: T) -> i64"),
    ("int_to_str", "(n: i64) -> String"),
    ("is_dir", "(path: str) -> bool"),
    ("is_file", "(path: str) -> bool"),
    ("join", "(t: Thread)"),
    ("len", "(x: Vec, array or text) -> i64"),
    ("list_dir", "(path: str) -> String"),
    ("max", "(a: number, b: number) -> number"),
    ("min", "(a: number, b: number) -> number"),
    ("monotonic_ms", "() -> i64"),
    ("no_entry", "(key: K) -> V"),
    ("null_ptr", "() -> Ptr"),
    ("port_new", "(room: i64, none: Maybe<T>) -> Ptr"),
    ("port_send", "(end: &PortEnd, x: T, waits: bool) -> bool"),
    ("port_take", "(end: &PortEnd, none: Maybe<T>, waits: bool) -> Maybe<T>"),
    ("pow", "(x: f64, y: f64) -> f64"),
    ("print", "(values, ...)"),
    ("println", "(values, ...)"),
    ("process_id", "() -> i64"),
    ("ptr_is_null", "(p: Ptr) -> bool"),
    ("ptr_offset", "(p: Ptr, bytes: i64) -> Ptr"),
    ("ptr_read_i64", "(p: Ptr) -> i64"),
    ("ptr_read_ptr", "(p: Ptr) -> Ptr"),
    ("ptr_read_str", "(p: Ptr) -> str"),
    ("rand_i64", "(low: i64, high: i64) -> i64"),
    ("read_line", "() -> String"),
    ("remove_file", "(path: str) -> bool"),
    ("sin", "(x: f64) -> f64"),
    ("sleep_ms", "(ms: i64)"),
    ("spawn", "(f: fn()) -> Thread"),
    ("sqrt", "(x: f64) -> f64"),
    ("stdin_read_all", "() -> String"),
    ("str_byte", "(s: str, i: i64) -> u8"),
    ("str_bytes", "(s: str) -> Buffer<u8>"),
    ("str_concat", "(a: String, b: String) -> String"),
    ("str_contains", "(s: str, part: str) -> bool"),
    ("str_eq", "(a: str, b: str) -> bool"),
    ("str_find", "(s: str, part: str, from: i64 = 0) -> i64"),
    ("str_from", "(s: str) -> String"),
    ("str_from_bytes", "(b: Buffer<u8>, n: i64) -> String"),
    ("str_len", "(s: str) -> i64"),
    ("str_lower", "(s: str) -> String"),
    ("str_new", "() -> String"),
    ("str_parse_float", "(s: str) -> f64"),
    ("str_parse_int", "(s: str) -> i64"),
    ("str_positions", "(s: str, bytes: str, from: i64, to: i64) -> Buffer<i64>"),
    ("str_push", "(s: String, part: str) -> String"),
    ("str_raw_slice", "(s: str, start: i64, end: i64) -> String"),
    ("str_slice", "(s: str, start: i64, end: i64) -> String"),
    ("str_trim", "(s: str) -> String"),
    ("str_upper", "(s: str) -> String"),
    ("str_valid_up_to", "(s: str) -> i64"),
    ("task_attempt", "(work: fn()) -> String"),
    ("task_finally", "(work: fn(), cleanup: fn())"),
    ("task_start", "(work: fn(), lends: bool) -> Ptr"),
    ("thread_await", "(t: Thread)"),
];

pub fn is_builtin(name: &str) -> bool {
    BUILTINS.iter().any(|(n, _)| *n == name)
}

const BUILTINS_OF_ANY_TYPE: &[&str] =
    &["print", "println", "len", "pow", "abs", "min", "max", "format", "hash", "no_entry", "buffer_filled", "buffer_empty", "buffer_grow", "buffer_len", "buffer_owns", "buffer_get", "buffer_set", "buffer_ptr", "port_new", "port_send", "port_take"];

/// A list of bytes.
pub const BYTES: &str = "std::vec::Vec<u8>";

pub fn bytes_type() -> Type {
    Type::App("Buffer".to_string(), vec![Type::U8])
}

/// What `str_positions` gives.
pub fn positions_type() -> Type {
    Type::App("Buffer".to_string(), vec![Type::I64])
}

/// Matches a generic declaration's type against a concrete one.
fn bind(p: &Type, t: &Type, reg: &crate::mono::TraitRegistry, out: &mut HashMap<String, Type>) {
    match (p, t) {
        (Type::App(b, ps), t) if b == crate::mono::LENT && ps.len() == 1 => bind(&ps[0], &owner(t), reg, out),
        (Type::Param(_), Type::Never) => {}
        (Type::Param(n), t) => {
            let t = match t {
                Type::Ref(inner, _) => inner,
                t => t,
            };
            // `5` takes whatever type another argument settles on.
            match out.get(n) {
                Some(old) if *old != Type::IntLit || !t.is_numeric() => {}
                _ => {
                    out.insert(n.clone(), t.clone());
                }
            }
        }
        (Type::Ref(p, _), Type::Ref(t, _)) => bind(p, t, reg, out),
        (Type::Ref(p, _), t) => bind(p, t, reg, out),
        (Type::Array(p, _), Type::Array(t, _)) => bind(p, t, reg, out),
        (Type::Tuple(ps), Type::Tuple(ts)) => ps.iter().zip(ts).for_each(|(p, t)| bind(p, t, reg, out)),
        (Type::Fn(ps, pr), Type::Fn(ts, tr)) => {
            ps.iter().zip(ts).for_each(|(p, t)| bind(p, t, reg, out));
            bind(pr, tr, reg, out);
        }
        (Type::App(b, ps), Type::App(tb, ts)) if b == tb => ps.iter().zip(ts).for_each(|(p, t)| bind(p, t, reg, out)),
        (Type::App(b, ps), Type::Named(n)) => {
            if let Some((_, ts)) = reg.specialized.get(n).filter(|(tb, _)| tb == b) {
                ps.iter().zip(ts).for_each(|(p, t)| bind(p, t, reg, out));
            }
        }
        _ => {}
    }
}

/// Puts the bound types into a declaration's type.
fn fill(t: &Type, with: &HashMap<String, Type>, reg: &crate::mono::TraitRegistry) -> Type {
    let all = |ts: &[Type]| ts.iter().map(|t| fill(t, with, reg)).collect::<Vec<_>>();
    match t {
        Type::Param(n) => with.get(n).cloned().unwrap_or(Type::Never),
        Type::Ref(t, m) => Type::Ref(Box::new(fill(t, with, reg)), *m),
        Type::Array(t, n) => Type::Array(Box::new(fill(t, with, reg)), *n),
        Type::Tuple(ts) => Type::Tuple(all(ts)),
        Type::Fn(ps, r) => Type::Fn(all(ps), Box::new(fill(r, with, reg))),
        Type::App(b, ts) => applied(b, all(ts), reg),
        t => t.clone(),
    }
}

/// `Vec<i64>` as an application again, so that another expansion makes it.
fn unnamed(t: &Type, reg: &crate::mono::TraitRegistry) -> Type {
    let all = |ts: &[Type]| ts.iter().map(|t| unnamed(t, reg)).collect::<Vec<_>>();
    match t {
        Type::Named(n) => match reg.specialized.get(n) {
            Some((b, ts)) => Type::App(b.clone(), all(ts)),
            None => t.clone(),
        },
        Type::Ref(t, m) => Type::Ref(Box::new(unnamed(t, reg)), *m),
        Type::Array(t, n) => Type::Array(Box::new(unnamed(t, reg)), *n),
        Type::Tuple(ts) => Type::Tuple(all(ts)),
        Type::App(b, ts) => Type::App(b.clone(), all(ts)),
        Type::Fn(ps, r) => Type::Fn(all(ps), Box::new(unnamed(r, reg))),
        t => t.clone(),
    }
}

impl<'a> FnCtx<'a> {
    /// `name(args)`, `Enum::Variant(args)` or `Name { .. }` for a generic
    /// declaration, without type arguments: works them out from the arguments
    /// and the type the context wants. The program is then expanded and checked
    /// again, so this only has to find types, not judge them.
    fn infer(&mut self, e: &Expr) -> Option<Type> {
        use crate::mono::Generic;
        let (name, args): (&str, Vec<(Option<&str>, &Expr)>) = match &e.kind {
            ExprKind::Var(n) => (n, Vec::new()),
            ExprKind::Call(n, args) => (n, args.iter().map(|a| (None, a)).collect()),
            ExprKind::StructLit(n, _, fields) => (n, fields.iter().map(|(f, x)| (Some(f.as_str()), x)).collect()),
            _ => return None,
        };
        if self.lookup(name).is_some() {
            return None;
        }
        let reg = self.registry;
        let (base, (tparams, shape)) = match reg.generics.get(name) {
            Some(g) => (name, g),
            None if self.checked.fns.contains_key(name) => return None,
            None => {
                let base = name.rsplit_once("::")?.0;
                (base, reg.generics.get(base).filter(|(_, s)| matches!(s, Generic::Enum(_)))?)
            }
        };
        let own = Type::App(base.to_string(), tparams.iter().map(|p| Type::Param(p.clone())).collect());
        let (params, ret): (Vec<Option<Type>>, Type) = match shape {
            Generic::Fn(ps, ret) if matches!(e.kind, ExprKind::Call(..)) => {
                ((0..args.len()).map(|i| ps.get(i).map(|(_, t)| t.clone())).collect(), ret.clone())
            }
            Generic::Struct(fs) => {
                let field = |n: Option<&str>| fs.iter().find(|(f, _)| Some(f.as_str()) == n).map(|(_, t)| t.clone());
                (args.iter().map(|(n, _)| field(*n)).collect(), own)
            }
            Generic::Enum(vs) => {
                let variant = name.rsplit("::").next().unwrap_or("");
                let Some((_, payload)) = vs.iter().find(|(v, _)| v == variant) else {
                    self.err(e.span, format!("enum `{}` has no variant `{}`", base, variant));
                    return Some(Type::Never);
                };
                if let (ExprKind::Var(_), false) = (&e.kind, payload.is_empty()) {
                    if let Some(t) = self.variant_value(e, name) {
                        return Some(t);
                    }
                }
                ((0..args.len()).map(|i| payload.get(i).cloned()).collect(), own)
            }
            _ => return None,
        };
        let args: Vec<&Expr> = args.into_iter().map(|(_, a)| a).collect();
        let call = match shape {
            Generic::Struct(_) => " { ... }",
            _ if args.is_empty() => "()",
            _ => "(...)",
        };
        let written = format!("`{}`; write it: `{}<{}>{}`", base, name, tparams.join(", "), call);
        let (types, t) = self.solve(e, tparams, &params, &args, &ret, HashMap::new(), &written);
        self.record(e.span, types);
        Some(t)
    }

    /// `x.method(args)` when `method` has type parameters: works out what they are, so that
    /// the next round has that copy of it. None if a `bt` has no such method.
    fn generic_method(&mut self, e: &Expr, bt: &Type, method: &str, targs: &[Type], args: &[Expr]) -> Option<Type> {
        let of = match bt {
            Type::Named(n) => n.clone(),
            Type::String | Type::Str => "String".to_string(),
            _ => return None,
        };
        let reg = self.registry;
        let (mut base, mut own) = reg.specialized.get(&of).map_or((&of, &[][..]), |(b, ts)| (b, ts));
        // That of `impl Vec<i64>` comes before the one of `impl<T> Vec<T>`.
        if reg.generics.contains_key(&format!("{}::{}", of, method)) {
            (base, own) = (&of, &[]);
        }
        let (tparams, crate::mono::Generic::Fn(params, ret)) = reg.generics.get(&format!("{}::{}", base, method))? else { return None };
        if params.first()?.0 != "self" {
            return None;
        }
        let (ours, rest) = tparams.split_at(own.len().min(tparams.len()));
        if !targs.is_empty() && targs.len() != rest.len() || args.len() + 1 != params.len() {
            let (n, found, what) = if args.len() + 1 != params.len() { (params.len() - 1, args.len(), "argument(s)") } else { (rest.len(), targs.len(), "type argument(s)") };
            self.err(e.span, format!("`{}::{}` expects {} {}, found {}", of, method, n, what, found));
            args.iter().for_each(|a| drop(self.expr(a)));
            return Some(Type::Never);
        }
        let found = ours.iter().zip(own).chain(rest.iter().zip(targs)).map(|(p, t)| (p.clone(), t.clone())).collect();
        let params: Vec<Option<Type>> = params.iter().skip(1).map(|(_, t)| Some(t.clone())).collect();
        let args: Vec<&Expr> = args.iter().collect();
        let written = format!("`{}::{}`; write it: `.{}<{}>(...)`", of, method, method, rest.join(", "));
        let (types, t) = self.solve(e, tparams, &params, &args, ret, found, &written);
        let (own, rest) = types.split_at(own.len());
        let of = [Type::Named(of.clone()), Type::Tuple(own.to_vec())];
        self.record(e.span, of.iter().chain(rest).cloned().collect());
        Some(t)
    }

    /// What the type parameters `tparams` of something that `e` uses are, in their order, and
    /// the type that `ret` is then. Some are `found` already.
    fn solve(&mut self, e: &Expr, tparams: &[String], params: &[Option<Type>], args: &[&Expr], ret: &Type, mut found: HashMap<String, Type>, written: &str) -> (Vec<Type>, Type) {
        use crate::mono::Generic;
        let reg = self.registry;
        if let Some(want) = self.wanted.get(&(e as *const Expr as usize)).cloned() {
            bind(ret, &want, reg, &mut found);
        }
        let mut unknown = false;
        // The name of a generic function says nothing about types: it takes them
        // from the other arguments.
        let mut order: Vec<_> = args.iter().copied().zip(params).collect();
        order.sort_by_key(|(a, _)| matches!(&a.kind, ExprKind::Var(n) if self.lookup(n).is_none() && matches!(reg.generics.get(n), Some((_, Generic::Fn(..))))));
        for (a, p) in order {
            let want = p.as_ref().map(|p| fill(p, &found, reg));
            let t = self.argument(a, want.as_ref());
            unknown |= t == Type::Never;
            if let Some(p) = p {
                bind(p, &t, reg, &mut found);
                if self.has_open() {
                    self.settle(&fill(p, &found, reg), &t, a.span);
                }
            }
        }
        found.values_mut().for_each(|t| *t = pinned(t));
        let missing = |t: &Type| type_contains(t, &HashMap::new(), &HashMap::new(), &|t| matches!(t, Type::Never));
        let open: Vec<&String> = tparams.iter().filter(|p| found.get(*p).is_none_or(missing)).collect();
        for p in &open {
            found.insert(p.to_string(), self.leave_open(p, ret));
        }
        // An argument that failed to check already has its own error. This one goes
        // with the whole round when a later use decides the type.
        if let (Some(p), false) = (open.first(), unknown) {
            self.err(e.span, format!("cannot infer type parameter `{}` of {}", p, written));
        }
        (tparams.iter().map(|p| unnamed(&found[p], reg)).collect(), fill(ret, &found, reg))
    }

    fn err(&mut self, span: Span, msg: impl Into<String>) {
        self.errors.push(CheckError { span, msg: msg.into() });
    }

    fn declare(&mut self, name: &str, ty: Type, mutable: bool, span: Span) {
        let duplicate = self.scopes.last().map(|s| s.contains_key(name)).unwrap_or(false);
        if duplicate {
            self.err(span, format!("`{}` is already declared in this scope; give this one another name", name));
        }
        let shows = type_contains(&ty, &self.checked.structs, &self.checked.enums, &|t| *t == Type::Str);
        if let Some(scope) = self.scopes.last_mut() {
            Rc::make_mut(scope).insert(name.to_string(), VarInfo { ty, origin: None, moved: None, mutable, borrows: false, shows, veils: false, decided: None });
        }
    }

    /// Whether a `str` in the value of `e` may show text that belongs to somebody else.
    fn shows_text(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Var(n) => self.lookup(n).is_some_and(|v| v.shows),
            ExprKind::Call(f, _) if f == "ptr_read_str" => true,
            ExprKind::CallValue(..) | ExprKind::Value(_) => true,
            ExprKind::Call(f, _) if self.lookup(f).is_some() => true,
            _ => e.children().into_iter().any(|x| self.shows_text(x)),
        }
    }

    /// Whether a function in the value of `e`, of type `t` if that is known, uses text through a
    /// `str` that belongs to somebody else, so that it cannot be kept for longer than that.
    fn veils_text(&self, e: &Expr, t: Option<&Type>) -> bool {
        let function = |t: &Type| type_contains(t, &self.checked.structs, &self.checked.enums, &|t| matches!(t, Type::Fn(..) | Type::Dyn(_)));
        // A call that gives a function may have made it from its arguments. One that keeps it
        // out of sight, in an `extern type`, was refused such an argument.
        let made = |ret: Option<&Type>| ret.is_none_or(function) && e.children().into_iter().any(|x| self.veils_text(x, None) || self.shows_text(x));
        match &e.kind {
            ExprKind::Var(n) => self.lookup(n).is_some_and(|v| v.veils),
            ExprKind::Closure(cl) => crate::ast::free_vars(&cl.body, &cl.params).iter().filter_map(|n| self.lookup(n)).any(|v| v.veils || v.shows),
            ExprKind::Call(f, _) if self.checked.fns.contains_key(f) => made(Some(&self.checked.fns[f].ret)),
            ExprKind::Call(f, _) if is_builtin(f) => false,
            ExprKind::Call(f, _) if self.lookup(f).is_some() => made(t),
            ExprKind::MethodCall(..) | ExprKind::CallValue(..) => made(t),
            _ => e.children().into_iter().any(|x| self.veils_text(x, None)),
        }
    }

    /// Whether the task that runs `cl` uses what belongs to somebody else: a variable
    /// through a reference, or text through a `str`.
    fn task_lends(&self, cl: &ClosureExpr) -> bool {
        let used = crate::ast::free_vars(&cl.body, &cl.params);
        used.iter().filter_map(|n| self.lookup(n)).any(|v| v.borrows || v.shows || self.has_ref(&v.ty))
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
                return Rc::make_mut(scope).get_mut(name);
            }
        }
        None
    }

    fn push_scope(&mut self) {
        self.scopes.push(Rc::default());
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
            self.err(span, format!("cannot use `{}` while it is mutably borrowed{}", name, self.borrow_end(name)));
        }
    }

    fn check_write(&mut self, name: &str, span: Span) {
        if self.active_borrow(name).is_some() {
            self.err(span, format!("cannot modify `{}` while it is borrowed{}", name, self.borrow_end(name)));
        }
        self.write_from_closure(name, span);
    }

    /// Says how a borrow ends that does not end with its last use.
    fn borrow_end(&self, name: &str) -> &'static str {
        match self.borrows.iter().find(|b| b.root == name) {
            Some(b) if b.ref_var.is_none() => "; a closure or a struct has the borrow until their block ends, so put `{ }` around them and the borrow",
            _ => "",
        }
    }

    fn add_borrow(&mut self, root: &str, mutable: bool, ref_var: Option<String>) {
        let depth = self.scopes.len();
        self.borrows.push(Borrow { root: root.to_string(), mutable, depth, ref_var });
    }

    /// Inferred pair-of-pair types can grow exponentially with only one binding per level.
    /// Stop at construction, before later variable lookups and diagnostics must copy the tree.
    fn tuple_type(&mut self, e: &Expr, items: &[Expr]) -> Type {
        fn fits(t: &Type, left: &mut usize) -> bool {
            if *left == 0 { return false; }
            *left -= 1;
            match t {
                Type::Tuple(ts) | Type::App(_, ts) => ts.iter().all(|x| fits(x, left)),
                Type::Array(x, _) | Type::Ref(x, _) => fits(x, left),
                Type::Fn(args, result) => args.iter().all(|x| fits(x, left)) && fits(result, left),
                _ => true,
            }
        }
        let mut parts = Vec::with_capacity(items.len());
        let mut remaining = 16383;
        for item in items {
            let ty = self.expr(item);
            if !fits(&ty, &mut remaining) {
                self.err(e.span, "inferred tuple type exceeds 16384 type nodes; use a named struct for the repeated parts".to_string());
                return Type::Never;
            }
            parts.push(ty);
        }
        Type::Tuple(parts)
    }

    /// Checks an expression and returns its type.
    fn expr(&mut self, e: &Expr) -> Type {
        let t = self.open_expr(e);
        self.seen(e, t)
    }

    /// `expr`, where the type may be one that later uses decide.
    fn open_expr(&mut self, e: &Expr) -> Type {
        let mut t = self.expr_inner(e);
        if let Some(want) = self.asked.get(&(e as *const Expr as usize)).cloned() {
            t = self.crossed(e, t, &want);
        }
        let Some(want) = self.literal_as.get(&(e as *const Expr as usize)).cloned() else {
            return t;
        };
        if let Some(v) = literal_int(e) {
            self.check_literal_range(v, &want, e.span);
        }
        self.rewrites.insert(e as *const Expr as usize, Rewrite::Cast(want.clone()));
        want
    }

    /// Like `expr`, where a value of type `want` is wanted: literals nested in
    /// `e` take their type from it.
    fn expr_as(&mut self, e: &Expr, want: &Type) -> Type {
        self.expect(e, want, true);
        self.expr(e)
    }

    fn expect(&mut self, e: &Expr, want: &Type, top: bool) {
        let decides = match e.kind {
            ExprKind::Var(_) | ExprKind::Call(..) | ExprKind::StructLit(..) | ExprKind::Value(_) => true,
            ExprKind::MethodCall(..) | ExprKind::GenericMethod(..) => true,
            ExprKind::Index(..) | ExprKind::Field(..) | ExprKind::Try(_) => self.has_open(),
            _ => false,
        };
        if decides {
            self.wanted.insert(e as *const Expr as usize, want.clone());
        }
        if self.foreign {
            self.asked.insert(e as *const Expr as usize, want.clone());
        }
        match (&e.kind, want) {
            (ExprKind::ArrayLit(items), Type::Array(el, _)) => {
                for x in items {
                    self.expect(x, el, false);
                }
            }
            (ExprKind::ArrayRepeat(x, _), Type::Array(el, _)) => self.expect(x, el, false),
            (ExprKind::Call(f, args), Type::App(b, ts)) if f == "buffer_filled" && b == "Buffer" => {
                if let (Some(seed), Some(el)) = (args.get(1), ts.first()) {
                    self.expect(seed, el, false);
                }
            }
            (ExprKind::TupleLit(items), Type::Tuple(tys)) => {
                for (x, ty) in items.iter().zip(tys) {
                    self.expect(x, ty, false);
                }
            }
            _ => {
                // A lone integer literal already adapts to any integer type.
                let int = literal_int(e).is_some() && *want != Type::IntLit;
                let adapts = (int && (want.is_float() || want.is_integer() && !top)) || (is_float_literal(e) && *want == Type::F32);
                if adapts {
                    self.literal_as.insert(e as *const Expr as usize, want.clone());
                }
            }
        }
    }

    /// Gives the integer literals in `e` the types that `want` has in their places, where
    /// what decides these comes after `e`: another element, branch or operand. Without
    /// it, a literal in the place of a `u8` could be 300, and the proofs trust types.
    fn adapt(&mut self, e: &Expr, want: &Type) {
        match (&e.kind, want) {
            (ExprKind::TupleLit(items), Type::Tuple(tys)) => {
                for (x, ty) in items.iter().zip(tys) {
                    self.adapt(x, ty);
                }
            }
            (ExprKind::Value(b), _) => given(b, &mut |x| self.adapt(x, want)),
            // An `i64` is what a literal is anyway.
            (_, Type::I64 | Type::IntLit) => {}
            _ => {
                let key = e as *const Expr as usize;
                let Some(n) = literal_int(e).filter(|_| want.is_numeric()) else { return };
                if !self.rewrites.contains_key(&key) && !self.errors.iter().any(|x| x.span == e.span) {
                    self.check_literal_range(n, want, e.span);
                    self.rewrites.insert(key, Rewrite::Cast(want.clone()));
                }
            }
        }
    }

    /// A function's name used as a value. Monomorphization writes it out as a
    /// closure that calls the function, from what is recorded here.
    fn fn_value(&mut self, e: &Expr, name: &str) -> Option<Type> {
        if self.decls.get(name).is_some_and(|f| origin::signature(f)) {
            self.err(e.span, format!("cannot erase the returned borrow origin of `{name}` into a function value"));
            return Some(Type::Never);
        }
        if self.refinements.contains_key(name) {
            self.err(e.span, format!("cannot erase the parameter refinements of `{name}` into a function value"));
            return Some(Type::Never);
        }
        let reg = self.registry;
        let mut targs = Vec::new();
        let (params, ret) = if let Some((tparams, crate::mono::Generic::Fn(ps, ret))) = reg.generics.get(name) {
            let ps: Vec<Type> = ps.iter().map(|(_, t)| t.clone()).collect();
            let mut found = HashMap::new();
            if let Some(want) = self.wanted.get(&(e as *const Expr as usize)) {
                bind(&Type::Fn(ps.clone(), Box::new(ret.clone())), want, reg, &mut found);
            }
            found.values_mut().for_each(|t| *t = pinned(t));
            let open = |t: &Type| type_contains(t, &HashMap::new(), &HashMap::new(), &|t| matches!(t, Type::Never));
            if let Some(p) = tparams.iter().find(|p| found.get(*p).is_none_or(open)) {
                self.err(e.span, format!("cannot infer type parameter `{}` of `{}` here; use a closure that calls it", p, name));
                return Some(Type::Never);
            }
            targs = tparams.iter().map(|p| unnamed(&found[p], reg)).collect();
            (ps.iter().map(|p| fill(p, &found, reg)).collect(), fill(ret, &found, reg))
        } else {
            // Builtins come first, as in a call. Calling one without arguments
            // tells what it takes; the errors that gives are dropped.
            let errors = self.errors.len();
            self.builtin = None;
            let known = self.call(name, &[], e.span);
            self.errors.truncate(errors);
            match (self.builtin.take(), self.checked.fns.get(name)) {
                (Some(_), _) if matches!(name, "spawn" | "join") => {
                    self.err(e.span, format!("`{}` cannot be used as a value; call it", name));
                    return Some(Type::Never);
                }
                (Some(sig), _) => sig,
                (None, _) if matches!(name, "sqrt" | "floor" | "sin" | "cos") => (vec![Type::F64], Type::F64),
                (None, Some(sig)) => (sig.params.clone(), sig.ret.clone()),
                (None, None) if known != Type::Never || BUILTINS_OF_ANY_TYPE.contains(&name) => {
                    self.err(e.span, format!("`{}` takes values of several types, so it is not a value itself; use a closure that calls it", name));
                    return Some(Type::Never);
                }
                (None, None) => return None,
            }
        };
        let t = Type::Fn(params, Box::new(ret));
        let mut record = vec![Type::Never, unnamed(&t, reg)];
        record.append(&mut targs);
        self.record(e.span, record);
        Some(t)
    }

    /// `Error::Io` where something wants a function: a variant takes what is in it, and gives the
    /// enum. None if nothing here wants one.
    fn variant_value(&mut self, e: &Expr, name: &str) -> Option<Type> {
        let want = self.wanted.get(&(e as *const Expr as usize)).cloned().map(function_of);
        let Some(Type::Fn(wants, _)) = &want else { return None };
        let (base, variant) = name.rsplit_once("::")?;
        let reg = self.registry;
        let (tparams, mut params, ret) = match (self.checked.enums.get(base), reg.generics.get(base)) {
            (Some(vs), _) => (&[][..], vs.iter().find(|(v, _)| v == variant)?.1.clone(), Type::Named(base.to_string())),
            (None, Some((tparams, crate::mono::Generic::Enum(vs)))) => {
                let of = tparams.iter().map(|p| Type::Param(p.clone())).collect();
                (tparams.as_slice(), vs.iter().find(|(v, _)| v == variant)?.1.clone(), Type::App(base.to_string(), of))
            }
            _ => return None,
        };
        let mut found = HashMap::new();
        bind(&Type::Fn(params.clone(), Box::new(ret.clone())), want.as_ref()?, reg, &mut found);
        found.values_mut().for_each(|t| *t = pinned(t));
        let open = |t: &Type| type_contains(t, &HashMap::new(), &HashMap::new(), &|t| matches!(t, Type::Never));
        if let Some(p) = tparams.iter().find(|p| found.get(*p).is_none_or(open)) {
            self.err(e.span, format!("cannot infer type parameter `{}` of `{}` here; use a closure that makes it", p, name));
            return Some(Type::Never);
        }
        for (i, p) in params.iter_mut().enumerate() {
            *p = fill(p, &found, reg);
            // What is only lent goes in as a copy.
            if let Some(Type::Ref(of, false)) = wants.get(i).filter(|w| matches!(w, Type::Ref(of, _) if lends(of, p))) {
                *p = Type::Ref(of.clone(), false);
            }
        }
        let t = Type::Fn(params, Box::new(fill(&ret, &found, reg)));
        let types = tparams.iter().map(|p| unnamed(&found[p], reg));
        // `impl Vec<i64>` may want another function than `impl<T> Vec<T>`.
        if !self.unsure {
            self.record(e.span, [Type::Never, unnamed(&t, reg)].into_iter().chain(types).collect());
        }
        Some(t)
    }

    /// Checks `x?` and records what monomorphization needs to write it out.
    fn try_expr(&mut self, e: &Expr, x: &Expr) -> Type {
        let before = self.errors.len();
        let t = self.expr(x);
        let kind = |t: &Type| match t {
            Type::App(base, ts) => ["Maybe", "Result"]
                .into_iter()
                .find(|k| is_std_enum(base, k))
                .map(|k| (k, ts.clone())),
            _ => None,
        };
        if let Type::Foreign(lang) = t {
            if let Some(good) = self.object_try(e, lang) {
                return good;
            }
        }
        let Some((name, mut targs)) = kind(&unnamed(&t, self.registry)) else {
            if t != Type::Never || self.errors.len() == before {
                self.err(e.span, format!("`?` expected a `Result` or `Maybe` from `std::result`, found `{}`", t));
            }
            return Type::Never;
        };
        // In an `async { ... }` that does not say what it gives, this does.
        if let (Type::Open(_), Type::App(base, _)) = (self.known(&self.ret), unnamed(&t, self.registry)) {
            let mut gives = targs.clone();
            gives[0] = self.leave_open("", &Type::Never);
            let ret = self.ret.clone();
            self.settle(&ret, &Type::App(base, gives), e.span);
        }
        let ret = unnamed(&self.known(&self.ret), self.registry);
        match kind(&ret) {
            Some((k, rs)) if k == name => {
                if let (Some(a), Some(b)) = (targs.get(1), rs.get(1)) {
                    targs[1] = unnamed(&self.settled(a.clone(), b, e.span), self.registry);
                }
                if targs.get(1) == rs.get(1) {
                    self.record(e.span, vec![ret]);
                } else if (&targs[1], &rs[1]) == (&Type::Str, &Type::String) {
                    // A text of its own is made of it: `find(x).ok_or("missing")?`.
                    self.record(e.span, vec![ret, Type::Str]);
                } else {
                    self.err(
                        e.span,
                        format!("`?` returns the error: expected `{}` like this function returns, found `{}`; convert it with `std::result::map_err`", rs[1], targs[1]),
                    );
                }
            }
            Some(("Result", _)) => self.err(
                e.span,
                format!("`?` on a `Maybe` returns its `No`: expected a function that returns a `Maybe`, found `{}`; give the `No` an error with `std::result::ok_or`", self.ret),
            ),
            _ => {
                let main = self.fn_name == "main" && name == "Result" && self.ret == Type::Unit;
                let hint = if main { "; write `fn main() -> std::result::Result<(), String>`, and `std::result::Result::Ok(())` at its end" } else { "" };
                self.err(
                    e.span,
                    format!("`?` on a `{}` leaves the function with it: expected a function that returns a `{}`, found `{}`{}", name, name, self.ret, hint),
                )
            }
        }
        fill(&targs[0], &HashMap::new(), self.registry)
    }

    /// Checks `if`, `match` or a block used as a value.
    fn value(&mut self, e: &Expr, b: &Block) -> Type {
        let key = e as *const Expr as usize;
        let want = self.wanted.get(&key).cloned();
        self.gives.push(Gives { want, ty: None });
        let before = self.errors.len();
        self.block(b);
        let g = self.gives.pop().expect("pushed above");
        let Some(ty) = g.ty else {
            if self.errors.len() == before {
                self.err(e.span, "every branch leaves, so there is no value to use; write it as a statement".to_string());
            }
            return Type::Never;
        };
        self.adapt(e, &ty);
        // What is around the value may still decide the type of a literal.
        self.locals.values.insert(key, if ty == Type::IntLit { ty.clone() } else { pinned(&ty) });
        ty
    }

    /// The end of one branch of a value.
    fn give(&mut self, e: &Expr) {
        let Some(g) = self.gives.last() else { return };
        let so_far = g.ty.clone().filter(|t| *t != Type::IntLit);
        let want = g.want.clone();
        let t = match want.as_ref().or(so_far.as_ref()) {
            Some(w) => self.expr_as(e, w),
            None => self.expr(e),
        };
        if t == Type::Never {
            return;
        }
        if self.keeps_borrow(e, &t) {
            let tried = matches!(&e.kind, ExprKind::Var(n) if n == crate::ast::TRY_BINDING);
            let what = if tried { "`?`" } else { "a branch" };
            self.err(e.span, format!("{} cannot give a value that holds a borrow of a local", what));
        }
        // The context decides the type, but a `String` where it wants a `str`
        // stays one: the context borrows it.
        let vague = |t: &Type| type_contains(t, &HashMap::new(), &HashMap::new(), &|t| matches!(t, Type::Never | Type::IntLit | Type::Param(_) | Type::Open(_)));
        let fixed = want.filter(|w| !matches!(w, Type::Str | Type::Ref(..)) && !vague(w));
        let ty = match fixed.or(so_far) {
            Some(want) => {
                let tried = matches!(&e.kind, ExprKind::Var(n) if n == crate::ast::TRY_BINDING);
                let before = self.errors.len();
                self.unify(&t, &want, e.span, if tried { "the value `?` gives" } else { "the value of this branch" });
                self.explain(before, e, e);
                if compatible(&t, &want) { join(&want, &t) } else { want }
            }
            // Only literals before this one.
            None => {
                let literals = self.gives.last().is_some_and(|g| g.ty.is_some());
                if literals && !t.is_numeric() {
                    self.err(e.span, format!("the value of this branch: expected an integer like the branch before, found `{}`", t));
                }
                t.clone()
            }
        };
        if let Some(g) = self.gives.last_mut() {
            g.ty = Some(ty);
        }
    }

    /// A call borrows a variable from the moment that argument is reached, so
    /// no later argument may change it.
    fn check_argument_writes(&mut self, e: &Expr) {
        let mut lent: Vec<String> = Vec::new();
        let args = match &e.kind {
            ExprKind::Call(f, args) => {
                if self.lookup(f).is_some() {
                    lent.push(f.clone());
                }
                args
            }
            ExprKind::MethodCall(base, _, args) | ExprKind::GenericMethod(base, _, _, args) | ExprKind::CallValue(base, args) => {
                lent.extend(base.place());
                args
            }
            _ => return,
        };
        for a in args {
            let place = if let ExprKind::Borrow(place, _) = &a.kind { place.place() } else { None };
            if !lent.is_empty() {
                let mut written = Vec::new();
                match &a.kind {
                    // The call changes this place, and no more of the variable.
                    ExprKind::Borrow(x, true) => {
                        written.extend(place.clone());
                        self.checked.writes_in(x, &self.steady, &mut Vec::new(), &mut written);
                    }
                    _ => self.checked.writes_in(a, &self.steady, &mut Vec::new(), &mut written),
                }
                if let Some(p) = written.iter().find(|p| lent.iter().any(|l| overlap(l, p))) {
                    let name = p.split('.').next().unwrap_or(p);
                    self.err(a.span, format!("this argument changes `{}`, which the call already borrows; compute it with `let` before the call", name));
                }
            }
            lent.extend(place);
        }
    }

    /// Records arithmetic whose result must be checked against a type narrower
    /// than the 64-bit integers it is computed in, and rounds that of `f32`s.
    fn note_narrow(&mut self, e: &Expr, t: &Type) {
        if *t == Type::F32 {
            self.rewrites.insert(e as *const Expr as usize, Rewrite::Cast(Type::F32));
        }
        if t.is_integer() && !matches!(t, Type::I64 | Type::IntLit) {
            self.rewrites.insert(e as *const Expr as usize, Rewrite::Check(t.clone()));
        }
    }

    /// Whether a value of type `t` could carry a reference to a local.
    fn may_borrow(&self, t: &Type) -> bool {
        type_contains(t, &self.checked.structs, &self.checked.enums, &|t| {
            matches!(t, Type::Ref(..) | Type::Fn(..) | Type::Dyn(_)) || matches!(t, Type::Named(n) if n == TASK_HANDLE) || self.keeps_function(t)
        })
    }

    /// Whether `t` is an `extern type` that a function can be turned into and back. A value
    /// with one in it is no view of any text, as one with a function in it may be.
    fn keeps_function(&self, t: &Type) -> bool {
        matches!(t, Type::Named(n) if self.checked.opaque.get(n).is_some_and(|c| c.drop == FUNCTION_FREE))
    }

    fn has_ref(&self, t: &Type) -> bool {
        type_contains(t, &self.checked.structs, &self.checked.enums, &|t| matches!(t, Type::Ref(..)))
    }

    /// Whether the value of `e` (of type `t`) holds a reference to a local.
    fn keeps_borrow(&self, e: &Expr, t: &Type) -> bool {
        self.may_borrow(t) && self.borrows_local(e)
    }

    fn borrows_local(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Var(n) => self.lookup(n).is_some_and(|v| v.borrows),
            ExprKind::Borrow(..) => true,
            ExprKind::Closure(cl) => crate::ast::free_vars(&cl.body, &cl.params)
                .iter()
                .any(|n| self.lookup(n).is_some_and(|v| v.borrows || self.has_ref(&v.ty))),
            ExprKind::Call(..) if started(e).is_some() => started(e).is_some_and(|cl| self.task_lends(cl)),
            // What it returns has no place for a borrow, such as a `String`.
            ExprKind::Call(f, _) if self.checked.fns.get(f).is_some_and(|sig| {
                !self.may_borrow(&sig.ret) && !type_contains(&sig.ret, &self.checked.structs, &self.checked.enums, &|t| *t == Type::Str)
            }) => false,
            ExprKind::Cast(x, _) => self.borrows_local(x),
            ExprKind::Call(..)
            | ExprKind::MethodCall(..)
            | ExprKind::GenericMethod(..)
            | ExprKind::CallValue(..)
            | ExprKind::StructLit(..)
            | ExprKind::TupleLit(_)
            | ExprKind::ArrayLit(_)
            | ExprKind::ArrayRepeat(..)
            | ExprKind::Field(..) => e.children().into_iter().any(|x| {
                // An `&x` argument ends with the call; no function can return it.
                !(matches!(x.kind, ExprKind::Borrow(..)) && !matches!(e.kind, ExprKind::StructLit(..)))
                    && self.borrows_local(x)
            }),
            ExprKind::Index(base, _) => self.borrows_local(base),
            _ => false,
        }
    }

    /// Rules every call has to follow so that nothing it borrows outlives it.
    /// `args` includes a method's receiver.
    /// `f` is the function, if that is known.
    fn check_escapes(&mut self, what: &str, f: Option<&FnDecl>, params: &[Type], ret: &Type, args: &[&Expr], types: &[Type]) {
        let views = |t: &Type, this: &Self| {
            type_contains(t, &this.checked.structs, &this.checked.enums, &|t| {
                matches!(t, Type::Str | Type::Fn(..) | Type::Dyn(_))
            })
        };
        let out_param = |t: &Type| match t {
            Type::Ref(inner, true) => Some((**inner).clone()),
            _ => None,
        };
        let leaks_view = views(ret, self) || params.iter().filter_map(out_param).any(|t| views(&t, self));
        // Only a closure in `f` can bring a text into a function.
        let texts = |t: &Type| type_contains(t, &self.checked.structs, &self.checked.enums, &|t| matches!(t, Type::Str | Type::Dyn(_)));
        let shows_text = texts(ret) || params.iter().filter_map(out_param).any(|t| texts(&t));
        let stores = params.iter().filter_map(out_param).any(|t| self.may_borrow(&t));
        let hides = |t: &Type| type_contains(t, &self.checked.structs, &self.checked.enums, &|t| self.keeps_function(t));
        let hidden = hides(ret) || params.iter().filter_map(out_param).any(|t| hides(&t));
        for (i, a) in args.iter().enumerate() {
            let (Some(p), Some(t)) = (params.get(i), types.get(i)) else { continue };
            let kept = || shows_text || f.is_none_or(|f| {
                self.looked_around.set(true);
                keeps::keeps_text(f, i, self.decls, self.checked)
            });
            if leaks_view && *p == Type::Str && *t == Type::String && kept() {
                self.err(
                    a.span,
                    format!(
                        "cannot lend a `String` to `{}` as `str`: its result may still borrow it afterwards; make the parameter and result `String`",
                        what
                    ),
                );
            }
            if hidden && self.may_borrow(p) && self.veils_text(a, Some(t)) {
                self.err(a.span, format!("`{}` may keep this function for longer than a `str` that it uses; give it a text of its own, such as `let own = str_from(text);`", what));
            }
            if stores && !matches!(p, Type::Ref(..)) && self.keeps_borrow(a, t) {
                self.err(a.span, format!("cannot pass this to `{}`: it holds a borrow of a local that `{}` could store", what, what));
            }
        }
    }

    /// Checks an expression used as the base of a field access or index.
    /// Reading through a place borrows it: the base is not moved.
    fn place_expr(&mut self, e: &Expr) -> Type {
        let t = self.open_place(e);
        self.seen(e, t)
    }

    /// The element type of what can be indexed.
    fn element(&self, t: &Type) -> Option<Type> {
        match t {
            Type::App(b, ts) if unexpanded(t) => Self::buffer_elem(&self.open_field(b, ts, "buf")),
            _ => indexable_elem(t, &self.checked.structs),
        }
    }

    /// `place_expr`, where the type may be one that later uses decide.
    fn open_place(&mut self, e: &Expr) -> Type {
        match &e.kind {
            ExprKind::Var(name) => {
                if name.contains("::") {
                    if let Some(t) = self.infer(e) {
                        return t;
                    }
                }
                self.check_read(name, e.span);
                if let Some((en, variant)) = name.rsplit_once("::") {
                    if let Some(variants) = self.checked.enums.get(en).cloned() {
                        if let Some((_, payload)) = variants.iter().find(|(v, _)| v == variant) {
                            if !payload.is_empty() {
                                if let Some(t) = self.variant_value(e, name) {
                                    return t;
                                }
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
                    if let Some(at) = v.moved {
                        self.moved_value(name, &v.ty, at, e.span);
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
                    if let Some(t) = self.fn_value(e, name) {
                        return t;
                    }
                    self.unknown_variable(name, e.span);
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
                        Ok(i) if i < items.len() => pinned(&items[i]),
                        _ => {
                            self.err(e.span, format!("tuple has no field `{}`", field));
                            Type::Never
                        }
                    },
                    Type::Never => Type::Never,
                    Type::Foreign(lang) => self.object_op(e, lang, "get"),
                    Type::App(b, ts) if !crate::mono::is_builtin_generic(&b) => self.open_field(&b, &ts, field),
                    other => {
                        self.err(e.span, format!("cannot access field `{}` on `{}`", field, other));
                        Type::Never
                    }
                }
            }
            ExprKind::Index(base, idx) => {
                let bt = self.place_expr(base);
                if let Type::Foreign(lang) = bt {
                    return self.object_item(e, lang, base, idx);
                }
                let it = self.expr(idx);
                let it = self.crossed(idx, it, &Type::I64);
                match self.element(&bt) {
                    Some(elem) => {
                        if !it.is_integer() && it != Type::Never {
                            self.err(idx.span, format!("array index must be an integer, found `{}`", it));
                        }
                        if !matches!(bt, Type::Array(..)) {
                            self.vec_reads.insert(e as *const Expr as usize);
                        }
                        elem
                    }
                    None if bt == Type::Never => Type::Never,
                    // `length` has said so, for a loop over it.
                    None if matches!(&base.kind, ExprKind::Var(n) if n == foreign::LOOP) && self.how_to_visit(&bt, base).is_some() => Type::Never,
                    None => {
                        let (of, at) = (expr_source(base), expr_source(idx));
                        let hint = match &bt {
                            Type::Str | Type::String => format!("; write `{}.byte({})`", of, at),
                            t if self.is_map(t) => format!("; write `{}.get({})`", of, at),
                            _ => String::new(),
                        };
                        self.err(e.span, format!("cannot index value of type `{}`{}", bt, hint));
                        Type::Never
                    }
                }
            }
            _ => self.open_expr(e),
        }
    }

    /// Checks a call argument against its parameter type.
    /// A `str` parameter is a borrowed view (`compatible` lets `String` coerce
    /// to it), so passing a `String` variable does not move it, and says nothing
    /// about which of the two it is.
    /// Every other
    /// parameter type is checked as a value, which moves non-`Copy` arguments.
    fn arg_expr(&mut self, a: &Expr, param: &Type) -> Type {
        if *param == Type::Str || matches!(param, Type::App(b, _) if b == crate::mono::LENT) {
            let t = self.place_expr(a);
            return self.crossed(a, t, param);
        }
        self.expect(a, param, true);
        self.expr(a)
    }

    fn expr_inner(&mut self, e: &Expr) -> Type {
        if let Some(t) = self.infer(e) {
            return t;
        }
        let t = self.expr_kind(e);
        // Only now is it known which methods change what they are called on.
        self.check_argument_writes(e);
        t
    }

    fn expr_kind(&mut self, e: &Expr) -> Type {
        match &e.kind {
            ExprKind::Value(b) => self.value(e, b),
            ExprKind::Try(x) => self.try_expr(e, x),
            ExprKind::Ui(_) => Type::Never,
            ExprKind::Big(n) => {
                self.literal_at.insert(e.span, (*n).into());
                Type::U64
            }
            ExprKind::Int(n) => {
                self.literal_at.insert(e.span, (*n).into());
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
                                if let Some(t) = self.variant_value(e, name) {
                                    return t;
                                }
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
                    if let Some(at) = v.moved {
                        self.moved_value(name, &v.ty, at, e.span);
                    } else if let Type::Ref(inner, _) = v.ty {
                        // Reading a reference yields its referent; the
                        // reference itself is Copy and stays usable.
                        return *inner;
                    } else if !is_copy(&v.ty) {
                        if self.active_borrow(name) == Some(false) {
                            self.err(e.span, format!("cannot move `{}` while it is borrowed", name));
                        }
                        self.moves.insert(e as *const Expr as usize);
                        if let Some(info) = self.lookup_mut(name) {
                            info.moved = Some(e.span);
                        }
                    }
                    v.ty
                }
                None => {
                    if let Some((ty, _)) = self.checked.consts.get(name) {
                        return ty.clone();
                    }
                    if let Some(t) = self.fn_value(e, name) {
                        return t;
                    }
                    self.unknown_variable(name, e.span);
                    Type::Never
                }
                }
            }
            ExprKind::Unary(op, inner) => {
                let t = if *op == UnOp::Not { self.condition(inner) } else { self.expr(inner) };
                if let Type::Foreign(lang) = t {
                    return self.object_op(e, lang, "negative");
                }
                if let (UnOp::Neg, Some(n)) = (op, literal_int(inner)) {
                    self.literal_at.insert(e.span, -n);
                    if t == Type::U64 {
                        self.err(e.span, format!("literal -{} does not fit in `i64`", n));
                    }
                }
                match op {
                    UnOp::Neg => {
                        if !t.is_numeric() && t != Type::Never {
                            self.err(e.span, format!("cannot negate value of type `{}`", t));
                        }
                        // `-1` is a literal as well, which can be an `i32`.
                        if literal_int(e).is_some() {
                            return t;
                        }
                        self.note_narrow(e, &t);
                        pinned(&t)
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
                // `x * 0.5` with an `f32` stays `f32`.
                for (lit, other) in [(l, r), (r, l)] {
                    if is_float_literal(lit) && self.is_f32(other) {
                        self.literal_as.insert(&**lit as *const Expr as usize, Type::F32);
                    }
                }
                // Comparisons borrow: comparing must not consume a String.
                if matches!(op, BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge) {
                    let lt = self.place_expr(l);
                    let rt = self.place_expr(r);
                    if let Some(t) = self.object_operator(e, (l, &lt), (r, &rt)) {
                        return t;
                    }
                    let known = self.settle(&lt, &rt, e.span);
                    let (lt, rt) = known.unwrap_or((lt, rt));
                    let before = self.errors.len();
                    // Equality needs matching types (either direction: a String
                    // and a str literal compare as text). Ordering only needs
                    // two numbers, or two strings.
                    if matches!(op, BinOp::Eq | BinOp::Ne) {
                        if !lends(&lt, &rt) && !lends(&rt, &lt) {
                            let hint = self.compare_inside((l, &lt), (r, &rt));
                            self.err(e.span, format!("cannot compare `{}` with `{}`{}", lt, rt, hint));
                        } else if let (Type::Tuple(_), Type::Tuple(_)) = (&lt, &rt) {
                            // Two numbers compare as they are, tuples of one type.
                            let both = pinned(&join(&lt, &rt));
                            self.adapt(l, &both);
                            self.adapt(r, &both);
                        }
                    }
                    if !matches!(op, BinOp::Eq | BinOp::Ne) {
                        let numeric = lt.is_numeric() && rt.is_numeric();
                        let both_str =
                            matches!(lt, Type::Str | Type::String) && matches!(rt, Type::Str | Type::String);
                        if !numeric && !both_str && lt != Type::Never && rt != Type::Never {
                            self.err(e.span, format!("cannot order `{}` and `{}`", lt, rt));
                        }
                    }
                    for (x, t) in [(l, &lt), (r, &rt)] {
                        let hint = if self.holds_opaque(t) { Some(format!("; only {} knows what is in it", self.who_knows(t))) } else { self.holds_storage(t).then(|| "; compare the lengths, and the elements in a loop".to_string()) };
                        if hint.is_some() || !is_comparable(t) {
                            self.err(x.span, format!("cannot compare values of type `{}`{}", t, hint.unwrap_or_default()));
                            break;
                        }
                    }
                    self.explain(before, e, l);
                    self.explain(before, e, r);
                    return Type::Bool;
                }
                let (lt, rt) = match op {
                    BinOp::And | BinOp::Or => (self.condition(l), self.condition(r)),
                    // What goes to another language is only looked at.
                    // A text that is added stays where it is.
                    _ if self.foreign || *op == BinOp::Add => (self.place_expr(l), self.place_expr(r)),
                    _ => (self.expr(l), self.expr(r)),
                };
                if let Some(t) = self.object_operator(e, (l, &lt), (r, &rt)) {
                    return t;
                }
                match op {
                    BinOp::And | BinOp::Or => {
                        if lt != Type::Bool && lt != Type::Never {
                            self.err(l.span, format!("`{}` expects bool, found `{}`", op_text(*op), lt));
                        }
                        if rt != Type::Bool && rt != Type::Never {
                            self.err(r.span, format!("`{}` expects bool, found `{}`", op_text(*op), rt));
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
                    _ if op.is_bitwise() => {
                        if [&lt, &rt].iter().any(|t| !t.is_integer() && **t != Type::Never) {
                            self.err(e.span, format!("cannot apply `{}` to `{}` and `{}`: it needs integers", op_text(*op), lt, rt));
                            return Type::Never;
                        }
                        // A shift has the type of the value being shifted.
                        let shift = matches!(op, BinOp::Shl | BinOp::Shr) && lt != Type::IntLit;
                        let shifts = matches!(op, BinOp::Shl | BinOp::Shr);
                        let t = if shift { lt.clone() } else { arith_result(&lt, &rt) };
                        if shifts && t == Type::U64 && literal_int(l).is_some_and(|n| n < 0) {
                            self.err(l.span, "a negative number has no bits as a `u64`; convert it with `as u64`".to_string());
                        } else if !shifts {
                            self.same_sign(op_text(*op), &[(l, &lt), (r, &rt)], e.span);
                        }
                        self.note_narrow(e, &t);
                        t
                    }
                    _ => {
                        let texts = if *op == BinOp::Add { [&lt, &rt].into_iter().filter(|t| matches!(t, Type::Str | Type::String)).count() } else { 0 };
                        if texts == 2 {
                            self.rewrites.insert(e as *const Expr as usize, Rewrite::Joined);
                            return Type::String;
                        }
                        if !(lt.is_numeric() && rt.is_numeric()) && lt != Type::Never && rt != Type::Never {
                            let hint = if texts == 1 { format!("; write `{}`", texts::template(&[l, r])) } else { String::new() };
                            let before = self.errors.len();
                            self.err(e.span, format!("cannot apply `{}` to `{}` and `{}`{}", op_text(*op), lt, rt, hint));
                            self.explain(before, e, l);
                            self.explain(before, e, r);
                            return Type::Never;
                        }
                        let t = arith_result(&lt, &rt);
                        self.note_narrow(e, &t);
                        t
                    }
                }
            }
            ExprKind::Call(name, args) => {
                if self.view_call(e) && self.view_site != e as *const Expr as usize {
                    self.err(e.span, "a returned borrow needs a direct `let` binding or a forwarding `return`");
                }
                let called = self.lookup(name).map(|v| &v.ty);
                let by_reference = matches!(called, Some(Type::Ref(to, _)) if matches!(**to, Type::Fn(..)));
                if by_reference || matches!(called, Some(Type::Fn(..))) && (is_builtin(name) || self.checked.fns.contains_key(name)) {
                    self.rewrites.insert(e as *const Expr as usize, Rewrite::Indirect);
                }
                if self.refinements.contains_key(name) && self.lookup(name).is_none() {
                    self.refined_calls.push((name.clone(), e as *const Expr as usize, e.span));
                }
                if self.foreign {
                    match self.lookup(name).map(|v| &v.ty) {
                        Some(Type::Foreign(lang)) => {
                            let lang = *lang;
                            return self.object_call(e, lang, None, args);
                        }
                        None if name == "len" && args.len() == 1 => {
                            // Once, since this can give something away.
                            let t = self.place_expr(&args[0]);
                            return if let Type::Foreign(lang) = t { self.object_len(e, lang, &args[0]) } else { self.length(&args[0], t) };
                        }
                        _ => {}
                    }
                }
                if started(e).is_some() {
                    self.tasks.insert(e.span);
                }
                let t = self.call(name, args, e.span);
                if self.view_call(e) {
                    if let [a] = &args[..] {
                        if let ExprKind::Var(n) = &a.kind { self.check_read(n, a.span); }
                    }
                }
                if let Some(cl) = started(e) {
                    if self.task_lends(cl) {
                        self.rewrites.insert(&args[1] as *const Expr as usize, Rewrite::Answer(true));
                    }
                    // Whoever else could write through a `&mut` would do it between two
                    // steps of the task.
                    for n in crate::ast::free_vars(&cl.body, &cl.params) {
                        if let Some(v) = self.lookup_mut(&n).filter(|v| matches!(v.ty, Type::Ref(_, true))) {
                            v.moved = v.moved.or(Some(e.span));
                        }
                    }
                }
                if name == "buffer_owns" && t == Type::Bool {
                    // Both backends see the answer instead of the question.
                    let of = match &args[0].kind {
                        ExprKind::Borrow(place, _) => self.place_expr(place),
                        _ => self.place_expr(&args[0]),
                    };
                    let yes = type_contains(&of, &self.checked.structs, &self.checked.enums, &|t| match t {
                        Type::App(name, _) => name != "Buffer" || *t != of,
                        Type::Named(n) => self.checked.opaque.contains_key(n),
                        t => matches!(t, Type::String | Type::CStr | Type::Fn(..) | Type::Dyn(_) | Type::Foreign(_)),
                    });
                    self.rewrites.insert(e as *const Expr as usize, Rewrite::Answer(yes));
                }
                if let ("buffer_grow", Some(el)) = (name.as_str(), Self::buffer_elem(&t)) {
                    if has_empty(&el, &self.checked, &mut Vec::new()) {
                        self.vacant.insert(e as *const Expr as usize, el);
                    }
                }
                if name == "no_entry" && self.wanted.get(&(e as *const Expr as usize)).is_some_and(Type::is_numeric) {
                    self.rewrites.insert(e as *const Expr as usize, Rewrite::Zero);
                }
                // An argument that may be no `t`: -1 or 300 with a `u8`, `if` with such
                // branches, an integer that an `f32` rounds. In C -1 is always an `i64`.
                let odd = |a: &Expr| match (&a.kind, int_type_range(&t)) {
                    (ExprKind::Unary(..) | ExprKind::Value(_), _) => true,
                    (ExprKind::Int(n), Some((_, hi))) => i128::from(*n) > hi,
                    _ => t == Type::F32 && !self.is_f32(a),
                };
                if (name == "abs" || matches!(name.as_str(), "min" | "max") && args.iter().any(odd)) && !self.checked.fns.contains_key(name) && self.lookup(name).is_none() {
                    // -128i8 has no positive counterpart.
                    self.note_narrow(e, &t);
                }
                t
            }
            // Monomorphization expands generic calls before checking.
            ExprKind::GenericCall(name, _, _) => {
                self.err(e.span, format!("generic call `{}` was not monomorphized", name));
                Type::Never
            }
            ExprKind::Index(..) => self.open_place(e),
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
                        Ok(i) if i < items.len() => pinned(&items[i]),
                        _ => {
                            self.err(e.span, format!("tuple has no field `{}`", field));
                            Type::Never
                        }
                    },
                    Type::Never => Type::Never,
                    Type::Foreign(lang) => self.object_op(e, lang, "get"),
                    Type::App(b, ts) if !crate::mono::is_builtin_generic(&b) => self.open_field(&b, &ts, field),
                    other => {
                        self.err(e.span, format!("cannot access field `{}` on `{}`", field, other));
                        Type::Never
                    }
                }
            }
            ExprKind::StructLit(name, _, fields) if name == NAMED => {
                let (name, value) = &fields[0];
                self.err(e.span, format!("only functions of Python and JavaScript have arguments with a name; write `{}` without `{} = `", expr_source(value), name));
                Type::Never
            }
            ExprKind::StructLit(name, _, fields) => {
                let decl = self.checked.structs.get(name).cloned();
                match decl {
                    Some(_) if self.checked.opaque.contains_key(name) => {
                        self.err(e.span, format!("only C makes a `{0}`; declare the function that returns it as `-> {0}`, or write `pointer as {0}`", name));
                        Type::Never
                    }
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
                                    self.lasting_place(place);
                                    self.unify(&place_ty, inner, place.span, &format!("struct field `{}`", fname));
                                    if let Some(root) = root_name(place) {
                                        let root = root.to_string();
                                        self.add_borrow(&root, *is_mut, None);
                                        if let Some((origin, _)) = self.shared_origin(fexpr) {
                                            if origin.root != root { self.add_borrow(&origin.root, false, None); }
                                        }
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
                                    let before = self.errors.len();
                                    let ft = match &field_ty {
                                        Some(ty) => self.expr_as(fexpr, ty),
                                        None => self.expr(fexpr),
                                    };
                                    match &field_ty {
                                        Some(ty) => self.unify(&ft, ty, fexpr.span, format_args!("struct field `{}`", fname)),
                                        None => self.err(fexpr.span, format!("struct `{}` has no field `{}`", name, fname)),
                                    }
                                    self.explain(before, fexpr, fexpr);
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
                Type::Array(Box::new(pinned(&t)), *n)
            }
            ExprKind::Borrow(place, mutable) => {
                let borrow = format!("{}{}", if *mutable { "&mut " } else { "&" }, expr_source(place));
                self.err(e.span, format!("a borrow can only be an argument, a field, or the value of a `let`; write `let r = {};`, and use `r`", borrow));
                Type::Never
            }
            ExprKind::MethodCall(base, method, args) => self.method_call(e, base, method, args),
            ExprKind::GenericMethod(base, method, targs, args) => {
                let bt = self.place_expr(base);
                self.generic_method(e, &bt, method, targs, args).unwrap_or_else(|| {
                    if !matches!(bt, Type::Never | Type::Open(_) | Type::App(..)) {
                        let hint = self.no_method(base, &bt, method, args);
                        self.err(e.span, format!("type `{}` has no method `{}` with type parameters{}", bt, method, hint));
                    }
                    Type::Never
                })
            }
            ExprKind::Closure(cl) => {
                let ret = if cl.ret == FOUND_LATER { self.leave_open("", &Type::Never) } else { cl.ret.clone() };
                if self.has_ref(&ret) {
                    self.err(cl.span, "a closure cannot return a reference (or a struct that holds one)".to_string());
                }
                self.around.push((self.scopes.len(), e.span));
                self.writes.entry(e.span).or_default();
                self.push_scope();
                for (pname, pty) in &cl.params {
                    self.declare(pname, pty.clone(), false, e.span);
                }
                let saved_ret = std::mem::replace(&mut self.ret, ret.clone());
                let saved_loop = std::mem::replace(&mut self.in_loop, 0);
                self.block(&cl.body);
                if cl.ret == FOUND_LATER && !gives_value(&cl.body) {
                    self.settle(&ret, &Type::Unit, e.span);
                }
                let ret = self.known(&ret);
                if ret != Type::Unit && !always_returns(&cl.body) {
                    self.err(cl.span, format!("closure must return a value of type `{}`", ret));
                }
                self.ret = saved_ret;
                self.in_loop = saved_loop;
                self.pop_scope();
                self.around.pop();
                let sig = Type::Fn(cl.params.iter().map(|(_, t)| t.clone()).collect(), Box::new(ret));
                let frees = crate::ast::free_vars(&cl.body, &cl.params);
                let captured = frees.iter().filter_map(|n| self.lookup(n)).map(|v| v.ty.clone()).collect();
                self.closures.push((sig.clone(), captured));
                // Captures are by value: non-Copy captures move.
                for name in crate::ast::free_vars(&cl.body, &cl.params) {
                    if let Some(v) = self.lookup(&name).cloned() {
                        if !cl.lends && !is_copy(&v.ty) {
                            if self.active_borrow(&name).is_some() {
                                self.err(e.span, format!("cannot move `{}` into a closure while it is borrowed", name));
                            }
                            if let Some(i) = self.lookup_mut(&name) {
                                i.moved = Some(e.span);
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
                sig
            }
            ExprKind::CallValue(callee, args) => {
                // A variable keeps the function: see `Rewrite::Indirect`.
                let ct = if matches!(callee.kind, ExprKind::Var(_)) { self.place_expr(callee) } else { self.expr(callee) };
                match function_of(ct) {
                    Type::Fn(params, ret) => {
                        if params.len() != args.len() {
                            self.err(
                                e.span,
                                format!("function expects {} argument(s), found {}", params.len(), args.len()),
                            );
                        }
                        self.call_args("this function value", None, &params, &ret, args);
                        *ret
                    }
                    Type::Foreign(lang) => self.object_call(e, lang, None, args),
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
            ExprKind::Check(inner, ty) => {
                self.expr(inner);
                ty.clone()
            }
            ExprKind::Cast(inner, ty) => {
                if matches!(ty, Type::Foreign(_)) {
                    let t = self.handed(inner);
                    return self.object_cast(e, &t, ty);
                }
                // Reading the pointer of an `extern type` leaves the value where it is.
                let t = if *ty == Type::Ptr { self.place_expr(inner) } else { self.expr(inner) };
                if matches!(t, Type::Foreign(_)) {
                    return self.object_cast(e, &t, ty);
                }
                let opaque = |t: &Type| matches!(t, Type::Named(n) if self.checked.opaque.contains_key(n));
                if t == Type::Ptr && opaque(ty) || *ty == Type::Ptr && opaque(&t) {
                    return ty.clone();
                }
                if matches!(t, Type::Fn(..)) && self.keeps_function(ty) || matches!(ty, Type::Fn(..)) && self.keeps_function(&t) {
                    return ty.clone();
                }
                if !(t.is_numeric() && ty.is_numeric()) && t != Type::Never {
                    let hint = if let Type::Named(n) = ty { crate::suggest::other_type(n) } else { "" };
                    self.err(e.span, format!("cannot cast `{}` to `{}`{}", t, ty, hint));
                }
                ty.clone()
            }
            ExprKind::TupleLit(items) if items.is_empty() => Type::Unit,
            ExprKind::TupleLit(items) => self.tuple_type(e, items),
            ExprKind::ArrayLit(elems) => {
                if elems.is_empty() {
                    self.err(e.span, "empty array literal needs a type annotation".to_string());
                    return Type::Never;
                }
                let mut elem_ty = Type::Never;
                for el in elems {
                    let t = self.expr(el);
                    if compatible(&t, &elem_ty) {
                        elem_ty = join(&elem_ty, &t);
                    } else {
                        self.err(el.span, format!("array elements differ: `{}` vs `{}`", t, elem_ty));
                    }
                }
                let elem_ty = pinned(&elem_ty);
                elems.iter().for_each(|el| self.adapt(el, &elem_ty));
                Type::Array(Box::new(elem_ty), elems.len())
            }
        }
    }

    /// Checks the arguments of a call to a function or a function value.
    fn call_args(&mut self, name: &str, f: Option<&FnDecl>, params: &[Type], ret: &Type, args: &[Expr]) {
        // Aliasing: a mutable borrow may not overlap another argument.
        let mut lent: Vec<(usize, String)> = Vec::new();
        for (i, a) in args.iter().enumerate() {
            match &a.kind {
                ExprKind::Borrow(place, true) => lent.extend(place.place().map(|p| (i, p))),
                ExprKind::Var(n) if self.lookup(n).is_some_and(|v| matches!(v.ty, Type::Ref(_, true))) => lent.push((i, n.clone())),
                _ => {}
            }
        }
        for (i, place) in &lent {
            for (j, other) in args.iter().enumerate() {
                if j != *i && uses(other, place) {
                    self.err(other.span, also_used(place));
                }
            }
        }
        let mut types = vec![Type::Never; args.len()];
        let before = self.errors.len();
        for (i, a) in args.iter().enumerate() {
            let pt = match params.get(i) {
                Some(t) => t.clone(),
                None => {
                    self.expr(a);
                    continue;
                }
            };
            if self.text_as_bytes(a, &pt, name) {
                types[i] = pt;
                continue;
            }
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
                        if self.lend_temporary(place, *is_mut, inner, &format!("argument {} of `{}`", i + 1, name)) {
                            continue;
                        }
                        self.borrow_place(place, *is_mut, a.span);
                        let place_ty = self.lent_place(place, inner);
                        if !lends(&place_ty, inner) && !self.coerces_to(&place_ty, inner) {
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
                        let declared = self.declared_type(a).map(|t| self.settled(t, &pt, a.span));
                        let ok = match &declared {
                            Some(Type::Ref(ai, am)) => lends(ai, inner) && !(*want_mut && !*am),
                            _ => false,
                        };
                        if !ok {
                            self.not_lent(a, &format!("argument {} of `{}`", i + 1, name), name, &pt, declared.as_ref());
                        }
                    }
                },
                _ => {
                    let a = self.lent_text(a, &pt);
                    if matches!(a.kind, ExprKind::Borrow(..)) {
                        self.err(
                            a.span,
                            format!("argument {} of `{}` is a borrow, but the parameter is not a reference", i + 1, name),
                        );
                        continue;
                    }
                    let at = self.arg_expr(a, &pt);
                    self.unify_arg(&at, &pt, a.span, &format!("argument {} of `{}`", i + 1, name));
                    types[i] = at;
                }
            }
        }
        args.iter().for_each(|a| self.explain(before, a, a));
        self.check_escapes(name, f, params, ret, &args.iter().collect::<Vec<_>>(), &types);
    }

    /// Reports that the argument `a` of `name`, a variable of type `is` if it is one, is not
    /// the reference that is wanted.
    fn not_lent(&mut self, a: &Expr, what: &str, name: &str, want: &Type, is: Option<&Type>) {
        let Type::Ref(inner, want_mut) = want else { return };
        let shown = is.map_or("non-reference".to_string(), Type::to_string);
        let hint = match is {
            Some(Type::Ref(..)) => String::new(),
            _ if **inner == Type::Str => format!("; declare the parameter of `{}` as `str`, which is a view already", name),
            _ if !*want_mut && inner.to_string() == BYTES && self.is_text(a) => format!("; write `&{}.bytes()`", expr_source(a)),
            _ => format!("; write `&{}{}`", if *want_mut { "mut " } else { "" }, expr_source(a)),
        };
        self.err(a.span, format!("{}: expected `{}`, found `{}`{}", what, want, shown, hint));
    }

    fn is_text(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Str(_) => true,
            ExprKind::Var(n) => self.lookup(n).is_some_and(|v| {
                let t = if let Type::Ref(t, _) = &v.ty { t } else { &v.ty };
                matches!(t, Type::Str | Type::String)
            }),
            _ => false,
        }
    }

    /// Whether `a` is text for a function of Rust that wants to look at bytes. It has those, so
    /// nothing is copied.
    fn text_as_bytes(&mut self, a: &Expr, want: &Type, name: &str) -> bool {
        if !matches!(want, Type::Ref(t, false) if matches!(&**t, Type::Named(n) if n == BYTES)) {
            return false;
        }
        match &a.kind {
            ExprKind::Call(n, args) if *n == Lang::Rust.op("bytes") => {
                self.place_expr(if let ExprKind::Borrow(x, _) = &args[0].kind { x } else { &args[0] });
                return true;
            }
            _ => {}
        }
        let text = if let ExprKind::Borrow(x, false) = &a.kind { x } else { a };
        if !self.is_text(text) || !self.decls.get(name).is_some_and(|f| f.is_rust()) {
            return false;
        }
        self.place_expr(text);
        self.rewrites.insert(a as *const Expr as usize, Rewrite::Around(Lang::Rust.op("bytes")));
        true
    }

    /// The argument itself, or the place when `&place` is written where a `str` or a
    /// value that is copied anyway is wanted: these are lent without the `&`, so both
    /// mean the same.
    fn lent_text<'e>(&mut self, a: &'e Expr, param: &Type) -> &'e Expr {
        match &a.kind {
            ExprKind::Borrow(place, false) if is_copy(param) && !matches!(param, Type::Ref(..) | Type::Never | Type::Open(_)) => {
                self.rewrites.insert(a as *const Expr as usize, Rewrite::Lend);
                place
            }
            _ => a,
        }
    }

    /// The type of `place` in `&place`, for a parameter that refers to a `want`.
    fn lent_place(&mut self, place: &Expr, want: &Type) -> Type {
        if self.has_open() {
            self.expect(place, want, true);
        }
        let t = self.place_expr(place);
        self.settled(t, want, place.span)
    }

    /// `len(x)` of a `t`.
    fn length(&mut self, x: &Expr, t: Type) -> Type {
        if self.element(&t).is_some() || matches!(t, Type::Str | Type::String) {
            return Type::I64;
        }
        if t != Type::Never {
            // Also what `for x in m` comes to.
            let hint = self.how_to_visit(&t, x).map_or(String::new(), |how| format!("; {}", how));
            self.err(x.span, format!("len expects an array, Vec or str, found `{}`{}", t, hint));
        }
        Type::Never
    }

    fn call(&mut self, name: &str, args: &[Expr], span: Span) -> Type {
        if let Some((lang, what)) = Lang::of(name) {
            return self.object_builtin(lang, what, args);
        }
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
                    let before = self.errors.len();
                    for (i, a) in args.iter().enumerate() {
                        let at = match payload.get(i) {
                            Some(pt) => self.arg_expr(a, pt),
                            None => self.expr(a),
                        };
                        if let Some(pt) = payload.get(i) {
                            self.unify(&at, pt, a.span, &format!("payload {} of `{}`", i + 1, name));
                        }
                        self.explain(before, a, a);
                    }
                    return Type::Named(enum_name.to_string());
                }
            }
        }
        // A local variable of function type is an indirect call.
        if let Some(Type::Fn(params, ret)) = self.lookup(name).map(|v| function_of(v.ty.clone())) {
            if params.len() != args.len() {
                self.err(span, format!("function expects {} argument(s), found {}", params.len(), args.len()));
            }
            self.call_args(name, None, &params, &ret, args);
            return *ret;
        }
        // Builtins first.
        match name {
            "print" | "println" => {
                let mut types: Vec<Type> = args.iter().map(|a| self.place_expr(a)).collect();
                self.show_objects(args, &mut types);
                self.check_template(name, args, &types);
                self.check_shown(name, args, &types);
                if name == "print" && args.is_empty() {
                    self.err(span, "print needs at least one argument".to_string());
                }
                return Type::Unit;
            }
            "len" => {
                if args.len() != 1 {
                    self.err(span, "len takes one argument".to_string());
                    return Type::Never;
                }
                let t = self.place_expr(&args[0]);
                return self.length(&args[0], t);
            }
            "sqrt" | "floor" | "sin" | "cos" => {
                if args.len() != 1 {
                    self.err(span, format!("{} takes one argument", name));
                    return Type::Never;
                }
                let t = self.expr(&args[0]);
                let t = self.crossed(&args[0], t, &Type::F64);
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
                    let t = self.crossed(a, t, &Type::F64);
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
                let mut types = Vec::new();
                for a in args {
                    let at = self.expr(a);
                    types.push((a, at.clone()));
                    if !(at.is_numeric() || at == Type::Never) {
                        self.err(a.span, format!("{} expects numbers, found `{}`", name, at));
                    }
                    t = join(&t, &at);
                }
                if !t.is_float() {
                    self.same_sign(name, &types.iter().map(|(a, t)| (*a, t)).collect::<Vec<_>>(), span);
                }
                return if t == Type::IntLit { Type::I64 } else { t };
            }
            "hash" | "no_entry" => {
                let [value] = args else {
                    self.err(span, format!("{} takes one argument", name));
                    return Type::Never;
                };
                let t = self.place_expr(value);
                if name == "no_entry" {
                    return Type::Never;
                }
                self.check_hashed(value, &t);
                return Type::I64;
            }
            crate::ast::JOIN | crate::ast::ADD => return self.joined(args),
            crate::ast::SHOW => {
                self.shown(args);
                return Type::String;
            }
            "str_new" => return self.string_builtin(name, args, span, &[], Type::String),
            "str_from" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "str_push" => return self.string_builtin(name, args, span, &[Type::String, Type::Str], Type::String),
            "str_concat" => return self.string_builtin(name, args, span, &[Type::String, Type::String], Type::String),
            "str_slice" | "str_raw_slice" => return self.string_builtin(name, args, span, &[Type::Str, Type::I64, Type::I64], Type::String),
            "str_upper" | "str_lower" | "str_trim" => {
                return self.string_builtin(name, args, span, &[Type::Str], Type::String)
            }
            "str_len" => return self.string_builtin(name, args, span, &[Type::Str], Type::I64),
            "str_byte" => return self.string_builtin(name, args, span, &[Type::Str, Type::I64], Type::U8),
            "str_bytes" => return self.string_builtin(name, args, span, &[Type::Str], bytes_type()),
            "str_positions" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str, Type::I64, Type::I64], positions_type()),
            "str_valid_up_to" => return self.string_builtin(name, args, span, &[Type::Str], Type::I64),
            "str_from_bytes" => return self.string_builtin(name, args, span, &[bytes_type(), Type::I64], Type::String),
            "str_find" if args.len() == 3 => return self.string_builtin(name, args, span, &[Type::Str, Type::Str, Type::I64], Type::I64),
            "str_find" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::I64),
            "str_contains" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::Bool),
            "str_eq" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::Bool),
            "str_parse_int" => return self.string_builtin(name, args, span, &[Type::Str], Type::I64),
            "str_parse_float" => return self.string_builtin(name, args, span, &[Type::Str], Type::F64),
            "int_to_str" => return self.string_builtin(name, args, span, &[Type::I64], Type::String),
            "format" => {
                if args.len() != 2 {
                    let types: Vec<Type> = args.iter().map(|a| self.place_expr(a)).collect();
                    let hint = names::format_call(args.first(), &args[args.len().min(1)..], &types[args.len().min(1)..]);
                    self.err(span, format!("format expects 2 arguments; write `{}`", hint));
                    return Type::String;
                }
                let t0 = self.place_expr(&args[0]);
                self.unify_arg(&t0, &Type::Str, args[0].span, "format template");
                self.check_layouts(&args[0]);
                // As with `println`, what is written in the brackets is only read.
                if let ExprKind::ArrayLit(items) = &args[1].kind {
                    let mut types: Vec<Type> = items.iter().map(|x| self.place_expr(x)).collect();
                    self.show_objects(items, &mut types);
                    if types.iter().all(|t| *t == Type::String) {
                        return Type::String;
                    }
                }
                let t1 = self.place_expr(&args[1]);
                match t1 {
                    Type::Array(el, _) if matches!(*el, Type::String) => {}
                    Type::Never => {}
                    other => {
                        let items: &[Expr] = if let ExprKind::ArrayLit(items) = &args[1].kind { items } else { &args[1..] };
                        let types: Vec<Type> = items.iter().map(|x| self.place_expr(x)).collect();
                        let hint = names::format_call(args.first(), items, &types);
                        self.err(args[1].span, format!("format expects an array of String, found `{}`; write `{}`", other, hint));
                    }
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
            "buffer_empty" => {
                if !args.is_empty() {
                    self.err(span, "buffer_empty takes no arguments".to_string());
                }
                // Fits a buffer of any type.
                return Type::App("Buffer".to_string(), vec![Type::Never]);
            }
            "buffer_filled" | "buffer_grow" | "buffer_len" | "buffer_owns" | "buffer_get" | "buffer_set" => {
                return self.buffer_builtin(name, args, span)
            }
            "port_new" | "port_send" | "port_take" => return self.port_builtin(name, args, span),
            "env" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "spawn" => {
                if let Some(a) = args.first() {
                    if self.borrows_local(a) && !self.spawn_joined {
                        self.err(
                            a.span,
                            "a thread that captures a borrow must be joined in the same block: `let t = spawn(...)`, then `join(t)` or `t.await` with no `return` or `break` between".to_string(),
                        );
                    }
                }
                let t = self.string_builtin(name, args, span, &[Type::Fn(Vec::new(), Box::new(Type::Unit))], Type::Thread);
                if let Some(ExprKind::Var(n)) = args.first().map(|a| &a.kind) {
                    if self.lookup(n).is_some() {
                        let ty = Type::Fn(Vec::new(), Box::new(Type::Unit));
                        self.thread_values.push(ThreadValue { span, what: format!("`{}`", n), ty, within: String::new() });
                    }
                } else if let Some(a) = args.first().filter(|a| !matches!(a.kind, ExprKind::Closure(_))) {
                    let ty = Type::Fn(Vec::new(), Box::new(Type::Unit));
                    self.thread_values.push(ThreadValue { span: a.span, what: "this".to_string(), ty, within: String::new() });
                }
                if let Some(a) = args.first() {
                    self.thread_closure(a);
                }
                return t;
            }
            // The second is `t.await`: see `method_call`.
            "join" | "thread_await" => return self.string_builtin(name, args, span, &[Type::Thread], Type::Unit),
            // For `std::task`, which has the functions to use.
            "task_attempt" => return self.string_builtin(name, args, span, &[Type::Fn(Vec::new(), Box::new(Type::Unit))], Type::String),
            "task_finally" => {
                let f = Type::Fn(Vec::new(), Box::new(Type::Unit));
                return self.string_builtin(name, args, span, &[f.clone(), f], Type::Unit);
            }
            "task_start" => return self.string_builtin(name, args, span, &[Type::Fn(Vec::new(), Box::new(Type::Unit)), Type::Bool], Type::Ptr),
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
            "file_read" if matches!(args.len(), 2..=4) => {
                let params = [Type::Str, Type::I64, Type::I64, Type::Str];
                return self.string_builtin(name, args, span, &params[..args.len()], Type::String);
            }
            "file_read" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "list_dir" => return self.string_builtin(name, args, span, &[Type::Str], Type::String),
            "remove_file" | "is_file" | "is_dir" => return self.string_builtin(name, args, span, &[Type::Str], Type::Bool),
            "file_size" => return self.string_builtin(name, args, span, &[Type::Str], Type::I64),
            "create_dir" => return self.string_builtin(name, args, span, &[Type::Str], Type::Bool),
            "file_append" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::Bool),
            "file_write" => return self.string_builtin(name, args, span, &[Type::Str, Type::Str], Type::Bool),
            "file_exists" => return self.string_builtin(name, args, span, &[Type::Str], Type::Bool),
            "read_line" => return self.string_builtin(name, args, span, &[], Type::String),
            "float_to_str" if args.len() == 2 => return self.string_builtin(name, args, span, &[Type::F64, Type::I64], Type::String),
            "float_to_str" | "float_shortest" => return self.string_builtin(name, args, span, &[Type::F64], Type::String),
            _ => {}
        }

        let sig = self.checked.fns.get(name).cloned();
        match sig {
            None => {
                self.unknown_function(name, args, span);
                Type::Never
            }
            Some(sig) => {
                if sig.params.len() != args.len() {
                    self.err(span, self.wrong_count_for(name, sig.params.len(), args.len()));
                }
                self.call_args(name, self.decls.get(name).copied(), &sig.params, &sig.ret, args);
                if let ([work], true) = (args, port::is_on_thread(name)) {
                    self.on_thread(work);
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
                let elem = self.expr(&args[1]);
                Type::App("Buffer".to_string(), vec![pinned(&elem)])
            }
            "buffer_grow" => {
                if args.len() != 3 {
                    self.err(span, "buffer_grow expects (buffer, count, filler)".to_string());
                    return Type::Never;
                }
                let bt = self.expr(&args[0]);
                let n = self.expr(&args[1]);
                self.unify(&n, &Type::I64, args[1].span, "buffer_grow count");
                let Some(elem) = Self::buffer_elem(&bt) else {
                    self.err(args[0].span, format!("buffer_grow expects a Buffer, found `{}`", bt));
                    return Type::Never;
                };
                // It is copied, so the caller keeps it.
                self.expect(&args[2], &elem, true);
                let x = self.place_expr(&args[2]);
                if self.keeps_borrow(&args[2], &x) {
                    self.err(args[2].span, "cannot store a value that holds a borrow of a local".to_string());
                }
                if elem == Type::Never {
                    // `buffer_empty()` does not say of what.
                    return Type::App("Buffer".to_string(), vec![pinned(&x)]);
                }
                self.unify(&x, &elem, args[2].span, "buffer filler");
                bt
            }
            "buffer_len" | "buffer_owns" | "buffer_get" | "buffer_set" => {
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
                    "buffer_owns" => Type::Bool,
                    "buffer_get" => {
                        let i = self.expr(&args[1]);
                        self.unify(&i, &Type::I64, args[1].span, "buffer index");
                        elem
                    }
                    _ => {
                        let i = self.expr(&args[1]);
                        self.unify(&i, &Type::I64, args[1].span, "buffer index");
                        let v = self.expr_as(&args[2], &elem);
                        if self.keeps_borrow(&args[2], &v) {
                            self.err(args[2].span, "cannot store a value that holds a borrow of a local".to_string());
                        }
                        self.unify(&v, &elem, args[2].span, "buffer value");
                        Type::Unit
                    }
                }
            }
            _ => Type::Never,
        }
    }

    fn string_builtin(&mut self, name: &str, args: &[Expr], span: Span, params: &[Type], ret: Type) -> Type {
        self.builtin = Some((params.to_vec(), ret.clone()));
        if args.len() != params.len() {
            self.err(span, self.wrong_count_for(name, params.len(), args.len()));
        }
        let consumes: &[usize] = match name {
            "str_push" | "join" | "thread_await" => &[0],
            "str_concat" => &[0, 1],
            _ => &[],
        };
        for (i, a) in args.iter().enumerate() {
            let a = params.get(i).map_or(a, |p| self.lent_text(a, p));
            let at = if consumes.contains(&i) { self.expr(a) } else { self.place_expr(a) };
            let at = params.get(i).map_or(at.clone(), |p| self.crossed(a, at, p));
            if name == "int_to_str" && at == Type::U64 {
                continue;
            }
            if let Some(pt) = params.get(i) {
                self.unify_arg(&at, pt, a.span, &format!("argument {} of `{}`", i + 1, name));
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
        variants: &HashMap<&str, &[Type]>,
        scrutinee: &Expr,
        scrutinee_ty: &Type,
        covered: &mut HashSet<String>,
        seen_literals: &mut HashSet<String>,
        has_wildcard: &mut bool,
        arm: &MatchArm,
    ) -> Vec<(String, Type)> {
        let arm_span = arm.span;
        // Whether every value with this shape ends in this arm.
        let takes_all = arm.guard().is_none();
        match pat {
            Pattern::Wildcard => {
                *has_wildcard |= takes_all;
                Vec::new()
            }
            Pattern::Lit(lit) => {
                if enum_name.is_some() {
                    self.err(arm_span, "a literal pattern cannot match an enum".to_string());
                }
                let key = expr_source(lit);
                let known = if takes_all { !seen_literals.insert(key.clone()) } else { seen_literals.contains(&key) };
                if known {
                    self.err(arm_span, format!("duplicate match arm for `{}`", key));
                }
                let lt = self.expr(lit);
                whole(lit).into_iter().for_each(|n| self.check_literal_range(n, scrutinee_ty, lit.span));
                if !lends(&lt, scrutinee_ty) && !lends(scrutinee_ty, &lt) {
                    self.err(lit.span, format!("match pattern: expected `{}`, found `{}`", scrutinee_ty, lt));
                }
                Vec::new()
            }
            Pattern::Variant { enum_name: penum, variant, parts } => {
                let bindings: Vec<&str> = parts.iter().filter_map(Pattern::plain_name).collect();
                // What failed to check, or is not known yet, says nothing about patterns.
                if *scrutinee_ty == Type::Never {
                    *has_wildcard = true;
                    return bindings.iter().filter(|b| **b != "_").map(|b| (b.to_string(), Type::Never)).collect();
                }
                if enum_name.is_none() {
                    self.err(arm_span, format!("variant pattern `{}::{}` needs an enum value", penum, variant));
                }
                // A generic enum's variants are patterns on its
                // specialization: Maybe::Yes on Maybe<i64>.
                let en = enum_name.clone().unwrap_or_default();
                let is_of = |en: &str| en == *penum || en.starts_with(&format!("{}<", penum));
                if !en.is_empty() && !is_of(&en) {
                    let of = expr_source(scrutinee);
                    let inside = self.inside(scrutinee_ty).is_some_and(|(inner, _)| is_of(&inner.to_string()));
                    let hint = if inside { format!("; write `{}?`, or `{}.unwrap()`, for the one in it", of, of) } else { String::new() };
                    self.err(arm_span, format!("pattern for enum `{}` used on a value of `{}`{}", penum, en, hint));
                    // Nothing more can be said about this `match`.
                    *has_wildcard = true;
                    return bindings.iter().filter(|b| **b != "_").map(|b| (b.to_string(), Type::Never)).collect();
                }
                let mut out = Vec::new();
                match variants.get(variant.as_str()) {
                    Some(payload) => {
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
                        for (b, t) in bindings.iter().zip(payload.iter()).filter(|(b, _)| **b != "_") {
                            out.push((b.to_string(), t.clone()));
                        }
                    }
                    None => self.err(arm_span, format!("enum `{}` has no variant `{}`", penum, variant)),
                }
                if if takes_all { !covered.insert(variant.clone()) } else { covered.contains(variant) } {
                    self.err(arm_span, format!("duplicate match arm for `{}`", variant));
                }
                out
            }
            Pattern::Or(alts) => {
                let mut agreed: Option<Vec<(String, Type)>> = None;
                for alt in alts {
                    let bindings = self.check_pattern(
                        alt,
                        enum_name,
                        variants,
                        scrutinee,
                        scrutinee_ty,
                        covered,
                        seen_literals,
                        has_wildcard,
                        arm,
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
            // `shape` looks at these.
            Pattern::Range { .. } | Pattern::Name(..) | Pattern::Struct { .. } | Pattern::Tuple(_) => Vec::new(),
        }
    }

    fn method_call(&mut self, e: &Expr, base: &Expr, method: &str, args: &[Expr]) -> Type {
        let span = e.span;
        let bt = self.place_expr(base);
        if let Type::Foreign(lang) = bt {
            return self.object_call(e, lang, Some(method), args);
        }
        if bt == Type::Thread && method == "await" && args.is_empty() {
            self.ops.insert(e as *const Expr as usize, "thread_await".to_string());
            return Type::Unit;
        }
        if let (Type::App(b, ts), true) = (&bt, unexpanded(&bt)) {
            return self.open_method(b, ts, method, args);
        }
        if let Type::Dyn(trait_name) = &bt {
            let sigs = self.checked.traits.get(trait_name).cloned().unwrap_or_default();
            let sig = match sigs.iter().find(|m| m.name == method) {
                Some(s) => s.clone(),
                None => {
                    let hint = names::of_trait(method, &sigs);
                    self.err(span, format!("trait `{}` has no method `{}`{}", trait_name, method, hint));
                    return Type::Never;
                }
            };
            self.methods.insert(e as *const Expr as usize, format!("{}::{}", trait_name, method));
            match sig.self_mut {
                Some(true) => {
                    if root_name(base).is_none() {
                        self.err(span, "a `&mut self` method needs a variable as its receiver".to_string());
                    }
                    self.require_mutable_root(base);
                }
                Some(false) => {}
                None => self.give_receiver(base),
            }
            if sig.params.len() != args.len() {
                self.err(
                    span,
                    format!("`{}::{}({})` expects {} argument(s), found {}", trait_name, method, "", sig.params.len(), args.len()),
                );
            }
            let types = self.method_args(method, base, sig.self_mut == Some(true), &sig.params, args);
            // The implementation is unknown, but its `self` could store things.
            let mut params = sig.params.clone();
            if sig.self_mut == Some(true) {
                params.push(Type::Ref(Box::new(bt.clone()), true));
            }
            self.check_escapes(method, None, &params, &sig.ret, &args.iter().collect::<Vec<_>>(), &types);
            return sig.ret.clone();
        }
        if method == "clone" && !matches!(bt, Type::String | Type::Str | Type::Never) && !self.checked.fns.contains_key(&format!("{}::clone", bt)) && self.uncopied(&bt.to_string(), method).is_none() {
            if !args.is_empty() {
                self.err(span, format!("`clone` expects 0 argument(s), found {}", args.len()));
            }
            if self.has_single_owner(&bt) {
                let who = self.who_knows(&bt);
                let how = if who == "C" { "lend it with `&`, or say in its `extern type` which C function adds an owner, `clone: NAME`".to_string() } else if matches!(&bt, Type::Named(n) if self.checked.opaque.contains_key(n)) { format!("lend it with `&`, or give it the method: `extern rust fn clone(&self) -> {bt} {{ Clone::clone(self) }}`") } else { "lend it with `&`, or make a new one from its parts".to_string() };
                self.err(span, format!("`{}` cannot be cloned: only {} knows what is in it; {}", bt, who, how));
                // As it is, so that the error is there again when other methods have changed.
                return bt;
            } else if type_contains(&bt, &self.checked.structs, &self.checked.enums, &|t| matches!(t, Type::App(..) | Type::Fn(..) | Type::Dyn(_))) {
                let how = if indexable_elem(&bt, &self.checked.structs).is_some() { "`v.slice(0, len(v))` makes a new `Vec`" } else { "make a new value from its parts" };
                self.err(span, format!("`{}` cannot be cloned: the copy would share the elements of a `Vec` or `Buffer` with it; {}", bt, how));
            }
            // Reading anything but a variable gives a copy as it is.
            let moves = matches!(&base.kind, ExprKind::Var(n) if self.lookup(n).is_some_and(|v| !matches!(v.ty, Type::Ref(..))));
            self.infers.string_methods.insert(base as *const Expr as usize, if moves { COPY_VAR } else { COPY });
            return bt;
        }
        let type_name = match &bt {
            Type::Named(n) => n.clone(),
            // String methods also apply to borrowed str literals.
            Type::String | Type::Str => "String".to_string(),
            Type::Never => String::new(),
            other => {
                let hint = self.no_method(base, other, method, args);
                self.err(span, format!("type `{}` has no methods{}", other, hint));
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
        if let (true, Type::App(of, _)) = (method == "unwrap" && args.is_empty(), &unnamed(&bt, self.registry)) {
            // Written out, so that an error has the place of the call: see `apply_unwrap`.
            if is_std_enum(of, "Maybe") || is_std_enum(of, "Result") {
                self.record(span, vec![unnamed(&bt, self.registry)]);
            }
        }
        let sig = match self.checked.fns.get(&fn_name).cloned().or_else(|| self.uncopied(&type_name, method)) {
            Some(s) => s,
            None => {
                if let (Type::String | Type::Str, Some((name, mut params, ret))) = (&bt, string_method(method)) {
                    if name == "str_find" && args.len() == 2 {
                        params.push(Type::I64);
                    }
                    for (i, a) in args.iter().enumerate() {
                        let a = params.get(i).map_or(a, |p| self.lent_text(a, p));
                        let t = self.place_expr(a);
                        if let Some(p) = params.get(i) {
                            self.unify_arg(&t, p, a.span, &format!("argument {} of `{}`", i + 1, method));
                        }
                    }
                    if args.len() == params.len() {
                        self.infers.string_methods.insert(base as *const Expr as usize, name);
                    } else {
                        // It stays a method, so that the error is the same when others have changed.
                        self.err(span, self.wrong_count_of(&bt, method, method, params.len(), args.len()));
                    }
                    return ret;
                }
                if let Some(t) = self.generic_method(e, &bt, method, &[], args) {
                    return t;
                }
                let hint = self.no_method(base, &bt, method, args);
                self.err(span, format!("type `{}` has no method `{}`{}", type_name, method, hint));
                for a in args {
                    self.expr(a);
                }
                return Type::Never;
            }
        };
        // Some expressions are looked at twice.
        if self.registry.copies.made.contains(&fn_name) && self.infers.calls.last().is_none_or(|(n, at)| *at != span || *n != fn_name) {
            self.infers.calls.push((fn_name.clone(), span));
        }
        // A `str` is an immutable borrowed view: it can only be used with
        // `&self` methods. A by-value `self` would try to own/free the view,
        // and `&mut self` would mutate a temporary instead of the source.
        self.methods.insert(e as *const Expr as usize, fn_name.clone());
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
        if !matches!(sig.params.first(), Some(Type::Ref(_, true))) {
            self.steady.insert(base as *const Expr as usize);
        }
        // Receiver: by value moves, `&self` reads, `&mut self` needs a mutable place.
        match sig.params.first() {
            Some(Type::Ref(of, true)) => {
                // What a function of C or Rust gives is a handle: `builder().name("x")` changes
                // the thing behind it.
                let handle = matches!(&**of, Type::Named(n) if self.checked.opaque.contains_key(n));
                if root_name(base).is_some() {
                    self.require_mutable_root(base);
                } else if !handle {
                    self.err(span, "a `&mut self` method needs a variable as its receiver".to_string());
                }
            }
            Some(Type::Ref(_, false)) => {}
            _ => self.give_receiver(base),
        }
        if sig.params.len() != args.len() + 1 {
            self.err(span, self.wrong_count_of(&bt, method, &fn_name, sig.params.len() - 1, args.len()));
        }
        // An element of a `Vec` cannot be lent for that long: another handle may lead to it.
        if fn_name == "String::lines" && self.looped == e as *const Expr as usize && (base.path().is_some() || !is_place_expr(base)) {
            let lent = bt == Type::String && base.path().is_some();
            self.infers.string_methods.insert(base as *const Expr as usize, if lent { LINES_LENT } else { LINES });
        }
        let mut types = vec![bt];
        let by_mut = matches!(sig.params.first(), Some(Type::Ref(_, true)));
        types.extend(self.method_args(&fn_name, base, by_mut, sig.params.get(1..).unwrap_or(&[]), args));
        let all: Vec<&Expr> = std::iter::once(base).chain(args).collect();
        self.check_escapes(&fn_name, self.decls.get(&fn_name).copied(), &sig.params, &sig.ret, &all, &types);
        sig.ret
    }

    /// `base` goes to a method that takes `self`. A look at it as a place has taken the
    /// value of anything else already.
    fn give_receiver(&mut self, base: &Expr) {
        if is_place_expr(base) {
            self.expr(base);
        }
    }

    /// Checks the arguments of a method call, without the receiver `base`, and
    /// gives the types of those passed by value.
    fn method_args(&mut self, fn_name: &str, base: &Expr, by_mut: bool, params: &[Type], args: &[Expr]) -> Vec<Type> {
        // A mutable borrow may not overlap another reference in the same call.
        let mut seen: Vec<(String, bool)> = base.place().map(|p| (p, by_mut)).into_iter().collect();
        for a in args {
            let borrowed = match &a.kind {
                ExprKind::Borrow(place, m) => place.place().map(|p| (p, *m)),
                ExprKind::Var(n) => match self.lookup(n).map(|v| &v.ty) {
                    Some(Type::Ref(_, m)) => Some((n.clone(), *m)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((place, m)) = borrowed {
                if seen.iter().any(|(p, sm)| overlap(p, &place) && (m || *sm)) {
                    self.err(a.span, also_used(&place));
                }
                seen.push((place, m));
            }
        }
        let mut types = vec![Type::Never; args.len()];
        let before = self.errors.len();
        for (i, a) in args.iter().enumerate() {
            let pt = match params.get(i) {
                Some(t) => t.clone(),
                None => {
                    self.expr(a);
                    continue;
                }
            };
            if self.text_as_bytes(a, &pt, fn_name) {
                types[i] = pt;
                continue;
            }
            match &pt {
                Type::Ref(inner, want_mut) => match &a.kind {
                    ExprKind::Borrow(place, is_mut) => {
                        if *want_mut && !*is_mut {
                            self.err(a.span, format!("argument {} of `{}`: expected `&mut {}`", i + 1, fn_name, inner));
                        }
                        if self.lend_temporary(place, *is_mut, inner, &format!("argument {} of `{}`", i + 1, fn_name)) {
                            continue;
                        }
                        self.borrow_place(place, *is_mut, a.span);
                        let place_ty = self.lent_place(place, inner);
                        if !lends(&place_ty, inner) && !self.coerces_to(&place_ty, inner) {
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
                        let declared = self.declared_type(a).map(|t| self.settled(t, &pt, a.span));
                        let ok = match &declared {
                            Some(Type::Ref(ai, am)) => lends(ai, inner) && !(*want_mut && !*am),
                            _ => false,
                        };
                        if !ok {
                            self.not_lent(a, &format!("argument {} of `{}`", i + 1, fn_name), fn_name, &pt, declared.as_ref());
                        }
                    }
                },
                _ => {
                    let a = self.lent_text(a, &pt);
                    if matches!(a.kind, ExprKind::Borrow(..)) {
                        self.err(a.span, format!("argument {} of `{}` is a borrow, but the parameter is not a reference", i + 1, fn_name));
                        continue;
                    }
                    let at = self.arg_expr(a, &pt);
                    // Text lent as `str` is not copied, so the method must not be
                    // able to change or free it.
                    if let (true, Type::String, Type::Str, Some(own), Some(other)) = (by_mut, &at, &pt, base.place(), a.place()) {
                        if overlap(&own, &other) {
                            self.err(a.span, format!("{}; pass a copy: `{}.clone()`", also_used(&own), expr_source(a)));
                        }
                    }
                    self.unify_arg(&at, &pt, a.span, &format!("argument {} of `{}`", i + 1, fn_name));
                    types[i] = at;
                }
            }
        }
        for a in args {
            self.explain(before, a, base);
            self.explain(before, a, a);
        }
        types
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

    /// `unify` for a call argument, where a `String` may be lent as `str`:
    /// the callee only reads it (see `check_escapes`).
    fn unify_arg(&mut self, actual: &Type, expected: &Type, span: Span, what: &str) {
        let known = self.settle(actual, expected, span);
        let (actual, expected) = known.as_ref().map_or((actual, expected), |(a, b)| (a, b));
        if !lends(actual, expected) || actual == expected || *actual == Type::IntLit {
            self.unify(actual, expected, span, what);
        }
    }

    fn unify(&mut self, actual: &Type, expected: &Type, span: Span, what: impl std::fmt::Display) {
        let known = self.settle(actual, expected, span);
        let (actual, expected) = known.as_ref().map_or((actual, expected), |(a, b)| (a, b));
        if let Type::Dyn(t) = expected {
            if !self.checked.traits.contains_key(t) && *actual != Type::Never {
                self.err(span, format!("unknown trait `{}`", t));
            }
        }
        if let (Type::U64, Some(v)) = (actual, self.literal_at.get(&span).copied()) {
            // `as` would make another number of it.
            if expected.is_integer() && *expected != Type::U64 {
                return self.check_literal_range(v, expected, span);
            }
        }
        if !compatible(actual, expected) && !self.coerces_to(actual, expected) {
            let hint = match (actual, expected) {
                (Type::String, Type::Str) => "; a `str` cannot own text, declare it as `String`",
                (Type::Str, Type::String) => "; use `str_from(...)`",
                (a, Type::Str | Type::String) if a.is_float() => "; use `float_to_str(...)`",
                (a, Type::Str | Type::String) if a.is_numeric() => "; use `int_to_str(...)`",
                (Type::Str | Type::String, b) if b.is_integer() => "; use `str_parse_int(...)`",
                (Type::Str | Type::String, b) if b.is_float() => "; use `str_parse_float(...)`",
                (a, b) if a.is_numeric() && b.is_numeric() => &format!("; convert with `as {}`", b),
                _ => "",
            };
            self.err(span, format!("{}: expected `{}`, found `{}`{}", what, expected, actual, hint));
        }
        if *actual == Type::IntLit {
            if let Some(v) = self.literal_at.get(&span).copied() {
                self.check_literal_range(v, expected, span);
            }
        }
    }

    /// The bits of a `u64` and of a signed number mean different things, and no type
    /// has every value of both.
    fn same_sign(&mut self, what: &str, args: &[(&Expr, &Type)], span: Span) {
        let signed = |(a, t): &(&Expr, &Type)| match t {
            Type::IntLit => literal_int(a).is_some_and(|n| n < 0),
            t => int_type_range(t).is_some_and(|(lo, _)| lo < 0),
        };
        if args.iter().any(|(_, t)| **t == Type::U64) && args.iter().any(signed) {
            self.err(span, format!("`{}` cannot mix `u64` and a signed integer; convert one of them with `as`", what));
        }
    }

    /// Rejects an integer literal that does not fit the target type.
    fn check_literal_range(&mut self, value: i128, expected: &Type, span: Span) {
        let Some((lo, hi)) = int_type_range(expected) else { return };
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
            let outer = std::mem::replace(&mut self.spawn_joined, joined_later(s, &b.stmts[i + 1..]));
            self.stmt(s);
            self.spawn_joined = outer;
        }
        self.pop_scope();
    }

    /// The type an assignment target holds, without checking the target.
    fn assigned_type(&self, target: &Expr) -> Option<Type> {
        let t = match &target.kind {
            ExprKind::Var(n) if self.has_open() => self.known(&self.lookup(n)?.ty),
            ExprKind::Var(n) => self.lookup(n)?.ty.clone(),
            ExprKind::Index(base, _) => self.element(&self.assigned_type(base)?)?,
            ExprKind::Field(base, field) => match self.assigned_type(base)? {
                Type::Named(n) => self.checked.structs.get(&n)?.iter().find(|(f, _)| f == field)?.1.clone(),
                Type::Tuple(items) => items.get(field.parse::<usize>().ok()?)?.clone(),
                Type::App(b, ts) => self.open_field(&b, &ts, field),
                _ => return None,
            },
            _ => return None,
        };
        Some(match t {
            Type::Ref(inner, _) => *inner,
            t => t,
        })
    }

    /// Whether `e` reads a place, call or operation of type `f32`.
    fn is_f32(&self, e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Cast(_, t) => *t == Type::F32,
            ExprKind::Unary(_, x) => self.is_f32(x),
            ExprKind::Binary(op, a, b) => {
                matches!(op, BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem)
                    && (self.is_f32(a) || self.is_f32(b))
                    && [a, b].into_iter().all(|x| self.is_f32(x) || is_float_literal(x) || literal_int(x).is_some())
            }
            ExprKind::Call(name, _) => self.checked.fns.get(name).is_some_and(|s| s.ret == Type::F32),
            _ => self.assigned_type(e) == Some(Type::F32),
        }
    }

    fn stmt(&mut self, s: &Stmt) -> bool {
        // returns whether this statement always transfers control (return/break/continue)
        match &s.kind {
            StmtKind::Let { name, ty, mutable, init } => {
                // `let P { a, .. } = e;`: the names get their parts in what follows.
                let whole = init;
                let pattern = crate::ast::let_pattern(name, init).filter(|(_, arm)| arm.body.stmts.is_empty());
                let init = pattern.map_or(init, |(e, _)| e);
                if let (None, Some(_), ExprKind::Value(b)) = (pattern, crate::ast::let_pattern(name, init), &init.kind) {
                    self.certain = b.stmts.last().map_or(0, |s| s as *const Stmt as usize);
                }
                if name == foreign::LOOP {
                    self.looped = init as *const Expr as usize;
                }
                let mut borrow_of: Option<(String, bool)> = None;
                let mut origin = None;
                let view = self.view_call(init);
                let outer = self.view_site;
                if view { self.view_site = init as *const Expr as usize; }
                let it = match &init.kind {
                    ExprKind::Borrow(place, m) => {
                        self.borrow_place(place, *m, s.span);
                        if let Some(root) = root_name(place) {
                            borrow_of = Some((root.to_string(), *m));
                        }
                        let t = self.place_expr(place);
                        self.lasting_place(place);
                        origin = self.shared_origin(init).map(|(o, _)| o);
                        Type::Ref(Box::new(t), *m)
                    }
                    _ => match ty {
                        Some(declared) => self.expr_as(init, declared),
                        None => {
                            let t = self.open_expr(init);
                            self.loop_over(name, init, t)
                        }
                    },
                };
                self.view_site = outer;
                if view {
                    origin = self.shared_origin(init).map(|(o, _)| o);
                    if origin.is_none() { self.err(init.span, "a returned borrow needs a stable shared origin; borrow a named local or its record field"); }
                }
                let source = origin.as_ref().map(|o| o.root.clone());
                let before = self.errors.len();
                let mut final_ty = match ty {
                    Some(declared) => {
                        self.unify(&it, declared, init.span, &format!("`let {}`", name));
                        declared.clone()
                    }
                    None => pinned(&it),
                };
                self.explain(before, init, init);
                if let Some((_, arm)) = pattern {
                    if self.takes_apart(arm, init, &final_ty) {
                        self.rewrites.insert(whole as *const Expr as usize, Rewrite::Matched);
                    } else {
                        // What is wrong with the pattern has been said.
                        final_ty = Type::Never;
                    }
                }
                self.locals.lets.insert(s as *const Stmt as usize, final_ty.clone());
                let borrows = self.has_ref(&final_ty) || self.keeps_borrow(init, &final_ty);
                let shows = self.shows_text(init);
                let veils = self.may_borrow(&final_ty) && self.veils_text(init, Some(&final_ty));
                let decided = if ty.is_none() { self.decided(init) } else { None };
                self.declare(name, final_ty, *mutable, s.span);
                if let Some(v) = self.lookup_mut(name) {
                    v.origin = origin;
                    v.borrows = borrows;
                    v.shows &= shows;
                    v.veils = veils;
                    v.decided = decided;
                }
                if let Some((root, m)) = borrow_of {
                    self.add_borrow(&root, m, Some(name.clone()));
                    if let Some(source) = source.filter(|source| *source != root) {
                        self.add_borrow(&source, false, Some(name.clone()));
                    }
                } else if let Some(source) = source {
                    self.add_borrow(&source, false, Some(name.clone()));
                }
                false
            }
            StmtKind::Assign { target, value } if self.foreign && self.object_assign(target, value) => false,
            StmtKind::Assign { target, value } => {
                if let Some(want) = self.assigned_type(target) {
                    self.expect(value, &want, true);
                }
                let before = self.errors.len();
                let vt = self.expr(value);
                if vt == Type::String && self.errors.len() == before && self.appends(target, value) {
                    self.rewrites.insert(value as *const Expr as usize, Rewrite::Appended);
                }
                if self.keeps_borrow(value, &vt) {
                    self.err(
                        value.span,
                        "cannot assign a value that holds a borrow of a local: it could outlive it; bind it with `let`".to_string(),
                    );
                }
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
                                        i.moved = None;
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
                        match self.element(&bt) {
                            Some(elem) => {
                                if !it.is_integer() && it != Type::Never {
                                    self.err(idx.span, "array index must be an integer".to_string());
                                }
                                self.unify(&vt, &elem, value.span, "assignment");
                            }
                            None if bt == Type::Never => {}
                            None => {
                                let hint = if self.is_map(&bt) {
                                    format!("; write `{}.insert({}, {});`", expr_source(base), expr_source(idx), expr_source(value))
                                } else {
                                    String::new()
                                };
                                self.err(target.span, format!("cannot index `{}`{}", bt, hint));
                            }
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
                            Type::Tuple(items) => match field.parse::<usize>().ok().and_then(|i| items.get(i)) {
                                Some(t) => t.clone(),
                                None => {
                                    self.err(target.span, format!("tuple has no field `{}`", field));
                                    Type::Never
                                }
                            },
                            Type::Never => Type::Never,
                            Type::App(b, ts) if unexpanded(&bt) => self.open_field(b, ts, field),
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
                self.explain(before, value, target);
                self.explain(before, value, value);
                false
            }
            StmtKind::Expr(e) => {
                self.expr(e);
                false
            }
            StmtKind::Give(e) => {
                self.give(e);
                false
            }
            StmtKind::Return(v) => {
                let ret = self.ret.clone();
                let (t, span) = match v {
                    Some(e) if matches!(ret, Type::Ref(_, false)) && self.around.is_empty()
                        && self.decls.get(&self.fn_name).is_some_and(|f| origin::signature(f)) => {
                        let outer = self.view_site;
                        self.view_site = e as *const Expr as usize;
                        let t = match &e.kind {
                            ExprKind::Borrow(place, false) => {
                                self.borrow_place(place, false, e.span);
                                Type::Ref(Box::new(self.place_expr(place)), false)
                            }
                            _ => self.expr(e),
                        };
                        self.view_site = outer;
                        if !self.shared_origin(e).is_some_and(|(o, t)| o.parameter && Type::Ref(Box::new(t), false) == ret) {
                            self.err(e.span, "returned borrow must originate in the shared parameter; return its address, an inline record field, or forward a shared view");
                        }
                        (t, e.span)
                    }
                    Some(e) => {
                        let t = self.expr_as(e, &ret);
                        if self.keeps_borrow(e, &t) {
                            let task = self.task_hint(&t);
                            self.err(e.span, format!("cannot return a value that holds a borrow of a local{}", task));
                        }
                        (t, e.span)
                    }
                    None => (Type::Unit, s.span),
                };
                let before = self.errors.len();
                self.unify(&t, &ret, span, "return");
                if let Some(e) = v {
                    self.explain(before, e, e);
                }
                true
            }
            StmtKind::If { cond, then_block, else_block } => {
                let ct = self.condition(cond);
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
                    let mut merged = after_then;
                    absorb_moves(&mut merged, &after_else);
                    merged
                };
                then_returns && else_returns
            }
            StmtKind::While { cond, invariants, body, .. } => {
                let entry = self.scopes.clone();
                let after_cond = self.loop_pass(cond, invariants, body);
                let (breaks, continues) = self.loop_exits.pop().unwrap_or_default();
                let mut head = entry.clone();
                if !always_returns(body) {
                    absorb_moves(&mut head, &self.scopes);
                }
                for c in &continues {
                    absorb_moves(&mut head, c);
                }
                // Whatever one iteration moves is gone for the next: check the
                // loop again from there, for uses of moved values only.
                if any_newly_moved(&entry, &head) {
                    let first = self.errors.len();
                    self.scopes = head.clone();
                    self.loop_pass(cond, invariants, body);
                    self.loop_exits.pop();
                    for err in self.errors.split_off(first) {
                        let new = !self.errors.iter().any(|o| o.span == err.span && o.msg == err.msg);
                        if new && err.msg.starts_with("use of moved value") {
                            let msg = err.msg.replacen("; ", ": an earlier iteration of the loop moved it; ", 1);
                            self.errors.push(CheckError { msg, ..err });
                        }
                    }
                }
                let mut after = head;
                absorb_moves(&mut after, &after_cond);
                for b in &breaks {
                    absorb_moves(&mut after, b);
                }
                self.scopes = after;
                false
            }
            StmtKind::Break | StmtKind::Continue => {
                if self.in_loop == 0 {
                    self.err(s.span, "`break`/`continue` outside of a loop".to_string());
                }
                let scopes = self.scopes.clone();
                if let Some((breaks, continues)) = self.loop_exits.last_mut() {
                    if matches!(s.kind, StmtKind::Break) { breaks } else { continues }.push(scopes);
                }
                true
            }
            StmtKind::Block(b) => {
                self.block(b);
                always_returns(b)
            }
            StmtKind::Guard(e) => {
                self.guard(e);
                false
            }
            StmtKind::Match { scrutinee, arms } => {
                let kept = match &scrutinee.kind {
                    ExprKind::Var(n) if self.lookup(n).is_some_and(|v| v.moved.is_none()) => Some(n),
                    _ => None,
                };
                let st = self.expr(scrutinee);
                // Enum matches are checked per variant; scalar matches need a
                // `_` arm to be exhaustive.
                let open = match &st {
                    Type::App(b, ts) => self.open_variants(b, ts),
                    _ => None,
                };
                let st = if let Type::Foreign(lang) = st {
                    self.err(scrutinee.span, format!("a value of {} needs a type to match on; write `let x: i64 = {};`, or `Maybe<i64>` when it can be nothing", lang.name(), expr_source(scrutinee)));
                    Type::Never
                } else {
                    st
                };
                // Where a `switch` cannot tell the arms apart, all are looked at together.
                let in_let = self.certain == s as *const Stmt as usize;
                let flat = !in_let && !self.has_parts(&st) && arms.iter().all(|a| a.pattern.is_flat());
                let enum_name = match &st {
                    _ if !flat => None,
                    _ if open.is_some() => Some(st.to_string()),
                    Type::Named(n) if self.checked.enums.contains_key(n) => Some(n.clone()),
                    Type::Never => None,
                    other if other.is_integer() || *other == Type::Bool || *other == Type::Str || *other == Type::String => None,
                    other => {
                        self.err(scrutinee.span, format!("cannot match on `{}`", other));
                        None
                    }
                };
                let known = || enum_name.as_ref().and_then(|n| self.checked.enums.get(n)).cloned();
                let variants = open.or_else(known).unwrap_or_default();
                let by_name = variants.iter().rev().map(|(v, payload)| (v.as_str(), payload.as_slice())).collect();
                let mut seen_literals = HashSet::new();
                let mut covered = HashSet::new();
                let mut has_wildcard = false;
                let mut all_return = !arms.is_empty();
                // Only one arm runs, so each starts from the same moves.
                let before = self.scopes.clone();
                let mut after: Option<Scopes> = None;
                let from_borrow = self.borrows_local(scrutinee);
                let mut fits = !flat;
                for arm in arms {
                    self.scopes = before.clone();
                    self.push_scope();
                    let bindings = if flat {
                        self.check_pattern(
                            &arm.pattern,
                            &enum_name,
                            &by_name,
                            scrutinee,
                            &st,
                            &mut covered,
                            &mut seen_literals,
                            &mut has_wildcard,
                            arm,
                        )
                    } else {
                        let (mut names, errors) = (Vec::new(), self.errors.len());
                        self.shape(&arm.pattern, &st, Some(scrutinee), arm.span, &mut names);
                        fits &= self.errors.len() == errors;
                        names
                    };
                    // An arm that takes nothing out leaves the value where it is.
                    if let Some(name) = kept.filter(|n| bindings.is_empty() && self.lookup(n).is_some_and(|v| v.moved.is_some())) {
                        self.lookup_mut(name).unwrap().moved = None;
                    }
                    for (b, t) in bindings {
                        self.locals.arms.insert((arm as *const MatchArm as usize, b.clone()), t.clone());
                        let borrows = from_borrow && self.may_borrow(&t);
                        self.declare(&b, t, false, arm.span);
                        if let Some(v) = self.lookup_mut(&b) {
                            v.borrows = borrows;
                        }
                    }
                    self.block(&arm.body);
                    self.pop_scope();
                    if !always_returns(&arm.body) {
                        all_return = false;
                        match &mut after {
                            Some(m) => absorb_moves(m, &self.scopes),
                            None => after = Some(self.scopes.clone()),
                        }
                    }
                }
                self.scopes = after.unwrap_or(before);
                if fits && st != Type::Never {
                    self.cases(arms, &st, s.span, in_let);
                } else if flat && !has_wildcard {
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
                                && seen_literals.contains("true")
                                && seen_literals.contains("false");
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

    /// Checks one iteration of a loop, leaving `self.scopes` as they are after
    /// the body and pushing the loop's exits. Returns the scopes after `cond`.
    fn loop_pass(&mut self, cond: &Expr, invariants: &[Expr], body: &Block) -> Scopes {
        let ct = self.condition(cond);
        if ct != Type::Bool && ct != Type::Never {
            self.err(cond.span, format!("`while` condition must be bool, found `{}`", ct));
        }
        for inv in invariants {
            self.plain(inv, "a loop invariant");
            let it = self.expr(inv);
            if it != Type::Bool && it != Type::Never {
                self.err(inv.span, format!("loop invariant must be bool, found `{}`", it));
            }
        }
        let after_cond = self.scopes.clone();
        self.loop_exits.push(Default::default());
        self.in_loop += 1;
        self.block(body);
        self.in_loop -= 1;
        after_cond
    }

    /// Contracts are conditions, not code.
    fn plain(&mut self, e: &Expr, what: &str) {
        if let Some(b) = e.values().first() {
            self.err(b.span, format!("{} cannot contain statements; use a function that returns the value", what));
        }
    }

    /// Checks `&value` as an argument, where `value` is not a variable or part
    /// of one: it is kept until the statement ends. False for a real place.
    fn lend_temporary(&mut self, value: &Expr, mutable: bool, want: &Type, what: &str) -> bool {
        // A name may also be an enum variant or a function.
        if root_name(value).is_some_and(|n| self.lookup(n).is_some() || self.checked.consts.contains_key(n)) {
            return false;
        }
        if mutable {
            self.err(value.span, "cannot lend a temporary value as `&mut`: the change would be lost; bind it to a variable first".to_string());
        }
        self.expect(value, want, true);
        let t = match value.kind {
            ExprKind::Field(..) | ExprKind::Index(..) => self.place_expr(value),
            _ => self.expr(value),
        };
        self.unify_arg(&t, want, value.span, what);
        true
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

    /// Rejects a borrow that would outlive the statement when `place`, already
    /// checked, can go away before that: in the storage of a `Vec`, or a variant.
    fn lasting_place(&mut self, place: &Expr) {
        let mut e = place;
        loop {
            match &e.kind {
                ExprKind::Index(b, _) if !self.vec_reads.contains(&(e as *const Expr as usize)) => e = b,
                ExprKind::Field(b, _) => e = b,
                ExprKind::Index(..) => {
                    self.err(place.span, "a borrow of a `Vec` element cannot be kept in a variable; pass it to a call, or use the element directly: `v[i].x = 1`".to_string());
                    return;
                }
                ExprKind::Var(n) if self.lookup(n).is_none() && !self.checked.consts.contains_key(n) => {
                    self.err(place.span, "cannot borrow a temporary value; bind it to a variable first".to_string());
                    return;
                }
                _ => return,
            }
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

/// Merges another path into `into`: a variable counts as moved if any path
/// moved it.
fn absorb_moves(into: &mut Scopes, from: &Scopes) {
    for (a, b) in into.iter_mut().zip(from) {
        if Rc::ptr_eq(a, b) { continue; }
        for (name, moved) in b.iter().filter_map(|(n, v)| v.moved.map(|span| (n, span))) {
            if a.get(name).is_some_and(|info| info.moved.is_none()) {
                Rc::make_mut(a).get_mut(name).unwrap().moved = Some(moved);
            }
        }
    }
}

fn any_newly_moved(before: &Scopes, after: &Scopes) -> bool {
    before.iter().zip(after).any(|(a, b)| {
        !Rc::ptr_eq(a, b) && a.iter().any(|(name, info)| info.moved.is_none() && b.get(name).is_some_and(|v| v.moved.is_some()))
    })
}

/// `s` is `let t = spawn(...)` and `rest` always reaches `join(t)` or `t.await`.
fn joined_later(s: &Stmt, rest: &[Stmt]) -> bool {
    let StmtKind::Let { name, init, .. } = &s.kind else { return false };
    if !matches!(&init.kind, ExprKind::Call(f, _) if f == "spawn") {
        return false;
    }
    for s in rest {
        if let StmtKind::Expr(e) = &s.kind {
            let thread = match &e.kind {
                ExprKind::Call(f, args) if f == "join" || f == "thread_await" => args.first(),
                ExprKind::MethodCall(t, m, _) if m == "await" => Some(&**t),
                _ => None,
            };
            if matches!(thread.map(|t| &t.kind), Some(ExprKind::Var(n)) if n == name) {
                return true;
            }
        }
        if may_leave(s) {
            return false;
        }
    }
    false
}

/// Whether some `return` in a block has a value.
fn gives_value(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::Return(v) => v.is_some(),
        StmtKind::If { then_block, else_block, .. } => gives_value(then_block) || else_block.as_ref().is_some_and(gives_value),
        StmtKind::While { body, .. } => gives_value(body),
        StmtKind::Block(b) => gives_value(b),
        StmtKind::Match { arms, .. } => arms.iter().any(|a| gives_value(&a.body)),
        _ => false,
    } || crate::range::stmt_exprs(s).into_iter().flat_map(Expr::values).any(gives_value))
}

/// Whether a statement can jump out of the block it is in.
pub fn may_leave(s: &Stmt) -> bool {
    let block = |b: &Block| b.stmts.iter().any(may_leave);
    let within = match &s.kind {
        StmtKind::Return(_) | StmtKind::Break | StmtKind::Continue => true,
        StmtKind::If { then_block, else_block, .. } => block(then_block) || else_block.as_ref().is_some_and(block),
        StmtKind::While { body, .. } => block(body),
        StmtKind::Block(b) => block(b),
        StmtKind::Match { arms, .. } => arms.iter().any(|a| block(&a.body)),
        _ => false,
    };
    within || crate::range::stmt_exprs(s).into_iter().flat_map(Expr::values).any(block)
}

/// Runs `f` on what the branches of a value give.
fn given<'b>(b: &'b Block, f: &mut dyn FnMut(&'b Expr)) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Give(e) => f(e),
            StmtKind::If { then_block, else_block, .. } => {
                given(then_block, f);
                if let Some(eb) = else_block {
                    given(eb, f);
                }
            }
            StmtKind::Match { arms, .. } => arms.iter().for_each(|a| given(&a.body, f)),
            StmtKind::While { body: inner, .. } | StmtKind::Block(inner) => given(inner, f),
            _ => {}
        }
    }
}

fn is_float_literal(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Float(_) => true,
        ExprKind::Unary(UnOp::Neg, x) => matches!(x.kind, ExprKind::Float(_)),
        _ => false,
    }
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
            StmtKind::While { cond, body, .. } => matches!(cond.kind, ExprKind::Bool(true)) && !breaks(body),
            _ => false,
        },
    }
}

/// Whether a `break` in a loop's body leaves that loop.
fn breaks(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::Break => true,
        StmtKind::If { then_block, else_block, .. } => breaks(then_block) || else_block.as_ref().is_some_and(breaks),
        StmtKind::Block(b) => breaks(b),
        StmtKind::Match { arms, .. } => arms.iter().any(|a| breaks(&a.body)),
        _ => false,
    })
}

/// Methods of `String` that come with `mod std;`.
const IN_STD: &[&str] = &[
    "char_at", "index_of", "trim_start", "trim_end", "to_upper", "to_lower", "to_int", "looks_like_int", "try_to_int", "to_float",
    "looks_like_float", "try_to_float", "split", "replace", "starts_with", "ends_with", "repeat", "pad_left", "lines",
];

/// Those that need no library: what `string_method` knows.
const STRING_METHODS: &[&str] = &["len", "clone", "to_string", "trim", "upper", "lower", "slice", "byte", "find", "contains"];

/// The builtin a method of `String` and `str` stands for, the arguments after
/// the string, and the result.
fn string_method(name: &str) -> Option<(&'static str, Vec<Type>, Type)> {
    Some(match name {
        "len" => ("str_len", vec![], Type::I64),
        "clone" | "to_string" => ("str_from", vec![], Type::String),
        "trim" => ("str_trim", vec![], Type::String),
        "upper" => ("str_upper", vec![], Type::String),
        "lower" => ("str_lower", vec![], Type::String),
        "slice" => ("str_slice", vec![Type::I64, Type::I64], Type::String),
        "byte" => ("str_byte", vec![Type::I64], Type::U8),
        "find" => ("str_find", vec![Type::Str], Type::I64),
        "contains" => ("str_contains", vec![Type::Str], Type::Bool),
        _ => return None,
    })
}

/// What `x.clone()` stands for when `x` is no string: `x` itself, or what a
/// reference to the variable `x` reads.
const COPY: &str = "(copy)";
const COPY_VAR: &str = "(copy of a variable)";

/// What `text.lines()` is marked with where a `for` loop goes through it: such a loop needs no
/// list of them. The second is for a text that has a place, which the loop only borrows.
const LINES: &str = "(lines)";
const LINES_LENT: &str = "(lines of a variable)";

/// Lets the block that `for line in text.lines()` stands for look for each line when it is its
/// turn: `lines` splits at every `\n`, and one at the end ends the last line.
fn step_through_lines(b: &mut Block, methods: &HashMap<usize, &'static str>) {
    let [Stmt { kind: StmtKind::Let { name, init, .. }, span }, _, Stmt { kind: StmtKind::While { cond, body, .. }, .. }] = b.stmts.as_mut_slice() else { return };
    let ExprKind::MethodCall(text, ..) = &mut init.kind else { return };
    let lent = match methods.get(&(&**text as *const Expr as usize)) {
        Some(&LINES) => false,
        Some(&LINES_LENT) => true,
        _ => return,
    };
    // The lines are those that were there when the loop began.
    if name != foreign::LOOP || lent && root_name(text).is_none_or(|n| crate::ast::free_vars(body, &[]).iter().any(|v| v == n)) {
        return;
    }
    let span = *span;
    let at = |kind| Expr { kind, span };
    let var = |n: &str| at(ExprKind::Var(n.to_string()));
    let all = || var(foreign::LOOP);
    let [i, end] = foreign::LOOP_ENDS;
    let call = |f: &str, args| at(ExprKind::Call(f.to_string(), args));
    let less = |a, b| at(ExprKind::Binary(BinOp::Lt, Box::new(a), Box::new(b)));
    let [Stmt { kind: StmtKind::Let { init: line, .. }, .. }, Stmt { kind: StmtKind::Assign { value: next, .. }, .. }, ..] = body.stmts.as_mut_slice() else { return };
    let text = std::mem::replace(&mut **text, at(ExprKind::Bool(false)));
    *init = if lent { at(ExprKind::Borrow(Box::new(text), false)) } else { text };
    *cond = less(var(i), call("str_len", vec![all()]));
    *line = call("str_slice", vec![all(), var(i), var(end)]);
    *next = at(ExprKind::Binary(BinOp::Add, Box::new(var(end)), Box::new(at(ExprKind::Int(1)))));
    let stmt = |kind| Stmt { kind, span };
    let found = call("str_find", vec![all(), at(ExprKind::Str("\n".to_string())), var(i)]);
    let last = stmt(StmtKind::Assign { target: var(end), value: call("str_len", vec![all()]) });
    let find = [
        stmt(StmtKind::Let { name: end.to_string(), ty: None, mutable: true, init: found }),
        stmt(StmtKind::If { cond: less(var(end), at(ExprKind::Int(0))), then_block: Block { stmts: vec![last], span }, else_block: None }),
    ];
    body.stmts.splice(..0, find);
}

/// Replaces the marked method calls (by the address of what they are called on).
pub fn apply_string_methods(program: &mut Program, methods: &HashMap<usize, &'static str>) {
    fn expr(e: &mut Expr, m: &HashMap<usize, &'static str>) {
        match &mut e.kind {
            ExprKind::Closure(c) => block(&mut c.body, m),
            ExprKind::Value(b) => block(b, m),
            _ => {}
        }
        e.children_mut().into_iter().for_each(|x| expr(x, m));
        let ExprKind::MethodCall(base, _, args) = &mut e.kind else { return };
        if let Some(name) = m.get(&(&**base as *const Expr as usize)).filter(|name| ![LINES, LINES_LENT].contains(name)) {
            let span = e.span;
            let base = std::mem::replace(&mut **base, Expr { kind: ExprKind::Bool(false), span });
            if *name == COPY {
                *e = base;
                return;
            }
            if *name == COPY_VAR {
                let at = |kind| Expr { kind, span };
                let init = at(ExprKind::Borrow(Box::new(base), false));
                let lend = StmtKind::Let { name: "__copied".to_string(), mutable: false, ty: None, init };
                let give = StmtKind::Give(at(ExprKind::Var("__copied".to_string())));
                let stmts = [lend, give].into_iter().map(|kind| Stmt { kind, span }).collect();
                e.kind = ExprKind::Value(Box::new(Block { stmts, span }));
                return;
            }
            let mut all = vec![base];
            all.append(args);
            e.kind = ExprKind::Call(name.to_string(), all);
        }
    }
    fn block(b: &mut Block, m: &HashMap<usize, &'static str>) {
        step_through_lines(b, m);
        for s in &mut b.stmts {
            match &mut s.kind {
                StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => expr(e, m),
                StmtKind::Assign { target, value } => {
                    expr(target, m);
                    expr(value, m);
                }
                StmtKind::If { cond, then_block, else_block } => {
                    expr(cond, m);
                    block(then_block, m);
                    if let Some(b) = else_block {
                        block(b, m);
                    }
                }
                StmtKind::While { cond, invariants, body, .. } => {
                    expr(cond, m);
                    invariants.iter_mut().for_each(|e| expr(e, m));
                    block(body, m);
                }
                StmtKind::Match { scrutinee, arms } => {
                    expr(scrutinee, m);
                    arms.iter_mut().for_each(|a| block(&mut a.body, m));
                }
                StmtKind::Block(b) => block(b, m),
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }
    for item in &mut program.items {
        if let Item::Fn(f) = item {
            f.requires.iter_mut().chain(f.ensures.iter_mut()).for_each(|e| expr(e, methods));
            block(&mut f.body, methods);
        }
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
        Type::Bool | Type::Str | Type::String | Type::Unit | Type::Never | Type::Foreign(_) => true,
        Type::Dyn(_) | Type::Thread => false,
        Type::Array(el, _) => is_comparable(el),
        Type::Tuple(items) => items.iter().all(is_comparable),
        Type::Named(_) => true,
        t => unexpanded(t),
    }
}

/// Types that can cross the C ABI in the current FFI subset.
fn is_ffi_scalar(t: &Type) -> bool {
    match t {
        Type::I8 | Type::I16 | Type::I32 | Type::I64 | Type::U8 | Type::U16 | Type::U32 | Type::U64 | Type::F32
        | Type::F64 | Type::Bool | Type::CStr | Type::Ptr => true,
        // `&mut Ptr` lets a C function hand back a handle.
        Type::Ref(inner, _) => matches!(**inner, Type::Ptr),
        // A callback: a C function pointer that calls back into Saanru.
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

/// Whether `e` uses something that shares storage with `place`. Two fields of one variable do not.
fn uses(e: &Expr, place: &str) -> bool {
    match (e.path(), &e.kind) {
        (Some(p), _) => overlap(&p, place),
        (_, ExprKind::Closure(cl)) => crate::ast::free_vars(&cl.body, &cl.params).iter().any(|n| overlap(n, place)),
        (_, ExprKind::Value(b)) => crate::ast::free_places(b, &[]).iter().any(|p| overlap(p, place)),
        _ => e.children().into_iter().any(|x| uses(x, place)),
    }
}

fn also_used(place: &str) -> String {
    format!("cannot borrow `{}` as mutable while it is also used here", place.split('.').next().unwrap_or(place))
}

/// Whether the type has a value that is only zeros in memory, and that nobody has to give
/// back: 0, `false`, an empty text or `Buffer`, and what has nothing else in it. That of an
/// enum is its first variant. `inside` has the types that `t` is a part of.
pub fn has_empty(t: &Type, checked: &Checked, inside: &mut Vec<String>) -> bool {
    match t {
        Type::Bool | Type::Str | Type::String | Type::Ptr | Type::Unit => true,
        t if t.is_numeric() => true,
        Type::App(b, _) => b == "Buffer",
        Type::Array(el, _) => has_empty(el, checked, inside),
        Type::Tuple(items) => items.iter().all(|t| has_empty(t, checked, inside)),
        Type::Named(n) if !checked.opaque.contains_key(n) && !inside.contains(n) => {
            inside.push(n.clone());
            let all = match checked.enums.get(n) {
                Some(variants) => variants.first().is_some_and(|(_, p)| p.iter().all(|t| has_empty(t, checked, inside))),
                None => checked.structs.get(n).is_some_and(|fs| fs.iter().all(|(_, t)| has_empty(t, checked, inside))),
            };
            inside.pop();
            all
        }
        _ => false,
    }
}

/// Whether `leaf` holds for `t` or anything stored inside it, looking through
/// structs and enums.
pub fn type_contains(
    t: &Type,
    structs: &HashMap<String, Vec<(String, Type)>>,
    enums: &HashMap<String, Vec<(String, Vec<Type>)>>,
    leaf: &dyn Fn(&Type) -> bool,
) -> bool {
    fn walk(
        t: &Type,
        structs: &HashMap<String, Vec<(String, Type)>>,
        enums: &HashMap<String, Vec<(String, Vec<Type>)>>,
        leaf: &dyn Fn(&Type) -> bool,
        seen: &mut Vec<String>,
    ) -> bool {
        if leaf(t) {
            return true;
        }
        match t {
            Type::Array(el, _) | Type::Ref(el, _) => walk(el, structs, enums, leaf, seen),
            Type::App(_, items) | Type::Tuple(items) => items.iter().any(|t| walk(t, structs, enums, leaf, seen)),
            Type::Named(n) => {
                if seen.contains(n) {
                    return false;
                }
                seen.push(n.clone());
                structs.get(n).is_some_and(|fs| fs.iter().any(|(_, t)| walk(t, structs, enums, leaf, seen)))
                    || enums.get(n).is_some_and(|vs| {
                        vs.iter().any(|(_, p)| p.iter().any(|t| walk(t, structs, enums, leaf, seen)))
                    })
            }
            _ => false,
        }
    }
    walk(t, structs, enums, leaf, &mut Vec::new())
}

/// `a` can be passed where `b` is expected for the length of a call: like
/// `compatible`, and a `String` can be lent as `str`.
fn lends(a: &Type, b: &Type) -> bool {
    match (a, b) {
        (Type::String, Type::Str) => true,
        (Type::Ref(ai, am), Type::Ref(bi, bm)) if *am || !*bm => lends(ai, bi),
        _ => compatible(a, b),
    }
}

fn compatible(a: &Type, b: &Type) -> bool {
    if a == b {
        return true;
    }
    if let (Type::Ref(ai, _), Type::Ref(bi, false)) = (a, b) {
        return compatible(ai, bi);
    }
    match (a, b) {
        (Type::Never | Type::Open(_), _) | (_, Type::Never | Type::Open(_)) => true,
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

/// The type of a value that is an `a` or a `b`, which are compatible: what one of them
/// leaves undecided comes from the other. For numbers also the type to compute in.
pub fn join(a: &Type, b: &Type) -> Type {
    let all = |xs: &[Type], ys: &[Type]| xs.iter().zip(ys).map(|(x, y)| join(x, y)).collect();
    match (a, b) {
        (Type::Never, x) | (x, Type::Never) => x.clone(),
        (Type::IntLit, x) | (x, Type::IntLit) => x.clone(),
        (Type::Tuple(xs), Type::Tuple(ys)) if xs.len() == ys.len() => Type::Tuple(all(xs, ys)),
        (Type::Array(x, n), Type::Array(y, _)) => Type::Array(Box::new(join(x, y)), *n),
        (Type::App(n, xs), Type::App(_, ys)) if xs.len() == ys.len() => Type::App(n.clone(), all(xs, ys)),
        (Type::F64, _) | (_, Type::F64) => Type::F64,
        (Type::F32, _) | (_, Type::F32) => Type::F32,
        _ => match (int_type_range(a), int_type_range(b)) {
            // The first type that holds every value of both. None does for `u64`
            // and a signed type: their results are `i64`, and trap unless they fit.
            (Some((alo, ahi)), Some((blo, bhi))) => {
                let (lo, hi) = (alo.min(blo), ahi.max(bhi));
                [Type::U8, Type::I8, Type::U16, Type::I16, Type::U32, Type::I32, Type::U64]
                    .into_iter()
                    .find(|t| int_type_range(t).is_some_and(|(l, h)| l <= lo && h >= hi))
                    .unwrap_or(Type::I64)
            }
            _ => a.clone(),
        },
    }
}

/// What `apply_rewrites` changes: `Checked::ops` and `Checked::rewrites`.
pub struct Changes {
    pub ops: HashMap<usize, String>,
    pub rewrites: HashMap<usize, Rewrite>,
}

/// Wraps the expressions the checker marked, in place: their children keep
/// their addresses. The program must be checked again afterwards.
pub fn apply_rewrites(program: &mut Program, changes: &Changes) {
    for item in &mut program.items {
        if let Item::Fn(f) = item {
            for c in f.requires.iter_mut().chain(f.ensures.iter_mut()) {
                rewrite_expr(c, changes);
            }
            rewrite_block(&mut f.body, changes);
        }
    }
}

fn rewrite_block(b: &mut Block, rw: &Changes) {
    for s in &mut b.stmts {
        match &mut s.kind {
            StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => rewrite_expr(e, rw),
            StmtKind::Assign { target, value } => {
                rewrite_expr(target, rw);
                rewrite_expr(value, rw);
                // `x.name = value;` of an object is a call that sets it.
                if let ExprKind::Call(_, args) = &mut target.kind {
                    let span = target.span;
                    args.push(std::mem::replace(value, Expr { kind: ExprKind::Bool(false), span }));
                    s.kind = StmtKind::Expr(std::mem::replace(target, Expr { kind: ExprKind::Bool(false), span }));
                }
            }
            StmtKind::If { cond, then_block, else_block } => {
                rewrite_expr(cond, rw);
                rewrite_block(then_block, rw);
                if let Some(eb) = else_block {
                    rewrite_block(eb, rw);
                }
            }
            StmtKind::While { cond, invariants, body, .. } => {
                rewrite_expr(cond, rw);
                for inv in invariants {
                    rewrite_expr(inv, rw);
                }
                rewrite_block(body, rw);
            }
            StmtKind::Match { scrutinee, arms } => {
                rewrite_expr(scrutinee, rw);
                for a in arms {
                    rewrite_block(&mut a.body, rw);
                }
            }
            StmtKind::Block(inner) => rewrite_block(inner, rw),
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

fn rewrite_expr(e: &mut Expr, rw: &Changes) {
    if let ExprKind::Closure(cl) = &mut e.kind {
        rewrite_block(&mut cl.body, rw);
    }
    if let ExprKind::Value(b) = &mut e.kind {
        rewrite_block(b, rw);
    }
    for x in e.children_mut() {
        rewrite_expr(x, rw);
    }
    if let Some(op) = rw.ops.get(&(e as *const Expr as usize)) {
        let kind = std::mem::replace(&mut e.kind, ExprKind::Bool(false));
        e.kind = ExprKind::Call(op.clone(), foreign::operands(op, kind, e.span));
    }
    if let Some(r) = rw.rewrites.get(&(e as *const Expr as usize)) {
        let inner = Box::new(Expr { kind: std::mem::replace(&mut e.kind, ExprKind::Bool(false)), span: e.span });
        e.kind = match r {
            Rewrite::Lend => match inner.kind {
                ExprKind::Borrow(text, _) => text.kind,
                kind => kind,
            },
            Rewrite::Check(t) => ExprKind::Check(inner, t.clone()),
            Rewrite::Cast(Type::U8) if matches!(inner.kind, ExprKind::Int(_)) => {
                // With one cast it would read as a literal such as `b'a'`: see `Expr::byte`.
                let number = Expr { kind: ExprKind::Cast(inner, Type::I64), span: e.span };
                ExprKind::Cast(Box::new(number), Type::U8)
            }
            Rewrite::Cast(t) => ExprKind::Cast(inner, t.clone()),
            Rewrite::Answer(yes) => ExprKind::Bool(*yes),
            Rewrite::Zero => ExprKind::Int(0),
            Rewrite::Bare => match inner.kind {
                ExprKind::Call(_, mut args) => args.swap_remove(0).kind,
                kind => kind,
            },
            Rewrite::Joined => {
                let mut all = Vec::new();
                if let ExprKind::Binary(_, l, r) = inner.kind {
                    for x in [*l, *r] {
                        match x.kind {
                            ExprKind::Call(name, args) if name == crate::ast::ADD => all.extend(args),
                            _ => all.push(x),
                        }
                    }
                }
                ExprKind::Call(crate::ast::ADD.to_string(), all)
            }
            Rewrite::Appended => {
                let span = inner.span;
                let (name, mut all) = match inner.kind {
                    ExprKind::Call(name, args) => (name, args),
                    ExprKind::Binary(_, l, r) => match l.kind {
                        ExprKind::Call(name, mut args) if name == crate::ast::ADD => {
                            args.push(*r);
                            (name, args)
                        }
                        kind => (crate::ast::ADD.to_string(), vec![Expr { kind, span: l.span }, *r]),
                    },
                    kind => return e.kind = kind,
                };
                if all.len() > 2 {
                    let more = all.split_off(1);
                    all.push(Expr { kind: ExprKind::Call(name, more), span });
                    ExprKind::Call("str_push".to_string(), all)
                } else {
                    ExprKind::Call(if all.len() == 2 { "str_push".to_string() } else { name }, all)
                }
            }
            Rewrite::Matched => match inner.kind {
                ExprKind::Value(mut b) => match b.stmts.pop() {
                    Some(Stmt { kind: StmtKind::Match { scrutinee, .. }, .. }) => scrutinee.kind,
                    _ => ExprKind::Bool(false),
                },
                kind => kind,
            },
            Rewrite::Indirect => {
                let span = inner.span;
                match inner.kind {
                    ExprKind::Call(name, args) => ExprKind::CallValue(Box::new(Expr { kind: ExprKind::Var(name), span }), args),
                    kind => kind,
                }
            }
            Rewrite::Around(f) => ExprKind::Call(f.clone(), vec![*inner]),
            Rewrite::Lent(f) => {
                let span = inner.span;
                ExprKind::Call(f.clone(), vec![Expr { kind: ExprKind::Borrow(inner, false), span }])
            }
        };
    }
}

/// What is called by a value of type `t`: a reference to a function as well as a function.
pub fn function_of(t: Type) -> Type {
    match t {
        Type::Ref(to, _) if matches!(*to, Type::Fn(..)) => *to,
        t => t,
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

/// The types `t` stores in itself, not behind a buffer, function or reference.
fn stored_types<'t>(t: &'t Type, registry: &'t crate::mono::TraitRegistry, out: &mut Vec<&'t str>) {
    match t {
        // Room for any type that implements the trait.
        Type::Dyn(tr) => out.extend(registry.type_traits.iter().filter(|(_, t)| t == tr).map(|(n, _)| n.as_str())),
        Type::Named(n) => out.push(n),
        Type::Array(el, _) => stored_types(el, registry, out),
        Type::Tuple(items) => items.iter().for_each(|t| stored_types(t, registry, out)),
        _ => {}
    }
}

/// Rejects structs that store a value of their own type directly: they would
/// have no size.
fn check_sizes(program: &Program, registry: &crate::mono::TraitRegistry, errors: &mut Vec<CheckError>) {
    let mut stores: HashMap<&str, Vec<&str>> = HashMap::new();
    let mut spans = Vec::new();
    for item in &program.items {
        let mut out = Vec::new();
        let (name, span) = match item {
            Item::Struct(s) => {
                s.fields.iter().for_each(|(_, t)| stored_types(t, registry, &mut out));
                (&s.name, s.span)
            }
            // An enum keeps payloads that lead back to it behind a pointer.
            _ => continue,
        };
        stores.insert(name, out);
        spans.push((name.as_str(), span));
    }
    for (name, span) in spans {
        let mut todo = stores[name].clone();
        let mut seen: Vec<&str> = Vec::new();
        while let Some(n) = todo.pop() {
            if n == name {
                errors.push(CheckError {
                    span,
                    msg: format!("`{}` contains itself, so it has no end; hold the inner value in an `enum` with a variant without one, like `std::result::Maybe`, or in a `std::vec::Vec`", name),
                });
                break;
            }
            if !seen.contains(&n) {
                seen.push(n);
                todo.extend(stores.get(n).into_iter().flatten());
            }
        }
    }
}

/// What the types of one function ask of the next round.
#[derive(Default)]
struct Infers {
    /// Type arguments that were left out.
    found: crate::mono::Inferred,
    /// The same, from integer literals alone. Anything else that is found may still
    /// ask for another number type, so these wait for a round without it.
    literals: crate::mono::Inferred,
    /// For type arguments a later use decided, that use.
    decided: HashMap<(String, Span), Span>,
    /// Method calls (by address) that are calls of a string builtin.
    string_methods: HashMap<usize, &'static str>,
    /// Types with a method of theirs that has no copy yet.
    missing: std::collections::BTreeSet<(String, String)>,
    /// The copies that this function calls, and where.
    calls: Vec<(String, Span)>,
}

impl Infers {
    fn finds(&self) -> bool {
        !self.found.is_empty() || !self.literals.is_empty()
    }
}

/// What the types of one function say, before anything is proved.
struct Typed {
    errors: Vec<CheckError>,
    infers: Infers,
    /// The round is repeated with the types found, or has failed: there is nothing to prove.
    unfinished: bool,
    looked_around: bool,
    closures: Vec<(Type, Vec<Type>)>,
    thread_values: Vec<ThreadValue>,
    thread_reads: Vec<(usize, String)>,
    rewrites: HashMap<usize, Rewrite>,
    ops: HashMap<usize, String>,
    vec_reads: HashSet<usize>,
    steady: HashSet<usize>,
    methods: HashMap<usize, String>,
    moves: HashSet<usize>,
    vacant: HashMap<usize, Type>,
    locals: LocalTypes,
    refined_calls: Vec<(String, usize, Span)>,
    /// What to report about each `requires`.
    requires: Vec<ContractReport>,
}

/// What the proofs of one function say.
#[derive(Default)]
struct Judged {
    errors: Vec<CheckError>,
    reports: Vec<ContractReport>,
    proved_bounds: Vec<usize>,
    proved_arith: Vec<usize>,
    guesses: crate::evidence::Guesses,
}

/// What a function sees of the rest of the program. Nothing in it changes while the functions
/// are checked, each for itself.
struct Whole<'a> {
    registry: &'a crate::mono::TraitRegistry,
    checked: &'a Checked,
    decls: HashMap<String, &'a FnDecl>,
    refinements: HashMap<String, usize>,
    foreign: bool,
}

/// What its proofs need on top of that.
struct Grounds {
    logic: crate::logic::Logic,
    /// Which files are of the library.
    library: Vec<bool>,
    has_solver: bool,
}

fn functions(program: &Program) -> impl Iterator<Item = &FnDecl> {
    program.items.iter().filter_map(|i| if let Item::Fn(f) = i { Some(f) } else { None })
}

impl<'a> Whole<'a> {
    fn new(program: &'a Program, registry: &'a crate::mono::TraitRegistry, checked: &'a Checked) -> Whole<'a> {
        Whole {
            registry,
            checked,
            // Every function, so call-site precondition checks can look up callees.
            decls: functions(program).map(|f| (f.name.clone(), f)).collect(),
            refinements: functions(program).filter(|f| !f.refined_params.is_empty()).map(|f| (f.name.clone(), f.refined_params.len())).collect(),
            foreign: program.foreign,
        }
    }
}

/// What the rounds that look for type arguments know so far, by function. One whose types are
/// all there stays as it is in the next round, with its tree at the same addresses.
#[derive(Default)]
pub struct Drafts(HashMap<String, Typed>);

/// What one of these rounds found.
#[derive(Default)]
pub struct Draft {
    pub found: crate::mono::Inferred,
    pub decided: HashMap<(String, Span), Span>,
    /// Types with a method of theirs that has no copy yet.
    pub missing: std::collections::BTreeSet<(String, String)>,
    /// Without these two: the method calls that are calls of a string builtin.
    pub string_methods: HashMap<usize, &'static str>,
    /// Without `found` and `missing`: whether there are no errors.
    pub is_right: bool,
    /// Every function was typed against exactly this final set of declarations.
    fresh: bool,
    /// Declarations and their errors, before per-function diagnostics.
    tables: Option<(Checked, Vec<CheckError>)>,
}

pub struct LastRound {
    tables: Option<(Checked, Vec<CheckError>)>,
    types: Option<Vec<Typed>>,
}

impl Drafts {
    /// Checks the types of the functions that are new or have changed. In the `last` round
    /// nothing is looked for any more.
    pub fn round(&mut self, program: &Program, registry: &crate::mono::TraitRegistry, last: bool) -> Draft {
        let (mut checked, mut errors) = tables(program, registry);
        let whole = Whole::new(program, registry, &checked);
        // A function that is gone would leave what is known about its addresses.
        self.0.retain(|name, _| whole.decls.contains_key(name));
        let todo: Vec<&FnDecl> = functions(program).filter(|f| !self.0.contains_key(&f.name)).collect();
        let mut new = crate::cores::each(&todo, |f| typed(f, &whole));
        let mut draft = Draft { fresh: self.0.is_empty() && todo.len() == whole.decls.len(), ..Draft::default() };
        let mut literals = crate::mono::Inferred::new();
        for t in &mut new {
            draft.found.extend(t.infers.found.drain());
            literals.extend(t.infers.literals.drain());
            draft.decided.extend(t.infers.decided.drain());
            draft.missing.extend(t.infers.missing.iter().cloned());
        }
        if draft.found.is_empty() {
            draft.found = literals;
        }
        let again = !(draft.found.is_empty() && draft.missing.is_empty()) && !last;
        for (f, t) in todo.into_iter().zip(new) {
            if !again || (t.errors.is_empty() && (f.is_extern || !t.unfinished) && !t.looked_around && t.infers.missing.is_empty()) {
                self.0.insert(f.name.clone(), t);
            }
        }
        if again {
            return draft;
        }
        let all: Vec<&Typed> = functions(program).filter_map(|f| self.0.get(&f.name)).collect();
        draft.string_methods = all.iter().flat_map(|t| &t.infers.string_methods).map(|(k, m)| (*k, *m)).collect();
        let declarations = errors.len();
        functions(program).for_each(|f| of_program(f, registry, &mut checked, &mut errors));
        between_threads(all.iter().copied(), program, &checked, &mut errors);
        draft.is_right = errors.is_empty() && functions(program).any(|f| f.name == "main") && all.iter().all(|t| t.errors.is_empty());
        errors.truncate(declarations);
        draft.tables = Some((checked, errors));
        draft
    }

    /// Forgets the functions that will be different in the next round.
    pub fn forget<'n>(&mut self, names: impl Iterator<Item = &'n String>) {
        names.for_each(|n| {
            self.0.remove(n);
        });
    }

    /// Forgets those that `apply_string_methods` changes, and those that depend on them.
    pub fn forget_string_methods(&mut self) {
        self.0.retain(|_, t| t.infers.string_methods.is_empty() && !t.looked_around);
    }

    /// Who is to blame for the errors in copies of methods.
    pub fn blame(&self, registry: &crate::mono::TraitRegistry) -> crate::mono::Blame {
        blame(self.0.iter().map(|(name, t)| (name.as_str(), t)), registry)
    }

    /// A rewrite can move expression addresses. Reuse types only on the untouched final
    /// tree, when every function was checked against its current declarations in one round.
    pub fn finish(mut self, program: &mut Program, last: Draft) -> LastRound {
        // Rewrites touch expressions only. Types of declarations and constant values stay valid.
        let tables = last.tables;
        if last.is_right && self.0.values().any(|t| !t.unfinished && (!t.ops.is_empty() || !t.rewrites.is_empty())) {
            let mut changes = Changes { ops: HashMap::new(), rewrites: HashMap::new() };
            for t in self.0.into_values().filter(|t| !t.unfinished) {
                changes.ops.extend(t.ops);
                changes.rewrites.extend(t.rewrites);
            }
            apply_rewrites(program, &changes);
            return LastRound { tables, types: None };
        }
        let types = if last.fresh && tables.is_some() {
            functions(program).map(|f| self.0.remove(&f.name)).collect()
        } else { None };
        LastRound { tables, types }
    }
}

fn blame<'t>(all: impl Iterator<Item = (&'t str, &'t Typed)>, registry: &crate::mono::TraitRegistry) -> crate::mono::Blame {
    let mut found = crate::mono::Blame::new(&registry.copies);
    all.for_each(|(name, t)| found.note(name, &t.infers.calls, t.errors.iter().map(|e| (e.span, e.msg.clone()))));
    found
}

/// Checks a program whose types are all there, and proves what it claims.
pub fn check(program: &Program, registry: &crate::mono::TraitRegistry, last: LastRound) -> Result<Checked, (Vec<CheckError>, crate::mono::Blame)> {
    let (mut checked, mut errors) = last.tables.unwrap_or_else(|| tables(program, registry));
    let whole = Whole::new(program, registry, &checked);
    let grounds = Grounds {
        logic: crate::logic::logic(&whole.decls, &checked.structs, &checked.enums),
        library: crate::loader::std_files(),
        has_solver: crate::range::has_solver(),
    };
    let fns: Vec<&FnDecl> = functions(program).collect();
    let prove = |f: &FnDecl, t: &Typed| {
        if t.unfinished { Some(Judged::default()) } else { judged(f, &whole, &grounds, t, false) }
    };
    let mut found = if let Some(types) = last.types {
        let inputs: Vec<_> = fns.iter().zip(&types).collect();
        let proofs = crate::cores::each(&inputs, |(f, t)| prove(f, t));
        types.into_iter().zip(proofs).collect()
    } else {
        crate::cores::each(&fns, |f| {
            let t = typed(f, &whole);
            let proofs = prove(f, &t);
            (t, proofs)
        })
    };
    let open: Vec<usize> = (0..fns.len()).filter(|i| found[*i].1.is_none()).collect();
    let asked = crate::cores::each_waiting(&open, |i| judged(fns[*i], &whole, &grounds, &found[*i].0, true));
    open.into_iter().zip(asked).for_each(|(i, proofs)| found[i].1 = proofs);
    let mut threads = Vec::new();
    between_threads(found.iter().map(|(t, _)| t), program, &checked, &mut threads);
    let blamed = if found.iter().all(|(t, _)| t.errors.is_empty()) { Default::default() } else { blame(fns.iter().map(|f| f.name.as_str()).zip(found.iter().map(|(t, _)| t)), registry) };
    for (f, (types, proofs)) in fns.iter().zip(found) {
        of_program(f, registry, &mut checked, &mut errors);
        errors.extend(types.errors);
        if types.unfinished {
            continue;
        }
        let proofs = proofs.unwrap_or_default();
        errors.extend(proofs.errors);
        checked.values.extend(types.locals.values.iter().map(|(k, t)| (*k, t.clone())));
        checked.rewrites.extend(types.rewrites);
        checked.ops.extend(types.ops);
        checked.proved_bounds.extend(proofs.proved_bounds);
        checked.proved_arith.extend(proofs.proved_arith);
        checked.vec_reads.extend(types.vec_reads);
        checked.steady.extend(types.steady);
        checked.methods.extend(types.methods);
        checked.moves.extend(types.moves);
        checked.vacant.extend(types.vacant);
        checked.thread_reads.extend(types.thread_reads);
        checked.reports.extend(proofs.reports);
        checked.analysis.insert(f.name.clone(), std::sync::Arc::new((types.locals, proofs.guesses)));
    }
    errors.extend(threads);
    if !fns.iter().any(|f| f.name == "main") {
        errors.push(CheckError { span: Span::default(), msg: "no `main` function; add `fn main() { }`, or `--lib` to check a file without one".to_string() });
    }

    if errors.is_empty() {
        Ok(checked)
    } else {
        // Some parts are looked at more than once, such as what a method is called on.
        let mut seen = std::collections::BTreeSet::new();
        errors.retain(|e| seen.insert((e.span, e.msg.clone())));
        Err((errors, blamed))
    }
}

/// What the types of a program say about themselves, and the signatures of its functions. The
/// functions add the rest to the `Checked`.
fn tables(program: &Program, registry: &crate::mono::TraitRegistry) -> (Checked, Vec<CheckError>) {
    let mut structs: HashMap<String, Vec<(String, Type)>> = HashMap::new();
    let mut fns: HashMap<String, FnSig> = HashMap::new();
    let mut errors: Vec<CheckError> = Vec::new();

    check_sizes(program, registry, &mut errors);
    let mut enums: HashMap<String, Vec<(String, Vec<Type>)>> = HashMap::new();
    let mut extern_structs: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut opaque: HashMap<String, Opaque> = HashMap::new();
    for item in &program.items {
        if let Item::Struct(sd) = item {
            if sd.is_extern {
                extern_structs.insert(sd.name.clone());
            }
            if let Some(c) = &sd.opaque {
                opaque.insert(sd.name.clone(), c.clone());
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
                        if type_contains(t, &HashMap::new(), &HashMap::new(), &|t| matches!(t, Type::Ref(..))) {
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
            Item::Mod { .. } | Item::Use { .. } | Item::Impl { .. } | Item::Trait(_) | Item::Foreign { .. } => {}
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
                            "constant `{}`: only integer, float, bool and str constants are supported, found `{}`{}",
                            c.name,
                            c.ty,
                            if let Type::Named(n) = &c.ty { crate::suggest::other_type(n) } else { "" }
                        ),
                    });
                    continue;
                }
                match eval_const_value(&c.value, &consts, &c.ty) {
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
                        Type::Named(n) => extern_structs.contains(n) || opaque.contains_key(n),
                        _ => false,
                    },
                    _ => false,
                };
                let returns_extern_struct = |t: &Type| match t {
                    Type::Named(n) => extern_structs.contains(n) || opaque.contains_key(n),
                    _ => false,
                };
                let as_c = match &f.ret {
                    Type::Named(n) if opaque.contains_key(n) => FnDecl { ret: Type::Ptr, ..f.clone() },
                    _ => f.clone(),
                };
                if let Some(fix) = crate::libc::correction(&as_c) {
                    errors.push(CheckError {
                        span: f.span,
                        msg: format!("`{}` of the C library has other types; write `{}`", f.name, fix),
                    });
                }
                // What comes with the runtime is compiled into the same file, and knows these.
                let ours = crate::codegen_c::in_runtime(f.c_symbol.as_ref().unwrap_or(&f.name));
                let text = |t: &Type| ours && (matches!(t, Type::Str | Type::String) || matches!(t, Type::Ref(t, true) if **t == Type::String));
                for (pname, pty) in &f.params {
                    if !is_ffi_scalar(pty) && !points_at_extern_struct(pty) && !port::for_c(pty) && (!text(pty) || *pty == Type::String) {
                        let hint = match pty {
                            Type::Named(n) if opaque.contains_key(n) => format!("; take `&{}`, since Saanru keeps the value and frees it", n),
                            t => port::hint(t).unwrap_or_else(|| names::for_c(t)),
                        };
                        errors.push(CheckError {
                            span: f.span,
                            msg: format!(
                                "extern `{}` parameter `{}`: only numbers, `bool`, `CStr`, `Ptr`, functions and references to an `extern struct` or `extern type` can cross the C boundary, found `{}`{}",
                                f.name, pname, pty, hint
                            ),
                        });
                    }
                }
                if f.ret == Type::CStr {
                    errors.push(CheckError {
                        span: f.span,
                        msg: format!("extern `{}`: returning CStr is not supported yet (the returned pointer is borrowed, not owned); {}", f.name, names::C_TEXT),
                    });
                }
                if f.ret != Type::Unit && !is_ffi_scalar(&f.ret) && !returns_extern_struct(&f.ret) && (!text(&f.ret) || matches!(f.ret, Type::Ref(..))) {
                    errors.push(CheckError {
                        span: f.span,
                        msg: format!(
                            "extern `{}`: only numbers, `bool`, `Ptr`, an `extern struct` or () can be returned, found `{}`{}",
                            f.name,
                            f.ret,
                            if matches!(f.ret, Type::Str | Type::String) { format!("; {}", names::C_TEXT) } else { String::new() }
                        ),
                    });
                }
                if !f.requires.is_empty() || !f.ensures.is_empty() {
                    errors.push(CheckError {
                        span: f.span,
                        msg: format!("extern `{}`: contracts on extern functions are not supported yet", f.name),
                    });
                }
            }
            if type_contains(&f.ret, &structs, &enums, &|t| matches!(t, Type::Ref(..)))
                && !origin::signature(f) {
                errors.push(CheckError {
                    span: f.span,
                    msg: format!("`{}`: returning a reference (or a struct that holds one) is not supported yet", f.name),
                });
            }
        }
    }

    let checked = Checked {
        ops: HashMap::new(),
        specialized: registry.specialized.clone(),
        values: HashMap::new(),
        consts,
        proved_bounds: std::collections::HashSet::new(),
        vec_reads: std::collections::HashSet::new(),
        steady: HashSet::new(),
        methods: HashMap::new(),
        moves: std::collections::HashSet::new(),
        proved_arith: std::collections::HashSet::new(),
        analysis: HashMap::new(),
        type_traits: registry.type_traits.clone(),
        traits: registry.traits.clone(),
        structs,
        opaque,
        enums,
        fns,
        main_ret: Type::Unit,
        main_fails: false,
        reports: Vec::new(),
        rewrites: HashMap::new(),
        thread_reads: std::collections::HashSet::new(),
        vacant: HashMap::new(),
    };
    (checked, errors)
}

/// What only the whole program can say about `f`: whether Rust can have what crosses to it,
/// and how `main` ends.
fn of_program(f: &FnDecl, registry: &crate::mono::TraitRegistry, checked: &mut Checked, errors: &mut Vec<CheckError>) {
    if f.is_rust() {
        if let Err(msg) = checked.fits_rust(f) {
            errors.push(CheckError { span: f.span, msg });
        }
    }
    if f.name != "main" {
        return;
    }
    checked.main_ret = f.ret.clone();
    if let Type::App(base, targs) = unnamed(&f.ret, registry) {
        checked.main_fails = is_std_enum(&base, "Result");
        let err = match &f.ret {
            Type::Named(n) => checked.enums.get(n).and_then(|vs| vs.iter().find(|(v, _)| v == "Err")).map(|(_, p)| p[0].clone()),
            _ => None,
        };
        let hidden = |t: &Type| {
            matches!(t, Type::Fn(..) | Type::Thread) || matches!(t, Type::App(b, _) if b == "Buffer") || matches!(t, Type::Named(n) if checked.opaque.contains_key(n))
        };
        if checked.main_fails && err.is_some_and(|t| type_contains(&t, &checked.structs, &checked.enums, &hidden)) {
            errors.push(CheckError { span: f.span, msg: format!("`main` cannot fail with a `{}`, which cannot be printed", targs[1]) });
        }
        if is_std_enum(&base, "Maybe") {
            errors.push(CheckError {
                span: f.span,
                msg: "`main` cannot return a `Maybe`: a `No` would not say what failed; return a `Result`".to_string(),
            });
        }
    }
}

/// What the functions give to threads, now that every closure of the program is known.
fn between_threads<'t>(all: impl Iterator<Item = &'t Typed> + Clone, program: &Program, checked: &Checked, errors: &mut Vec<CheckError>) {
    let all = all.filter(|t| !t.unfinished);
    if all.clone().all(|t| t.thread_values.is_empty()) {
        return;
    }
    let closures: Vec<(Type, Vec<Type>)> = all.clone().flat_map(|t| t.closures.iter().cloned()).collect();
    for v in all.flat_map(|t| &t.thread_values) {
        if let Some(problem) = hidden_from_threads(&v.ty, checked, &closures, &mut Vec::new()) {
            let span = if v.within.is_empty() { v.span } else { port::called_from(program, &v.within).unwrap_or(v.span) };
            errors.push(CheckError { span, msg: format!("cannot give {} to a thread: {}", v.what, problem) });
        }
    }
}

/// The types in one function.
fn typed(f: &FnDecl, whole: &Whole) -> Typed {
    let Whole { registry, checked, .. } = *whole;
    let mut pending_reports: Vec<ContractReport> = Vec::new();
    let mut ctx = FnCtx {
        decls: &whole.decls,
        refinements: &whole.refinements,
        refined_calls: Vec::new(),
        infers: Infers::default(),
        missing: Default::default(),
        looked_around: Default::default(),
        checked,
        scopes: vec![Rc::default()],
        borrows: Vec::new(),
        literal_at: HashMap::new(),
        ret: f.ret.clone(),
        errors: Vec::new(),
        in_loop: 0,
        spawn_joined: false,
        closures: Vec::new(),
        around: Vec::new(),
        writes: HashMap::new(),
        tasks: std::collections::HashSet::new(),
        thread_values: Vec::new(),
        thread_reads: Vec::new(),
        loop_exits: Vec::new(),
        locals: LocalTypes::default(),
        literal_as: HashMap::new(),
        rewrites: HashMap::new(),
        foreign: whole.foreign,
        ops: HashMap::new(),
        asked: HashMap::new(),
        moves: std::collections::HashSet::new(),
        vec_reads: std::collections::HashSet::new(),
        steady: HashSet::new(),
        methods: HashMap::new(),
        fn_name: f.name.clone(),
        view_site: 0,
        registry,
        wanted: HashMap::new(),
        builtin: None,
        gives: Vec::new(),
        holes: Default::default(),
        unsure: false,
        vacant: HashMap::new(),
        looped: 0,
        certain: 0,
    };
    for (pname, pty) in &f.params {
        let mutable = matches!(pty, Type::Ref(_, true));
        ctx.declare(pname, pty.clone(), mutable, f.span);
        if matches!(pty, Type::Ref(_, false)) {
            ctx.lookup_mut(pname).unwrap().origin = Some(origin::Origin {
                root: pname.clone(), parameter: origin::signature(f),
            });
        }
    }

    // `ensures` is checked at every `return`, where a local of the same
    // name would stand in for the parameter.
    let hidden = crate::range::declared_names(&f.body);
    for c in &f.ensures {
        for n in crate::range::clause_names(c) {
            if n != "result" && hidden.contains(&n) {
                ctx.err(c.span, format!("`{}` is used in `ensures`, so the body cannot declare another `{}`; rename the local", n, n));
            }
        }
    }

    for (clause, &slot) in f.requires.iter().zip(&f.refined_params) {
        let names = crate::range::clause_names(clause);
        if !names.contains(&f.params[slot].0) || f.params[slot+1..].iter().any(|(n,_)| names.contains(n)) {
            ctx.err(clause.span, "a parameter refinement must mention its own parameter and cannot use later parameters");
        }
    }
    if f.refined_result && (f.ret == Type::Unit || !crate::range::clause_names(&f.ensures[0]).contains("result")) {
        ctx.err(f.ensures[0].span, "a return refinement needs a non-unit result and must mention `result`");
    }

    // Contracts: requires sees parameters; ensures also sees `result`.
    for c in &f.requires {
        ctx.plain(c, "`requires`");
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
            id: String::new(),
        });
        // Re-declare params: checking a contract may have "moved" them.
        for (pname, pty) in &f.params {
            if let Some(v) = ctx.lookup_mut(pname) {
                v.moved = None;
                let _ = pty;
            }
        }
    }
    for c in &f.ensures {
        ctx.push_scope();
        ctx.declare("result", f.ret.clone(), false, f.span);
        ctx.plain(c, "`ensures`");
        let t = ctx.expr(c);
        if t != Type::Bool && t != Type::Never {
            ctx.err(c.span, format!("`ensures` must be bool, found `{}`", t));
        }
        ctx.pop_scope();
        for (pname, pty) in &f.params {
            if let Some(v) = ctx.lookup_mut(pname) {
                v.moved = None;
                let _ = pty;
            }
        }
    }

    let mut unfinished = true;
    if !f.is_extern {
        ctx.block(&f.body);
        if f.ret != Type::Unit && !always_returns(&f.body) {
            ctx.err(f.body.span, format!("function `{}` must return a value of type `{}`", f.name, f.ret));
        }
        unfinished = ctx.close();
    }
    Typed {
        errors: ctx.errors,
        infers: Infers { missing: ctx.missing.into_inner(), ..ctx.infers },
        unfinished,
        looked_around: ctx.looked_around.get(),
        closures: ctx.closures,
        thread_values: ctx.thread_values,
        thread_reads: ctx.thread_reads,
        rewrites: ctx.rewrites,
        ops: ctx.ops,
        vec_reads: ctx.vec_reads,
        steady: ctx.steady,
        methods: ctx.methods,
        moves: ctx.moves,
        vacant: ctx.vacant,
        locals: ctx.locals,
        refined_calls: ctx.refined_calls,
        requires: pending_reports,
    }
}

/// The proofs of one function whose types are right. `None` if a claim stays open that a
/// solver could be asked about, unless `ask`: then it is.
fn judged(f: &FnDecl, whole: &Whole, grounds: &Grounds, types: &Typed, ask: bool) -> Option<Judged> {
    let Whole { checked, decls: fn_decls, refinements, .. } = whole;
    let Typed { locals, refined_calls, requires, .. } = types;
    let mut done = Judged::default();
    let errors = &mut done.errors;
    let pending_reports = &mut done.reports;
    use crate::proof::Kind;
    let known = crate::proof::Program { fns: fn_decls, consts: &checked.consts, structs: &checked.structs, enums: &checked.enums, logic: &grounds.logic };
    // The analysis finds proofs, the checker decides.
    let mut range_facts = crate::range::analyze(f, fn_decls, &checked.consts, locals, ask);
    let guesses = std::mem::take(&mut range_facts.guesses);
    let mut finder = crate::evidence::Finder { guesses: guesses.clone() };
    let believed = |span| ask && !range_facts.invariant_errors.iter().any(|(s, _)| *s == span);
    let (obligations, _) = crate::proof::check(f, known, locals, &mut finder, &believed, false);
    // An external solver gives no evidence: what only it proved is trusted. It is
    // slow to start, so it is asked where a claim stays open without it, and not about
    // the library: a web server would start it 54 times.
    let trusts = grounds.has_solver && !grounds.library.get(f.span.file as usize).copied().unwrap_or(false);
    if trusts && !ask && is_open(f, &range_facts, &obligations) {
        return None;
    }
    let mut confirmed: HashMap<(Kind, (usize, usize)), (bool, String)> = HashMap::new();
    let (contracts, checks): (Vec<_>, Vec<_>) =
        obligations.into_iter().partition(|o| matches!(o.kind, Kind::Call | Kind::Assert | Kind::Ensures | Kind::Invariant));
    let ids = crate::evidence::ids(&f.name, &contracts);
    for (o, id) in contracts.iter().zip(ids).chain(checks.iter().map(|o| (o, String::new()))) {
        match o.kind {
            Kind::Bounds if o.proved => done.proved_bounds.push(o.place.0),
            Kind::Arithmetic if o.proved => done.proved_arith.push(o.place.0),
            Kind::Invariant => {
                // Nothing checks it while the program runs, so it must be proved.
                if o.given {
                    range_facts.invariant_errors.retain(|(span, _)| *span != o.span);
                } else if !trusts && !range_facts.invariant_errors.iter().any(|(span, _)| *span == o.span) {
                    let text = expr_source(o.at);
                    range_facts.invariant_errors.push((o.span, format!("loop invariant `{}` could not be proved", text)));
                }
            }
            _ => {}
        }
        confirmed.insert((o.kind, o.place), (o.proved, id));
    }
    // Require kernel evidence even when an optional solver is installed.
    // Missing obligations (e.g. an opaque closure body) fail closed.
    for (name, address, span) in refined_calls {
        for i in 0..refinements[name] {
            if !matches!(confirmed.get(&(Kind::Call, (*address, i))), Some((true, _))) {
                let clause = expr_source(&fn_decls[name].requires[i]);
                errors.push(CheckError { span: *span, msg: format!("cannot prove argument refinement of `{name}`: `{clause}`") });
            }
        }
    }
    if f.refined_result {
        let clause = &f.ensures[0];
        if !matches!(confirmed.get(&(Kind::Ensures, (clause as *const Expr as usize, 0))), Some((true, _))) {
            errors.push(CheckError { span: clause.span, msg: format!("cannot prove result refinement of `{}`: `{}`", f.name, expr_source(clause)) });
        }
    }
    let verdict = |kind, place, rule: &'static str| {
        let (proved, id) = confirmed.get(&(kind, place)).cloned().unwrap_or_default();
        let rule = match rule {
            "smt" if !proved && trusts => "smt",
            "interval" | "constant" if proved => rule,
            _ if proved => "linear",
            _ => "runtime",
        };
        (if rule == "runtime" { ContractStatus::Runtime } else { ContractStatus::Proved }, rule, id)
    };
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
        let (status, rule, id) = verdict(Kind::Call, ob.place, ob.rule);
        pending_reports.push(ContractReport {
            span: ob.span,
            fn_name: format!("{} -> {}", f.name, ob.callee),
            kind: "call",
            text: ob.clause.clone(),
            status,
            rule,
            id,
        });
    }
    for (place, span, text, rule) in &range_facts.asserts {
        let (status, rule, id) = verdict(Kind::Assert, (*place, 0), rule);
        pending_reports.push(ContractReport { span: *span, fn_name: f.name.clone(), kind: "assert", text: text.clone(), status, rule, id });
    }
    pending_reports.extend(requires.iter().cloned());
    for (ci, c) in f.ensures.iter().enumerate() {
        let found = if const_eval(c) == Some(true) { "constant" } else { range_facts.ensures_rules[ci] };
        let (status, rule, id) = verdict(Kind::Ensures, (c as *const Expr as usize, ci), found);
        pending_reports.push(ContractReport {
            span: c.span,
            fn_name: f.name.clone(),
            kind: "ensures",
            text: expr_source(c),
            status,
            rule,
            id,
        });
    }
    done.guesses = guesses;
    Some(done)
}

/// Something that `spawn` gives to a thread, to be checked once every closure
/// of the program is known.
struct ThreadValue {
    span: Span,
    what: String,
    ty: Type,
    /// The function of the library that gives it, if the error belongs to who calls that.
    within: String,
}

/// Storage is separated between threads by its type, so nothing may hide it.
/// Says what does.
fn hidden_from_threads(t: &Type, checked: &Checked, closures: &[(Type, Vec<Type>)], seen: &mut Vec<Type>) -> Option<String> {
    if seen.contains(t) {
        return None;
    }
    seen.push(t.clone());
    match t {
        Type::Named(n) if n == port::PORT_END => None,
        // A `Shared` of a thread would be a copy, whose changes nobody else sees.
        Type::Named(n) if n.starts_with("std::task::") && (checked.opaque.contains_key(n) || n.starts_with("std::task::Shared<")) => Some("tasks and what they share stay on the thread that made them; give the thread a value that it can own".to_string()),
        Type::Named(n) if n == "std::io::Input" => Some("a `Reader` stays on the thread that made it; make it in the new one".to_string()),
        Type::Named(n) if checked.opaque.contains_key(n) => Some(format!("a `{}` stays on the thread that made it", n)),
        Type::Foreign(Lang::Js) => Some("a `Js` stays on the thread of `main`, the only one that can use JavaScript; give the thread a value of Saanru".to_string()),
        Type::Foreign(_) => Some(format!("a `{}` stays on the thread that made it; give the thread a value of Saanru, and let it `use` the module itself", t)),
        Type::Ref(..) => Some("it holds a reference inside; capture the reference itself".to_string()),
        Type::Array(x, _) => hidden_from_threads(x, checked, closures, seen),
        Type::Tuple(ts) | Type::App(_, ts) => ts.iter().find_map(|t| hidden_from_threads(t, checked, closures, seen)),
        Type::Named(n) => {
            let fields = checked.structs.get(n).into_iter().flatten().map(|(_, t)| t);
            let payloads = checked.enums.get(n).into_iter().flatten().flat_map(|(_, p)| p);
            fields.chain(payloads).find_map(|t| hidden_from_threads(t, checked, closures, seen))
        }
        Type::Dyn(tr) => checked
            .type_traits
            .iter()
            .filter(|(_, x)| x == tr)
            .find_map(|(n, _)| hidden_from_threads(&Type::Named(n.clone()), checked, closures, seen)),
        Type::Fn(..) => closures.iter().filter(|(sig, _)| sig == t).flat_map(|(_, captured)| captured).find_map(|c| {
            let shares = type_contains(c, &checked.structs, &checked.enums, &|t| matches!(t, Type::App(..) | Type::Dyn(_)));
            if shares || matches!(c, Type::Ref(_, true)) {
                return Some(format!("a `{}` may hide a `{}` that others use too; write the closure in the `spawn` call", t, c));
            }
            let c = if let Type::Ref(x, _) = c { x } else { c };
            hidden_from_threads(c, checked, closures, seen)
        }),
        _ => None,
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

/// The binary operator at the top of an expression, if there is one.
fn operator(e: &Expr) -> Option<BinOp> {
    match &e.written().kind {
        ExprKind::Binary(op, _, _) => Some(*op),
        _ => None,
    }
}

/// The operator as written in source.
pub fn op_text(op: BinOp) -> &'static str {
    match op {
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
        BinOp::BitAnd => "&",
        BinOp::BitOr => "|",
        BinOp::BitXor => "^",
        BinOp::Shl => "<<",
        BinOp::Shr => ">>",
    }
}

/// How tightly a binary operator binds.
fn level(op: BinOp) -> u8 {
    match op {
        BinOp::Or => 1,
        BinOp::And => 2,
        BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => 3,
        BinOp::BitOr => 4,
        BinOp::BitXor => 5,
        BinOp::BitAnd => 6,
        BinOp::Shl | BinOp::Shr => 7,
        BinOp::Add | BinOp::Sub => 8,
        BinOp::Mul | BinOp::Div | BinOp::Rem => 9,
    }
}

fn grouped(e: &Expr) -> String {
    if operator(e).is_some() {
        format!("({})", expr_source(e))
    } else {
        expr_source(e)
    }
}

/// Whether the proof checker has not confirmed all that is claimed in `f`.
fn is_open(f: &FnDecl, facts: &crate::range::FnFacts, obligations: &[crate::proof::Obligation]) -> bool {
    use crate::proof::Kind;
    let proved: std::collections::HashSet<_> = obligations.iter().filter(|o| o.proved).map(|o| (o.kind, o.place)).collect();
    let ensures = f.ensures.iter().enumerate().map(|(i, c)| (Kind::Ensures, (c as *const Expr as usize, i)));
    let asserts = facts.asserts.iter().map(|a| (Kind::Assert, (a.0, 0)));
    let calls = facts.call_obligations.iter().map(|c| (Kind::Call, c.place));
    let is_known = |span: Span| obligations.iter().any(|o| o.kind == Kind::Invariant && o.span == span);
    ensures.chain(asserts).chain(calls).any(|claim| !proved.contains(&claim))
        || obligations.iter().any(|o| o.kind == Kind::Invariant && !o.proved)
        || facts.invariant_errors.iter().any(|(span, _)| !is_known(*span))
}

/// `expr_source` for a claim, some of which the compiler wrote.
pub fn claim_source(e: &Expr) -> String {
    let text = expr_source(e);
    if text.starts_with("0 <= __") {
        return "`decreases` gets smaller".to_string();
    }
    text
}

/// Renders an expression back to source for contract reports.
pub fn expr_source(e: &Expr) -> String {
    let e = e.written();
    match &e.kind {
        ExprKind::Int(n) => n.to_string(),
        ExprKind::Big(n) => n.to_string(),
        ExprKind::Float(x) => format!("{}", x),
        ExprKind::Str(s) => format!("{:?}", s),
        ExprKind::Bool(b) => b.to_string(),
        ExprKind::Var(n) => n.clone(),
        ExprKind::Unary(op, inner) => match op {
            UnOp::Neg => format!("-{}", grouped(inner)),
            UnOp::Not => format!("!{}", grouped(inner)),
        },
        ExprKind::Binary(op, l, r) => {
            let sym = op_text(*op);
            let paren = |x: &Expr, right: bool| match operator(x) {
                Some(o) if level(o) < level(*op) || (right && level(o) == level(*op)) => format!("({})", expr_source(x)),
                _ => expr_source(x),
            };
            format!("{} {} {}", paren(l, false), sym, paren(r, true))
        }
        ExprKind::Call(name, args) => {
            if let Some((lang, what)) = Lang::of(name) {
                return foreign::object_source(lang, what, args);
            }
            match (name.as_str(), args.as_slice()) {
                (crate::ast::JOIN, parts) => return texts::template(&parts.iter().collect::<Vec<_>>()),
                (crate::ast::ADD, parts) => return parts.iter().map(expr_source).collect::<Vec<_>>().join(" + "),
                (crate::ast::SHOW, [x]) => return expr_source(x),
                (crate::ast::SHOW, [x, Expr { kind: ExprKind::Str(layout), .. }]) => return format!("{}:{}", expr_source(x), layout),
                _ => {}
            }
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
        ExprKind::StructLit(n, _, fs) if n == NAMED => fs.iter().map(|(k, v)| format!("{} = {}", k, expr_source(v))).collect(),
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
        ExprKind::GenericMethod(base, m, targs, args) => {
            let targs: Vec<String> = targs.iter().map(|t| t.to_string()).collect();
            let args: Vec<String> = args.iter().map(expr_source).collect();
            format!("{}.{}<{}>({})", expr_source(base), m, targs.join(", "), args.join(", "))
        }
        ExprKind::Borrow(inner, m) => {
            format!("&{}{}", if *m { "mut " } else { "" }, expr_source(inner))
        }
        ExprKind::Cast(..) if e.byte().is_some() => e.byte().map(byte_text).unwrap_or_default(),
        ExprKind::Cast(inner, ty) => format!("{} as {}", grouped(inner), ty),
        ExprKind::Check(inner, _) => expr_source(inner),
        ExprKind::Try(inner) => format!("{}?", expr_source(inner)),
        ExprKind::Ui(_) => "ui { ... }".to_string(),
        ExprKind::Value(b) => match b.stmts.as_slice() {
            [Stmt { kind: StmtKind::If { cond, .. }, .. }] => format!("if {} {{ ... }}", expr_source(cond)),
            [Stmt { kind: StmtKind::Match { scrutinee, .. }, .. }] => format!("match {} {{ ... }}", expr_source(scrutinee)),
            _ => "{ ... }".to_string(),
        },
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
        StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => collect_expr_names(e, out),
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
        StmtKind::While { cond, invariants, body, .. } => {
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
        ExprKind::Var(n) | ExprKind::Call(n, _) | ExprKind::GenericCall(n, _, _) => out.push(n.clone()),
        ExprKind::Closure(cl) => {
            for st in &cl.body.stmts {
                collect_stmt_names(st, out);
            }
        }
        ExprKind::Value(b) => {
            for st in &b.stmts {
                collect_stmt_names(st, out);
            }
        }
        _ => {}
    }
    for x in e.children() {
        collect_expr_names(x, out);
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

/// The type of a constant expression; `IntLit` while only literals make it up.
fn const_type(e: &Expr, consts: &HashMap<String, (Type, ConstValue)>) -> Type {
    match &e.kind {
        ExprKind::Big(_) => Type::U64,
        ExprKind::Int(_) => Type::IntLit,
        ExprKind::Var(n) => consts.get(n).map_or(Type::IntLit, |(t, _)| t.clone()),
        ExprKind::Cast(_, t) => t.clone(),
        ExprKind::Unary(_, x) => const_type(x, consts),
        ExprKind::Binary(op, a, b) => match (op, const_type(a, consts)) {
            (BinOp::Shl | BinOp::Shr, t) if t != Type::IntLit => t,
            (_, t) => join(&t, &const_type(b, consts)),
        },
        ExprKind::Float(_) => Type::F64,
        _ => Type::Never,
    }
}

/// Evaluates a constant expression from literals and already-known constants.
pub fn eval_const_value(
    e: &Expr,
    consts: &HashMap<String, (Type, ConstValue)>,
    // The type the value goes to, which numbers without one take.
    want: &Type,
) -> Result<ConstValue, ConstEvalErr> {
    let ty = match const_type(e, consts) {
        Type::IntLit => want.clone(),
        t => t,
    };
    let unsigned = ty == Type::U64;
    // Literals on the way to a `u64` may pass below 0.
    let least = if unsigned && *want != Type::U64 { 0 } else { i64::MIN.into() };
    let most = if unsigned { u64::MAX.into() } else { i64::MAX.into() };
    let int = |n: i128| match (least..=most).contains(&n) {
        true => Ok(ConstValue::Int(n)),
        false => Err(ConstEvalErr::Msg("integer overflow in constant".to_string())),
    };
    let num = |v: &ConstValue| -> Result<f64, ConstEvalErr> {
        match v {
            ConstValue::Int(n) => Ok(*n as f64),
            ConstValue::Float(x) => Ok(*x),
            other => Err(ConstEvalErr::Msg(format!("expected a number, found {:?}", other))),
        }
    };
    match &e.kind {
        ExprKind::Int(n) => Ok(ConstValue::Int((*n).into())),
        ExprKind::Big(n) => Ok(ConstValue::Int((*n).into())),
        ExprKind::Float(x) => Ok(ConstValue::Float(*x)),
        ExprKind::Bool(b) => Ok(ConstValue::Bool(*b)),
        ExprKind::Str(s) => Ok(ConstValue::Str(s.clone())),
        ExprKind::Var(name) => match consts.get(name) {
            Some((_, v)) => Ok(v.clone()),
            None => Err(ConstEvalErr::Unresolved),
        },
        ExprKind::Unary(op, inner) => {
            let v = eval_const_value(inner, consts, &ty)?;
            match (op, v) {
                (UnOp::Neg, ConstValue::Int(n)) => int(-n),
                (UnOp::Neg, ConstValue::Float(x)) => Ok(ConstValue::Float(-x)),
                (UnOp::Not, ConstValue::Bool(b)) => Ok(ConstValue::Bool(!b)),
                (op, other) => Err(ConstEvalErr::Msg(format!("cannot apply {:?} to {:?}", op, other))),
            }
        }
        ExprKind::Binary(op, l, r) => {
            let a = eval_const_value(l, consts, &ty)?;
            let b = eval_const_value(r, consts, &ty)?;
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
                BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor | BinOp::Shl | BinOp::Shr => match (&a, &b) {
                    (ConstValue::Int(x), ConstValue::Int(y)) => op
                        .exact(*x, *y, unsigned)
                        .ok_or_else(|| ConstEvalErr::Msg("shift amount outside 0..=63 in constant".to_string()))
                        .and_then(int),
                    _ => Err(ConstEvalErr::Msg(format!("`{}` needs integer constants", op_text(*op)))),
                },
                BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Div | BinOp::Rem => {
                    if let (ConstValue::Int(x), ConstValue::Int(y)) = (&a, &b) {
                        let what = if *op == BinOp::Div { "division" } else { "remainder" };
                        op.exact(*x, *y, unsigned)
                            .ok_or_else(|| ConstEvalErr::Msg(format!("{} by zero in constant", what)))
                            .and_then(int)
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
            let v = eval_const_value(inner, consts, &Type::I64)?;
            fit_const_value(&v, ty).map_err(ConstEvalErr::Msg)
        }
        _ => Err(ConstEvalErr::Msg("not a constant expression".to_string())),
    }
}

/// The inclusive range of an integer type, if `t` is one.
pub fn int_type_range(t: &Type) -> Option<(i128, i128)> {
    let (lo, hi) = match t {
        Type::I8 => Some((i8::MIN as i64, i8::MAX as i64)),
        Type::I16 => Some((i16::MIN as i64, i16::MAX as i64)),
        Type::I32 => Some((i32::MIN as i64, i32::MAX as i64)),
        Type::I64 => Some((i64::MIN, i64::MAX)),
        Type::U8 => Some((0, u8::MAX as i64)),
        Type::U16 => Some((0, u16::MAX as i64)),
        Type::U32 => Some((0, u32::MAX as i64)),
        Type::U64 => return Some((0, u64::MAX.into())),
        _ => None,
    }?;
    Some((lo.into(), hi.into()))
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
        (Type::F32, ConstValue::Int(n)) => Ok(ConstValue::Float(*n as f32 as f64)),
        (Type::F32, ConstValue::Float(x)) => Ok(ConstValue::Float(*x as f32 as f64)),
        (Type::F64, ConstValue::Int(n)) => Ok(ConstValue::Float(*n as f64)),
        (Type::F64, ConstValue::Float(x)) => Ok(ConstValue::Float(*x)),
        (Type::Bool, ConstValue::Bool(b)) => Ok(ConstValue::Bool(*b)),
        (Type::Str, ConstValue::Str(s)) => Ok(ConstValue::Str(s.clone())),
        (_, other) => Err(format!("value {:?} does not match type `{}`", other, ty)),
    }
}
