//! The proof checker: a small kernel that decides which checks may be left out.
//!
//! It walks a function once and derives, from the program alone, what has to hold
//! (obligations) and what is known there (facts). Everything else comes from
//! outside as `Evidence`, which it does not trust: how to prove an obligation, and
//! which facts to keep where paths meet. A proof is a combination of facts with
//! multipliers; the kernel adds it up and accepts it only when it comes out. It
//! never searches, and shares no code with the analysis in `range.rs`.
//!
//! How a program is read:
//! - A symbol stands for one integer that never changes. A variable is bound to a
//!   sum of symbols, and an assignment binds it to another one, so a fact once
//!   known stays true.
//! - Arithmetic is exact: it traps when the result does not fit, so what runs after
//!   it can rely on the mathematical value.
//! - Where paths meet, and at the head of a loop, variables that may differ get
//!   new symbols. A fact about them is kept only if it is proved on every way in.
//! - A variable that something else may write (a `&mut` kept in another variable,
//!   a closure) is a new symbol each time it is read.

use crate::ast::*;
use crate::range::LocalTypes;
use std::collections::{BTreeSet, HashMap};

type Names = BTreeSet<String>;

pub type Sym = usize;

/// No text or buffer has more elements: processes do not have more memory to
/// address. `krait_span` refuses a longer one from outside.
pub const LONGEST: i128 = 1 << 47;

/// `constant + sum of factor * symbol`, by ascending symbol, without zero factors.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Lin {
    pub terms: Vec<(Sym, i128)>,
    pub constant: i128,
}

impl Lin {
    pub fn int(n: i128) -> Lin {
        Lin { terms: Vec::new(), constant: n }
    }

    pub fn sym(s: Sym) -> Lin {
        Lin { terms: vec![(s, 1)], constant: 0 }
    }

    pub fn is_int(&self) -> bool {
        self.terms.is_empty()
    }

    /// `self + k * other`; `None` when a number gets too large.
    pub fn plus(&self, k: i128, other: &Lin) -> Option<Lin> {
        let mut terms = Vec::with_capacity(self.terms.len() + other.terms.len());
        let (mut a, mut b) = (self.terms.iter().peekable(), other.terms.iter().peekable());
        loop {
            let (s, c) = match (a.peek(), b.peek()) {
                (Some(&&(s, c)), Some(&&(t, _))) if s < t => {
                    a.next();
                    (s, c)
                }
                (Some(&&(s, c)), Some(&&(t, d))) if s == t => {
                    a.next();
                    b.next();
                    (s, c.checked_add(d.checked_mul(k)?)?)
                }
                (_, Some(&&(t, d))) => {
                    b.next();
                    (t, d.checked_mul(k)?)
                }
                (Some(&&(s, c)), None) => {
                    a.next();
                    (s, c)
                }
                (None, None) => break,
            };
            if c != 0 {
                terms.push((s, c));
            }
        }
        Some(Lin { terms, constant: self.constant.checked_add(other.constant.checked_mul(k)?)? })
    }

    pub fn add(&self, n: i128) -> Option<Lin> {
        self.plus(1, &Lin::int(n))
    }

    pub fn times(&self, k: i128) -> Option<Lin> {
        Lin::default().plus(k, self)
    }
}

/// Something to prove, or something known.
#[derive(Clone, Debug, PartialEq)]
pub enum Claim {
    /// The sum is `<= 0`.
    AtMost(Lin),
    /// The sum is not `0`.
    NonZero(Lin),
    All(Vec<Claim>),
    Any(Vec<Claim>),
    /// Something this checker cannot express. Never proved, and says nothing.
    Unknown,
}

impl Claim {
    fn at_most(a: &Lin, b: &Lin) -> Option<Claim> {
        Some(Claim::AtMost(a.plus(-1, b)?))
    }

    fn below(a: &Lin, b: &Lin) -> Option<Claim> {
        Some(Claim::AtMost(a.plus(-1, b)?.add(1)?))
    }

    fn within(x: &Lin, lo: i128, hi: i128) -> Option<Claim> {
        Some(Claim::All(vec![Claim::at_most(&Lin::int(lo), x)?, Claim::at_most(x, &Lin::int(hi))?]))
    }

    pub fn negate(&self) -> Option<Claim> {
        let each = |list: &[Claim]| list.iter().map(Claim::negate).collect::<Option<Vec<_>>>();
        Some(match self {
            Claim::AtMost(l) => Claim::AtMost(Lin::int(1).plus(-1, l)?),
            Claim::NonZero(l) => Claim::All(vec![Claim::AtMost(l.clone()), Claim::AtMost(l.times(-1)?)]),
            Claim::All(list) => Claim::Any(each(list)?),
            Claim::Any(list) => Claim::All(each(list)?),
            Claim::Unknown => Claim::Unknown,
        })
    }
}

/// A fact a proof may use.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Use {
    /// Something known here, by its place in `View::facts`.
    Fact(usize),
    /// The symbol is at least the smallest value of its type.
    Low(Sym),
    /// The symbol is at most the largest value of its type.
    High(Sym),
}

/// Why a claim holds. Untrusted until `holds` accepts it.
#[derive(Clone, Debug, PartialEq)]
pub enum Proof {
    /// For `l <= 0`: `scale * l` equals the sum of the facts with their factors plus
    /// a constant less than `scale`. Facts are `<= 0`, so `l < 1`, and `l` is an
    /// integer. With scale 0 the facts contradict each other: nothing gets here.
    Sum { scale: i128, uses: Vec<(Use, i128)> },
    /// For `l != 0`: it is a known fact, up to its sign.
    Known(usize),
    /// For `l != 0`: `l >= 1`.
    Above(Box<Proof>),
    /// For `l != 0`: `l <= -1`.
    Below(Box<Proof>),
    All(Vec<Proof>),
    /// For one of several: which one, and why.
    Pick(usize, Box<Proof>),
}

#[derive(Clone, Debug)]
pub struct Symbol {
    /// What it was made for; only for people.
    pub name: String,
    pub lo: i128,
    pub hi: i128,
}

#[derive(Clone, Debug)]
pub struct Fact {
    /// `AtMost` or `NonZero`.
    pub claim: Claim,
    pub why: &'static str,
    pub span: Span,
}

/// What is known where something is to be proved.
#[derive(Clone, Copy)]
pub struct View<'v> {
    pub symbols: &'v [Symbol],
    pub facts: &'v [Fact],
}

impl View<'_> {
    /// The whole check of a proof.
    pub fn holds(&self, claim: &Claim, proof: &Proof) -> bool {
        match (claim, proof) {
            (_, Proof::Sum { scale: 0, uses }) => self.adds_up(&Lin::default(), 0, uses),
            (Claim::AtMost(l), Proof::Sum { scale, uses }) => self.adds_up(l, *scale, uses),
            (Claim::NonZero(l), Proof::Known(i)) => match self.facts.get(*i) {
                Some(Fact { claim: Claim::NonZero(m), .. }) => l == m || l.times(-1).as_ref() == Some(m),
                _ => false,
            },
            (Claim::NonZero(l), Proof::Above(p)) => {
                Lin::int(1).plus(-1, l).is_some_and(|l| self.holds(&Claim::AtMost(l), p))
            }
            (Claim::NonZero(l), Proof::Below(p)) => l.add(1).is_some_and(|l| self.holds(&Claim::AtMost(l), p)),
            (Claim::All(cs), Proof::All(ps)) => {
                cs.len() == ps.len() && cs.iter().zip(ps).all(|(c, p)| self.holds(c, p))
            }
            (Claim::Any(cs), Proof::Pick(i, p)) => cs.get(*i).is_some_and(|c| self.holds(c, p)),
            _ => false,
        }
    }

    /// `scale * l - sum of factor * fact` is a constant below `scale`.
    fn adds_up(&self, l: &Lin, scale: i128, uses: &[(Use, i128)]) -> bool {
        let Some(mut rest) = l.times(scale) else { return false };
        for (u, factor) in uses {
            let fact = match self.used(*u) {
                Some(f) if *factor >= 0 => f,
                _ => return false,
            };
            match factor.checked_neg().and_then(|k| rest.plus(k, &fact)) {
                Some(r) => rest = r,
                None => return false,
            }
        }
        scale >= 0 && rest.is_int() && rest.constant < scale
    }

    /// The sum that `u` says is `<= 0`.
    pub fn used(&self, u: Use) -> Option<Lin> {
        match u {
            Use::Fact(i) => match &self.facts.get(i)?.claim {
                Claim::AtMost(l) => Some(l.clone()),
                _ => None,
            },
            Use::Low(s) => Some(Lin { terms: vec![(s, -1)], constant: self.symbols.get(s)?.lo }),
            Use::High(s) => Some(Lin { terms: vec![(s, 1)], constant: self.symbols.get(s)?.hi.checked_neg()? }),
        }
    }
}

