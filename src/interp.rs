//! Tree-walking interpreter for Krait.
//!
//! This is the semantic reference for the language: it defines what a program
//! means. Contracts are checked here at every call boundary, and array
//! indexing is always bounds-checked.

use crate::ast::*;
use crate::check::Checked;
use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::io::Write;

thread_local! {
    /// Command line arguments, set by the CLI before running.
    pub static ARGS: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

#[derive(Clone, Debug, PartialEq)]
pub struct StructData {
    pub name: String,
    pub fields: Vec<(String, Value)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct EnumData {
    pub name: String,
    pub variant: String,
    pub payload: Vec<Value>,
}

#[derive(Debug, PartialEq)]
pub enum Value {
    Int(i64),
    /// A `u64` above `i64::MAX`; a smaller one is an `Int`.
    Big(u64),
    Float(f64),
    Bool(bool),
    /// Text is shared, so that to pass a long one costs no more than to pass a number.
    Str(Rc<String>),
    /// Heap-allocated, growable string (the `String` type).
    OwnedStr(Rc<String>),
    Array(Vec<Value>),
    Struct(Box<StructData>),
    /// A reference to a caller's storage, shared for the duration of a call.
    Ref(Rc<RefCell<Value>>),
    /// Enum value: enum name, variant name, payload.
    Enum(Rc<EnumData>),
    /// A closure: parameters, body and captured environment.
    Closure(Rc<ClosureData>),
    /// Heap array: a handle to shared storage.
    Buffer(Rc<RefCell<Vec<Value>>>),
    /// NUL-terminated C string.
    CStr(String),
    /// Opaque C pointer.
    Ptr(usize),
    Tuple(Vec<Value>),
    /// Handle returned by `spawn`.
    Thread(i64),
    Unit,
}

#[derive(Clone, Debug)]
pub struct ClosureData {
    id: usize,
    /// The function that it is written in.
    home: String,
    params: Vec<(String, Type)>,
    body: Block,
    captured: Vec<(String, Value)>,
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
                s.fields.iter_mut().for_each(|f| f.1 = f.1.with_own_storage());
                Value::Struct(s)
            }
            Value::Enum(e) => {
                Value::Enum(Rc::new(EnumData { name: e.name.clone(), variant: e.variant.clone(), payload: all(&e.payload) }))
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
            Value::Ptr(_) => "Ptr",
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

    pub fn render(&self) -> String {
        match self {
            Value::Int(n) => n.to_string(),
            Value::Big(n) => n.to_string(),
            Value::Float(x) => float_text(*x, 6),
            Value::Bool(b) => b.to_string(),
            Value::Str(s) | Value::OwnedStr(s) => String::clone(s),
            Value::Array(items) => {
                let items: Vec<String> = items.iter().map(|v| v.render()).collect();
                format!("[{}]", items.join(", "))
            }
            Value::Struct(sd) => {
                let fields: Vec<String> = sd.fields.iter().map(|(k, v)| format!("{}: {}", k, v.render())).collect();
                format!("{} {{ {} }}", sd.name, fields.join(", "))
            }
            Value::Ref(cell) => cell.borrow().render(),
            Value::Enum(ed) => {
                let payload: Vec<String> = ed.payload.iter().map(|p| p.render()).collect();
                if payload.is_empty() {
                    format!("{}::{}", ed.name, ed.variant)
                } else {
                    format!("{}::{}({})", ed.name, ed.variant, payload.join(", "))
                }
            }
            Value::Closure(_) => "<closure>".to_string(),
            Value::CStr(s) => s.clone(),
            Value::Ptr(p) => format!("0x{:x}", p),
            Value::Tuple(items) => {
                let items: Vec<String> = items.iter().map(|v| v.render()).collect();
                format!("({})", items.join(", "))
            }
            Value::Buffer(items) => {
                let items: Vec<String> = items.borrow().iter().map(|v| v.render()).collect();
                format!("Buffer[{}]", items.join(", "))
            }
            Value::Thread(n) => format!("<thread {}>", n),
            Value::Unit => "()".to_string(),
        }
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
    Unsupported,
    /// What native code may be able to do.
    NativeOnly,
    /// Not an error: `return`, `break` or `continue` inside a value, on its way
    /// from the middle of an expression to the enclosing block. See `jump`.
    Jump,
}

#[derive(Clone, Debug)]
pub struct RuntimeError {
    pub span: Span,
    pub fn_name: String,
    pub kind: ErrorKind,
    pub msg: String,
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
            ErrorKind::Unsupported | ErrorKind::NativeOnly | ErrorKind::Jump => "unsupported",
        }
    }
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions { check_contracts: true, max_depth: 20_000, file: String::new() }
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
    /// `&mut` locals awaiting write-back when their scope ends:
    /// (scope depth, place to write back to, shared cell).
    pending: Vec<(usize, &'a Expr, Rc<RefCell<Value>>)>,
    /// Nesting depth of interpreter blocks.
    depth: usize,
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
}

/// `x` with that many decimals, as `krait_f64_text` of the C backend writes it.
fn float_text(x: f64, decimals: usize) -> String {
    if x.is_nan() { "nan".to_string() } else { format!("{:.*}", decimals, x) }
}

/// The fewest digits that read back as `x`, found as in `krait_string_shortest`: Rust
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
fn parse_float(s: &str) -> Option<f64> {
    let s = s.trim_matches(|c: char| c.is_ascii_whitespace());
    // Rust also takes `inf` and `nan`.
    let plain = s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'+' | b'-' | b'.' | b'e' | b'E'));
    if plain { s.parse().ok() } else { None }
}

/// A text for an error, as far as native code has room for it.
fn shown(s: &str) -> &str {
    let mut n = s.find('\0').unwrap_or(s.len()).min(200);
    while !s.is_char_boundary(n) {
        n -= 1;
    }
    &s[..n]
}

fn no_number(s: &str, what: &str) -> String {
    format!("cannot parse `{}` as {}", shown(s), what)
}

/// `{}` placeholders, with `{{` and `}}` escaping literal braces.
pub fn render_format(tmpl: &str, args: &[String]) -> Result<String, String> {
    let chars: Vec<char> = tmpl.chars().collect();
    let mut out = String::new();
    let mut ai = 0;
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '{' && i + 1 < chars.len() && chars[i + 1] == '{' {
            out.push('{');
            i += 2;
        } else if chars[i] == '}' && i + 1 < chars.len() && chars[i + 1] == '}' {
            out.push('}');
            i += 2;
        } else if chars[i] == '{' && i + 1 < chars.len() && chars[i + 1] == '}' {
            match args.get(ai) {
                Some(a) => out.push_str(a),
                None => return Err("format: not enough arguments".to_string()),
            }
            ai += 1;
            i += 2;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    if ai != args.len() {
        return Err("format: too many arguments".to_string());
    }
    Ok(out)
}

/// The interpreter can stand in for a subset of libc math so FFI programs
/// stay testable without a C toolchain. Anything else is native-only.
#[cfg(unix)]
/// Whether `call_extern` has an implementation of this C function.
pub fn knows_extern(symbol: &str) -> bool {
    matches!(
        symbol,
        "atan2" | "hypot" | "cbrt" | "exp" | "log" | "log10" | "ceil" | "round" | "trunc" | "fmod" | "copysign" | "fmin" | "fmax" | "atoi"
    )
}

fn call_extern(symbol: &str, args: &[Value]) -> Option<Result<Value, String>> {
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
        "krait_task_join" | "krait_task_join_for" | "krait_task_done" => return Some(Ok(Value::Bool(true))),
        "krait_task_pause" | "krait_task_line_call" => return Some(Ok(Value::Unit)),
        "krait_task_line_new" => return Some(Ok(Value::Ptr(1))),
        "krait_task_line_wait" => return Some(Err("this waits for a task that starts later; the interpreter runs each task when it starts, so use native code".to_string())),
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
            Some(Value::CStr(s)) => return Some(Ok(Value::Int(s.trim().parse::<i32>().unwrap_or(0) as i64))),
            _ => return None,
        },
        _ => return None,
    };
    Some(Ok(Value::Float(r)))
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
    let Some(rest) = s.get(from..) else { return -1 };
    let at = if part.is_empty() { Some(0) } else { rest.windows(part.len()).position(|w| w == part) };
    at.map_or(-1, |i| (from + i) as i64)
}

