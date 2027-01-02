//! Tree-walking interpreter for Saanru.
//!
//! This is the semantic reference for the language: it defines what a program
//! means. Contracts are checked here at every call boundary, and array
//! indexing is always bounds-checked. `tasks.rs` runs what may have to wait for
//! another task, and has everything else done here.

use crate::ast::*;
use crate::text::Layout;
use crate::check::Checked;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::OsString;
use std::rc::Rc;
use std::io::Write;

mod disk;
mod input;
mod port;
mod patterns;
pub mod tasks;

use input::{Ask, Input};

thread_local! {
    /// Command line arguments, set by the CLI before running.
    pub static ARGS: RefCell<Vec<OsString>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructData {
    pub name: Rc<str>,
    pub fields: Vec<(Rc<str>, Value)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumData {
    pub name: String,
    pub variant: String,
    pub payload: Vec<Value>,
}

/// The bytes of a text. What comes from outside need not be UTF-8, and stays as it is. They are
/// shared, so that to pass a long text costs no more than to pass a number.
pub type Text = Rc<Vec<u8>>;

#[derive(Debug, PartialEq)]
pub enum Value {
    Int(i64),
    /// A `u64` above `i64::MAX`; a smaller one is an `Int`.
    Big(u64),
    Float(f64),
    Bool(bool),
    Str(Text),
    /// Heap-allocated, growable string (the `String` type).
    OwnedStr(Text),
    Array(Vec<Value>),
    /// Shared until somebody writes to it, since a call takes a copy of what it is lent.
    Struct(Rc<StructData>),
    /// A reference to a caller's storage, shared for the duration of a call.
    Ref(Rc<RefCell<Value>>),
    /// Enum value: enum name, variant name, payload.
    Enum(Rc<EnumData>),
    /// A closure: parameters, body and captured environment.
    Closure(Rc<ClosureData>),
    /// Heap array: a handle to shared storage.
    Buffer(Rc<RefCell<Vec<Value>>>),
    /// NUL-terminated C string.
    CStr(Vec<u8>),
    /// Opaque C pointer.
    Ptr(usize),
    Tuple(Vec<Value>),
    /// Handle returned by `spawn`.
    Thread(i64),
    /// The `Handle` and the `Line` of `std::task`.
    Task(Rc<tasks::Handle>),
    Line(tasks::Queue),
    /// Its `PortEnd`: all threads of the program have the same one here.
    Port(Rc<port::Port>),
    /// The `Input` of `std::io`.
    Input(input::Shared),
    Unit,
}

#[derive(Clone, Debug)]
pub struct ClosureData {
    id: usize,
    /// Its place in `Interp::codes`.
    code: usize,
    captured: Vec<(String, Value)>,
}

/// A closure as it is written in the program.
struct Code<'a> {
    cl: &'a ClosureExpr,
    /// The function that it is in.
    home: &'a str,
    /// The names that it takes from outside.
    frees: Vec<String>,
    /// Which parameters are references.
    refs: Vec<bool>,
    /// Whether it may have to wait: see `tasks.rs`.
    waits: bool,
}

// Closures compare by identity: two closures with the same code and captured
// values are still distinct values.
impl PartialEq for ClosureData {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
    }
}

impl Value {
    /// A copy whose buffers are its own.
    fn with_own_storage(&self) -> Value {
        let all = |vs: &[Value]| vs.iter().map(Value::with_own_storage).collect::<Vec<_>>();
        match self {
            Value::Array(vs) => Value::Array(all(vs)),
            Value::Tuple(vs) => Value::Tuple(all(vs)),
            Value::Buffer(b) => Value::Buffer(Rc::new(RefCell::new(all(&b.borrow())))),
            Value::Struct(s) => {
                let mut s = s.clone();
                Rc::make_mut(&mut s).fields.iter_mut().for_each(|f| f.1 = f.1.with_own_storage());
                Value::Struct(s)
            }
            Value::Enum(e) => {
                Value::Enum(Rc::new(EnumData { name: e.name.clone(), variant: e.variant.clone(), payload: all(&e.payload) }))
            }
            // `std::task::on_thread` gives its closure on to `spawn`.
            Value::Closure(c) => {
                let mut c = (**c).clone();
                c.captured.iter_mut().for_each(|(_, v)| *v = v.with_own_storage());
                Value::Closure(Rc::new(c))
            }
            v => v.clone(),
        }
    }
}

impl Clone for Value {
    #[inline]
    fn clone(&self) -> Value {
        match self {
            Value::Int(n) => Value::Int(*n),
            Value::Big(n) => Value::Big(*n),
            Value::Float(x) => Value::Float(*x),
            Value::Bool(b) => Value::Bool(*b),
            Value::Str(s) => Value::Str(s.clone()),
            Value::OwnedStr(s) => Value::OwnedStr(s.clone()),
            Value::Array(items) => Value::Array(items.clone()),
            Value::Struct(sd) => Value::Struct(sd.clone()),
            Value::Ref(cell) => Value::Ref(cell.clone()),
            Value::Enum(ed) => Value::Enum(ed.clone()),
            Value::Closure(c) => Value::Closure(c.clone()),
            Value::Buffer(b) => Value::Buffer(b.clone()),
            Value::CStr(s) => Value::CStr(s.clone()),
            Value::Ptr(p) => Value::Ptr(*p),
            Value::Tuple(items) => Value::Tuple(items.clone()),
            Value::Thread(id) => Value::Thread(*id),
            Value::Task(t) => Value::Task(t.clone()),
            Value::Line(l) => Value::Line(l.clone()),
            Value::Port(p) => Value::Port(p.clone()),
            Value::Input(i) => Value::Input(i.clone()),
            Value::Unit => Value::Unit,
        }
    }
}

impl Value {
    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Int(_) | Value::Big(_) => "integer",
            Value::Float(_) => "float",
            Value::Bool(_) => "bool",
            Value::Str(_) => "str",
            Value::OwnedStr(_) => "String",
            Value::Array(_) => "array",
            Value::Struct(..) => "struct",
            Value::Ref(_) => "reference",
            Value::Enum(..) => "enum",
            Value::Closure(_) => "closure",
            Value::Buffer(_) => "Buffer",
            Value::CStr(_) => "CStr",
            Value::Ptr(_) | Value::Task(_) | Value::Line(_) | Value::Port(_) | Value::Input(_) => "Ptr",
            Value::Tuple(_) => "tuple",
            Value::Thread(_) => "Thread",
            Value::Unit => "()",
        }
    }

    /// `n` is in the range of an integer type.
    #[inline(always)]
    pub fn int(n: i128) -> Value {
        if n as i64 as i128 == n { Value::Int(n as i64) } else { Value::Big(n as u64) }
    }

    fn wide(&self) -> Option<i128> {
        match self {
            Value::Int(n) => Some((*n).into()),
            Value::Big(n) => Some((*n).into()),
            _ => None,
        }
    }

    fn as_num(&self) -> Option<f64> {
        match self {
            Value::Int(n) => Some(*n as f64),
            Value::Big(n) => Some(*n as f64),
            Value::Float(x) => Some(*x),
            _ => None,
        }
    }

    fn truthy(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    /// Adds what `print` writes for it to `out`.
    pub fn render(&self, out: &mut Vec<u8>) {
        let all = |out: &mut Vec<u8>, before: &str, vs: &[Value], after: &str| {
            out.extend_from_slice(before.as_bytes());
            for (i, v) in vs.iter().enumerate() {
                if i > 0 {
                    out.extend_from_slice(b", ");
                }
                v.render(out);
            }
            out.extend_from_slice(after.as_bytes());
        };
        let text = match self {
            Value::Str(s) | Value::OwnedStr(s) => return out.extend_from_slice(s),
            Value::CStr(s) => return out.extend_from_slice(s),
            Value::Ref(cell) => return cell.borrow().render(out),
            Value::Array(items) => return all(out, "[", items, "]"),
            Value::Tuple(items) => return all(out, "(", items, ")"),
            Value::Buffer(items) => return all(out, "Buffer[", &items.borrow(), "]"),
            Value::Enum(ed) if !ed.payload.is_empty() => return all(out, &format!("{}::{}(", ed.name, ed.variant), &ed.payload, ")"),
            Value::Struct(sd) => {
                out.extend_from_slice(format!("{} {{ ", sd.name).as_bytes());
                for (i, (k, v)) in sd.fields.iter().enumerate() {
                    out.extend_from_slice(format!("{}{}: ", if i > 0 { ", " } else { "" }, k).as_bytes());
                    v.render(out);
                }
                return out.extend_from_slice(b" }");
            }
            Value::Int(n) => n.to_string(),
            Value::Big(n) => n.to_string(),
            Value::Float(x) => float_text(*x, 6),
            Value::Bool(b) => b.to_string(),
            Value::Enum(ed) => format!("{}::{}", ed.name, ed.variant),
            Value::Closure(_) => "<closure>".to_string(),
            Value::Ptr(p) => format!("0x{:x}", p),
            Value::Thread(n) => format!("<thread {}>", n),
            Value::Task(_) | Value::Line(_) | Value::Port(_) => "<task>".to_string(),
            Value::Input(_) => "<input>".to_string(),
            Value::Unit => "()".to_string(),
        };
        out.extend_from_slice(text.as_bytes());
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ErrorKind {
    Type,
    Bounds,
    DivZero,
    Overflow,
    Contract,
    StackOverflow,
    /// Every task waits for another one.
    Deadlock,
    /// Not an error of its own: the task stops because of one in another task.
    Stopped,
    Unsupported,
    /// What native code may be able to do.
    NativeOnly,
    /// Not an error: `return`, `break` or `continue` inside a value, on its way
    /// from the middle of an expression to the enclosing block. See `jump`.
    Jump,
}

#[derive(Clone, Debug)]
pub struct RuntimeError {
    /// Line 0 for an error that belongs to no place.
    pub span: Span,
    pub fn_name: String,
    pub kind: ErrorKind,
    /// Bytes, as it may have a text of the program in it.
    pub msg: Vec<u8>,
    /// It came up in another thread.
    pub elsewhere: bool,
}

impl RuntimeError {
    /// Whether no `attempt` can catch it. Native code cannot go on after an overflow of the
    /// stack, and may be able to do what the interpreter does not support.
    fn ends_program(&self) -> bool {
        self.elsewhere || matches!(self.kind, ErrorKind::StackOverflow | ErrorKind::NativeOnly)
    }
}

/// The stack that the thread of an interpreter has to have. It recurses on calls of the program.
#[cfg(not(target_os = "wasi"))]
const STACK: usize = 512 << 20;

#[cfg(not(target_os = "wasi"))]
const STACK_LIMIT: usize = STACK - (32 << 20);

/// Leave space for the compiler, the final call and its diagnostics in the 8 MiB Wasm stack.
#[cfg(target_os = "wasi")]
const STACK_LIMIT: usize = 4 << 20;

#[cfg(not(target_os = "wasi"))]
pub fn on_stack<T: Send + 'static>(name: &str, run: impl FnOnce() -> T + Send + 'static) -> std::thread::Result<T> {
    std::thread::Builder::new().stack_size(STACK).spawn(run).expect(name).join()
}

#[cfg(target_os = "wasi")]
pub fn on_stack<T>(_: &str, run: impl FnOnce() -> T) -> std::thread::Result<T> {
    Ok(run())
}

/// Somewhere near the end of the stack that is in use.
#[inline(always)]
fn stack_here() -> usize {
    let here = 0u8;
    &here as *const u8 as usize
}

pub struct RunOptions {
    pub check_contracts: bool,
    pub max_depth: usize,
    /// The file that the program was started from.
    pub file: String,
}

impl ErrorKind {
    pub fn text(&self) -> &'static str {
        match self {
            ErrorKind::Type => "type",
            ErrorKind::Bounds => "bounds",
            ErrorKind::DivZero => "division by zero",
            ErrorKind::Overflow => "overflow",
            ErrorKind::Contract => "contract",
            ErrorKind::StackOverflow => "stack",
            ErrorKind::Deadlock => "deadlock",
            ErrorKind::Stopped => "task",
            ErrorKind::Unsupported | ErrorKind::NativeOnly | ErrorKind::Jump => "unsupported",
        }
    }
}

impl Default for RunOptions {
    fn default() -> Self {
        // WebAssembly engines also limit their own call stack, independently of linear memory.
        let max_depth = if cfg!(target_os = "wasi") { 96 } else { 20_000 };
        RunOptions { check_contracts: true, max_depth, file: String::new() }
    }
}

#[derive(Clone, Debug)]
pub struct RunStats {
    pub contract_checks: u64,
    pub function_calls: u64,
}

enum Flow {
    Normal,
    Return(Value),
    Break,
    Continue,
    /// The end of a branch of an `ExprKind::Value`.
    Give(Value),
}

/// Equality for variable names.
/// A plain `==` compiles to a `memcmp` call even for one-byte names; in hot loops
/// variable lookup compares a few short names per expression, so the first few lengths are
/// compared inline.
#[inline(always)]
fn name_eq(a: &str, b: &str) -> bool {
    let a = a.as_bytes();
    let b = b.as_bytes();
    if a.len() != b.len() {
        return false;
    }
    match a.len() {
        0 => true,
        1 => a[0] == b[0],
        2 => a[0] == b[0] && a[1] == b[1],
        3 => a[0] == b[0] && a[1] == b[1] && a[2] == b[2],
        4 => a[0] == b[0] && a[1] == b[1] && a[2] == b[2] && a[3] == b[3],
        5 => a[0] == b[0] && a[1] == b[1] && a[2] == b[2] && a[3] == b[3] && a[4] == b[4],
        6 => a[0] == b[0] && a[1] == b[1] && a[2] == b[2] && a[3] == b[3] && a[4] == b[4] && a[5] == b[5],
        7 => a[0] == b[0] && a[1] == b[1] && a[2] == b[2] && a[3] == b[3] && a[4] == b[4] && a[5] == b[5] && a[6] == b[6],
        8 => a[0] == b[0] && a[1] == b[1] && a[2] == b[2] && a[3] == b[3] && a[4] == b[4] && a[5] == b[5] && a[6] == b[6] && a[7] == b[7],
        _ => a == b,
    }
}

/// One flat slot stack with scope markers.
/// Binding a name never allocates:
/// names are borrowed from the AST, and scopes are cut back by truncation.
#[derive(Default)]
struct Env<'a> {
    slots: Vec<(Cow<'a, str>, Value)>,
    /// `&mut` locals awaiting write-back when their scope ends.
    pending: Vec<Pending<'a>>,
    /// Nesting depth of interpreter blocks.
    depth: usize,
}

/// What has to go back to a place that a variable or a struct holds as `&mut`.
struct Pending<'a> {
    /// The block at whose end that is.
    depth: usize,
    place: &'a Expr,
    cell: Rc<RefCell<Value>>,
    /// The indexes in the place as they were at the beginning: see `freeze`.
    frozen: Vec<(usize, Value)>,
}

/// The arguments of a call, and what has to go back to a place after it.
#[derive(Default)]
struct Given<'a> {
    vals: Vec<Value>,
    back: Vec<(&'a Expr, Rc<RefCell<Value>>)>,
}

impl<'a> Given<'a> {
    /// `&place` or, if `m`, `&mut place`, which has the value `v` now.
    fn lend(&mut self, place: &'a Expr, m: bool, v: Value) {
        let cell = Rc::new(RefCell::new(v));
        if m {
            self.back.push((place, cell.clone()));
        }
        self.vals.push(Value::Ref(cell));
    }
}

/// How things were where a block began.
struct Open {
    /// The number of variables.
    mark: usize,
    depth: usize,
    frozen: usize,
}

impl<'a> Env<'a> {
    fn new() -> Self {
        Env { slots: Vec::with_capacity(16), pending: Vec::new(), depth: 0 }
    }

    fn mark(&self) -> usize {
        self.slots.len()
    }

    fn rewind(&mut self, mark: usize) {
        self.slots.truncate(mark);
    }

    fn get(&self, name: &str) -> Option<&Value> {
        self.slots.iter().rev().find(|(k, _)| name_eq(k.as_ref(), name)).map(|(_, v)| v)
    }

    fn insert(&mut self, name: impl Into<Cow<'a, str>>, v: Value) {
        self.slots.push((name.into(), v));
    }

    fn get_mut(&mut self, name: &str) -> Option<&mut Value> {
        self.slots.iter_mut().rev().find(|(k, _)| name_eq(k.as_ref(), name)).map(|(_, v)| v)
    }

    /// Takes away the value of a variable that has handed it over. What a reference is of stays.
    #[cold]
    fn vacate(&mut self, name: &str) {
        if let Some(v) = self.get_mut(name).filter(|v| !matches!(v, Value::Ref(_))) {
            *v = Value::Unit;
        }
    }
}

/// `x` with that many decimals, as `saanru_f64_text` of the C backend writes it.
fn float_text(x: f64, decimals: usize) -> String {
    if x.is_nan() { "nan".to_string() } else { format!("{:.*}", decimals, x) }
}