/// A fact about variables, by name, that may hold where paths meet: the sum is
/// `<= 0`, or not 0.
#[derive(Clone, Debug, PartialEq)]
pub struct Guess {
    pub terms: Vec<(String, i128)>,
    pub constant: i128,
    pub nonzero: bool,
}

/// The name a guess uses for the result of an `ExprKind::Value`.
pub const RESULT: &str = "{value}";

/// Where answers come from. Nothing it says is believed without a check.
pub trait Evidence {
    /// Facts to keep after the statement or value at this address; with `head`, at
    /// the head of that loop.
    fn guesses(&mut self, place: usize, head: bool) -> Vec<Guess>;
    fn proof(&mut self, view: View, claim: &Claim) -> Option<Proof>;
    /// The largest value of `l` it can prove: `l <= n`.
    fn upper(&mut self, view: View, l: &Lin) -> Option<(i128, Proof)>;
    /// The guess for the head of the loop at this address is wrong. Everything is
    /// asked again, from the start.
    fn withdraw(&mut self, place: usize, guess: &Guess);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// An index is inside its array.
    Bounds,
    /// Arithmetic does not trap.
    Arithmetic,
    /// A callee's `requires` holds at a call.
    Call,
    /// The condition of an `assert`.
    Assert,
    Ensures,
    Invariant,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::Bounds => "bounds",
            Kind::Arithmetic => "arithmetic",
            Kind::Call => "call",
            Kind::Assert => "assert",
            Kind::Ensures => "ensures",
            Kind::Invariant => "invariant",
        }
    }
}

/// One claim an obligation needs, with all that its proof refers to.
#[derive(Clone, Debug)]
pub struct Part {
    pub claim: Claim,
    pub proof: Proof,
    pub symbols: Vec<(Sym, Symbol)>,
    pub facts: Vec<(usize, Fact)>,
}

#[derive(Clone, Debug)]
pub struct Obligation<'a> {
    pub kind: Kind,
    /// The expression or clause, by address, and which clause of it.
    pub place: (usize, usize),
    pub span: Span,
    /// The expression or clause.
    pub at: &'a Expr,
    /// For `Kind::Call`.
    pub callee: Option<&'a str>,
    /// When not, it is checked while the program runs.
    pub proved: bool,
    /// One for each way to get there. Only filled in on request.
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Int(Lin),
    Bool(Claim),
    Other,
}

impl Val {
    fn claim(self) -> Claim {
        match self {
            Val::Bool(c) => c,
            _ => Claim::Unknown,
        }
    }
}

#[derive(Clone, Debug)]
struct Binding {
    name: String,
    ty: Option<Type>,
    val: Val,
    /// Nothing but an assignment by name writes it.
    owned: bool,
}

/// One way out of a statement: what is bound, and the facts since it started.
struct Path {
    env: Vec<Binding>,
    facts: Vec<Fact>,
}

struct Loop {
    depth: usize,
    facts: usize,
    breaks: Vec<Path>,
    continues: Vec<Path>,
}

/// What the type checker knows about the program.
#[derive(Clone, Copy)]
pub struct Program<'a> {
    pub fns: &'a HashMap<String, &'a FnDecl>,
    pub consts: &'a HashMap<String, (Type, ConstValue)>,
    pub structs: &'a HashMap<String, Vec<(String, Type)>>,
}

struct Kernel<'a, 'e> {
    program: Program<'a>,
    locals: &'a LocalTypes,
    evidence: &'e mut dyn Evidence,
    /// Whether to fill in `Obligation::parts`.
    keep: bool,
    symbols: Vec<Symbol>,
    facts: Vec<Fact>,
    env: Vec<Binding>,
    /// Control never gets here.
    dead: bool,
    /// Written by the expression being read: each read may give something else.
    moving: Names,
    aliased: Names,
    refs: Names,
    loops: Vec<Loop>,
    /// For each value being computed: how many bindings and facts there were, and
    /// the ways out.
    gives: Vec<(usize, usize, Option<Type>, Vec<Path>)>,
    /// How many bindings are constants of the program.
    consts: usize,
    /// Inside a contract clause, which makes no obligations.
    clause: bool,
    /// How many callees' contracts the current one is inside of.
    inside: usize,
    /// What is read also runs, so what follows can rely on it not having trapped.
    /// Not so for a clause that is to be proved, nor for an invariant.
    runs: bool,
    /// The operation being read computes a `u64`.
    unsigned: bool,
    /// Guesses that hold on the way into a loop but not on every round.
    wrong: Vec<(usize, Guess)>,
    out: Vec<Obligation<'a>>,
    found: HashMap<(Kind, (usize, usize)), usize>,
    /// Proofs that were offered and are wrong.
    pub refused: usize,
}

const MIN: i128 = i64::MIN as i128;
const MAX: i128 = i64::MAX as i128;

/// Derives the obligations of `f` and checks the evidence for each. Also returns how
/// many proofs were offered that are wrong.
pub fn check<'a>(
    f: &'a FnDecl,
    program: Program<'a>,
    locals: &'a LocalTypes,
    evidence: &mut dyn Evidence,
    keep: bool,
) -> (Vec<Obligation<'a>>, usize) {
    let mut refused = 0;
    for _ in 0..20 {
        let mut k = Kernel {
            program,
            locals,
            evidence: &mut *evidence,
            keep,
            symbols: Vec::new(),
            facts: Vec::new(),
            env: Vec::new(),
            dead: false,
            moving: Names::new(),
            aliased: Names::new(),
            refs: Names::new(),
            loops: Vec::new(),
            gives: Vec::new(),
            consts: 0,
            clause: false,
            inside: 0,
            runs: true,
            unsigned: false,
            wrong: Vec::new(),
            out: Vec::new(),
            found: HashMap::new(),
            refused: 0,
        };
        k.function(f);
        refused += k.refused;
        let (out, wrong) = (k.out, k.wrong);
        if wrong.is_empty() {
            return (out, refused);
        }
        // Whatever rested on them is void: start over without them.
        for (place, g) in wrong {
            evidence.withdraw(place, &g);
        }
    }
    (Vec::new(), refused + 1)
}

/// An integer or a reference to one, which reads like it.
fn number(t: &Type) -> Option<&Type> {
    match t {
        Type::Ref(inner, _) if inner.is_integer() => Some(inner),
        t if t.is_integer() => Some(t),
        _ => None,
    }
}

fn type_range(t: &Type) -> (i128, i128) {
    crate::check::int_type_range(t).map_or((MIN, MAX), |r| r)
}

