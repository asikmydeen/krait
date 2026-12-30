//! Which functions a proof may take for mathematical ones.
//!
//! `proof.rs` replaces a call `f(x)` by the value of the body of `f`. That is right
//! only if such a value exists for every `x` and is always the same one: the function
//! has no effects, reads nothing but its arguments, works on values that nothing else
//! can change, and its recursion ends. What this file accepts is trusted.
//!
//! Numbers have no limits here. A run of the function gives the same value or stops
//! with an overflow, so what is shown holds whenever the run comes to an end.

use crate::ast::{BinOp, Block, Expr, ExprKind as E, FnDecl, Pattern, Stmt, StmtKind as S, Type, UnOp};
use crate::laws::assigns;
use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

type Structs = HashMap<String, Vec<(String, Type)>>;
type Enums = HashMap<String, Vec<(String, Vec<Type>)>>;
type Fns<'a> = HashMap<String, &'a FnDecl>;

/// Whether a `t` is made of integers, `bool`s, tuples, structs and enums only.
pub fn is_plain(t: &Type, structs: &Structs, enums: &Enums) -> bool {
    fn walk<'t>(t: &'t Type, structs: &'t Structs, enums: &'t Enums, seen: &mut Vec<&'t str>) -> bool {
        match t {
            Type::Bool | Type::Unit => true,
            t if t.is_integer() => true,
            Type::Tuple(ts) => ts.iter().all(|t| walk(t, structs, enums, seen)),
            Type::Named(n) if seen.contains(&n.as_str()) => true,
            Type::Named(n) => {
                seen.push(n);
                match (enums.get(n), structs.get(n)) {
                    (Some(vs), _) => vs.iter().flat_map(|(_, p)| p).all(|t| walk(t, structs, enums, seen)),
                    (_, Some(fs)) => fs.iter().all(|(_, t)| walk(t, structs, enums, seen)),
                    _ => false,
                }
            }
            _ => false,
        }
    }
    walk(t, structs, enums, &mut Vec::new())
}

/// The fields of a variant, by its full name.
pub fn payload<'t>(name: &str, enums: &'t Enums) -> Option<&'t [Type]> {
    let (en, v) = name.rsplit_once("::")?;
    enums.get(en)?.iter().find(|(n, _)| n == v).map(|(_, p)| p.as_slice())
}

/// What contracts, invariants and asserts speak of besides numbers.
#[derive(Default)]
pub struct Logic {
    /// The functions that can be unfolded, of those in claims, and what those call.
    /// Empty for most programs.
    pub functions: HashSet<String>,
    /// Whether to follow structs, enums and tuples: a claim names one of the functions,
    /// or a field, or an arm of a `match` looks into a struct or a tuple.
    pub data: bool,
}

fn names_field(e: &Expr) -> bool {
    matches!(e.kind, E::Field(..)) || e.children().into_iter().any(names_field)
}

/// Whether a pattern names the parts of a struct or a tuple.
fn names_part(p: &Pattern) -> bool {
    matches!(p, Pattern::Struct { .. } | Pattern::Tuple(_)) || p.parts().into_iter().any(names_part)
}

/// Goes through all that a program claims.
pub fn logic(fns: &Fns, structs: &Structs, enums: &Enums) -> Logic {
    let (mut claims, mut parts): (Vec<&Expr>, bool) = (Vec::new(), false);
    for f in fns.values() {
        claims.extend(f.requires.iter().chain(&f.ensures));
        crate::proof::each_stmt(&f.body, &mut |s| match &s.kind {
            S::While { invariants, .. } => claims.extend(invariants),
            S::Expr(Expr { kind: E::Call(n, args), .. }) if n == "assert" => claims.extend(args),
            S::Match { arms, .. } => parts |= arms.iter().any(|a| names_part(&a.pattern)),
            _ => {}
        });
    }
    let mut todo = Vec::new();
    claims.iter().for_each(|e| calls(e, &mut todo));
    let functions = functions(todo, fns, structs, enums);
    Logic { data: parts || !functions.is_empty() || claims.into_iter().any(names_field), functions }
}

