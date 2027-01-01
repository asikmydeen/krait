//! Straight-line, single-assignment map core. Reject any expression whose
//! evaluation could observe another lane, perform IO, or fail on any input.
use super::locals::Env;
use crate::ast::{BinOp, Block, Expr, ExprKind, FnDecl, Span, Stmt, StmtKind, Type, UnOp};
use crate::check::always_returns;
use crate::split::Split;
use std::collections::HashMap;
use std::fmt::{Display, Write};

type Bounds = (u32, u32);

/// Expressions and elements a map may expand to.
const LIMIT: usize = 16384;

#[derive(Clone, Copy)]
enum Op {
    Input,
    Right,
    Const(u32),
    Binary(BinOp, usize, usize),
    Split(Split, usize),
    Select(usize, usize, usize, usize),
    Min(usize, usize),
    Max(usize, usize),
}

#[derive(Clone, Copy)]
struct Value {
    op: Op,
    bounds: Bounds,
    line: usize,
}

/// How a block ends: a function or closure returns, a value arm gives. Neither
/// stands for the other, since a `return` in a value arm leaves the function.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum End {
    Return,
    Give,
}

pub(super) struct Core<'a> {
    functions: HashMap<&'a str, &'a FnDecl>,
    active: Vec<&'a str>,
    budget: usize,
    /// How many arms of an `if` surround the expression being lowered.
    arms: usize,
    values: Vec<Value>,
    result: usize,
}

/// The text of every refusal: where, what a map cannot hold, and the fix.
pub(super) fn refuse(at: Span, what: impl Display, fix: impl Display) -> String {
    let file = match at.file {
        0 => String::new(),
        _ => format!(" of {}", at.file_name("")),
    };
    format!("line {}{file}: {what}; {fix}", at.line)
}

fn range(op: BinOp, (a, b): Bounds, (c, d): Bounds) -> Option<Bounds> {
    use BinOp::*;
    Some(match op {
        Add => (a.checked_add(c)?, b.checked_add(d)?),
        Sub => (a.checked_sub(d)?, b.checked_sub(c)?),
        Mul => (a.checked_mul(c)?, b.checked_mul(d)?),
        Div if c > 0 => (a / d, b / c),
        Rem if c > 0 => (0, b.min(d - 1)),
        BitAnd => (0, b.min(d)),
        BitOr | BitXor => (
            0,
            u32::MAX.checked_shr((b | d).leading_zeros()).unwrap_or(0),
        ),
        Shr if d < 32 => (a >> d, b >> c),
        Shl if d < 32 && b <= (u32::MAX >> d) => (a << c, b << d),
        _ => return None,
    })
}

fn symbol(op: BinOp) -> &'static str {
    use BinOp::*;
    match op {
        Add => "+",
        Sub => "-",
        Mul => "*",
        Div => "/",
        Rem => "%",
        BitAnd => "&",
        BitOr => "|",
        BitXor => "^",
        Shr => ">>",
        Shl => "<<",
        _ => unreachable!("only operations admitted by range"),
    }
}

/// The comparison an `if` decides on.
fn comparison(cond: &Expr) -> Result<(BinOp, &Expr, &Expr), String> {
    use BinOp::*;
    let (what, fix) = match &cond.kind {
        ExprKind::Binary(op @ (Lt | Le | Gt | Ge | Eq | Ne), l, r) => return Ok((*op, l, r)),
        ExprKind::Binary(And, ..) => (
            "a map cannot use `&&` in a condition",
            "nest two: `if a { if b { yes } else { no } } else { no }`",
        ),
        ExprKind::Binary(Or, ..) => (
            "a map cannot use `||` in a condition",
            "use `else if`: `if a { yes } else if b { yes } else { no }`",
        ),
        ExprKind::Unary(UnOp::Not, _) => (
            "a map cannot use `!` in a condition",
            "turn the comparison around, such as `a >= b` for `!(a < b)`",
        ),
        ExprKind::Bool(_) => ("the condition is always the same", "keep only the arm that runs"),
        _ => (
            "the condition is not a comparison",
            "compare two `u32` values, such as `f(x) == 1`",
        ),
    };
    Err(refuse(cond.span, what, fix))
}