impl<'a> Kernel<'a, '_> {
    fn function(&mut self, f: &'a FnDecl) {
        let consts = self.program.consts;
        self.refs = f.params.iter().filter(|(_, t)| matches!(t, Type::Ref(_, true))).map(|(n, _)| n.clone()).collect();
        self.aliased_in(&f.body);
        let mut names: Vec<_> = consts.keys().collect();
        names.sort();
        for n in names {
            let (ty, value) = &consts[n];
            let val = match value {
                ConstValue::Int(i) => Val::Int(Lin::int(*i)),
                _ => Val::Other,
            };
            self.env.push(Binding { name: n.clone(), ty: Some(ty.clone()), val, owned: true });
        }
        self.consts = self.env.len();
        for (n, t) in &f.params {
            self.declare(n, Some(t.clone()), None);
        }
        let depth = self.env.len();
        for c in &f.requires {
            let c = self.clause(c, true);
            self.assume(&c, "requires", f.span);
        }
        let returns = ReturnTo { f, depth };
        self.block(&f.body, &returns);
        if !self.dead {
            self.returned(&returns, Val::Other);
        }
    }

    // --- names -------------------------------------------------------------

    /// Collects what may be written other than by name: whatever a closure writes,
    /// and what is lent with `&mut` other than for the length of a call. A callee
    /// cannot keep a reference: it may not return one or store one in a value.
    fn aliased_in(&mut self, b: &Block) {
        each_stmt(b, &mut |s| {
            for e in own_exprs(s) {
                self.aliased_by(e);
            }
            let kept = match &s.kind {
                StmtKind::Let { init: e, .. } => {
                    let ty = self.locals.lets.get(&(s as *const Stmt as usize));
                    if ty.is_some_and(|t| t.is_numeric() || *t == Type::Bool) { None } else { Some(e) }
                }
                StmtKind::Give(e) => Some(e),
                _ => None,
            };
            if let Some(ExprKind::Var(n)) = kept.map(|e| &e.kind) {
                if self.refs.contains(n) {
                    self.aliased.insert(n.clone());
                }
            }
        });
    }

    fn aliased_by(&mut self, e: &Expr) {
        let call = matches!(e.kind, ExprKind::Call(..) | ExprKind::CallValue(..) | ExprKind::MethodCall(..));
        match &e.kind {
            ExprKind::Borrow(x, true) => self.aliased.extend(crate::check::root_name(x).map(str::to_string)),
            ExprKind::Closure(c) => {
                let mut w = Names::new();
                self.written_block(&c.body, &mut w);
                self.aliased.extend(w);
            }
            _ => {}
        }
        for x in e.children() {
            match &x.kind {
                ExprKind::Borrow(place, true) if call => self.aliased_by(place),
                ExprKind::Var(n) if self.refs.contains(n) => {
                    if matches!(e.kind, ExprKind::StructLit(..) | ExprKind::TupleLit(_) | ExprKind::ArrayLit(_) | ExprKind::ArrayRepeat(..)) {
                        self.aliased.insert(n.clone());
                    }
                }
                _ => self.aliased_by(x),
            }
        }
    }

    fn fresh(&mut self, name: &str, lo: i128, hi: i128) -> Lin {
        self.symbols.push(Symbol { name: name.to_string(), lo, hi });
        Lin::sym(self.symbols.len() - 1)
    }

    /// Any value of the type.
    fn any(&mut self, name: &str, ty: Option<&Type>) -> Val {
        match ty.and_then(number) {
            Some(t) => {
                let (lo, hi) = type_range(t);
                Val::Int(self.fresh(name, lo, hi))
            }
            None => Val::Other,
        }
    }

    fn declare(&mut self, name: &str, ty: Option<Type>, val: Option<Val>) {
        let val = self.fitting(name, ty.as_ref(), val);
        let owned = !self.aliased.contains(name);
        self.env.push(Binding { name: name.to_string(), ty, val, owned });
    }

    /// `val` if a variable of the type can have it, else any value.
    fn fitting(&mut self, name: &str, ty: Option<&Type>, val: Option<Val>) -> Val {
        match (val, ty) {
            (Some(Val::Int(l)), Some(t)) if number(t).is_some() => Val::Int(l),
            (Some(Val::Bool(c)), Some(Type::Bool)) => Val::Bool(c),
            _ => self.any(name, ty),
        }
    }

    fn find(&self, name: &str) -> Option<usize> {
        self.env.iter().rposition(|b| b.name == name)
    }

    fn set(&mut self, name: &str, val: Option<Val>) {
        if let Some(i) = self.find(name) {
            let ty = self.env[i].ty.clone();
            self.env[i].val = self.fitting(name, ty.as_ref(), val);
        }
    }

    fn read(&mut self, name: &str) -> Val {
        let Some(i) = self.find(name) else { return Val::Other };
        let b = &self.env[i];
        if b.owned && !self.moving.contains(name) {
            return b.val.clone();
        }
        let ty = b.ty.clone();
        self.any(name, ty.as_ref())
    }

    fn type_of(&self, e: &Expr) -> Option<Type> {
        let t = match &e.kind {
            ExprKind::Var(n) => self.env[self.find(n)?].ty.clone()?,
            ExprKind::Borrow(x, _) => self.type_of(x)?,
            ExprKind::Index(b, _) => match self.type_of(b)? {
                Type::Array(el, _) => *el,
                _ => return None,
            },
            ExprKind::Field(b, f) => match self.type_of(b)? {
                Type::Named(n) => self.program.structs.get(&n)?.iter().find(|(m, _)| m == f)?.1.clone(),
                _ => return None,
            },
            _ => return None,
        };
        Some(match t {
            Type::Ref(inner, _) => *inner,
            t => t,
        })
    }

    // --- facts and proofs --------------------------------------------------

    fn view(&self) -> View<'_> {
        View { symbols: &self.symbols, facts: &self.facts }
    }

    fn know(&mut self, claim: Claim, why: &'static str, span: Span) {
        if !matches!(&claim, Claim::AtMost(l) if l.is_int() && l.constant <= 0) {
            self.facts.push(Fact { claim, why, span });
        }
    }

    fn assume(&mut self, c: &Claim, why: &'static str, span: Span) {
        match c {
            Claim::AtMost(l) => {
                if l.is_int() && l.constant > 0 {
                    self.dead = true;
                }
                self.know(c.clone(), why, span);
            }
            Claim::NonZero(l) => {
                self.know(c.clone(), why, span);
                // Not 0, and on one side of it: at least 1 away.
                let Some(minus) = l.times(-1) else { return };
                for (l, far) in [(l, minus.add(1)), (&minus, l.add(1))] {
                    if let (Some(neg), Some(far)) = (l.times(-1), far) {
                        if self.proved(&Claim::AtMost(neg)).is_some() {
                            self.know(Claim::AtMost(far), why, span);
                            return;
                        }
                    }
                }
            }
            Claim::Unknown => {}
            Claim::All(list) => list.iter().for_each(|c| self.assume(c, why, span)),
            Claim::Any(list) => {
                // Worth something only when all but one are false.
                let mut left = Vec::new();
                for c in list {
                    match c.negate() {
                        Some(n) if self.proved(&n).is_some() => {}
                        _ => left.push(c),
                    }
                }
                match left.as_slice() {
                    [] => self.dead = true,
                    [one] => self.assume(one, why, span),
                    _ => {}
                }
            }
        }
    }

    /// Asks for a proof and checks it.
    fn proved(&mut self, claim: &Claim) -> Option<Proof> {
        let view = View { symbols: &self.symbols, facts: &self.facts };
        let proof = self.evidence.proof(view, claim)?;
        if self.view().holds(claim, &proof) {
            return Some(proof);
        }
        self.refused += 1;
        None
    }

    /// A number `l` is at most.
    fn upper(&mut self, l: &Lin) -> Option<i128> {
        if l.is_int() {
            return Some(l.constant);
        }
        let view = View { symbols: &self.symbols, facts: &self.facts };
        let (n, proof) = self.evidence.upper(view, l)?;
        let claim = Claim::at_most(l, &Lin::int(n))?;
        if self.view().holds(&claim, &proof) {
            return Some(n);
        }
        self.refused += 1;
        None
    }

    fn lower(&mut self, l: &Lin) -> Option<i128> {
        self.upper(&l.times(-1)?)?.checked_neg()
    }

    /// Records an obligation, or one more way to reach it.
    fn oblige(&mut self, kind: Kind, place: (usize, usize), at: &'a Expr, claim: Claim) {
        if self.clause {
            return;
        }
        let proof = self.proved(&claim);
        let proved = proof.is_some();
        let part = proof.filter(|_| self.keep).map(|p| self.part(claim, p));
        let i = *self.found.entry((kind, place)).or_insert_with(|| {
            self.out.push(Obligation { kind, place, span: at.span, at, callee: None, proved: true, parts: Vec::new() });
            self.out.len() - 1
        });
        self.out[i].proved &= proved;
        self.out[i].parts.extend(part);
    }

    /// The same for a contract clause.
    fn oblige_clause(&mut self, kind: Kind, place: (usize, usize), c: &'a Expr) {
        let facts = self.facts.len();
        let claim = self.clause(c, false);
        self.oblige(kind, place, c, claim);
        self.facts.truncate(facts);
    }

    fn part(&self, claim: Claim, proof: Proof) -> Part {
        fn proof_uses(p: &Proof, out: &mut Vec<Use>) {
            match p {
                Proof::Sum { uses, .. } => out.extend(uses.iter().map(|(u, _)| *u)),
                Proof::Known(i) => out.push(Use::Fact(*i)),
                Proof::Above(p) | Proof::Below(p) | Proof::Pick(_, p) => proof_uses(p, out),
                Proof::All(ps) => ps.iter().for_each(|p| proof_uses(p, out)),
            }
        }
        fn claim_symbols(c: &Claim, out: &mut Vec<Sym>) {
            match c {
                Claim::AtMost(l) | Claim::NonZero(l) => out.extend(l.terms.iter().map(|(s, _)| *s)),
                Claim::All(cs) | Claim::Any(cs) => cs.iter().for_each(|c| claim_symbols(c, out)),
                Claim::Unknown => {}
            }
        }
        let (mut uses, mut syms, mut facts) = (Vec::new(), Vec::new(), Vec::new());
        proof_uses(&proof, &mut uses);
        claim_symbols(&claim, &mut syms);
        for u in uses {
            match u {
                Use::Fact(i) => facts.push(i),
                Use::Low(s) | Use::High(s) => syms.push(s),
            }
        }
        facts.sort_unstable();
        facts.dedup();
        facts.iter().for_each(|i| claim_symbols(&self.facts[*i].claim, &mut syms));
        syms.sort_unstable();
        syms.dedup();
        Part {
            claim,
            proof,
            symbols: syms.into_iter().map(|s| (s, self.symbols[s].clone())).collect(),
            facts: facts.into_iter().map(|i| (i, self.facts[i].clone())).collect(),
        }
    }

    // --- expressions -------------------------------------------------------

    /// What a contract clause says here. `ran` when the program has evaluated it.
    fn clause(&mut self, c: &'a Expr, ran: bool) -> Claim {
        let before = (std::mem::replace(&mut self.clause, true), std::mem::replace(&mut self.runs, ran));
        let v = self.eval(c);
        (self.clause, self.runs) = before;
        v.claim()
    }

    /// Reads an expression a statement evaluates. What it writes is unknown while
    /// it runs, and afterwards.
    fn whole(&mut self, e: &'a Expr, to: &ReturnTo<'a>) -> Val {
        if let ExprKind::Value(b) = &e.kind {
            return self.value(e, b, to);
        }
        let mut w = Names::new();
        self.written(e, &mut w);
        let outer = std::mem::replace(&mut self.moving, w.clone());
        let inside = self.moving.union(&outer).cloned().collect();
        self.moving = inside;
        let v = self.eval_in(e, Some(to));
        self.moving = outer;
        for n in w {
            self.set(&n, None);
        }
        v
    }

    fn eval(&mut self, e: &'a Expr) -> Val {
        self.eval_in(e, None)
    }

    /// Operands do not run in an order the generated code keeps, so no proof about
    /// one rests on what another one checked.
    fn operands(&mut self, list: &[&'a Expr], to: Option<&ReturnTo<'a>>) -> Vec<Val> {
        let (start, mut learned, mut dead) = (self.facts.len(), Vec::new(), self.dead);
        let was = self.dead;
        let mut vals = Vec::new();
        for e in list {
            self.dead = was;
            vals.push(self.eval_in(e, to));
            learned.push(self.facts.split_off(start));
            dead |= self.dead;
        }
        self.facts.extend(learned.into_iter().flatten());
        self.dead = dead;
        vals
    }

    fn eval_in(&mut self, e: &'a Expr, to: Option<&ReturnTo<'a>>) -> Val {
        let place = (e as *const Expr as usize, 0);
        match &e.kind {
            ExprKind::Int(n) => Val::Int(Lin::int((*n).into())),
            ExprKind::Big(n) => Val::Int(Lin::int((*n).into())),
            ExprKind::Bool(b) => Val::Bool(if *b { Claim::All(Vec::new()) } else { Claim::Any(Vec::new()) }),
            ExprKind::Var(n) => self.read(n),
            ExprKind::Borrow(x, writes) => {
                let v = self.eval_in(x, to);
                if *writes { Val::Other } else { v }
            }
            ExprKind::Unary(op, x) => match (op, self.eval_in(x, to)) {
                (UnOp::Neg, Val::Int(l)) => l.times(-1).map_or(Val::Other, Val::Int),
                (UnOp::Not, Val::Bool(c)) => c.negate().map_or(Val::Other, Val::Bool),
                _ => Val::Other,
            },
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let left = self.eval_in(a, to);
                // `b` runs only after `a` was true (`&&`) or false (`||`).
                let (start, dead) = (self.facts.len(), self.dead);
                if let Val::Bool(c) = &left {
                    if let Some(c) = if *op == BinOp::And { Some(c.clone()) } else { c.negate() } {
                        self.assume(&c, "branch", a.span);
                    }
                }
                let right = self.eval_in(b, to);
                self.facts.truncate(start);
                self.dead = dead;
                let both = vec![left.claim(), right.claim()];
                Val::Bool(if *op == BinOp::And { Claim::All(both) } else { Claim::Any(both) })
            }
            ExprKind::Binary(op, a, b) => {
                let vals = self.operands(&[a, b], to);
                match vals.as_slice() {
                    [Val::Int(x), Val::Int(y)] => self.binary(*op, x, y, e, place),
                    _ => Val::Other,
                }
            }
            ExprKind::Check(x, ty) => {
                let v = match &x.kind {
                    // Computed in 64 unsigned bits, not in the signed ones.
                    ExprKind::Binary(op, a, b) if *ty == Type::U64 && !matches!(op, BinOp::And | BinOp::Or) => {
                        let vals = self.operands(&[a, b], to);
                        self.unsigned = true;
                        let v = match vals.as_slice() {
                            [Val::Int(a), Val::Int(b)] => self.binary(*op, a, b, x, (&**x as *const Expr as usize, 0)),
                            _ => Val::Other,
                        };
                        self.unsigned = false;
                        v
                    }
                    _ => self.eval_in(x, to),
                };
                let (lo, hi) = type_range(ty);
                let fits = match &v {
                    Val::Int(l) => Claim::within(l, lo, hi).unwrap_or(Claim::Unknown),
                    _ => Claim::Unknown,
                };
                if self.runs {
                    self.oblige(Kind::Arithmetic, place, e, fits.clone());
                    self.assume(&fits, "arithmetic", e.span);
                } else if self.proved(&fits).is_none() {
                    return Val::Other;
                }
                match v {
                    Val::Int(l) if fits != Claim::Unknown => Val::Int(l),
                    _ => self.any("arithmetic", Some(ty)),
                }
            }
            ExprKind::Cast(x, ty) => {
                let v = self.eval_in(x, to);
                if let (Val::Int(l), true) = (v, ty.is_integer()) {
                    // A value that fits stays; any other becomes something else.
                    let (lo, hi) = type_range(ty);
                    if Claim::within(&l, lo, hi).is_some_and(|c| self.proved(&c).is_some()) {
                        return Val::Int(l);
                    }
                }
                self.any("cast", Some(ty))
            }
            ExprKind::Index(base, idx) => {
                let vals = self.operands(&[base, idx], to);
                let ty = self.type_of(base);
                if let Some(Type::Array(el, n)) = ty {
                    let claim = match &vals[1] {
                        Val::Int(i) => Claim::within(i, 0, n as i128 - 1).unwrap_or(Claim::Unknown),
                        _ => Claim::Unknown,
                    };
                    self.oblige(Kind::Bounds, place, e, claim);
                    return self.any("element", Some(&el));
                }
                Val::Other
            }
            ExprKind::Value(b) => match to {
                Some(to) => self.value(e, b, to),
                None => Val::Other,
            },
            ExprKind::Closure(_) => Val::Other,
            ExprKind::Field(x, _) => {
                self.eval_in(x, to);
                let ty = self.type_of(e);
                self.any("field", ty.as_ref())
            }
            ExprKind::Call(name, args) => {
                let list: Vec<&'a Expr> = args.iter().collect();
                let vals = self.operands(&list, to);
                self.call(name, args, vals, e)
            }
            _ => {
                self.operands(&e.children(), to);
                Val::Other
            }
        }
    }

    fn binary(&mut self, op: BinOp, x: &Lin, y: &Lin, e: &'a Expr, place: (usize, usize)) -> Val {
        let known = |c: Option<Claim>| c.map_or(Val::Other, Val::Bool);
        let (min, max) = if self.unsigned { type_range(&Type::U64) } else { (MIN, MAX) };
        match op {
            BinOp::Lt => known(Claim::below(x, y)),
            BinOp::Le => known(Claim::at_most(x, y)),
            BinOp::Gt => known(Claim::below(y, x)),
            BinOp::Ge => known(Claim::at_most(y, x)),
            BinOp::Ne => known(x.plus(-1, y).map(Claim::NonZero)),
            BinOp::Eq => known(x.plus(-1, y).and_then(|l| Claim::NonZero(l).negate())),
            BinOp::Add | BinOp::Sub => {
                let v = x.plus(if op == BinOp::Add { 1 } else { -1 }, y);
                self.arithmetic(v, e, place)
            }
            BinOp::Mul => {
                let v = match (x.is_int(), y.is_int()) {
                    (_, true) => x.times(y.constant),
                    (true, _) => y.times(x.constant),
                    _ => self.product(x, y),
                };
                self.arithmetic(v, e, place)
            }
            BinOp::Div | BinOp::Rem => {
                // Traps for 0, and for the smallest number by -1.
                let safe = (|| {
                    let not_edge = Claim::Any(vec![Claim::NonZero(y.add(1)?), Claim::at_most(&Lin::int(MIN + 1), x)?]);
                    let mut all = vec![Claim::NonZero(y.clone()), not_edge];
                    if op == BinOp::Div && !self.unsigned && self.upper(x).is_none_or(|n| n > MAX) {
                        // A `u64` by a signed number, which gives an `i64`.
                        all.push(Claim::at_most(x, &Lin::int(MAX))?);
                    }
                    Some(Claim::All(all))
                })();
                self.oblige(Kind::Arithmetic, place, e, safe.unwrap_or(Claim::Unknown));
                let parts = if y.is_int() && y.constant != 0 { self.divided(x, y.constant, e.span) } else { None };
                match parts {
                    Some((q, _)) if op == BinOp::Div => Val::Int(q),
                    Some((_, r)) => Val::Int(r),
                    None => {
                        let up = self.lower(x).is_some_and(|n| n >= 0);
                        let positive = self.lower(y).is_some_and(|n| n >= 1);
                        let r = self.fresh(if op == BinOp::Div { "quotient" } else { "remainder" }, if up && positive { 0 } else { min }, max);
                        if positive {
                            // Rounded toward 0: the rest has the sign of `x` and is
                            // smaller than `y`. Neither is further from 0 than `x`.
                            let below = y.add(-1).filter(|_| op == BinOp::Rem);
                            let above = below.as_ref().and_then(|b| b.times(-1)).filter(|_| !up);
                            let claims = [
                                below.and_then(|b| Claim::at_most(&r, &b)),
                                above.and_then(|a| Claim::at_most(&a, &r)),
                                up.then(|| Claim::at_most(&r, x)).flatten(),
                            ];
                            for c in claims.into_iter().flatten() {
                                self.know(c, "division", e.span);
                            }
                        }
                        Val::Int(r)
                    }
                }
            }
            BinOp::Shl | BinOp::Shr => {
                self.oblige(Kind::Arithmetic, place, e, Claim::within(y, 0, 63).unwrap_or(Claim::Unknown));
                if op == BinOp::Shr && y.is_int() && (0..=62).contains(&y.constant) {
                    // Rounds down, so the rest is never negative.
                    if let (Some(lo), Some(hi)) = (self.lower(x), self.upper(x)) {
                        let q = self.fresh("shifted", lo.min(-1), hi.max(0));
                        let r = self.fresh("rest", 0, (1 << y.constant) - 1);
                        if self.split(x, &q, 1 << y.constant, &r, e.span).is_some() {
                            return Val::Int(q);
                        }
                    }
                }
                Val::Int(self.fresh("shifted", min, max))
            }
            BinOp::BitAnd | BinOp::BitOr | BinOp::BitXor => {
                let positive = [self.lower(x), self.lower(y)].map(|n| n.is_some_and(|n| n >= 0));
                if op == BinOp::BitAnd {
                    let r = self.fresh("bits", if positive[0] || positive[1] { 0 } else { min }, max);
                    for (side, _) in [x, y].into_iter().zip(positive).filter(|(_, p)| *p) {
                        if let Some(c) = Claim::at_most(&r, side) {
                            self.know(c, "bits", e.span);
                        }
                    }
                    return Val::Int(r);
                }
                let tops = [self.upper(x), self.upper(y)];
                let hi = match (positive, tops) {
                    // No bit above the highest one of either.
                    ([true, true], [Some(a), Some(b)]) if (0..=max).contains(&a) && (0..=max).contains(&b) => {
                        (1i128 << (128 - (a | b).leading_zeros())) - 1
                    }
                    _ => return Val::Int(self.fresh("bits", min, max)),
                };
                Val::Int(self.fresh("bits", 0, hi))
            }
            BinOp::And | BinOp::Or => Val::Other,
        }
    }

    /// The result `v` of an operation that traps unless it fits.
    fn arithmetic(&mut self, v: Option<Lin>, e: &'a Expr, place: (usize, usize)) -> Val {
        if self.unsigned {
            // The `Check` around it is about the same range.
            return v.map_or(Val::Other, Val::Int);
        }
        let fits = v.as_ref().and_then(|v| Claim::within(v, MIN, MAX)).unwrap_or(Claim::Unknown);
        self.oblige(Kind::Arithmetic, place, e, fits.clone());
        match v {
            Some(v) => {
                // Known for a sum of variables already, or of no use.
                let wide = |s: &(Sym, i128)| self.symbols[s.0].lo < MIN || self.symbols[s.0].hi > MAX;
                if self.runs && v.terms.iter().any(wide) {
                    self.assume(&fits, "arithmetic", e.span);
                }
                Val::Int(v)
            }
            None if self.runs => Val::Int(self.fresh("arithmetic", MIN, MAX)),
            None => Val::Other,
        }
    }

    /// `x * y` for two unknown numbers: only its range is known. It is exact, so the
    /// symbol is not limited to what fits: whether it fits is to be proved.
    fn product(&mut self, x: &Lin, y: &Lin) -> Option<Lin> {
        let (a, b) = (self.lower(x)?, self.upper(x)?);
        let (c, d) = (self.lower(y)?, self.upper(y)?);
        let ends = [a.checked_mul(c)?, a.checked_mul(d)?, b.checked_mul(c)?, b.checked_mul(d)?];
        // A square is never negative.
        let lo = if x == y { (*ends.iter().min()?).max(0) } else { *ends.iter().min()? };
        Some(self.fresh("product", lo, *ends.iter().max()?))
    }

    /// `x = d * q + r`, rounded toward 0.
    fn divided(&mut self, x: &Lin, d: i128, span: Span) -> Option<(Lin, Lin)> {
        if d == 1 || d == -1 {
            return Some((x.times(d)?, Lin::int(0)));
        }
        let m = d.checked_abs()? - 1;
        // The remainder has the sign of `x`.
        let lo = if self.lower(x).is_some_and(|n| n >= 0) { 0 } else { -m };
        let hi = if lo < 0 && self.upper(x).is_some_and(|n| n <= 0) { 0 } else { m };
        let (least, most) = (self.lower(x)?.checked_abs()?, self.upper(x)?.checked_abs()?);
        let far = least.max(most);
        let (q, r) = (self.fresh("quotient", -far, far), self.fresh("remainder", lo, hi));
        self.split(x, &q, d, &r, span)?;
        Some((q, r))
    }

    /// Makes `x = d * q + r` known.
    fn split(&mut self, x: &Lin, q: &Lin, d: i128, r: &Lin, span: Span) -> Option<()> {
        let rest = x.plus(-d, q)?.plus(-1, r)?;
        let back = rest.times(-1)?;
        self.know(Claim::AtMost(rest), "division", span);
        self.know(Claim::AtMost(back), "division", span);
        Some(())
    }

    fn call(&mut self, name: &str, args: &'a [Expr], vals: Vec<Val>, e: &'a Expr) -> Val {
        // The program may have a function of the same name as a builtin.
        let builtin = if self.program.fns.contains_key(name) { "" } else { name };
        match (builtin, args, vals.as_slice()) {
            ("len", [a], _) => {
                return match self.type_of(a) {
                    Some(Type::Array(_, n)) => Val::Int(Lin::int(n as i128)),
                    Some(Type::Str | Type::String) => Val::Int(self.fresh("len", 0, LONGEST)),
                    _ => Val::Int(self.fresh("len", 0, MAX)),
                };
            }
            ("buffer_len" | "str_len", [_], _) => return Val::Int(self.fresh("len", 0, LONGEST)),
            ("str_byte", [_, _], _) => return Val::Int(self.fresh("byte", 0, 255)),
            ("buffer_get", [b, _], _) => {
                return match self.type_of(b) {
                    Some(Type::App(name, el)) if name == "Buffer" && el.len() == 1 => self.any("element", Some(&el[0])),
                    _ => Val::Other,
                }
            }
            ("assert", [c, _], [v, _]) => {
                let claim = v.clone().claim();
                self.oblige(Kind::Assert, (e as *const Expr as usize, 0), c, claim.clone());
                if self.runs {
                    // It holds, or the program has ended.
                    self.assume(&claim, "assert", e.span);
                }
                return Val::Other;
            }
            ("abs", _, [Val::Int(x)]) => {
                let (lo, hi) = (self.lower(x), self.upper(x));
                if lo.is_some_and(|n| n >= 0) {
                    return Val::Int(x.clone());
                }
                let top = match (lo.and_then(i128::checked_neg), hi) {
                    (Some(lo), Some(hi)) if self.runs => lo.max(hi).min(MAX),
                    (Some(lo), Some(hi)) => lo.max(hi),
                    _ => return Val::Other,
                };
                let r = self.fresh("abs", 0, top);
                if let (Some(a), Some(b)) = (Claim::at_most(x, &r), x.times(-1).and_then(|x| Claim::at_most(&x, &r))) {
                    self.know(a, "abs", e.span);
                    self.know(b, "abs", e.span);
                }
                return Val::Int(r);
            }
            ("min" | "max", _, [Val::Int(x), Val::Int(y)]) => {
                let least = builtin == "min";
                let ends = if least { [self.lower(x), self.lower(y)] } else { [self.upper(x), self.upper(y)] };
                let (lo, hi) = match (ends, least) {
                    ([Some(a), Some(b)], true) => (a.min(b), type_range(&Type::U64).1.max(a).max(b)),
                    ([Some(a), Some(b)], false) => (MIN.min(a).min(b), a.max(b)),
                    _ => return Val::Other,
                };
                let r = self.fresh(if least { "min" } else { "max" }, lo, hi);
                for side in [x, y] {
                    let c = if least { Claim::at_most(&r, side) } else { Claim::at_most(side, &r) };
                    if let Some(c) = c {
                        self.know(c, "min or max", e.span);
                    }
                }
                return Val::Int(r);
            }
            _ => {}
        }
        let Some(callee) = self.program.fns.get(name).copied() else { return Val::Other };
        let result = self.any("result", Some(&callee.ret));
        if callee.params.len() != args.len() || (callee.requires.is_empty() && callee.ensures.is_empty()) {
            return result;
        }
        // A contract may call its own function. Nothing is lost but a proof.
        if self.inside >= 4 {
            return result;
        }
        self.inside += 1;
        // The clauses speak of the callee's parameters, and of constants.
        let here = std::mem::take(&mut self.env);
        self.env = here[..self.consts].to_vec();
        let moving = std::mem::take(&mut self.moving);
        let aliased = std::mem::take(&mut self.aliased);
        for ((n, t), v) in callee.params.iter().zip(&vals) {
            self.declare(n, Some(t.clone()), Some(v.clone()));
        }
        for (i, c) in callee.requires.iter().enumerate() {
            let place = (e as *const Expr as usize, i);
            self.oblige_clause(Kind::Call, place, c);
            if let Some(&i) = self.found.get(&(Kind::Call, place)) {
                self.out[i].span = e.span;
                self.out[i].callee = Some(&callee.name);
            }
        }
        // A clause that only has to be proved may name a call that never returns.
        if self.runs && !callee.is_extern {
            // Each was proved, or is checked before the callee returns.
            self.env.push(Binding { name: "result".into(), ty: Some(callee.ret.clone()), val: result.clone(), owned: true });
            for c in &callee.ensures {
                let c = self.clause(c, true);
                self.assume(&c, "ensures", e.span);
            }
        }
        self.inside -= 1;
        self.env = here;
        self.moving = moving;
        self.aliased = aliased;
        result
    }

    // --- statements --------------------------------------------------------

    /// The way out that leads from here. What is being written right now has no
    /// value to speak of.
    fn path(&mut self, depth: usize, facts: usize) -> Path {
        let mut env = self.env[..depth].to_vec();
        for b in env.iter_mut() {
            if self.moving.contains(&b.name) {
                b.val = self.any(&b.name, b.ty.as_ref());
            }
        }
        Path { env, facts: self.facts[facts..].to_vec() }
    }

    /// Goes on where the given paths meet. `facts` is how many facts there were
    /// before they parted.
    fn join(&mut self, mut paths: Vec<Path>, facts: usize, place: usize, span: Span) {
        self.facts.truncate(facts);
        self.dead = paths.is_empty();
        if paths.len() < 2 {
            if let Some(p) = paths.pop() {
                self.env = p.env;
                self.facts.extend(p.facts);
            }
            return;
        }
        let mut env = paths[0].env.clone();
        for (i, b) in env.iter_mut().enumerate() {
            if paths.iter().any(|p| p.env[i].val != b.val) {
                b.val = self.any(&b.name, b.ty.as_ref());
            }
        }
        let guesses = self.evidence.guesses(place, false);
        let mut kept = vec![true; guesses.len()];
        for p in paths {
            self.env = p.env;
            self.facts.extend(p.facts);
            for (g, k) in guesses.iter().zip(&mut kept) {
                *k = *k && self.guessed(g).is_some_and(|c| self.proved(&c).is_some());
            }
            self.facts.truncate(facts);
        }
        self.env = env;
        for (g, _) in guesses.iter().zip(kept).filter(|(_, k)| *k) {
            if let Some(c) = self.guessed(g) {
                self.know(c, "paths meet", span);
            }
        }
    }

    /// The guess about what the variables are here.
    fn guessed(&self, g: &Guess) -> Option<Claim> {
        let mut l = Lin::int(g.constant);
        for (n, k) in &g.terms {
            match &self.env[self.find(n)?] {
                Binding { val: Val::Int(v), owned: true, .. } => l = l.plus(*k, v)?,
                _ => return None,
            }
        }
        Some(if g.nonzero { Claim::NonZero(l) } else { Claim::AtMost(l) })
    }

    fn block(&mut self, b: &'a Block, to: &ReturnTo<'a>) {
        let depth = self.env.len();
        for s in &b.stmts {
            // What nothing reaches needs no proof, and keeps its checks.
            if self.dead {
                break;
            }
            self.stmt(s, to);
        }
        self.env.truncate(depth);
    }

    /// Runs the block of a value, which ends at a `Give` on every way through.
    fn value(&mut self, e: &'a Expr, b: &'a Block, to: &ReturnTo<'a>) -> Val {
        let (depth, facts) = (self.env.len(), self.facts.len());
        let ty = self.locals.values.get(&(e as *const Expr as usize)).cloned();
        self.gives.push((depth, facts, ty, Vec::new()));
        self.block(b, to);
        if !self.dead {
            self.give(Val::Other);
        }
        let paths = self.gives.pop().map(|g| g.3).unwrap_or_default();
        self.env.truncate(depth);
        self.join(paths, facts, b as *const Block as usize, e.span);
        // Every path has the result as its last binding.
        let v = if self.env.len() > depth { self.env.pop().map(|b| b.val) } else { None };
        self.env.truncate(depth);
        v.unwrap_or(Val::Other)
    }

    fn give(&mut self, v: Val) {
        let Some((depth, facts, ty, _)) = self.gives.last() else { return };
        let (depth, facts, ty) = (*depth, *facts, ty.clone());
        let mut p = self.path(depth, facts);
        let val = self.fitting(RESULT, ty.as_ref(), Some(v));
        p.env.push(Binding { name: RESULT.into(), ty, val, owned: true });
        if let Some(g) = self.gives.last_mut() {
            g.3.push(p);
        }
    }

    fn branch(&mut self, cond: &Val, want: bool, span: Span) {
        if let Val::Bool(c) = cond {
            if let Some(c) = if want { Some(c.clone()) } else { c.negate() } {
                self.assume(&c, "branch", span);
            }
        }
    }

    fn stmt(&mut self, s: &'a Stmt, to: &ReturnTo<'a>) {
        let place = s as *const Stmt as usize;
        match &s.kind {
            StmtKind::Let { name, init, .. } => {
                let v = self.whole(init, to);
                let ty = self.locals.lets.get(&place).cloned();
                // A variable that is a reference shows what it refers to.
                let owned = !matches!(ty, Some(Type::Ref(..)));
                self.declare(name, ty, Some(v));
                if let (false, Some(b)) = (owned, self.env.last_mut()) {
                    b.owned = false;
                }
            }
            StmtKind::Assign { target, value } => {
                let mut w = Names::new();
                self.written(target, &mut w);
                self.written(value, &mut w);
                let outer = std::mem::replace(&mut self.moving, w.clone());
                self.moving.extend(outer.iter().cloned());
                let v = match (&target.kind, &value.kind) {
                    (ExprKind::Var(_), ExprKind::Value(_)) => {
                        self.moving = outer.clone();
                        w.clear();
                        self.whole(value, to)
                    }
                    (ExprKind::Var(_), _) => self.eval_in(value, Some(to)),
                    _ => {
                        self.operands(&[value, target], Some(to));
                        Val::Other
                    }
                };
                self.moving = outer;
                for n in &w {
                    self.set(n, None);
                }
                if let ExprKind::Var(n) = &target.kind {
                    self.set(n, Some(v));
                } else if let Some(n) = crate::check::root_name(target) {
                    self.set(n, None);
                }
            }
            StmtKind::Expr(e) => {
                self.whole(e, to);
            }
            StmtKind::Return(v) => {
                let v = v.as_ref().map_or(Val::Other, |e| self.whole(e, to));
                if !self.dead {
                    self.returned(to, v);
                }
                self.dead = true;
            }
            StmtKind::Give(e) => {
                let v = self.whole(e, to);
                if !self.dead {
                    self.give(v);
                }
                self.dead = true;
            }
            StmtKind::If { cond, then_block, else_block } => {
                let c = self.whole(cond, to);
                let (depth, facts, dead) = (self.env.len(), self.facts.len(), self.dead);
                let before = self.env.clone();
                let mut paths = Vec::new();
                for (want, b) in [(true, Some(then_block)), (false, else_block.as_ref())] {
                    self.env = before.clone();
                    self.facts.truncate(facts);
                    self.dead = dead;
                    self.branch(&c, want, cond.span);
                    if let (false, Some(b)) = (self.dead, b) {
                        self.block(b, to);
                    }
                    if !self.dead {
                        paths.push(self.path(depth, facts));
                    }
                }
                self.join(paths, facts, place, s.span);
            }
            StmtKind::Match { scrutinee, arms } => {
                self.whole(scrutinee, to);
                let (depth, facts, dead) = (self.env.len(), self.facts.len(), self.dead);
                let before = self.env.clone();
                let mut paths = Vec::new();
                for arm in arms {
                    self.env = before.clone();
                    self.facts.truncate(facts);
                    self.dead = dead;
                    let key = arm as *const MatchArm as usize;
                    for n in arm.pattern.binding_names() {
                        let ty = self.locals.arms.get(&(key, n.clone())).cloned();
                        let owned = !matches!(ty, Some(Type::Ref(..)));
                        self.declare(&n, ty, None);
                        if let (false, Some(b)) = (owned, self.env.last_mut()) {
                            b.owned = false;
                        }
                    }
                    self.block(&arm.body, to);
                    if !self.dead {
                        paths.push(self.path(depth, facts));
                    }
                }
                self.env = before;
                self.join(paths, facts, place, s.span);
            }
            StmtKind::Block(b) => self.block(b, to),
            StmtKind::Break | StmtKind::Continue => {
                if let (false, Some((depth, facts))) = (self.dead, self.loops.last().map(|l| (l.depth, l.facts))) {
                    let p = self.path(depth, facts);
                    if let Some(l) = self.loops.last_mut() {
                        if matches!(s.kind, StmtKind::Break) { l.breaks.push(p) } else { l.continues.push(p) }
                    }
                }
                self.dead = true;
            }
            StmtKind::While { cond, invariants, body, .. } => self.repeat(s, cond, invariants, body, to),
        }
    }

    fn repeat(&mut self, s: &'a Stmt, cond: &'a Expr, invariants: &'a [Expr], body: &'a Block, to: &ReturnTo<'a>) {
        let place = s as *const Stmt as usize;
        // On the way in.
        for (i, inv) in invariants.iter().enumerate() {
            self.oblige_clause(Kind::Invariant, (place, i), inv);
        }
        let mut kept = Vec::new();
        for g in self.evidence.guesses(place, true) {
            if self.guessed(&g).is_some_and(|c| self.proved(&c).is_some()) {
                kept.push(g);
            }
        }
        // At the head, on any round: what the loop writes can be anything the
        // guesses and invariants allow.
        let depth = self.env.len();
        let mut w = Names::new();
        self.written(cond, &mut w);
        self.written_block(body, &mut w);
        for n in &w {
            self.set(n, None);
        }
        for g in &kept {
            if let Some(c) = self.guessed(g) {
                self.know(c, "every round", s.span);
            }
        }
        for inv in invariants {
            let c = self.clause(inv, false);
            self.assume(&c, "invariant", inv.span);
        }
        let c = self.whole(cond, to);
        // One round.
        let (head, facts, dead) = (self.env.clone(), self.facts.len(), self.dead);
        self.loops.push(Loop { depth, facts, breaks: Vec::new(), continues: Vec::new() });
        self.branch(&c, true, cond.span);
        if !self.dead {
            self.block(body, to);
        }
        let last = if self.dead { None } else { Some(self.path(depth, facts)) };
        let Some(ended) = self.loops.pop() else { return };
        for p in ended.continues.into_iter().chain(last) {
            self.env = p.env;
            self.facts.truncate(facts);
            self.facts.extend(p.facts);
            self.dead = false;
            for g in &kept {
                if !self.guessed(g).is_some_and(|c| self.proved(&c).is_some()) {
                    self.wrong.push((place, g.clone()));
                }
            }
            for (i, inv) in invariants.iter().enumerate() {
                self.oblige_clause(Kind::Invariant, (place, i), inv);
            }
        }
        // On the way out: the condition is false, or there was a `break`.
        self.env = head;
        self.facts.truncate(facts);
        self.dead = dead;
        self.branch(&c, false, cond.span);
        let mut paths = ended.breaks;
        if !self.dead {
            paths.push(self.path(depth, facts));
        }
        self.join(paths, facts, place, s.span);
    }

    /// The function ends here with `v`.
    fn returned(&mut self, to: &ReturnTo<'a>, v: Val) {
        if to.f.ensures.is_empty() {
            return;
        }
        // Only parameters and constants are in scope in the clauses.
        let here = self.env.clone();
        self.env.truncate(to.depth);
        let v = self.fitting("result", Some(&to.f.ret), Some(v));
        self.env.push(Binding { name: "result".into(), ty: Some(to.f.ret.clone()), val: v, owned: true });
        for (i, c) in to.f.ensures.iter().enumerate() {
            self.oblige_clause(Kind::Ensures, (c as *const Expr as usize, i), c);
        }
        self.env = here;
    }
}

