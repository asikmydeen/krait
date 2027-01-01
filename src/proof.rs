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
//! - An invariant is a fact at the head of its loop if it is proved on the way in and after
//!   every round. One that only a solver believes is none, so no proof rests on it.
//! - A variable that something else may write (a `&mut` kept in another variable,
//!   a closure) is a new symbol each time it is read.
//! - Text and buffers are known by their length. No value of these ever gets longer or
//!   shorter: what appends to a `String` gives a variable another value.
//! - A value of an enum, struct or tuple is a term: a variant with its fields, or some
//!   value. `match` finds out more about one of the second kind.
//! - In an arm, a number or `bool` is what the pattern says and the guard is true. The arms before
//!   it were not the right ones: the value has another shape, or the guard was false.
//! - A call of a function that `logic.rs` accepts stands for the value that its
//!   definition gives, the same one for the same arguments. The definition is
//!   followed as far as facts decide which way it goes, a few steps at a time.

use crate::ast::*;
use crate::range::LocalTypes;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::rc::Rc;

type Names = BTreeSet<String>;

pub type Sym = usize;

/// No text or buffer has more elements: processes do not have more memory to
/// address. `saanru_span` refuses a longer one from outside.
pub const LONGEST: i128 = 1 << 47;

/// The most elements `buffer_filled` makes.
pub const LARGEST_BUFFER: i128 = 1 << 32;

/// What a guess calls the length of the text or buffer `name`: `name.len`.
pub const LENGTH: &str = ".len";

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
    pub fn at_most(a: &Lin, b: &Lin) -> Option<Claim> {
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
    /// `NO_LOW` and `NO_HIGH` where there is no limit.
    pub lo: i128,
    pub hi: i128,
}

pub const NO_LOW: i128 = i128::MIN;
pub const NO_HIGH: i128 = i128::MAX;

#[derive(Clone, Debug)]
pub struct Fact {
    /// `AtMost` or `NonZero`.
    pub claim: Claim,
    pub why: &'static str,
    pub span: Span,
    /// What else is known, that is not about numbers.
    note: Option<Note>,
}

/// These come and go with the facts around them.
#[derive(Clone, Debug)]
enum Note {
    /// The value with this number is the other one.
    Is(usize, Rc<Data>),
    /// Everything that the definition says about this application is known.
    Unfolded(usize),
    /// The program computes this application, so all its checks passed.
    Ran(usize),
}

/// A value of an enum, a struct or a tuple.
#[derive(Clone, Debug, PartialEq)]
enum Data {
    /// Some value, by its place in `Kernel::values`.
    Some(usize),
    /// A variant, or a struct (by its name) or tuple with these fields.
    Made(String, Vec<Val>),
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
            Use::Low(s) => {
                let lo = self.symbols.get(s)?.lo;
                (lo != NO_LOW).then(|| Lin { terms: vec![(s, -1)], constant: lo })
            }
            Use::High(s) => {
                let hi = self.symbols.get(s)?.hi;
                if hi == NO_HIGH {
                    return None;
                }
                Some(Lin { terms: vec![(s, 1)], constant: hi.checked_neg()? })
            }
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
    /// For an invariant: it is proved if the other ones that are not are taken for granted.
    pub given: bool,
    /// One for each way to get there. Only filled in on request.
    pub parts: Vec<Part>,
}

#[derive(Clone, Debug, PartialEq)]
enum Val {
    Int(Lin),
    Bool(Claim),
    /// Text or a buffer with this many bytes or elements.
    Sized(Lin),
    /// Only while `Program::logic` says so.
    Data(Rc<Data>),
    Other,
}

/// `name(args)`, for a function in `Program::logic`, `min`, `max` or `abs`.
struct Application<'a> {
    name: String,
    /// None for a builtin.
    f: Option<&'a FnDecl>,
    args: Vec<Val>,
    result: Val,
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
    pub enums: &'a HashMap<String, Vec<(String, Vec<Type>)>>,
    /// The functions whose definitions can be used, and whether fields matter.
    pub logic: &'a crate::logic::Logic,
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
    /// None when the value is what the function returns.
    gives: Vec<Option<(usize, usize, Option<Type>, Vec<Path>)>>,
    /// How many bindings are constants of the program.
    consts: usize,
    /// Inside a contract clause, which makes no obligations.
    clause: bool,
    /// But the function evaluates this one, so its arithmetic and indexes do.
    evaluated: bool,
    /// How many callees' contracts the current one is inside of.
    inside: usize,
    /// What is read also runs, so what follows can rely on it not having trapped.
    /// Not so for a clause that is to be proved, nor for an invariant.
    runs: bool,
    /// What is read runs, or nothing that is claimed about it matters: a clause that
    /// is to be proved is still evaluated. Not so for an invariant.
    ends: bool,
    /// The part of a definition being read is one that a run goes through.
    sure: bool,
    /// The operation being read computes a `u64`.
    unsigned: bool,
    /// Guesses that hold on the way into a loop but not on every round.
    wrong: Vec<(usize, Guess)>,
    /// Invariants that are not proved, by the address of the loop.
    open: &'e HashSet<(usize, usize)>,
    /// How often a proof was asked for, and how often of that to follow definitions.
    asked: usize,
    spent: usize,
    /// The types of values about which nothing else is known everywhere.
    values: Vec<Type>,
    /// Each means a value that exists, so none is ever forgotten.
    applied: Vec<Application<'a>>,
    out: Vec<Obligation<'a>>,
    found: HashMap<(Kind, (usize, usize)), usize>,
    /// Proofs that were offered and are wrong.
    pub refused: usize,
}

const MIN: i128 = i64::MIN as i128;
const MAX: i128 = i64::MAX as i128;

/// Derives the obligations of `f` and checks the evidence for each. Also returns how
/// many proofs were offered that are wrong. A program is refused for an invariant that is
/// not proved, unless a solver believes it.
pub fn check<'a>(
    f: &'a FnDecl,
    program: Program<'a>,
    locals: &'a LocalTypes,
    evidence: &mut dyn Evidence,
    believed: &dyn Fn(Span) -> bool,
    keep: bool,
) -> (Vec<Obligation<'a>>, usize) {
    let (mut refused, mut restarts) = (0, 0);
    let mut open = HashSet::new();
    // Not even proved if all invariants are taken for granted.
    let mut doubtful = HashSet::new();
    loop {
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
            evaluated: false,
            inside: 0,
            runs: true,
            ends: true,
            sure: false,
            unsigned: false,
            wrong: Vec::new(),
            open: &open,
            asked: 0,
            spent: 0,
            values: Vec::new(),
            applied: Vec::new(),
            out: Vec::new(),
            found: HashMap::new(),
            refused: 0,
        };
        k.function(f);
        refused += k.refused;
        let (mut out, wrong) = (k.out, k.wrong);
        // Whatever rested on something wrong or open is void: start over without it.
        if !wrong.is_empty() {
            restarts += 1;
            if restarts == 20 {
                return (Vec::new(), refused + 1);
            }
            for (place, g) in wrong {
                evidence.withdraw(place, &g);
            }
            open.clear();
            continue;
        }
        let missing = || out.iter().filter(|o| o.kind == Kind::Invariant && !o.proved);
        if open.is_empty() {
            doubtful = missing().map(|o| o.place).collect();
        }
        // Then nobody needs to know what holds without it.
        let is_refused = missing().any(|o| doubtful.contains(&o.place) && !believed(o.span));
        let before = open.len();
        open.extend(missing().map(|o| o.place));
        if is_refused || open.len() == before {
            for o in &mut out {
                if o.kind == Kind::Invariant {
                    o.given = !doubtful.contains(&o.place);
                } else {
                    o.proved &= !is_refused;
                }
            }
            return (out, refused);
        }
    }
}