/// The first statement in `s` that `hit` accepts, not looking into closures
/// and values: what they hold is refused where they are lowered.
fn find<'s>(s: &'s Stmt, hit: &dyn Fn(&StmtKind) -> bool) -> Option<&'s Stmt> {
    if hit(&s.kind) {
        return Some(s);
    }
    let inside = |b: &'s Block| b.stmts.iter().find_map(|s| find(s, hit));
    match &s.kind {
        StmtKind::If { then_block, else_block, .. } => {
            inside(then_block).or_else(|| else_block.as_ref().and_then(inside))
        }
        StmtKind::While { body, .. } | StmtKind::Block(body) => inside(body),
        StmtKind::Match { arms, .. } => arms.iter().find_map(|a| inside(&a.body)),
        _ => None,
    }
}

/// Why a map cannot hold a statement. `rest` is what follows it in its block.
fn unsupported(s: &Stmt, rest: &[Stmt], end: End) -> String {
    let returns = find(s, &|k| matches!(k, StmtKind::Return(_)));
    if let (End::Give, Some(at)) = (end, returns) {
        return refuse(
            at.span,
            "`return` in an `if` or block used as a value leaves the whole function",
            "end the arm with its value, without `return`",
        );
    }
    let (what, fix) = match &s.kind {
        StmtKind::Let { name, .. } if name.starts_with("__tuple_let") || name.starts_with(crate::ast::LET) => (
            "a map has no tuples".into(),
            "bind each value with its own `let a: u32 = ...`".into(),
        ),
        StmtKind::Let { init: Expr { kind: ExprKind::Call(f, _), .. }, .. }
            if f.starts_with("buffer_") || f.starts_with("std::vec::") =>
        {
            (
                format!("a map cannot create a collection with `{f}`"),
                "write `let mut b: Buffer<u32> = buffer_filled(n, value)`".into(),
            )
        }
        StmtKind::Let { name, mutable: true, ty: None | Some(Type::U32), .. } => {
            // The `mut` is there for an assignment or a loop: that needs the change.
            let reason = |k: &StmtKind| match k {
                StmtKind::Assign { target, .. } => matches!(&target.kind, ExprKind::Var(n) if n == name),
                k => matches!(k, StmtKind::While { .. }),
            };
            if let Some(s) = rest.iter().find_map(|s| find(s, &reason)) {
                return unsupported(s, &[], end);
            }
            (
                format!("`{name}` cannot be `mut` in a map"),
                format!("write `let {name}: u32 = ...`"),
            )
        }
        StmtKind::Let { ty: None, init, .. }
            if matches!(init.kind, ExprKind::StructLit(..) | ExprKind::ArrayLit(_) | ExprKind::ArrayRepeat(..)) =>
        {
            return not_a_value(init)
        }
        StmtKind::Let { name, ty: None, .. } => {
            (format!("`let {name}` has no type"), format!("write `let {name}: u32 = ...`"))
        }
        StmtKind::Let { name, ty: Some(t), .. } => (
            format!("`{name}` has type `{t}`, but a map computes with `u32`"),
            match t {
                Type::Bool => "write the comparison in the `if` itself".into(),
                Type::Array(..) => "use a `Buffer<u32>` made with `buffer_filled(n, value)`".into(),
                Type::App(..) | Type::Named(_) => "use `u32` values, and each collection by its first name".into(),
                _ => format!("write `let {name}: u32 = ...`"),
            },
        ),
        StmtKind::Assign { target, .. } => match &target.kind {
            ExprKind::Var(name) => (
                format!("a map cannot assign to `{name}`"),
                "bind the new value to a new name, such as `let b: u32 = if ... { ... } else { ... };`".into(),
            ),
            _ => (
                "a map cannot assign to an element".into(),
                "use a `Buffer<u32>` and `buffer_set(b, i, value)`".into(),
            ),
        },
        // Both arms return, and more follows.
        StmtKind::If { then_block, else_block: Some(other), .. }
            if always_returns(then_block) && always_returns(other) =>
        {
            ("what follows this statement never runs".into(), "remove it".into())
        }
        StmtKind::If { .. } if returns.is_some() => (
            "early `return` without an `else` that returns too".into(),
            "put the rest of the function in the `else`, or write `return if ... { ... } else { ... };`".into(),
        ),
        StmtKind::If { else_block: None, .. } => (
            "`if` without `else`".into(),
            "add an `else` that gives a value: `let v: u32 = if ... { ... } else { ... };`".into(),
        ),
        StmtKind::If { .. } => (
            "an `if` before the end of the map has to give a value".into(),
            "write `let v: u32 = if ... { ... } else { ... };`".into(),
        ),
        StmtKind::Match { .. } => (
            "a map cannot use `match` or `if let`".into(),
            "write `if x == 1 { ... } else if x == 2 { ... } else { ... }`".into(),
        ),
        StmtKind::While { .. } => (
            "a map cannot loop".into(),
            "write out the steps, or put one step in a function and call it for each".into(),
        ),
        // A `for` loop and `v[f(x)] += 1` arrive as blocks.
        StmtKind::Block(b) => match b.stmts.last() {
            Some(last) if matches!(last.kind, StmtKind::While { .. } | StmtKind::Assign { .. }) => {
                return unsupported(last, &[], end)
            }
            _ => (
                "a block that gives no value".into(),
                "write its statements without the `{ }` around them".into(),
            ),
        },
        StmtKind::Expr(Expr { kind: ExprKind::Call(f, _), .. }) => (
            format!("`{f}` is called for its effect, and a map has none"),
            "remove the call".into(),
        ),
        StmtKind::Expr(Expr { kind: ExprKind::MethodCall(_, f, _), .. }) => (
            format!("a map cannot call the method `{f}`"),
            "use only `push` and `v[i]` on a local vector".into(),
        ),
        StmtKind::Expr(_) => ("an expression whose value is not used".into(), "remove it".into()),
        StmtKind::Return(_) | StmtKind::Give(_) | StmtKind::Guard(_) | StmtKind::Break | StmtKind::Continue => {
            ("what follows this statement never runs".into(), "remove it".into())
        }
    };
    refuse(s.span, what, fix)
}

