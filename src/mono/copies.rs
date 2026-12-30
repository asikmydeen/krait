//! Which methods of `impl<T> Vec<T>` a program gets for its `Vec<i64>`.
//!
//! Those of the library are copied for a type when something calls them, or a window with fifty
//! kinds of `Vec` would have fifty copies of each method. What calls them is known once the types
//! are: here where a type is easy to see, and the checker finds the rest, for the next round. A
//! type that is wrong here gives a copy too many, which costs time and nothing else.
//!
//! Those of the program are all copied, so that a mistake in one that nobody calls is found.

use super::*;
use std::collections::BTreeSet;

/// What one round leaves for the next.
#[derive(Clone, Default)]
pub struct Copies {
    /// The copies that there are, by name.
    pub made: HashSet<String>,
    /// A type and a method of it that some round needed.
    pub wanted: BTreeSet<(String, String)>,
}

/// The errors in copies, and who is to blame for them.
#[derive(Default)]
pub struct Blame {
    made: HashSet<String>,
    /// Who calls a copy, and where.
    calls: HashMap<String, Vec<(String, Span)>>,
    failed: HashMap<String, Vec<(Span, String)>>,
}

impl Blame {
    pub fn new(copies: &Copies) -> Blame {
        Blame { made: copies.made.clone(), ..Blame::default() }
    }

    /// What the check of the function `by` found: the copies it calls, and its errors.
    pub fn note(&mut self, by: &str, calls: &[(String, Span)], errors: impl Iterator<Item = (Span, String)>) {
        for (name, at) in calls {
            self.calls.entry(name.clone()).or_default().push((by.to_string(), *at));
        }
        if self.made.contains(by) {
            let errors: Vec<_> = errors.collect();
            if !errors.is_empty() {
                self.failed.insert(by.to_string(), errors);
            }
        }
    }

    /// Where the program calls the copy `name`, also through others.
    fn sites(&self, name: &str) -> Vec<(String, Span)> {
        let (mut seen, mut open, mut out) = (HashSet::from([name]), vec![name], Vec::new());
        while let Some(name) = open.pop() {
            for (by, at) in self.calls.get(name).into_iter().flatten() {
                if !self.made.contains(by) {
                    out.push((name.to_string(), *at));
                } else if seen.insert(by) {
                    open.push(by);
                }
            }
        }
        out
    }

    /// The copies with errors that nobody calls, and that only fail because their type has no
    /// `==`, `<` or the like, with those that call them. The program can do without them. What is
    /// wrong in the library is always the type.
    pub fn idle(&self, library: &[bool]) -> HashSet<String> {
        let ours = |span: &Span| library.get(span.file as usize).copied().unwrap_or(false);
        let lacks = |msg: &str| ["cannot compare", "cannot order", "cannot apply", "cannot hash"].iter().any(|m| msg.starts_with(m));
        let idle = self.failed.iter().filter(|(name, errors)| errors.iter().all(|(s, m)| lacks(m) || ours(s)) && self.sites(name).is_empty());
        let mut open: Vec<String> = idle.map(|(name, _)| name.clone()).collect();
        let mut out = HashSet::new();
        while let Some(name) = open.pop() {
            open.extend(self.calls.get(&name).into_iter().flatten().map(|(by, _)| by.clone()).filter(|by| !out.contains(by)));
            out.insert(name);
        }
        out
    }

    /// For an error at `span` in a copy of the library, what is wrong with the calls that need it:
    /// one error for each. None if it is not in one.
    pub fn at_calls(&self, span: Span, msg: &str, library: &[bool]) -> Option<Vec<(Span, String)>> {
        if !library.get(span.file as usize).copied().unwrap_or(false) {
            return None;
        }
        let mut found = false;
        let mut out: Vec<(Span, String)> = Vec::new();
        for (name, errors) in self.failed.iter().filter(|(_, errors)| errors.iter().any(|(s, m)| *s == span && m == msg)) {
            for (called, at) in self.sites(name) {
                found = true;
                if errors.first().is_some_and(|(s, m)| *s == span && m == msg) && !out.iter().any(|(s, _)| *s == at) {
                    let hint = if called.ends_with("::sort") { "; write `sort_by(|a: &T, b: &T| -> bool { ... })`, which says whether `a` comes before `b`" } else { "" };
                    out.push((at, format!("`{}` is not for this type: {}{}", called, msg, hint)));
                }
            }
        }
        out.sort();
        found.then_some(out)
    }
}

/// What the expansion of one round knows about methods.
pub(super) struct Demand<'a> {
    library: Vec<bool>,
    /// For a type, the methods of it that something calls.
    asked: HashMap<String, HashSet<String>>,
    /// Whether that has more since the last look.
    pub grew: bool,
    pub made: HashSet<String>,
    /// The functions without type parameters. That of `impl Vec<i64>` is one.
    pub concrete: HashMap<&'a str, &'a FnDecl>,
    structs: HashMap<&'a str, &'a StructDecl>,
    /// `Vec<i64>` -> (`Vec`, [`i64`]), also before it is made.
    pub applied: HashMap<String, (String, Vec<Type>)>,
    /// The types of the variables in the function that is being expanded, as far as they are easy to
    /// see. No variable hides another.
    pub types: HashMap<String, Type>,
    /// Objects of another language become a `Map` by these.
    foreign: bool,
}