fn functions(mut todo: Vec<String>, fns: &Fns, structs: &Structs, enums: &Enums) -> HashSet<String> {
    let plain = |t: &Type| is_plain(if let Type::Ref(x, false) = t { x } else { t }, structs, enums);
    let mut graph: HashMap<String, HashSet<String>> = HashMap::new();
    while let Some(n) = todo.pop() {
        let Some(f) = fns.get(&n).filter(|_| !graph.contains_key(&n)) else { continue };
        let fine = !f.is_extern
            && !matches!(f.ret, Type::Ref(..) | Type::Unit)
            && plain(&f.ret)
            && f.params.iter().all(|(n, t)| plain(t) && !fns.contains_key(n))
            && block(&f.body, fns, enums);
        if fine {
            let mut list = Vec::new();
            calls_in(&f.body, &mut list);
            list.retain(|c| fns.contains_key(c));
            todo.extend(list.iter().cloned());
            graph.insert(n, list.into_iter().collect());
        }
    }
    // One that calls another kind of function is not one either.
    loop {
        let known: HashSet<String> = graph.keys().cloned().collect();
        let ends = |n: &String| {
            let group = crate::decreases::cycle(n, &graph);
            group.is_empty() || takes_apart(fns[n], &group, &|m| fns.get(m).copied(), &plain)
        };
        let bad: Vec<String> = known.iter().filter(|n| !graph[*n].is_subset(&known) || !ends(n)).cloned().collect();
        if bad.is_empty() {
            return known;
        }
        bad.iter().for_each(|n| {
            graph.remove(n);
        });
    }
}

fn calls(e: &Expr, out: &mut Vec<String>) {
    match &e.kind {
        E::Call(n, _) => out.push(n.clone()),
        E::Value(b) => calls_in(b, out),
        _ => {}
    }
    e.children().into_iter().for_each(|x| calls(x, out));
}

fn calls_in(b: &Block, out: &mut Vec<String>) {
    b.stmts.iter().for_each(|s| match &s.kind {
        S::Let { init: e, .. } | S::Return(Some(e)) | S::Give(e) => calls(e, out),
        S::If { cond, then_block, else_block } => {
            calls(cond, out);
            calls_in(then_block, out);
            else_block.iter().for_each(|b| calls_in(b, out));
        }
        S::Match { scrutinee, arms } => {
            calls(scrutinee, out);
            arms.iter().for_each(|a| calls_in(&a.body, out));
        }
        _ => {}
    });
}

/// Nothing in it changes a variable, has an effect, or gives a value that depends on
/// more than the variables.
fn block(b: &Block, fns: &Fns, enums: &Enums) -> bool {
    let expr = |e: &Expr| expr(e, fns, enums);
    b.stmts.iter().all(|s: &Stmt| match &s.kind {
        S::Let { name, init: e, .. } => !fns.contains_key(name) && expr(e),
        S::Return(Some(e)) | S::Give(e) => expr(e),
        S::If { cond, then_block, else_block } => {
            expr(cond) && block(then_block, fns, enums) && else_block.as_ref().is_none_or(|b| block(b, fns, enums))
        }
        S::Match { scrutinee, arms } => {
            expr(scrutinee)
                && arms.iter().all(|a| {
                    // One with a guard is no such block. `Kernel::arm` knows only these patterns.
                    a.pattern.binding_names().iter().all(|n| !fns.contains_key(n)) && a.pattern.is_flat() && block(&a.body, fns, enums)
                })
        }
        _ => false,
    })
}

fn expr(e: &Expr, fns: &Fns, enums: &Enums) -> bool {
    let fine = match &e.kind {
        E::Int(_) | E::Big(_) | E::Bool(_) | E::Var(_) | E::Field(..) | E::TupleLit(_) | E::StructLit(..) | E::Check(..) => true,
        E::Borrow(_, writes) => !writes,
        E::Unary(op, _) => matches!(op, UnOp::Neg | UnOp::Not),
        E::Binary(op, ..) => matches!(
            op,
            BinOp::Add | BinOp::Sub | BinOp::Mul | BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge | BinOp::Eq | BinOp::Ne | BinOp::And | BinOp::Or
        ),
        E::Call(n, _) => fns.contains_key(n) || payload(n, enums).is_some() || matches!(n.as_str(), "abs" | "min" | "max"),
        E::Value(b) => return block(b, fns, enums),
        _ => false,
    };
    fine && e.children().into_iter().all(|x| expr(x, fns, enums))
}