fn too_large(at: Span, n: impl Display) -> String {
    refuse(at, format!("`{n}` does not fit `u32`"), "use a literal in 0..=4294967295")
}

/// Why an expression is not a value of a map.
fn not_a_value(e: &Expr) -> String {
    let (what, fix) = match &e.kind {
        ExprKind::Cast(_, t) => (
            format!("a map cannot cast to `{t}`"),
            "leave out the cast, and give a literal its type with `let n: u32 = ...`",
        ),
        ExprKind::Check(_, t) => (
            format!("a map cannot compute in `{t}`"),
            "use `u32`",
        ),
        ExprKind::Unary(UnOp::Neg, _) => (
            "a map has no negative numbers".into(),
            "use `u32` values, and subtract with `a - b`",
        ),
        ExprKind::Unary(UnOp::Not, _) | ExprKind::Binary(..) | ExprKind::Bool(_) => (
            "a condition is not a `u32`".into(),
            "give numbers: `if a < b { 1 } else { 0 }`",
        ),
        ExprKind::MethodCall(_, f, _) => (
            format!("a map cannot call the method `{f}`"),
            "read a local vector with `v[i]`, where `i` is a literal",
        ),
        ExprKind::Closure(_) | ExprKind::CallValue(..) => (
            "a map cannot use a closure without a name".into(),
            "bind it with `let f = |v: u32| -> u32 { ... };` and call `f`",
        ),
        _ => (
            "this value is not a `u32`".into(),
            "use `u32` values, and a local `Buffer<u32>` for several of them",
        ),
    };
    refuse(e.span, what, fix)
}

impl<'a> Core<'a> {
    pub fn new(program: &'a crate::ast::Program) -> Self {
        Self {
            functions: program
                .items
                .iter()
                .filter_map(|item| match item {
                    crate::ast::Item::Fn(f) => Some((f.name.as_str(), f)),
                    _ => None,
                })
                .collect(),
            active: Vec::new(),
            budget: LIMIT,
            arms: 0,
            values: vec![Value {
                op: Op::Input,
                bounds: (0, u32::MAX),
                line: 0,
            }],
            result: 0,
        }
    }