impl<'a> Demand<'a> {
    pub fn new(program: &'a Program, copies: &Copies) -> Demand<'a> {
        let mut asked: HashMap<String, HashSet<String>> = HashMap::new();
        for (of, method) in &copies.wanted {
            asked.entry(of.clone()).or_default().insert(method.clone());
        }
        let (mut concrete, mut structs) = (HashMap::new(), HashMap::new());
        for item in &program.items {
            match item {
                Item::Fn(f) if f.type_params.is_empty() => drop(concrete.insert(f.name.as_str(), f)),
                Item::Struct(s) if s.type_params.is_empty() => drop(structs.insert(s.name.as_str(), s)),
                _ => {}
            }
        }
        Demand {
            library: crate::loader::std_files(),
            asked,
            grew: false,
            made: HashSet::new(),
            concrete,
            structs,
            applied: HashMap::new(),
            types: HashMap::new(),
            foreign: program.foreign,
        }
    }

    pub fn wants(&self, of: &str, m: &FnDecl) -> bool {
        !self.library.get(m.span.file as usize).copied().unwrap_or(false)
            || self.foreign && matches!(m.name.as_str(), "index" | "settle")
            || self.asked.get(of).is_some_and(|ms| ms.contains(&m.name))
    }

    pub fn ask(&mut self, of: &str, method: &str) {
        if !self.asked.get(of).is_some_and(|ms| ms.contains(method)) {
            self.asked.entry(of.to_string()).or_default().insert(method.to_string());
            self.grew = true;
        }
    }
}

/// `t` with the names that specialized types have.
pub(super) fn named(t: &Type) -> Type {
    match t {
        Type::App(b, ts) if b == LENT && ts.len() == 1 => lent(named(&ts[0])),
        Type::App(b, ts) if !is_builtin_generic(b) => Type::Named(spec_name(b, &ts.iter().map(named).collect::<Vec<_>>())),
        Type::Ref(t, _) => named(t),
        t => t.clone(),
    }
}

impl Mono<'_> {
    /// `t` of a declaration with `params`, where these are `targs`.
    fn with(t: &Type, params: &[String], targs: &[Type]) -> Type {
        let mut t = t.clone();
        subst_type(&mut t, &params.iter().cloned().zip(targs.iter().cloned()).collect());
        named(&t)
    }

    /// The type of an expression that has been expanded, or what it refers to, if that is easy to see.
    pub(super) fn type_of(&self, e: &Expr) -> Option<Type> {
        let d = &self.demand;
        Some(match &e.kind {
            ExprKind::Var(n) => named(d.types.get(n)?),
            ExprKind::Borrow(x, _) => self.type_of(x)?,
            ExprKind::StructLit(n, _, _) => Type::Named(n.clone()),
            ExprKind::Cast(_, t) => named(t),
            ExprKind::Field(x, field) => {
                let Type::Named(of) = self.type_of(x)? else { return None };
                let find = |s: &StructDecl| s.fields.iter().find(|(f, _)| f == field).map(|(_, t)| t.clone());
                match d.applied.get(&of) {
                    Some((base, targs)) => {
                        let s = self.generic_structs.get(base)?;
                        Self::with(&find(s)?, &s.type_params, targs)
                    }
                    None => named(&find(d.structs.get(of.as_str())?)?),
                }
            }
            ExprKind::Index(x, _) => match self.type_of(x)? {
                Type::Array(t, _) => named(&t),
                Type::Named(of) => match d.applied.get(&of)? {
                    (_, targs) if targs.len() == 1 => named(&targs[0]),
                    _ => return None,
                },
                _ => return None,
            },
            ExprKind::Call(f, _) => match d.concrete.get(f.as_str()) {
                Some(f) => named(&f.ret),
                None => {
                    let (base, targs) = d.applied.get(f)?;
                    let f = self.generic.get(base)?;
                    let params: Vec<String> = f.type_params.iter().map(|(p, _)| p.clone()).collect();
                    Self::with(&f.ret, &params, targs)
                }
            },
            ExprKind::MethodCall(x, m, _) => {
                let Type::Named(of) = self.type_of(x)? else { return None };
                if let Some(f) = d.concrete.get(format!("{}::{}", of, m).as_str()) {
                    return Some(named(&f.ret));
                }
                let (base, targs) = d.applied.get(&of)?;
                let mut all = self.traits.templates.iter().filter_map(|t| Some((t, t.fits(base, targs)?)));
                let (with, m) = all.find_map(|(t, with)| Some((with, t.methods.iter().find(|f| f.name == *m && f.type_params.is_empty())?)))?;
                let mut ret = m.ret.clone();
                subst_type(&mut ret, &with);
                named(&ret)
            }
            _ => return None,
        })
    }
}