/// The fewest digits that read back as `x`, found as in `saanru_string_shortest`: Rust
/// would now and then pick others.
fn shortest_text(x: f64) -> String {
    if !x.is_finite() {
        return float_text(x, 0);
    }
    // One more in the last place, for a power of two: it has more room above than below.
    let above = |text: &str| {
        if x.to_bits() << 12 != 0 {
            return String::new();
        }
        let mut b = text.as_bytes().to_vec();
        let end = text.find('e').unwrap_or(0);
        for d in b[..end].iter_mut().rev().filter(|d| d.is_ascii_digit()) {
            *d = if *d == b'9' { b'0' } else { *d + 1 };
            if *d != b'0' {
                break;
            }
        }
        String::from_utf8(b).unwrap_or_default()
    };
    let tries = (if x.is_normal() { 15 } else { 1 }..18).flat_map(|n: usize| {
        let text = format!("{:.*e}", n - 1, x.abs());
        let above = above(&text);
        [text, above]
    });
    let text = tries.into_iter().find(|t| t.parse() == Ok(x.abs())).unwrap_or_default();
    let (digits, e) = text.split_once('e').unwrap_or((&text, "0"));
    let (digits, e) = (digits.replace('.', ""), e.parse::<i32>().unwrap_or(0));
    let digits = match digits.trim_end_matches('0') {
        "" => "0",
        some => some,
    };
    let count = digits.len() as i32;
    let shown = if !(-4..=15).contains(&e) {
        let rest = if count > 1 { "." } else { "" };
        format!("{}{}{}e{}", &digits[..1], rest, &digits[1..], e)
    } else if e < 0 {
        format!("0.{}{}", "0".repeat(-e as usize - 1), digits)
    } else if count <= e + 1 {
        format!("{}{}", digits, "0".repeat((e + 1 - count) as usize))
    } else {
        format!("{}.{}", &digits[..e as usize + 1], &digits[e as usize + 1..])
    };
    if x.is_sign_negative() { format!("-{}", shown) } else { shown }
}

/// The number in a text such as `-1.5e3`, with white space around it or not.
fn parse_float(s: &[u8]) -> Option<f64> {
    let s = s.trim_ascii();
    // Rust also takes `inf` and `nan`.
    let plain = s.iter().all(|b| matches!(b, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E'));
    if plain { std::str::from_utf8(s).ok()?.parse().ok() } else { None }
}

/// What C sees of a text, which ends there before the first NUL.
fn c_text(s: &[u8]) -> &[u8] {
    s.split(|b| *b == 0).next().unwrap_or_default()
}

/// What the system calls a file, a variable or a command.
#[cfg(unix)]
fn os_text(s: &[u8]) -> &std::ffi::OsStr {
    std::os::unix::ffi::OsStrExt::from_bytes(c_text(s))
}

#[cfg(not(unix))]
fn os_text(s: &[u8]) -> std::ffi::OsString {
    String::from_utf8_lossy(c_text(s)).into_owned().into()
}

/// Whether byte `i` looks like one inside a character.
fn continues(s: &[u8], i: usize) -> bool {
    s.get(i).is_some_and(|b| b & 0xC0 == 0x80)
}

/// Whether it is inside one: a text that is no UTF-8 has bytes that only look like it.
fn splits(s: &[u8], i: usize) -> bool {
    let start = || (i.saturating_sub(3)..i).rev().find(|a| !continues(s, *a));
    continues(s, i) && start().is_some_and(|a| a + utf8_end(&s[a..s.len().min(a + 4)]) > i)
}

/// How many of these bytes are UTF-8 before the first that are not.
fn utf8_end(s: &[u8]) -> usize {
    std::str::from_utf8(s).map_or_else(|e| e.valid_up_to(), str::len)
}

/// A text for an error, as far as native code has room for it.
fn shown(s: &[u8]) -> &[u8] {
    let mut n = s.len().min(200);
    while n > 0 && splits(s, n) {
        n -= 1;
    }
    &s[..n]
}

/// The message of an error with a text of the program in it.
fn telling(before: &str, s: &[u8], after: &str) -> Vec<u8> {
    [before.as_bytes(), c_text(s), after.as_bytes()].concat()
}

fn no_number(s: &[u8], what: &str) -> Vec<u8> {
    telling("cannot parse `", shown(s), &format!("` as {}", what))
}

/// `{}` placeholders, with `{{` and `}}` escaping literal braces.
fn render_format(tmpl: &[u8], args: &[&[u8]]) -> Result<Vec<u8>, &'static str> {
    let mut out = Vec::with_capacity(tmpl.len());
    let (mut rest, mut args) = (tmpl, args.iter());
    while let [b, after @ ..] = rest {
        rest = after;
        // `{:>5}`. What does not read as a layout is text, as other braces are.
        if let (b'{', Some(b':')) = (b, after.first()) {
            let end = after.iter().position(|b| *b == b'}');
            let layout = end.and_then(|end| std::str::from_utf8(&after[1..end]).ok()).and_then(Layout::parse);
            if let (Some(end), Some(layout)) = (end, layout) {
                layout.add(layout.cut(args.next().ok_or("format: not enough arguments")?), false, &mut out);
                rest = &after[end + 1..];
                continue;
            }
        }
        match (b, after.first()) {
            (b'{', Some(b'{')) | (b'}', Some(b'}')) => out.push(*b),
            (b'{', Some(b'}')) => out.extend_from_slice(args.next().ok_or("format: not enough arguments")?),
            _ => {
                out.push(*b);
                continue;
            }
        }
        rest = &rest[1..];
    }
    if args.next().is_some() { Err("format: too many arguments") } else { Ok(out) }
}

/// The text of `v`, as `println` has it, or with a layout: see `SHOW`.
fn laid_out(v: &Value, layout: Option<&[u8]>) -> Vec<u8> {
    if let Value::Ref(cell) = v {
        return laid_out(&cell.borrow(), layout);
    }
    let mut out = Vec::new();
    let Some(layout) = layout.and_then(|l| std::str::from_utf8(l).ok()).and_then(Layout::parse) else {
        v.render(&mut out);
        return out;
    };
    let mut plain = Vec::new();
    match (v, layout.most) {
        (Value::Float(x), Some(n)) => plain = float_text(*x, n).into_bytes(),
        _ => v.render(&mut plain),
    }
    layout.add(if str_of(v).is_some() || matches!(v, Value::CStr(_)) { layout.cut(&plain) } else { &plain }, v.as_num().is_some(), &mut out);
    out
}

/// The interpreter can stand in for a subset of libc math so FFI programs
/// stay testable without a C toolchain. Anything else is native-only.
#[cfg(unix)]
/// Whether `call_extern` or `Interp::input` has an implementation of this C function.
pub fn knows_extern(symbol: &str) -> bool {
    symbol.starts_with("saanru_input_") || symbol.starts_with("saanru_port_") || symbol.starts_with("saanru_disk_") || matches!(symbol, "saanru_dir_entries" | "saanru_app_folder" | "saanru_app_is_told" | "saanru_app_is_bundled")
        || matches!(
            symbol,
            "atan2" | "hypot" | "cbrt" | "exp" | "log" | "log10" | "ceil" | "round" | "trunc" | "fmod" | "copysign" | "fmin" | "fmax" | "atoi"
        )
}

fn directory_names(path: &[u8], packed: bool) -> Value {
    if packed && path.contains(&0) { return text(Vec::new()); }
    let Ok(rd) = std::fs::read_dir(os_text(path)) else { return text(Vec::new()) };
    let mut names = Vec::new();
    for entry in rd {
        match entry {
            Ok(e) => names.push(e.file_name().into_encoded_bytes()),
            Err(_) if packed => return text(Vec::new()),
            Err(_) => {}
        }
    }
    names.sort_unstable();
    let mut result = names.join(&if packed { 0 } else { b'\n' });
    if packed { result.push(0); }
    text(result)
}

fn call_extern(symbol: &str, args: &[Value]) -> Option<Value> {
    if let ("saanru_dir_entries", [path]) = (symbol, args) {
        return Some(directory_names(str_of(path)?, true));
    }
    // A program that is interpreted is in no bundle.
    if symbol == "saanru_app_folder" {
        return Some(text(Vec::new()));
    }
    if let "saanru_app_is_told" | "saanru_app_is_bundled" = symbol { return Some(Value::Bool(symbol == "saanru_app_is_told")); }
    if symbol.starts_with("saanru_disk_") { return disk::call(symbol, args); }
    if symbol.starts_with("saanru_port_") {
        return port::call(symbol, args);
    }
    let num = |i: usize| -> Option<f64> {
        match args.get(i) {
            Some(Value::Int(n)) => Some(*n as f64),
            Some(Value::Big(n)) => Some(*n as f64),
            Some(Value::Float(x)) => Some(*x),
            _ => None,
        }
    };
    let (a, b) = (num(0), num(1));
    let r: f64 = match symbol {
        "atan2" => a?.atan2(b?),
        "hypot" => a?.hypot(b?),
        "cbrt" => a?.cbrt(),
        "exp" => a?.exp(),
        "log" => a?.ln(),
        "log10" => a?.log10(),
        "ceil" => a?.ceil(),
        "round" => a?.round(),
        "trunc" => a?.trunc(),
        "fmod" => a? % b?,
        "copysign" => a?.copysign(b?),
        "fmin" => a?.min(b?),
        "fmax" => a?.max(b?),
        "atoi" => match args.first() {
            Some(Value::CStr(s)) => {
                let n = std::str::from_utf8(s).ok().and_then(|s| s.trim().parse::<i32>().ok());
                return Some(Value::Int(n.unwrap_or(0).into()));
            }
            _ => return None,
        },
        _ => return None,
    };
    Some(Value::Float(r))
}

/// A `String` passed where a `str` is expected is viewed as a `str`.
/// Lists every builtin parameter position whose declared type is `str`.
fn coerce_str_args(name: &str, vals: &mut [Value]) {
    let positions: &[usize] = match name {
        "str_push" => &[1],
        "str_find" | "str_contains" => &[1],
        "str_from" | "cstr_from" => &[0],
        "file_read" => &[0, 3],
        "file_write" | "file_append" | "file_exists" | "file_size" | "is_file" | "is_dir"
        | "list_dir" | "remove_file" | "create_dir" => &[0],
        "env" | "exec" | "exec_status" => &[0],
        "assert" => &[1],
        _ => &[],
    };
    for &i in positions {
        if let Some(Value::OwnedStr(s)) = vals.get(i) {
            let s = s.clone();
            vals[i] = Value::Str(s);
        }
    }
}

/// Where `part` is in `s` from byte `from` on, or -1.
fn find_from(s: &[u8], part: &[u8], from: usize) -> i64 {
    let Some(mut rest) = s.get(from..) else { return -1 };
    let Some((first, more)) = part.split_first() else { return from as i64 };
    while let Some(i) = rest.iter().position(|b| b == first) {
        rest = &rest[i + 1..];
        if rest.starts_with(more) {
            return (s.len() - rest.len() - 1) as i64;
        }
    }
    -1
}

/// A file that was read up to `next`, and not to its end. The next piece comes from the same file,
/// even if its name belongs to another one by then: see `runtime/files.c`.
struct OpenFile {
    path: Vec<u8>,
    next: u64,
    file: std::fs::File,
}

/// The value of a type that has one without anything in it: see `check::has_empty`.
fn empty_value(t: &Type, checked: &Checked) -> Value {
    let all = |ts: &[Type]| ts.iter().map(|t| empty_value(t, checked)).collect::<Vec<_>>();
    match t {
        Type::Bool => Value::Bool(false),
        Type::Str => Value::Str(Text::default()),
        Type::String => Value::OwnedStr(Text::default()),
        Type::Ptr => Value::Ptr(0),
        Type::Unit => Value::Unit,
        t if t.is_float() => Value::Float(0.0),
        Type::App(..) => Value::Buffer(Rc::new(RefCell::new(Vec::new()))),
        Type::Array(el, n) => Value::Array(vec![empty_value(el, checked); *n]),
        Type::Tuple(items) => Value::Tuple(all(items)),
        Type::Named(n) => match checked.enums.get(n) {
            Some(variants) => {
                let (variant, payload) = &variants[0];
                Value::Enum(Rc::new(EnumData { name: n.clone(), variant: variant.clone(), payload: all(payload) }))
            }
            None => {
                let fields = checked.structs[n].iter().map(|(f, t)| (f.as_str().into(), empty_value(t, checked))).collect();
                Value::Struct(Rc::new(StructData { name: n.as_str().into(), fields }))
            }
        },
        _ => Value::Int(0),
    }
}

/// The fields of a struct before they get their values.
fn vacant_fields(decl: &[(Rc<str>, Type)]) -> Vec<(Rc<str>, Value)> {
    decl.iter().map(|(n, _)| (n.clone(), Value::Unit)).collect()
}

/// What `monotonic_ms` tells and `sleep_ms` waits for.
struct Clock {
    began: std::time::Instant,
    /// With `SAANRU_TEST_CLOCK`.
    test: Option<std::cell::Cell<TestTime>>,
}

const NO_WASI_TIMER: &str = "waiting on a timer is unavailable in the WASI interpreter";

#[cfg(not(target_os = "wasi"))]
fn process_id() -> u32 { std::process::id() }

#[cfg(target_os = "wasi")]
fn process_id() -> u32 { 0 }

/// Time that passes only while everybody waits: `tests/test_clock.h` is the same for native code,
/// and says why.
#[derive(Clone, Copy, Default)]
struct TestTime {
    ms: i64,
    asked: i64,
    rested: bool,
}

impl Clock {
    fn new() -> Clock {
        let test = std::env::var_os("SAANRU_TEST_CLOCK").map(|_| Default::default());
        Clock { began: std::time::Instant::now(), test }
    }

    /// In ns.
    fn now(&self) -> i64 {
        let Some(test) = &self.test else { return self.began.elapsed().as_nanos() as i64 };
        let mut t = test.get();
        let within = if t.rested { 999_999 } else { t.asked + 1 };
        t.asked += i64::from(!t.rested);
        t.rested = false;
        test.set(t);
        t.ms * 1_000_000 + within
    }

    /// The time in `ms` from now, or in 285 years if that is earlier.
    fn after(&self, ms: i64) -> i64 {
        self.now() + ms.min(9_000_000_000_000) * 1_000_000
    }

    fn rest(&self, until: i64) {
        let ns = until - self.now();
        match &self.test {
            _ if ns <= 0 => {}
            Some(t) => t.set(TestTime { ms: until / 1_000_000, rested: true, ..t.get() }),
            None => std::thread::sleep(std::time::Duration::from_nanos(ns as u64)),
        }
    }
}

/// Reading a field that holds a reference yields the referent.
fn deref_value(v: Value) -> Value {
    match v {
        Value::Ref(cell) => cell.borrow().clone(),
        other => other,
    }
}

/// A new `String`.
fn text(s: impl Into<Vec<u8>>) -> Value {
    Value::OwnedStr(Rc::new(s.into()))
}

/// A line without any `\r` at its end, for `read_line`.
fn trim_returns(line: Value) -> Value {
    let mut s = str_of(&line).unwrap_or_default();
    while let [rest @ .., b'\r'] = s {
        s = rest;
    }
    text(s)
}

fn str_of(v: &Value) -> Option<&[u8]> {
    match v {
        Value::Str(s) | Value::OwnedStr(s) => Some(s),
        _ => None,
    }
}

/// Equality treats `str` and `String` as the same text.
pub fn val_eq(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Str(x), Value::OwnedStr(y))
        | (Value::OwnedStr(x), Value::Str(y))
        | (Value::Str(x), Value::Str(y))
        | (Value::OwnedStr(x), Value::OwnedStr(y)) => x == y,
        (Value::Int(x), Value::Float(y)) | (Value::Float(y), Value::Int(x)) => (*x as f64) == *y,
        (Value::Big(x), Value::Float(y)) | (Value::Float(y), Value::Big(x)) => (*x as f64) == *y,
        (Value::Array(x), Value::Array(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| val_eq(p, q)),
        (Value::Tuple(x), Value::Tuple(y)) => x.len() == y.len() && x.iter().zip(y).all(|(p, q)| val_eq(p, q)),
        (Value::Struct(s1), Value::Struct(s2)) => {
            s1.name == s2.name
                && s1.fields.len() == s2.fields.len()
                && s1.fields.iter().zip(&s2.fields).all(|((k1, v1), (k2, v2))| k1 == k2 && val_eq(v1, v2))
        }
        (Value::Enum(e1), Value::Enum(e2)) => {
            e1.name == e2.name
                && e1.variant == e2.variant
                && e1.payload.len() == e2.payload.len()
                && e1.payload.iter().zip(&e2.payload).all(|(x, y)| val_eq(x, y))
        }
        _ => a == b,
    }
}

/// A step of `hash`, as `saanru_mix` of the C backend does it.
fn mix(h: u64, word: u64) -> u64 {
    let p = u128::from(h ^ word) * 0x9E37_79B9_7F4A_7C15;
    p as u64 ^ (p >> 64) as u64
}

/// `saanru_hash_text` of the C backend: eight bytes at a time, then the rest and the length.
fn hash_text(h: u64, s: &[u8]) -> u64 {
    let (mut h, mut rest) = (h, s);
    while let Some((word, after)) = rest.split_first_chunk::<8>() {
        h = mix(h, u64::from_le_bytes(*word));
        rest = after;
    }
    let mut last = [0; 8];
    last[..rest.len()].copy_from_slice(rest);
    last[7] = s.len() as u8;
    mix(h, u64::from_le_bytes(last))
}

fn hash_value(h: u64, v: &Value) -> u64 {
    match v {
        Value::Int(n) => mix(h, *n as u64),
        Value::Big(n) => mix(h, *n),
        Value::Bool(b) => mix(h, u64::from(*b)),
        Value::Str(s) | Value::OwnedStr(s) => hash_text(h, s),
        Value::Array(vs) | Value::Tuple(vs) => vs.iter().fold(h, hash_value),
        Value::Struct(s) => s.fields.iter().fold(h, |h, (_, v)| hash_value(h, v)),
        Value::Enum(e) => e.payload.iter().fold(hash_text(h, e.variant.as_bytes()), hash_value),
        Value::Ref(cell) => hash_value(h, &cell.borrow()),
        _ => h,
    }
}