    pub(super) fn check_vector(&self, at: Span) -> Result<(), String> {
        // Never optimize a user-supplied replacement of std::vec. A function that nobody
        // calls is not in the program.
        let mut called = [
            "std::vec::new<u32>",
            "std::vec::Vec<u32>::push",
            "std::vec::Vec<u32>::make_room",
        ]
        .iter()
        .filter_map(|name| self.functions.get(name));
        let bundled = called.all(|f| {
            let path = f.span.file_name("");
            crate::loader::read_module(std::path::Path::new(&path))
                .is_ok_and(|text| text == include_str!("../../std/vec.snru"))
        });
        if !bundled {
            return Err(refuse(
                at,
                "a map needs the `std::vec` that comes with the compiler",
                "remove your copy, or use a `Buffer<u32>`",
            ));
        }
        Ok(())
    }

    pub(super) fn charge(&mut self, cost: usize, at: Span) -> Result<(), String> {
        self.budget = self.budget.checked_sub(cost).ok_or_else(|| {
            refuse(
                at,
                format!("the map expands to more than {LIMIT} operations"),
                "call fewer functions, since each call is written out",
            )
        })?;
        Ok(())
    }

    fn push(&mut self, op: Op, bounds: Bounds, line: usize) -> usize {
        self.values.push(Value { op, bounds, line });
        self.values.len() - 1
    }

    /// `min` or `max`. Each end of the result is that of one operand, which is
    /// tighter than what a `Select` of the two can promise.
    fn extreme(&mut self, least: bool, i: usize, j: usize, line: usize) -> usize {
        let ((a, b), (c, d)) = (self.values[i].bounds, self.values[j].bounds);
        if least {
            self.push(Op::Min(i, j), (a.min(c), b.min(d)), line)
        } else {
            self.push(Op::Max(i, j), (a.max(c), b.max(d)), line)
        }
    }

    /// `a < b ? yes : no`, as `min` or `max` where that is what it computes.
    fn select(&mut self, a: usize, b: usize, yes: usize, no: usize, line: usize) -> usize {
        let same = |i: usize, j: usize| {
            i == j || matches!((self.values[i].op, self.values[j].op), (Op::Const(m), Op::Const(n)) if m == n)
        };
        if same(yes, a) && same(no, b) {
            return self.extreme(true, a, b, line);
        }
        if same(yes, b) && same(no, a) {
            return self.extreme(false, a, b, line);
        }
        let (x, y) = self.values[yes].bounds;
        let (z, w) = self.values[no].bounds;
        self.push(Op::Select(a, b, yes, no), (x.min(z), y.max(w)), line)
    }

    /// Why `range` has no interval for an operation.
    fn partial(&self, at: Span, op: BinOp, (a, b): Bounds, (c, d): Bounds) -> String {
        use BinOp::*;
        let sign = symbol(op);
        let (what, fix) = match op {
            Div | Rem => (
                format!("`{sign}` may divide by 0, with a divisor in {c}..={d}"),
                "bound the divisor, such as `max(d, 1)`",
            ),
            Shl | Shr if d > 31 => (
                format!("`{sign}` may shift by more than 31, with a count in {c}..={d}"),
                "bound the count, such as `n & 31` or `min(n, 31)`",
            ),
            Sub => (
                format!("`-` may leave `u32`, with operands in {a}..={b} and {c}..={d}"),
                "bound the operands, such as `max(x, N) - N` or `N - min(x, N)`",
            ),
            _ => (
                format!("`{sign}` may leave `u32`, with operands in {a}..={b} and {c}..={d}"),
                "bound the operands, such as `x & 255` or `min(x, N)`",
            ),
        };
        if self.arms > 0 {
            let fix = format!("{fix}, inside the arm");
            return refuse(at, format!("{what}, and both arms of an `if` are always evaluated"), fix);
        }
        refuse(at, what, fix)
    }

