//! Straight-line, single-assignment map core. Reject any expression whose
//! evaluation could observe another lane, perform IO, or fail on any input.
use crate::ast::{BinOp, Expr, ExprKind, FnDecl, StmtKind, Type};
use std::collections::HashMap;
use std::fmt::Write;

type Bounds = (u32, u32);

#[derive(Clone, Copy)]
enum Op {
    Input,
    Right,
    Const(u32),
    Binary(BinOp, usize, usize),
}

#[derive(Clone, Copy)]
struct Value {
    op: Op,
    bounds: Bounds,
    line: usize,
}

pub(super) struct Core {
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

impl Core {
    pub fn new() -> Self {
        Self {
            values: vec![Value {
                op: Op::Input,
                bounds: (0, u32::MAX),
                line: 0,
            }],
            result: 0,
        }
    }

    fn lower(&mut self, e: &Expr, env: &HashMap<String, usize>) -> Result<usize, String> {
        let line = e.span.line;
        let (op, bounds) = match &e.kind {
            ExprKind::Var(name) => {
                return env.get(name).copied().ok_or_else(|| {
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

    pub fn append(&mut self, f: &FnDecl, zip: bool) -> Result<(), String> {
        let arity = if zip { 2 } else { 1 };
        if f.is_extern
            || f.params.len() != arity
            || f.params.iter().any(|(_, t)| *t != Type::U32)
            || f.ret != Type::U32
            || !f.requires.is_empty()
            || !f.ensures.is_empty()
        {
            return Err(format!(
                "{} must be a defined fn({}) -> u32 without boundary contracts",
                f.name,
                if zip { "u32, u32" } else { "u32" }
            ));
        }
        let mut env = HashMap::from([(f.params[0].0.clone(), self.result)]);
        if zip {
            self.values.push(Value {
                op: Op::Right,
                bounds: (0, u32::MAX),
                line: 0,
            });
            env.insert(f.params[1].0.clone(), 1);
        }
        for (i, s) in f.body.stmts.iter().enumerate() {
            match &s.kind {
                StmtKind::Let {
                    name,
                    mutable: false,
                    ty,
                    init,
                } if ty.as_ref() == Some(&Type::U32) => {
                    let v = self.lower(init, &env)?;
                    env.insert(name.clone(), v);
                }
                StmtKind::Return(Some(e)) if i + 1 == f.body.stmts.len() => {
                    self.result = self.lower(e, &env)?;
                    return Ok(());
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