/// If `v` is a `Vec`-like struct (a struct whose `buf` field is a Buffer),
/// returns its shared element storage.
fn vec_storage(v: &Value) -> Option<(Rc<RefCell<Vec<Value>>>, usize)> {
    match v {
        Value::Ref(cell) => vec_storage(&cell.borrow()),
        Value::Struct(sd) => {
            let (_, buf) = sd.fields.iter().find(|(k, _)| &**k == "buf")?;
            let Value::Buffer(b) = buf else { return None };
            let held = b.borrow().len();
            // The rest of the buffer holds fillers.
            let len = match sd.fields.iter().find(|(k, _)| &**k == "len") {
                Some((_, Value::Int(n))) => held.min(usize::try_from(*n).unwrap_or(0)),
                _ => held,
            };
            Some((b.clone(), len))
        }
        _ => None,
    }
}

/// The logical length of a `Vec`-like struct (its `len` field), which may be
/// smaller than the capacity of its backing buffer.
fn vec_len_of(v: &Value) -> Option<i64> {
    if let Value::Struct(sd) = v {
        for (k, val) in &sd.fields {
            if &**k == "len" {
                if let Value::Int(n) = val {
                    return Some(*n);
                }
            }
        }
    }
    None
}

fn unwrap_buffer(v: &Value) -> Option<Rc<RefCell<Vec<Value>>>> {
    match v {
        Value::Buffer(b) => Some(b.clone()),
        Value::Ref(cell) => match &*cell.borrow() {
            Value::Buffer(b) => Some(b.clone()),
            _ => None,
        },
        _ => None,
    }
}

fn truncate_int(n: i128, ty: &Type) -> i128 {
    match ty {
        Type::I8 => (n as i8).into(),
        Type::I16 => (n as i16).into(),
        Type::I32 => (n as i32).into(),
        Type::U8 => (n as u8).into(),
        Type::U16 => (n as u16).into(),
        Type::U32 => (n as u32).into(),
        Type::U64 => (n as u64).into(),
        _ => (n as i64).into(),
    }
}

/// FNV-1a: name lookups dominate, and SipHash is overkill for them.
#[derive(Default, Clone, Copy)]
struct FnvBuild;

struct Fnv(u64);

impl std::hash::Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 ^= *b as u64;
            self.0 = self.0.wrapping_mul(0x100000001b3);
        }
    }

    /// For addresses, whose lowest bits are all the same.
    fn write_usize(&mut self, n: usize) {
        let mixed = (self.0 ^ n as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
        self.0 = mixed ^ (mixed >> 32);
    }
}

impl std::hash::BuildHasher for FnvBuild {
    type Hasher = Fnv;

    fn build_hasher(&self) -> Fnv {
        Fnv(0xcbf29ce484222325)
    }
}

type FnvMap<K, V> = HashMap<K, V, FnvBuild>;

/// What the tables about the program call an expression, a statement, a block or a function.
fn address<T>(node: &T) -> usize {
    node as *const T as usize
}

/// The value at `e`, or any element of the same array: enough to know its type.
fn reach<'v>(e: &Expr, env: &'v Env) -> Option<&'v Value> {
    match &e.kind {
        ExprKind::Var(n) => env.get(n),
        ExprKind::Index(b, _) => match reach(b, env)? {
            Value::Array(items) => items.first(),
            _ => None,
        },
        ExprKind::Field(b, field) => match reach(b, env)? {
            Value::Struct(sd) => sd.fields.iter().find(|(k, _)| **k == **field).map(|(_, v)| v),
            Value::Tuple(items) => items.get(field.parse::<usize>().ok()?),
            _ => None,
        },
        _ => None,
    }
}

/// Appends to the string at `place`, a variable or field of one, whose variable
/// holds `root`; false when there is no string.
fn append(root: &mut Value, place: &Expr, more: &[u8]) -> bool {
    fn at(v: &mut Value, place: &Expr, then: &mut dyn FnMut(&mut Value) -> bool) -> bool {
        match &place.kind {
            ExprKind::Field(base, field) => at(v, base, &mut |v| match v {
                Value::Struct(sd) => Rc::make_mut(sd).fields.iter_mut().find(|(k, _)| **k == **field).is_some_and(|(_, v)| through(v, then)),
                Value::Tuple(items) => field.parse::<usize>().ok().and_then(|i| items.get_mut(i)).is_some_and(|v| through(v, then)),
                _ => false,
            }),
            _ => through(v, then),
        }
    }
    fn through(v: &mut Value, then: &mut dyn FnMut(&mut Value) -> bool) -> bool {
        match v {
            Value::Ref(cell) => through(&mut cell.borrow_mut(), then),
            v => then(v),
        }
    }
    at(root, place, &mut |v| match v {
        Value::OwnedStr(s) => {
            Rc::make_mut(s).extend_from_slice(more);
            true
        }
        _ => false,
    })
}

/// Whether both are the same variable, or the same field of one.
fn same_place(a: &Expr, b: &Expr) -> bool {
    match (&a.kind, &b.kind) {
        (ExprKind::Var(x), ExprKind::Var(y)) => x == y,
        (ExprKind::Field(x, f), ExprKind::Field(y, g)) => f == g && same_place(x, y),
        _ => false,
    }
}

/// What each task has for itself.
#[derive(Default)]
struct Own<'a> {
    depth: usize,
    fn_stack: Vec<&'a str>,
    /// Set while an `ErrorKind::Jump` is on its way.
    jump: Option<Flow>,
    /// Indexes evaluated ahead of the place they belong to, by the address of
    /// the expression. See `freeze`.
    frozen: Vec<(usize, Value)>,
    /// How many `attempt`s are around what runs now.
    attempts: usize,
    /// Values that no variable has, and that stay until the statement ends: see `tasks.rs`.
    temps: Vec<Value>,
}

impl Own<'_> {
    /// How deep this is, for `back_to`.
    fn mark(&self) -> (usize, usize, usize) {
        (self.depth, self.fn_stack.len(), self.temps.len())
    }

    /// Leaves the functions that an error came out of.
    fn back_to(&mut self, (depth, calls, temps): (usize, usize, usize)) {
        self.depth = depth;
        self.fn_stack.truncate(calls);
        self.temps.truncate(temps);
    }
}

pub struct Interp<'a> {
    fns: FnvMap<String, &'a FnDecl>,
    variants: FnvMap<String, String>,
    structs: HashMap<String, Rc<Vec<(Rc<str>, Type)>>>,
    opts: RunOptions,
    /// `stack_here` when the program began.
    stack: usize,
    /// Of the task whose turn it is.
    own: Own<'a>,
    stats: RunStats,
    next_closure: usize,
    /// The closures that there was a value of, and where in this list each is, by address.
    codes: Vec<Rc<Code<'a>>>,
    code_at: FnvMap<usize, usize>,
    next_thread: i64,
    /// So many threads have started that are not done: each inside of the one before.
    threads: usize,
    clock: Rc<Clock>,
    waits: Rc<tasks::Waits>,
    stdin: input::Shared,
    doors: Rc<tasks::Doors>,
    /// How the last call that read went: 1 for a text, 0 for the end, -1 for an error.
    went: i64,
    /// Expressions whose checks native code leaves out.
    proved: std::collections::HashSet<usize>,
    /// See `Checked::thread_reads`.
    thread_reads: std::collections::HashSet<(usize, String)>,
    /// What the new places of a `buffer_grow` hold, by address of the call. See
    /// `Checked::vacant`.
    vacant: HashMap<usize, Value>,
    open_files: Vec<Option<OpenFile>>,
    open_turn: usize,
    /// Reusable call environments: one allocation per depth instead of per call.
    env_pool: Vec<Env<'a>>,
    /// Which parameters of each function are references.
    ref_params: FnvMap<String, Rc<Vec<bool>>>,
    /// Top-level constants.
    consts: FnvMap<String, Value>,
    out: Box<dyn Write>,
}

impl<'a> Interp<'a> {
    pub fn new(program: &'a Program, checked: &Checked, opts: RunOptions, out: Box<dyn Write>) -> Self {
        let mut fns = FnvMap::default();
        let mut variants = FnvMap::default();
        let mut ref_params: FnvMap<String, Rc<Vec<bool>>> = FnvMap::default();
        for item in &program.items {
            match item {
                Item::Fn(f) => {
                    fns.insert(f.name.clone(), f);
                    let refs: Vec<bool> = f.params.iter().map(|(_, t)| matches!(t, Type::Ref(..))).collect();
                    if refs.iter().any(|r| *r) {
                        ref_params.insert(f.name.clone(), Rc::new(refs));
                    }
                }
                Item::Enum(en) => {
                    for (vname, _) in &en.variants {
                        variants.insert(format!("{}::{}", en.name, vname), en.name.clone());
                    }
                }
                _ => {}
            }
        }
        let mut consts: FnvMap<String, Value> = FnvMap::default();
        for (name, (_, val)) in &checked.consts {
            let v = match val {
                crate::ast::ConstValue::Int(n) => Value::int(*n),
                crate::ast::ConstValue::Float(x) => Value::Float(*x),
                crate::ast::ConstValue::Bool(b) => Value::Bool(*b),
                crate::ast::ConstValue::Str(s) => Value::Str(Rc::new(s.as_bytes().to_vec())),
            };
            consts.insert(name.clone(), v);
        }
        // Proofs may rest on contracts, which `--no-check` leaves out.
        let proved = if opts.check_contracts {
            checked.proved_bounds.union(&checked.proved_arith).copied().collect()
        } else {
            Default::default()
        };
        Interp {
            fns,
            variants,
            consts,
            structs: checked.structs.iter().map(|(n, fields)| (n.clone(), Rc::new(fields.iter().map(|(f, t)| (f.as_str().into(), t.clone())).collect()))).collect(),
            opts,
            stack: 0,
            own: Own::default(),
            stats: RunStats { contract_checks: 0, function_calls: 0 },
            next_closure: 0,
            codes: Vec::new(),
            code_at: FnvMap::default(),
            next_thread: 0,
            threads: 0,
            clock: Rc::new(Clock::new()),
            waits: Rc::new(tasks::Waits::of(program, checked)),
            stdin: Rc::new(RefCell::new(Input::stdin())),
            doors: Rc::default(),
            went: 0,
            proved,
            thread_reads: checked.thread_reads.clone(),
            vacant: checked.vacant.iter().map(|(at, t)| (*at, empty_value(t, checked))).collect(),
            open_files: (0..8).map(|_| None).collect(),
            open_turn: 0,
            env_pool: Vec::new(),
            ref_params,
            out,
        }
    }

    /// Runs a zero-argument function by name (used by `saanru test`).
    pub fn run_named(&mut self, name: &str) -> Result<Value, RuntimeError> {
        // An earlier call may have ended in the middle.
        self.own = Own::default();
        match self.fns.get(name).copied() {
            Some(decl) => self.run(decl),
            None => Err(self.err(Span::default(), ErrorKind::Unsupported, format!("unknown function `{}`", name))),
        }
    }

    pub fn run_main(&mut self) -> Result<Value, RuntimeError> {
        let main = self.fns.get("main").copied().expect("checker guarantees main exists");
        self.run(main)
    }

    fn run(&mut self, decl: &'a FnDecl) -> Result<Value, RuntimeError> {
        self.stack = stack_here();
        if self.waits.at(decl) { self.take_turns(tasks::Work::Fn(decl)) } else { self.call_decl(decl, Vec::new(), decl.span) }
    }

    pub fn stats(&self) -> &RunStats {
        &self.stats
    }

    pub fn flush(&mut self) {
        let _ = self.out.flush();
    }

    fn err(&self, span: Span, kind: ErrorKind, msg: impl Into<Vec<u8>>) -> RuntimeError {
        RuntimeError {
            span,
            fn_name: self.own.fn_stack.last().map(|s| s.to_string()).unwrap_or_else(|| "<top>".to_string()),
            kind,
            msg: msg.into(),
            elsewhere: false,
        }
    }

    fn unknown(&self, name: &str, span: Span) -> RuntimeError {
        let msg = match crate::ast::Lang::of(name) {
            Some((lang, _)) => format!("the interpreter has no {}; `saanru run` without `--interp` has", lang.name()),
            None => format!("unknown function `{}`", name),
        };
        self.err(span, ErrorKind::NativeOnly, msg)
    }

    fn call(&mut self, name: &str, args: Vec<Value>, call_span: Span) -> Result<Value, RuntimeError> {
        match self.fns.get(name).copied() {
            Some(decl) => self.call_decl(decl, args, call_span),
            None => Err(self.unknown(name, call_span)),
        }
    }

    fn call_decl(&mut self, decl: &'a FnDecl, args: Vec<Value>, call_span: Span) -> Result<Value, RuntimeError> {
        if decl.is_extern {
            let symbol = decl.c_symbol.as_ref().unwrap_or(&decl.name);
            return self.input(symbol, &args).or_else(|| call_extern(symbol, &args)).ok_or_else(|| {
                self.err(call_span, ErrorKind::NativeOnly, format!("extern function `{}` is not available in the interpreter", symbol))
            });
        }
        let mut env = self.enter(decl, args, call_span)?;
        // The same expression in this call is another evaluation.
        let frozen = std::mem::take(&mut self.own.frozen);
        let flow = self.exec_block(&decl.body, &mut env)?;
        self.own.frozen = frozen;
        let result = self.leave(decl, flow, &mut env, call_span)?;
        self.recycle(env);
        Ok(result)
    }