    pub(super) fn lower(&mut self, e: &'a Expr, env: &Env<'a>) -> Result<usize, String> {
        use BinOp::*;
        self.charge(1, e.span)?;
        let line = e.span.line;
        Ok(match &e.kind {
            ExprKind::Var(name) => {
                return env.scalars.get(name).copied().ok_or_else(|| {
                    refuse(
                        e.span,
                        format!("`{name}` is not a `u32` of this map"),
                        "use a parameter, a local `u32` or a literal",
                    )
                });
            }
            ExprKind::Int(n) => match u32::try_from(*n) {
                Ok(v) => self.push(Op::Const(v), (v, v), line),
                Err(_) => return Err(too_large(e.span, n)),
            },
            ExprKind::Big(n) => return Err(too_large(e.span, n)),
            // Reprove each wrapped expression over the input interval instead
            // of relying on a check removed by a previous compiler pass.
            ExprKind::Check(x, Type::U32) => return self.lower(x, env),
            // Everything here is a `u32` already, and a literal fits or is refused.
            ExprKind::Cast(x, Type::U32) => return self.lower(x, env),
            ExprKind::Cast(x, _) if e.byte().is_some() => return self.lower(x, env),
            ExprKind::Value(b) => return self.block(b, &mut env.clone(), End::Give),
            ExprKind::Index(base,at) => return env.read(base,at,true),
            ExprKind::Call(name,args) if name=="buffer_get" && args.len()==2 => return env.read(&args[0],&args[1],false),
            // How the checker writes the call of a closure that has the name of a function.
            ExprKind::CallValue(f, args) => match &f.kind {
                ExprKind::Var(name) => return env.call(self, name, args, e.span).unwrap_or_else(|| Err(not_a_value(e))),
                _ => return Err(not_a_value(e)),
            },
            ExprKind::Call(name, args) => {
                if let Some(result)=env.call(self,name,args,e.span) {return result;}
                // A closure or a function of the program comes before the builtin.
                match (self.functions.get(name.as_str()).copied(), name.as_str(), args.as_slice()) {
                    (Some(f), ..) => {
                        let inputs = args.iter().map(|arg| self.lower(arg, env))
                            .collect::<Result<Vec<_>,_>>()?;
                        return self.inline(f, &inputs, e.span);
                    }
                    (None, "min" | "max", [x, y]) => {
                        let i = self.lower(x, env)?;
                        let j = self.lower(y, env)?;
                        self.extreme(name == "min", i, j, line)
                    }
                    _ => return Err(refuse(
                        e.span,
                        format!("a map cannot call `{name}`"),
                        "call only `min`, `max`, and functions and closures over `u32`",
                    )),
                }
            }
            ExprKind::Binary(op, x, y) if !matches!(op, Lt | Le | Gt | Ge | Eq | Ne | And | Or) => {
                let i = self.lower(x, env)?;
                let j = self.lower(y, env)?;
                let a = self.values[i].bounds;
                let b = self.values[j].bounds;
                let bounds = range(*op, a, b).ok_or_else(|| self.partial(e.span, *op, a, b))?;
                self.push(Op::Binary(*op, i, j), bounds, line)
            }
            _ => return Err(not_a_value(e)),
        })
    }

    pub fn append(&mut self, f: &'a FnDecl, zip: bool) -> Result<(), String> {
        let mut inputs = vec![self.result];
        if zip {
            self.push(Op::Right, (0, u32::MAX), 0);
            inputs.push(1);
        }
        self.result = self.inline(f, &inputs, f.span)?;
        Ok(())
    }

    fn inline(&mut self, f: &'a FnDecl, inputs: &[usize], at: Span) -> Result<usize, String> {
        let split = Split::detect(f);
        let name = &f.name;
        let (what, fix) = if f.is_extern {
            (format!("a map cannot call the extern function `{name}`"), "call a Saanru function over `u32`")
        } else if f.ret != Type::U32
            || f.params.iter().any(|(_, t)| *t != Type::U32)
            || !f.type_params.is_empty()
        {
            (
                format!("`{name}` takes or returns another type than `u32`"),
                "use `u32` for every parameter and for the result",
            )
        } else if f.params.len() != inputs.len() {
            (
                format!("`{name}` takes {} instead of {} parameters", f.params.len(), inputs.len()),
                match inputs.len() {
                    1 => "give it one parameter, or two as the first function of `--op zip`",
                    _ => "give it two parameters, or leave out `--op zip`",
                },
            )
        } else if !f.requires.is_empty() || (!f.ensures.is_empty() && split.is_none()) {
            (
                format!("`{name}` has a contract"),
                "use a function without `requires` and `ensures`",
            )
        } else if let Some(split) = split {
            let arg = inputs[0];
            return Ok(self.push(Op::Split(split, arg), (0, self.values[arg].bounds.1), f.span.line));
        } else if self.active.contains(&name.as_str()) {
            (
                format!("`{name}` calls itself"),
                "write it as `if n <= K { return n & M; } return f(n / A) + f(n / B);` or without recursion",
            )
        } else if self.active.len() >= 32 {
            (
                format!("the call of `{name}` is inside 32 other calls"),
                "merge some of these functions",
            )
        } else {
            self.active.push(name);
            let env = f
                .params
                .iter()
                .zip(inputs)
                .map(|((n, _), v)| (n.clone(), *v))
                .collect();
            let result = self.block(&f.body, &mut Env::new(env), End::Return);
            self.active.pop();
            return result;
        };
        Err(refuse(at, what, fix))
    }

