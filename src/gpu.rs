//! Recursive functions on the GPU, for `build --gpu f,g`.
//!
//! A GPU has no call stack that a program could use and no thread may wait for
//! another, so the functions become one state machine. A function is cut where
//! it calls a recursive function; what it still needs afterwards goes to a
//! frame. Calls that do not need each other's results share a frame, and any of
//! them can go to another lane. runtime/gpu holds the scheduler, docs/GPU.md
//! describes it.
//!
//! Whatever would stop the program with an error only stops the GPU: the call
//! is then made again by the normal version, which reports it.

use super::*;
use super::fork::value_of;
use std::collections::{BTreeMap, BTreeSet};

type Names = BTreeSet<String>;

fn word_buffer(t: &Type) -> bool {
    matches!(t, Type::App(n, args) if n == "Buffer" && args == &[Type::U32])
}


#[derive(Clone, Default)]
struct Ins {
    text: String,
    /// A call of a function of the machine: where the result goes, which one, its arguments.
    call: Option<(String, usize, Vec<String>)>,
    reads: Names,
    writes: Names,
    /// Written completely and always, so what was in it before does not matter.
    kills: Option<String>,
}

#[derive(Clone)]
enum Term {
    Open,
    Goto(usize),
    Branch(String, usize, usize),
    Return(String),
    Calls(Vec<Ins>, usize),
}

struct Node {
    ins: Vec<Ins>,
    term: Term,
}

/// The function being lowered.
#[derive(Default)]
struct Fun {
    /// Sets its variables apart from those of others.
    id: usize,
    /// Its number in the machine.
    m: usize,
    ret: Option<Type>,
    machine: bool,
    vars: Vec<(String, Type)>,
    params: Vec<String>,
    scopes: Vec<Vec<(String, String)>>,
    sinks: Vec<Vec<Ins>>,
    nodes: Vec<Node>,
    at: usize,
    loops: Vec<(usize, usize)>,
    slots: Vec<(String, Type)>,
    /// How many expressions of the block being lowered call the machine.
    busy: usize,
}

#[derive(Clone)]
struct LocalClosure<'a> {
    decl: &'a ClosureExpr,
    captures: Vec<(String, Type, String)>,
    body: &'a Expr,
    owner: usize,
}

pub(super) struct Low<'a> {
    closures: BTreeMap<String, LocalClosure<'a>>,
    fns: Vec<&'a FnDecl>,
    /// Functions that lead to a recursive one, by name, and their number in the machine.
    machine: BTreeMap<String, usize>,
    types: Vec<Type>,
    type_code: String,
    helpers: String,
    protos: String,
    f: Fun,
    done: Vec<Fun>,
    heap: bool,
    ids: usize,
    /// Functions of the machine, including the parts of functions that became one.
    count: usize,
}