    /// Begins a call: binds the parameters and checks each `requires`.
    fn enter(&mut self, decl: &'a FnDecl, args: Vec<Value>, call_span: Span) -> Result<Env<'a>, RuntimeError> {
        let name = decl.name.as_str();
        if self.is_too_deep() {
            return Err(self.err(
                call_span,
                ErrorKind::StackOverflow,
                format!("call depth limit ({}) reached while calling `{}`", self.own.depth, name),
            ));
        }
        self.stats.function_calls += 1;
        self.own.depth += 1;
        self.own.fn_stack.push(name);

        let mut env: Env<'a> = self.env_pool.pop().unwrap_or_else(Env::new);
        let mut args = args.into_iter();
        for (pname, pty) in decl.params.iter() {
            let raw = args.next().unwrap_or(Value::Unit);
            // coerce only changes values for float and str parameters.
            let coerced = match pty {
                Type::Str | Type::F64 | Type::F32 => self.coerce(raw, pty, call_span)?,
                _ => raw,
            };
            env.insert(pname.as_str(), coerced);
        }

        if self.opts.check_contracts {
            for c in &decl.requires {
                self.stats.contract_checks += 1;
                let v = self.eval(c, &mut env)?;
                if v.truthy() != Some(true) {
                    self.own.depth -= 1;
                    let e = self.err(
                        c.span,
                        ErrorKind::Contract,
                        format!(
                            "precondition violated in `{}`: requires {{ {} }}",
                            name,
                            crate::check::expr_source(c)
                        ),
                    );
                    self.own.fn_stack.pop();
                    return Err(e);
                }
            }
        }
        Ok(env)
    }

    /// Whether there is no room for another call. How much one takes depends on what is around
    /// it, so the stack can be full before the limit of the calls is reached.
    #[inline]
    fn is_too_deep(&self) -> bool {
        self.own.depth >= self.opts.max_depth || self.stack.saturating_sub(stack_here()) > STACK_LIMIT
    }

    /// Ends a call, whose body has run: checks each `ensures`, and gives the result.
    fn leave(&mut self, decl: &'a FnDecl, flow: Flow, env: &mut Env<'a>, call_span: Span) -> Result<Value, RuntimeError> {
        let mut result = match flow {
            Flow::Return(v) => v,
            _ => Value::Unit,
        };
        if matches!(decl.ret, Type::Str | Type::F64 | Type::F32) {
            result = self.coerce(result, &decl.ret, call_span)?;
        }

        if self.opts.check_contracts {
            for c in &decl.ensures {
                self.stats.contract_checks += 1;
                let mark = env.mark();
                env.insert("result", result.clone());
                let v = self.eval(c, env)?;
                env.rewind(mark);
                if v.truthy() != Some(true) {
                    self.own.depth -= 1;
                    let e = self.err(
                        c.span,
                        ErrorKind::Contract,
                        format!(
                            "postcondition violated in `{}`: ensures {{ {} }}",
                            decl.name,
                            crate::check::expr_source(c)
                        ),
                    );
                    self.own.fn_stack.pop();
                    return Err(e);
                }
            }
        }

        self.own.depth -= 1;
        self.own.fn_stack.pop();
        Ok(result)
    }

    /// Keeps the room that `env` has for the next call.
    fn recycle(&mut self, mut env: Env<'a>) {
        env.slots.clear();
        env.pending.clear();
        self.env_pool.push(env);
    }

    #[inline]
    fn coerce(&self, v: Value, ty: &Type, span: Span) -> Result<Value, RuntimeError> {
        match (v, ty) {
            (Value::Int(n), Type::F32) => Ok(Value::Float(n as f32 as f64)),
            (Value::Int(n), t) if t.is_float() => Ok(Value::Float(n as f64)),
            (Value::Big(n), Type::F32) => Ok(Value::Float(n as f32 as f64)),
            (Value::Big(n), t) if t.is_float() => Ok(Value::Float(n as f64)),
            (v, Type::Unit) => Ok(v),
            (v, t) if matches!(t, Type::Str) => match v {
                Value::Str(_) => Ok(v),
                // A String can be viewed as a str: only read, never stored.
                Value::OwnedStr(s) => Ok(Value::Str(s)),
                other => Err(self.err(span, ErrorKind::Type, format!("expected str, found {}", other.type_name()))),
            },
            (v, _) => Ok(v),
        }
    }

    fn exec_block(&mut self, b: &'a Block, env: &mut Env<'a>) -> Result<Flow, RuntimeError> {
        let open = self.open(env);
        let mut result = Flow::Normal;
        for s in &b.stmts {
            match self.exec_stmt(s, env) {
                Ok(Flow::Normal) => {}
                Ok(flow) => {
                    result = flow;
                    break;
                }
                Err(e) if e.kind == ErrorKind::Jump => {
                    result = self.own.jump.take().unwrap_or(Flow::Normal);
                    break;
                }
                Err(e) => return Err(e),
            }
        }
        self.close(open, env)?;
        Ok(result)
    }

    fn open(&self, env: &mut Env) -> Open {
        env.depth += 1;
        Open { mark: env.mark(), depth: env.depth, frozen: self.own.frozen.len() }
    }

    fn close(&mut self, open: Open, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        // `&mut` locals write back when their scope ends, which is also when
        // the borrow checker stops considering the borrow active. Entries
        // already flushed early are gone.
        let mut i = env.pending.len();
        while i > 0 {
            i -= 1;
            if env.pending[i].depth >= open.depth {
                let p = env.pending.remove(i);
                self.give_back(p, env)?;
            }
        }
        self.own.frozen.truncate(open.frozen);
        env.depth -= 1;
        env.rewind(open.mark);
        Ok(())
    }

    /// Writes what became of a `&mut` to the place that it is of.
    fn give_back(&mut self, p: Pending<'a>, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        let v = p.cell.borrow().clone();
        let frozen = self.own.frozen.len();
        self.own.frozen.extend(p.frozen);
        self.assign(p.place, v, env)?;
        self.own.frozen.truncate(frozen);
        Ok(())
    }

    /// `&place` or, if `m`, `&mut place`, for more than a call. It has the value `v`, and its
    /// indexes are those from number `frozen` on.
    fn lent(&mut self, place: &'a Expr, m: bool, v: Value, frozen: usize, env: &mut Env<'a>) -> Value {
        let frozen = self.own.frozen.split_off(frozen);
        let cell = Rc::new(RefCell::new(if m { v } else { tasks::seen(v) }));
        if m {
            env.pending.push(Pending { depth: env.depth, place, cell: cell.clone(), frozen });
        }
        Value::Ref(cell)
    }

    /// What `target = value` appends to the text at `target`, if that is all that it does.
    fn grows(&self, target: &Expr, value: &'a Expr, env: &Env) -> Option<&'a Expr> {
        match &value.kind {
            ExprKind::Call(name, args) if name == "str_push" && args.len() == 2 && same_place(target, &args[0]) => {
                Some(&args[1]).filter(|_| !self.fns.contains_key(name) && env.get(name).is_none())
            }
            _ => None,
        }
    }

    fn grow(&mut self, target: &'a Expr, more: &Value, span: Span, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        let root = root_name(target).unwrap_or_default();
        self.flush_pending_for(root, env)?;
        if let (Some(v), Some(more)) = (env.get_mut(root), str_of(more)) {
            if append(v, target, more) {
                return Ok(());
            }
        }
        Err(self.err(span, ErrorKind::Type, "str_push expects strings".to_string()))
    }

    /// `target = v`.
    fn set(&mut self, target: &'a Expr, v: Value, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        // Fast path for plain variables: one slot lookup instead of
        // root_name + lookup + lvalue + lookup.
        if let ExprKind::Var(name) = &target.kind {
            if !env.pending.is_empty() {
                self.flush_pending_for(name, env)?;
            }
            match env.get_mut(name) {
                Some(Value::Ref(cell)) => {
                    let cell = cell.clone();
                    *cell.borrow_mut() = v;
                    return Ok(());
                }
                Some(slot) => {
                    *slot = v;
                    return Ok(());
                }
                None => {}
            }
        }
        self.assign(target, v, env)
    }

    fn exec_stmt(&mut self, s: &'a Stmt, env: &mut Env<'a>) -> Result<Flow, RuntimeError> {
        match &s.kind {
            StmtKind::Let { name, ty, init, .. } => {
                let v = if let ExprKind::Borrow(place, m) = &init.kind {
                    let frozen = self.own.frozen.len();
                    self.freeze(place, *m, env)?;
                    let v = self.eval(place, env)?;
                    self.lent(place, *m, v, frozen, env)
                } else {
                    let v = self.eval(init, env)?;
                    match ty {
                        Some(t) => self.coerce(v, t, init.span)?,
                        None => v,
                    }
                };
                env.insert(name.as_str(), v);
                Ok(Flow::Normal)
            }
            StmtKind::Assign { target, value } => {
                // `s = str_push(s, t)` grows `s` where it is.
                if let Some(more) = self.grows(target, value, env) {
                    let more = self.eval(more, env)?;
                    self.grow(target, &more, value.span, env)?;
                    return Ok(Flow::Normal);
                }
                let v = self.eval(value, env)?;
                self.set(target, v, env)?;
                Ok(Flow::Normal)
            }
            StmtKind::Expr(e) => {
                self.eval(e, env)?;
                Ok(Flow::Normal)
            }
            StmtKind::Return(v) => {
                let val = match v {
                    Some(Expr { kind: ExprKind::Borrow(place, false), .. }) => {
                        // A shared origin stays frozen while the returned view is live.
                        Value::Ref(Rc::new(RefCell::new(self.eval(place, env)?)))
                    }
                    Some(e) => self.eval(e, env)?,
                    None => Value::Unit,
                };
                Ok(Flow::Return(val))
            }
            StmtKind::If { cond, then_block, else_block } => {
                let c = self.eval_quick(cond, env)?;
                match c.truthy() {
                    Some(true) => self.exec_block(then_block, env),
                    Some(false) => match else_block {
                        Some(b) => self.exec_block(b, env),
                        None => Ok(Flow::Normal),
                    },
                    None => Err(self.err(cond.span, ErrorKind::Type, format!("`if` condition is {}, not bool", c.type_name()))),
                }
            }
            StmtKind::While { cond, body, .. } => {
                loop {
                    let c = self.eval_quick(cond, env)?;
                    match c.truthy() {
                        Some(true) => {}
                        Some(false) => break,
                        None => {
                            return Err(self.err(
                                cond.span,
                                ErrorKind::Type,
                                format!("`while` condition is {}, not bool", c.type_name()),
                            ))
                        }
                    }
                    match self.exec_block(body, env)? {
                        Flow::Normal | Flow::Continue => {}
                        Flow::Break => break,
                        flow => return Ok(flow),
                    }
                }
                Ok(Flow::Normal)
            }
            StmtKind::Give(e) => Ok(Flow::Give(self.eval(e, env)?)),
            StmtKind::Break => Ok(Flow::Break),
            StmtKind::Continue => Ok(Flow::Continue),
            StmtKind::Block(b) => self.exec_block(b, env),
            StmtKind::Match { scrutinee, arms } => {
                let mut value = self.eval(scrutinee, env)?;
                let mark = env.mark();
                for arm in arms {
                    for p in patterns::Ways::of(arm) {
                        if !patterns::declare(&p, &value, env) {
                            continue;
                        }
                        if let Some(guard) = arm.guard() {
                            if self.eval_quick(guard, env)?.truthy() != Some(true) {
                                env.rewind(mark);
                                continue;
                            }
                        }
                        if self.waits.parts(s) {
                            patterns::take_bound(&mut value, &p);
                        }
                        let flow = self.exec_block(&arm.body, env);
                        env.rewind(mark);
                        return flow;
                    }
                }
                Err(self.no_arm(scrutinee))
            }
            // The `match` has looked at it.
            StmtKind::Guard(_) => Ok(Flow::Normal),
        }
    }

    #[cold]
    fn no_arm(&self, scrutinee: &Expr) -> RuntimeError {
        self.err(scrutinee.span, ErrorKind::Type, "no match arm matched")
    }

    /// The value of an index: the one `freeze` kept, if it did.
    #[inline]
    fn index_value(&mut self, idx: &'a Expr, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        let key = address(idx);
        match self.own.frozen.iter().rev().find(|(k, _)| *k == key) {
            Some((_, v)) => Ok(v.clone()),
            None => self.eval_quick(idx, env),
        }
    }

    /// Evaluates the indexes inside the place of a variable now, left to right, and once: the
    /// place is read, and maybe written, later. Without `all`, only indexes
    /// that run code, unless the order of all of them shows. The caller truncates `frozen` when
    /// done. A part of what a call gives is no place: what comes first there is the call.
    fn freeze(&mut self, place: &'a Expr, all: bool, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        if root_name(place).is_none() {
            return Ok(());
        }
        self.freeze_each(place, all || order_shows(place), env)
    }

    fn freeze_each(&mut self, place: &'a Expr, all: bool, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        match &place.kind {
            ExprKind::Field(base, _) => self.freeze_each(base, all, env),
            ExprKind::Index(base, idx) => {
                self.freeze_each(base, all, env)?;
                if self.freezes(idx, all) {
                    let v = self.eval(idx, env)?;
                    self.own.frozen.push((address(&**idx), v));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    /// Whether `freeze` has to evaluate this index.
    fn freezes(&self, idx: &Expr, all: bool) -> bool {
        let key = address(idx);
        !matches!(idx.kind, ExprKind::Int(_)) && (all || crate::range::contains_call(idx)) && !self.own.frozen.iter().any(|(k, _)| *k == key)
    }

    /// Before a part of something that `base` leads to is read: the first index on the way comes
    /// first. Gives how many were frozen before.
    #[inline]
    fn in_order(&mut self, e: &'a Expr, base: &Expr, env: &mut Env<'a>) -> Result<usize, RuntimeError> {
        let frozen = self.own.frozen.len();
        if matches!(base.kind, ExprKind::Index(..) | ExprKind::Field(..)) {
            self.freeze(e, false, env)?;
        }
        Ok(frozen)
    }

    fn lvalue<'b>(&mut self, e: &'a Expr, env: &'b mut Env<'a>) -> Result<&'b mut Value, RuntimeError> {
        match &e.kind {
            ExprKind::Var(name) => {
                self.flush_pending_for(name, env)?;
                env.get_mut(name)
                    .ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("unknown variable `{}`", name)))
            }
            ExprKind::Index(base, idx) => {
                let idx_val = self.index_value(idx, env)?;
                let base_val = self.lvalue(base, env)?;
                let i = self.index_int(&idx_val, idx, e)?;
                match base_val {
                    Value::Array(items) => {
                        let len = items.len();
                        if i < 0 || i as u64 >= len as u64 {
                            return Err(self.missed(e, ErrorKind::Bounds, format!("index {} out of bounds for array of length {}", i, len),
                            ));
                        }
                        Ok(&mut items[i as usize])
                    }
                    other => Err(self.err(e.span, ErrorKind::Type, format!("cannot index {}", other.type_name()))),
                }
            }
            ExprKind::Field(base, field) => {
                let base_val = self.lvalue(base, env)?;
                match base_val {
                    Value::Tuple(items) => match field.parse::<usize>() {
                        Ok(i) => items
                            .get_mut(i)
                            .ok_or_else(|| self.err(e.span, ErrorKind::Bounds, format!("tuple has no field `{}`", field))),
                        Err(_) => Err(self.err(e.span, ErrorKind::Type, format!("tuple has no field `{}`", field))),
                    },
                    Value::Struct(sd) => Rc::make_mut(sd)
                        .fields
                        .iter_mut()
                        .find(|(k, _)| **k == **field)
                        .map(|(_, v)| v)
                        .ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("no field `{}`", field))),
                    other => Err(self.err(e.span, ErrorKind::Type, format!("cannot access field on {}", other.type_name()))),
                }
            }
            _ => Err(self.err(e.span, ErrorKind::Type, "invalid assignment target".to_string())),
        }
    }

    /// Evaluates a variable reference: enum variant, pending `&mut` write-back, slot lookup, constant.
    #[inline]
    fn eval_var(&mut self, name: &'a str, span: Span, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        // Variant names are always qualified (`Enum::Variant`), so a plain
        // variable name never needs a hash lookup.
        if !self.variants.is_empty() && name.contains("::") {
            if let Some(enum_name) = self.variants.get(name) {
                let variant = name.rsplit_once("::").map(|(_, v)| v.to_string()).unwrap_or_default();
                return Ok(Value::Enum(Rc::new(EnumData { name: enum_name.clone(), variant, payload: Vec::new() })));
            }
        }
        if !env.pending.is_empty() {
            self.flush_pending_for(name, env)?;
        }
        match env.get(name) {
            Some(Value::Ref(cell)) => Ok(cell.borrow().clone()),
            Some(Value::Int(n)) => Ok(Value::Int(*n)),
            Some(Value::Float(x)) => Ok(Value::Float(*x)),
            Some(Value::Bool(b)) => Ok(Value::Bool(*b)),
            Some(v) => Ok(v.clone()),
            None => match self.consts.get(name) {
                Some(v) => Ok(v.clone()),
                None => Err(self.err(span, ErrorKind::Type, format!("unknown variable `{}`", name))),
            },
        }
    }

    /// Evaluates an operand: literals and variables are handled inline so
    /// binary/unary operators and conditions avoid a recursive `eval` call.
    #[inline(always)]
    fn eval_quick(&mut self, e: &'a Expr, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        match &e.kind {
            ExprKind::Int(n) => Ok(Value::Int(*n)),
            ExprKind::Big(n) => Ok(Value::Big(*n)),
            ExprKind::Float(x) => Ok(Value::Float(*x)),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Str(s) => Ok(Value::Str(Rc::new(s.as_bytes().to_vec()))),
            ExprKind::Var(name) => self.eval_var(name, e.span, env),
            _ => self.eval(e, env),
        }
    }

    fn eval(&mut self, e: &'a Expr, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        match &e.kind {
            // Monomorphization expands generic calls before execution.
            ExprKind::Try(_) => Err(self.err(e.span, ErrorKind::Type, "internal: `?` was not expanded".to_string())),
            ExprKind::Ui(_) => Err(self.err(e.span, ErrorKind::Type, "internal: `ui { }` was not rewritten".to_string())),
            ExprKind::GenericCall(name, _, _) | ExprKind::GenericMethod(_, name, _, _) => {
                Err(self.err(e.span, ErrorKind::NativeOnly, format!("generic call `{}` was not monomorphized", name)))
            }
            ExprKind::Int(n) => Ok(Value::Int(*n)),
            ExprKind::Big(n) => Ok(Value::Big(*n)),
            ExprKind::Float(x) => Ok(Value::Float(*x)),
            ExprKind::Str(s) => Ok(Value::Str(Rc::new(s.as_bytes().to_vec()))),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Var(name) => {
                let v = self.eval_var(name, e.span, env)?;
                if self.waits.moves(e, &v) {
                    env.vacate(name);
                }
                Ok(v)
            }
            ExprKind::Value(b) => {
                let flow = self.exec_block(b, env)?;
                self.given(flow, e)
            }
            ExprKind::Unary(op, inner) => {
                let v = self.eval_quick(inner, env)?;
                self.unary(*op, v, e)
            }
            ExprKind::Binary(op, l, r) => {
                // Short-circuit logic.
                if matches!(op, BinOp::And | BinOp::Or) {
                    let a = self.eval_quick(l, env)?;
                    let av = a.truthy().ok_or_else(|| {
                        self.err(l.span, ErrorKind::Type, format!("expected bool, found {}", a.type_name()))
                    })?;
                    match (op, av) {
                        (BinOp::And, false) => return Ok(Value::Bool(false)),
                        (BinOp::Or, true) => return Ok(Value::Bool(true)),
                        _ => {}
                    }
                    let b = self.eval_quick(r, env)?;
                    let bv = b.truthy().ok_or_else(|| {
                        self.err(r.span, ErrorKind::Type, format!("expected bool, found {}", b.type_name()))
                    })?;
                    return Ok(Value::Bool(bv));
                }
                let a = self.eval_quick(l, env)?;
                let b = self.eval_quick(r, env)?;
                self.binary(*op, a, b, e)
            }
            ExprKind::Call(name, args) => {
                if let Some(v) = env.get(name) {
                    if matches!(v, Value::Closure(_)) {
                        let f = v.clone();
                        return self.invoke_closure(f, args, env, e.span);
                    }
                }
                if name == "spawn" {
                    let f = self.eval(&args[0], env)?;
                    return self.spawn(f, &args[0], e.span);
                }
                let frozen = self.own.frozen.len();
                match (name.as_str(), args.as_slice()) {
                    // The message is only made when it is needed.
                    ("assert", [ok, message]) if !self.fns.contains_key(name.as_str()) => {
                        let mut vals = vec![self.eval(ok, env)?, Value::Unit];
                        if vals[0] != Value::Bool(true) {
                            vals[1] = self.eval(message, env)?;
                        }
                        self.own.frozen.truncate(frozen);
                        return self.builtin(name, vals, e);
                    }
                    ("buffer_grow", [b, n, x]) if !self.fns.contains_key(name.as_str()) => {
                        let (b, n) = (self.eval(b, env)?, self.eval(n, env)?);
                        let x = match self.vacant.get(&address(e)) {
                            Some(x) => x.clone(),
                            None => self.eval(x, env)?,
                        };
                        self.own.frozen.truncate(frozen);
                        return self.builtin(name, vec![b, n, x], e);
                    }
                    _ => {}
                }
                let refs = if self.ref_params.is_empty() { None } else { self.ref_params.get(name.as_str()).cloned() };
                let mut given = Given { vals: Vec::with_capacity(args.len()), back: Vec::new() };
                self.eval_args(args, refs.as_ref().map(|r| r.as_slice()), env, &mut given)?;
                // User functions are dispatched directly: no builtin-name
                // matching and no str-argument coercion (call_decl coerces
                // parameters itself).
                let result = match self.fns.get(name).copied() {
                    Some(decl) => self.call_decl(decl, given.vals, e.span)?,
                    None => self.builtin(name, given.vals, e)?,
                };
                self.write_back(given.back, env)?;
                self.own.frozen.truncate(frozen);
                Ok(result)
            }
            ExprKind::MethodCall(base, method, args) => {
                let frozen = self.own.frozen.len();
                self.freeze(base, true, env)?;
                let v = self.eval(base, env)?;
                let decl = self.method_of(&v, method, e)?;
                let refs = self.ref_params.get(&decl.name).cloned();
                let mut given = Given { vals: Vec::with_capacity(args.len() + 1), back: Vec::new() };
                match decl.params.first() {
                    Some((_, Type::Ref(_, m))) => given.lend(base, *m, v),
                    _ => given.vals.push(v),
                }
                self.eval_args(args, refs.as_ref().and_then(|r| r.get(1..)), env, &mut given)?;
                let result = self.call_decl(decl, given.vals, e.span)?;
                self.write_back(given.back, env)?;
                self.own.frozen.truncate(frozen);
                Ok(result)
            }
            ExprKind::Closure(cl) => {
                let code = self.code_of(cl);
                // Another name is a constant, function or enum variant: nothing to capture.
                let captured = self.codes[code].frees.iter().filter_map(|n| env.get(n).map(|v| (n.clone(), v.clone()))).collect();
                let id = self.next_closure;
                self.next_closure += 1;
                Ok(Value::Closure(Rc::new(ClosureData { id, code, captured })))
            }
            ExprKind::CallValue(callee, args) => {
                let f = self.eval(callee, env)?;
                self.invoke_closure(f, args, env, e.span)
            }
            ExprKind::Borrow(_, _) => Err(self.err(
                e.span,
                ErrorKind::NativeOnly,
                "a borrow can only be passed directly as a function argument".to_string(),
            )),
            ExprKind::Index(base, idx) => {
                let frozen = self.in_order(e, base, env)?;
                if self.own.frozen.len() > frozen {
                    let v = self.eval(e, env)?;
                    self.own.frozen.truncate(frozen);
                    return Ok(v);
                }
                // Inside of a variable all indexes come before the first look at one of them. What
                // a call gives is there before its index.
                let place = self.is_place(base, env);
                let (computed, i) = if place || root_name(base).is_some() {
                    let i = self.index_value(idx, env)?;
                    (if place { None } else { Some(self.eval(base, env)?) }, i)
                } else {
                    let b = self.eval(base, env)?;
                    (Some(b), self.index_value(idx, env)?)
                };
                // Fast path: `arr[i]` where `arr` is a plain local array.
                // Avoids the root_is_ref + lvalue lookups of the general path.
                if let ExprKind::Var(name) = &base.kind {
                    if !env.pending.is_empty() {
                        self.flush_pending_for(name, env)?;
                    }
                    if let Some(Value::Array(items)) = env.get(name) {
                        let i = self.index_int(&i, idx, e)?;
                        let len = items.len();
                        if i < 0 || i as u64 >= len as u64 {
                            return Err(self.missed(e, ErrorKind::Bounds, format!("index {} out of bounds for array of length {}", i, len),
                            ));
                        }
                        return Ok(items[i as usize].clone());
                    }
                }
                // Read through a place: clone the element, never the container.
                if place && !self.root_is_ref(base, env) {
                    let container = self.lvalue(base, env)?;
                    let i = self.index_int(&i, idx, e)?;
                    if let Some((buf, len)) = vec_storage(container) {
                        let items = buf.borrow();
                        if i < 0 || i as u64 >= len as u64 {
                            return Err(self.err(
                                e.span,
                                ErrorKind::Bounds,
                                format!("index {} out of bounds for Vec of length {}", i, len),
                            ));
                        }
                        return Ok(items[i as usize].clone());
                    }
                    return match container {
                        Value::Array(items) => {
                            let len = items.len();
                            if i < 0 || i as u64 >= len as u64 {
                                return Err(self.missed(e, ErrorKind::Bounds, format!("index {} out of bounds for array of length {}", i, len),
                                ));
                            }
                            Ok(items[i as usize].clone())
                        }
                        other => Err(self.err(e.span, ErrorKind::Type, format!("cannot index {}", other.type_name()))),
                    };
                }
                let b = match computed {
                    Some(b) => b,
                    None => self.eval(base, env)?,
                };
                let i = self.index_int(&i, idx, e)?;
                self.element(b, i, e)
            }
            ExprKind::Field(base, field) => {
                let frozen = self.in_order(e, base, env)?;
                if self.own.frozen.len() > frozen {
                    let v = self.eval(e, env)?;
                    self.own.frozen.truncate(frozen);
                    return Ok(v);
                }
                // Same rule as indexing: reading a field borrows the struct,
                // unless the root is a reference (then read through the cell).
                if self.is_place(base, env) && !self.root_is_ref(base, env) {
                    let container = self.lvalue(base, env)?;
                    return match container {
                        Value::Tuple(items) => match field.parse::<usize>() {
                            Ok(i) => items.get(i).cloned().ok_or_else(|| {
                                self.err(e.span, ErrorKind::Bounds, format!("tuple has no field `{}`", field))
                            }),
                            Err(_) => Err(self.err(e.span, ErrorKind::Type, format!("tuple has no field `{}`", field))),
                        },
                        Value::Struct(sd) => sd
                            .fields
                            .iter()
                            .find(|(k, _)| **k == **field)
                            .map(|(_, v)| deref_value(v.clone()))
                            .ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("no field `{}`", field))),
                        other => Err(self.err(
                            e.span,
                            ErrorKind::Type,
                            format!("cannot access field `{}` on {}", field, other.type_name()),
                        )),
                    };
                }
                let b = self.eval(base, env)?;
                self.part(b, field, e)
            }
            ExprKind::StructLit(name, _, fields) => {
                let decl = self.fields_of(name, e)?;
                let mut vals = vacant_fields(&decl);
                for (i, (field, init)) in fields.iter().enumerate() {
                    let at = self.field_at(&decl, i, field, e)?;
                    let ty = &decl[at].1;
                    let v = match (&init.kind, ty) {
                        (ExprKind::Borrow(place, m), Type::Ref(..)) => {
                            let frozen = self.own.frozen.len();
                            self.freeze(place, *m, env)?;
                            let v = self.eval(place, env)?;
                            self.lent(place, *m, v, frozen, env)
                        }
                        _ => self.eval(init, env)?,
                    };
                    vals[at].1 = self.coerce(v, ty, e.span)?;
                }
                Ok(Value::Struct(Rc::new(StructData { name: name.as_str().into(), fields: vals })))
            }
            ExprKind::ArrayRepeat(elem, n) => {
                let v = self.eval(elem, env)?;
                Ok(Value::Array(vec![v; *n]))
            }
            ExprKind::Check(inner, Type::U64) => self.eval_unsigned(e, inner, env),
            ExprKind::Check(inner, ty) => {
                let v = self.eval(inner, env)?;
                self.fits(v, ty, e)
            }
            ExprKind::Cast(inner, ty) => {
                let v = self.eval(inner, env)?;
                self.cast(v, ty, e.span)
            }
            ExprKind::ArrayLit(elems) => {
                let mut out = Vec::with_capacity(elems.len());
                for el in elems {
                    out.push(self.eval(el, env)?);
                }
                Ok(Value::Array(out))
            }
            ExprKind::TupleLit(items) if items.is_empty() => Ok(Value::Unit),
            ExprKind::TupleLit(items) => {
                let mut out = Vec::with_capacity(items.len());
                for it in items {
                    out.push(self.eval(it, env)?);
                }
                Ok(Value::Tuple(out))
            }
        }
    }

    /// The value of an `ExprKind::Value` whose block ended with `flow`.
    #[inline]
    fn given(&mut self, flow: Flow, e: &Expr) -> Result<Value, RuntimeError> {
        match flow {
            Flow::Give(v) => Ok(v),
            flow => {
                self.own.jump = Some(flow);
                Err(self.err(e.span, ErrorKind::Jump, String::new()))
            }
        }
    }

    /// What the unary operation `e` makes of `v`. This and the functions after it do what is left
    /// of an expression once its parts are evaluated.
    #[inline(always)]
    fn unary(&self, op: UnOp, v: Value, e: &Expr) -> Result<Value, RuntimeError> {
        match (op, v) {
            (UnOp::Neg, Value::Int(n)) => n
                .checked_neg()
                .map(Value::Int)
                .ok_or_else(|| self.err(e.span, ErrorKind::Overflow, format!("integer overflow: 0 - {}", n))),
            (UnOp::Neg, Value::Float(x)) => Ok(Value::Float(-x)),
            (UnOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
            (op, v) => Err(self.err(
                e.span,
                ErrorKind::Type,
                format!("cannot apply `{:?}` to {}", op, v.type_name()),
            )),
        }
    }

    #[inline(always)]
    fn binary(&self, op: BinOp, a: Value, b: Value, e: &Expr) -> Result<Value, RuntimeError> {
        // Fast path for numbers: avoids the generic binop dispatch.
        // Overflow, division by zero and mixed types fall through to
        // binop, which reports the exact error.
        match (&a, &b) {
            (Value::Int(x), Value::Int(y)) => {
                let (x, y) = (*x, *y);
                let fast = match op {
                    BinOp::Add => x.checked_add(y).map(Value::Int),
                    BinOp::Sub => x.checked_sub(y).map(Value::Int),
                    BinOp::Mul => x.checked_mul(y).map(Value::Int),
                    BinOp::Div => x.checked_div(y).map(Value::Int),
                    BinOp::Rem => x.checked_rem(y).map(Value::Int),
                    BinOp::Lt => Some(Value::Bool(x < y)),
                    BinOp::Le => Some(Value::Bool(x <= y)),
                    BinOp::Gt => Some(Value::Bool(x > y)),
                    BinOp::Ge => Some(Value::Bool(x >= y)),
                    BinOp::Eq => Some(Value::Bool(x == y)),
                    BinOp::Ne => Some(Value::Bool(x != y)),
                    _ if op.is_bitwise() => op.bitwise(x, y).map(Value::Int),
                    _ => None,
                };
                if let Some(v) = fast {
                    return Ok(v);
                }
            }
            (Value::Float(x), Value::Float(y)) => {
                let (x, y) = (*x, *y);
                let fast = match op {
                    BinOp::Add => Some(Value::Float(x + y)),
                    BinOp::Sub => Some(Value::Float(x - y)),
                    BinOp::Mul => Some(Value::Float(x * y)),
                    BinOp::Div => Some(Value::Float(x / y)),
                    BinOp::Rem => Some(Value::Float(x % y)),
                    BinOp::Lt => Some(Value::Bool(x < y)),
                    BinOp::Le => Some(Value::Bool(x <= y)),
                    BinOp::Gt => Some(Value::Bool(x > y)),
                    BinOp::Ge => Some(Value::Bool(x >= y)),
                    BinOp::Eq => Some(Value::Bool(x == y)),
                    BinOp::Ne => Some(Value::Bool(x != y)),
                    _ => None,
                };
                if let Some(v) = fast {
                    return Ok(v);
                }
            }
            _ => {}
        }
        self.binop(op, a, b, e.span).map_err(|x| match x.kind {
            ErrorKind::Type => x,
            kind => self.missed(e, kind, x.msg),
        })
    }

    /// `b[i]` for a value that is not read where it is.
    fn element(&self, b: Value, i: i64, e: &Expr) -> Result<Value, RuntimeError> {
        if let Some((buf, len)) = vec_storage(&b) {
            let items = buf.borrow();
            if i < 0 || i as u64 >= len as u64 {
                return Err(self.err(
                    e.span,
                    ErrorKind::Bounds,
                    format!("index {} out of bounds for Vec of length {}", i, len),
                ));
            }
            return Ok(items[i as usize].clone());
        }
        match b {
            Value::Array(items) => {
                if i < 0 || i as u64 >= items.len() as u64 {
                    return Err(self.missed(e, ErrorKind::Bounds, format!("index {} out of bounds for array of length {}", i, items.len()),
                    ));
                }
                Ok(items[i as usize].clone())
            }
            other => Err(self.err(e.span, ErrorKind::Type, format!("cannot index {}", other.type_name()))),
        }
    }

    /// `b.field` for a value that is not read where it is.
    fn part(&self, b: Value, field: &str, e: &Expr) -> Result<Value, RuntimeError> {
        match b {
            Value::Tuple(items) => field
                .parse::<usize>()
                .ok()
                .and_then(|i| items.into_iter().nth(i))
                .ok_or_else(|| self.err(e.span, ErrorKind::Bounds, format!("tuple has no field `{}`", field))),
            Value::Struct(sd) => sd
                .fields
                .iter()
                .find(|(k, _)| **k == *field)
                .map(|(_, v)| deref_value(v.clone()))
                .ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("no field `{}`", field))),
            other => Err(self.err(
                e.span,
                ErrorKind::Type,
                format!("cannot access field `{}` on {}", field, other.type_name()),
            )),
        }
    }

    fn fields_of(&self, name: &str, e: &Expr) -> Result<Rc<Vec<(Rc<str>, Type)>>, RuntimeError> {
        self.structs.get(name).cloned().ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("unknown struct `{}`", name)))
    }

    /// The place of `field`, which `e` has as number `i`, among those that the struct declares.
    #[inline]
    fn field_at(&self, decl: &[(Rc<str>, Type)], i: usize, field: &str, e: &Expr) -> Result<usize, RuntimeError> {
        if decl.get(i).is_some_and(|(n, _)| **n == *field) {
            return Ok(i);
        }
        let found = decl.iter().position(|(n, _)| **n == *field);
        found.ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("no field `{}`", field)))
    }

    /// The method `name` of the type that `v` has when the program runs. Methods live as
    /// plain functions named `Type::method`.
    fn method_of(&self, v: &Value, name: &str, e: &Expr) -> Result<&'a FnDecl, RuntimeError> {
        let of = match v {
            Value::Struct(sd) => &*sd.name,
            Value::Enum(ed) => ed.name.as_str(),
            Value::OwnedStr(_) | Value::Str(_) => "String",
            Value::Buffer(_) => "Buffer",
            other => return Err(self.err(e.span, ErrorKind::Type, format!("type `{}` has no methods", other.type_name()))),
        };
        let found = self.fns.get(format!("{}::{}", of, name).as_str()).copied();
        found.ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("type `{}` has no method `{}`", of, name)))
    }

    /// `Check(inner, u64)`: what `inner` computes is a `u64` from the start.
    // Out of line: the frames of `eval` nest as deeply as the program does.
    #[inline(never)]
    fn eval_unsigned(&mut self, e: &'a Expr, inner: &'a Expr, env: &mut Env<'a>) -> Result<Value, RuntimeError> {
        let (op, a, b) = match &inner.kind {
            ExprKind::Binary(op, l, r) => (*op, self.eval_quick(l, env)?, self.eval_quick(r, env)?),
            ExprKind::Unary(UnOp::Neg, x) => (BinOp::Sub, Value::Int(0), self.eval_quick(x, env)?),
            _ => {
                let v = self.eval(inner, env)?;
                return self.fits(v, &Type::U64, e);
            }
        };
        self.unsigned(op, a, b, inner, e)
    }

    /// The same once the operands of `inner` are evaluated.
    fn unsigned(&self, op: BinOp, a: Value, b: Value, inner: &Expr, e: &Expr) -> Result<Value, RuntimeError> {
        let (Some(a), Some(b)) = (a.wide(), b.wide()) else {
            return Err(self.err(e.span, ErrorKind::Type, "a `u64` is computed from integers".to_string()));
        };
        self.exact(op, a, b, true, e.span).map_err(|x| {
            // A zero divisor and a shift amount are checks of the operation itself.
            let own = x.kind == ErrorKind::DivZero || matches!(op, BinOp::Shl | BinOp::Shr);
            let at = if own { inner } else { e };
            self.missed(at, x.kind, x.msg)
        })
    }

    /// Arithmetic with a `u64`: the exact result, which has to fit `u64` or `i64`.
    #[inline(never)]
    fn exact(&self, op: BinOp, a: i128, b: i128, unsigned: bool, span: Span) -> Result<Value, RuntimeError> {
        let Some(n) = op.exact(a, b, unsigned) else {
            return Err(match op {
                BinOp::Div => self.err(span, ErrorKind::DivZero, "integer division by zero".to_string()),
                BinOp::Rem => self.err(span, ErrorKind::DivZero, "integer remainder by zero".to_string()),
                _ => self.err(span, ErrorKind::Overflow, format!("shift amount {} is outside 0..=63", b)),
            });
        };
        let ty = if unsigned { Type::U64 } else { Type::I64 };
        if crate::check::int_type_range(&ty).is_some_and(|(lo, hi)| (lo..=hi).contains(&n)) {
            return Ok(Value::int(n));
        }
        let text = crate::check::op_text(op);
        Err(self.err(span, ErrorKind::Overflow, format!("integer overflow: {} {} {} does not fit in `{}`", a, text, b, ty)))
    }

    /// The index `v` has. No storage is as long as what an `i64` cannot hold.
    #[inline(always)]
    fn index_int(&self, v: &Value, idx: &Expr, at: &Expr) -> Result<i64, RuntimeError> {
        match v {
            Value::Int(n) => Ok(*n),
            v => Err(self.no_index(v, idx, at)),
        }
    }

    #[cold]
    #[inline(never)]
    fn no_index(&self, v: &Value, idx: &Expr, at: &Expr) -> RuntimeError {
        match v {
            Value::Big(n) => self.missed(at, ErrorKind::Bounds, format!("index {} out of bounds", n)),
            _ => self.err(idx.span, ErrorKind::Type, "array index must be an integer".to_string()),
        }
    }

    /// How many elements a buffer gets.
    fn room(&self, n: i64, span: Span) -> Result<usize, RuntimeError> {
        match n {
            ..=-1 => Err(self.err(span, ErrorKind::Bounds, format!("negative buffer length {}", n))),
            0..=4_294_967_296 if n as u64 <= usize::MAX as u64 => Ok(n as usize),
            _ => Err(self.err(span, ErrorKind::Bounds, format!("buffer of {} elements is too large", n))),
        }
    }

    /// The error of a check in `e`. Native code leaves out checks that are proved;
    /// here they all run, so a proof that is wrong shows.
    fn missed(&self, e: &Expr, kind: ErrorKind, msg: impl Into<Vec<u8>>) -> RuntimeError {
        let (proved, msg) = (self.proved.contains(&(e as *const Expr as usize)), msg.into());
        self.err(e.span, kind, if proved { [b"wrong proof: ", &msg[..]].concat() } else { msg })
    }

    /// What `e`, a `Check` for `ty`, makes of `v`.
    fn fits(&self, v: Value, ty: &Type, e: &Expr) -> Result<Value, RuntimeError> {
        self.fit(v, ty, e.span).map_err(|x| self.missed(e, x.kind, x.msg))
    }

    /// Traps when an integer is outside `ty`'s range.
    #[inline(never)]
    fn fit(&self, v: Value, ty: &Type, span: Span) -> Result<Value, RuntimeError> {
        let (Some(n), Some((lo, hi))) = (v.wide(), crate::check::int_type_range(ty)) else {
            return Ok(v);
        };
        if n >= lo && n <= hi {
            Ok(v)
        } else {
            Err(self.err(span, ErrorKind::Overflow, format!("integer overflow: {} does not fit in `{}`", n, ty)))
        }
    }

    #[inline(never)]
    fn cast(&self, v: Value, ty: &Type, span: Span) -> Result<Value, RuntimeError> {
        match ty {
            t if t.is_float() => match v {
                Value::Int(n) if *t == Type::F32 => Ok(Value::Float(n as f32 as f64)),
                Value::Float(x) if *t == Type::F32 => Ok(Value::Float(x as f32 as f64)),
                Value::Int(n) => Ok(Value::Float(n as f64)),
                Value::Big(n) if *t == Type::F32 => Ok(Value::Float(n as f32 as f64)),
                Value::Big(n) => Ok(Value::Float(n as f64)),
                Value::Float(x) => Ok(Value::Float(x)),
                other => Err(self.err(span, ErrorKind::Type, format!("cannot cast {} to {}", other.type_name(), t))),
            },
            t if t.is_integer() => match v {
                Value::Int(n) => Ok(Value::int(truncate_int(n.into(), t))),
                Value::Big(n) => Ok(Value::int(truncate_int(n.into(), t))),
                Value::Float(x) if *t == Type::U64 => Ok(Value::int((x as u64).into())),
                Value::Float(x) => {
                    let (lo, hi) = crate::check::int_type_range(t).unwrap_or((i64::MIN.into(), i64::MAX.into()));
                    Ok(Value::int((x as i64 as i128).clamp(lo, hi)))
                }
                other => Err(self.err(span, ErrorKind::Type, format!("cannot cast {} to {}", other.type_name(), t))),
            },
            // To or from an `extern type`.
            _ if matches!(v, Value::Ptr(_) | Value::Closure(_) | Value::Task(_) | Value::Port(_)) => Ok(v),
            t => Err(self.err(span, ErrorKind::NativeOnly, format!("casts to `{}` are not supported yet", t))),
        }
    }

    /// Puts `f` where nothing is, or in the place of the others in turn.
    fn keep_file(&mut self, f: OpenFile) {
        let count = self.open_files.len();
        let free = self.open_files.iter().position(|x| x.is_none());
        let at = free.unwrap_or_else(|| {
            self.open_turn += 1;
            (self.open_turn - 1) % count
        });
        self.open_files[at] = Some(f);
    }

    /// Takes out the file with this name whose next piece begins at `next`, or any with this name.
    fn take_file(&mut self, path: &[u8], next: Option<u64>) -> Option<OpenFile> {
        for i in 0..self.open_files.len() {
            match self.open_files[i].take() {
                Some(f) if f.path == path && next.map_or(true, |n| f.next == n) => return Some(f),
                Some(f) => self.keep_file(f),
                None => {}
            }
        }
        None
    }

    /// The bytes of a file from `from` on: `size` of them, and then those up to the next `end`. If
    /// that is empty, up to the end of the character.
    fn read_part(&mut self, path: &[u8], from: u64, size: u64, end: &[u8]) -> std::io::Result<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let f = if from > 0 { self.take_file(path, Some(from)) } else { None };
        let (mut stays, file) = match f {
            Some(f) => (true, f.file),
            None => {
                let file = std::fs::File::open(os_text(path))?;
                (file.metadata()?.is_file(), file)
            }
        };
        (&file).seek(SeekFrom::Start(from))?;
        let mut bytes = Vec::new();
        // Where an `end` may begin that ends the text.
        let mut at = size.saturating_sub(end.len() as u64);
        let mut most = size.saturating_add(512);
        loop {
            if (&file).take(most).read_to_end(&mut bytes)? == 0 {
                stays = false;
                break;
            }
            let stop = match end {
                // The rest of a character may not be here yet.
                [] => (at..bytes.len() as u64).find(|i| !continues(&bytes, *i as usize)).map(|i| i as i64),
                _ => Some(find_from(&bytes, end, usize::try_from(at).unwrap_or(usize::MAX))).filter(|i| *i >= 0),
            };
            if let Some(stop) = stop {
                bytes.truncate(stop as usize + end.len());
                break;
            }
            at = at.max((bytes.len() + 1).saturating_sub(end.len().max(1)) as u64);
            most = 65536;
        }
        if stays {
            // Another file of that name, which was read before, no longer counts.
            let next = from + bytes.len() as u64;
            self.take_file(path, Some(next));
            self.keep_file(OpenFile { path: path.to_vec(), next, file });
        }
        Ok(bytes)
    }

    /// The functions of `std::io` that native code has from `runtime/input.c`.
    fn input(&mut self, symbol: &str, args: &[Value]) -> Option<Value> {
        let what = symbol.strip_prefix("saanru_input_")?;
        let args: Vec<Value> = args.iter().cloned().map(deref_value).collect();
        let new = |i: Input| Value::Input(Rc::new(RefCell::new(i)));
        Some(match (what, args.as_slice()) {
            ("open", [path]) => new(Input::open(str_of(path)?)),
            ("text", [from]) => new(Input::text(str_of(from)?)),
            ("stdin", []) => Value::Input(self.stdin.clone()),
            ("line", [Value::Input(i)]) => self.read(i, &Ask::Line),
            ("chunk", [Value::Input(i), Value::Int(most)]) => self.read(i, &Ask::Chunk(usize::try_from((*most).max(1)).unwrap_or(usize::MAX))),
            ("gave", []) => Value::Int(self.went),
            ("why", [Value::Input(i)]) => text(i.borrow().why().unwrap_or_default()),
            _ => return None,
        })
    }

    fn read(&mut self, from: &input::Shared, ask: &Ask) -> Value {
        while !from.borrow_mut().take(ask) {
            if from.borrow().slow {
                // Whoever looks at the output sees all of it meanwhile, such as a question.
                self.flush();
            }
            if !from.borrow_mut().more() {
                break;
            }
        }
        self.has_read(from, ask)
    }

    /// The text that was read, or an empty one, and in `went` why.
    fn has_read(&mut self, from: &input::Shared, ask: &Ask) -> Value {
        let given = from.borrow_mut().give(ask);
        self.went = given.as_ref().map_or(-1, |text| text.is_some().into());
        text(given.ok().flatten().unwrap_or_default())
    }

    /// `read_line` and `stdin_read_all` stop the program when stdin cannot be read.
    fn stdin_text(&mut self, v: Value, span: Span) -> Result<Value, RuntimeError> {
        if self.went == -2 { return Err(self.err(span, ErrorKind::Unsupported, "input cancelled")); }
        if self.went >= 0 {
            return Ok(v);
        }
        let why = self.stdin.borrow().why().unwrap_or_default();
        Err(self.err(span, ErrorKind::Unsupported, why))
    }

    /// The builtin function or enum variant `name`, called at `e`.
    fn builtin(&mut self, name: &str, mut vals: Vec<Value>, e: &Expr) -> Result<Value, RuntimeError> {
        coerce_str_args(name, &mut vals);
        self.call_or_builtin(name, vals, e.span).map_err(|err| match err.kind {
            // Of the builtin itself, not of what it runs.
            ErrorKind::Bounds if err.span == e.span => self.missed(e, ErrorKind::Bounds, err.msg),
            _ => err,
        })
    }

    fn call_or_builtin(&mut self, name: &str, args: Vec<Value>, span: Span) -> Result<Value, RuntimeError> {
        if !self.variants.is_empty() && name.contains("::") {
            if let Some(enum_name) = self.variants.get(name) {
                let variant = name.rsplit_once("::").map(|(_, v)| v.to_string()).unwrap_or_default();
                return Ok(Value::Enum(Rc::new(EnumData { name: enum_name.clone(), variant, payload: args })));
            }
        }
        // User functions first: avoids comparing against every builtin name,
        // and lets a user definition shadow a builtin of the same name.
        if let Some(decl) = self.fns.get(name).copied() {
            return self.call_decl(decl, args, span);
        }
        match (name, args.as_slice()) {
            ("print" | "println", vs) => {
                let mut line = Vec::with_capacity(80);
                for (i, v) in vs.iter().enumerate() {
                    if i > 0 {
                        line.push(b' ');
                    }
                    v.render(&mut line);
                }
                if name == "println" {
                    line.push(b'\n');
                }
                self.out.write_all(&line).map_err(|e| self.err(span, ErrorKind::Unsupported, e.to_string()))?;
                Ok(Value::Unit)
            }
            ("len", [Value::Array(items)]) => Ok(Value::Int(items.len() as i64)),
            ("len", [Value::Str(s)]) | ("len", [Value::OwnedStr(s)]) => Ok(Value::Int(s.len() as i64)),
            ("len", [v]) if vec_len_of(v).is_some() => Ok(Value::Int(vec_len_of(v).unwrap())),
            ("sqrt", [v]) => Ok(Value::Float(v.as_num().unwrap_or(f64::NAN).sqrt())),
            ("floor", [v]) => Ok(Value::Float(v.as_num().unwrap_or(f64::NAN).floor())),
            ("sin", [v]) => Ok(Value::Float(v.as_num().unwrap_or(f64::NAN).sin())),
            ("cos", [v]) => Ok(Value::Float(v.as_num().unwrap_or(f64::NAN).cos())),
            ("abs", [Value::Int(n)]) => match n.checked_abs() {
                Some(v) => Ok(Value::Int(v)),
                None => Err(self.err(span, ErrorKind::Overflow, format!("integer overflow: abs({})", n))),
            },
            ("abs", [Value::Big(n)]) => Ok(Value::Big(*n)),
            ("abs", [Value::Float(x)]) => Ok(Value::Float(x.abs())),
            ("pow", [a, b]) => Ok(Value::Float(a.as_num().unwrap_or(f64::NAN).powf(b.as_num().unwrap_or(f64::NAN)))),
            ("min", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int(*a.min(b))),
            ("max", [Value::Int(a), Value::Int(b)]) => Ok(Value::Int(*a.max(b))),
            ("min", [a, b]) if a.wide().zip(b.wide()).is_some() => Ok(if a.wide() < b.wide() { a.clone() } else { b.clone() }),
            ("max", [a, b]) if a.wide().zip(b.wide()).is_some() => Ok(if a.wide() > b.wide() { a.clone() } else { b.clone() }),
            // One of the two is a float, so the result is.
            ("min", [a, b]) => Ok(Value::Float(match (a.as_num().unwrap_or(f64::NAN), b.as_num().unwrap_or(f64::NAN)) {
                (a, b) if a <= b => a,
                (_, b) => b,
            })),
            ("hash", [v]) => Ok(Value::Int(hash_value(0, v) as i64)),
            ("no_entry", [key]) => {
                let msg = match key {
                    Value::Str(s) | Value::OwnedStr(s) => telling("there is no key `", shown(s), "`"),
                    Value::Int(n) => format!("there is no key `{}`", n).into(),
                    Value::Big(n) => format!("there is no key `{}`", n).into(),
                    _ => "there is no such key".into(),
                };
                Err(self.err(span, ErrorKind::Bounds, msg))
            }
            ("buffer_empty", []) => Ok(Value::Buffer(Rc::new(RefCell::new(Vec::new())))),
            ("buffer_filled", [Value::Int(n), seed]) => {
                let n = self.room(*n, span)?;
                Ok(Value::Buffer(Rc::new(RefCell::new(vec![seed.clone(); n]))))
            }
            ("buffer_grow", [b, Value::Int(n), x]) => match unwrap_buffer(b) {
                Some(buf) => {
                    let n = self.room(*n, span)?;
                    let mut items = buf.borrow().clone();
                    items.resize(n.max(items.len()), x.clone());
                    Ok(Value::Buffer(Rc::new(RefCell::new(items))))
                }
                None => Err(self.err(span, ErrorKind::Type, "buffer_grow expects a Buffer".to_string())),
            },
            ("buffer_len", [b]) => match unwrap_buffer(b) {
                Some(buf) => Ok(Value::Int(buf.borrow().len() as i64)),
                None => Err(self.err(span, ErrorKind::Type, "buffer_len expects a Buffer".to_string())),
            },
            ("buffer_get", [b, Value::Int(i)]) => match unwrap_buffer(b) {
                Some(buf) => {
                    let items = buf.borrow();
                    let i = *i;
                    if i < 0 || i as u64 >= items.len() as u64 {
                        return Err(self.err(
                            span,
                            ErrorKind::Bounds,
                            format!("index {} out of bounds for buffer of length {}", i, items.len()),
                        ));
                    }
                    Ok(items[i as usize].clone())
                }
                None => Err(self.err(span, ErrorKind::Type, "buffer_get expects a Buffer".to_string())),
            },
            ("buffer_set", [b, Value::Int(i), v]) => match unwrap_buffer(b) {
                Some(buf) => {
                    let mut items = buf.borrow_mut();
                    let i = *i;
                    if i < 0 || i as u64 >= items.len() as u64 {
                        return Err(self.err(
                            span,
                            ErrorKind::Bounds,
                            format!("index {} out of bounds for buffer of length {}", i, items.len()),
                        ));
                    }
                    items[i as usize] = v.clone();
                    Ok(Value::Unit)
                }
                None => Err(self.err(span, ErrorKind::Type, "buffer_set expects a Buffer".to_string())),
            },
            ("cstr_from", [Value::Str(s)]) => Ok(Value::CStr(s.to_vec())),
            ("cstr_from_string", [Value::OwnedStr(s)]) => Ok(Value::CStr(s.to_vec())),
            ("join" | "thread_await", [Value::Thread(_)]) => Ok(Value::Unit),
            // These two are here for work that never waits. `tasks.rs` has all others.
            ("task_attempt", [f]) => {
                self.own.attempts += 1;
                let error = self.attempt(f, span);
                self.own.attempts -= 1;
                Ok(text(error?.map_or(Vec::new(), |e| self.told(&e))))
            }
            ("task_finally", [work, cleanup]) => {
                // An error that ends the program runs nothing more.
                let error = if self.own.attempts > 0 { self.attempt(work, span)? } else { self.invoke_closure(work.clone(), &[], &mut Env::new(), span).map(|_| None)? };
                match error {
                    // It counts, and one that `cleanup` has as well is forgotten.
                    Some(e) => self.attempt(cleanup, span).and(Err(e)),
                    None => self.invoke_closure(cleanup.clone(), &[], &mut Env::new(), span).map(|_| Value::Unit),
                }
            }
            ("port_new" | "port_send" | "port_take", args) => {
                port::builtin(name, args, self.threads > 0).ok_or_else(|| self.err(span, ErrorKind::Type, format!("`{name}` is for `std::task::Port` alone")))
            }
            ("null_ptr", []) => Ok(Value::Ptr(0)),
            ("ptr_offset", _) | ("ptr_read_i64", _) | ("ptr_read_ptr", _) | ("ptr_read_str", _) | ("buffer_ptr", _) => {
                Err(self.err(
                    span,
                    ErrorKind::NativeOnly,
                    format!("`{}` needs real C pointers; it only works in native builds", name),
                ))
            }
            ("ptr_is_null", [Value::Ptr(p)]) => Ok(Value::Bool(*p == 0)),
            ("str_new", []) => Ok(text("")),
            ("str_from", [Value::Str(s)]) => Ok(Value::OwnedStr(s.clone())),
            ("str_push", [Value::OwnedStr(a), Value::Str(b)]) | ("str_concat", [Value::OwnedStr(a), Value::OwnedStr(b)]) => {
                Ok(text([&a[..], b].concat()))
            }
            ("str_len", [a]) => match str_of(a) {
                Some(s) => Ok(Value::Int(s.len() as i64)),
                None => Err(self.err(span, ErrorKind::Type, "str_len expects a string".to_string())),
            },
            ("str_byte", [a, Value::Int(i)]) => {
                let Some(s) = str_of(a) else {
                    return Err(self.err(span, ErrorKind::Type, "str_byte expects a string".to_string()));
                };
                match usize::try_from(*i).ok().and_then(|i| s.get(i)) {
                    Some(b) => Ok(Value::Int(*b as i64)),
                    None => Err(self.err(span, ErrorKind::Bounds, format!("byte {} out of range for string of length {}", i, s.len()))),
                }
            }
            ("str_bytes", [a]) => {
                let Some(s) = str_of(a) else {
                    return Err(self.err(span, ErrorKind::Type, "str_bytes expects a string".to_string()));
                };
                Ok(Value::Buffer(Rc::new(RefCell::new(s.iter().map(|b| Value::Int((*b).into())).collect()))))
            }
            ("str_positions", [a, b, Value::Int(from), Value::Int(to)]) => {
                let (Some(s), Some(bytes)) = (str_of(a), str_of(b)) else {
                    return Err(self.err(span, ErrorKind::Type, "str_positions expects strings".to_string()));
                };
                let (from, to) = ((*from).clamp(0, s.len() as i64) as usize, (*to).clamp(0, s.len() as i64) as usize);
                let part = s.get(from..to).unwrap_or_default();
                let found = part.iter().enumerate().filter(|(_, b)| bytes.contains(b));
                Ok(Value::Buffer(Rc::new(RefCell::new(found.map(|(i, _)| Value::Int((from + i) as i64)).collect()))))
            }
            ("str_valid_up_to", [a]) => match str_of(a) {
                Some(s) => Ok(Value::Int(utf8_end(s) as i64)),
                None => Err(self.err(span, ErrorKind::Type, "str_valid_up_to expects a string".to_string())),
            },
            ("str_from_bytes", [b, Value::Int(n)]) => {
                let Some(buf) = unwrap_buffer(b) else {
                    return Err(self.err(span, ErrorKind::Type, "str_from_bytes expects a Buffer".to_string()));
                };
                let all = buf.borrow();
                let Some(part) = usize::try_from(*n).ok().and_then(|n| all.get(..n)) else {
                    return Err(self.err(span, ErrorKind::Bounds, format!("length {} out of range for buffer of length {}", n, all.len())));
                };
                let bytes: Vec<u8> = part.iter().map(|v| if let Value::Int(b) = v { *b as u8 } else { 0 }).collect();
                Ok(text(if std::str::from_utf8(&bytes).is_ok() { bytes } else { Vec::new() }))
            }
            ("str_slice" | "str_raw_slice", [a, Value::Int(start), Value::Int(end)]) => {
                let (start, end) = (*start, *end);
                let a = match str_of(a) {
                    Some(s) => s,
                    None => return Err(self.err(span, ErrorKind::Type, format!("{} expects a string", name))),
                };
                if start < 0 || end > a.len() as i64 || start > end {
                    return Err(self.err(
                        span,
                        ErrorKind::Bounds,
                        format!("slice {}..{} out of range for string of length {}", start, end, a.len()),
                    ));
                }
                let (from, to) = (start as usize, end as usize);
                if name == "str_slice" && (splits(a, from) || splits(a, to)) {
                    return Err(self.err(span, ErrorKind::Bounds, format!("slice {}..{} splits a UTF-8 character", start, end)));
                }
                Ok(text(&a[from..to]))
            }
            ("str_find", [a, b, more @ ..]) => match (str_of(a), str_of(b), more) {
                (Some(x), Some(y), [] | [Value::Int(_)]) => {
                    let from = if let [Value::Int(n)] = more { usize::try_from((*n).max(0)).unwrap_or(usize::MAX) } else { 0 };
                    Ok(Value::Int(find_from(x, y, from)))
                }
                _ => Err(self.err(span, ErrorKind::Type, "str_find expects strings".to_string())),
            },
            ("str_contains", [a, b]) => match (str_of(a), str_of(b)) {
                (Some(x), Some(y)) => Ok(Value::Bool(find_from(x, y, 0) >= 0)),
                _ => Err(self.err(span, ErrorKind::Type, "str_contains expects strings".to_string())),
            },
            ("str_eq", [a, b]) => match (str_of(a), str_of(b)) {
                (Some(x), Some(y)) => Ok(Value::Bool(x == y)),
                _ => Err(self.err(span, ErrorKind::Type, "str_eq expects strings".to_string())),
            },
            ("str_upper", [a]) => match str_of(a) {
                Some(s) => Ok(text(s.to_ascii_uppercase())),
                None => Err(self.err(span, ErrorKind::Type, "str_upper expects a string".to_string())),
            },
            ("str_lower", [a]) => match str_of(a) {
                Some(s) => Ok(text(s.to_ascii_lowercase())),
                None => Err(self.err(span, ErrorKind::Type, "str_lower expects a string".to_string())),
            },
            ("str_trim", [a]) => match str_of(a) {
                Some(s) => Ok(text(s.trim_ascii())),
                None => Err(self.err(span, ErrorKind::Type, "str_trim expects a string".to_string())),
            },
            ("str_parse_int", [a]) => match str_of(a) {
                Some(s) => match std::str::from_utf8(s.trim_ascii()).ok().and_then(|s| s.parse::<i64>().ok()) {
                    Some(n) => Ok(Value::Int(n)),
                    None => Err(self.err(span, ErrorKind::Type, no_number(s, "an integer"))),
                },
                None => Err(self.err(span, ErrorKind::Type, "str_parse_int expects a string".to_string())),
            },
            ("str_parse_float", [a]) => match str_of(a) {
                Some(s) => parse_float(s).map(Value::Float).ok_or_else(|| self.err(span, ErrorKind::Type, no_number(s, "a number"))),
                None => Err(self.err(span, ErrorKind::Type, "str_parse_float expects a string".to_string())),
            },
            ("int_to_str", [Value::Big(n)]) => Ok(text(n.to_string())),
            ("int_to_str", [Value::Int(n)]) => Ok(text(n.to_string())),
            ("float_to_str", [x]) if x.as_num().is_some() => Ok(text(float_text(x.as_num().unwrap_or(0.0), 6))),
            ("float_to_str", [x, Value::Int(n)]) if x.as_num().is_some() => {
                if !(0..=100).contains(n) {
                    return Err(self.err(span, ErrorKind::Bounds, format!("{} decimals, but 0 to 100 are possible", n)));
                }
                Ok(text(float_text(x.as_num().unwrap_or(0.0), *n as usize)))
            }
            ("float_shortest", [x]) if x.as_num().is_some() => Ok(text(shortest_text(x.as_num().unwrap_or(0.0)))),
            (crate::ast::JOIN | crate::ast::ADD, parts) => {
                let mut whole = Vec::with_capacity(parts.iter().filter_map(str_of).map(|p| p.len()).sum());
                parts.iter().for_each(|p| p.render(&mut whole));
                Ok(text(whole))
            }
            (crate::ast::SHOW, [v, layout @ ..]) => Ok(text(laid_out(v, layout.first().and_then(str_of)))),
            ("format", [Value::Str(tmpl), Value::Array(args)]) => {
                let mut rendered: Vec<&[u8]> = Vec::with_capacity(args.len());
                for a in args {
                    match a {
                        Value::OwnedStr(x) | Value::Str(x) => rendered.push(x),
                        other => {
                            return Err(self.err(
                                span,
                                ErrorKind::Type,
                                format!("format arguments must be String, found {}", other.type_name()),
                            ))
                        }
                    }
                }
                match render_format(tmpl, &rendered) {
                    Ok(out) => Ok(text(out)),
                    Err(msg) => Err(self.err(span, ErrorKind::Type, msg)),
                }
            }
            ("env", [Value::Str(n)]) => Ok(text(std::env::var_os(os_text(n)).unwrap_or_default().into_encoded_bytes())),
            ("process_id", []) if cfg!(target_os = "wasi") => Err(self.err(span, ErrorKind::Unsupported, "WASI does not provide process IDs")),
            ("process_id", []) => Ok(Value::Int(process_id() as i64)),
            ("clock_ms", []) => {
                let d = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                Ok(Value::Int(d))
            }
            ("monotonic_ms", []) => Ok(Value::Int(self.clock.now() / 1_000_000)),
            ("sleep_ms", [Value::Int(ms)]) => {
                if *ms > 0 {
                    if cfg!(target_os = "wasi") { return Err(self.err(span, ErrorKind::Unsupported, NO_WASI_TIMER)); }
                    // Who looks at the output sees all of it meanwhile.
                    self.flush();
                    self.clock.rest(self.clock.after(*ms));
                }
                Ok(Value::Unit)
            }
            ("rand_i64", [Value::Int(lo), Value::Int(hi)]) => {
                let (lo, hi) = (*lo, *hi);
                if hi <= lo {
                    return Ok(Value::Int(lo));
                }
                let nanos = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_nanos() as u64)
                    .unwrap_or(0);
                let state = nanos ^ ((process_id() as u64) << 32);
                let r = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 16;
                let span = (hi - lo) as u64;
                Ok(Value::Int(lo + (r % span) as i64))
            }
            ("exec", [Value::Str(cmd)]) => match std::process::Command::new("sh").arg("-c").arg(os_text(cmd)).output() {
                Ok(out) => Ok(text(out.stdout)),
                Err(e) => Err(self.err(span, ErrorKind::Unsupported, telling("cannot run `", cmd, &format!("`: {}", e)))),
            },
            ("exec_status", [Value::Str(cmd)]) => match std::process::Command::new("sh").arg("-c").arg(os_text(cmd)).status() {
                Ok(st) => Ok(Value::Int(st.code().unwrap_or(-1) as i64)),
                Err(_) => Ok(Value::Int(-1)),
            },
            ("stdin_read_all", []) => {
                let all = self.read(&self.stdin.clone(), &Ask::Rest);
                self.stdin_text(all, span)
            }
            ("assert", [Value::Bool(true), _]) => Ok(Value::Unit),
            ("assert", [Value::Bool(false), Value::Str(msg)]) => {
                Err(self.err(span, ErrorKind::Contract, telling("assertion failed: ", msg, "")))
            }
            ("arg_count", []) => Ok(Value::Int(ARGS.with(|a| a.borrow().len() as i64))),
            ("arg", [Value::Int(i)]) => {
                let i = *i;
                ARGS.with(|a| {
                    let a = a.borrow();
                    if i < 0 || i as u64 >= a.len() as u64 {
                        Err(RuntimeError {
                            span,
                            fn_name: "<builtin>".to_string(),
                            kind: ErrorKind::Bounds,
                            msg: format!("argument {} out of range ({} arguments)", i, a.len()).into(),
                            elsewhere: false,
                        })
                    } else {
                        Ok(Value::Str(Rc::new(a[i as usize].as_encoded_bytes().to_vec())))
                    }
                })
            }
            ("file_read", [Value::Str(path), more @ ..]) => {
                let read = match more {
                    [Value::Int(from), more @ ..] => {
                        let size = if let [Value::Int(n), ..] = more { (*n).max(1) as u64 } else { u64::MAX };
                        let end = if let [_, Value::Str(end)] = more { &end[..] } else { b"\n" };
                        self.read_part(path, (*from).max(0) as u64, size, end)
                    }
                    _ => std::fs::read(os_text(path)),
                };
                read.map(text).map_err(|e| self.err(span, ErrorKind::Unsupported, telling("cannot read ", path, &format!(": {}", e))))
            }
            ("file_write", [Value::Str(path), Value::Str(contents) | Value::OwnedStr(contents)]) => {
                Ok(Value::Bool(std::fs::write(os_text(path), &contents[..]).is_ok()))
            }
            ("file_exists", [Value::Str(path)]) => Ok(Value::Bool(std::path::Path::new(&os_text(path)).exists())),
            ("list_dir", [Value::Str(path)]) => Ok(directory_names(path, false)),
            ("remove_file", [Value::Str(path)]) => {
                while self.take_file(path, None).is_some() {}
                Ok(Value::Bool(std::fs::remove_file(os_text(path)).is_ok()))
            }
            ("file_size", [Value::Str(path)]) => Ok(Value::Int(
                std::fs::metadata(os_text(path)).map(|m| m.len() as i64).unwrap_or(-1),
            )),
            ("is_file", [Value::Str(path)]) => Ok(Value::Bool(
                std::fs::metadata(os_text(path)).map(|m| m.is_file()).unwrap_or(false),
            )),
            ("is_dir", [Value::Str(path)]) => Ok(Value::Bool(
                std::fs::metadata(os_text(path)).map(|m| m.is_dir()).unwrap_or(false),
            )),
            ("create_dir", [Value::Str(path)]) => Ok(Value::Bool(std::fs::create_dir(os_text(path)).is_ok())),
            ("file_append", [Value::Str(path), Value::Str(contents) | Value::OwnedStr(contents)]) => {
                let ok = std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(os_text(path))
                    .and_then(|mut f| f.write_all(contents))
                    .is_ok();
                Ok(Value::Bool(ok))
            }
            ("read_line", []) => {
                let line = self.read(&self.stdin.clone(), &Ask::Line);
                self.stdin_text(trim_returns(line), span)
            }
            ("max", [a, b]) => Ok(Value::Float(match (a.as_num().unwrap_or(f64::NAN), b.as_num().unwrap_or(f64::NAN)) {
                (a, b) if a >= b => a,
                (_, b) => b,
            })),
            _ => {
                if self.fns.contains_key(name) {
                    self.call(name, args, span)
                } else {
                    Err(self.unknown(name, span))
                }
            }
        }
    }

    /// An operation with a number above `i64::MAX` whose result is no `u64`.
    #[inline(never)]
    fn big(&self, op: BinOp, x: i128, y: i128, span: Span) -> Result<Value, RuntimeError> {
        Ok(Value::Bool(match op {
            BinOp::Eq => x == y,
            BinOp::Ne => x != y,
            BinOp::Lt => x < y,
            BinOp::Le => x <= y,
            BinOp::Gt => x > y,
            BinOp::Ge => x >= y,
            _ => return self.exact(op, x, y, false, span),
        }))
    }

    #[inline]
    fn binop(&self, op: BinOp, a: Value, b: Value, span: Span) -> Result<Value, RuntimeError> {
        use Value::*;
        if matches!(a, Big(_)) || matches!(b, Big(_)) {
            if let (Some(x), Some(y)) = (a.wide(), b.wide()) {
                return self.big(op, x, y, span);
            }
        }
        match op {
            BinOp::Eq => Ok(Bool(val_eq(&a, &b))),
            BinOp::Ne => Ok(Bool(!val_eq(&a, &b))),
            BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
                // Not through f64: it cannot tell large neighbours apart.
                if let (Int(x), Int(y)) = (&a, &b) {
                    return Ok(Bool(match op {
                        BinOp::Lt => x < y,
                        BinOp::Le => x <= y,
                        BinOp::Gt => x > y,
                        _ => x >= y,
                    }));
                }
                let (x, y) = (a.as_num(), b.as_num());
                match (x, y) {
                    (Some(x), Some(y)) => Ok(Bool(match op {
                        BinOp::Lt => x < y,
                        BinOp::Le => x <= y,
                        BinOp::Gt => x > y,
                        _ => x >= y,
                    })),
                    _ => match (str_of(&a), str_of(&b)) {
                        (Some(x), Some(y)) => Ok(Bool(match op {
                            BinOp::Lt => x < y,
                            BinOp::Le => x <= y,
                            BinOp::Gt => x > y,
                            _ => x >= y,
                        })),
                        _ => Err(self.err(span, ErrorKind::Type, format!("cannot order {} and {}", a.type_name(), b.type_name()))),
                    },
                }
            }
            BinOp::Add => match (&a, &b) {
                (Int(x), Int(y)) => x
                    .checked_add(*y)
                    .map(Int)
                    .ok_or_else(|| self.err(span, ErrorKind::Overflow, format!("integer overflow: {} + {}", x, y))),
                (Str(x), Str(y)) => Ok(Str(Rc::new([&x[..], y].concat()))),
                _ => self.float_op(op, &a, &b, span),
            },
            BinOp::Sub => match (&a, &b) {
                (Int(x), Int(y)) => x
                    .checked_sub(*y)
                    .map(Int)
                    .ok_or_else(|| self.err(span, ErrorKind::Overflow, format!("integer overflow: {} - {}", x, y))),
                _ => self.float_op(op, &a, &b, span),
            },
            BinOp::Mul => match (&a, &b) {
                (Int(x), Int(y)) => x
                    .checked_mul(*y)
                    .map(Int)
                    .ok_or_else(|| self.err(span, ErrorKind::Overflow, format!("integer overflow: {} * {}", x, y))),
                _ => self.float_op(op, &a, &b, span),
            },
            BinOp::Div => match (&a, &b) {
                (Int(_), Int(0)) => Err(self.err(span, ErrorKind::DivZero, "integer division by zero".to_string())),
                (Int(x), Int(y)) => x
                    .checked_div(*y)
                    .map(Int)
                    .ok_or_else(|| self.err(span, ErrorKind::Overflow, format!("integer overflow: {} / {}", x, y))),
                _ => self.float_op(op, &a, &b, span),
            },
            BinOp::Rem => match (&a, &b) {
                (Int(_), Int(0)) => Err(self.err(span, ErrorKind::DivZero, "integer remainder by zero".to_string())),
                (Int(x), Int(y)) => x
                    .checked_rem(*y)
                    .map(Int)
                    .ok_or_else(|| self.err(span, ErrorKind::Overflow, format!("integer overflow: {} % {}", x, y))),
                _ => self.float_op(op, &a, &b, span),
            },
            _ if op.is_bitwise() => match (&a, &b) {
                (Int(x), Int(y)) => op.bitwise(*x, *y).map(Int).ok_or_else(|| {
                    self.err(span, ErrorKind::Overflow, format!("shift amount {} is outside 0..=63", y))
                }),
                _ => Err(self.err(
                    span,
                    ErrorKind::Type,
                    format!("cannot apply `{}` to {} and {}", crate::check::op_text(op), a.type_name(), b.type_name()),
                )),
            },
            _ => Err(self.err(span, ErrorKind::Type, "logical op reached arithmetic path".to_string())),
        }
    }

    fn float_op(&self, op: BinOp, a: &Value, b: &Value, span: Span) -> Result<Value, RuntimeError> {
        match (a.as_num(), b.as_num()) {
            (Some(x), Some(y)) => Ok(Value::Float(match op {
                BinOp::Add => x + y,
                BinOp::Sub => x - y,
                BinOp::Mul => x * y,
                BinOp::Div => x / y,
                BinOp::Rem => x % y,
                _ => unreachable!(),
            })),
            _ => Err(self.err(
                span,
                ErrorKind::Type,
                format!("cannot apply `{:?}` to {} and {}", op, a.type_name(), b.type_name()),
            )),
        }
    }
}