    pub(super) fn block(
        &mut self,
        body: &'a Block,
        env: &mut Env<'a>,
        end: End,
    ) -> Result<usize, String> {
        if end == End::Give {
            env.protect();
        }
        let Some((last, before)) = body.stmts.split_last() else {
            return Err(refuse(body.span, "this block has no value", "end it with a `u32`"));
        };
        for (i, s) in before.iter().enumerate() {
            if env.statement(self, s)? {
                continue;
            }
            match &s.kind {
                StmtKind::Let {
                    name,
                    mutable: false,
                    ty,
                    init,
                } if ty.as_ref() == Some(&Type::U32) => {
                    let v = self.lower(init, env)?;
                    env.scalars.insert(name.clone(), v);
                }
                _ => return Err(unsupported(s, &body.stmts[i + 1..], end)),
            }
        }
        match (&last.kind, end) {
            (StmtKind::Return(Some(e)), End::Return) | (StmtKind::Give(e), End::Give) => {
                self.lower(e, env)
            }
            (StmtKind::Block(inner), _) => self.block(inner, env, end),
            (
                StmtKind::If {
                    cond,
                    then_block,
                    else_block: Some(other),
                },
                _,
            ) => {
                let (op, l, r) = comparison(cond)?;
                let a = self.lower(l, env)?;
                let b = self.lower(r, env)?;
                // Both arms must be independently pure and total even when predicated.
                self.arms += 1;
                let yes = self.block(then_block, &mut env.clone(), end)?;
                let no = self.block(other, env, end)?;
                self.arms -= 1;
                let line = last.span.line;
                Ok(match op {
                    BinOp::Lt => self.select(a, b, yes, no, line),
                    BinOp::Gt => self.select(b, a, yes, no, line),
                    BinOp::Le => self.select(b, a, no, yes, line),
                    BinOp::Ge => self.select(a, b, no, yes, line),
                    _ => {
                        let (yes, no) = if op == BinOp::Eq { (yes, no) } else { (no, yes) };
                        let rest = self.select(b, a, no, yes, line);
                        self.select(a, b, no, rest, line)
                    }
                })
            }
            _ => Err(unsupported(last, &[], end)),
        }
    }

    pub fn evaluate(&self, x: u32, right: u32) -> u32 {
        let mut v: Vec<u32> = Vec::with_capacity(self.values.len());
        for item in &self.values {
            let n = match item.op {
                Op::Input => x,
                Op::Right => right,
                Op::Const(k) => k,
                Op::Split(s, i) => s.eval(v[i]),
                Op::Select(a, b, y, n) => {
                    if v[a] < v[b] {
                        v[y]
                    } else {
                        v[n]
                    }
                }
                Op::Min(i, j) => v[i].min(v[j]),
                Op::Max(i, j) => v[i].max(v[j]),
                Op::Binary(op, i, j) => {
                    let (a, b) = (v[i], v[j]);
                    use BinOp::*;
                    match op {
                        Add => a + b,
                        Sub => a - b,
                        Mul => a * b,
                        Div => a / b,
                        Rem => a % b,
                        BitAnd => a & b,
                        BitOr => a | b,
                        BitXor => a ^ b,
                        Shr => a >> b,
                        Shl => a << b,
                        _ => unreachable!(),
                    }
                }
            };
            v.push(n);
        }
        v[self.result]
    }