/// Names of generated variables in `text`: `v3_7`.
fn vars_in(text: &str) -> Names {
    let b = text.as_bytes();
    let mut out = Names::new();
    let mut i = 0;
    while i < b.len() {
        if b[i].is_ascii_alphabetic() || b[i] == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let word = &text[start..i];
            if word.starts_with('v') && word.contains('_') && word[1..].bytes().all(|c| c.is_ascii_digit() || c == b'_') {
                out.insert(word.to_string());
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Variables whose address `text` takes.
fn lent_in(text: &str) -> Names {
    text.match_indices("&(").flat_map(|(i, _)| {
        let mut depth = 0;
        let end = text[i + 1..].find(|c| {
            depth += (c == '(') as i32 - (c == ')') as i32;
            depth == 0
        });
        vars_in(&text[i..end.map_or(text.len(), |e| i + 1 + e)])
    }).collect()
}

#[derive(Clone, Copy, PartialEq)]
enum Rep {
    U,
    I,
    L,
    UL,
    Other,
}

fn rep(t: &Type) -> Rep {
    match t {
        Type::U8 | Type::U16 | Type::U32 => Rep::U,
        Type::I8 | Type::I16 | Type::I32 => Rep::I,
        Type::I64 | Type::IntLit => Rep::L,
        Type::U64 => Rep::UL,
        _ => Rep::Other,
    }
}

fn literal(e: &Expr) -> Option<i128> {
    match &e.kind {
        ExprKind::Int(n) => Some((*n).into()),
        ExprKind::Big(n) => Some((*n).into()),
        ExprKind::Unary(UnOp::Neg, x) => literal(x).map(|n| -n),
        ExprKind::Cast(x, t) | ExprKind::Check(x, t) => {
            let (lo, hi) = crate::check::int_type_range(t)?;
            literal(x).filter(|n| (lo..=hi).contains(n))
        }
        _ => None,
    }
}

fn float_literal(x: f64) -> String {
    format!("saanru_gpu_float(c, {}u)", (x as f32).to_bits())
}

fn number(n: i128, r: Rep) -> String {
    match r {
        Rep::U => format!("{n}u"),
        Rep::I => format!("((saanru_gpu_i){n})"),
        Rep::UL => format!("{n}ul"),
        _ if n == i64::MIN.into() => "((saanru_gpu_l)((saanru_gpu_ul)1 << 63))".to_string(),
        _ => format!("((saanru_gpu_l){n}l)"),
    }
}

fn cast_to(r: Rep, text: &str) -> String {
    match r {
        Rep::U => format!("((saanru_gpu_u)({text}))"),
        Rep::I => format!("((saanru_gpu_i)({text}))"),
        Rep::UL => format!("((saanru_gpu_ul)({text}))"),
        _ => format!("((saanru_gpu_l)({text}))"),
    }
}

type Res<T> = Result<T, String>;

impl<'a> CGen<'a> {
    fn gno<T>(&self, what: impl std::fmt::Display, span: Span) -> Res<T> {
        Err(format!("`{}` cannot run on the GPU: {} (line {})", self.cur_fn, what, span.line))
    }

    // ---- types ----

    // Only accept the checked layout. A user module may define another Vec.
    fn word_vec(&self, t: &Type) -> bool {
        matches!(t, Type::Named(n) if n == "std::vec::Vec<u32>" &&
            matches!(self.checked.structs.get(n).map(Vec::as_slice),
                Some([(buf, b), (len, Type::I64), (cap, Type::I64)])
                    if buf == "buf" && word_buffer(b) && len == "len" && cap == "cap"))
    }

    fn borrowed_words(&self, t: &Type) -> bool {
        matches!(t, Type::Ref(x, false) if word_buffer(x) || self.word_vec(x))
    }

    /// The parts of a struct or tuple.
    fn gparts(&self, t: &Type) -> Option<Vec<(String, Type)>> {
        match t {
            _ if word_buffer(t) => Some(vec![("offset".into(),Type::U32), ("length".into(),Type::U32)]),
            Type::Tuple(ts) => Some(ts.iter().enumerate().map(|(i, t)| (i.to_string(), t.clone())).collect()),
            Type::Named(n) => self.checked.structs.get(n).cloned(),
            _ => None,
        }
    }

    /// How many 32-bit words a value takes in a frame.
    fn gwords(&self, t: &Type) -> usize {
        match t {
            Type::Unit => 0,
            Type::I64 | Type::U64 | Type::IntLit => 2,
            Type::Array(x, n) => self.gwords(x) * n,
            Type::Named(n) if self.enums.contains_key(n) => {
                1 + self.enums[n].iter().map(|(v, p)| self.gpayload(n, v, p)).max().unwrap_or(0).max(1)
            }
            _ => match self.gparts(t) {
                Some(ps) => ps.iter().map(|(_, t)| self.gwords(t)).sum(),
                None => 1,
            },
        }
    }

    fn gpayload(&self, en: &str, v: &str, p: &[Type]) -> usize {
        p.iter().enumerate().map(|(j, t)| if self.is_boxed(en, v, j) { 1 } else { self.gwords(t) }).sum()
    }

    fn gtype(&self, l: &mut Low<'a>, t: &Type, span: Span) -> Res<String> {
        Ok(match t {
            Type::Bool => "bool".into(),
            Type::F32 => "float".into(),
            Type::Unit | Type::Never => "saanru_gpu_u".into(),
            Type::Ref(x, false) => self.gtype(l, x, span)?,
            Type::Ref(x, true) => format!("SAANRU_GPU_THR {}*", self.gtype(l, x, span)?),
            _ if rep(t) != Rep::Other => ["saanru_gpu_u", "saanru_gpu_i", "saanru_gpu_l", "saanru_gpu_ul"][rep(t) as usize].into(),
            _ if matches!(t, Type::Array(..) | Type::Tuple(_) | Type::Named(_)) || word_buffer(t) => {
                if let Some(i) = l.types.iter().position(|x| x == t) {
                    return Ok(format!("saanru_gpu_t{i}"));
                }
                let mut code = String::from("typedef struct {");
                match t {
                    Type::Array(x, n) => {
                        let _ = write!(code, " {} d[{}];", self.gtype(l, x, span)?, (*n).max(1));
                    }
                    Type::Named(n) if self.enums.contains_key(n) => {
                        for (v, p) in &self.enums[n] {
                            for (j, t) in p.iter().enumerate() {
                                if !self.is_boxed(n, v, j) {
                                    self.gtype(l, t, span)?;
                                }
                            }
                        }
                        let _ = write!(code, " saanru_gpu_u tag; saanru_gpu_u w[{}];", self.gwords(t) - 1);
                    }
                    _ => {
                        let parts = self.gparts(t).unwrap_or_default();
                        for (i, (_, t)) in parts.iter().enumerate() {
                            if matches!(t, Type::Ref(..)) {
                                return self.gno("a struct holds a reference", span);
                            }
                            let _ = write!(code, " {} f{};", self.gtype(l, t, span)?, i);
                        }
                        if parts.is_empty() {
                            code.push_str(" saanru_gpu_u none;");
                        }
                    }
                }
                let i = l.types.len();
                l.types.push(t.clone());
                let _ = writeln!(l.type_code, "{code} }} saanru_gpu_t{i};");
                format!("saanru_gpu_t{i}")
            }
            _ => return self.gno(format!("it uses a value of type `{t}`"), span),
        })
    }

    /// The words of the value of `x`, which must be cheap to repeat.
    fn gpack(&self, t: &Type, x: &str) -> Vec<String> {
        match t {
            Type::F32 => vec![format!("saanru_gpu_bits({x})")],
            Type::Unit | Type::Never => Vec::new(),
            Type::I64 | Type::U64 | Type::IntLit => vec![format!("(saanru_gpu_u)({x})"), format!("(saanru_gpu_u)((saanru_gpu_ul)({x}) >> 32)")],
            Type::Array(e, n) => (0..*n).flat_map(|i| self.gpack(e, &format!("{x}.d[{i}]"))).collect(),
            Type::Named(n) if self.enums.contains_key(n) => {
                std::iter::once(format!("{x}.tag")).chain((0..self.gwords(t) - 1).map(|i| format!("{x}.w[{i}]"))).collect()
            }
            _ => match self.gparts(t) {
                Some(ps) => ps.iter().enumerate().flat_map(|(i, (_, t))| self.gpack(t, &format!("{x}.f{i}"))).collect(),
                None => vec![format!("(saanru_gpu_u)({x})")],
            },
        }
    }

    fn gunpack(&self, l: &mut Low<'a>, t: &Type, w: &[String], span: Span) -> Res<String> {
        let name = self.gtype(l, t, span)?;
        Ok(match t {
            Type::Unit | Type::Never => "0u".into(),
            Type::F32 => format!("saanru_gpu_float(c, {})", w[0]),
            Type::Bool => format!("(({}) != 0u)", w[0]),
            Type::I64 | Type::U64 | Type::IntLit => format!("(({name})((saanru_gpu_ul)({}) | ((saanru_gpu_ul)({}) << 32)))", w[0], w[1]),
            Type::Array(e, n) => {
                let k = self.gwords(e);
                let parts = (0..*n).map(|i| self.gunpack(l, e, &w[i * k..(i + 1) * k], span)).collect::<Res<Vec<_>>>()?;
                format!("SAANRU_GPU_MK({name}, {{{}}})", parts.join(", "))
            }
            Type::Named(n) if self.enums.contains_key(n) => format!("SAANRU_GPU_MK({name}, {}, {{{}}})", w[0], w[1..].join(", ")),
            _ => match self.gparts(t) {
                Some(ps) => {
                    let (mut at, mut parts) = (0, Vec::new());
                    for (_, t) in &ps {
                        let k = self.gwords(t);
                        parts.push(self.gunpack(l, t, &w[at..at + k], span)?);
                        at += k;
                    }
                    format!("SAANRU_GPU_MK({name}, {})", if parts.is_empty() { "0u".into() } else { parts.join(", ") })
                }
                None => format!("(({name})({}))", w[0]),
            },
        })
    }

    // ---- the function being lowered ----

    fn gvar(&self, l: &mut Low<'a>, t: &Type, span: Span) -> Res<String> {
        self.gtype(l, t, span)?;
        // What a shared reference refers to does not change while it exists: a copy will do.
        let t = if let Type::Ref(x, false) = t { x } else { t };
        let name = format!("v{}_{}", l.f.id, l.f.vars.len());
        l.f.vars.push((name.clone(), t.clone()));
        Ok(name)
    }

    fn gname(&mut self, l: &mut Low<'a>, name: &str, t: &Type, span: Span) -> Res<String> {
        let v = self.gvar(l, t, span)?;
        self.declare_local(name, t.clone());
        l.f.scopes.last_mut().unwrap().push((name.to_string(), v.clone()));
        Ok(v)
    }

    fn gopen(&mut self, l: &mut Low<'a>) {
        self.locals.push(Vec::new());
        l.f.scopes.push(Vec::new());
    }

    fn gclose(&mut self, l: &mut Low<'a>) {
        self.locals.pop();
        l.f.scopes.pop();
    }

    fn gput(&self, l: &mut Low<'a>, ins: Ins) {
        l.f.sinks.last_mut().unwrap().push(ins);
    }

    fn gset(&self, l: &mut Low<'a>, var: &str, value: &str) {
        let reads = vars_in(value);
        let writes: Names = lent_in(value).into_iter().chain([var.to_string()]).collect();
        self.gput(l, Ins { text: format!("{var} = {value};"), call: None, reads, writes, kills: Some(var.into()) });
    }

    fn gkeep(&self, l: &mut Low<'a>, t: &Type, value: &str, span: Span) -> Res<String> {
        let v = self.gvar(l, t, span)?;
        self.gset(l, &v, value);
        Ok(v)
    }

    /// Lowers a part to text of its own.
    fn gapart(&mut self, l: &mut Low<'a>, part: impl FnOnce(&mut Self, &mut Low<'a>) -> Res<()>) -> Res<Ins> {
        l.f.sinks.push(Vec::new());
        let result = part(self, l);
        let list = l.f.sinks.pop().unwrap();
        result?;
        let mut all = Ins::default();
        for i in list {
            all.text.push_str(&i.text);
            all.text.push('\n');
            all.reads.extend(i.reads);
            all.writes.extend(i.writes);
        }
        Ok(all)
    }

    /// Whether statements are written as they are, not cut into states.
    fn gwhole(&self, l: &Low<'a>) -> bool {
        !l.f.machine || l.f.sinks.len() > 1
    }

    fn gnode(&self, l: &mut Low<'a>) -> usize {
        l.f.nodes.push(Node { ins: Vec::new(), term: Term::Open });
        l.f.nodes.len() - 1
    }

    /// Ends the current node, and goes on in `next`.
    fn gend(&self, l: &mut Low<'a>, term: Term, next: usize) {
        let ins = std::mem::take(&mut l.f.sinks[0]);
        let node = &mut l.f.nodes[l.f.at];
        node.ins = ins;
        node.term = term;
        l.f.at = next;
    }

    fn gcalls_machine(&self, l: &Low<'a>, e: &Expr) -> bool {
        let mut names = Vec::new();
        collect_calls_expr(e, &mut names);
        names.iter().any(|n| l.machine.contains_key(n) || n.starts_with("::") && l.machine.keys().any(|m| m.ends_with(n.as_str())))
    }

    /// Whether `b` has to be cut into states: it calls the machine, returns, or
    /// leaves a loop around it.
    fn gcuts(&self, l: &Low<'a>, b: &Block, in_loop: bool) -> bool {
        b.stmts.iter().any(|s| self.gcuts_stmt(l, s, in_loop))
    }

    fn gcuts_expr(&self, l: &Low<'a>, e: &Expr) -> bool {
        self.gcalls_machine(l, e) || e.values().iter().any(|b| self.gcuts(l, b, false))
    }

    fn gcuts_stmt(&self, l: &Low<'a>, s: &Stmt, in_loop: bool) -> bool {
        match &s.kind {
            StmtKind::Return(_) => true,
            StmtKind::Break | StmtKind::Continue => !in_loop,
            StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => self.gcuts_expr(l, e),
            StmtKind::Assign { target, value } => self.gcuts_expr(l, target) || self.gcuts_expr(l, value),
            StmtKind::If { cond, then_block, else_block } => {
                self.gcuts_expr(l, cond) || self.gcuts(l, then_block, in_loop) || else_block.as_ref().is_some_and(|b| self.gcuts(l, b, in_loop))
            }
            StmtKind::While { cond, body, .. } => self.gcuts_expr(l, cond) || self.gcuts(l, body, true),
            StmtKind::Block(b) => self.gcuts(l, b, in_loop),
            StmtKind::Match { scrutinee, arms } => self.gcuts_expr(l, scrutinee) || arms.iter().any(|a| self.gcuts(l, &a.body, in_loop)),
        }
    }

    // ---- expressions ----

    /// The value of `e` as a `want`.
    fn gval(&mut self, l: &mut Low<'a>, e: &'a Expr, want: &Type) -> Res<String> {
        let want = match want {
            Type::Ref(x, false) => x,
            t => t,
        };
        if let (Some(n), true) = (literal(e), want.is_integer()) {
            return Ok(number(n, rep(want)));
        }
        let t = self.type_of(e);
        let text = self.gexpr(l, e)?;
        Ok(if rep(&t) == rep(want) || rep(want) == Rep::Other { text } else { cast_to(rep(want), &text) })
    }

    /// Several values, computed in order.
    fn gvals(&mut self, l: &mut Low<'a>, es: &[(&'a Expr, Type)]) -> Res<Vec<String>> {
        let mut out = Vec::new();
        for (i, (e, t)) in es.iter().enumerate() {
            let mut text = self.gval(l, e, t)?;
            if literal(e).is_none() && es[i + 1..].iter().any(|(e, _)| self.acts(e)) {
                text = self.gkeep(l, t, &text, e.span)?;
            }
            out.push(text);
        }
        Ok(out)
    }

    fn gplace(&mut self, l: &mut Low<'a>, e: &'a Expr) -> Res<String> {
        Ok(match &e.kind {
            ExprKind::Var(n) => {
                let var = l.f.scopes.iter().rev().find_map(|s| s.iter().rev().find(|(x, _)| x == n)).map(|(_, v)| v.clone());
                match (var, self.local_ty(n), self.consts.get(n)) {
                    (Some(v), Some(Type::Ref(_, true)), _) => format!("(*{v})"),
                    (Some(v), ..) => v,
                    (None, _, Some((Type::F32, ConstValue::Float(x)))) => float_literal(*x),
                    (None, _, Some((t, ConstValue::Int(n)))) => number(*n, rep(t)),
                    (None, _, Some((_, ConstValue::Bool(b)))) => b.to_string(),
                    _ => return self.gno(format!("it uses `{n}`"), e.span),
                }
            }
            ExprKind::Field(base, field) => {
                let parts = self.gparts(&self.type_of(base)).unwrap_or_default();
                let Some(i) = parts.iter().position(|(n, _)| n == field) else { return self.gno("a field of this type", e.span) };
                format!("{}.f{}", self.gplace(l, base)?, i)
            }
            ExprKind::Index(base, i) => {
                let Type::Array(_, n) = self.type_of(base) else { return self.gno("it indexes something other than an array", e.span) };
                let b = self.gplace(l, base)?;
                let b = if self.acts(i) && !matches!(base.kind, ExprKind::Var(_)) { return self.gno("an index with effects", e.span) } else { b };
                let known = self.checked.proved_bounds.contains(&(e as *const Expr as usize));
                match literal(i) {
                    Some(k) if (0..n as i128).contains(&k) => format!("{b}.d[{k}]"),
                    _ => {
                        let t = self.type_of(i);
                        let at = self.gval(l, i, &t)?;
                        if known {
                            format!("{b}.d[(saanru_gpu_u)({at})]")
                        } else {
                            format!("{b}.d[saanru_gpu_index(c, (saanru_gpu_ul)({at}), {n}u)]")
                        }
                    }
                }
            }
            _ => self.gexpr(l, e)?,
        })
    }

    fn gexpr(&mut self, l: &mut Low<'a>, e: &'a Expr) -> Res<String> {
        let here = e as *const Expr as usize;
        let t = self.type_of(e);
        Ok(match &e.kind {
            ExprKind::Int(n) => number((*n).into(), Rep::L),
            ExprKind::Big(n) => number((*n).into(), Rep::UL),
            ExprKind::Bool(b) => b.to_string(),
            ExprKind::Var(n) if self.variants.contains_key(n) => self.gvariant(l, n, &[], e.span)?,
            ExprKind::Index(base, index) if self.word_vec(&self.type_of(base)) => {
                let ty = self.type_of(base);
                let value = self.gexpr(l, base)?;
                let v = self.gkeep(l, &ty, &value, base.span)?;
                let at = self.gval(l, index, &self.type_of(index))?;
                format!("saanru_gpu_read(c, {v}.f0.f0, {v}.f0.f1, {v}.f1, (saanru_gpu_ul)({at}))")
            }
            ExprKind::Var(_) | ExprKind::Field(..) | ExprKind::Index(..) => self.gplace(l, e)?,
            ExprKind::Borrow(x, false) => self.gexpr(l, x)?,
            ExprKind::TupleLit(items) if items.is_empty() => "0u".into(),
            ExprKind::TupleLit(items) => {
                let Type::Tuple(ts) = &t else { return self.gno("this tuple", e.span) };
                let name = self.gtype(l, &t, e.span)?;
                let parts = self.gvals(l, &items.iter().zip(ts.iter().cloned()).collect::<Vec<_>>())?;
                format!("SAANRU_GPU_MK({name}, {})", parts.join(", "))
            }
            ExprKind::StructLit(_, _, fields) => {
                let name = self.gtype(l, &t, e.span)?;
                let decl = self.gparts(&t).unwrap_or_default();
                let kind = |f: &str| decl.iter().find(|(n, _)| n == f).map(|(_, t)| t.clone()).unwrap_or(Type::Never);
                let values = self.gvals(l, &fields.iter().map(|(n, e)| (e, kind(n))).collect::<Vec<_>>())?;
                let parts: Vec<String> =
                    decl.iter().filter_map(|(n, _)| fields.iter().position(|(f, _)| f == n).map(|i| values[i].clone())).collect();
                format!("SAANRU_GPU_MK({name}, {})", if parts.is_empty() { "0u".into() } else { parts.join(", ") })
            }
            ExprKind::ArrayLit(items) => {
                let Type::Array(x, _) = &t else { return self.gno("this array", e.span) };
                let name = self.gtype(l, &t, e.span)?;
                let parts = self.gvals(l, &items.iter().map(|e| (e, (**x).clone())).collect::<Vec<_>>())?;
                format!("SAANRU_GPU_MK({name}, {{{}}})", parts.join(", "))
            }
            ExprKind::ArrayRepeat(x, n) => {
                let Type::Array(el, _) = &t else { return self.gno("this array", e.span) };
                let one = self.gval(l, x, el)?;
                let one = self.gkeep(l, el, &one, e.span)?;
                let all = self.gvar(l, &t, e.span)?;
                let text = format!("for (saanru_gpu_u i = 0; i < {n}u; ++i) {all}.d[i] = {one};");
                self.gput(l, Ins { text, call: None, reads: [one].into(), writes: [all.clone()].into(), kills: Some(all.clone()) });
                all
            }
            ExprKind::Unary(UnOp::Not, x) => format!("(!{})", self.gval(l, x, &Type::Bool)?),
            ExprKind::Unary(UnOp::Neg, x) => {
                if t == Type::F32 {
                    return Ok(format!("(-{})", self.gexpr(l, x)?));
                }
                if t.is_float() {
                    return self.gno("it computes with floating-point numbers", e.span);
                }
                format!("saanru_gpu_sub_l(c, 0, {})", self.gval(l, x, &Type::I64)?)
            }
            ExprKind::Binary(BinOp::And | BinOp::Or, a, b) => {
                let and = matches!(e.kind, ExprKind::Binary(BinOp::And, ..));
                let left = self.gval(l, a, &Type::Bool)?;
                if !self.gwhole(l) && self.gcuts_expr(l, b) {
                    let v = self.gkeep(l, &Type::Bool, &left, e.span)?;
                    let (more, end) = (self.gnode(l), self.gnode(l));
                    let term = if and { Term::Branch(v.clone(), more, end) } else { Term::Branch(v.clone(), end, more) };
                    self.gend(l, term, more);
                    let right = self.gval(l, b, &Type::Bool)?;
                    self.gset(l, &v, &right);
                    self.gend(l, Term::Goto(end), end);
                    return Ok(v);
                }
                let mut right = String::new();
                let part = self.gapart(l, |s, l| {
                    right = s.gval(l, b, &Type::Bool)?;
                    Ok(())
                })?;
                if part.text.is_empty() {
                    return Ok(format!("({left} {} {right})", if and { "&&" } else { "||" }));
                }
                let v = self.gkeep(l, &Type::Bool, &left, e.span)?;
                let mut part = part;
                part.reads.extend(vars_in(&right));
                part.reads.insert(v.clone());
                part.writes.insert(v.clone());
                part.text = format!("if ({}{v}) {{ {}{v} = {right}; }}", if and { "" } else { "!" }, part.text);
                self.gput(l, part);
                v
            }
            ExprKind::Binary(op @ (BinOp::Eq | BinOp::Ne | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge), a, b) => {
                let (ta, tb) = (self.type_of(a), self.type_of(b));
                if ta.is_float() || tb.is_float() {
                    let v = self.gfloat_args(l, a, b)?;
                    return Ok(format!("({} {} {})", v[0], crate::check::op_text(*op), v[1]));
                }
                // Packed equality would distinguish signed zeros and equate identical NaNs.
                if self.holds(&ta, true, &mut HashSet::new(), &|t| *t == Type::F32) {
                    return self.gno("it compares aggregates containing f32", e.span);
                }
                let text = crate::check::op_text(*op);
                if rep(&ta) != Rep::Other {
                    let Ok(want) = self.gcommon(a, b, e.span) else {
                        // A `u64` and a signed number.
                        let of = |t: &Type| if *t == Type::U64 { Type::U64 } else { Type::I64 };
                        let v = self.gvals(l, &[(&**a, of(&ta)), (&**b, of(&tb))])?;
                        return Ok(if ta == Type::U64 { format!("(saanru_gpu_order({}, {}) {text} 0)", v[0], v[1]) } else { format!("(0 {text} saanru_gpu_order({}, {}))", v[1], v[0]) });
                    };
                    let v = self.gvals(l, &[(&**a, want.clone()), (&**b, want)])?;
                    return Ok(format!("({} {text} {})", v[0], v[1]));
                }
                if ta == Type::Bool {
                    let v = self.gvals(l, &[(&**a, Type::Bool), (&**b, Type::Bool)])?;
                    return Ok(format!("({} {text} {})", v[0], v[1]));
                }
                if self.holds(&ta, true, &mut HashSet::new(), &|t| matches!(t, Type::Named(n) if self.boxed.iter().any(|(e, ..)| e == n))) {
                    return self.gno("it compares recursive values", e.span);
                }
                let v = self.gvals(l, &[(&**a, ta.clone()), (&**b, ta.clone())])?;
                let (x, y) = (self.gkeep(l, &ta, &v[0], e.span)?, self.gkeep(l, &ta, &v[1], e.span)?);
                let same: Vec<String> = self.gpack(&ta, &x).iter().zip(self.gpack(&ta, &y)).map(|(a, b)| format!("{a} == {b}")).collect();
                let same = if same.is_empty() { "true".into() } else { same.join(" && ") };
                format!("({}({same}))", if *op == BinOp::Eq { "" } else { "!" })
            }
            ExprKind::Binary(op, a, b) => self.garith(l, *op, a, b, &t, self.checked.proved_arith.contains(&here), e.span)?,
            ExprKind::Check(x, ty) => {
                let known = self.checked.proved_arith.contains(&here);
                if let ExprKind::Binary(op, a, b) = &x.kind {
                    // Proved safe as a whole, or as an operation on 64 bits before it has to fit.
                    let known = known && (ty != &Type::U64 || !matches!(op, BinOp::Div | BinOp::Rem));
                    let inner = self.checked.proved_arith.contains(&(&**x as *const Expr as usize));
                    let known = if matches!(op, BinOp::Div | BinOp::Rem | BinOp::Shl | BinOp::Shr) { inner && (known || *ty == Type::U64) } else { known };
                    return self.garith(l, *op, a, b, ty, known, e.span);
                }
                if *ty == Type::U64 {
                    return self.gval(l, x, &Type::U64);
                }
                let (lo, hi) = crate::check::int_type_range(ty).unwrap_or((i64::MIN.into(), i64::MAX.into()));
                let value = self.gval(l, x, &Type::I64)?;
                let value = if known { value } else { format!("saanru_gpu_fit(c, {value}, {}, {})", number(lo, Rep::L), number(hi, Rep::L)) };
                if rep(ty) == Rep::L { value } else { cast_to(rep(ty), &value) }
            }
            ExprKind::Cast(x, ty) => {
                let from = self.type_of(x);
                if *ty == Type::F32 {
                    match &x.kind {
                        ExprKind::Float(n) => return Ok(float_literal(*n)),
                        ExprKind::Unary(UnOp::Neg, inner) => {
                            if let ExprKind::Float(n) = inner.kind {
                                return Ok(float_literal(-n));
                            }
                        }
                        _ => {}
                    }
                    if from == Type::F32 {
                        return self.gexpr(l, x);
                    }
                    if matches!(rep(&from), Rep::I | Rep::U) {
                        return Ok(format!("((float)({}))", self.gexpr(l, x)?));
                    }
                    if let Some(n) = literal(x).filter(|n| i32::try_from(*n).is_ok()) {
                        return Ok(float_literal(n as f64));
                    }
                }
                if from.is_float() || ty.is_float() {
                    return self.gno(format!("it casts {from} to {ty}"), e.span);
                }
                let v = if from == Type::IntLit { self.gval(l, x, &Type::I64)? } else { self.gexpr(l, x)? };
                match ty {
                    Type::U8 => format!("((saanru_gpu_u)({v}) & 255u)"),
                    Type::U16 => format!("((saanru_gpu_u)({v}) & 65535u)"),
                    Type::I8 => format!("((saanru_gpu_i)((saanru_gpu_u)({v}) << 24) >> 24)"),
                    Type::I16 => format!("((saanru_gpu_i)((saanru_gpu_u)({v}) << 16) >> 16)"),
                    _ if rep(ty) != Rep::Other => cast_to(rep(ty), &v),
                    _ => v,
                }
            }
            ExprKind::Value(b) if !self.gwhole(l) && self.gcalls_machine(l, e) && !self.gleaves(b) && l.f.busy > 1 => {
                // A task of its own: it can run beside the other calls.
                let free = self.gfree(l, &[Stmt { kind: StmtKind::Expr(e.clone()), span: e.span }]);
                self.gpart(l, &free, &t, e.span, |s, l| {
                    let v = s.gvar(l, &t, e.span)?;
                    l.f.slots.push((v.clone(), t.clone()));
                    let r = s.gblock(l, b);
                    l.f.slots.pop();
                    r.map(|_| v)
                })?
            }
            ExprKind::Value(b) => {
                let v = self.gvar(l, &t, e.span)?;
                l.f.slots.push((v.clone(), t));
                let result = if !self.gwhole(l) && self.gcuts(l, b, false) {
                    self.gblock(l, b)
                } else {
                    self.gapart(l, |s, l| s.gblock(l, b)).map(|i| self.gput(l, i))
                };
                l.f.slots.pop();
                result?;
                v
            }
            ExprKind::MethodCall(base, m, args) => {
                let Type::Named(n) = self.type_of(base) else { return self.gno(format!("it calls `{m}` on this value"), e.span) };
                let all: Vec<&'a Expr> = std::iter::once(&**base).chain(args).collect();
                self.gcall(l, &format!("{n}::{m}"), &all, e.span)?
            }
            ExprKind::Call(name, args) => {
                if matches!(self.local_ty(name), Some(Type::Fn(..))) {
                    return self.gclosure_call(l, name, args, e.span);
                }
                let all: Vec<&'a Expr> = args.iter().collect();
                if self.variants.contains_key(name) {
                    return self.gvariant(l, name, &all, e.span);
                }
                if self.checked.fns.contains_key(name) && self.local_ty(name).is_none() {
                    return self.gcall(l, name, &all, e.span);
                }
                match (name.as_str(), self.type_of(args.first().unwrap_or(e))) {
                    ("buffer_get" | "buffer_len", ty) if word_buffer(&ty) => {
                        let value = self.gexpr(l, &args[0])?;
                        let v = self.gkeep(l, &ty, &value, args[0].span)?;
                        if name == "buffer_len" {
                            format!("((saanru_gpu_l){v}.f1)")
                        } else {
                            let at = self.gval(l, &args[1], &self.type_of(&args[1]))?;
                            format!("saanru_gpu_read(c, {v}.f0, {v}.f1, (saanru_gpu_l){v}.f1, (saanru_gpu_ul)({at}))")
                        }
                    }
                    ("len", Type::Array(_, n)) => number(n as i128, Rep::L),
                    ("assert", _) => {
                        let v = self.gval(l, &args[0], &Type::Bool)?;
                        let text = format!("if (!({v})) saanru_gpu_fail(c, SAANRU_GPU_TRAP);");
                        self.gput(l, Ins { reads: vars_in(&text), text, ..Default::default() });
                        "0u".into()
                    }
                    ("min" | "max", ty) if ty.is_integer() => {
                        let types: Vec<Type> = args.iter().filter(|a| literal(a).is_none_or(|n| n < 0)).map(|a| self.type_of(a)).collect();
                        let signed = |t: &Type| !matches!(t, Type::U8 | Type::U16 | Type::U32 | Type::U64);
                        let want = if types.contains(&Type::U64) && types.iter().any(signed) { Err(()) } else { Ok(args.iter().fold(ty, |t, b| crate::check::join(&t, &self.type_of(b)))) };
                        let Ok(want) = want else { return self.gno("it compares a `u64` with a signed number", e.span) };
                        let want = if want == Type::IntLit { Type::I64 } else { want };
                        let v = self.gvals(l, &args.iter().map(|a| (a, want.clone())).collect::<Vec<_>>())?;
                        let mut best = self.gkeep(l, &want, &v[0], e.span)?;
                        for x in &v[1..] {
                            let y = self.gkeep(l, &want, x, e.span)?;
                            best = self.gkeep(l, &want, &format!("({best} {} {y} ? {best} : {y})", if name == "min" { "<" } else { ">" }), e.span)?;
                        }
                        best
                    }
                    ("abs", ty) if ty.is_integer() => {
                        if matches!(rep(&ty), Rep::U | Rep::UL) {
                            return self.gexpr(l, &args[0]);
                        }
                        let v = self.gval(l, &args[0], &Type::I64)?;
                        let v = self.gkeep(l, &Type::I64, &v, e.span)?;
                        let v = format!("({v} < 0 ? saanru_gpu_sub_l(c, 0, {v}) : {v})");
                        if rep(&t) == Rep::L { v } else { cast_to(rep(&t), &v) }
                    }
                    _ => return self.gno(calls(name), e.span),
                }
            }
            ExprKind::Float(_) => return self.gno("it computes with floating-point numbers", e.span),
            ExprKind::Str(_) => return self.gno("it uses text", e.span),
            _ => return self.gno("it uses a closure or a mutable reference", e.span),
        })
    }

    /// The type to compare two integers in.
    fn gcommon(&self, a: &Expr, b: &Expr, span: Span) -> Res<Type> {
        let fits = |t: &Type| {
            let (lo, hi) = crate::check::int_type_range(t).unwrap();
            [a, b].iter().all(|e| match literal(e) {
                Some(n) => (lo..=hi).contains(&n),
                None => crate::check::int_type_range(&self.type_of(e)).is_some_and(|(l, h)| l >= lo && h <= hi),
            })
        };
        match [Type::U32, Type::I32, Type::I64, Type::U64].into_iter().find(fits) {
            Some(t) => Ok(t),
            None => self.gno("it mixes `u64` with signed numbers", span),
        }
    }

    // The normal backend widens operands to double. Only convert integer
    // literals here when that conversion is exact even in single precision.
    fn gfloat_args(&mut self, l: &mut Low<'a>, a: &'a Expr, b: &'a Expr) -> Res<Vec<String>> {
        for x in [a, b] {
            if self.type_of(x) != Type::F32 && !literal(x).is_some_and(|n| (-16777216..=16777216).contains(&n)) {
                return self.gno("it mixes f32 with a wider operand; cast explicitly to f32", x.span);
            }
        }
        self.gvals(l, &[(a, Type::F32), (b, Type::F32)])
    }

    #[allow(clippy::too_many_arguments)]
    fn garith(&mut self, l: &mut Low<'a>, op: BinOp, a: &'a Expr, b: &'a Expr, ty: &Type, known: bool, span: Span) -> Res<String> {
        if *ty == Type::F64 {
            return self.gno("it computes with f64", span);
        }
        let text = crate::check::op_text(op);
        let name = match op {
            BinOp::Add => "add",
            BinOp::Sub => "sub",
            BinOp::Mul => "mul",
            BinOp::Div => "div",
            BinOp::Rem => "rem",
            _ => "",
        };
        if *ty == Type::F32 {
            let v = self.gfloat_args(l, a, b)?;
            return Ok(format!("saanru_gpu_{name}_f(c, {}, {})", v[0], v[1]));
        }
        if matches!(op, BinOp::Shl | BinOp::Shr) {
            // Shifts are done in 64 bits: the left operand may lose bits only there.
            let wide = if *ty == Type::U64 || rep(&self.type_of(a)) == Rep::UL { Type::U64 } else { Type::I64 };
            let tb = self.type_of(b);
            let v = self.gvals(l, &[(a, wide.clone()), (b, tb)])?;
            let n = if known { format!("(saanru_gpu_u)({})", v[1]) } else { format!("saanru_gpu_shift(c, (saanru_gpu_ul)({}))", v[1]) };
            let r = if op == BinOp::Shl {
                cast_to(rep(&wide), &format!("(saanru_gpu_ul)({}) << {n}", v[0]))
            } else {
                format!("({} >> {n})", v[0])
            };
            return Ok(self.gfit(r, &wide, ty, known));
        }
        let want = self.gcommon(a, b, span);
        // In 32 bits if both operands and the result are of one kind.
        if rep(ty) == Rep::U && want == Ok(Type::U32) {
            let v = self.gvals(l, &[(a, Type::U32), (b, Type::U32)])?;
            if known || op.is_bitwise() {
                return Ok(format!("({} {text} {})", v[0], v[1]));
            }
            let top = crate::check::int_type_range(ty).unwrap().1;
            return Ok(format!("saanru_gpu_{name}_u(c, {}, {}, {top}u)", v[0], v[1]));
        }
        if rep(ty) == Rep::I && matches!(want, Ok(Type::U32 | Type::I32)) && (known || op.is_bitwise()) && self.gcommon_is_i32(a, b) {
            let v = self.gvals(l, &[(a, Type::I32), (b, Type::I32)])?;
            return Ok(format!("({} {text} {})", v[0], v[1]));
        }
        let wide = match (ty, want) {
            (_, Err(e)) => return Err(e),
            (Type::U64, Ok(Type::U32 | Type::U64)) => Type::U64,
            (Type::U64, _) => return self.gno("it mixes `u64` with signed numbers", span),
            (_, Ok(Type::U64)) => Type::U64,
            _ => Type::I64,
        };
        let v = self.gvals(l, &[(a, wide.clone()), (b, wide.clone())])?;
        let r = if known || op.is_bitwise() {
            format!("({} {text} {})", v[0], v[1])
        } else {
            format!("saanru_gpu_{name}_{}(c, {}, {})", if wide == Type::U64 { "ul" } else { "l" }, v[0], v[1])
        };
        Ok(self.gfit(r, &wide, ty, known))
    }

    fn gcommon_is_i32(&self, a: &Expr, b: &Expr) -> bool {
        let (lo, hi) = (i32::MIN as i128, i32::MAX as i128);
        [a, b].iter().all(|e| match literal(e) {
            Some(n) => (lo..=hi).contains(&n),
            None => crate::check::int_type_range(&self.type_of(e)).is_some_and(|(l, h)| l >= lo && h <= hi),
        })
    }

    /// `text`, a `from` of 64 bits, as a `to`; traps when it does not fit.
    fn gfit(&self, text: String, from: &Type, to: &Type, known: bool) -> String {
        if rep(from) == rep(to) {
            return text;
        }
        if known {
            return cast_to(rep(to), &text);
        }
        let (lo, hi) = crate::check::int_type_range(to).unwrap();
        // A `u64` that is too large for `i64` turns negative.
        let lo = if *from == Type::U64 { 0 } else { lo };
        cast_to(rep(to), &format!("saanru_gpu_fit(c, (saanru_gpu_l)({text}), {}, {})", number(lo, Rep::L), number(hi, Rep::L)))
    }

    fn gvariant(&mut self, l: &mut Low<'a>, name: &str, args: &[&'a Expr], span: Span) -> Res<String> {
        let (en, v, payload) = self.variants[name].clone();
        let t = Type::Named(en.clone());
        let ty = self.gtype(l, &t, span)?;
        let tag = self.enums[&en].iter().position(|(x, _)| *x == v).unwrap();
        let values = self.gvals(l, &args.iter().copied().zip(payload.iter().cloned()).collect::<Vec<_>>())?;
        let mut words = Vec::new();
        for (j, (value, t)) in values.iter().zip(&payload).enumerate() {
            let x = self.gkeep(l, t, value, span)?;
            let w = self.gpack(t, &x);
            if !self.is_boxed(&en, &v, j) {
                words.extend(w);
                continue;
            }
            l.heap = true;
            let at = self.gkeep(l, &Type::U32, &format!("saanru_gpu_new(c, {}u)", w.len()), span)?;
            let text: String = w.iter().enumerate().map(|(i, w)| format!("c->heap[{at} + {i}u] = {w}; ")).collect();
            self.gput(l, Ins { reads: vars_in(&text), text, ..Default::default() });
            // Nothing reads the box before it is filled: both are in one lane,
            // and the value itself comes after it.
            words.push(at);
        }
        if words.is_empty() {
            words.push("0u".into());
        }
        Ok(format!("SAANRU_GPU_MK({ty}, {tag}u, {{{}}})", words.join(", ")))
    }

    fn gcall(&mut self, l: &mut Low<'a>, name: &str, args: &[&'a Expr], span: Span) -> Res<String> {
        let sig = self.checked.fns.get(name).cloned();
        let Some(sig) = sig else { return self.gno(calls(name), span) };
        let mut parts = Vec::new();
        let mut lends = false;
        for (i, (a, t)) in args.iter().zip(&sig.params).enumerate() {
            if let Type::Ref(_, true) = t {
                lends = true;
                let place = match &a.kind {
                    ExprKind::Borrow(p, _) => p,
                    _ => *a,
                };
                parts.push(format!("&({})", self.gplace(l, place)?));
                continue;
            }
            let mut text = self.gval(l, a, t)?;
            if literal(a).is_none() && args[i + 1..].iter().any(|e| self.acts(e)) {
                text = self.gkeep(l, t, &text, a.span)?;
            }
            parts.push(text);
        }
        let ret = if sig.ret == Type::Never { Type::Unit } else { sig.ret.clone() };
        if let Some(&m) = l.machine.get(name) {
            if lends || self.gwhole(l) {
                return self.gno(format!("`{name}` calls itself and gets a `&mut` or is called from a contract"), span);
            }
            let mut vars = Vec::new();
            for (p, t) in parts.iter().zip(&sig.params) {
                let t = if let Type::Ref(x, _) = t { x } else { t };
                vars.push(self.gkeep(l, t, p, span)?);
            }
            return self.gissue(l, m, vars, &ret, span);
        }
        let Some(k) = l.fns.iter().position(|f| f.name == name) else { return self.gno(calls(name), span) };
        let call = format!("saanru_gpu_f{k}({})", std::iter::once("c".to_string()).chain(parts).collect::<Vec<_>>().join(", "));
        if lends || ret == Type::Unit {
            return self.gkeep(l, &ret, &call, span);
        }
        Ok(call)
    }

    // ---- statements ----

    fn gblock(&mut self, l: &mut Low<'a>, b: &'a Block) -> Res<()> {
        self.gopen(l);
        let busy = b.stmts.iter().map(|s| self.gbusy(l, s)).sum();
        let busy = std::mem::replace(&mut l.f.busy, busy);
        let r = b.stmts.iter().try_for_each(|s| self.gstmt(l, s));
        l.f.busy = busy;
        self.gclose(l);
        r
    }

    /// Calls of the machine that a statement makes itself, an `if` as a value counting as one.
    fn gbusy(&self, l: &Low<'a>, s: &Stmt) -> usize {
        fn count(g: &CGen, l: &Low, e: &Expr) -> usize {
            if !g.gcalls_machine(l, e) {
                return 0;
            }
            let below: usize = e.children().into_iter().map(|x| count(g, l, x)).sum();
            let own = match &e.kind {
                ExprKind::Value(_) => true,
                ExprKind::Call(n, _) => l.machine.contains_key(n),
                ExprKind::MethodCall(..) => true,
                _ => false,
            };
            below + own as usize
        }
        value_of(s).map_or(0, |e| count(self, l, e))
    }

    /// Whether `b` can be left other than at its end.
    fn gleaves(&self, b: &Block) -> bool {
        fn leaves(b: &Block, in_loop: bool) -> bool {
            b.stmts.iter().any(|s| {
                let (es, bs, inner): (Vec<&Expr>, Vec<&Block>, bool) = match &s.kind {
                    StmtKind::Return(_) => return true,
                    StmtKind::Break | StmtKind::Continue => return !in_loop,
                    StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) => (vec![e], vec![], in_loop),
                    StmtKind::Assign { target, value } => (vec![target, value], vec![], in_loop),
                    StmtKind::If { cond, then_block, else_block } => (vec![cond], std::iter::once(then_block).chain(else_block).collect(), in_loop),
                    StmtKind::While { cond, body, .. } => (vec![cond], vec![body], true),
                    StmtKind::Block(b) => (vec![], vec![b], in_loop),
                    StmtKind::Match { scrutinee, arms } => (vec![scrutinee], arms.iter().map(|a| &a.body).collect(), in_loop),
                };
                es.iter().any(|e| e.values().iter().any(|b| leaves(b, false))) || bs.iter().any(|b| leaves(b, inner))
            })
        }
        leaves(b, false)
    }

    /// Variables from outside that statements use, with what they are called here.
    fn gfree(&self, l: &Low<'a>, stmts: &[Stmt]) -> Vec<(String, Type, String)> {
        free_vars(&Block { stmts: stmts.to_vec(), span: Span::new(0, 0) }, &[])
            .into_iter()
            .filter_map(|n| {
                let v = l.f.scopes.iter().rev().find_map(|s| s.iter().rev().find(|(x, _)| *x == n))?.1.clone();
                let t = match self.local_ty(&n)? {
                    Type::Ref(x, _) => *x,
                    t => t,
                };
                Some((n, t, v))
            })
            .collect()
    }

    /// Makes a part of the current function one of its own, which gets copies of
    /// the variables `free`, and calls it here. `body` gives the variable to return.
    fn gpart(
        &mut self,
        l: &mut Low<'a>,
        free: &[(String, Type, String)],
        ret: &Type,
        span: Span,
        body: impl FnOnce(&mut Self, &mut Low<'a>) -> Res<String>,
    ) -> Res<String> {
        let m = l.count;
        l.count += 1;
        l.ids += 1;
        let part = Fun { id: l.ids, m, ret: Some(ret.clone()), machine: true, scopes: vec![Vec::new()], sinks: vec![Vec::new()], ..Default::default() };
        let outer = std::mem::replace(&mut l.f, part);
        let locals = std::mem::replace(&mut self.locals, vec![Vec::new()]);
        let made: Res<()> = (|| {
            for (n, t, _) in free {
                let v = self.gname(l, n, t, span)?;
                l.f.params.push(v);
            }
            l.f.at = self.gnode(l);
            let v = body(self, l)?;
            let next = self.gnode(l);
            self.gend(l, Term::Return(v), next);
            Ok(())
        })();
        self.locals = locals;
        let part = std::mem::replace(&mut l.f, outer);
        l.done.push(part);
        made?;
        let mut args = Vec::new();
        for (_, t, v) in free {
            args.push(self.gkeep(l, t, v, span)?);
        }
        self.gissue(l, m, args, ret, span)
    }

    /// Calls function `m` of the machine.
    fn gissue(&mut self, l: &mut Low<'a>, m: usize, args: Vec<String>, ret: &Type, span: Span) -> Res<String> {
        let dst = self.gvar(l, ret, span)?;
        self.gput(l, Ins { text: String::new(), reads: args.iter().cloned().collect(), writes: [dst.clone()].into(), kills: Some(dst.clone()), call: Some((dst.clone(), m, args)) });
        Ok(dst)
    }

    /// `while c { ..; sum = sum + f(..); .. }` as a function that does one round
    /// and calls itself for the others, beside `f`. False if the loop is not one.
    ///
    /// The rounds are added up from the last to the first. For signed numbers
    /// that could hide an overflow on the way, so the sum of their sizes comes
    /// along: if that fits, so did everything on the way.
    fn gsum(&mut self, l: &mut Low<'a>, cond: &'a Expr, body: &'a Block, span: Span) -> Res<bool> {
        if self.gleaves(body) || self.gcalls_machine(l, cond) {
            return Ok(false);
        }
        let Some((at, sum, op, value)) = body.stmts.iter().enumerate().find_map(|(i, s)| {
            let StmtKind::Assign { target, value } = &s.kind else { return None };
            let ExprKind::Var(sum) = &target.kind else { return None };
            let mut e = value;
            while let ExprKind::Check(x, _) = &e.kind {
                e = x;
            }
            let is_sum = |e: &Expr| matches!(&e.kind, ExprKind::Var(n) if n == sum);
            let (op, a, b) = match &e.kind {
                ExprKind::Binary(op @ (BinOp::Add | BinOp::BitOr | BinOp::BitXor), a, b) => (*op, &**a, &**b),
                _ => return None,
            };
            let x = if is_sum(a) { b } else if is_sum(b) { a } else { return None };
            self.gcalls_machine(l, x).then_some((i, sum, op, x))
        }) else {
            return Ok(false);
        };
        let Some(t) = self.local_ty(sum).filter(|t| rep(t) != Rep::Other) else { return Ok(false) };
        // Nothing else may look at the sum.
        let others: Vec<Stmt> = body.stmts.iter().enumerate().filter(|(i, _)| *i != at).map(|(_, s)| s.clone()).collect();
        let mentions = |s: &[Stmt]| free_vars(&Block { stmts: s.to_vec(), span }, &[]).contains(sum);
        let as_stmt = |e: &Expr| Stmt { kind: StmtKind::Expr(e.clone()), span };
        if mentions(&others) || mentions(&[as_stmt(cond), as_stmt(value)]) || others.iter().any(|s| matches!(&s.kind, StmtKind::Let { name, .. } if name == sum)) {
            return Ok(false);
        }
        let mut all = vec![as_stmt(cond)];
        all.extend(body.stmts.iter().cloned());
        let free: Vec<_> = self.gfree(l, &all).into_iter().filter(|(n, ..)| n != sum).collect();
        if free.iter().any(|(n, ..)| matches!(self.local_ty(n), Some(Type::Ref(_, true)))) {
            return Ok(false);
        }
        // The result: the sum, its size, and the variables the loop changes.
        let mut changed = Vec::new();
        assigned(body, &mut changed);
        let kept: Vec<_> = free.iter().filter(|(n, ..)| changed.contains(n)).cloned().collect();
        let signed = op == BinOp::Add && matches!(rep(&t), Rep::I | Rep::L);
        let wide = if signed { Type::I64 } else { t.clone() };
        let ret = Type::Tuple([wide.clone(), if signed { Type::I64 } else { Type::Unit }].into_iter().chain(kept.iter().map(|(_, t, _)| t.clone())).collect());
        let m = l.count;
        let join = |a: &str, b: &str, known: Type| match (op, rep(&known)) {
            (BinOp::Add, Rep::U) => format!("saanru_gpu_add_u(c, {a}, {b}, {}u)", crate::check::int_type_range(&known).unwrap().1),
            (BinOp::Add, Rep::UL) => format!("saanru_gpu_add_ul(c, {a}, {b})"),
            (BinOp::Add, _) => format!("saanru_gpu_add_l(c, {a}, {b})"),
            (op, _) => format!("({a} {} {b})", crate::check::op_text(op)),
        };
        let ret_name = self.gtype(l, &ret, span)?;
        let done = self.gpart(l, &free, &ret, span, |s, l| {
            let params: Vec<String> = l.f.params.clone();
            let mine: Vec<String> = kept.iter().map(|(n, ..)| params[free.iter().position(|(x, ..)| x == n).unwrap()].clone()).collect();
            let out = s.gvar(l, &ret, span)?;
            let c = s.gval(l, cond, &Type::Bool)?;
            let (round, end, join_node) = (s.gnode(l), s.gnode(l), s.gnode(l));
            s.gend(l, Term::Branch(c, round, end), end);
            let last: Vec<String> = ["0".to_string(), "0".into()].into_iter().chain(mine.iter().cloned()).collect();
            s.gset(l, &out, &format!("SAANRU_GPU_MK({ret_name}, {})", last.join(", ")));
            s.gend(l, Term::Goto(join_node), round);
            s.gopen(l);
            let busy = std::mem::replace(&mut l.f.busy, 2);
            let r: Res<()> = (|| {
                let mut one = String::new();
                for (i, st) in body.stmts.iter().enumerate() {
                    if i == at {
                        one = s.gval(l, value, &wide)?;
                        one = s.gkeep(l, &wide, &one, span)?;
                    } else {
                        s.gstmt(l, st)?;
                    }
                }
                let mut args = Vec::new();
                for ((_, t, _), v) in free.iter().zip(&params) {
                    args.push(s.gkeep(l, t, v, span)?);
                }
                let rest = s.gissue(l, m, args, &ret, span)?;
                let total = s.gkeep(l, &wide, &join(&one, &format!("{rest}.f0"), wide.clone()), span)?;
                let size = if signed { format!("saanru_gpu_add_l(c, {rest}.f1, {one} < 0 ? saanru_gpu_sub_l(c, 0, {one}) : {one})") } else { "0".into() };
                let parts: Vec<String> = [total, size].into_iter().chain((0..kept.len()).map(|i| format!("{rest}.f{}", i + 2))).collect();
                s.gset(l, &out, &format!("SAANRU_GPU_MK({ret_name}, {})", parts.join(", ")));
                Ok(())
            })();
            l.f.busy = busy;
            s.gclose(l);
            r?;
            s.gend(l, Term::Goto(join_node), join_node);
            Ok(out)
        })?;
        let var = l.f.scopes.iter().rev().find_map(|s| s.iter().rev().find(|(x, _)| x == sum)).unwrap().1.clone();
        if signed {
            let (lo, hi) = crate::check::int_type_range(&t).unwrap();
            let most = (-lo).min(hi);
            let text = format!("saanru_gpu_fit(c, saanru_gpu_add_l(c, {done}.f1, {var} < 0 ? saanru_gpu_sub_l(c, 0, (saanru_gpu_l){var}) : (saanru_gpu_l){var}), 0, {});", number(most, Rep::L));
            self.gput(l, Ins { reads: vars_in(&text), text, ..Default::default() });
            self.gset(l, &var, &cast_to(rep(&t), &format!("(saanru_gpu_l){var} + {done}.f0")));
        } else {
            self.gset(l, &var, &join(&var, &format!("{done}.f0"), t));
        }
        for (i, (_, _, v)) in kept.iter().enumerate() {
            self.gset(l, v, &format!("{done}.f{}", i + 2));
        }
        Ok(true)
    }

    fn greturn(&mut self, l: &mut Low<'a>, e: Option<&'a Expr>, span: Span) -> Res<()> {
        let ret = self.cur_ret.clone();
        let value = match e {
            Some(e) => self.gval(l, e, &ret)?,
            None => "0u".into(),
        };
        let v = self.gkeep(l, &ret, &value, span)?;
        let f = self.current_decl.unwrap();
        let open: Vec<&'a Expr> = f
            .ensures
            .iter()
            .filter(|c| !self.checked.reports.iter().any(|r| r.kind == "ensures" && r.span == c.span && matches!(r.status, crate::check::ContractStatus::Proved)))
            .collect();
        if !open.is_empty() {
            self.gopen(l);
            self.declare_local("result", ret);
            l.f.scopes.last_mut().unwrap().push(("result".into(), v.clone()));
            // A clause means the parameters, not variables of the same name.
            let (locals, scopes) = (self.locals.clone(), std::mem::take(&mut l.f.scopes));
            self.locals = vec![locals[0].clone(), locals.last().unwrap().clone()];
            l.f.scopes = vec![scopes[0].clone(), scopes.last().unwrap().clone()];
            let r = open.into_iter().try_for_each(|c| self.gclause(l, c));
            self.locals = locals;
            l.f.scopes = scopes;
            self.gclose(l);
            r?;
        }
        if l.f.machine {
            let next = self.gnode(l);
            self.gend(l, Term::Return(v), next);
        } else {
            self.gput(l, Ins { text: format!("return {v};"), reads: [v].into(), ..Default::default() });
        }
        Ok(())
    }

    fn gclause(&mut self, l: &mut Low<'a>, c: &'a Expr) -> Res<()> {
        if self.gcalls_machine(l, c) {
            return self.gno("a contract calls a recursive function", c.span);
        }
        let v = self.gval(l, c, &Type::Bool)?;
        let text = format!("if (!({v})) saanru_gpu_fail(c, SAANRU_GPU_TRAP);");
        self.gput(l, Ins { reads: vars_in(&text), text, ..Default::default() });
        Ok(())
    }

    /// `if` with bodies that `then` and `other` write.
    fn gif(
        &mut self,
        l: &mut Low<'a>,
        cond: String,
        cut: bool,
        then: impl FnOnce(&mut Self, &mut Low<'a>) -> Res<()>,
        other: impl FnOnce(&mut Self, &mut Low<'a>) -> Res<()>,
    ) -> Res<()> {
        if cut {
            let (a, b, end) = (self.gnode(l), self.gnode(l), self.gnode(l));
            self.gend(l, Term::Branch(cond, a, b), a);
            then(self, l)?;
            self.gend(l, Term::Goto(end), b);
            other(self, l)?;
            self.gend(l, Term::Goto(end), end);
            return Ok(());
        }
        let a = self.gapart(l, then)?;
        let b = self.gapart(l, other)?;
        let mut all = Ins { text: format!("if ({cond}) {{\n{}}} else {{\n{}}}", a.text, b.text), reads: vars_in(&cond), ..Default::default() };
        for i in [a, b] {
            all.reads.extend(i.reads);
            all.writes.extend(i.writes);
        }
        self.gput(l, all);
        Ok(())
    }

    // Immutable, non-escaping closures close over copies of scalar values.
    // No call, block, reference or effect is accepted in the inlined expression.
    fn gclosure(&mut self, l: &mut Low<'a>, name: &str, cl: &'a ClosureExpr) -> Res<()> {
        fn scalar(t: &Type) -> bool { t.is_integer() || matches!(t, Type::Bool | Type::F32) }
        fn pure(e: &Expr) -> bool {
            matches!(e.kind, ExprKind::Var(_) | ExprKind::Int(_) | ExprKind::Big(_) |
                ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Check(..) |
                ExprKind::Unary(..) | ExprKind::Cast(..) | ExprKind::Binary(..)) &&
                e.children().into_iter().all(pure)
        }
        let [Stmt {kind: StmtKind::Return(Some(body)), ..}] = cl.body.stmts.as_slice()
            else { return self.gno("a GPU closure needs one scalar return", cl.span) };
        if !pure(body) || !scalar(&cl.ret) || !cl.params.iter().all(|(_,t)| scalar(t)) {
            return self.gno("a GPU closure must use pure scalar expressions", cl.span);
        }
        let mut captures = Vec::new();
        for n in free_vars(&cl.body, &cl.params) {
            let Some(t) = self.local_ty(&n).filter(scalar) else { return self.gno("a non-scalar capture", cl.span) };
            let Some(v) = l.f.scopes.iter().rev().flat_map(|s|s.iter().rev()).find(|(k,_)| k == &n).map(|p|p.1.clone())
                else { return self.gno("an unknown closure capture", cl.span) };
            captures.push((n, t.clone(), self.gkeep(l, &t, &v, cl.span)?));
        }
        let id = format!("closure{}", l.closures.len());
        l.closures.insert(id.clone(), LocalClosure { decl: cl, captures, body, owner: l.f.id });
        self.declare_local(name, Type::Fn(cl.params.iter().map(|p|p.1.clone()).collect(),Box::new(cl.ret.clone())));
        l.f.scopes.last_mut().unwrap().push((name.to_string(), id));
        Ok(())
    }

    fn gclosure_call(&mut self, l: &mut Low<'a>, name:&str, args:&'a [Expr], span:Span) -> Res<String> {
        let closure = l.f.scopes.iter().rev().flat_map(|s|s.iter().rev()).find(|(k,_)| k == name)
            .and_then(|(_,v)|l.closures.get(v)).cloned();
        let Some(cl) = closure.filter(|cl| cl.owner == l.f.id && cl.decl.params.len() == args.len()) else {
            return self.gno("a closure escaping its GPU frame", span);
        };
        let mut bindings = cl.captures;
        for ((n,t),arg) in cl.decl.params.iter().zip(args) {
            let text = self.gval(l,arg,t)?;
            bindings.push((n.clone(), t.clone(), self.gkeep(l,t,&text,arg.span)?));
        }
        self.gopen(l);
        for (n,t,v) in bindings {
            self.declare_local(&n,t);
            l.f.scopes.last_mut().unwrap().push((n,v));
        }
        let value = self.gval(l,cl.body,&cl.decl.ret);
        self.gclose(l);
        value
    }

    fn gstmt(&mut self, l: &mut Low<'a>, s: &'a Stmt) -> Res<()> {
        let cut = !self.gwhole(l) && self.gcuts_stmt(l, s, false);
        match &s.kind {
            StmtKind::Let { name, mutable: false, init: Expr {kind: ExprKind::Closure(cl), ..}, .. } =>
                return self.gclosure(l, name, cl),
            StmtKind::Let { name, ty, init, .. } => {
                let t = ty.clone().unwrap_or_else(|| self.type_of(init));
                let t = if t == Type::IntLit { Type::I64 } else { t };
                if matches!(t, Type::Ref(_, true)) {
                    return self.gno("it keeps a mutable reference in a variable", s.span);
                }
                let value = self.gval(l, init, &t)?;
                let v = self.gname(l, name, &t, s.span)?;
                self.gset(l, &v, &value);
            }
            StmtKind::Assign { target, value } => {
                let t = self.type_of(target);
                let value = self.gval(l, value, &t)?;
                let value = if self.acts(target) { self.gkeep(l, &t, &value, s.span)? } else { value };
                let place = self.gplace(l, target)?;
                let whole = vars_in(&place).len() == 1 && vars_in(&place).contains(&place);
                if whole {
                    self.gset(l, &place, &value);
                } else {
                    let text = format!("{place} = {value};");
                    let mut writes = lent_in(&text);
                    let root = root_var(target).and_then(|n| l.f.scopes.iter().rev().find_map(|s| s.iter().rev().find(|(x, _)| x == n)));
                    writes.extend(root.map(|(_, v)| v.clone()));
                    self.gput(l, Ins { reads: vars_in(&text), text, writes, ..Default::default() });
                }
            }
            StmtKind::Expr(e) => {
                let v = self.gexpr(l, e)?;
                if v.contains('(') {
                    let t = self.type_of(e);
                    self.gkeep(l, &t, &v, s.span)?;
                }
            }
            StmtKind::Give(e) => {
                let (slot, t) = l.f.slots.last().cloned().ok_or("internal: a value outside an expression")?;
                let v = self.gval(l, e, &t)?;
                self.gset(l, &slot, &v);
            }
            StmtKind::Return(e) => self.greturn(l, e.as_ref(), s.span)?,
            StmtKind::Block(b) => self.gblock(l, b)?,
            StmtKind::If { cond, then_block, else_block } => {
                let c = self.gval(l, cond, &Type::Bool)?;
                self.gif(l, c, cut, |s, l| s.gblock(l, then_block), |s, l| else_block.as_ref().map_or(Ok(()), |b| s.gblock(l, b)))?;
            }
            StmtKind::While { cond, body, .. } if cut && self.gsum(l, cond, body, s.span)? => {}
            StmtKind::While { cond, body, .. } if cut => {
                let (head, inside, end) = (self.gnode(l), self.gnode(l), self.gnode(l));
                self.gend(l, Term::Goto(head), head);
                let c = self.gval(l, cond, &Type::Bool)?;
                self.gend(l, Term::Branch(c, inside, end), inside);
                l.f.loops.push((head, end));
                let r = self.gblock(l, body);
                l.f.loops.pop();
                r?;
                self.gend(l, Term::Goto(head), end);
            }
            StmtKind::While { cond, body, .. } => {
                let mut part = self.gapart(l, |s, l| {
                    let c = s.gval(l, cond, &Type::Bool)?;
                    let text = format!("if (!({c}) || c->bad) break;");
                    s.gput(l, Ins { reads: vars_in(&text), text, ..Default::default() });
                    s.gblock(l, body)
                })?;
                part.text = format!("for (;;) {{\n{}}}", part.text);
                self.gput(l, part);
            }
            StmtKind::Break | StmtKind::Continue => {
                let stop = matches!(s.kind, StmtKind::Break);
                if cut {
                    let &(head, end) = l.f.loops.last().ok_or("internal: no loop")?;
                    let next = self.gnode(l);
                    self.gend(l, Term::Goto(if stop { end } else { head }), next);
                } else {
                    self.gput(l, Ins { text: if stop { "break;" } else { "continue;" }.into(), ..Default::default() });
                }
            }
            // The `match` has looked at it.
            StmtKind::Guard(_) => {}
            StmtKind::Match { scrutinee, arms } => {
                let t = self.type_of(scrutinee);
                let t = if t == Type::IntLit { Type::I64 } else { t };
                let v = self.gval(l, scrutinee, &t)?;
                let v = self.gkeep(l, &t, &v, s.span)?;
                if !super::matches::is_switch(arms, &t, self.checked) {
                    return self.gturns(l, &v, &t, arms, cut, s.span);
                }
                let mut cases = Vec::new();
                for arm in arms {
                    for p in pattern_alts(&arm.pattern) {
                        cases.push((p, &arm.body));
                    }
                }
                self.gcases(l, &v, &t, &cases, cut, s.span)?;
            }
        }
        Ok(())
    }

    fn gcases(&mut self, l: &mut Low<'a>, v: &str, t: &Type, cases: &[(&'a Pattern, &'a Block)], cut: bool, span: Span) -> Res<()> {
        let Some(((p, body), rest)) = cases.split_first() else {
            if !matches!(t, Type::Named(_)) {
                self.gput(l, Ins { text: "saanru_gpu_fail(c, SAANRU_GPU_TRAP);".into(), ..Default::default() });
            }
            return Ok(());
        };
        match p {
            Pattern::Wildcard => self.gblock(l, body),
            Pattern::Or(_) | Pattern::Range { .. } | Pattern::Name(..) | Pattern::Struct { .. } | Pattern::Tuple(_) => self.gno("this pattern", span),
            Pattern::Lit(e) => {
                let Some(text) = literal(e).map(|n| number(n, rep(t))).or(match e.kind {
                    ExprKind::Bool(b) => Some(b.to_string()),
                    _ => None,
                }) else {
                    return self.gno("this pattern", span);
                };
                self.gif(l, format!("{v} == {text}"), cut, |s, l| s.gblock(l, body), |s, l| s.gcases(l, v, t, rest, cut, span))
            }
            Pattern::Variant { variant, parts, .. } => {
                let bindings: Vec<&'a str> = parts.iter().filter_map(Pattern::plain_name).collect();
                let Type::Named(en) = t else { return self.gno("this pattern", span) };
                let all = self.enums[en].clone();
                let tag = all.iter().position(|(n, _)| n == variant).unwrap();
                let payload = all[tag].1.clone();
                let bind = |s: &mut Self, l: &mut Low<'a>| -> Res<()> {
                    s.gopen(l);
                    let mut at = 0;
                    for (j, pt) in payload.iter().enumerate() {
                        let n = if s.is_boxed(en, variant, j) { 1 } else { s.gwords(pt) };
                        if let Some(b) = bindings.get(j).filter(|b| **b != "_") {
                            let words: Vec<String> = if s.is_boxed(en, variant, j) {
                                (0..s.gwords(pt)).map(|i| format!("c->heap[{v}.w[{at}] + {i}u]")).collect()
                            } else {
                                (at..at + n).map(|i| format!("{v}.w[{i}]")).collect()
                            };
                            let value = s.gunpack(l, pt, &words, span)?;
                            let x = s.gname(l, b, pt, span)?;
                            s.gset(l, &x, &value);
                        }
                        at += n;
                    }
                    let r = s.gblock(l, body);
                    s.gclose(l);
                    r
                };
                if rest.is_empty() {
                    // The checker has seen an arm for every variant.
                    if cut {
                        return bind(self, l);
                    }
                    let part = self.gapart(l, bind)?;
                    self.gput(l, part);
                    return Ok(());
                }
                self.gif(l, format!("{v}.tag == {tag}u"), cut, bind, |s, l| s.gcases(l, v, t, rest, cut, span))
            }
        }
    }

    /// `match v { arms }` where the arms have guards or other patterns than `gcases` takes: each has
    /// its turn until one has run.
    fn gturns(&mut self, l: &mut Low<'a>, v: &str, t: &Type, arms: &'a [MatchArm], cut: bool, span: Span) -> Res<()> {
        let ran = self.gkeep(l, &Type::Bool, "false", span)?;
        for arm in arms {
            for way in arm.pattern.ways() {
                let run = |s: &mut Self, l: &mut Low<'a>| -> Res<()> {
                    let body = |s: &mut Self, l: &mut Low<'a>| -> Res<()> {
                        s.gset(l, &ran, "true");
                        s.gblock(l, &arm.body)
                    };
                    match arm.guard() {
                        None => body(s, l),
                        Some(guard) => {
                            let c = s.gval(l, guard, &Type::Bool)?;
                            s.gif(l, c, cut, body, |_, _| Ok(()))
                        }
                    }
                };
                let turn = |s: &mut Self, l: &mut Low<'a>| -> Res<()> {
                    s.gopen(l);
                    let r = s.gfits(l, vec![(&way, v.to_string(), t.clone())], cut, span, &run);
                    s.gclose(l);
                    r
                };
                self.gif(l, format!("!{ran}"), cut, turn, |_, _| Ok(()))?;
            }
        }
        Ok(())
    }

    /// Runs `then`, with the names that they bind, if all the patterns take their values.
    #[allow(clippy::type_complexity)]
    fn gfits(&mut self, l: &mut Low<'a>, mut todo: Vec<(&Pattern, String, Type)>, cut: bool, span: Span, then: &dyn Fn(&mut Self, &mut Low<'a>) -> Res<()>) -> Res<()> {
        let Some((p, v, t)) = todo.pop() else { return then(self, l) };
        // A shared reference is a copy here.
        let t = if let Type::Ref(x, _) = t { *x } else { t };
        match p {
            Pattern::Wildcard => self.gfits(l, todo, cut, span, then),
            Pattern::Name(name, inside) => {
                let x = self.gname(l, name, &t, span)?;
                self.gset(l, &x, &v);
                todo.extend(inside.iter().map(|p| (&**p, v.clone(), t.clone())));
                self.gfits(l, todo, cut, span, then)
            }
            Pattern::Tuple(_) | Pattern::Struct { .. } => {
                let fields = self.gparts(&t).unwrap_or_default();
                for (i, (name, t)) in fields.iter().enumerate() {
                    let part = match p {
                        Pattern::Struct { fields, .. } => fields.iter().find(|(f, _)| f == name).map(|(_, p)| p),
                        _ => p.parts().get(i).copied(),
                    };
                    todo.extend(part.map(|p| (p, format!("({v}).f{i}"), t.clone())));
                }
                self.gfits(l, todo, cut, span, then)
            }
            Pattern::Variant { variant, parts, .. } => {
                let Type::Named(en) = &t else { return self.gno("this pattern", span) };
                let all = self.enums[en].clone();
                let tag = all.iter().position(|(n, _)| n == variant).unwrap_or(0);
                let payload = all[tag].1.clone();
                let inside = |s: &mut Self, l: &mut Low<'a>| -> Res<()> {
                    let (mut at, mut todo) = (0, todo.clone());
                    for (j, (p, pt)) in parts.iter().zip(&payload).enumerate() {
                        let boxed = s.is_boxed(en, variant, j);
                        let n = if boxed { 1 } else { s.gwords(pt) };
                        if !matches!(p, Pattern::Wildcard) {
                            let words: Vec<String> = if boxed {
                                (0..s.gwords(pt)).map(|i| format!("c->heap[({v}).w[{at}] + {i}u]")).collect()
                            } else {
                                (at..at + n).map(|i| format!("({v}).w[{i}]")).collect()
                            };
                            let value = s.gunpack(l, pt, &words, span)?;
                            todo.push((p, s.gkeep(l, pt, &value, span)?, pt.clone()));
                        }
                        at += n;
                    }
                    s.gfits(l, todo, cut, span, then)
                };
                self.gif(l, format!("({v}).tag == {tag}u"), cut, inside, |_, _| Ok(()))
            }
            Pattern::Lit(_) | Pattern::Range { .. } => {
                let c = self.gnumber(p, &v, &t, span)?;
                self.gif(l, c, cut, |s, l| s.gfits(l, todo.clone(), cut, span, then), |_, _| Ok(()))
            }
            // Without names, so that one test will do.
            Pattern::Or(alts) => {
                let one = self.gkeep(l, &Type::Bool, "false", span)?;
                for p in alts {
                    self.gfits(l, vec![(p, v.clone(), t.clone())], cut, span, &|s, l| {
                        s.gset(l, &one, "true");
                        Ok(())
                    })?;
                }
                self.gif(l, one, cut, |s, l| s.gfits(l, todo.clone(), cut, span, then), |_, _| Ok(()))
            }
        }
    }

    /// Whether the literal or range `p` takes the number or `bool` `v`.
    fn gnumber(&self, p: &Pattern, v: &str, t: &Type, span: Span) -> Res<String> {
        if let Pattern::Lit(Expr { kind: ExprKind::Bool(b), .. }) = p {
            return Ok(format!("{v} == {b}"));
        }
        let Some((low, high)) = p.numbers() else { return self.gno("this pattern", span) };
        let ends = [(low, ">="), (high, "<=")];
        let tests: Vec<String> = match (low, high) {
            (Some(a), Some(b)) if a == b => vec![format!("{v} == {}", number(a, rep(t)))],
            _ => ends.into_iter().filter_map(|(n, op)| n.map(|n| format!("{v} {op} {}", number(n, rep(t))))).collect(),
        };
        Ok(tests.join(" && "))
    }

    // ---- functions ----

    fn gfunction(&mut self, l: &mut Low<'a>, k: usize) -> Res<()> {
        let f = l.fns[k];
        self.cur_fn = f.name.clone();
        self.cur_ret = f.ret.clone();
        self.current_decl = Some(f);
        self.result_binding = None;
        self.locals = vec![Vec::new()];
        l.ids += 1;
        let m = l.machine.get(&f.name).copied();
        l.f = Fun { id: l.ids, m: m.unwrap_or(0), ret: Some(f.ret.clone()), machine: m.is_some(), scopes: vec![Vec::new()], sinks: vec![Vec::new()], ..Default::default() };
        if self.impure.contains(&f.name) {
            // The general analysis conservatively classifies local callable
            // names as unknown. Only allow this exception when every call
            // is direct recursion or a local closure checked by gclosure.
            let closures: HashSet<_> = f.body.stmts.iter().filter_map(|s| match &s.kind {
                StmtKind::Let {name, mutable:false, init:Expr{kind:ExprKind::Closure(_),..},..}
                    if !self.checked.fns.contains_key(name) && !is_effectful_builtin(name) => Some(name),
                _ => None,
            }).collect();
            let mut calls = Vec::new();
            collect_calls_block(&f.body, &mut calls);
            for clause in f.requires.iter().chain(&f.ensures) { collect_calls_expr(clause, &mut calls); }
            if closures.is_empty() || calls.iter().any(|n| n != &f.name && !closures.contains(n)) {
                return self.gno("it has effects, such as printing, or calls code that is not Saanru", f.span);
            }
        }
        for (name, t) in &f.params {
            if l.f.machine && matches!(t, Type::Ref(_, true)) {
                return self.gno("it calls itself and changes a parameter through `&mut`", f.span);
            }
            let v = self.gname(l, name, t, f.span)?;
            l.f.params.push(v);
        }
        let start = self.gnode(l);
        l.f.at = start;
        for c in &f.requires {
            self.gclause(l, c)?;
        }
        self.gblock(l, &f.body)?;
        if f.ret == Type::Unit {
            self.greturn(l, None, f.span)?;
        }
        let ret = self.gtype(l, &f.ret, f.span)?;
        if l.f.machine {
            let end = l.f.at;
            self.gend(l, Term::Open, end);
        } else {
            let fun = std::mem::take(&mut l.f);
            let params: Vec<String> = fun
                .params
                .iter()
                .zip(&f.params)
                .map(|(v, (_, t))| Ok(format!("{} {v}", self.gtype(l, t, f.span)?)))
                .collect::<Res<_>>()?;
            let head = format!("SAANRU_GPU_FN {ret} saanru_gpu_f{k}({})", std::iter::once("SAANRU_GPU_THR saanru_gpu_cx *c".to_string()).chain(params).collect::<Vec<_>>().join(", "));
            let _ = writeln!(l.protos, "{head};");
            let mut code = format!("{head} {{\n    (void)c;\n");
            for (v, t) in fun.vars.iter().skip(fun.params.len()) {
                let _ = writeln!(code, "    {}", self.gdeclare(l, v, t)?);
            }
            for i in fun.sinks.concat() {
                code.push_str(&i.text);
                code.push('\n');
            }
            if f.ret != Type::Unit {
                let _ = writeln!(code, "    {} return z;", self.gdeclare(l, "z", &f.ret)?);
            }
            code.push_str("}\n");
            l.helpers.push_str(&code);
            return Ok(());
        }
        let fun = std::mem::take(&mut l.f);
        l.done.push(fun);
        Ok(())
    }

    fn gdeclare(&self, l: &mut Low<'a>, v: &str, t: &Type) -> Res<String> {
        let t = if let Type::Ref(x, _) = t { x } else { t };
        let name = self.gtype(l, t, Span::new(0, 0))?;
        let zero = if name.starts_with("saanru_gpu_t") { "{0}" } else { "0" };
        Ok(format!("{name} {v} = {zero};"))
    }

    /// Everything the GPU needs to run `entries`, and how the program calls them.
    pub(super) fn gpu(&mut self, program: &'a Program, entries: &[String]) -> Res<Gpu> {
        let all: HashMap<&str, &'a FnDecl> = program
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Fn(f) if !f.is_extern => Some((f.name.as_str(), f)),
                _ => None,
            })
            .collect();
        for e in entries {
            let Some(f) = all.get(e.as_str()) else { return Err(format!("--gpu: there is no function `{e}`")) };
            let plain = |t: &Type| !self.holds(t, true, &mut HashSet::new(), &|t| match t {
                Type::Named(n) => self.enums.contains_key(n),
                Type::Array(..) => true,
                Type::Tuple(_) | Type::Unit => false,
                t => rep(t) == Rep::Other && !matches!(t, Type::Bool | Type::F32),
            });
            if let Some(t) = f.params.iter().map(|(_, t)| t).filter(|t| !self.borrowed_words(t)).chain([&f.ret]).find(|t| !plain(t)) {
                return Err(format!("--gpu: `{e}` takes or returns a `{t}`; between the program and the GPU go integers, `f32`, `bool`, and structs and tuples of them"));
            }
        }
        // What each function calls. A method call may mean any method of that name.
        let calls: HashMap<&str, Vec<&str>> = all
            .iter()
            .map(|(n, f)| {
                let mut names = Vec::new();
                collect_calls_block(&f.body, &mut names);
                f.requires.iter().chain(&f.ensures).for_each(|c| collect_calls_expr(c, &mut names));
                let hit = |k: &&&str| names.iter().any(|n| n == **k || n.starts_with("::") && k.ends_with(n.as_str()));
                (*n, all.keys().filter(hit).copied().collect())
            })
            .collect();
        let reach = |from: &str| {
            let mut seen: Vec<&str> = Vec::new();
            let mut todo = calls[from].clone();
            while let Some(n) = todo.pop() {
                if !seen.contains(&n) {
                    seen.push(n);
                    todo.extend(&calls[n]);
                }
            }
            seen
        };
        let mut names: Vec<&str> = entries.iter().map(|e| all.get_key_value(e.as_str()).unwrap().0).copied().collect();
        let mut below: Vec<&str> = entries.iter().flat_map(|e| reach(e)).filter(|n| !entries.iter().any(|e| e == n)).collect();
        below.sort();
        below.dedup();
        names.extend(below);
        let machine: Vec<&str> = names
            .iter()
            .copied()
            .filter(|n| entries.iter().any(|e| e == n) || reach(n).contains(n) || reach(n).iter().any(|m| reach(m).contains(m)))
            .collect();
        let mut l = Low {
            closures: BTreeMap::new(),
            fns: names.iter().map(|n| all[n]).collect(),
            machine: machine.iter().enumerate().map(|(i, n)| (n.to_string(), i)).collect(),
            types: Vec::new(),
            type_code: String::new(),
            helpers: String::new(),
            protos: String::new(),
            f: Fun::default(),
            done: Vec::new(),
            heap: entries.iter().any(|e| all[e.as_str()].params.iter().any(|(_, t)| self.borrowed_words(t))),
            ids: 0,
            count: machine.len(),
        };
        for k in 0..names.len() {
            self.gfunction(&mut l, k)?;
        }
        let source = self.gmachine(&mut l)?;
        let mut wrappers = String::new();
        for (i, e) in entries.iter().enumerate() {
            self.gwrapper(&mut wrappers, all[e.as_str()], i)?;
        }
        Ok(Gpu { source, wrappers, family: names.iter().map(|n| n.to_string()).collect() })
    }

    /// The words of a C value of the normal version of the program.
    fn gwords_c(&self, t: &Type, x: &str) -> Vec<String> {
        match t {
            Type::Ref(t, _) => self.gwords_c(t, &format!("(*{x})")),
            _ => match self.gparts(t) {
                Some(ps) => ps.iter().flat_map(|(n, p)| self.gwords_c(p, &format!("{x}.{}{n}", self.gfield_c(t)))).collect(),
                None => self.gpack(t, x),
            },
        }
    }

    fn gfield_c(&self, t: &Type) -> &'static str {
        match t {
            Type::Tuple(_) => "f",
            Type::Named(n) if self.extern_structs.contains(n) => "",
            _ => "v_",
        }
    }

    fn gvalue_c(&mut self, t: &Type, at: &mut usize) -> String {
        if let Some(ps) = self.gparts(t) {
            let parts: Vec<String> = ps.iter().map(|(n, p)| format!(".{}{n} = {}", self.gfield_c(t), self.gvalue_c(p, at))).collect();
            return format!("({}){{ {} }}", self.reg.ctype(t), parts.join(", "));
        }
        let i = *at;
        *at += self.gwords(t);
        match rep(t) {
            Rep::U => format!("(int64_t)out[{i}]"),
            Rep::I => format!("(int64_t)(int32_t)out[{i}]"),
            Rep::L => format!("(int64_t)((uint64_t)out[{i}] | (uint64_t)out[{}] << 32)", i + 1),
            Rep::UL => format!("((uint64_t)out[{i}] | (uint64_t)out[{}] << 32)", i + 1),
            Rep::Other if *t == Type::F32 => format!("saanru_gpu_from_bits(out[{i}])"),
            Rep::Other if *t == Type::Unit => "(saanru_unit)0".into(),
            Rep::Other => format!("out[{i}] != 0"),
        }
    }

    fn gwrapper(&mut self, out: &mut String, f: &'a FnDecl, id: usize) -> Res<()> {
        let ret = self.reg.ctype(&f.ret);
        let name = self.fn_c(&f.name);
        let params: Vec<String> = f.params.iter().map(|(n, t)| format!("{} v_{n}", self.reg.ctype(t))).collect();
        let args: Vec<String> = f.params.iter().map(|(n, _)| format!("v_{n}")).collect();
        let mut words = Vec::new();
        let mut imports = Vec::new();
        for (n,t) in &f.params {
            if let Type::Ref(inner,false) = t {
                if self.borrowed_words(t) {
                    let vector = self.word_vec(inner);
                    let buf = if vector { format!("v_{n}->v_buf") } else { format!("(*v_{n})") };
                    imports.push(format!("{{{buf}.data, {buf}.len, {}}}", words.len()));
                    words.extend(["0".to_string(),"0".to_string()]);
                    if vector {
                        words.extend(self.gpack(&Type::I64,&format!("v_{n}->v_len")));
                        words.extend(self.gpack(&Type::I64,&format!("v_{n}->v_cap")));
                    }
                    continue;
                }
            }
            words.extend(self.gwords_c(t,&format!("v_{n}")));
        }
        let count = imports.len();
        let data = if count == 0 { "NULL".to_string() }
                   else { format!("(saanru_gpu_import[]){{ {} }}", imports.join(", ")) };
        words.push("0".into());
        let n = self.gwords(&f.ret);
        let value = self.gvalue_c(&f.ret, &mut 0);
        self.cur_fn = String::new();
        let normal = self.callee(&f.name);
        let _ = writeln!(self.protos, "static {ret} {name}_gpu({});", if params.is_empty() { "void".into() } else { params.join(", ") });
        let _ = writeln!(
            out,
            "static {ret} {name}_gpu({}) {{\n    uint32_t in[] = {{ {} }}, out[{}];\n    if (saanru_gpu_call({id}, {}, in, out, {n}, {data}, {count})) return {value};\n    return {normal}{});\n}}",
            if params.is_empty() { "void".into() } else { params.join(", ") },
            words.join(", "),
            n.max(1),
            c_string(&f.name),
            args.join(", "),
        );
        Ok(())
    }

    // ---- the machine ----

    fn gmachine(&mut self, l: &mut Low<'a>) -> Res<String> {
        let nf = l.count;
        let mut funs = std::mem::take(&mut l.done);
        funs.sort_by_key(|f| f.m);
        let returns: Vec<Type> = funs.iter().map(|f| f.ret.clone().unwrap()).collect();
        let takes: Vec<Vec<(String, Type)>> = funs.iter().map(|f| f.vars[..f.params.len()].to_vec()).collect();
        let mut t = Tables::default();
        let mut starts = String::new();
        let mut packs = String::new();
        let mut entries = String::new();
        let mut others = String::new();
        let mut joins = String::new();
        let mut rets = String::new();
        let mut vars = String::new();
        let span = Span::new(0, 0);
        for (m, ps) in takes.iter().enumerate() {
            let mut at = 0;
            let (mut load, mut store) = (String::new(), String::new());
            for (v, ty) in ps {
                let ty = if let Type::Ref(x, _) = ty { x } else { ty };
                let n = self.gwords(ty);
                let words: Vec<String> = (at..at + n).map(|i| format!("SAANRU_GPU_S(sp + {i}u)")).collect();
                let _ = write!(load, "{v} = {}; ", self.gunpack(l, ty, &words, span)?);
                for (i, w) in self.gpack(ty, v).iter().enumerate() {
                    let _ = write!(store, "SAANRU_GPU_S(sp + {}u) = {w}; ", at + i);
                }
                at += n;
            }
            t.args.push(at);
            let _ = writeln!(starts, "        if (pc == SAANRU_GPU_FNS + {m}u) {{ {load}pc = {m}u; }}");
            let _ = writeln!(packs, "                if (pc == {m}u) {{ {store}}}");
        }
        for (m, f) in funs.iter_mut().enumerate() {
            for (v, ty) in &f.vars {
                let _ = writeln!(vars, "    {}", self.gdeclare(l, v, ty)?);
            }
            cut_calls(&mut f.nodes);
            let live = liveness(&f.nodes);
            let mut preds = vec![0; f.nodes.len()];
            let mut seen = vec![false; f.nodes.len()];
            let mut todo = vec![0];
            while let Some(n) = todo.pop() {
                if std::mem::replace(&mut seen[n], true) {
                    continue;
                }
                for s in successors(&f.nodes[n].term) {
                    preds[s] += 1;
                    todo.push(s);
                }
            }
            // States: the start, and what is reached from several places.
            let mut state: HashMap<usize, String> = HashMap::new();
            state.insert(0, format!("{m}u"));
            for (n, p) in preds.iter().enumerate() {
                if *p > 1 && n != 0 {
                    state.insert(n, format!("SAANRU_GPU_OTHER + {}u", t.others));
                    t.others += 1;
                }
            }
            if preds[0] > 0 {
                return Err("internal: a loop to the start of a function".into());
            }
            let mut todo: Vec<(usize, usize)> = Vec::new();
            let mut ordered: Vec<usize> = state.keys().copied().collect();
            ordered.sort();
            for n in ordered {
                let mut code = String::new();
                self.gtree(l, f, &takes, &returns, &live, &state, n, &mut code, &mut t, &mut todo)?;
                let _ = writeln!(if n == 0 { &mut entries } else { &mut others }, "        if (pc == {}) {{\n{code}        }}", state[&n]);
            }
            while let Some((site, next)) = todo.pop() {
                let s = t.sites[site].clone();
                let k = s.children.len();
                let base = |i: usize| format!("SAANRU_GPU_S(sp - {}u)", s.size - i);
                for (j, c) in s.children.iter().enumerate() {
                    let ret = t.rets.len();
                    t.rets.push((site, j));
                    let n = self.gwords(&returns[c.f]);
                    if j + 1 < k {
                        let d = &s.children[j + 1];
                        let mut code = String::new();
                        for i in 0..n {
                            let _ = write!(code, "{} = rv{i}; ", base(c.result + i));
                        }
                        let mut at = d.args;
                        for (v, ty) in &takes[d.f] {
                            let ty = if let Type::Ref(x, _) = ty { x } else { ty };
                            let w: Vec<String> = (at..at + self.gwords(ty)).map(base).collect();
                            at += w.len();
                            let _ = write!(code, "{v} = {}; ", self.gunpack(l, ty, &w, span)?);
                        }
                        let _ = writeln!(rets, "        if (pc == SAANRU_GPU_RETS + {ret}u) {{ {code}SAANRU_GPU_S(sp - 1u) = SAANRU_GPU_RETS + {}u; open -= 1u; pc = {}u; }}", ret + 1, d.f);
                        continue;
                    }
                    let mut code = String::new();
                    for (v, ty, at) in &s.live {
                        let w: Vec<String> = (*at..at + self.gwords(ty)).map(base).collect();
                        let _ = writeln!(code, "            {v} = {};", self.gunpack(l, ty, &w, span)?);
                    }
                    for (i, d) in s.children.iter().enumerate() {
                        let ty = &returns[d.f];
                        let w: Vec<String> = (0..self.gwords(ty)).map(|x| if i == j { format!("rv{x}") } else { base(d.result + x) }).collect();
                        let _ = writeln!(code, "            {} = {};", d.dst, self.gunpack(l, ty, &w, span)?);
                    }
                    let _ = writeln!(code, "            sp -= {}u;", s.size);
                    let words: String = (0..n).map(|i| format!("rv{i} = {}; ", base(c.result + i))).collect();
                    let _ = writeln!(joins, "        if (pc == SAANRU_GPU_JOINS + {site}u) {{ {words}pc = SAANRU_GPU_RETS + {ret}u; }}");
                    self.gtree(l, f, &takes, &returns, &live, &state, next, &mut code, &mut t, &mut todo)?;
                    let _ = writeln!(rets, "        if (pc == SAANRU_GPU_RETS + {ret}u) {{\n{code}        }}");
                }
            }
        }
        let ns = t.sites.len();
        let frame = t.sites.iter().map(|s| s.size).chain(t.args.iter().copied()).max().unwrap_or(1).max(1);
        let rv = returns.iter().map(|t| self.gwords(t)).max().unwrap_or(1).max(1);
        if frame > 256 {
            return Err(format!("--gpu: a call keeps {} bytes of variables, which is too much for the GPU", frame * 4));
        }
        let mut out = String::from(include_str!("../runtime/gpu/prelude.h"));
        out.push_str(&l.type_code);
        let _ = writeln!(
            out,
            "#define SAANRU_GPU_FNS {nf}u\n#define SAANRU_GPU_JOINS {}u\n#define SAANRU_GPU_RETS {}u\n#define SAANRU_GPU_OTHER {}u\n#define SAANRU_GPU_NONE {}u\n#define SAANRU_GPU_BOTTOM {}u\n#define SAANRU_GPU_FRAME {frame}u\n#define SAANRU_GPU_USES_HEAP {}",
            2 * nf,
            2 * nf + ns,
            2 * nf + ns + t.rets.len(),
            2 * nf + ns + t.rets.len() + t.others,
            2 * nf + ns + t.rets.len() + t.others + 1,
            l.heap as u8,
        );
        let mut table = |name: &str, v: Vec<usize>| {
            let v = if v.is_empty() { vec![0] } else { v };
            let text: Vec<String> = v.iter().map(|n| format!("{n}u")).collect();
            let _ = writeln!(out, "SAANRU_GPU_TABLE saanru_gpu_u saanru_gpu_{name}[] = {{ {} }};", text.join(", "));
        };
        table("args", t.args.clone());
        table("ret_site", t.rets.iter().map(|r| r.0).collect());
        table("ret_child", t.rets.iter().map(|r| r.1).collect());
        table("site_size", t.sites.iter().map(|s| s.size).collect());
        table("site_children", t.sites.iter().map(|s| s.children.len()).collect());
        table("site_first", t.sites.iter().scan(0, |n, s| Some(std::mem::replace(n, *n + s.children.len()))).collect());
        let children = || t.sites.iter().flat_map(|s| &s.children);
        table("child_fn", children().map(|c| c.f).collect());
        table("child_args", children().map(|c| c.args).collect());
        table("child_result", children().map(|c| c.result).collect());
        for (site, _) in t.rets.iter().enumerate().filter(|(_, (_, j))| *j == 0).map(|(i, (s, _))| (s, i)).collect::<BTreeMap<_, _>>() {
            let first = t.rets.iter().position(|r| r == &(*site, 0)).unwrap();
            let _ = writeln!(out, "#define saanru_gpu_first_ret_{site} (SAANRU_GPU_RETS + {first}u)");
        }
        out.push_str(include_str!("../runtime/gpu/machine.h"));
        out.push_str(&l.protos);
        out.push_str(&l.helpers);
        let list = |text: &dyn Fn(usize) -> String| (0..rv).map(text).collect::<Vec<_>>().join(" ");
        let lane = include_str!("../runtime/gpu/lane.h")
            .replace("/*VARS*/", &format!("    saanru_gpu_u {};\n{vars}", (0..rv).map(|i| format!("rv{i} = 0")).collect::<Vec<_>>().join(", ")))
            .replace("/*PACK*/", &packs)
            .replace("/*STATES*/", &format!("{others}{rets}"))
            .replace("/*STARTS*/", &format!("{starts}{joins}"))
            .replace("/*ENTRIES*/", &entries)
            .replace("/*TO_OUT*/", &list(&|i| format!("if (rn > {i}u) c->out[slot + {i}u] = rv{i};")))
            .replace("/*TO_STACK*/", &list(&|i| format!("if (rn > {i}u) SAANRU_GPU_S(at + {i}u) = rv{i};")))
            .replace("/*TO_RECORD*/", &list(&|i| format!("if (rn > {i}u) r[4u + at + {i}u] = rv{i};")));
        out.push_str(&lane);
        Ok(out)
    }

    /// The code of node `n` and of all that only it leads to.
    #[allow(clippy::too_many_arguments)]
    fn gtree(
        &self,
        l: &mut Low<'a>,
        f: &Fun,
        takes: &[Vec<(String, Type)>],
        returns: &[Type],
        live: &[Names],
        state: &HashMap<usize, String>,
        n: usize,
        out: &mut String,
        t: &mut Tables,
        todo: &mut Vec<(usize, usize)>,
    ) -> Res<()> {
        let node = &f.nodes[n];
        for i in &node.ins {
            let _ = writeln!(out, "{}", i.text);
        }
        let goto = |s: &Self, l: &mut Low<'a>, to: usize, out: &mut String, t: &mut Tables, todo: &mut Vec<(usize, usize)>| match state.get(&to) {
            Some(st) => {
                let _ = writeln!(out, "pc = {st};");
                Ok(())
            }
            None => s.gtree(l, f, takes, returns, live, state, to, out, t, todo),
        };
        match &node.term {
            // Not reached: the checker wants a `return` on every path.
            Term::Open => out.push_str("saanru_gpu_fail(c, SAANRU_GPU_TRAP);\n"),
            Term::Goto(to) => goto(self, l, *to, out, t, todo)?,
            Term::Branch(c, a, b) => {
                let _ = writeln!(out, "if ({c}) {{");
                goto(self, l, *a, out, t, todo)?;
                out.push_str("} else {\n");
                goto(self, l, *b, out, t, todo)?;
                out.push_str("}\n");
            }
            Term::Return(v) => {
                let words = self.gpack(&returns[f.m], v);
                for (i, w) in words.iter().enumerate() {
                    let _ = write!(out, "rv{i} = {w}; ");
                }
                let _ = writeln!(out, "rn = {}u; pc = sp ? SAANRU_GPU_S(sp - 1u) : SAANRU_GPU_BOTTOM;", words.len());
            }
            Term::Calls(calls, next) => {
                let types: HashMap<&String, &Type> = f.vars.iter().map(|(v, t)| (v, t)).collect();
                let results: Names = calls.iter().map(|c| c.call.as_ref().unwrap().0.clone()).collect();
                let mut site = Site::default();
                let mut at = 0;
                for v in live[*next].iter().filter(|v| !results.contains(*v)) {
                    let ty = match types[v] {
                        Type::Ref(x, _) => (**x).clone(),
                        t => t.clone(),
                    };
                    let k = self.gwords(&ty);
                    site.live.push((v.clone(), ty, at));
                    at += k;
                }
                let mut store: Vec<String> = site.live.iter().flat_map(|(v, ty, _)| self.gpack(ty, v)).collect();
                for (j, c) in calls.iter().enumerate() {
                    let (dst, m, args) = c.call.as_ref().unwrap();
                    let args_at = at;
                    if j > 0 {
                        // The first call takes its arguments along.
                        for (a, (_, ty)) in args.iter().zip(&takes[*m]) {
                            let ty = if let Type::Ref(x, _) = ty { x } else { ty };
                            store.extend(self.gpack(ty, a));
                            at += self.gwords(ty);
                        }
                    }
                    let result = at;
                    let k = self.gwords(&returns[*m]);
                    store.extend(vec![String::new(); k]);
                    at += k;
                    site.children.push(Child { f: *m, args: args_at, result, dst: dst.clone() });
                }
                site.size = at + 1;
                for (i, w) in store.iter().enumerate().filter(|(_, w)| !w.is_empty()) {
                    let _ = writeln!(out, "SAANRU_GPU_S(sp + {i}u) = {w};");
                }
                let id = t.sites.len();
                let k = site.children.len();
                // The states after the calls get their numbers later, one site
                // after the other, so they go by a name for now.
                let _ = writeln!(out, "SAANRU_GPU_S(sp + {at}u) = saanru_gpu_first_ret_{id}; sp += {}u;{}", at + 1, if k > 1 { format!(" open += {}u;", k - 1) } else { String::new() });
                let (_, m, args) = calls[0].call.as_ref().unwrap();
                for (a, (v, _)) in args.iter().zip(&takes[*m]) {
                    let _ = write!(out, "{v} = {a}; ");
                }
                let _ = writeln!(out, "pc = {m}u;");
                t.sites.push(site);
                todo.push((id, *next));
            }
        }
        Ok(())
    }
}