/// A file that was read up to `next`, and not to its end. The next piece comes from the same file,
/// even if its name belongs to another one by then: see `runtime/files.c`.
struct OpenFile {
    path: String,
    next: u64,
    file: std::fs::File,
}

/// Text with a `?` for each byte that is no UTF-8. It is as long as the bytes were, so that
/// who counts them knows where the next part begins.
fn same_length_text(mut bytes: Vec<u8>) -> String {
    loop {
        match String::from_utf8(bytes) {
            Ok(s) => return s,
            Err(e) => {
                let at = e.utf8_error().valid_up_to();
                bytes = e.into_bytes();
                bytes[at] = b'?';
            }
        }
    }
}

/// The value of a type that has one without anything in it: see `check::has_empty`.
fn empty_value(t: &Type, checked: &Checked) -> Value {
    let all = |ts: &[Type]| ts.iter().map(|t| empty_value(t, checked)).collect::<Vec<_>>();
    match t {
        Type::Bool => Value::Bool(false),
        Type::Str => Value::Str(Rc::new(String::new())),
        Type::String => text(String::new()),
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
                let fields = checked.structs[n].iter().map(|(f, t)| (f.clone(), empty_value(t, checked))).collect();
                Value::Struct(Box::new(StructData { name: n.clone(), fields }))
            }
        },
        _ => Value::Int(0),
    }
}

fn monotonic_ms() -> i64 {
    static START: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as i64
}

/// Reading a field that holds a reference yields the referent.
fn deref_value(v: Value) -> Value {
    match v {
        Value::Ref(cell) => cell.borrow().clone(),
        other => other,
    }
}

/// A new `String`.
fn text(s: String) -> Value {
    Value::OwnedStr(Rc::new(s))
}