struct ReturnTo<'a> {
    f: &'a FnDecl,
    /// How many bindings are constants and parameters.
    depth: usize,
}

/// The expressions of a statement, without those of blocks inside it.
fn own_exprs(s: &Stmt) -> Vec<&Expr> {
    match &s.kind {
        StmtKind::Let { init: e, .. }
        | StmtKind::Expr(e)
        | StmtKind::Give(e)
        | StmtKind::Return(Some(e))
        | StmtKind::If { cond: e, .. }
        | StmtKind::While { cond: e, .. }
        | StmtKind::Match { scrutinee: e, .. } => vec![e],
        StmtKind::Assign { target, value } => vec![target, value],
        StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue | StmtKind::Block(_) => Vec::new(),
    }
}

/// Runs `f` on every statement in a block, also those of values inside expressions,
/// but not those of closures.
fn each_stmt<'b>(b: &'b Block, f: &mut dyn FnMut(&'b Stmt)) {
    fn values<'b>(e: &'b Expr, f: &mut dyn FnMut(&'b Stmt)) {
        if let ExprKind::Value(b) = &e.kind {
            each_stmt(b, f);
        }
        e.children().into_iter().for_each(|x| values(x, f));
    }
    for s in &b.stmts {
        f(s);
        own_exprs(s).into_iter().for_each(|e| values(e, f));
        match &s.kind {
            StmtKind::If { then_block, else_block, .. } => {
                each_stmt(then_block, f);
                else_block.iter().for_each(|b| each_stmt(b, f));
            }
            StmtKind::While { body: b, .. } | StmtKind::Block(b) => each_stmt(b, f),
            StmtKind::Match { arms, .. } => arms.iter().for_each(|a| each_stmt(&a.body, f)),
            _ => {}
        }
    }
}

