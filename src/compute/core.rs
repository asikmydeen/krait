//! Straight-line, single-assignment map core. Reject any expression whose
//! evaluation could observe another lane, perform IO, or fail on any input.
use super::locals::Env;
use crate::ast::{BinOp, Expr, ExprKind, FnDecl, StmtKind, Type};
use crate::split::Split;
use std::collections::HashMap;
use std::fmt::Write;

type Bounds = (u32, u32);

#[derive(Clone, Copy)]
enum Op {
    Input,
    Right,
    Const(u32),
    Binary(BinOp, usize, usize),
    Split(Split, usize),
    Select(usize, usize, usize, usize),
}

#[derive(Clone, Copy)]
struct Value {
    op: Op,
    bounds: Bounds,
    line: usize,
}

pub(super) struct Core<'a> {
    functions: HashMap<&'a str, &'a FnDecl>,
    active: Vec<&'a str>,
    budget: usize,
    values: Vec<Value>,
    result: usize,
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
            budget: 16384,
            values: vec![Value {
                op: Op::Input,
                bounds: (0, u32::MAX),
                line: 0,
            }],
            result: 0,
        }
    }

    pub(super) fn check_vector(&self) -> Result<(), String> {
        // Never optimize a user-supplied replacement of std::vec.
        for name in [
            "std::vec::new<u32>",
            "std::vec::Vec<u32>::push",
            "std::vec::Vec<u32>::grow",
        ] {
            let f = self
                .functions
                .get(name)
                .ok_or("missing standard vector implementation")?;
            let path = f.span.file_name("");
            if crate::loader::read_module(std::path::Path::new(&path))
                .as_deref()
                .ok()
                != Some(include_str!("../../std/vec.kr"))
            {
                return Err("only the bundled std::vec implementation can be scalarized".into());
            }
        }
        Ok(())
    }

    pub(super) fn charge(&mut self, cost: usize) -> Result<(), String> {
        self.budget = self
            .budget
            .checked_sub(cost)
            .ok_or("map expansion limit exceeded")?;
        Ok(())
    }

    pub(super) fn lower(&mut self, e: &'a Expr, env: &Env<'a>) -> Result<usize, String> {
        self.budget = self
            .budget
            .checked_sub(1)
            .ok_or("map expansion limit exceeded")?;
        let line = e.span.line;
        let (op, bounds) = match &e.kind {
            ExprKind::Var(name) => {
                return env.scalars.get(name).copied().ok_or_else(|| {
                    format!("line {line}: {name} is outside the map")
                });
            }
            ExprKind::Int(n) => {
                let v = u32::try_from(*n)
                    .map_err(|_| format!("line {line}: constant outside u32"))?;
                (Op::Const(v), (v, v))
            }
            // Reprove each wrapped expression over the input interval instead
            // of relying on a check removed by a previous compiler pass.
            ExprKind::Check(x, Type::U32) => return self.lower(x, env),
            ExprKind::Index(base,at) => return env.read(base,at,true),
            ExprKind::Call(name,args) if name=="buffer_get" && args.len()==2 => return env.read(&args[0],&args[1],false),
            ExprKind::Call(name, args) => {
                if let Some(result)=env.call(self,name,args) {return result;}
                let f = *self.functions.get(name.as_str())
                    .ok_or_else(|| format!("unsupported call {name}"))?;
                let inputs = args.iter().map(|arg| self.lower(arg, env))
                    .collect::<Result<Vec<_>,_>>()?;
                return self.inline(f, &inputs);
            }
            ExprKind::Binary(op, x, y) => {
                let i = self.lower(x, env)?;
                let j = self.lower(y, env)?;
                let a = self.values[i].bounds;
                let b = self.values[j].bounds;
                let bounds = range(*op, a, b).ok_or_else(|| {
                    format!("line {line}: cannot establish a total u32 operation for {a:?} {op:?} {b:?}")
                })?;
                (Op::Binary(*op, i, j), bounds)
            }
            _ => return Err(format!(
                "line {line}: only local u32 values, literals and total integer operations are allowed"
            )),
        };
        self.values.push(Value { op, bounds, line });
        Ok(self.values.len() - 1)
    }

    pub fn append(&mut self, f: &'a FnDecl, zip: bool) -> Result<(), String> {
        let mut inputs = vec![self.result];
        if zip {
            self.values.push(Value {
                op: Op::Right,
                bounds: (0, u32::MAX),
                line: 0,
            });
            inputs.push(1);
        }
        self.result = self.inline(f, &inputs)?;
        Ok(())
    }

    fn inline(&mut self, f: &'a FnDecl, inputs: &[usize]) -> Result<usize, String> {
        if f.is_extern
            || f.params.len() != inputs.len()
            || f.params.iter().any(|(_, t)| *t != Type::U32)
            || f.ret != Type::U32
            || !f.requires.is_empty()
            || (!f.ensures.is_empty() && Split::detect(f).is_none())
            || !f.type_params.is_empty()
        {
            return Err(format!(
                "{} needs {} u32 parameters and a u32 return without contracts or externs",
                f.name,
                inputs.len()
            ));
        }
        if let Some(split) = Split::detect(f) {
            let arg = inputs[0];
            self.values.push(Value {
                op: Op::Split(split, arg),
                bounds: (0, self.values[arg].bounds.1),
                line: f.span.line,
            });
            return Ok(self.values.len() - 1);
        }
        if self.active.len() >= 32 || self.active.contains(&f.name.as_str()) {
            return Err(format!("unsupported recursion or call depth in {}", f.name));
        }
        self.active.push(&f.name);
        let env = f
            .params
            .iter()
            .zip(inputs)
            .map(|((n, _), v)| (n.clone(), *v))
            .collect();
        let result = self.block(&f.body, &mut Env::new(env));
        self.active.pop();
        result
    }

    pub(super) fn block(
        &mut self,
        body: &'a crate::ast::Block,
        env: &mut Env<'a>,
    ) -> Result<usize, String> {
        for (i, s) in body.stmts.iter().enumerate() {
            if env.statement(self, &s.kind)? {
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
                StmtKind::Return(Some(e)) if i + 1 == body.stmts.len() => {
                    return self.lower(e, env);
                }
                StmtKind::If {
                    cond,
                    then_block,
                    else_block: Some(other),
                } if i + 1 == body.stmts.len() => {
                    let ExprKind::Binary(BinOp::Lt, l, r) = &cond.kind else {
                        return Err("map branch requires u32 less-than".into());
                    };
                    let a = self.lower(l, env)?;
                    let b = self.lower(r, env)?;
                    // Both arms must be independently pure and total even when predicated.
                    let yes = self.block(then_block, &mut env.clone())?;
                    let no = self.block(other, env)?;
                    let (x, y) = self.values[yes].bounds;
                    let (z, w) = self.values[no].bounds;
                    self.values.push(Value {
                        op: Op::Select(a, b, yes, no),
                        bounds: (x.min(z), y.max(w)),
                        line: s.span.line,
                    });
                    return Ok(self.values.len() - 1);
                }
                _ => {
                    return Err(format!(
                    "line {}: expected an immutable, explicitly typed u32 binding or final return",
                    s.span.line
                ))
                }
            }
        }
        Err("missing map result".into())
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
}