pub(super) struct Gpu {
    /// The machine, for Metal and for C.
    pub source: String,
    /// Functions `<name>_gpu` that the program calls.
    pub wrappers: String,
    /// All functions that take part. They call each other's normal versions.
    pub family: HashSet<String>,
}

#[derive(Default)]
struct Tables {
    args: Vec<usize>,
    sites: Vec<Site>,
    rets: Vec<(usize, usize)>,
    others: usize,
}

/// Calls that share a frame.
#[derive(Clone, Default)]
struct Site {
    live: Vec<(String, Type, usize)>,
    children: Vec<Child>,
    size: usize,
}

#[derive(Clone)]
struct Child {
    f: usize,
    args: usize,
    result: usize,
    dst: String,
}

/// Variables that a block assigns, also in part.
fn assigned(b: &Block, out: &mut Vec<String>) {
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Assign { target, value } => {
                out.extend(root_var(target).map(str::to_string));
                value.values().into_iter().for_each(|b| assigned(b, out));
            }
            StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => {
                lent_by(e, out);
                e.values().into_iter().for_each(|b| assigned(b, out));
            }
            StmtKind::If { then_block, else_block, .. } => {
                assigned(then_block, out);
                else_block.iter().for_each(|b| assigned(b, out));
            }
            StmtKind::While { body, .. } | StmtKind::Block(body) => assigned(body, out),
            StmtKind::Match { arms, .. } => arms.iter().for_each(|a| assigned(&a.body, out)),
            _ => {}
        }
    }
}