    pub fn body(&self) -> String {
        let mut code = String::new();
        for (k, value) in self.values.iter().enumerate().skip(1) {
            let rhs = match value.op {
                Op::Right => continue,
                Op::Split(s, i) => {
                    code.push_str(&s.emit(&format!("v{i}"), &format!("v{k}")));
                    continue;
                }
                Op::Select(a, b, y, n) => format!("v{a} < v{b} ? v{y} : v{n}"),
                Op::Min(i, j) => format!("v{i} < v{j} ? v{i} : v{j}"),
                Op::Max(i, j) => format!("v{i} < v{j} ? v{j} : v{i}"),
                Op::Const(n) => format!("{n}u"),
                Op::Binary(op, i, j) => format!("v{i} {} v{j}", symbol(op)),
                _ => unreachable!(),
            };
            writeln!(code, "    const unsigned int v{k} = {rhs};").unwrap();
        }
        writeln!(code, "    return v{};", self.result).unwrap();
        code
    }

    pub fn describe(&self) -> String {
        self.values
            .iter()
            .enumerate()
            .map(|(id, v)| {
                let op = match v.op {
                    Op::Right => r#""right""#.to_string(),
                    Op::Input => "\"input\"".to_string(),
                    Op::Split(s, i) => format!(
                        r#""split","args":[{i},{},{},{},{}],"join":"{}""#,
                        s.cutoff, s.mask, s.a, s.b, s.join
                    ),
                    Op::Select(a, b, y, n) => format!(r#""select_lt","args":[{a},{b},{y},{n}]"#),
                    Op::Min(i, j) => format!(r#""min","args":[{i},{j}]"#),
                    Op::Max(i, j) => format!(r#""max","args":[{i},{j}]"#),
                    Op::Const(n) => format!("\"const\",\"value\":{n}"),
                    Op::Binary(o, i, j) => format!("\"{}\",\"args\":[{i},{j}]", symbol(o)),
                };
                format!(
                    r#"{{"id":{id},"op":{op},"line":{},"min":{},"max":{}}}"#,
                    v.line, v.bounds.0, v.bounds.1
                )
            })
            .collect::<Vec<_>>()
            .join(",")
    }
    pub fn single_split(&self) -> Option<Split> {
        if self.values.len() == 2 && self.result == 1 {
            if let Op::Split(split, 0) = self.values[1].op {
                return Some(split);
            }
        }
        None
    }

    pub fn result(&self) -> usize {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn intervals_cover_small_inputs() {
        use BinOp::*;
        for a in 0..12u32 {
            for b in 0..12u32 {
                for (op, v) in [
                    (Add, a + b),
                    (Mul, a * b),
                    (BitOr, a | b),
                    (BitAnd, a & b),
                    (BitXor, a ^ b),
                    (Shl, a << b),
                    (Shr, a >> b),
                ] {
                    let (lo, hi) = range(op, (a / 2, a), (b / 2, b)).unwrap();
                    assert!((lo..=hi).contains(&v));
                }
            }
        }
        assert!(range(Add, (0, u32::MAX), (1, 1)).is_none());
        assert!(range(Shl, (0, u32::MAX), (1, 1)).is_none());
        assert!(range(Div, (0, 10), (0, 3)).is_none());
    }

    #[test]
    fn min_and_max_have_exact_bounds() {
        let program = crate::ast::Program::default();
        let mut core = Core::new(&program);
        let all = (0..6u32).flat_map(|a| (a..6).map(move |b| (a, b)));
        for (x, y) in all.clone().flat_map(|x| all.clone().map(move |y| (x, y))) {
            let i = core.push(Op::Input, x, 1);
            let j = core.push(Op::Input, y, 1);
            for (least, of) in [(true, u32::min as fn(u32, u32) -> u32), (false, u32::max)] {
                let k = core.extreme(least, i, j, 1);
                let results = || (x.0..=x.1).flat_map(|a| (y.0..=y.1).map(move |b| of(a, b)));
                let exact = (results().min().unwrap(), results().max().unwrap());
                assert_eq!(core.values[k].bounds, exact, "{x:?} {y:?} {least}");
            }
        }
    }
}
