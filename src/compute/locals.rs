//! Non-escaping, fixed-size per-lane storage. Every read resolves to a
//! previously checked scalar value. No device pointer can cross a call.
use super::core::Core;
use crate::ast::{ClosureExpr, Expr, ExprKind as E, StmtKind as S, Type};
use std::collections::HashMap;

const LIMIT: usize = 256;

#[derive(Clone)]
struct Slots {
    vector: bool,
    values: Vec<usize>,
}

#[derive(Clone, Default)]
pub(super) struct Env<'a> {
    pub scalars: HashMap<String, usize>,
    slots: HashMap<String, Slots>,
    closures: HashMap<String, (&'a ClosureExpr, HashMap<String, usize>)>,
}

fn local(e: &Expr) -> Result<&str, String> {
    match &e.kind {
        E::Var(n) => Ok(n),
        _ => Err("expected a local collection".into()),
    }
}

fn index(e: &Expr) -> Result<usize, String> {
    if let E::Int(n) = e.kind {
        if (0..=LIMIT as i64).contains(&n) {
            return Ok(n as usize);
        }
    }
    Err(format!(
        "line {}: local storage needs a literal in 0..={LIMIT}",
        e.span.line
    ))
}

impl<'a> Env<'a> {
    pub fn new(scalars: HashMap<String, usize>) -> Self {
        Self {
            scalars,
            ..Self::default()
        }
    }

    pub fn read(&self, base: &Expr, at: &Expr, vector: bool) -> Result<usize, String> {
        let name = local(base)?;
        let i = index(at)?;
        self.slots
            .get(name)
            .filter(|s| s.vector == vector)
            .and_then(|s| s.values.get(i))
            .copied()
            .ok_or_else(|| format!("line {}: no initialized element {name}[{i}]", at.span.line))
    }

    pub fn call(
        &self,
        core: &mut Core<'a>,
        name: &str,
        args: &'a [Expr],
    ) -> Option<Result<usize, String>> {
        let (cl, captured) = self.closures.get(name)?;
        Some((|| {
            if cl.params.len() != args.len() {
                return Err("closure arity mismatch".into());
            }
            let mut nested = Env::new(captured.clone());
            for ((n, _), arg) in cl.params.iter().zip(args) {
                nested.scalars.insert(n.clone(), core.lower(arg, self)?);
            }
            core.block(&cl.body, &mut nested)
        })())
    }

    pub fn statement(&mut self, core: &mut Core<'a>, stmt: &'a S) -> Result<bool, String> {
        match stmt {
            S::Let {
                name,
                ty,
                mutable,
                init,
            } => {
                if self.slots.contains_key(name)
                    || self.closures.contains_key(name)
                    || self.scalars.contains_key(name)
                {
                    return Err(format!("shadowed local {name} in map"));
                }
                match &init.kind {
                    E::Closure(cl)
                        if !mutable
                            && cl.ret == Type::U32
                            && cl.params.iter().all(|(_, t)| *t == Type::U32) =>
                    {
                        // Reject captures of other callables rather than resolving
                        // a shadowed name as an unrelated global function.
                        if !self.closures.is_empty() || !self.slots.is_empty() {
                            return Err("map closures may capture only scalar bindings".into());
                        }
                        self.closures
                            .insert(name.clone(), (cl, self.scalars.clone()));
                    }
                    E::Call(fun, args)
                        if args.len() == 2
                            && (fun == "buffer_filled" || fun == "std::vec::new<u32>") =>
                    {
                        let vector = fun != "buffer_filled";
                        if vector {
                            core.check_vector()?;
                        } else if !matches!(ty,Some(Type::App(n,t)) if n=="Buffer" && t==&[Type::U32])
                        {
                            return Err("annotate local storage as Buffer<u32>".into());
                        }
                        let size = index(&args[0])?;
                        let seed = core.lower(&args[1], self)?;
                        core.charge(size)?;
                        let values = if vector { Vec::new() } else { vec![seed; size] };
                        self.slots.insert(name.clone(), Slots { vector, values });
                    }
                    _ => return Ok(false),
                }
            }
            S::Expr(e) => match &e.kind {
                E::Call(n, args) if n == "buffer_set" && args.len() == 3 => {
                    let name = local(&args[0])?;
                    let i = index(&args[1])?;
                    let value = core.lower(&args[2], self)?;
                    let slot = self
                        .slots
                        .get_mut(name)
                        .filter(|s| !s.vector)
                        .and_then(|s| s.values.get_mut(i))
                        .ok_or("local buffer write out of range")?;
                    *slot = value;
                }
                E::MethodCall(base, n, args) if n == "push" && args.len() == 1 => {
                    let value = core.lower(&args[0], self)?;
                    let slots = self
                        .slots
                        .get_mut(local(base)?)
                        .filter(|s| s.vector)
                        .ok_or("expected local Vec<u32>")?;
                    if slots.values.len() >= LIMIT {
                        return Err("local vector exceeds 256 elements".into());
                    }
                    slots.values.push(value);
                }
                _ => return Ok(false),
            },
            _ => return Ok(false),
        }
        Ok(true)
    }
}
