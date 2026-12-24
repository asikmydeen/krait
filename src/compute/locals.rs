//! Non-escaping, fixed-size per-lane storage. Every read resolves to a
//! previously checked scalar value. No device pointer can cross a call.
use super::core::{refuse, Core, End};
use crate::ast::{ClosureExpr, Expr, ExprKind as E, Span, Stmt, StmtKind as S, Type};
use std::collections::HashMap;

const LIMIT: usize = 256;

#[derive(Clone)]
struct Slots {
    vector: bool,
    /// Declared outside the value arm that is being lowered. Its clone of these
    /// slots is dropped at the end of the arm, and a write with it.
    outer: bool,
    values: Vec<usize>,
}

#[derive(Clone, Default)]
pub(super) struct Env<'a> {
    pub scalars: HashMap<String, usize>,
    slots: HashMap<String, Slots>,
    closures: HashMap<String, (&'a ClosureExpr, HashMap<String, usize>)>,
}

fn literal(e: &Expr, what: &str, fix: &str) -> Result<usize, String> {
    match e.kind {
        E::Int(n) if (0..=LIMIT as i64).contains(&n) => Ok(n as usize),
        _ => Err(refuse(e.span, format!("{what} has to be a literal in 0..={LIMIT}"), fix)),
    }
}

fn index(e: &Expr) -> Result<usize, String> {
    literal(e, "the index", "write the number, and choose between elements with `if`")
}

impl<'a> Env<'a> {
    pub fn new(scalars: HashMap<String, usize>) -> Self {
        Self {
            scalars,
            ..Self::default()
        }
    }

    /// Enters a value arm: what is declared so far can only be read.
    pub fn protect(&mut self) {
        self.slots.values_mut().for_each(|s| s.outer = true);
    }

    /// The local collection an expression names.
    fn collection<'e>(&self, base: &'e Expr, vector: bool) -> Result<(&'e str, &Slots), String> {
        let (kind, create) = if vector {
            ("Vec<u32>", "std::vec::new(n, value)")
        } else {
            ("Buffer<u32>", "buffer_filled(n, value)")
        };
        let fix = format!("create it in this function with `{create}`");
        let E::Var(name) = &base.kind else {
            return Err(refuse(base.span, format!("this is not the name of a local `{kind}`"), fix));
        };
        match self.slots.get(name).filter(|s| s.vector == vector) {
            Some(slots) => Ok((name, slots)),
            None => Err(refuse(base.span, format!("`{name}` is not a local `{kind}`"), fix)),
        }
    }

    pub fn read(&self, base: &Expr, at: &Expr, vector: bool) -> Result<usize, String> {
        let (name, slots) = self.collection(base, vector)?;
        let i = index(at)?;
        slots.values.get(i).copied().ok_or_else(|| past_end(at.span, name, i, slots))
    }

    /// Checks that a statement may write to a collection, and returns its name.
    fn writable<'e>(&self, base: &'e Expr, vector: bool) -> Result<&'e str, String> {
        let (name, slots) = self.collection(base, vector)?;
        if slots.outer {
            return Err(refuse(
                base.span,
                format!("an `if` or block used as a value cannot write to `{name}`, which is declared outside it"),
                "give the new element as the value and write it afterwards, or declare the collection inside",
            ));
        }
        Ok(name)
    }

    pub fn call(
        &self,
        core: &mut Core<'a>,
        name: &str,
        args: &'a [Expr],
        at: Span,
    ) -> Option<Result<usize, String>> {
        let (cl, captured) = self.closures.get(name)?;
        Some((|| {
            if cl.params.len() != args.len() {
                return Err(refuse(
                    at,
                    format!("closure `{name}` has {} parameters", cl.params.len()),
                    "give it one argument for each",
                ));
            }
            let mut nested = Env::new(captured.clone());
            for ((n, _), arg) in cl.params.iter().zip(args) {
                nested.scalars.insert(n.clone(), core.lower(arg, self)?);
            }
            core.block(&cl.body, &mut nested, End::Return)
        })())
    }

    pub fn statement(&mut self, core: &mut Core<'a>, stmt: &'a Stmt) -> Result<bool, String> {
        let at = stmt.span;
        match &stmt.kind {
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
                    return Err(refuse(at, format!("`{name}` is declared twice"), "give the second one another name"));
                }
                match &init.kind {
                    E::Closure(cl) => {
                        if *mutable {
                            return Err(refuse(at, format!("closure `{name}` cannot be `mut`"), format!("write `let {name} = ...`")));
                        }
                        if cl.ret != Type::U32 || cl.params.iter().any(|(_, t)| *t != Type::U32) {
                            return Err(refuse(
                                at,
                                format!("closure `{name}` takes or returns another type than `u32`"),
                                "use `u32` for every parameter and for the result",
                            ));
                        }
                        // Reject captures of other callables rather than resolving
                        // a shadowed name as an unrelated global function.
                        if !self.closures.is_empty() || !self.slots.is_empty() {
                            return Err(refuse(
                                at,
                                format!("closure `{name}` follows another closure or a local collection"),
                                "declare it before them, or make it a function",
                            ));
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
                            core.check_vector(at)?;
                        } else if !matches!(ty,Some(Type::App(n,t)) if n=="Buffer" && t==&[Type::U32])
                        {
                            return Err(refuse(
                                at,
                                format!("`{name}` has no type `Buffer<u32>`"),
                                format!("write `let mut {name}: Buffer<u32> = ...`"),
                            ));
                        }
                        let size = literal(&args[0], "the size", "write the number")?;
                        let seed = core.lower(&args[1], self)?;
                        core.charge(size, at)?;
                        let values = if vector { Vec::new() } else { vec![seed; size] };
                        self.slots.insert(name.clone(), Slots { vector, outer: false, values });
                    }
                    _ => return Ok(false),
                }
            }
            S::Expr(e) => match &e.kind {
                E::Call(n, args) if n == "buffer_set" && args.len() == 3 => {
                    let name = self.writable(&args[0], false)?;
                    let i = index(&args[1])?;
                    let value = core.lower(&args[2], self)?;
                    if let Some(slots) = self.slots.get_mut(name) {
                        match slots.values.get_mut(i) {
                            Some(slot) => *slot = value,
                            None => return Err(past_end(args[1].span, name, i, slots)),
                        }
                    }
                }
                E::MethodCall(base, n, args) if n == "push" && args.len() == 1 => {
                    let name = self.writable(base, true)?;
                    let value = core.lower(&args[0], self)?;
                    if let Some(slots) = self.slots.get_mut(name) {
                        if slots.values.len() >= LIMIT {
                            return Err(refuse(
                                at,
                                format!("`{name}` would hold more than {LIMIT} elements"),
                                "push fewer",
                            ));
                        }
                        slots.values.push(value);
                    }
                }
                _ => return Ok(false),
            },
            _ => return Ok(false),
        }
        Ok(true)
    }
}

fn past_end(at: Span, name: &str, i: usize, slots: &Slots) -> String {
    let fix = if slots.vector { "`push` the element first" } else { "create it with more elements" };
    refuse(at, format!("element {i} is past the end of `{name}`, which holds {} here", slots.values.len()), fix)
}