impl Kernel<'_, '_> {
    /// Every variable that evaluating `e` may write.
    fn written(&self, e: &Expr, out: &mut Names) {
        let mut root = |x: &Expr| out.extend(crate::check::root_name(x).map(str::to_string));
        match &e.kind {
            ExprKind::Borrow(x, true) => root(x),
            ExprKind::MethodCall(x, _, _) => root(x),
            ExprKind::Closure(c) => self.written_block(&c.body, out),
            ExprKind::Value(b) => self.written_block(b, out),
            _ => {}
        }
        for x in e.children() {
            match &x.kind {
                // A `&mut` parameter is handed on by its name alone.
                ExprKind::Var(n) if self.refs.contains(n) => {
                    if matches!(e.kind, ExprKind::Call(..) | ExprKind::CallValue(..) | ExprKind::MethodCall(..)) {
                        out.insert(n.clone());
                    }
                }
                _ => self.written(x, out),
            }
        }
    }

    fn written_block(&self, b: &Block, out: &mut Names) {
        each_stmt(b, &mut |s| {
            own_exprs(s).into_iter().for_each(|e| self.written(e, out));
            if let StmtKind::Assign { target, .. } = &s.kind {
                out.extend(crate::check::root_name(target).map(str::to_string));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rng(u64);

    impl Rng {
        fn below(&mut self, n: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % n as u64) as usize
        }

        fn number(&mut self, far: i128) -> i128 {
            self.below(2 * far as usize + 1) as i128 - far
        }

        fn sum(&mut self) -> Lin {
            let mut l = Lin::int(self.number(3));
            for s in 0..2 {
                l = l.plus(self.number(2), &Lin::sym(s)).unwrap();
            }
            l
        }

        fn claim(&mut self, depth: usize) -> Claim {
            let some = |r: &mut Rng| (0..r.below(3)).map(|_| r.claim(depth - 1)).collect();
            match self.below(if depth > 0 { 5 } else { 3 }) {
                0 | 1 => Claim::AtMost(self.sum()),
                2 => Claim::NonZero(self.sum()),
                3 => Claim::All(some(self)),
                _ => Claim::Any(some(self)),
            }
        }

        fn proof(&mut self, depth: usize) -> Proof {
            match self.below(if depth > 0 { 7 } else { 3 }) {
                0 => Proof::Known(self.below(4)),
                1 | 2 => {
                    let one = |r: &mut Rng| {
                        let what = match r.below(4) {
                            0 => Use::Low(r.below(3)),
                            1 => Use::High(r.below(3)),
                            _ => Use::Fact(r.below(4)),
                        };
                        // Mostly factors that are allowed.
                        (what, if r.below(8) == 0 { r.number(2) } else { r.below(3) as i128 })
                    };
                    Proof::Sum { scale: self.below(4) as i128 - (self.below(9) == 0) as i128, uses: (0..self.below(4)).map(|_| one(self)).collect() }
                }
                3 => Proof::Above(Box::new(self.proof(depth - 1))),
                4 => Proof::Below(Box::new(self.proof(depth - 1))),
                5 => Proof::All((0..self.below(3)).map(|_| self.proof(depth - 1)).collect()),
                _ => Proof::Pick(self.below(3), Box::new(self.proof(depth - 1))),
            }
        }
    }

    fn value(l: &Lin, at: &[i128]) -> i128 {
        l.constant + l.terms.iter().map(|(s, k)| k * at[*s]).sum::<i128>()
    }

    fn is_true(c: &Claim, at: &[i128]) -> bool {
        match c {
            Claim::AtMost(l) => value(l, at) <= 0,
            Claim::NonZero(l) => value(l, at) != 0,
            Claim::All(list) => list.iter().all(|c| is_true(c, at)),
            Claim::Any(list) => list.iter().any(|c| is_true(c, at)),
            Claim::Unknown => false,
        }
    }

    /// Whatever proof is accepted, the claim is true for all integers for which the
    /// facts are.
    #[test]
    fn accepted_proofs_are_right() {
        let mut r = Rng(0x9e37_79b9_7f4a_7c15);
        let (mut accepted, mut contradictions) = (0, 0);
        for _ in 0..3_000_000 {
            let symbols: Vec<Symbol> = (0..2)
                .map(|i| {
                    let lo = r.number(4);
                    Symbol { name: format!("s{}", i), lo, hi: lo + r.below(5) as i128 }
                })
                .collect();
            let facts: Vec<Fact> = (0..r.below(4))
                .map(|_| {
                    let l = r.sum();
                    let claim = if r.below(4) == 0 { Claim::NonZero(l) } else { Claim::AtMost(l) };
                    Fact { claim, why: "test", span: Span::default() }
                })
                .collect();
            let view = View { symbols: &symbols, facts: &facts };
            let (claim, proof) = (r.claim(1), r.proof(2));
            if !view.holds(&claim, &proof) {
                continue;
            }
            accepted += 1;
            let mut possible = false;
            for a in symbols[0].lo..=symbols[0].hi {
                for b in symbols[1].lo..=symbols[1].hi {
                    if facts.iter().all(|f| is_true(&f.claim, &[a, b])) {
                        possible = true;
                        assert!(is_true(&claim, &[a, b]), "{:?}\n{:?}\n{:?}\n{:?}\nat {} {}", claim, proof, facts, symbols, a, b);
                    }
                }
            }
            contradictions += !possible as usize;
        }
        assert!(accepted > 10_000 && contradictions > 1_000, "{} {}", accepted, contradictions);
    }

    #[test]
    fn negation_is_exact() {
        let mut r = Rng(77);
        for _ in 0..100_000 {
            let c = r.claim(2);
            let n = c.negate().unwrap();
            let at = [r.number(5), r.number(5)];
            assert_ne!(is_true(&c, &at), is_true(&n, &at), "{:?}", c);
        }
    }

    /// Numbers near the limits of `i128` are refused, not wrapped.
    #[test]
    fn large_numbers_prove_nothing() {
        let symbols = [Symbol { name: "x".into(), lo: MIN, hi: MAX }];
        let view = View { symbols: &symbols, facts: &[] };
        let claim = Claim::AtMost(Lin::sym(0));
        for k in [i128::MAX, i128::MIN, i128::MAX / 2 + 1, 1 << 126] {
            for scale in [k, 1, 0] {
                for u in [Use::Low(0), Use::High(0)] {
                    assert!(!view.holds(&claim, &Proof::Sum { scale, uses: vec![(u, k)] }));
                    assert!(!view.holds(&claim, &Proof::Sum { scale, uses: vec![(u, k), (Use::Low(0), 1)] }));
                }
            }
        }
    }
}