fn str_of(v: &Value) -> Option<&str> {
    match v {
        Value::Str(s) | Value::OwnedStr(s) => Some(s.as_str()),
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

/// A step of `hash`, as `krait_mix` of the C backend does it.
fn mix(h: u64, word: u64) -> u64 {
    let p = u128::from(h ^ word) * 0x9E37_79B9_7F4A_7C15;
    p as u64 ^ (p >> 64) as u64
}

/// `krait_hash_text` of the C backend: eight bytes at a time, then the rest and the length.
pub fn hash_text(h: u64, s: &str) -> u64 {
    let (mut h, mut rest) = (h, s.as_bytes());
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
        Value::Enum(e) => e.payload.iter().fold(hash_text(h, &e.variant), hash_value),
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
            let (_, buf) = sd.fields.iter().find(|(k, _)| k == "buf")?;
            let Value::Buffer(b) = buf else { return None };
            let held = b.borrow().len();
            // The rest of the buffer holds fillers.
            let len = match sd.fields.iter().find(|(k, _)| k == "len") {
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
            if k == "len" {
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
}

impl std::hash::BuildHasher for FnvBuild {
    type Hasher = Fnv;

    fn build_hasher(&self) -> Fnv {
        Fnv(0xcbf29ce484222325)
    }
}

type FnvMap<K, V> = HashMap<K, V, FnvBuild>;

/// The value at `e`, or any element of the same array: enough to know its type.
fn reach<'v>(e: &Expr, env: &'v Env) -> Option<&'v Value> {
    match &e.kind {
        ExprKind::Var(n) => env.get(n),
        ExprKind::Index(b, _) => match reach(b, env)? {
            Value::Array(items) => items.first(),
            _ => None,
        },
        ExprKind::Field(b, field) => match reach(b, env)? {
            Value::Struct(sd) => sd.fields.iter().find(|(k, _)| k == field).map(|(_, v)| v),
            Value::Tuple(items) => items.get(field.parse::<usize>().ok()?),
            _ => None,
        },
        _ => None,
    }
}

/// Appends to the string at `place`, a variable or field of one, whose variable
/// holds `root`; false when there is no string.
fn append(root: &mut Value, place: &Expr, more: &str) -> bool {
    fn at(v: &mut Value, place: &Expr, then: &mut dyn FnMut(&mut Value) -> bool) -> bool {
        match &place.kind {
            ExprKind::Field(base, field) => at(v, base, &mut |v| match v {
                Value::Struct(sd) => sd.fields.iter_mut().find(|(k, _)| k == field).is_some_and(|(_, v)| through(v, then)),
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
            Rc::make_mut(s).push_str(more);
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

pub struct Interp<'a> {
    fns: FnvMap<String, &'a FnDecl>,
    variants: FnvMap<String, String>,
    structs: HashMap<String, Vec<(String, Type)>>,
    opts: RunOptions,
    depth: usize,
    fn_stack: Vec<&'a str>,
    stats: RunStats,
    next_closure: usize,
    /// Set while an `ErrorKind::Jump` is on its way.
    jump: Option<Flow>,
    /// Indexes evaluated ahead of the place they belong to, by the address of
    /// the expression. See `freeze`.
    frozen: Vec<(usize, Value)>,
    next_thread: i64,
    /// How many `attempt`s are around what runs now, and the errors of the tasks in them.
    attempts: usize,
    failed_tasks: Vec<RuntimeError>,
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
                crate::ast::ConstValue::Str(s) => Value::Str(Rc::new(s.clone())),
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
            structs: checked.structs.clone(),
            opts,
            depth: 0,
            fn_stack: Vec::new(),
            stats: RunStats { contract_checks: 0, function_calls: 0 },
            next_closure: 0,
            jump: None,
            frozen: Vec::new(),
            next_thread: 0,
            attempts: 0,
            failed_tasks: Vec::new(),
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

    /// Runs a zero-argument function by name (used by `krait test`).
    pub fn run_named(&mut self, name: &str) -> Result<Value, RuntimeError> {
        // An earlier call may have ended in the middle.
        self.depth = 0;
        self.fn_stack.clear();
        let decl = match self.fns.get(name) {
            Some(d) => *d,
            None => {
                return Err(RuntimeError {
                    span: Span::default(),
                    fn_name: name.to_string(),
                    kind: ErrorKind::Unsupported,
                    msg: format!("unknown function `{}`", name),
                })
            }
        };
        let span = decl.span;
        self.call_decl(decl, Vec::new(), span)
    }

    pub fn run_main(&mut self) -> Result<Value, RuntimeError> {
        let main = self.fns.get("main").copied().expect("checker guarantees main exists");
        let span = main.span;
        self.call_decl(main, Vec::new(), span)
    }

    pub fn stats(&self) -> &RunStats {
        &self.stats
    }

    pub fn flush(&mut self) {
        let _ = self.out.flush();
    }

    fn err(&self, span: Span, kind: ErrorKind, msg: impl Into<String>) -> RuntimeError {
        RuntimeError {
            span,
            fn_name: self.fn_stack.last().map(|s| s.to_string()).unwrap_or_else(|| "<top>".to_string()),
            kind,
            msg: msg.into(),
        }
    }

    fn unknown(&self, name: &str, span: Span) -> RuntimeError {
        let msg = match crate::ast::Lang::of(name) {
            Some((lang, _)) => format!("the interpreter has no {}; `krait run` without `--interp` has", lang.name()),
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
        let name = decl.name.as_str();
        if self.depth >= self.opts.max_depth {
            return Err(self.err(
                call_span,
                ErrorKind::StackOverflow,
                format!("call depth limit ({}) reached while calling `{}`", self.opts.max_depth, name),
            ));
        }
        if decl.is_extern {
            let symbol = decl.c_symbol.clone().unwrap_or_else(|| decl.name.clone());
            if symbol == "krait_task_check" {
                let failed = match args.first().cloned().map(deref_value) {
                    Some(Value::Ptr(task)) => task.checked_sub(2).map(|i| self.failed_tasks[i].clone()),
                    _ => None,
                };
                return failed.map_or(Ok(Value::Unit), Err);
            }
            return match call_extern(&symbol, &args) {
                Some(Ok(v)) => Ok(v),
                Some(Err(msg)) => Err(self.err(call_span, ErrorKind::NativeOnly, msg)),
                None => Err(self.err(
                    call_span,
                    ErrorKind::NativeOnly,
                    format!("extern function `{}` is not available in the interpreter", symbol),
                )),
            };
        }
        self.stats.function_calls += 1;
        self.depth += 1;
        self.fn_stack.push(decl.name.as_str());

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

        // `requires` on entry.
        if self.opts.check_contracts {
            for c in &decl.requires {
                self.stats.contract_checks += 1;
                let v = self.eval(c, &mut env)?;
                if v.truthy() != Some(true) {
                    self.depth -= 1;
                    let e = self.err(
                        c.span,
                        ErrorKind::Contract,
                        format!(
                            "precondition violated in `{}`: requires {{ {} }}",
                            name,
                            crate::check::expr_source(c)
                        ),
                    );
                    self.fn_stack.pop();
                    return Err(e);
                }
            }
        }

        // The same expression in this call is another evaluation.
        let frozen = std::mem::take(&mut self.frozen);
        let flow = self.exec_block(&decl.body, &mut env)?;
        self.frozen = frozen;
        let mut result = match flow {
            Flow::Return(v) => v,
            _ => Value::Unit,
        };
        if matches!(decl.ret, Type::Str | Type::F64 | Type::F32) {
            result = self.coerce(result, &decl.ret, call_span)?;
        }

        // `ensures` on exit.
        if self.opts.check_contracts {
            for c in &decl.ensures {
                self.stats.contract_checks += 1;
                let mark = env.mark();
                env.insert("result", result.clone());
                let v = self.eval(c, &mut env)?;
                env.rewind(mark);
                if v.truthy() != Some(true) {
                    self.depth -= 1;
                    let e = self.err(
                        c.span,
                        ErrorKind::Contract,
                        format!(
                            "postcondition violated in `{}`: ensures {{ {} }}",
                            name,
                            crate::check::expr_source(c)
                        ),
                    );
                    self.fn_stack.pop();
                    return Err(e);
                }
            }
        }

        self.depth -= 1;
        self.fn_stack.pop();
        env.slots.clear();
        env.pending.clear();
        self.env_pool.push(env);
        Ok(result)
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

    fn exec_block<'x>(&mut self, b: &'x Block, env: &mut Env<'x>) -> Result<Flow, RuntimeError> {
        let mark = env.mark();
        env.depth += 1;
        let depth = env.depth;
        let frozen = self.frozen.len();
        let mut result = Flow::Normal;
        for s in &b.stmts {
            match self.exec_stmt(s, env) {
                Ok(Flow::Normal) => {}
                Ok(flow) => {
                    result = flow;
                    break;
                }
                Err(e) if e.kind == ErrorKind::Jump => {
                    result = self.jump.take().unwrap_or(Flow::Normal);
                    break;
                }
                Err(e) => return Err(e),
            }
        }
        // `&mut` locals write back when their scope ends, which is also when
        // the borrow checker stops considering the borrow active. Entries
        // already flushed early are gone.
        let mut i = env.pending.len();
        while i > 0 {
            i -= 1;
            if env.pending[i].0 >= depth {
                let (_, place, cell) = env.pending.remove(i);
                let v = cell.borrow().clone();
                self.assign(place, v, env)?;
            }
        }
        self.frozen.truncate(frozen);
        env.depth -= 1;
        env.rewind(mark);
        Ok(result)
    }

    fn exec_stmt<'x>(&mut self, s: &'x Stmt, env: &mut Env<'x>) -> Result<Flow, RuntimeError> {
        match &s.kind {
            StmtKind::Let { name, ty, init, .. } => {
                if let ExprKind::Borrow(place, m) = &init.kind {
                    // The indexes keep their values until the write-back.
                    self.freeze(place, *m, env)?;
                    let v = self.eval(place, env)?;
                    let cell = Rc::new(RefCell::new(v));
                    if *m {
                        env.pending.push((env.depth, place.as_ref(), cell.clone()));
                    }
                    env.insert(name.clone(), Value::Ref(cell));
                    return Ok(Flow::Normal);
                }
                let mut v = self.eval(init, env)?;
                if let Some(t) = ty {
                    v = self.coerce(v, t, init.span)?;
                }
                env.insert(name.as_str(), v);
                Ok(Flow::Normal)
            }
            StmtKind::Assign { target, value } => {
                // `s = str_push(s, t)` grows `s` where it is.
                if let ExprKind::Call(name, args) = &value.kind {
                    if name == "str_push" && args.len() == 2 && same_place(target, &args[0]) && !self.fns.contains_key(name) && env.get(name).is_none() {
                        let more = self.eval(&args[1], env)?;
                        let root = root_name(target).unwrap_or_default();
                        self.flush_pending_for(root, env)?;
                        if let (Some(v), Some(more)) = (env.get_mut(root), str_of(&more)) {
                            if append(v, target, more) {
                                return Ok(Flow::Normal);
                            }
                        }
                        return Err(self.err(value.span, ErrorKind::Type, "str_push expects strings".to_string()));
                    }
                }
                let v = self.eval(value, env)?;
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
                            return Ok(Flow::Normal);
                        }
                        Some(slot) => {
                            *slot = v;
                            return Ok(Flow::Normal);
                        }
                        None => {}
                    }
                }
                self.assign(target, v, env)?;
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
                let value = self.eval(scrutinee, env)?;
                for arm in arms {
                    if let Some(bindings) = self.match_pattern(&arm.pattern, &value, env)? {
                        let mark = env.mark();
                        for (b, v) in bindings {
                            env.insert(b, v);
                        }
                        let flow = self.exec_block(&arm.body, env);
                        env.rewind(mark);
                        return flow;
                    }
                }
                Err(self.err(
                    scrutinee.span,
                    ErrorKind::Type,
                    format!("no match arm matched {}", value.render()),
                ))
            }
        }
    }

    /// The value of an index: the one `freeze` kept, if it did.
    #[inline]
    fn index_value<'x>(&mut self, idx: &'x Expr, env: &mut Env<'x>) -> Result<Value, RuntimeError> {
        let key = idx as *const Expr as usize;
        match self.frozen.iter().rev().find(|(k, _)| *k == key) {
            Some((_, v)) => Ok(v.clone()),
            None => self.eval_quick(idx, env),
        }
    }

    /// Evaluates the indexes inside a place now, left to right, and once: the
    /// place is read, and maybe written, later. Without `all`, only indexes
    /// that run code. The caller truncates `frozen` when done.
    fn freeze<'x>(&mut self, place: &'x Expr, all: bool, env: &mut Env<'x>) -> Result<(), RuntimeError> {
        match &place.kind {
            ExprKind::Field(base, _) => self.freeze(base, all, env),
            ExprKind::Index(base, idx) => {
                self.freeze(base, all, env)?;
                let key = &**idx as *const Expr as usize;
                let known = self.frozen.iter().any(|(k, _)| *k == key);
                if !known && !matches!(idx.kind, ExprKind::Int(_)) && (all || crate::range::contains_call(idx)) {
                    let v = self.eval(idx, env)?;
                    self.frozen.push((key, v));
                }
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn lvalue<'b, 'x>(&mut self, e: &'x Expr, env: &'b mut Env<'x>) -> Result<&'b mut Value, RuntimeError> {
        match &e.kind {
            ExprKind::Var(name) => {
                self.flush_pending_for(name, env)?;
                env.get_mut(name)
                    .ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("unknown variable `{}`", name)))
            }
            ExprKind::Index(base, idx) => {
                let idx_val = self.index_value(idx, env)?;
                let i = self.index_int(&idx_val, idx, e)?;
                let base_val = self.lvalue(base, env)?;
                match base_val {
                    Value::Array(items) => {
                        let len = items.len();
                        if i < 0 || (i as usize) >= len {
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
                    Value::Struct(sd) => sd
                        .fields
                        .iter_mut()
                        .find(|(k, _)| k == field)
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
    fn eval_var<'x>(&mut self, name: &'x str, span: Span, env: &mut Env<'x>) -> Result<Value, RuntimeError> {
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
    fn eval_quick<'x>(&mut self, e: &'x Expr, env: &mut Env<'x>) -> Result<Value, RuntimeError> {
        match &e.kind {
            ExprKind::Int(n) => Ok(Value::Int(*n)),
            ExprKind::Big(n) => Ok(Value::Big(*n)),
            ExprKind::Float(x) => Ok(Value::Float(*x)),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Str(s) => Ok(Value::Str(Rc::new(s.clone()))),
            ExprKind::Var(name) => self.eval_var(name, e.span, env),
            _ => self.eval(e, env),
        }
    }

    fn eval<'x>(&mut self, e: &'x Expr, env: &mut Env<'x>) -> Result<Value, RuntimeError> {
        match &e.kind {
            // Monomorphization expands generic calls before execution.
            ExprKind::Try(_) => Err(self.err(e.span, ErrorKind::Type, "internal: `?` was not expanded".to_string())),
            ExprKind::GenericCall(name, _, _) | ExprKind::GenericMethod(_, name, _, _) => {
                Err(self.err(e.span, ErrorKind::NativeOnly, format!("generic call `{}` was not monomorphized", name)))
            }
            ExprKind::Int(n) => Ok(Value::Int(*n)),
            ExprKind::Big(n) => Ok(Value::Big(*n)),
            ExprKind::Float(x) => Ok(Value::Float(*x)),
            ExprKind::Str(s) => Ok(Value::Str(Rc::new(s.clone()))),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Var(name) => self.eval_var(name, e.span, env),
            ExprKind::Value(b) => match self.exec_block(b, env)? {
                Flow::Give(v) => Ok(v),
                flow => {
                    self.jump = Some(flow);
                    Err(self.err(e.span, ErrorKind::Jump, String::new()))
                }
            },
            ExprKind::Unary(op, inner) => {
                let v = self.eval_quick(inner, env)?;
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
                self.binop(*op, a, b, e.span).map_err(|x| match x.kind {
                    ErrorKind::Type => x,
                    kind => self.missed(e, kind, x.msg),
                })
            }
            ExprKind::Call(name, args) => {
                if let Some(v) = env.get(name) {
                    if matches!(v, Value::Closure(_)) {
                        let f = v.clone();
                        return self.invoke_closure(f, args, env, e.span);
                    }
                }
                if name == "spawn" {
                    // The interpreter is single-threaded: the closure runs now,
                    // which is observationally the same as a thread that is
                    // joined before anything else is observed.
                    let mut f = self.eval(&args[0], env)?;
                    if let (Value::Closure(c), ExprKind::Closure(_)) = (&f, &args[0].kind) {
                        // The thread gets storage that no other handle leads to.
                        let mut c = (**c).clone();
                        for (name, v) in &mut c.captured {
                            *v = match &*v {
                                Value::Ref(cell) if !self.thread_reads.contains(&(&args[0] as *const Expr as usize, name.clone())) => {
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
                    self.invoke_closure(f, &[], env, e.span)?;
                    self.next_thread += 1;
                    return Ok(Value::Thread(self.next_thread));
                }
                let frozen = self.frozen.len();
                match (name.as_str(), args.as_slice()) {
                    // The message is only made when it is needed.
                    ("assert", [ok, message]) if !self.fns.contains_key(name.as_str()) => {
                        let mut vals = vec![self.eval(ok, env)?, Value::Unit];
                        if vals[0] != Value::Bool(true) {
                            vals[1] = self.eval(message, env)?;
                            coerce_str_args(name, &mut vals);
                        }
                        self.frozen.truncate(frozen);
                        return self.call_or_builtin(name, vals, e.span);
                    }
                    ("buffer_grow", [b, n, x]) if !self.fns.contains_key(name.as_str()) => {
                        let (b, n) = (self.eval(b, env)?, self.eval(n, env)?);
                        let x = match self.vacant.get(&(e as *const Expr as usize)) {
                            Some(x) => x.clone(),
                            None => self.eval(x, env)?,
                        };
                        self.frozen.truncate(frozen);
                        return self.call_or_builtin(name, vec![b, n, x], e.span);
                    }
                    _ => {}
                }
                let refs = if self.ref_params.is_empty() { None } else { self.ref_params.get(name.as_str()).cloned() };
                let (mut vals, writeback) = self.eval_args(args, env, refs.as_ref().map(|r| r.as_slice()))?;
                // User functions are dispatched directly: no builtin-name
                // matching and no str-argument coercion (call_decl coerces
                // parameters itself).
                let result = match self.fns.get(name).copied() {
                    Some(decl) => self.call_decl(decl, vals, e.span)?,
                    None => {
                        coerce_str_args(name, &mut vals);
                        self.call_or_builtin(name, vals, e.span).map_err(|err| match err.kind {
                            // Of the builtin itself, not of what it runs.
                            ErrorKind::Bounds if err.span == e.span => self.missed(e, ErrorKind::Bounds, err.msg),
                            _ => err,
                        })?
                    }
                };
                if !writeback.is_empty() {
                    self.write_back(writeback, env)?;
                }
                self.frozen.truncate(frozen);
                Ok(result)
            }
            ExprKind::MethodCall(base, method, args) => {
                // Dispatch on the receiver's runtime type: methods live as
                // plain functions named `Type::method`.
                let frozen = self.frozen.len();
                self.freeze(base, true, env)?;
                let base_val = self.eval(base, env)?;
                let type_name = match &base_val {
                    Value::Struct(sd) => sd.name.clone(),
                    Value::Enum(ed) => ed.name.clone(),
                    Value::OwnedStr(_) | Value::Str(_) => "String".to_string(),
                    Value::Buffer(_) => "Buffer".to_string(),
                    other => {
                        return Err(self.err(
                            e.span,
                            ErrorKind::Type,
                            format!("type `{}` has no methods", other.type_name()),
                        ))
                    }
                };
                let fn_name = format!("{}::{}", type_name, method);
                let self_ty = match self.fns.get(fn_name.as_str()) {
                    Some(d) => d.params.first().map(|(_, t)| t.clone()),
                    None => {
                        return Err(self.err(e.span, ErrorKind::Type, format!("type `{}` has no method `{}`", type_name, method)));
                    }
                };
                let flags = self.ref_params.get(&fn_name).cloned();
                let (rest, writeback) = self.eval_args(args, env, flags.as_ref().and_then(|f| f.get(1..)))?;
                let mut vals = Vec::with_capacity(rest.len() + 1);
                match self_ty {
                    Some(Type::Ref(_, want_mut)) => {
                        let cell = Rc::new(RefCell::new(base_val));
                        vals.push(Value::Ref(cell.clone()));
                        vals.extend(rest);
                        let r = self.call(&fn_name, vals, e.span)?;
                        if want_mut {
                            let v = cell.borrow().clone();
                            self.assign(base, v, env)?;
                        }
                        self.write_back(writeback, env)?;
                        self.frozen.truncate(frozen);
                        Ok(r)
                    }
                    _ => {
                        vals.push(base_val);
                        vals.extend(rest);
                        let r = self.call(&fn_name, vals, e.span)?;
                        self.write_back(writeback, env)?;
                        self.frozen.truncate(frozen);
                        Ok(r)
                    }
                }
            }
            ExprKind::Closure(cl) => {
                let frees = crate::ast::free_vars(&cl.body, &cl.params);
                let mut captured = Vec::new();
                for name in frees {
                    match env.get(&name) {
                        Some(v) => captured.push((name.clone(), v.clone())),
                        // A constant, function or enum variant: nothing to capture.
                        None => {}
                    }
                }
                let id = self.next_closure;
                self.next_closure += 1;
                Ok(Value::Closure(Rc::new(ClosureData {
                    id,
                    home: self.fn_stack.last().map_or(String::new(), |s| s.to_string()),
                    params: cl.params.clone(),
                    body: cl.body.clone(),
                    captured,
                })))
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
                if matches!(base.kind, ExprKind::Index(..) | ExprKind::Field(..)) {
                    let frozen = self.frozen.len();
                    self.freeze(e, false, env)?;
                    if self.frozen.len() > frozen {
                        let v = self.eval(e, env)?;
                        self.frozen.truncate(frozen);
                        return Ok(v);
                    }
                }
                let computed = if self.is_place(base, env) { None } else { Some(self.eval(base, env)?) };
                let i = self.index_value(idx, env)?;
                let i = self.index_int(&i, idx, e)?;
                // Fast path: `arr[i]` where `arr` is a plain local array.
                // Avoids the root_is_ref + lvalue lookups of the general path.
                if let ExprKind::Var(name) = &base.kind {
                    if !env.pending.is_empty() {
                        self.flush_pending_for(name, env)?;
                    }
                    if let Some(Value::Array(items)) = env.get(name) {
                        let len = items.len();
                        if i < 0 || (i as usize) >= len {
                            return Err(self.missed(e, ErrorKind::Bounds, format!("index {} out of bounds for array of length {}", i, len),
                            ));
                        }
                        return Ok(items[i as usize].clone());
                    }
                }
                // Read through a place: clone the element, never the container.
                if self.is_place(base, env) && !self.root_is_ref(base, env) {
                    let container = self.lvalue(base, env)?;
                    if let Some((buf, len)) = vec_storage(container) {
                        let items = buf.borrow();
                        if i < 0 || (i as usize) >= len {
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
                            if i < 0 || (i as usize) >= len {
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
                if let Some((buf, len)) = vec_storage(&b) {
                    let items = buf.borrow();
                    if i < 0 || (i as usize) >= len {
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
                        if i < 0 || (i as usize) >= items.len() {
                            return Err(self.missed(e, ErrorKind::Bounds, format!("index {} out of bounds for array of length {}", i, items.len()),
                            ));
                        }
                        Ok(items[i as usize].clone())
                    }
                    other => Err(self.err(e.span, ErrorKind::Type, format!("cannot index {}", other.type_name()))),
                }
            }
            ExprKind::Field(base, field) => {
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
                            .find(|(k, _)| k == field)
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
                match b {
                    Value::Tuple(items) => field
                        .parse::<usize>()
                        .ok()
                        .and_then(|i| items.into_iter().nth(i))
                        .ok_or_else(|| self.err(e.span, ErrorKind::Bounds, format!("tuple has no field `{}`", field))),
                    Value::Struct(sd) => sd
                        .fields
                        .into_iter()
                        .find(|(k, _)| k == field)
                        .map(|(_, v)| deref_value(v))
                        .ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("no field `{}`", field))),
                    other => Err(self.err(
                        e.span,
                        ErrorKind::Type,
                        format!("cannot access field `{}` on {}", field, other.type_name()),
                    )),
                }
            }
            ExprKind::StructLit(name, _, fields) => {
                let decl = self
                    .structs
                    .get(name)
                    .cloned()
                    .ok_or_else(|| self.err(e.span, ErrorKind::Type, format!("unknown struct `{}`", name)))?;
                let mut vals = Vec::with_capacity(decl.len());
                for (fname, fty) in &decl {
                    let fe = fields.iter().find(|(k, _)| k == fname);
                    let raw = match fe {
                        Some((_, ex)) => {
                            if let (ExprKind::Borrow(place, m), Type::Ref(..)) = (&ex.kind, fty) {
                                let v = self.eval(place, env)?;
                                let cell = Rc::new(RefCell::new(v));
                                if *m {
                                    env.pending.push((env.depth, place.as_ref(), cell.clone()));
                                }
                                Value::Ref(cell)
                            } else {
                                self.eval(ex, env)?
                            }
                        }
                        None => {
                            return Err(self.err(e.span, ErrorKind::Type, format!("missing field `{}`", fname)));
                        }
                    };
                    vals.push((fname.clone(), self.coerce(raw, fty, e.span)?));
                }
                Ok(Value::Struct(Box::new(StructData { name: name.clone(), fields: vals })))
            }
            ExprKind::ArrayRepeat(elem, n) => {
                let v = self.eval(elem, env)?;
                Ok(Value::Array(vec![v; *n]))
            }
            ExprKind::Check(inner, Type::U64) => self.eval_unsigned(e, inner, env),
            ExprKind::Check(inner, ty) => {
                let v = self.eval(inner, env)?;
                self.fit(v, ty, e.span).map_err(|x| self.missed(e, x.kind, x.msg))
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

    /// `Check(inner, u64)`: what `inner` computes is a `u64` from the start.
    // Out of line: the frames of `eval` nest as deeply as the program does.
    #[inline(never)]
    fn eval_unsigned<'x>(&mut self, e: &'x Expr, inner: &'x Expr, env: &mut Env<'x>) -> Result<Value, RuntimeError> {
        let (op, a, b) = match &inner.kind {
            ExprKind::Binary(op, l, r) => (*op, self.eval_quick(l, env)?, self.eval_quick(r, env)?),
            ExprKind::Unary(UnOp::Neg, x) => (BinOp::Sub, Value::Int(0), self.eval_quick(x, env)?),
            _ => {
                let v = self.eval(inner, env)?;
                return self.fit(v, &Type::U64, e.span).map_err(|x| self.missed(e, x.kind, x.msg));
            }
        };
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
            0..=4_294_967_296 => Ok(n as usize),
            _ => Err(self.err(span, ErrorKind::Bounds, format!("buffer of {} elements is too large", n))),
        }
    }

    /// The error of a check in `e`. Native code leaves out checks that are proved;
    /// here they all run, so a proof that is wrong shows.
    fn missed(&self, e: &Expr, kind: ErrorKind, msg: String) -> RuntimeError {
        let proved = self.proved.contains(&(e as *const Expr as usize));
        self.err(e.span, kind, if proved { format!("wrong proof: {}", msg) } else { msg })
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
            _ if matches!(v, Value::Ptr(_) | Value::Closure(_)) => Ok(v),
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
    fn take_file(&mut self, path: &str, next: Option<u64>) -> Option<OpenFile> {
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
    fn read_part(&mut self, path: &str, from: u64, size: u64, end: &[u8]) -> std::io::Result<Vec<u8>> {
        use std::io::{Read, Seek, SeekFrom};
        let f = if from > 0 { self.take_file(path, Some(from)) } else { None };
        let (mut stays, file) = match f {
            Some(f) => (true, f.file),
            None => {
                let file = std::fs::File::open(path)?;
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
                [] => (at..bytes.len() as u64).find(|i| bytes[*i as usize] & 0xC0 != 0x80).map(|i| i as i64),
                _ => Some(find_from(&bytes, end, at as usize)).filter(|i| *i >= 0),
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
            self.keep_file(OpenFile { path: path.to_string(), next, file });
        }
        Ok(bytes)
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
            ("print", vs) => {
                let text: Vec<String> = vs.iter().map(|v| v.render()).collect();
                write!(self.out, "{}", text.join(" ")).map_err(|e| self.err(span, ErrorKind::Unsupported, e.to_string()))?;
                Ok(Value::Unit)
            }
            ("println", []) => {
                writeln!(self.out).map_err(|e| self.err(span, ErrorKind::Unsupported, e.to_string()))?;
                Ok(Value::Unit)
            }
            ("println", vs) => {
                let text: Vec<String> = vs.iter().map(|v| v.render()).collect();
                writeln!(self.out, "{}", text.join(" ")).map_err(|e| self.err(span, ErrorKind::Unsupported, e.to_string()))?;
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
                    Value::Str(s) | Value::OwnedStr(s) => format!("there is no key `{}`", shown(s)),
                    Value::Int(_) | Value::Big(_) => format!("there is no key `{}`", key.render()),
                    _ => "there is no such key".to_string(),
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
                    if i < 0 || i as usize >= items.len() {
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
                    if i < 0 || i as usize >= items.len() {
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
            ("cstr_from", [Value::Str(s)]) => Ok(Value::CStr(String::clone(s))),
            ("cstr_from_string", [Value::OwnedStr(s)]) => Ok(Value::CStr(String::clone(s))),
            ("join", [Value::Thread(_)]) => Ok(Value::Unit),
            // A task runs when it starts, as it would if it never had to wait. What waits
            // for another task finds it done.
            ("task_start", [f @ Value::Closure(_), Value::Bool(_)]) => {
                // In an `attempt`, an error ends only the task.
                let error = if self.attempts > 0 { self.attempt(f, span)? } else { self.invoke_closure(f.clone(), &[], &mut Env::new(), span).map(|_| None)? };
                self.failed_tasks.extend(error.clone());
                Ok(Value::Ptr(if error.is_some() { 1 + self.failed_tasks.len() } else { 1 }))
            }
            ("task_attempt", [f @ Value::Closure(_)]) => {
                self.attempts += 1;
                let error = self.attempt(f, span);
                self.attempts -= 1;
                let error = error?;
                let text = error.map(|e| format!("{} in `{}`: {} ({}:{})", e.kind.text(), e.fn_name, e.msg, e.span.file_name(&self.opts.file), e.span.line));
                Ok(Value::OwnedStr(Rc::new(text.unwrap_or_default())))
            }
            ("task_finally", [work @ Value::Closure(_), cleanup @ Value::Closure(_)]) => {
                // An error that ends the program runs nothing more.
                let error = if self.attempts > 0 { self.attempt(work, span)? } else { self.invoke_closure(work.clone(), &[], &mut Env::new(), span).map(|_| None)? };
                match error {
                    // It counts, and one that `cleanup` has as well is forgotten.
                    Some(e) => self.attempt(cleanup, span).and(Err(e)),
                    None => self.invoke_closure(cleanup.clone(), &[], &mut Env::new(), span).map(|_| Value::Unit),
                }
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
            ("str_new", []) => Ok(text(String::new())),
            ("str_from", [Value::Str(s)]) => Ok(Value::OwnedStr(s.clone())),
            ("str_push", [Value::OwnedStr(a), Value::Str(b)]) => {
                let mut out = String::clone(a);
                out.push_str(b);
                Ok(text(out))
            }
            ("str_concat", [Value::OwnedStr(a), Value::OwnedStr(b)]) => Ok(text(format!("{}{}", a, b))),
            ("str_len", [a]) => match str_of(a) {
                Some(s) => Ok(Value::Int(s.len() as i64)),
                None => Err(self.err(span, ErrorKind::Type, "str_len expects a string".to_string())),
            },
            ("str_byte", [a, Value::Int(i)]) => {
                let Some(s) = str_of(a) else {
                    return Err(self.err(span, ErrorKind::Type, "str_byte expects a string".to_string()));
                };
                match usize::try_from(*i).ok().and_then(|i| s.as_bytes().get(i)) {
                    Some(b) => Ok(Value::Int(*b as i64)),
                    None => Err(self.err(span, ErrorKind::Bounds, format!("byte {} out of range for string of length {}", i, s.len()))),
                }
            }
            ("str_bytes", [a]) => {
                let Some(s) = str_of(a) else {
                    return Err(self.err(span, ErrorKind::Type, "str_bytes expects a string".to_string()));
                };
                Ok(Value::Buffer(Rc::new(RefCell::new(s.bytes().map(|b| Value::Int(b as i64)).collect()))))
            }
            ("str_positions", [a, b, Value::Int(from), Value::Int(to)]) => {
                let (Some(s), Some(bytes)) = (str_of(a), str_of(b)) else {
                    return Err(self.err(span, ErrorKind::Type, "str_positions expects strings".to_string()));
                };
                let (from, to) = ((*from).max(0) as usize, (*to).clamp(0, s.len() as i64) as usize);
                let part = s.as_bytes().get(from..to).unwrap_or_default();
                let found = part.iter().enumerate().filter(|(_, b)| bytes.as_bytes().contains(b));
                Ok(Value::Buffer(Rc::new(RefCell::new(found.map(|(i, _)| Value::Int((from + i) as i64)).collect()))))
            }
            // All text is UTF-8 here.
            ("str_valid_up_to", [a]) => match str_of(a) {
                Some(s) => Ok(Value::Int(s.len() as i64)),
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
                let bytes = part.iter().map(|v| if let Value::Int(b) = v { *b as u8 } else { 0 }).collect();
                Ok(text(String::from_utf8(bytes).unwrap_or_default()))
            }
            ("str_slice", [a, Value::Int(start), Value::Int(end)]) => {
                let (start, end) = (*start, *end);
                let a = match str_of(a) {
                    Some(s) => s,
                    None => return Err(self.err(span, ErrorKind::Type, "str_slice expects a string".to_string())),
                };
                if start < 0 || end > a.len() as i64 || start > end {
                    return Err(self.err(
                        span,
                        ErrorKind::Bounds,
                        format!("slice {}..{} out of range for string of length {}", start, end, a.len()),
                    ));
                }
                match a.get(start as usize..end as usize) {
                    Some(s) => Ok(text(s.to_string())),
                    None => Err(self.err(
                        span,
                        ErrorKind::Bounds,
                        format!("slice {}..{} splits a UTF-8 character", start, end),
                    )),
                }
            }
            ("str_find", [a, b, more @ ..]) => match (str_of(a), str_of(b), more) {
                (Some(x), Some(y), [] | [Value::Int(_)]) => {
                    let from = if let [Value::Int(n)] = more { (*n).max(0) as usize } else { 0 };
                    Ok(Value::Int(find_from(x.as_bytes(), y.as_bytes(), from)))
                }
                _ => Err(self.err(span, ErrorKind::Type, "str_find expects strings".to_string())),
            },
            ("str_contains", [a, b]) => match (str_of(a), str_of(b)) {
                (Some(x), Some(y)) => Ok(Value::Bool(x.contains(y))),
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
                Some(s) => Ok(text(s.trim_matches(|c: char| c.is_ascii_whitespace()).to_string())),
                None => Err(self.err(span, ErrorKind::Type, "str_trim expects a string".to_string())),
            },
            ("str_parse_int", [a]) => match str_of(a) {
                Some(s) => match s.trim_matches(|c: char| c.is_ascii_whitespace()).parse::<i64>() {
                    Ok(n) => Ok(Value::Int(n)),
                    Err(_) => Err(self.err(span, ErrorKind::Type, no_number(s, "an integer"))),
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
            ("format", [Value::Str(tmpl), Value::Array(args)]) => {
                let mut rendered = Vec::new();
                for a in args {
                    match a {
                        Value::OwnedStr(x) | Value::Str(x) => rendered.push(String::clone(x)),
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
            ("env", [Value::Str(n)]) => Ok(text(std::env::var(n.as_str()).unwrap_or_default())),
            ("process_id", []) => Ok(Value::Int(std::process::id() as i64)),
            ("clock_ms", []) => {
                let d = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                Ok(Value::Int(d))
            }
            ("monotonic_ms", []) => Ok(Value::Int(monotonic_ms())),
            ("sleep_ms", [Value::Int(ms)]) => {
                if *ms > 0 {
                    std::thread::sleep(std::time::Duration::from_millis(*ms as u64));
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
                let state = nanos ^ ((std::process::id() as u64) << 32);
                let r = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407) >> 16;
                let span = (hi - lo) as u64;
                Ok(Value::Int(lo + (r % span) as i64))
            }
            ("exec", [Value::Str(cmd)]) => match std::process::Command::new("sh").arg("-c").arg(cmd.as_str()).output() {
                Ok(out) => Ok(text(String::from_utf8_lossy(&out.stdout).to_string())),
                Err(e) => Err(self.err(span, ErrorKind::Unsupported, format!("cannot run `{}`: {}", cmd, e))),
            },
            ("exec_status", [Value::Str(cmd)]) => match std::process::Command::new("sh").arg("-c").arg(cmd.as_str()).status() {
                Ok(st) => Ok(Value::Int(st.code().unwrap_or(-1) as i64)),
                Err(_) => Ok(Value::Int(-1)),
            },
            ("stdin_read_all", []) => {
                let mut buf = String::new();
                match std::io::Read::read_to_string(&mut std::io::stdin(), &mut buf) {
                    Ok(_) => Ok(text(buf)),
                    Err(e) => Err(self.err(span, ErrorKind::Unsupported, format!("cannot read stdin: {}", e))),
                }
            }
            ("assert", [Value::Bool(true), _]) => Ok(Value::Unit),
            ("assert", [Value::Bool(false), Value::Str(msg)]) => Err(self.err(
                span,
                ErrorKind::Contract,
                format!("assertion failed: {}", msg),
            )),
            ("arg_count", []) => Ok(Value::Int(ARGS.with(|a| a.borrow().len() as i64))),
            ("arg", [Value::Int(i)]) => {
                let i = *i;
                ARGS.with(|a| {
                    let a = a.borrow();
                    if i < 0 || i as usize >= a.len() {
                        Err(RuntimeError {
                            span,
                            fn_name: "<builtin>".to_string(),
                            kind: ErrorKind::Bounds,
                            msg: format!("argument {} out of range ({} arguments)", i, a.len()),
                        })
                    } else {
                        Ok(Value::Str(Rc::new(a[i as usize].clone())))
                    }
                })
            }
            ("file_read", [Value::Str(path)]) => match std::fs::read(path.as_str()) {
                Ok(bytes) => Ok(text(String::from_utf8_lossy(&bytes).to_string())),
                Err(e) => Err(self.err(span, ErrorKind::Unsupported, format!("cannot read {}: {}", path, e))),
            },
            ("file_read", [Value::Str(path), Value::Int(from), more @ ..]) => {
                let size = if let [Value::Int(n), ..] = more { (*n).max(1) as u64 } else { u64::MAX };
                let end = if let [_, Value::Str(end)] = more { end.as_bytes() } else { b"\n" };
                match self.read_part(path, (*from).max(0) as u64, size, end) {
                    Ok(bytes) => Ok(text(same_length_text(bytes))),
                    Err(e) => Err(self.err(span, ErrorKind::Unsupported, format!("cannot read {}: {}", path, e))),
                }
            }
            ("file_write", [Value::Str(path), Value::Str(contents) | Value::OwnedStr(contents)]) => {
                Ok(Value::Bool(std::fs::write(path.as_str(), contents.as_bytes()).is_ok()))
            }
            ("file_exists", [Value::Str(path)]) => Ok(Value::Bool(std::path::Path::new(path.as_str()).exists())),
            ("list_dir", [Value::Str(path)]) => {
                let mut names: Vec<String> = match std::fs::read_dir(path.as_str()) {
                    Ok(rd) => rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect(),
                    Err(_) => Vec::new(),
                };
                names.sort();
                Ok(text(names.join("\n")))
            }
            ("remove_file", [Value::Str(path)]) => {
                while self.take_file(path, None).is_some() {}
                Ok(Value::Bool(std::fs::remove_file(path.as_str()).is_ok()))
            }
            ("file_size", [Value::Str(path)]) => Ok(Value::Int(
                std::fs::metadata(path.as_str()).map(|m| m.len() as i64).unwrap_or(-1),
            )),
            ("is_file", [Value::Str(path)]) => Ok(Value::Bool(
                std::fs::metadata(path.as_str()).map(|m| m.is_file()).unwrap_or(false),
            )),
            ("is_dir", [Value::Str(path)]) => Ok(Value::Bool(
                std::fs::metadata(path.as_str()).map(|m| m.is_dir()).unwrap_or(false),
            )),
            ("create_dir", [Value::Str(path)]) => Ok(Value::Bool(std::fs::create_dir(path.as_str()).is_ok())),
            ("file_append", [Value::Str(path), Value::Str(contents) | Value::OwnedStr(contents)]) => {
                use std::io::Write as _;
                let ok = std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(path.as_str())
                    .and_then(|mut f| f.write_all(contents.as_bytes()))
                    .is_ok();
                Ok(Value::Bool(ok))
            }
            ("read_line", []) => {
                let mut line = String::new();
                match std::io::stdin().read_line(&mut line) {
                    Ok(_) => {
                        while line.ends_with('\n') || line.ends_with('\r') {
                            line.pop();
                        }
                        Ok(text(line))
                    }
                    Err(e) => Err(self.err(span, ErrorKind::Unsupported, format!("cannot read stdin: {}", e))),
                }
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
                (Str(x), Str(y)) => Ok(Str(Rc::new(format!("{}{}", x, y)))),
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
    fn eval_args<'x>(
        &mut self,
        args: &'x [Expr],
        env: &mut Env<'x>,
        // Which parameters are references.
        ref_flags: Option<&[bool]>,
    ) -> Result<(Vec<Value>, Vec<(&'x Expr, Rc<RefCell<Value>>)>), RuntimeError> {
        let mut vals = Vec::with_capacity(args.len());
        let mut writeback: Vec<(&'x Expr, Rc<RefCell<Value>>)> = Vec::new();
        for (arg_i, a) in args.iter().enumerate() {
            let wants_ref = ref_flags.and_then(|p| p.get(arg_i)).copied().unwrap_or(false);
            if wants_ref {
                if let ExprKind::Var(n) = &a.kind {
                    if let Some(v @ Value::Ref(_)) = env.get(n) {
                        vals.push(v.clone());
                        continue;
                    }
                }
            }
            match &a.kind {
                ExprKind::Borrow(place, m) => {
                    self.freeze(place, *m, env)?;
                    let v = self.eval(place, env)?;
                    let cell = Rc::new(RefCell::new(v));
                    if *m {
                        writeback.push((place.as_ref(), cell.clone()));
                    }
                    vals.push(Value::Ref(cell));
                }
                _ => vals.push(self.eval(a, env)?),
            }
        }
        Ok((vals, writeback))
    }

    fn write_back<'x>(
        &mut self,
        writeback: Vec<(&'x Expr, Rc<RefCell<Value>>)>,
        env: &mut Env<'x>,
    ) -> Result<(), RuntimeError> {
        for (place, cell) in writeback {
            let v = cell.borrow().clone();
            self.assign(place, v, env)?;
        }
        Ok(())
    }

    /// Tries to match `pattern` against `value`.
    /// Returns the bindings on success.
    fn match_pattern<'x>(
        &mut self,
        pattern: &'x Pattern,
        value: &Value,
        env: &mut Env<'x>,
    ) -> Result<Option<Vec<(&'x str, Value)>>, RuntimeError> {
        match pattern {
            Pattern::Wildcard => Ok(Some(Vec::new())),
            Pattern::Lit(pat) => {
                let pv = self.eval(pat, env)?;
                if val_eq(&pv, value) {
                    Ok(Some(Vec::new()))
                } else {
                    Ok(None)
                }
            }
            Pattern::Variant { variant, bindings, .. } => match value {
                Value::Enum(ed) if ed.variant == *variant => Ok(Some(
                    bindings.iter().map(|b| b.as_str()).zip(ed.payload.iter().cloned()).collect(),
                )),
                _ => Ok(None),
            },
            Pattern::Or(alts) => {
                for alt in alts {
                    if let Some(b) = self.match_pattern(alt, value, env)? {
                        return Ok(Some(b));
                    }
                }
                Ok(None)
            }
        }
    }

    /// Writes back any pending `&mut` borrows that target `name`, so a read
    /// after the reference's last use sees the mutations (as C pointers would).
    fn flush_pending_for<'x>(&mut self, name: &str, env: &mut Env<'x>) -> Result<(), RuntimeError> {
        if env.pending.is_empty() {
            return Ok(());
        }
        let mut i = 0;
        while i < env.pending.len() {
            if root_name(env.pending[i].1) == Some(name) {
                let (_, place, cell) = env.pending.remove(i);
                let v = cell.borrow().clone();
                if matches!(place.kind, ExprKind::Var(_)) {
                    if let Some(slot) = env.get_mut(name) {
                        *slot = v;
                    }
                } else {
                    self.assign(place, v, env)?;
                }
            } else {
                i += 1;
            }
        }
        Ok(())
    }

    /// Runs `f`, and gives the error that stopped it. Native code cannot go on after an
    /// overflow of the stack, and may be able to do what the interpreter does not support.
    fn attempt(&mut self, f: &Value, span: Span) -> Result<Option<RuntimeError>, RuntimeError> {
        let (depth, calls) = (self.depth, self.fn_stack.len());
        let frozen = std::mem::take(&mut self.frozen);
        let result = self.invoke_closure(f.clone(), &[], &mut Env::new(), span);
        self.frozen = frozen;
        self.depth = depth;
        self.fn_stack.truncate(calls);
        match result {
            Ok(_) => Ok(None),
            Err(e) if matches!(e.kind, ErrorKind::StackOverflow | ErrorKind::NativeOnly) => Err(e),
            Err(e) => Ok(Some(e)),
        }
    }

    fn invoke_closure<'x>(
        &mut self,
        f: Value,
        args: &'x [Expr],
        env: &mut Env<'x>,
        span: Span,
    ) -> Result<Value, RuntimeError> {
        match f {
            Value::Closure(data) => {
                let outer = self.frozen.len();
                let refs: Vec<bool> = data.params.iter().map(|(_, t)| matches!(t, Type::Ref(..))).collect();
                let (vals, writeback) = self.eval_args(args, env, Some(&refs))?;
                if self.depth >= self.opts.max_depth {
                    return Err(self.err(span, ErrorKind::StackOverflow, "call depth limit reached".to_string()));
                }
                self.depth += 1;
                self.fn_stack.extend(self.fns.get(&data.home).map(|f| f.name.as_str()));
                let mut cenv: Env = Env::new();
                for (n, v) in &data.captured {
                    cenv.insert(n.clone(), v.clone());
                }
                for (i, (pname, _)) in data.params.iter().enumerate() {
                    cenv.insert(pname.clone(), vals.get(i).cloned().unwrap_or(Value::Unit));
                }
                let frozen = std::mem::take(&mut self.frozen);
                let flow = self.exec_block(&data.body, &mut cenv);
                self.frozen = frozen;
                self.depth -= 1;
                let flow = flow?;
                self.fn_stack.pop();
                let result = match flow {
                    Flow::Return(v) => v,
                    _ => Value::Unit,
                };
                self.write_back(writeback, env)?;
                self.frozen.truncate(outer);
                Ok(result)
            }
            other => Err(self.err(span, ErrorKind::Type, format!("cannot call {}", other.type_name()))),
        }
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
    fn path_steps<'x>(&mut self, e: &'x Expr, env: &mut Env<'x>) -> Result<Vec<Step>, RuntimeError> {
        match &e.kind {
            ExprKind::Var(_) => Ok(Vec::new()),
            ExprKind::Field(base, f) => {
                let mut steps = self.path_steps(base, env)?;
                steps.push(Step::Field(f.clone()));
                Ok(steps)
            }
            ExprKind::Index(base, idx) => {
                let i = self.index_value(idx, env)?;
                let i = self.index_int(&i, idx, e)?;
                let mut steps = self.path_steps(base, env)?;
                steps.push(Step::Index(i, e.span));
                Ok(steps)
            }
            _ => Err(self.err(e.span, ErrorKind::Type, "invalid assignment target".to_string())),
        }
    }

    /// Assignment that writes through a reference when the root is one.
    fn assign<'x>(&mut self, target: &'x Expr, value: Value, env: &mut Env<'x>) -> Result<(), RuntimeError> {
        let frozen = self.frozen.len();
        self.freeze(target, false, env)?;
        self.assign_frozen(target, value, env)?;
        self.frozen.truncate(frozen);
        Ok(())
    }

    fn assign_frozen<'x>(&mut self, target: &'x Expr, value: Value, env: &mut Env<'x>) -> Result<(), RuntimeError> {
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
                        if i < 0 || (i as usize) >= len {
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
                if i < 0 || (i as usize) >= len {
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
                Value::Struct(sd) => match sd.fields.iter_mut().find(|(k, _)| k == f) {
                    Some((_, v)) => self.apply_steps(v, &steps[1..], value, span),
                    None => Err(self.err(span, ErrorKind::Type, format!("no field `{}`", f))),
                },
                other => Err(self.err(
                    span,
                    ErrorKind::Type,
                    format!("cannot access field `{}` on {}", f, other.type_name()),
                )),
            },
            Some(Step::Index(i, at)) if vec_storage(cur).is_some() => {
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
            Some(Step::Index(i, at)) => match cur {
                Value::Array(items) => match usize::try_from(*i).ok().and_then(|i| items.get_mut(i)) {
                    Some(v) => self.apply_steps(v, &steps[1..], value, span),
                    None => Err(self.err(
                        *at,
                        ErrorKind::Bounds,
                        format!("index {} out of bounds for array of length {}", i, items.len()),
                    )),
                },
                other => Err(self.err(span, ErrorKind::Type, format!("cannot index {}", other.type_name()))),
            },
        }
    }
}

#[derive(Clone)]
enum Step {
    Field(String),
    Index(i64, Span),
}

fn root_name(e: &Expr) -> Option<&str> {
    match &e.kind {
        ExprKind::Var(n) => Some(n),
        ExprKind::Index(b, _) | ExprKind::Field(b, _) => root_name(b),
        _ => None,
    }
}