/// Whether the functions of this recursion hand down one value that gets
/// smaller. Each has a parameter for it, and every call from one to another
/// passes something from inside an enum in the argument the caller got, or
/// that argument itself, but the calls of the second kind never lead back to
/// where they began. Values are finite, nothing can put one inside itself,
/// and what a `match` binds is a copy, so that comes to an end.
pub fn takes_apart<'a>(
    f: &FnDecl,
    cycle: &HashSet<String>,
    function: &dyn Fn(&str) -> Option<&'a FnDecl>,
    data: &dyn Fn(&Type) -> bool,
) -> bool {
    if !cycle.contains(&f.name) {
        return false;
    }
    let mut group: Vec<&FnDecl> = cycle.iter().filter_map(|n| function(n)).collect();
    group.sort_by(|a, b| a.name.cmp(&b.name));
    let choices: Vec<Vec<usize>> =
        group.iter().map(|f| (0..f.params.len()).filter(|i| data(&f.params[*i].1)).collect()).collect();
    let all = choices.iter().try_fold(1usize, |n, c| n.checked_mul(c.len())).unwrap_or(usize::MAX);
    if group.len() != cycle.len() || all > 4096 {
        return false;
    }
    (0..all).any(|mut k| {
        let mut at = HashMap::new();
        for (f, c) in group.iter().zip(&choices) {
            at.insert(f.name.as_str(), c[k % c.len()]);
            k /= c.len();
        }
        let mut same: HashMap<String, HashSet<String>> = HashMap::new();
        group.iter().all(|f| {
            let whole = RefCell::new(Default::default());
            let name = f.params[at[f.name.as_str()]].0.clone();
            let ok = Parts { of: f, at: &at, whole: &whole }.block(&f.body, &HashMap::from([(name, false)]));
            same.insert(f.name.clone(), whole.into_inner());
            ok
        }) && group.iter().all(|f| crate::decreases::cycle(&f.name, &same).is_empty())
    })
}

/// Finds out where the calls that `of` makes to the functions in `at` take the
/// argument from that has the number given there. Known variables hold (part of)
/// that argument of `of`: true for a part from inside an enum, false for one that
/// may be all of it. `whole` collects who gets one of those.
struct Parts<'a> {
    of: &'a FnDecl,
    at: &'a HashMap<&'a str, usize>,
    whole: &'a RefCell<HashSet<String>>,
}

type Known = HashMap<String, bool>;

/// The names that a pattern binds, and whether what they get is from inside an enum.
fn names(p: &Pattern, inside: bool, see: &mut dyn FnMut(&str, bool)) {
    if let Pattern::Name(name, _) = p {
        see(name, inside);
    }
    let inside = inside || matches!(p, Pattern::Variant { .. });
    p.parts().into_iter().for_each(|p| names(p, inside, see));
}

impl Parts<'_> {
    /// What `e` is of the argument, when it is a known variable or a field of one.
    fn part(&self, e: &Expr, known: &Known) -> Option<bool> {
        match &e.kind {
            // A variable that changes could be anything.
            E::Var(n) => known.get(n).copied().filter(|_| !assigns(&self.of.body, n)),
            E::Field(x, _) | E::Borrow(x, false) => self.part(x, known),
            _ => None,
        }
    }

    fn block(&self, b: &Block, known: &Known) -> bool {
        let mut known = known.clone();
        b.stmts.iter().all(|s| match &s.kind {
            S::Let { name, init, .. } => {
                let ok = self.expr(init, &known);
                match self.part(init, &known) {
                    Some(part) => known.insert(name.clone(), part),
                    None => known.remove(name),
                };
                ok
            }
            S::Return(Some(e)) | S::Expr(e) | S::Give(e) | S::Guard(e) => self.expr(e, &known),
            S::Assign { target, value } => self.expr(target, &known) && self.expr(value, &known),
            S::Return(None) | S::Break | S::Continue => true,
            S::Block(b) => self.block(b, &known),
            S::If { cond, then_block, else_block } => {
                self.expr(cond, &known) && self.block(then_block, &known) && else_block.as_ref().map_or(true, |b| self.block(b, &known))
            }
            S::While { cond, invariants, decreases, body } => {
                self.expr(cond, &known) && invariants.iter().chain(decreases).all(|e| self.expr(e, &known)) && self.block(body, &known)
            }
            S::Match { scrutinee, arms } => {
                let part = self.part(scrutinee, &known);
                self.expr(scrutinee, &known)
                    && arms.iter().all(|a| {
                        let mut known = known.clone();
                        // A name for the whole value, as in `n @ P`, is no smaller than that.
                        names(&a.pattern, false, &mut |name, inside| {
                            match part {
                                Some(part) => known.insert(name.to_string(), part || inside),
                                None => known.remove(name),
                            };
                        });
                        self.block(&a.body, &known)
                    })
            }
        })
    }

    fn expr(&self, e: &Expr, known: &Known) -> bool {
        match &e.kind {
            E::Closure(_) => return false,
            E::Value(b) => return self.block(b, known),
            E::Call(n, args) => {
                if let Some(at) = self.at.get(n.as_str()) {
                    match args.get(*at).and_then(|a| self.part(a, known)) {
                        Some(true) => (),
                        Some(false) => {
                            self.whole.borrow_mut().insert(n.clone());
                        }
                        None => return false,
                    }
                }
            }
            _ => (),
        }
        e.children().into_iter().all(|x| self.expr(x, known))
    }
}