impl<'a> Interp<'a> {
    /// Evaluates call arguments: `&place` becomes a shared cell, `&mut place`
    /// a cell written back after the call, and reference variables are
    /// forwarded as references.
    fn eval_args(
        &mut self,
        args: &'a [Expr],
        // Which parameters are references.
        ref_flags: Option<&[bool]>,
        env: &mut Env<'a>,
        given: &mut Given<'a>,
    ) -> Result<(), RuntimeError> {
        for (i, a) in args.iter().enumerate() {
            self.eval_arg(a, ref_flags.is_some_and(|p| p.get(i) == Some(&true)), env, given)?;
        }
        Ok(())
    }

    #[inline]
    fn eval_arg(&mut self, a: &'a Expr, wants_ref: bool, env: &mut Env<'a>, given: &mut Given<'a>) -> Result<(), RuntimeError> {
        if wants_ref {
            if let ExprKind::Var(n) = &a.kind {
                if let Some(v @ Value::Ref(_)) = env.get(n) {
                    given.vals.push(v.clone());
                    return Ok(());
                }
            }
        }
        match &a.kind {
            ExprKind::Borrow(place, m) => {
                self.freeze(place, *m, env)?;
                let v = self.eval(place, env)?;
                given.lend(place, *m, v);
            }
            _ => given.vals.push(self.eval(a, env)?),
        }
        Ok(())
    }