/// Why a function that calls `name` cannot be here. What an `f"..."` or a sum of texts calls has no
/// name in the program.
fn calls(name: &str) -> String {
    if [JOIN, ADD, SHOW].contains(&name) { "it makes a text".to_string() } else { format!("it calls `{name}`") }
}

/// Variables that `e` may change through a reference: all it lends, and what
/// it calls methods on.
fn lent_by(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        ExprKind::Borrow(x, true) => out.extend(root_var(x).map(str::to_string)),
        ExprKind::MethodCall(x, ..) => out.extend(root_var(x).map(str::to_string)),
        _ => {}
    }
    e.children().into_iter().for_each(|x| lent_by(x, out));
}

fn successors(t: &Term) -> Vec<usize> {
    match t {
        Term::Open | Term::Return(_) => Vec::new(),
        Term::Goto(a) | Term::Calls(_, a) => vec![*a],
        Term::Branch(_, a, b) => vec![*a, *b],
    }
}

fn meet(a: &Names, b: &Names) -> bool {
    a.iter().any(|x| b.contains(x))
}

/// Ends each node at its calls. Calls that do not need each other go together:
/// nothing here has an effect, so only what flows between them counts.
fn cut_calls(nodes: &mut Vec<Node>) {
    let mut i = 0;
    while i < nodes.len() {
        let Some(first) = nodes[i].ins.iter().position(|x| x.call.is_some()) else {
            i += 1;
            continue;
        };
        let ins = std::mem::take(&mut nodes[i].ins);
        // What goes before the calls, with them, and after them.
        let (mut before, mut calls): (Vec<usize>, Vec<usize>) = ((0..first).collect(), Vec::new());
        let (mut written, mut read) = (Names::new(), Names::new());
        for (k, x) in ins.iter().enumerate().skip(first) {
            let waits = meet(&x.reads, &written) || meet(&x.writes, &written) || meet(&x.writes, &read);
            if waits || x.call.is_some() {
                written.extend(x.writes.iter().cloned());
                read.extend(x.reads.iter().cloned());
            }
            if !waits {
                if x.call.is_some() { &mut calls } else { &mut before }.push(k);
            }
        }
        // Work that the other calls do not need stays behind them, so that its
        // results are not in the frame.
        let mut needed: Names = calls.iter().flat_map(|c| ins[*c].reads.iter().cloned()).collect();
        let mut kept_writes = Names::new();
        let mut kept = before.split_off(first);
        kept.reverse();
        kept.retain(|k| {
            let x = &ins[*k];
            let keep = calls.len() > 1 && (meet(&x.writes, &needed) || meet(&x.reads, &kept_writes) || meet(&x.writes, &kept_writes));
            if keep {
                needed.extend(x.reads.iter().cloned());
                kept_writes.extend(x.writes.iter().cloned());
            }
            keep
        });
        before.extend(kept.into_iter().rev());
        let after: Vec<Ins> = (0..ins.len()).filter(|k| !before.contains(k) && !calls.contains(k)).map(|k| ins[k].clone()).collect();
        let before: Vec<Ins> = before.into_iter().map(|k| ins[k].clone()).collect();
        let calls: Vec<Ins> = calls.into_iter().map(|k| ins[k].clone()).collect();
        let term = std::mem::replace(&mut nodes[i].term, Term::Open);
        nodes.push(Node { ins: after, term });
        let next = nodes.len() - 1;
        nodes[i].ins = before;
        nodes[i].term = Term::Calls(calls, next);
        i += 1;
    }
}

/// Variables each node needs from before it.
fn liveness(nodes: &[Node]) -> Vec<Names> {
    let mut live = vec![Names::new(); nodes.len()];
    loop {
        let mut changed = false;
        for (i, n) in nodes.iter().enumerate().rev() {
            let mut now: Names = successors(&n.term).into_iter().flat_map(|s| live[s].iter().cloned()).collect();
            match &n.term {
                Term::Branch(c, ..) => now.extend(vars_in(c)),
                Term::Return(v) => now.extend(vars_in(v)),
                Term::Calls(cs, _) => {
                    cs.iter().for_each(|c| {
                        now.remove(&c.call.as_ref().unwrap().0);
                    });
                    cs.iter().for_each(|c| now.extend(c.reads.iter().cloned()));
                }
                _ => {}
            }
            for x in n.ins.iter().rev() {
                if let Some(k) = &x.kills {
                    now.remove(k);
                }
                now.extend(x.reads.iter().cloned());
            }
            if now != live[i] {
                live[i] = now;
                changed = true;
            }
        }
        if !changed {
            return live;
        }
    }
}