/// An integer or a reference to one, which reads like it.
fn number(t: &Type) -> Option<&Type> {
    match t {
        Type::Ref(inner, _) if inner.is_integer() => Some(inner),
        t if t.is_integer() => Some(t),
        _ => None,
    }
}

/// Text or a buffer, or a reference to one.
pub fn is_sized(t: &Type) -> bool {
    let t = if let Type::Ref(x, _) = t { x } else { t };
    matches!(t, Type::Str | Type::String) || matches!(t, Type::App(n, _) if n == "Buffer")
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
            None if ty.is_some_and(is_sized) => Val::Sized(self.fresh(&format!("{}{}", name, LENGTH), 0, LONGEST)),
            None => ty.and_then(|t| self.unknown(name, t)).unwrap_or(Val::Other),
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
            (Some(Val::Sized(l)), Some(t)) if is_sized(t) => Val::Sized(l),
            (Some(Val::Data(d)), Some(t)) if self.plain(t) => Val::Data(d),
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
            self.facts.push(Fact { claim, why, span, note: None });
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
        self.asked += 1;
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
        let evaluated = self.evaluated && self.inside == 0 && matches!(kind, Kind::Arithmetic | Kind::Bounds);
        if self.clause && !evaluated {
            return;
        }
        let mut proof = self.proved(&claim);
        for all in [false, true] {
            if proof.is_none() && self.unfold(&claim, all, at.span) {
                proof = self.proved(&claim);
            }
        }
        let proved = proof.is_some();
        let part = proof.filter(|_| self.keep).map(|p| self.part(claim, p));
        let i = *self.found.entry((kind, place)).or_insert_with(|| {
            self.out.push(Obligation { kind, place, span: at.span, at, callee: None, proved: true, given: true, parts: Vec::new() });
            self.out.len() - 1
        });
        self.out[i].proved &= proved;
        self.out[i].parts.extend(part);
    }

    /// The same for a contract clause.
    fn oblige_clause(&mut self, kind: Kind, place: (usize, usize), c: &'a Expr) {
        let (facts, dead) = (self.facts.len(), self.dead);
        let ends = std::mem::replace(&mut self.ends, kind != Kind::Invariant);
        self.evaluated = kind == Kind::Ensures;
        let claim = self.clause(c, false);
        self.evaluated = false;
        self.ends = ends;
        self.oblige(kind, place, c, claim);
        self.facts.truncate(facts);
        self.dead = dead;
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
            if copied(b).is_none() {
                return self.value(e, b, to);
            }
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
            ExprKind::Str(s) => Val::Sized(Lin::int(s.len() as i128)),
            ExprKind::Var(n) => match self.made(n, Vec::new()) {
                Some(v) => v,
                None => self.read(n),
            },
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
            ExprKind::Value(b) => match (copied(b), to) {
                (Some(x), _) => self.eval_in(x, to),
                (None, Some(to)) => self.value(e, b, to),
                (None, None) => Val::Other,
            },
            ExprKind::Closure(_) => Val::Other,
            ExprKind::Field(x, name) => {
                let v = self.eval_in(x, to);
                if let Some(v) = self.field(&v, name) {
                    return v;
                }
                let ty = self.type_of(e);
                self.any("field", ty.as_ref())
            }
            ExprKind::Call(name, args) if name == "assert" && args.len() == 2 && !self.program.fns.contains_key(name) => {
                let ok = self.eval_in(&args[0], to);
                // The message is only made when `ok` is false, as `b` in `a || b`.
                let (start, dead) = (self.facts.len(), self.dead);
                self.branch(&ok, false, args[0].span);
                self.eval_in(&args[1], to);
                self.facts.truncate(start);
                self.dead = dead;
                self.call(name, args, vec![ok, Val::Other], e)
            }
            ExprKind::Call(name, args) => {
                let list: Vec<&'a Expr> = args.iter().collect();
                let vals = self.operands(&list, to);
                match self.made(name, vals.clone()) {
                    Some(v) => v,
                    None => self.call(name, args, vals, e),
                }
            }
            ExprKind::StructLit(name, _, fields) if self.plain(&Type::Named(name.clone())) => {
                let list: Vec<&'a Expr> = fields.iter().map(|(_, x)| x).collect();
                let vals = self.operands(&list, to);
                let given = fields.iter().map(|(n, _)| n.as_str()).zip(vals).collect();
                self.record(name, given).unwrap_or(Val::Other)
            }
            ExprKind::TupleLit(items) if self.program.logic.data && !items.is_empty() => {
                let vals = self.operands(&e.children(), to);
                // Without its type, only from parts that say what they are.
                let known = vals.iter().all(|v| match v {
                    Val::Int(_) | Val::Data(_) => true,
                    Val::Bool(c) => is_whole(c),
                    _ => false,
                });
                if known { Val::Data(Rc::new(Data::Made(String::new(), vals))) } else { Val::Other }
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
        if let ("buffer_get" | "buffer_set" | "str_byte", [of, i, ..]) = (builtin, vals.as_slice()) {
            let inside = match (of, i) {
                (Val::Sized(n), Val::Int(i)) => {
                    let ends = [Claim::at_most(&Lin::int(0), i), Claim::below(i, n)];
                    ends.into_iter().collect::<Option<_>>().map_or(Claim::Unknown, Claim::All)
                }
                _ => Claim::Unknown,
            };
            self.oblige(Kind::Bounds, (e as *const Expr as usize, 0), e, inside.clone());
            if self.runs {
                self.assume(&inside, "index", e.span);
            }
        }
        match (builtin, args, vals.as_slice()) {
            ("len" | "buffer_len" | "str_len", [_], [Val::Sized(n)]) => return Val::Int(n.clone()),
            ("buffer_filled", [_, _], [Val::Int(n), _]) => {
                let fits = Claim::within(n, 0, LARGEST_BUFFER).unwrap_or(Claim::Unknown);
                self.oblige(Kind::Bounds, (e as *const Expr as usize, 0), e, fits.clone());
                if !self.runs {
                    return Val::Other;
                }
                self.assume(&fits, "buffer_filled", e.span);
                return Val::Sized(n.clone());
            }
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
                self.same_as("abs", &[x], &r, e.span);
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
                self.same_as(builtin, &[x, y], &r, e.span);
                return Val::Int(r);
            }
            _ => {}
        }
        let Some(callee) = self.program.fns.get(name).copied() else { return Val::Other };
        let result = match self.logical(callee, &vals) {
            Some((i, v)) => {
                if self.ends {
                    self.ran(i, e.span);
                }
                v
            }
            None => self.any("result", Some(&callee.ret)),
        };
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
            let of = n.strip_suffix(LENGTH);
            match (&self.env[self.find(of.unwrap_or(n))?], of) {
                (Binding { val: Val::Int(v), owned: true, .. }, None) => l = l.plus(*k, v)?,
                (Binding { val: Val::Sized(v), owned: true, .. }, Some(_)) => l = l.plus(*k, v)?,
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
        self.gives.push(Some((depth, facts, ty, Vec::new())));
        self.block(b, to);
        if !self.dead {
            self.give(Val::Other);
        }
        let paths = self.gives.pop().flatten().map(|g| g.3).unwrap_or_default();
        self.env.truncate(depth);
        self.join(paths, facts, b as *const Block as usize, e.span);
        // Every path has the result as its last binding.
        let v = if self.env.len() > depth { self.env.pop().map(|b| b.val) } else { None };
        self.env.truncate(depth);
        v.unwrap_or(Val::Other)
    }

    fn give(&mut self, v: Val) {
        let Some(Some((depth, facts, ty, _))) = self.gives.last() else { return };
        let (depth, facts, ty) = (*depth, *facts, ty.clone());
        let mut p = self.path(depth, facts);
        let val = self.fitting(RESULT, ty.as_ref(), Some(v));
        p.env.push(Binding { name: RESULT.into(), ty, val, owned: true });
        if let Some(Some(g)) = self.gives.last_mut() {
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
            // Each way to a result is looked at by itself.
            StmtKind::Return(Some(Expr { kind: ExprKind::Value(b), .. })) if !to.f.ensures.is_empty() && copied(b).is_none() => {
                self.gives.push(None);
                self.block(b, to);
                self.gives.pop();
                self.dead = true;
            }
            StmtKind::Give(Expr { kind: ExprKind::Value(b), .. }) if matches!(self.gives.last(), Some(None)) && copied(b).is_none() => {
                self.block(b, to);
                self.dead = true;
            }
            StmtKind::Give(e) if matches!(self.gives.last(), Some(None)) => {
                let v = self.whole(e, to);
                if !self.dead {
                    self.returned(to, v);
                }
                self.dead = true;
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
                let seen = self.whole(scrutinee, to);
                arms.iter().for_each(|a| self.open_up(&seen, &a.pattern));
                let (depth, facts, dead) = (self.env.len(), self.facts.len(), self.dead);
                let mut before = self.env.clone();
                let mut paths = Vec::new();
                let mut decided = false;
                // Why none of the arms before was the one.
                let mut missed: Vec<(Claim, Span)> = Vec::new();
                for arm in arms {
                    self.env = before.clone();
                    self.facts.truncate(facts);
                    self.dead = dead;
                    // That a number is not 0 says more once it is known on which side it can be.
                    let (last, first): (Vec<_>, Vec<_>) = missed.iter().partition(|(c, _)| matches!(c, Claim::NonZero(_)));
                    for (c, span) in first.into_iter().chain(last) {
                        self.assume(c, "another arm", *span);
                    }
                    let key = arm as *const MatchArm as usize;
                    let (fit, mut miss) = self.shape(&seen, &arm.pattern);
                    self.assume(&fit, "pattern", arm.span);
                    if self.dead {
                        continue;
                    }
                    let mut parts;
                    match self.fits(&seen, &arm.pattern, arm.span) {
                        _ if decided => continue,
                        Fits::Never => continue,
                        Fits::Always(p) => {
                            // Not the one only because of its guard.
                            (decided, parts, miss) = (arm.guard().is_none(), p, Claim::Any(Vec::new()));
                        }
                        Fits::Maybe(p) => parts = p,
                    }
                    for n in arm.pattern.binding_names() {
                        let ty = self.locals.arms.get(&(key, n.clone())).cloned();
                        let owned = !matches!(ty, Some(Type::Ref(..)));
                        let v = parts.remove(&n);
                        self.declare(&n, ty, v);
                        if let (false, Some(b)) = (owned, self.env.last_mut()) {
                            b.owned = false;
                        }
                    }
                    self.told(&arm.pattern, arm.span);
                    if let Some(guard) = arm.guard() {
                        let c = self.whole(guard, to);
                        self.branch(&c, true, guard.span);
                        miss = one_of(vec![miss, c.claim().negate().unwrap_or(Claim::Unknown)]);
                        // It ran also if another arm is the right one.
                        let mut w = Names::new();
                        self.written(guard, &mut w);
                        for b in before.iter_mut().filter(|b| w.contains(&b.name)) {
                            b.val = self.any(&b.name, b.ty.as_ref());
                        }
                    }
                    if arms.len() <= FEW_ARMS {
                        missed.push((miss, arm.span));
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
            // Read with the `match` it belongs to.
            StmtKind::Guard(_) => {}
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
        for (_, inv) in invariants.iter().enumerate().filter(|(i, _)| !self.open.contains(&(place, *i))) {
            let ends = std::mem::replace(&mut self.ends, false);
            let c = self.clause(inv, false);
            self.ends = ends;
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
        | StmtKind::Guard(e)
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
pub fn each_stmt<'b>(b: &'b Block, f: &mut dyn FnMut(&'b Stmt)) {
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

/// `x`, when the block is what `x.clone()` stands for: `{ let r = &x; r }`.
fn copied(b: &Block) -> Option<&Expr> {
    let [Stmt { kind: StmtKind::Let { name, init, .. }, .. }, Stmt { kind: StmtKind::Give(last), .. }] = b.stmts.as_slice() else {
        return None;
    };
    match (&init.kind, &last.kind) {
        (ExprKind::Borrow(x, false), ExprKind::Var(n)) if n == name && matches!(x.kind, ExprKind::Var(_)) => Some(x),
        _ => None,
    }
}

// --- data ------------------------------------------------------------------

/// Whether a value can be what a pattern describes, and what it binds.
enum Fits {
    Never,
    Always(HashMap<String, Val>),
    Maybe(HashMap<String, Val>),
}

/// Each arm of a `match` can rely on what the others did not take, if there are no more than these.
const FEW_ARMS: usize = 16;

/// Steps through definitions that are followed at most, for one obligation.
const ROUNDS: usize = 8;
const MANY_APPLICATIONS: usize = 300;
/// Proofs that are asked for at most while following definitions: for one
/// obligation, and in one function. A count, so that evidence always gives the same.
const FOR_ONE: usize = 400;
const FOR_ALL: usize = 4000;

fn claim_symbols(c: &Claim, out: &mut Vec<Sym>) {
    match c {
        Claim::AtMost(l) | Claim::NonZero(l) => out.extend(l.terms.iter().map(|(s, _)| *s)),
        Claim::All(cs) | Claim::Any(cs) => cs.iter().for_each(|c| claim_symbols(c, out)),
        Claim::Unknown => {}
    }
}

fn yes() -> Claim {
    Claim::All(Vec::new())
}

/// That one of the claims holds, without those that never do.
fn one_of(mut all: Vec<Claim>) -> Claim {
    all.retain(|c| !matches!(c, Claim::Any(none) if none.is_empty()));
    if all.len() == 1 { all.remove(0) } else { Claim::Any(all) }
}

/// Whether nothing in it is left open.
fn is_whole(c: &Claim) -> bool {
    match c {
        Claim::Unknown => false,
        Claim::All(cs) | Claim::Any(cs) => cs.iter().all(is_whole),
        _ => true,
    }
}

impl<'a> Kernel<'a, '_> {
    /// Whether values of the type are followed: none are when no contract could use it.
    fn plain(&self, t: &Type) -> bool {
        let t = if let Type::Ref(x, _) = t { x } else { t };
        self.program.logic.data
            && matches!(t, Type::Named(_) | Type::Tuple(_))
            && crate::logic::is_plain(t, self.program.structs, self.program.enums)
    }

    /// Any value of a type that is no number.
    fn unknown(&mut self, name: &str, t: &Type) -> Option<Val> {
        let t = if let Type::Ref(x, _) = t { x } else { t };
        if *t == Type::Bool && self.program.logic.data {
            let l = Lin::int(1).plus(-1, &self.fresh(name, 0, 1))?;
            return Some(Val::Bool(Claim::AtMost(l)));
        }
        self.plain(t).then(|| {
            self.values.push(t.clone());
            Val::Data(Rc::new(Data::Some(self.values.len() - 1)))
        })
    }

    /// `v`, or any value of the type where nothing is known: what is compared later
    /// must stand for one value.
    fn definite(&mut self, name: &str, t: &Type, v: Val) -> Option<Val> {
        match v {
            Val::Int(l) if number(t).is_some() => Some(Val::Int(l)),
            Val::Bool(c) if is_whole(&c) => Some(Val::Bool(c)),
            Val::Data(d) if self.plain(t) => Some(Val::Data(d)),
            _ => Some(self.any(name, Some(t))).filter(|v| *v != Val::Other),
        }
    }

    /// The enum value that `name` makes, when it is a variant.
    fn made(&mut self, name: &str, vals: Vec<Val>) -> Option<Val> {
        let types = crate::logic::payload(name, self.program.enums)?;
        if types.len() != vals.len() || !self.plain(&Type::Named(name.rsplit_once("::")?.0.to_string())) {
            return None;
        }
        let vals = types.iter().zip(vals).map(|(t, v)| self.definite("part", t, v)).collect::<Option<_>>()?;
        Some(Val::Data(Rc::new(Data::Made(name.to_string(), vals))))
    }

    fn record(&mut self, name: &str, mut given: HashMap<&str, Val>) -> Option<Val> {
        let fields = self.program.structs.get(name)?;
        let vals = fields.iter().map(|(n, t)| {
            let v = given.remove(n.as_str())?;
            self.definite(n, t, v)
        });
        let vals = vals.collect::<Option<_>>()?;
        Some(Val::Data(Rc::new(Data::Made(name.to_string(), vals))))
    }

    /// The most that is known here of what a value is.
    fn seen(&self, d: &Rc<Data>) -> Rc<Data> {
        let mut d = d.clone();
        // Paths that contradict themselves could go in a circle.
        for _ in 0..64 {
            let Data::Some(i) = &*d else { break };
            let next = self.facts.iter().find_map(|f| match &f.note {
                Some(Note::Is(j, x)) if j == i => Some(x.clone()),
                _ => None,
            });
            match next {
                Some(x) => d = x,
                None => break,
            }
        }
        d
    }

    fn note(&mut self, note: Note, span: Span) {
        self.facts.push(Fact { claim: yes(), why: "definition", span, note: Some(note) });
    }

    /// Whether these are the same value, as far as it shows without a proof.
    fn same(&self, a: &Val, b: &Val, depth: usize) -> bool {
        match (a, b) {
            (Val::Int(a), Val::Int(b)) => a == b,
            (Val::Bool(a), Val::Bool(b)) => a == b && is_whole(a),
            (Val::Data(a), Val::Data(b)) => {
                if a == b {
                    return true;
                }
                match (&*self.seen(a), &*self.seen(b)) {
                    (Data::Some(i), Data::Some(j)) => i == j,
                    (Data::Made(n, xs), Data::Made(m, ys)) => {
                        n == m && depth > 0 && xs.len() == ys.len() && xs.iter().zip(ys).all(|(x, y)| self.same(x, y, depth - 1))
                    }
                    _ => false,
                }
            }
            _ => false,
        }
    }

    fn field(&mut self, v: &Val, name: &str) -> Option<Val> {
        let Val::Data(d) = v else { return None };
        let seen = self.seen(d);
        let (names, types): (Vec<String>, Vec<Type>) = match &*seen {
            Data::Some(i) => match self.values[*i].clone() {
                Type::Named(n) => self.program.structs.get(&n)?.iter().cloned().unzip(),
                Type::Tuple(ts) => ts.into_iter().enumerate().map(|(i, t)| (i.to_string(), t)).unzip(),
                _ => return None,
            },
            Data::Made(n, vals) => {
                let i = match self.program.structs.get(n) {
                    Some(fs) => fs.iter().position(|(m, _)| m == name)?,
                    None => name.parse().ok()?,
                };
                return vals.get(i).cloned();
            }
        };
        // A struct has only one shape.
        let Data::Some(i) = &*seen else { return None };
        let at = names.iter().position(|n| n == name)?;
        let vals: Vec<Val> =
            names.iter().zip(&types).map(|(n, t)| self.definite(n, t, Val::Other)).collect::<Option<_>>()?;
        let what = if let Type::Named(n) = &self.values[*i] { n.clone() } else { String::new() };
        let v = vals[at].clone();
        self.note(Note::Is(*i, Rc::new(Data::Made(what, vals))), Span::default());
        Some(v)
    }

    /// Gives values to the parts of the struct or tuple `v` that `p` looks at.
    fn open_up(&mut self, v: &Val, p: &Pattern) {
        let mut inside = |f: &str, p: &Pattern| {
            if let Some(v) = self.field(v, f) {
                self.open_up(&v, p);
            }
        };
        match p {
            Pattern::Struct { fields, .. } => fields.iter().for_each(|(f, p)| inside(f, p)),
            Pattern::Tuple(parts) => parts.iter().enumerate().for_each(|(i, p)| inside(&i.to_string(), p)),
            Pattern::Name(_, Some(p)) => self.open_up(v, p),
            Pattern::Or(alts) => alts.iter().for_each(|p| self.open_up(v, p)),
            _ => {}
        }
    }

    /// The patterns inside `p`, for a struct or a tuple, each with its part of `v`.
    fn each_part<'p>(&self, v: &Val, p: &'p Pattern) -> Option<Vec<(&'p Pattern, Val)>> {
        let Val::Data(d) = v else { return None };
        let Data::Made(name, vals) = &*self.seen(d) else { return None };
        match p {
            Pattern::Struct { fields, .. } => {
                let known = self.program.structs.get(name)?;
                fields.iter().map(|(f, p)| Some((p, vals.get(known.iter().position(|(n, _)| n == f)?)?.clone()))).collect()
            }
            Pattern::Tuple(parts) => parts.iter().enumerate().map(|(i, p)| Some((p, vals.get(i)?.clone()))).collect(),
            _ => None,
        }
    }

    /// What holds if the value `v` has the shape of `p`, and what if not.
    fn shape(&self, v: &Val, p: &Pattern) -> (Claim, Claim) {
        let known = |c: Option<(Claim, Claim)>| c.unwrap_or((Claim::Unknown, Claim::Unknown));
        match (v, p) {
            (_, Pattern::Wildcard | Pattern::Name(_, None)) => (yes(), Claim::Any(Vec::new())),
            (_, Pattern::Name(_, Some(p))) => self.shape(v, p),
            (_, Pattern::Or(alts)) => {
                let (fit, miss) = alts.iter().map(|p| self.shape(v, p)).unzip();
                (Claim::Any(fit), Claim::All(miss))
            }
            (_, Pattern::Struct { .. } | Pattern::Tuple(_)) => known(self.each_part(v, p).map(|each| {
                let (fit, miss) = each.iter().map(|(p, v)| self.shape(v, p)).unzip();
                (Claim::All(fit), one_of(miss))
            })),
            (Val::Bool(c), Pattern::Lit(Expr { kind: ExprKind::Bool(b), .. })) => {
                known(c.negate().map(|n| if *b { (c.clone(), n) } else { (n, c.clone()) }))
            }
            (Val::Int(x), Pattern::Lit(_) | Pattern::Range { .. }) => known((|| {
                let (low, high) = p.numbers()?;
                if low == high {
                    let miss = Claim::NonZero(x.plus(-1, &Lin::int(low?))?);
                    return Some((miss.negate()?, miss));
                }
                let mut ends = Vec::new();
                if let Some(n) = low {
                    ends.push(Claim::at_most(&Lin::int(n), x)?);
                }
                if let Some(n) = high {
                    ends.push(Claim::at_most(x, &Lin::int(n))?);
                }
                let fit = Claim::All(ends);
                Some((fit.clone(), fit.negate()?))
            })()),
            _ => known(None),
        }
    }

    /// Makes what follows from `v` having the shape of `p` known.
    fn fits(&mut self, v: &Val, p: &Pattern, span: Span) -> Fits {
        let nothing = HashMap::new;
        if let Pattern::Name(name, inside) = p {
            let inside = inside.as_ref().map_or(Fits::Always(nothing()), |p| self.fits(v, p, span));
            let with = |mut parts: HashMap<String, Val>| {
                parts.insert(name.clone(), v.clone());
                parts
            };
            return match inside {
                Fits::Never => Fits::Never,
                Fits::Always(parts) => Fits::Always(with(parts)),
                Fits::Maybe(parts) => Fits::Maybe(with(parts)),
            };
        }
        // The patterns inside with their values.
        let each: Vec<(&Pattern, Val)> = match (v, p) {
            (_, Pattern::Wildcard) => return Fits::Always(nothing()),
            (Val::Data(d), Pattern::Variant { enum_name, variant, parts }) => {
                let seen = self.seen(d);
                match &*seen {
                    Data::Made(name, vals) => match name.rsplit_once("::") {
                        Some((_, v)) if v == variant => parts.iter().zip(vals.iter().cloned()).collect(),
                        Some(_) => return Fits::Never,
                        None => return Fits::Maybe(nothing()),
                    },
                    Data::Some(i) => {
                        // By the type of the value: a pattern may use another name for it.
                        let Type::Named(en) = self.values[*i].clone() else { return Fits::Maybe(nothing()) };
                        let name = format!("{}::{}", en, variant);
                        let Some(types) = crate::logic::payload(&name, self.program.enums) else { return Fits::Maybe(nothing()) };
                        debug_assert!(!enum_name.is_empty());
                        let names = parts.iter().map(|p| p.plain_name().unwrap_or("part")).chain(std::iter::repeat("part"));
                        let vals: Option<Vec<Val>> = types.iter().zip(names).map(|(t, n)| self.definite(n, t, Val::Other)).collect();
                        let Some(vals) = vals else { return Fits::Maybe(nothing()) };
                        self.note(Note::Is(*i, Rc::new(Data::Made(name, vals.clone()))), span);
                        // It may as well be another variant.
                        return match self.all_fit(parts.iter().zip(vals).collect(), span) {
                            Fits::Always(bound) => Fits::Maybe(bound),
                            other => other,
                        };
                    }
                }
            }
            (_, Pattern::Struct { fields, .. }) => fields.iter().map(|(f, p)| (p, self.field(v, f).unwrap_or(Val::Other))).collect(),
            (_, Pattern::Tuple(parts)) => parts.iter().enumerate().map(|(i, p)| (p, self.field(v, &i.to_string()).unwrap_or(Val::Other))).collect(),
            _ => return Fits::Maybe(nothing()),
        };
        self.all_fit(each, span)
    }

    /// The same for several patterns, each with its value.
    fn all_fit(&mut self, each: Vec<(&Pattern, Val)>, span: Span) -> Fits {
        let (mut all, mut sure) = (HashMap::new(), true);
        for (p, v) in each {
            match self.fits(&v, p, span) {
                Fits::Never => return Fits::Never,
                Fits::Always(bound) => all.extend(bound),
                Fits::Maybe(bound) => {
                    sure = false;
                    all.extend(bound);
                }
            }
        }
        if sure { Fits::Always(all) } else { Fits::Maybe(all) }
    }

    /// Makes known what `p`, which has taken a value, says of the numbers that it has names for.
    fn told(&mut self, p: &Pattern, span: Span) {
        match p {
            // Another alternative may have been the one.
            Pattern::Or(_) => return,
            Pattern::Name(name, Some(inside)) => {
                let v = self.read(name);
                let (fit, _) = self.shape(&v, inside);
                self.assume(&fit, "pattern", span);
            }
            _ => {}
        }
        p.parts().into_iter().for_each(|p| self.told(p, span));
    }

    // --- definitions -------------------------------------------------------

    /// The value of a call, when the function is one whose definition can be used.
    fn logical(&mut self, f: &'a FnDecl, vals: &[Val]) -> Option<(usize, Val)> {
        if !self.program.logic.functions.contains(&f.name) || f.params.len() != vals.len() {
            return None;
        }
        let list = f.params.iter().zip(vals);
        let args = list.map(|((n, t), v)| self.definite(n, t, v.clone())).collect::<Option<Vec<_>>>()?;
        self.apply(&f.name, Some(f), args)
    }

    /// The value that the function has for these arguments. The same one each time.
    fn apply(&mut self, name: &str, f: Option<&'a FnDecl>, args: Vec<Val>) -> Option<(usize, Val)> {
        let found = self.applied.iter().position(|a| {
            a.name == name && a.f.is_some() == f.is_some() && a.args.iter().zip(&args).all(|(x, y)| self.same(x, y, 32))
        });
        if let Some(i) = found {
            return Some((i, self.applied[i].result.clone()));
        }
        if self.applied.len() >= MANY_APPLICATIONS {
            return None;
        }
        let shown = format!("{}(..)", name);
        let result = match f {
            Some(f) if number(&f.ret).is_none() => self.unknown(&shown, &f.ret)?,
            _ => Val::Int(self.fresh(&shown, NO_LOW, NO_HIGH)),
        };
        self.applied.push(Application { name: name.to_string(), f, args, result: result.clone() });
        Some((self.applied.len() - 1, result))
    }

    /// The program computed this application: its result fits its type, and what the
    /// function ensures was checked.
    fn ran(&mut self, i: usize, span: Span) {
        let Some(f) = self.applied[i].f else { return };
        if self.inside >= 4 || self.facts.iter().any(|x| matches!(x.note, Some(Note::Ran(j)) if j == i)) {
            return;
        }
        self.note(Note::Ran(i), span);
        let (args, result) = (self.applied[i].args.clone(), self.applied[i].result.clone());
        if let (Val::Int(l), Some(t)) = (&result, number(&f.ret)) {
            let (lo, hi) = type_range(t);
            if let Some(c) = Claim::within(l, lo, hi) {
                self.absorb(&c, "result", span);
            }
        }
        if f.ensures.is_empty() {
            return;
        }
        self.inside += 1;
        let here = std::mem::take(&mut self.env);
        self.env = here[..self.consts].to_vec();
        let moving = std::mem::take(&mut self.moving);
        let aliased = std::mem::take(&mut self.aliased);
        for ((n, t), v) in f.params.iter().zip(args) {
            self.declare(n, Some(t.clone()), Some(v));
        }
        self.declare("result", Some(f.ret.clone()), Some(result));
        let (sure, ends) = (std::mem::replace(&mut self.sure, false), std::mem::replace(&mut self.ends, true));
        for c in &f.ensures {
            let c = self.clause(c, true);
            self.assume(&c, "ensures", span);
        }
        (self.sure, self.ends) = (sure, ends);
        self.inside -= 1;
        self.env = here;
        self.moving = moving;
        self.aliased = aliased;
    }

    /// `r`, computed by the program, is what `name` gives.
    fn same_as(&mut self, name: &str, args: &[&Lin], r: &Lin, span: Span) {
        if self.program.logic.functions.is_empty() {
            return;
        }
        let args = args.iter().map(|l| Val::Int((*l).clone())).collect();
        if let Some((_, Val::Int(l))) = self.apply(name, None, args) {
            self.equal(&l, r, span);
        }
    }

    fn equal(&mut self, a: &Lin, b: &Lin, span: Span) {
        for c in [Claim::at_most(a, b), Claim::at_most(b, a)].into_iter().flatten() {
            self.absorb(&c, "definition", span);
        }
    }

    /// Makes `c` known, as far as that adds something. Whether all of it is.
    fn absorb(&mut self, c: &Claim, why: &'static str, span: Span) -> bool {
        if self.proved(c).is_some() {
            return true;
        }
        match c {
            Claim::Unknown => false,
            Claim::AtMost(_) | Claim::NonZero(_) => {
                self.assume(c, why, span);
                true
            }
            // Not `all`, which would stop at the first.
            Claim::All(cs) => cs.iter().filter(|c| !self.absorb(c, why, span)).count() == 0,
            Claim::Any(cs) => {
                let mut left = Vec::new();
                for c in cs {
                    match c.negate() {
                        Some(n) if self.proved(&n).is_some() => {}
                        _ => left.push(c),
                    }
                }
                match left.as_slice() {
                    [] => {
                        self.dead = true;
                        true
                    }
                    [one] => self.absorb(one, why, span),
                    _ => false,
                }
            }
        }
    }

    /// Follows the definitions of what was applied, as far as what is known here
    /// decides which way they go. Only what `goal` speaks of and other uses of the same
    /// functions, or all. Whether anything came of it.
    fn unfold(&mut self, goal: &Claim, all: bool, span: Span) -> bool {
        if self.applied.is_empty() {
            return false;
        }
        let before = self.facts.len();
        let mut syms = Vec::new();
        claim_symbols(goal, &mut syms);
        let speaks = |v: &Val| match v {
            Val::Int(l) => l.terms.iter().any(|t| syms.contains(&t.0)),
            Val::Bool(Claim::AtMost(l)) => l.terms.iter().any(|t| syms.contains(&t.0)),
            _ => false,
        };
        let mut names = Names::new();
        names.extend(self.applied.iter().filter(|a| all || speaks(&a.result)).map(|a| a.name.clone()));
        let start = self.asked;
        let limit = start + FOR_ONE.min(FOR_ALL.saturating_sub(self.spent));
        for _ in 0..ROUNDS {
            let was = (self.facts.len(), self.applied.len());
            let mut i = 0;
            while i < self.applied.len() && self.asked < limit {
                let done = |f: &Fact| matches!(f.note, Some(Note::Unfolded(j)) if j == i);
                let made = self.applied.len();
                if names.contains(&self.applied[i].name) && !self.facts.iter().any(done) {
                    if self.define(i, span) == Some(true) {
                        self.note(Note::Unfolded(i), span);
                    }
                    names.extend(self.applied[made..].iter().map(|a| a.name.clone()));
                }
                i += 1;
            }
            self.congruent(&names, limit, span);
            if (self.facts.len(), self.applied.len()) == was || self.asked >= limit {
                break;
            }
        }
        self.spent += self.asked - start;
        self.facts.len() > before
    }

    /// Uses the definition of one application. Whether that is all it says.
    fn define(&mut self, i: usize, span: Span) -> Option<bool> {
        let (f, args, result) = (self.applied[i].f, self.applied[i].args.clone(), self.applied[i].result.clone());
        let Some(f) = f else { return self.builtin(i, &args, &result, span) };
        let env = f.params.iter().map(|(n, _)| n.clone()).zip(args).collect::<Vec<_>>();
        let ran = self.facts.iter().any(|f| matches!(f.note, Some(Note::Ran(j)) if j == i));
        let outer = std::mem::replace(&mut self.sure, ran);
        let v = self.run(&f.body.stmts, &env, false);
        self.sure = outer;
        let v = v??;
        self.equate(&result, &v, span)
    }

    /// Two values are the same. Whether all that says is known now.
    fn equate(&mut self, a: &Val, b: &Val, span: Span) -> Option<bool> {
        const WHY: &str = "definition";
        match (a, b) {
            (Val::Int(a), Val::Int(b)) => {
                self.equal(a, b, span);
                Some(true)
            }
            (Val::Data(a), Val::Data(b)) => {
                let (a, b) = (self.seen(a), self.seen(b));
                match (&*a, &*b) {
                    (x, y) if x == y => {}
                    (Data::Some(i), _) => self.note(Note::Is(*i, b.clone()), span),
                    (_, Data::Some(i)) => self.note(Note::Is(*i, a.clone()), span),
                    _ => return Some(false),
                }
                Some(true)
            }
            (Val::Bool(a), Val::Bool(b)) => {
                for (x, y) in [(a, b), (b, a)] {
                    if self.proved(x).is_some() {
                        return Some(self.absorb(y, WHY, span));
                    }
                    let (x, y) = (x.negate()?, y.negate()?);
                    if self.proved(&x).is_some() {
                        return Some(self.absorb(&y, WHY, span));
                    }
                }
                Some(false)
            }
            _ => None,
        }
    }

    fn builtin(&mut self, i: usize, args: &[Val], result: &Val, span: Span) -> Option<bool> {
        let Val::Int(r) = result else { return None };
        let name = self.applied[i].name.clone();
        let (x, y) = match args {
            [Val::Int(x)] => (x.clone(), x.times(-1)?),
            [Val::Int(x), Val::Int(y)] => (x.clone(), y.clone()),
            _ => return None,
        };
        let (small, large) = if name == "min" { (y, x) } else { (x, y) };
        // The result is `large` if that is not the smaller one, for `max` and `abs`.
        let up = Claim::at_most(&small, &large)?;
        for (c, v) in [(up.clone(), if name == "min" { &small } else { &large }), (up.negate()?, if name == "min" { &large } else { &small })] {
            if self.proved(&c).is_some() {
                self.equal(r, v, span);
                return Some(true);
            }
        }
        for side in [&small, &large] {
            let c = if name == "min" { Claim::at_most(r, side) } else { Claim::at_most(side, r) };
            self.absorb(&c?, "min or max", span);
        }
        Some(false)
    }

    /// The same function of equal numbers is the same, and the builtins with two
    /// arguments take them in any order.
    fn congruent(&mut self, names: &Names, limit: usize, span: Span) {
        let many = self.applied.len().min(60);
        for i in 0..many {
            for j in i + 1..many {
                let (a, b) = (&self.applied[i], &self.applied[j]);
                if a.name != b.name || self.asked >= limit || !names.contains(&a.name) || a.f.is_some() != b.f.is_some() || self.same(&a.result, &b.result, 8) {
                    continue;
                }
                let (ra, rb) = (a.result.clone(), b.result.clone());
                let mut orders = vec![b.args.clone()];
                if a.f.is_none() && b.args.len() == 2 {
                    orders.push(vec![b.args[1].clone(), b.args[0].clone()]);
                }
                let xs = a.args.clone();
                for ys in orders {
                    let mut claims = Vec::new();
                    let alike = xs.iter().zip(&ys).all(|(x, y)| match (x, y) {
                        (Val::Int(x), Val::Int(y)) if x != y => {
                            claims.extend([Claim::at_most(x, y), Claim::at_most(y, x)]);
                            true
                        }
                        _ => self.same(x, y, 32),
                    });
                    if alike && claims.into_iter().all(|c| c.is_some_and(|c| self.proved(&c).is_some())) {
                        self.equate(&ra, &rb, span);
                        break;
                    }
                }
            }
        }
    }

    /// What the statements of a definition come to; `Some(None)` where they run
    /// out, and `None` when that is not decided by what is known here.
    fn run(&mut self, stmts: &'a [Stmt], env: &[(String, Val)], value: bool) -> Option<Option<Val>> {
        let Some((s, rest)) = stmts.split_first() else { return Some(None) };
        match &s.kind {
            StmtKind::Let { name, init, .. } => {
                let v = self.term(init, env)?;
                let env: Vec<_> = env.iter().cloned().chain([(name.clone(), v)]).collect();
                self.run(rest, &env, value)
            }
            StmtKind::Return(Some(e)) if !value => self.term(e, env).map(Some),
            StmtKind::Give(e) if value => self.term(e, env).map(Some),
            StmtKind::If { cond, then_block, else_block } => {
                let Val::Bool(c) = self.term(cond, env)? else { return None };
                let mut sides = Vec::new();
                let mut ways = Vec::new();
                for (c, b) in [(c.clone(), Some(then_block)), (c.negate()?, else_block.as_ref())] {
                    if self.proved(&c.negate()?).is_none() {
                        ways.push((c, b));
                    }
                }
                let sure = self.sure;
                self.sure &= ways.len() == 1;
                for (c, b) in ways {
                    let inside = match b {
                        Some(b) => self.run(&b.stmts, env, value)?,
                        None => None,
                    };
                    let v = match inside {
                        Some(v) => v,
                        None => self.run(rest, env, value)??,
                    };
                    sides.push((c, v));
                }
                self.sure = sure;
                self.either(sides).map(Some)
            }
            StmtKind::Match { scrutinee, arms } => {
                let v = self.term(scrutinee, env)?;
                let mut sides = Vec::new();
                let mut ways = Vec::new();
                // What is left when no arm so far was the right one.
                let mut open = yes();
                for arm in arms {
                    let (fits, env) = self.arm(&v, &arm.pattern, env)?;
                    let here = Claim::All(vec![open.clone(), fits.clone()]);
                    if self.proved(&here.negate()?).is_some() {
                        continue;
                    }
                    ways.push((here, arm, env));
                    open = Claim::All(vec![open, fits.negate()?]);
                }
                let sure = self.sure;
                self.sure &= ways.len() == 1;
                for (here, arm, env) in ways {
                    let v = match self.run(&arm.body.stmts, &env, value)? {
                        Some(v) => v,
                        None => self.run(rest, &env[..env.len() - arm.pattern.binding_names().len()], value)??,
                    };
                    sides.push((here, v));
                }
                self.sure = sure;
                self.either(sides).map(Some)
            }
            _ => None,
        }
    }

    /// When a value has the shape of a pattern, and the variables with those of
    /// the pattern. None when it is not known what the value is.
    fn arm(&mut self, v: &Val, p: &'a Pattern, env: &[(String, Val)]) -> Option<(Claim, Vec<(String, Val)>)> {
        let mut env = env.to_vec();
        let fits = match (v, p) {
            (_, Pattern::Wildcard) => yes(),
            (Val::Int(x), Pattern::Lit(e)) => {
                let Val::Int(y) = self.term(e, &env)? else { return None };
                Claim::NonZero(x.plus(-1, &y)?).negate()?
            }
            (Val::Bool(c), Pattern::Lit(Expr { kind: ExprKind::Bool(b), .. })) => if *b { c.clone() } else { c.negate()? },
            (Val::Data(d), Pattern::Variant { variant, parts, .. }) => match &*self.seen(d) {
                Data::Made(name, vals) if name.rsplit_once("::").is_some_and(|(_, v)| v == variant) => {
                    env.extend(parts.iter().filter_map(Pattern::plain_name).map(str::to_string).zip(vals.iter().cloned()).filter(|(n, _)| n != "_"));
                    yes()
                }
                Data::Made(..) => {
                    // The names count, though nothing reads them.
                    env.extend(p.binding_names().into_iter().map(|n| (n, Val::Other)));
                    Claim::Any(Vec::new())
                }
                Data::Some(_) => return None,
            },
            (_, Pattern::Or(list)) if p.binding_names().is_empty() => {
                Claim::Any(list.iter().map(|p| Some(self.arm(v, p, &env)?.0)).collect::<Option<_>>()?)
            }
            _ => return None,
        };
        Some((fits, env))
    }

    /// The value that is the one whose condition is true. One of them is.
    fn either(&mut self, mut sides: Vec<(Claim, Val)>) -> Option<Val> {
        if sides.len() == 1 || sides.len() > 1 && sides.iter().all(|(_, v)| self.same(v, &sides[0].1, 8)) {
            return sides.pop().map(|(_, v)| v);
        }
        let claims = sides.into_iter().map(|(c, v)| match v {
            Val::Bool(v) => Some(Claim::All(vec![c, v])),
            _ => None,
        });
        claims.collect::<Option<Vec<_>>>().filter(|cs| !cs.is_empty()).map(|cs| Val::Bool(Claim::Any(cs)))
    }

    /// An expression of a definition.
    fn term(&mut self, e: &'a Expr, env: &[(String, Val)]) -> Option<Val> {
        let v = match &e.kind {
            ExprKind::Int(n) => Val::Int(Lin::int((*n).into())),
            ExprKind::Big(n) => Val::Int(Lin::int((*n).into())),
            ExprKind::Bool(b) => Val::Bool(if *b { yes() } else { Claim::Any(Vec::new()) }),
            ExprKind::Var(n) => match env.iter().rfind(|(m, _)| m == n) {
                Some((_, v)) => v.clone(),
                None => match self.program.consts.get(n) {
                    Some((_, ConstValue::Int(i))) => Val::Int(Lin::int(*i)),
                    Some(_) => return None,
                    None => self.made(n, Vec::new())?,
                },
            },
            ExprKind::Borrow(x, false) | ExprKind::Check(x, _) => self.term(x, env)?,
            ExprKind::Unary(op, x) => match (op, self.term(x, env)?) {
                (UnOp::Neg, Val::Int(l)) => Val::Int(l.times(-1)?),
                (UnOp::Not, Val::Bool(c)) => Val::Bool(c.negate()?),
                _ => return None,
            },
            ExprKind::Binary(op @ (BinOp::And | BinOp::Or), a, b) => {
                let Val::Bool(a) = self.term(a, env)? else { return None };
                // `b` may not run.
                let sure = std::mem::replace(&mut self.sure, false);
                let b = self.term(b, env);
                self.sure = sure;
                let Val::Bool(b) = b? else { return None };
                Val::Bool(if *op == BinOp::And { Claim::All(vec![a, b]) } else { Claim::Any(vec![a, b]) })
            }
            ExprKind::Binary(op, a, b) => match (op, self.term(a, env)?, self.term(b, env)?) {
                (BinOp::Eq | BinOp::Ne, Val::Bool(a), Val::Bool(b)) => {
                    let both = Claim::All(vec![a.clone(), b.clone()]);
                    let none = Claim::All(vec![a.negate()?, b.negate()?]);
                    let c = Claim::Any(vec![both, none]);
                    Val::Bool(if *op == BinOp::Eq { c } else { c.negate()? })
                }
                (_, Val::Int(x), Val::Int(y)) => match op {
                    BinOp::Add => Val::Int(x.plus(1, &y)?),
                    BinOp::Sub => Val::Int(x.plus(-1, &y)?),
                    BinOp::Mul if y.is_int() => Val::Int(x.times(y.constant)?),
                    BinOp::Mul if x.is_int() => Val::Int(y.times(x.constant)?),
                    BinOp::Lt => Val::Bool(Claim::below(&x, &y)?),
                    BinOp::Le => Val::Bool(Claim::at_most(&x, &y)?),
                    BinOp::Gt => Val::Bool(Claim::below(&y, &x)?),
                    BinOp::Ge => Val::Bool(Claim::at_most(&y, &x)?),
                    BinOp::Ne => Val::Bool(Claim::NonZero(x.plus(-1, &y)?)),
                    BinOp::Eq => Val::Bool(Claim::NonZero(x.plus(-1, &y)?).negate()?),
                    _ => return None,
                },
                _ => return None,
            },
            ExprKind::Field(x, n) => {
                let v = self.term(x, env)?;
                self.field(&v, n)?
            }
            ExprKind::TupleLit(items) => {
                let vals = items.iter().map(|x| self.term(x, env)).collect::<Option<_>>()?;
                Val::Data(Rc::new(Data::Made(String::new(), vals)))
            }
            ExprKind::StructLit(name, _, fields) => {
                let given = fields.iter().map(|(n, x)| Some((n.as_str(), self.term(x, env)?))).collect::<Option<_>>()?;
                self.record(name, given)?
            }
            ExprKind::Call(name, args) => {
                let vals = args.iter().map(|x| self.term(x, env)).collect::<Option<Vec<_>>>()?;
                match self.program.fns.get(name).copied() {
                    Some(f) => {
                        let (i, v) = self.logical(f, &vals)?;
                        if self.sure {
                            self.ran(i, e.span);
                        }
                        v
                    }
                    None if name.contains("::") => self.made(name, vals)?,
                    None => self.apply(name, None, vals)?.1,
                }
            }
            ExprKind::Value(b) => self.run(&b.stmts, env, true)??,
            _ => return None,
        };
        // A value that is not known would be taken for another one like it.
        match &v {
            Val::Other => None,
            Val::Bool(c) if !is_whole(c) => None,
            _ => Some(v),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn high_requires_a_representable_constant() {
        for (hi, expected) in [
            (i128::MIN, None),
            (i128::MIN + 1, Some(i128::MAX)),
            (i128::MAX - 1, Some(i128::MIN + 2)),
            (NO_HIGH, None),
        ] {
            let symbols = [Symbol { name: "x".into(), lo: NO_LOW, hi }];
            let view = View { symbols: &symbols, facts: &[] };
            assert_eq!(view.used(Use::High(0)), expected.map(|constant| Lin {
                terms: vec![(0, 1)],
                constant,
            }));
            let claim = Claim::AtMost(Lin { terms: vec![(0, 1)], constant: expected.unwrap_or(i128::MIN) });
            let proof = Proof::Sum { scale: 1, uses: vec![(Use::High(0), 1)] };
            assert_eq!(view.holds(&claim, &proof), expected.is_some());
        }
    }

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
                    Fact { claim, why: "test", span: Span::default(), note: None }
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