    fn write_back(&mut self, back: Vec<(&'a Expr, Rc<RefCell<Value>>)>, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        for (place, cell) in back {
            let v = cell.borrow().clone();
            self.assign(place, v, env)?;
        }
        Ok(())
    }

    /// Writes back any pending `&mut` borrows that target `name`, so a read
    /// after the reference's last use sees the mutations (as C pointers would).
    fn flush_pending_for(&mut self, name: &str, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        if env.pending.is_empty() {
            return Ok(());
        }
        let mut i = 0;
        while i < env.pending.len() {
            if root_name(env.pending[i].place) == Some(name) {
                let p = env.pending.remove(i);
                if matches!(p.place.kind, ExprKind::Var(_)) {
                    if let Some(slot) = env.get_mut(name) {
                        *slot = p.cell.borrow().clone();
                    }
                } else {
                    self.give_back(p, env)?;
                }
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    /// Runs `f`, and gives the error that stopped it.
    fn attempt(&mut self, f: &Value, span: Span) -> Result<Option<RuntimeError>, RuntimeError> {
        let here = self.own.mark();
        let result = self.invoke_closure(f.clone(), &[], &mut Env::new(), span);
        self.own.back_to(here);
        match result {
            Ok(_) => Ok(None),
            Err(e) if e.ends_program() => Err(e),
            Err(e) => Ok(Some(e)),
        }
    }

    /// What `std::task::attempt` says about an error.
    fn told(&self, e: &RuntimeError) -> Vec<u8> {
        let at = if e.span.line == 0 { String::new() } else { format!(" ({}:{})", e.span.file_name(&self.opts.file), e.span.line) };
        telling(&format!("{} in `{}`: ", e.kind.text(), e.fn_name), &e.msg, &at)
    }

    /// Runs `f`, the value of `work`, as another thread would. The interpreter is
    /// single-threaded: it runs now, which is observationally the same as a thread that is
    /// joined before anything else is observed.
    fn spawn(&mut self, mut f: Value, work: &Expr, span: Span) -> Result<Value, RuntimeError> {
        if let (Value::Closure(c), ExprKind::Closure(_)) = (&f, &work.kind) {
            // The thread gets storage that no other handle leads to.
            let mut c = (**c).clone();
            for (name, v) in &mut c.captured {
                *v = match &*v {
                    Value::Ref(cell) if !self.thread_reads.contains(&(address(work), name.clone())) => {
                        let own = cell.borrow().with_own_storage();
                        *cell.borrow_mut() = own;
                        continue;
                    }
                    Value::Ref(cell) => Value::Ref(Rc::new(RefCell::new(cell.borrow().with_own_storage()))),
                    v => v.with_own_storage(),
                };
            }
            f = Value::Closure(Rc::new(c));
        }
        let (data, code) = self.closure(&f, span)?;
        let attempts = std::mem::take(&mut self.own.attempts);
        self.threads += 1;
        let result = if code.waits { self.take_turns(tasks::Work::Closure(f, span)) } else { self.run_closure(&data, &code, Vec::new(), span) };
        self.threads -= 1;
        self.own.attempts = attempts;
        // An `attempt` around it is on this thread, and an error there ends the program.
        result.map_err(|e| RuntimeError { elsewhere: true, ..e })?;
        self.next_thread += 1;
        Ok(Value::Thread(self.next_thread))
    }

    /// The number of `cl` in `codes`.
    fn code_of(&mut self, cl: &'a ClosureExpr) -> usize {
        if let Some(at) = self.code_at.get(&address(cl)) {
            return *at;
        }
        let code = Code {
            cl,
            home: self.own.fn_stack.last().copied().unwrap_or("<top>"),
            frees: crate::ast::free_vars(&cl.body, &cl.params),
            refs: cl.params.iter().map(|(_, t)| matches!(t, Type::Ref(..))).collect(),
            waits: self.waits.at(&cl.body),
        };
        self.codes.push(Rc::new(code));
        self.code_at.insert(address(cl), self.codes.len() - 1);
        self.codes.len() - 1
    }

    fn closure(&self, f: &Value, span: Span) -> Result<(Rc<ClosureData>, Rc<Code<'a>>), RuntimeError> {
        match f {
            Value::Closure(data) => Ok((data.clone(), self.codes[data.code].clone())),
            other => Err(self.err(span, ErrorKind::Type, format!("cannot call {}", other.type_name()))),
        }
    }

    fn invoke_closure(&mut self, f: Value, args: &'a [Expr], env: &mut Env<'a>, span: Span) -> Result<Value, RuntimeError> {
        let (data, code) = self.closure(&f, span)?;
        let frozen = self.own.frozen.len();
        let mut given = Given::default();
        self.eval_args(args, Some(&code.refs), env, &mut given)?;
        let result = self.run_closure(&data, &code, given.vals, span)?;
        self.write_back(given.back, env)?;
        self.own.frozen.truncate(frozen);
        Ok(result)
    }

    fn run_closure(&mut self, data: &ClosureData, code: &Code<'a>, args: Vec<Value>, span: Span) -> Result<Value, RuntimeError> {
        let mut env = self.enter_closure(data, code, args, span)?;
        let frozen = std::mem::take(&mut self.own.frozen);
        let flow = self.exec_block(&code.cl.body, &mut env);
        self.own.frozen = frozen;
        self.leave_closure(flow)
    }

    /// Begins a call of a closure: what it has taken from outside is there, and its parameters.
    fn enter_closure(&mut self, data: &ClosureData, code: &Code<'a>, args: Vec<Value>, span: Span) -> Result<Env<'a>, RuntimeError> {
        if self.is_too_deep() {
            return Err(self.err(span, ErrorKind::StackOverflow, "call depth limit reached".to_string()));
        }
        self.own.depth += 1;
        self.own.fn_stack.push(code.home);
        let mut env = Env::new();
        for (n, v) in &data.captured {
            env.insert(n.clone(), v.clone());
        }
        for ((name, _), v) in code.cl.params.iter().zip(args) {
            env.insert(name.as_str(), v);
        }
        Ok(env)
    }

    fn leave_closure(&mut self, flow: Result<Flow, RuntimeError>) -> Result<Value, RuntimeError> {
        self.own.depth -= 1;
        let flow = flow?;
        self.own.fn_stack.pop();
        Ok(match flow {
            Flow::Return(v) => v,
            _ => Value::Unit,
        })
    }

    /// Whether `e` is a variable, or a part of one that `lvalue` can reach. The
    /// elements of a `Vec` are copies, so nothing inside them is a place.
    fn is_place(&self, e: &Expr, env: &Env) -> bool {
        matches!(e.kind, ExprKind::Var(_)) || reach(e, env).is_some()
    }

    fn root_is_ref(&self, e: &Expr, env: &Env) -> bool {
        match root_name(e) {
            Some(r) => matches!(env.get(r), Some(Value::Ref(_))),
            None => false,
        }
    }

    /// Collects the path from a variable to a nested place, evaluating index
    /// expressions in the current environment.
    fn path_steps(&mut self, e: &'a Expr, env: &mut Env<'a>) -> Result<Vec<Step>, RuntimeError> {
        match &e.kind {
            ExprKind::Var(_) => Ok(Vec::new()),
            ExprKind::Field(base, f) => {
                let mut steps = self.path_steps(base, env)?;
                steps.push(Step::Field(f.clone()));
                Ok(steps)
            }
            ExprKind::Index(base, idx) => {
                let i = self.index_value(idx, env)?;
                let mut steps = self.path_steps(base, env)?;
                steps.push(Step::Index(i, e.span));
                Ok(steps)
            }
            _ => Err(self.err(e.span, ErrorKind::Type, "invalid assignment target".to_string())),
        }
    }

    /// Assignment that writes through a reference when the root is one.
    fn assign(&mut self, target: &'a Expr, value: Value, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        let frozen = self.own.frozen.len();
        self.freeze(target, false, env)?;
        self.assign_frozen(target, value, env)?;
        self.own.frozen.truncate(frozen);
        Ok(())
    }

    fn assign_frozen(&mut self, target: &'a Expr, value: Value, env: &mut Env<'a>) -> Result<(), RuntimeError> {
        // `v[i] = x` where v is a Vec-like struct: the elements live in a
        // shared Buffer, so the write goes through the buffer's cell.
        if let ExprKind::Index(base, idx) = &target.kind {
            // Fast path: `arr[i] = x` where `arr` is a plain local array.
            if let ExprKind::Var(name) = &base.kind {
                if !env.pending.is_empty() {
                    self.flush_pending_for(name, env)?;
                }
                let is_array = matches!(env.get(name), Some(Value::Array(_)));
                if is_array {
                    let i_val = self.index_value(idx, env)?;
                    let i = self.index_int(&i_val, idx, target)?;
                    if let Some(Value::Array(items)) = env.get_mut(name) {
                        let len = items.len();
                        if i < 0 || i as u64 >= len as u64 {
                            return Err(self.missed(target, ErrorKind::Bounds, format!("index {} out of bounds for array of length {}", i, len),
                            ));
                        }
                        items[i as usize] = value;
                        return Ok(());
                    }
                }
            }
            // Only Vec-like structs take this path. Variables are inspected by
            // reference so that plain array writes stay O(1) instead of
            // cloning the container.
            let storage = match &base.kind {
                ExprKind::Var(root) => match env.get(root) {
                    Some(v) => vec_storage(v),
                    None => None,
                },
                _ => {
                    let container = self.eval(base, env).unwrap_or(Value::Unit);
                    vec_storage(&container)
                }
            };
            if let Some((buf, len)) = storage {
                let i = self.index_value(idx, env)?;
                let i = self.index_int(&i, idx, target)?;
                let mut items = buf.borrow_mut();
                if i < 0 || i as u64 >= len as u64 {
                    return Err(self.err(
                        target.span,
                        ErrorKind::Bounds,
                        format!("index {} out of bounds for Vec of length {}", i, len),
                    ));
                }
                items[i as usize] = value;
                return Ok(());
            }
        }
        let root = match root_name(target) {
            Some(r) => r,
            None => return Err(self.err(target.span, ErrorKind::Type, "invalid assignment target".to_string())),
        };
        let cell = match env.get(root) {
            Some(Value::Ref(c)) => Some(c.clone()),
            _ => None,
        };
        match cell {
            None => {
                if !self.is_place(target, env) {
                    // Inside an element of a `Vec`.
                    let steps = self.path_steps(target, env)?;
                    self.flush_pending_for(root, env)?;
                    return match env.get_mut(root) {
                        Some(v) => self.apply_steps(v, &steps, value, target.span),
                        None => Err(self.err(target.span, ErrorKind::Type, format!("unknown variable `{}`", root))),
                    };
                }
                let place = self.lvalue(target, env)?;
                if let Value::Ref(inner) = place {
                    let inner = inner.clone();
                    *inner.borrow_mut() = value;
                    Ok(())
                } else {
                    *place = value;
                    Ok(())
                }
            }
            Some(cell) => {
                let steps = self.path_steps(target, env)?;
                let mut current = cell.borrow().clone();
                self.apply_steps(&mut current, &steps, value, target.span)?;
                *cell.borrow_mut() = current;
                Ok(())
            }
        }
    }

    fn apply_steps(&self, cur: &mut Value, steps: &[Step], value: Value, span: Span) -> Result<(), RuntimeError> {
        if let Value::Ref(cell) = cur {
            // Writing through a reference field updates the referent.
            let mut inner = cell.borrow().clone();
            self.apply_steps(&mut inner, steps, value, span)?;
            *cell.borrow_mut() = inner;
            return Ok(());
        }
        match steps.first() {
            None => {
                *cur = value;
                Ok(())
            }
            Some(Step::Field(f)) => match cur {
                Value::Tuple(items) => match f.parse::<usize>().ok().and_then(|i| items.get_mut(i)) {
                    Some(v) => self.apply_steps(v, &steps[1..], value, span),
                    None => Err(self.err(span, ErrorKind::Type, format!("tuple has no field `{}`", f))),
                },
                Value::Struct(sd) => match Rc::make_mut(sd).fields.iter_mut().find(|(k, _)| **k == *f) {
                    Some((_, v)) => self.apply_steps(v, &steps[1..], value, span),
                    None => Err(self.err(span, ErrorKind::Type, format!("no field `{}`", f))),
                },
                other => Err(self.err(
                    span,
                    ErrorKind::Type,
                    format!("cannot access field `{}` on {}", f, other.type_name()),
                )),
            },
            Some(Step::Index(Value::Big(n), at)) => Err(self.err(*at, ErrorKind::Bounds, format!("index {} out of bounds", n))),
            Some(Step::Index(Value::Int(i), at)) if vec_storage(cur).is_some() => {
                let (storage, len) = vec_storage(cur).unwrap();
                let mut items = storage.borrow_mut();
                match usize::try_from(*i).ok().and_then(|i| items[..len].get_mut(i)) {
                    Some(v) => self.apply_steps(v, &steps[1..], value, span),
                    None => Err(self.err(
                        *at,
                        ErrorKind::Bounds,
                        format!("index {} out of bounds for Vec of length {}", i, len),
                    )),
                }
            }
            Some(Step::Index(i, at)) => match (cur, i) {
                (Value::Array(items), Value::Int(i)) => match usize::try_from(*i).ok().and_then(|i| items.get_mut(i)) {
                    Some(v) => self.apply_steps(v, &steps[1..], value, span),
                    None => Err(self.err(
                        *at,
                        ErrorKind::Bounds,
                        format!("index {} out of bounds for array of length {}", i, items.len()),
                    )),
                },
                (other, _) => Err(self.err(span, ErrorKind::Type, format!("cannot index {}", other.type_name()))),
            },
        }
    }
}

#[derive(Clone)]
enum Step {
    Field(String),
    Index(Value, Span),
}

fn root_name(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Index(b, _) | ExprKind::Field(b, _) => root_name(b),
        _ => None,
    }
}

/// Whether it can show in which order the indexes inside of `place` are evaluated: two of them may
/// stop with an error, or one runs code, which may change what another one reads.
fn order_shows(place: &Expr) -> bool {
    let (mut all, mut stop, mut runs) = (0, 0, false);
    let mut at = place;
    while let ExprKind::Index(base, _) | ExprKind::Field(base, _) = &at.kind {
        if let ExprKind::Index(_, idx) = &at.kind {
            let known = matches!(idx.kind, ExprKind::Int(_));
            all += !known as u32;
            if !known && !matches!(idx.kind, ExprKind::Var(_)) {
                stop += 1;
                runs |= crate::range::contains_call(idx);
            }
        }
        at = base;
    }
    stop > 1 || runs && all > 1
}
