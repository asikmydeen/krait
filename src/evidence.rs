//! Finds evidence for the proof checker in `proof.rs`, and keeps it.
//!
//! Nothing here has to be right: the checker adds up every proof itself. A mistake
//! costs a run-time check that could have been left out.

use crate::ast::{FnDecl, Item, Program};
use crate::check::Checked;
use crate::lsp::Json;
use crate::proof::{Claim, Evidence, Fact, Guess, Lin, Obligation, Part, Proof, Sym, Use, View};
use std::collections::HashMap;

// ---------------------------------------------------------------------------
// Search
// ---------------------------------------------------------------------------

/// A sum that is `<= 0`, and the facts it was added up from.
#[derive(Clone)]
struct Row {
    sum: Lin,
    uses: Vec<(Option<Use>, i128)>,
}

/// Past these the search gives up. A pair may cost work even if its row is not kept.
const MANY_ROWS: usize = 300;
const MANY_MIXES: usize = 2048;
const LARGE: i128 = 1 << 100;

impl Row {
    fn new(sum: Lin, what: Option<Use>) -> Row {
        Row { sum, uses: vec![(what, 1)] }
    }

    /// `a * self + b * other`, made smaller where all numbers allow it.
    fn mix(&self, a: i128, other: &Row, b: i128) -> Option<Row> {
        let sum = self.sum.times(a)?.plus(b, &other.sum)?;
        let mut uses = Vec::with_capacity(self.uses.len() + other.uses.len());
        for (u, k) in &self.uses {
            uses.push((*u, k.checked_mul(a)?));
        }
        for (u, k) in &other.uses {
            let k = k.checked_mul(b)?;
            match uses.iter_mut().find(|(v, _)| v == u) {
                Some((_, n)) => *n = n.checked_add(k)?,
                None => uses.push((*u, k)),
            }
        }
        let mut row = Row { sum, uses };
        let d = row.numbers().fold(0, gcd);
        if d > 1 {
            row.sum.constant /= d;
            row.sum.terms.iter_mut().for_each(|t| t.1 /= d);
            row.uses.iter_mut().for_each(|u| u.1 /= d);
        }
        let fine = row.numbers().all(|n| n.abs() < LARGE);
        fine.then_some(row)
    }

    fn numbers(&self) -> impl Iterator<Item = i128> + '_ {
        let terms = self.sum.terms.iter().map(|t| t.1);
        terms.chain(self.uses.iter().map(|u| u.1)).chain(std::iter::once(self.sum.constant))
    }

    fn factor(&self, s: Sym) -> i128 {
        self.sum.terms.iter().find(|t| t.0 == s).map_or(0, |t| t.1)
    }
}

fn gcd(a: i128, b: i128) -> i128 {
    let (mut a, mut b) = (a.abs(), b.abs());
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// By address, and whether it is about the head of a loop.
pub type Guesses = HashMap<(usize, bool), Vec<Guess>>;

/// Finds proofs by eliminating one symbol after another (Fourier-Motzkin).
#[derive(Default)]
pub struct Finder {
    pub guesses: Guesses,
}

impl Finder {
    /// The facts that may matter for `l`: those that share symbols with it, directly
    /// or by way of others.
    fn relevant(view: View, l: &Lin) -> Vec<Row> {
        let mut syms: Vec<Sym> = l.terms.iter().map(|t| t.0).collect();
        let mut taken = vec![false; view.facts.len()];
        let mut rows = Vec::new();
        let mut next = 0;
        while next < syms.len() {
            let s = syms[next];
            next += 1;
            for u in [Use::Low(s), Use::High(s)] {
                rows.extend(view.used(u).map(|sum| Row::new(sum, Some(u))));
            }
            for (i, f) in view.facts.iter().enumerate().rev() {
                let Claim::AtMost(sum) = &f.claim else { continue };
                if taken[i] || rows.len() >= 120 || !sum.terms.iter().any(|t| t.0 == s) {
                    continue;
                }
                taken[i] = true;
                rows.push(Row::new(sum.clone(), Some(Use::Fact(i))));
                for (t, _) in &sum.terms {
                    if !syms.contains(t) {
                        syms.push(*t);
                    }
                }
            }
        }
        // Facts without a symbol are contradictions.
        rows.extend(view.facts.iter().enumerate().filter_map(|(i, f)| match &f.claim {
            Claim::AtMost(sum) if sum.is_int() && sum.constant > 0 => Some(Row::new(sum.clone(), Some(Use::Fact(i)))),
            _ => None,
        }));
        rows
    }

    /// Eliminates every symbol but `keep`. Returns the rows left, or as soon as
    /// there is one the row that says `n <= 0` for a positive `n`.
    fn eliminate(mut rows: Vec<Row>, keep: Option<Sym>) -> Result<Vec<Row>, Row> {
        let mut left = MANY_MIXES;
        let mut syms: Vec<Sym> = rows.iter().flat_map(|r| r.sum.terms.iter().map(|t| t.0)).collect();
        syms.sort_unstable();
        syms.dedup();
        syms.retain(|s| Some(*s) != keep);
        loop {
            if let Some(i) = rows.iter().position(|r| r.sum.is_int() && r.sum.constant > 0) {
                return Err(rows.swap_remove(i));
            }
            // Next the symbol that makes the fewest new rows.
            let mut signs: HashMap<Sym, (i64, i64)> = HashMap::new();
            for (s, k) in rows.iter().flat_map(|r| &r.sum.terms) {
                let n = signs.entry(*s).or_default();
                if *k > 0 { n.0 += 1 } else { n.1 += 1 }
            }
            let cost = |s: Sym| signs.get(&s).map_or(0, |(up, down)| up * down - (up + down));
            let Some((at, _)) = syms.iter().enumerate().min_by_key(|(_, s)| cost(**s)) else { return Ok(rows) };
            let s = syms.swap_remove(at);
            let (with, mut rest): (Vec<Row>, Vec<Row>) = rows.into_iter().partition(|r| r.factor(s) != 0);
            let (up, down): (Vec<Row>, Vec<Row>) = with.into_iter().partition(|r| r.factor(s) > 0);
            let mut best: HashMap<Vec<(Sym, i128)>, usize> =
                rest.iter().enumerate().map(|(i, r)| (r.sum.terms.clone(), i)).collect();
            for a in &up {
                for b in &down {
                    if left == 0 {
                        return Ok(Vec::new());
                    }
                    left -= 1;
                    let Some(row) = a.mix(-b.factor(s), b, a.factor(s)) else { continue };
                    if row.sum.is_int() && row.sum.constant <= 0 {
                        continue;
                    }
                    // Of two rows about the same sum, the larger constant says more.
                    match best.get(&row.sum.terms) {
                        Some(&i) if rest[i].sum.constant >= row.sum.constant => {}
                        Some(&i) => rest[i] = row,
                        None => {
                            best.insert(row.sum.terms.clone(), rest.len());
                            rest.push(row);
                        }
                    }
                }
                if rest.len() > MANY_ROWS {
                    return Ok(Vec::new());
                }
            }
            rows = rest;
        }
    }

    /// Each symbol at its limit, by facts about it alone: enough for most.
    fn by_limits(view: View, l: &Lin) -> Option<Proof> {
        let mut sum = l.constant;
        let mut uses = Vec::new();
        for (s, k) in &l.terms {
            let symbol = view.symbols.get(*s)?;
            let (mut limit, mut by) = if *k > 0 { (symbol.hi, Use::High(*s)) } else { (symbol.lo, Use::Low(*s)) };
            for (i, f) in view.facts.iter().enumerate() {
                let Claim::AtMost(Lin { terms, constant }) = &f.claim else { continue };
                match terms.as_slice() {
                    [(t, 1)] if t == s && *k > 0 && -constant < limit => (limit, by) = (-constant, Use::Fact(i)),
                    [(t, -1)] if t == s && *k < 0 && *constant > limit => (limit, by) = (*constant, Use::Fact(i)),
                    _ => {}
                }
            }
            sum = sum.checked_add(k.checked_mul(limit)?)?;
            uses.push((by, k.abs()));
        }
        (sum <= 0).then_some(Proof::Sum { scale: 1, uses })
    }

    fn at_most_zero(view: View, l: &Lin) -> Option<Proof> {
        if let Some(p) = Self::by_limits(view, l) {
            return Some(p);
        }
        // Suppose `l >= 1`; that has to contradict the facts.
        let mut rows = Self::relevant(view, l);
        rows.push(Row::new(Lin::int(1).plus(-1, l)?, None));
        let row = Self::eliminate(rows, None).err()?;
        Some(Self::sum(&row))
    }

    fn sum(row: &Row) -> Proof {
        let scale = row.uses.iter().find(|u| u.0.is_none()).map_or(0, |u| u.1);
        let uses = row.uses.iter().filter_map(|(u, k)| u.filter(|_| *k != 0).map(|u| (u, *k))).collect();
        Proof::Sum { scale, uses }
    }

    fn find(view: View, claim: &Claim) -> Option<Proof> {
        match claim {
            Claim::AtMost(l) => Self::at_most_zero(view, l),
            Claim::NonZero(l) => {
                let minus = l.times(-1)?;
                let same = |f: &Fact| matches!(&f.claim, Claim::NonZero(m) if m == l || *m == minus);
                if let Some(i) = view.facts.iter().position(same) {
                    return Some(Proof::Known(i));
                }
                if let Some(p) = Self::at_most_zero(view, &minus.add(1)?) {
                    return Some(Proof::Above(Box::new(p)));
                }
                Self::at_most_zero(view, &l.add(1)?).map(|p| Proof::Below(Box::new(p)))
            }
            Claim::All(list) => list.iter().map(|c| Self::find(view, c)).collect::<Option<_>>().map(Proof::All),
            Claim::Any(list) => list
                .iter()
                .enumerate()
                .find_map(|(i, c)| Some(Proof::Pick(i, Box::new(Self::find(view, c)?)))),
            Claim::Unknown => None,
        }
    }
}

/// Adds bounds for every variable there is a guess about, too tight ones as well.
fn wild(list: &mut Vec<Guess>, seed: i128) {
    let mut names: Vec<String> = list.iter().flat_map(|g| g.terms.iter().map(|t| t.0.clone())).collect();
    names.extend(["x", "y", "z", "m", "fuel", "__for_i", "g.len", "k.len", "t.len"].map(str::to_string));
    names.sort();
    names.dedup();
    if list.iter().any(|g| g.constant == seed % 5 && g.terms.len() == 1 && !g.nonzero) {
        return;
    }
    for (i, n) in names.into_iter().enumerate() {
        let sign = if (seed + i as i128) % 3 == 0 { 1 } else { -1 };
        list.push(Guess { terms: vec![(n.clone(), sign)], constant: seed % 5, nonzero: false });
        list.push(Guess { terms: vec![(n, -sign)], constant: -(seed % 4) - 3, nonzero: false });
    }
}

impl Evidence for Finder {
    fn guesses(&mut self, place: usize, head: bool) -> Vec<Guess> {
        // Asked for by tests/proof_fuzz.py: guesses that are mostly wrong.
        if let Some(seed) = std::env::var("SAANRU_WILD_GUESSES").ok().and_then(|s| s.parse().ok()) {
            wild(self.guesses.entry((place, head)).or_default(), seed);
        }
        self.guesses.get(&(place, head)).cloned().unwrap_or_default()
    }

    fn proof(&mut self, view: View, claim: &Claim) -> Option<Proof> {
        Finder::find(view, claim)
    }

    fn upper(&mut self, view: View, l: &Lin) -> Option<(i128, Proof)> {
        // A symbol for the sum itself; what is left at the end is about it alone.
        let me = view.symbols.len();
        let mut rows = Finder::relevant(view, l);
        rows.push(Row::new(Lin::sym(me).plus(-1, l)?, None));
        let rows = Finder::eliminate(rows, Some(me)).ok()?;
        // `k * me + c <= 0` means `me <= -c / k`, rounded down.
        let most = |r: &Row| (-r.sum.constant).div_euclid(r.factor(me));
        let row = rows.iter().filter(|r| r.factor(me) > 0).min_by_key(|r| most(r))?;
        Some((most(row), Finder::sum(row)))
    }

    fn withdraw(&mut self, place: usize, guess: &Guess) {
        if let Some(list) = self.guesses.get_mut(&(place, true)) {
            list.retain(|g| g != guess);
        }
    }
}

// ---------------------------------------------------------------------------
// Keeping evidence
// ---------------------------------------------------------------------------

/// Writes down every answer, in the order the checker asks.
pub struct Recorder {
    pub from: Finder,
    pub answers: Vec<Json>,
}

impl Evidence for Recorder {
    fn guesses(&mut self, place: usize, head: bool) -> Vec<Guess> {
        let list = self.from.guesses(place, head);
        self.answers.push(Json::Arr(list.iter().map(write_guess).collect()));
        list
    }

    fn proof(&mut self, view: View, claim: &Claim) -> Option<Proof> {
        // A candidate may need larger intermediate sums than the kernel can check.
        let p = self.from.proof(view, claim).filter(|p| view.holds(claim, p));
        self.answers.push(p.as_ref().map_or(Json::Null, write_proof));
        p
    }

    fn upper(&mut self, view: View, l: &Lin) -> Option<(i128, Proof)> {
        let found = self.from.upper(view, l).filter(|(n, p)| {
            Claim::at_most(l, &Lin::int(*n)).is_some_and(|claim| view.holds(&claim, p))
        });
        self.answers.push(match &found {
            Some((n, p)) => Json::Arr(vec![number(*n), write_proof(p)]),
            None => Json::Null,
        });
        found
    }

    fn withdraw(&mut self, place: usize, guess: &Guess) {
        self.from.withdraw(place, guess);
        self.answers.clear();
    }
}

/// Gives the answers of a file. Whatever is missing or malformed is no answer.
pub struct Replay<'j> {
    pub answers: std::slice::Iter<'j, Json>,
}

impl Evidence for Replay<'_> {
    fn guesses(&mut self, _: usize, _: bool) -> Vec<Guess> {
        match self.answers.next() {
            Some(Json::Arr(list)) => list.iter().filter_map(read_guess).collect(),
            _ => Vec::new(),
        }
    }

    fn proof(&mut self, _: View, _: &Claim) -> Option<Proof> {
        read_proof(self.answers.next()?)
    }

    fn upper(&mut self, _: View, _: &Lin) -> Option<(i128, Proof)> {
        match list(self.answers.next()?)? {
            [n, p] => Some((read_number(n)?, read_proof(p)?)),
            _ => None,
        }
    }

    fn withdraw(&mut self, _: usize, _: &Guess) {
        // A file with a wrong guess proves nothing.
        self.answers = [].iter();
    }
}

/// Below this a JSON reader gets every whole number as it was written.
const EXACT: i128 = 1 << 53;

/// As text when a JSON reader might round it.
fn number(n: i128) -> Json {
    if n.abs() < EXACT {
        Json::Num(n as f64)
    } else {
        Json::Str(n.to_string())
    }
}

fn read_number(j: &Json) -> Option<i128> {
    match j {
        Json::Num(n) if n.fract() == 0.0 && n.abs() < EXACT as f64 => Some(*n as i128),
        Json::Str(s) => s.parse().ok(),
        _ => None,
    }
}

fn list(j: &Json) -> Option<&[Json]> {
    match j {
        Json::Arr(items) => Some(items),
        _ => None,
    }
}

fn write_guess(g: &Guess) -> Json {
    let terms = g.terms.iter().map(|(n, k)| Json::Arr(vec![Json::str(n.clone()), number(*k)])).collect();
    Json::Arr(vec![Json::str(if g.nonzero { "!=0" } else { "<=0" }), Json::Arr(terms), number(g.constant)])
}

fn read_guess(j: &Json) -> Option<Guess> {
    let [what, terms, constant] = list(j)? else { return None };
    let term = |t: &Json| match list(t)? {
        [n, k] => Some((n.as_str()?.to_string(), read_number(k)?)),
        _ => None,
    };
    let nonzero = match what.as_str()? {
        "!=0" => true,
        "<=0" => false,
        _ => return None,
    };
    let terms = list(terms)?.iter().map(term).collect::<Option<_>>()?;
    Some(Guess { terms, constant: read_number(constant)?, nonzero })
}

fn write_proof(p: &Proof) -> Json {
    let named = |what: &str, rest: Vec<Json>| Json::Arr(std::iter::once(Json::str(what)).chain(rest).collect());
    match p {
        Proof::Sum { scale, uses } => {
            let uses = uses.iter().map(|(u, k)| {
                let (what, i) = match u {
                    Use::Fact(i) => ("fact", *i),
                    Use::Low(s) => ("low", *s),
                    Use::High(s) => ("high", *s),
                };
                Json::Arr(vec![Json::str(what), number(i as i128), number(*k)])
            });
            named("sum", vec![number(*scale), Json::Arr(uses.collect())])
        }
        Proof::Known(i) => named("known", vec![number(*i as i128)]),
        Proof::Above(p) => named("above", vec![write_proof(p)]),
        Proof::Below(p) => named("below", vec![write_proof(p)]),
        Proof::All(ps) => named("all", vec![Json::Arr(ps.iter().map(write_proof).collect())]),
        Proof::Pick(i, p) => named("pick", vec![number(*i as i128), write_proof(p)]),
    }
}

fn read_proof(j: &Json) -> Option<Proof> {
    let index = |j: &Json| usize::try_from(read_number(j)?).ok();
    let (what, rest) = list(j)?.split_first()?;
    Some(match (what.as_str()?, rest) {
        ("sum", [scale, uses]) => {
            let one = |u: &Json| {
                let [what, i, k] = list(u)? else { return None };
                let i = index(i)?;
                let u = match what.as_str()? {
                    "fact" => Use::Fact(i),
                    "low" => Use::Low(i),
                    "high" => Use::High(i),
                    _ => return None,
                };
                Some((u, read_number(k)?))
            };
            Proof::Sum { scale: read_number(scale)?, uses: list(uses)?.iter().map(one).collect::<Option<_>>()? }
        }
        ("known", [i]) => Proof::Known(index(i)?),
        ("above", [p]) => Proof::Above(Box::new(read_proof(p)?)),
        ("below", [p]) => Proof::Below(Box::new(read_proof(p)?)),
        ("all", [ps]) => Proof::All(list(ps)?.iter().map(read_proof).collect::<Option<_>>()?),
        ("pick", [i, p]) => Proof::Pick(index(i)?, Box::new(read_proof(p)?)),
        _ => return None,
    })
}

fn write_claim(c: &Claim) -> Json {
    let sum = |what: &str, l: &Lin| {
        let terms = l.terms.iter().map(|(s, k)| Json::Arr(vec![number(*s as i128), number(*k)])).collect();
        Json::Arr(vec![Json::str(what), Json::Arr(terms), number(l.constant)])
    };
    let each = |what: &str, list: &[Claim]| {
        Json::Arr(vec![Json::str(what), Json::Arr(list.iter().map(write_claim).collect())])
    };
    match c {
        Claim::AtMost(l) => sum("<=0", l),
        Claim::NonZero(l) => sum("!=0", l),
        Claim::All(list) => each("all", list),
        Claim::Any(list) => each("any", list),
        Claim::Unknown => Json::Arr(vec![Json::str("unknown")]),
    }
}

/// A part of an obligation, with all that is needed to check it alone.
fn write_part(p: &Part, root: &str) -> Json {
    let symbols = p.symbols.iter().map(|(i, s)| {
        let mut o = vec![("id", number(*i as i128)), ("name", Json::str(s.name.clone()))];
        o.extend((s.lo != crate::proof::NO_LOW).then(|| ("low", number(s.lo))));
        o.extend((s.hi != crate::proof::NO_HIGH).then(|| ("high", number(s.hi))));
        Json::obj(o)
    });
    let facts = p.facts.iter().map(|(i, f)| {
        let mut o = vec![("id", number(*i as i128)), ("claim", write_claim(&f.claim)), ("because", Json::str(f.why))];
        o.extend(write_place(f.span, root));
        Json::obj(o)
    });
    Json::obj(vec![
        ("claim", write_claim(&p.claim)),
        ("symbols", Json::Arr(symbols.collect())),
        ("facts", Json::Arr(facts.collect())),
        ("proof", write_proof(&p.proof)),
    ])
}

fn write_place(span: crate::ast::Span, root: &str) -> [(&'static str, Json); 3] {
    [
        ("file", Json::str(span.file_name(root))),
        ("line", number(span.line as i128)),
        ("col", number(span.col as i128)),
    ]
}

// ---------------------------------------------------------------------------
// Reports and files
// ---------------------------------------------------------------------------

/// A name for each obligation that does not depend on where the function is: it
/// changes only with the function's name, the text, or the number of equal ones
/// before it.
pub fn ids(function: &str, list: &[Obligation]) -> Vec<String> {
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = Vec::new();
    for o in list {
        let text = crate::check::claim_source(o.at);
        let what = format!("{}\n{}\n{}\n{}", function, o.kind.name(), o.callee.unwrap_or(""), text);
        let n = seen.entry(what.clone()).or_insert(0);
        // FNV-1a
        let hash = format!("{}\n{}", what, n)
            .bytes()
            .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
        *n += 1;
        out.push(format!("{}-{:016x}", o.kind.name(), hash));
    }
    out
}

/// The functions with something to prove, in the order of the program.
fn functions(program: &Program) -> impl Iterator<Item = &FnDecl> {
    program.items.iter().filter_map(|i| match i {
        Item::Fn(f) if !f.is_extern => Some(f),
        _ => None,
    })
}

fn again<'a>(
    f: &'a FnDecl,
    fns: &'a HashMap<String, &'a FnDecl>,
    checked: &'a Checked,
    logic: &'a crate::logic::Logic,
    evidence: &mut dyn Evidence,
) -> Option<(Vec<Obligation<'a>>, usize)> {
    let known = crate::proof::Program { fns, consts: &checked.consts, structs: &checked.structs, enums: &checked.enums, logic };
    Some(crate::proof::check(f, known, &checked.analysis.get(&f.name)?.0, evidence, &|_| true, true))
}

fn declarations(program: &Program) -> HashMap<String, &FnDecl> {
    let all = program.items.iter().filter_map(|i| match i {
        Item::Fn(f) => Some((f.name.clone(), f)),
        _ => None,
    });
    all.collect()
}

fn operation(e: &crate::ast::Expr) -> Option<&'static str> {
    use crate::ast::{BinOp, ExprKind};
    match &e.kind {
        ExprKind::Index(..) => Some("index"),
        ExprKind::Call(name, _) => match name.as_str() {
            "buffer_get" => Some("buffer_get"), "buffer_set" => Some("buffer_set"),
            "buffer_filled" => Some("buffer_filled"), "str_byte" => Some("str_byte"), _ => None,
        },
        ExprKind::Check(inner, crate::ast::Type::U64) if matches!(&inner.kind, ExprKind::Binary(BinOp::Add | BinOp::Sub | BinOp::Mul, ..)) => operation(inner),
        ExprKind::Check(..) => Some("fit"),
        ExprKind::Binary(op, ..) => match op {
            BinOp::Add => Some("add"), BinOp::Sub => Some("sub"), BinOp::Mul => Some("mul"),
            BinOp::Div => Some("div"), BinOp::Rem => Some("rem"), BinOp::Shl | BinOp::Shr => Some("shift"),
            _ => None,
        },
        _ => None,
    }
}

/// Stable names for inspection of the checks elided from emitted C. These names never
/// decide whether to elide a check. Only the kernel's facts on the final tree do that.
pub fn lowering_ids(program: &Program, checked: &Checked) -> HashMap<(usize, &'static str), String> {
    let fns = declarations(program);
    let logic = crate::logic::logic(&fns, &checked.structs, &checked.enums);
    let mut guards = HashMap::new();
    for f in functions(program) {
        let Some(analysis) = checked.analysis.get(&f.name) else { continue };
        let mut finder = Finder { guesses: analysis.1.clone() };
        let Some((list, _)) = again(f, &fns, checked, &logic, &mut finder) else { continue };
        for (o, id) in list.iter().zip(ids(&f.name, &list)) {
            if matches!(o.kind, crate::proof::Kind::Bounds | crate::proof::Kind::Arithmetic) && o.proved {
                guards.insert((o.place.0, o.kind.name()), id);
            }
        }
    }
    guards
}

/// Every obligation of the program with its evidence, and all answers the checker
/// needs to go through it again.
pub fn collect(program: &Program, checked: &Checked, root: &str) -> Json {
    let fns = declarations(program);
    let logic = crate::logic::logic(&fns, &checked.structs, &checked.enums);
    let mut out = Vec::new();
    for f in functions(program) {
        let Some(analysis) = checked.analysis.get(&f.name) else { continue };
        let mut recorder = Recorder { from: Finder { guesses: analysis.1.clone() }, answers: Vec::new() };
        let Some((list, _)) = again(f, &fns, checked, &logic, &mut recorder) else { continue };
        if list.is_empty() {
            // Claims in code that never runs are none. If that takes evidence to see, it
            // has to be in the file.
            let mut nothing = Replay { answers: [].iter() };
            if again(f, &fns, checked, &logic, &mut nothing).is_none_or(|(list, _)| list.is_empty()) {
                continue;
            }
        }
        let ids = ids(&f.name, &list);
        let obligations = list.iter().zip(ids).map(|(o, id)| {
            let mut fields = vec![("id", Json::Str(id)), ("kind", Json::str(o.kind.name()))];
            fields.extend(o.callee.map(|c| ("callee", Json::str(c))));
            if matches!(o.kind, crate::proof::Kind::Bounds | crate::proof::Kind::Arithmetic) {
                if let Some(op) = operation(o.at) { fields.push(("operation", Json::str(op))); }
            }
            fields.push(("text", Json::Str(crate::check::claim_source(o.at))));
            fields.extend(write_place(o.span, root));
            fields.push(("status", Json::str(if o.proved { "proved" } else { "unproved" })));
            if o.proved {
                fields.push(("parts", Json::Arr(o.parts.iter().map(|p| write_part(p, root)).collect())));
            }
            Json::obj(fields)
        });
        out.push(Json::obj(vec![
            ("function", Json::str(f.name.clone())),
            ("obligations", Json::Arr(obligations.collect())),
            ("answers", Json::Arr(recorder.answers)),
        ]));
    }
    Json::obj(vec![("saanru_evidence", Json::Num(1.0)), ("functions", Json::Arr(out))])
}

/// Goes through the program with the evidence of a file alone. The result is how
/// many proofs hold, or everything that is wrong.
pub fn verify(program: &Program, checked: &Checked, file: &Json) -> Result<usize, Vec<String>> {
    if file.get("saanru_evidence") != Some(&Json::Num(1.0)) {
        return Err(vec!["not a file of evidence, or one of another version".to_string()]);
    }
    let entries = file.get("functions").and_then(list).unwrap_or(&[]);
    let fns = declarations(program);
    let logic = crate::logic::logic(&fns, &checked.structs, &checked.enums);
    let (mut held, mut wrong, mut used) = (0, Vec::new(), 0);
    for f in functions(program) {
        let entry = entries.iter().find(|e| e.get("function").and_then(Json::as_str) == Some(&f.name));
        let answers = entry.and_then(|e| e.get("answers")).and_then(list).unwrap_or(&[]);
        let mut replay = Replay { answers: answers.iter() };
        let Some((found, refused)) = again(f, &fns, checked, &logic, &mut replay) else { continue };
        used += entry.is_some() as usize;
        if refused > 0 {
            wrong.push(format!("`{}`: {} proofs do not hold", f.name, refused));
        }
        if entry.is_none() && !found.is_empty() {
            wrong.push(format!("`{}`: no evidence", f.name));
            continue;
        }
        // What the file says about each obligation has to be what came out.
        let mut said: HashMap<&str, bool> = HashMap::new();
        for o in entry.and_then(|e| e.get("obligations")).and_then(list).unwrap_or(&[]) {
            let status = o.get("status").and_then(Json::as_str);
            if let Some(id) = o.get("id").and_then(Json::as_str) {
                said.insert(id, status == Some("proved"));
            }
        }
        for (o, id) in found.iter().zip(ids(&f.name, &found)) {
            let what = || format!("`{}`, line {}: {} `{}`", f.name, o.span.line, o.kind.name(), crate::check::claim_source(o.at));
            match said.remove(id.as_str()) {
                Some(claimed) if claimed == o.proved => held += o.proved as usize,
                Some(true) => wrong.push(format!("{}: said to be proved, but the evidence does not show it", what())),
                Some(false) => wrong.push(format!("{}: said to be unproved, but it is proved", what())),
                None => wrong.push(format!("{}: not in the evidence", what())),
            }
        }
        let mut left: Vec<_> = said.into_keys().collect();
        left.sort();
        wrong.extend(left.iter().map(|id| format!("`{}`: {} is not in the program", f.name, id)));
    }
    if used < entries.len() {
        wrong.push(format!("{} functions are not in the program", entries.len() - used));
    }
    if wrong.is_empty() { Ok(held) } else { Err(wrong) }
}

/// The evidence for people: what each proof rests on.
pub fn print(all: &Json) -> String {
    let mut out = String::new();
    let text = |j: &Json, k: &str| j.get(k).and_then(Json::as_str).unwrap_or("").to_string();
    let at = |j: &Json| format!("{}:{}", text(j, "file"), j.get("line").and_then(Json::as_usize).unwrap_or(0));
    for f in all.get("functions").and_then(list).unwrap_or(&[]) {
        let obligations = f.get("obligations").and_then(list).unwrap_or(&[]);
        if obligations.is_empty() {
            continue;
        }
        out += &format!("{}\n", text(f, "function"));
        for o in obligations {
            let callee = o.get("callee").and_then(Json::as_str).map(|c| format!(" of `{}`", c)).unwrap_or_default();
            out += &format!("  {}  {}{}  {}  [{}] {}\n", at(o), text(o, "kind"), callee, text(o, "text"), text(o, "status"), text(o, "id"));
            for p in o.get("parts").and_then(list).unwrap_or(&[]) {
                let names = symbol_names(p);
                out += &format!("      shows {}\n", show_claim(p.get("claim"), &names));
                for fact in p.get("facts").and_then(list).unwrap_or(&[]) {
                    out += &format!("      from  {}  ({}, {})\n", show_claim(fact.get("claim"), &names), text(fact, "because"), at(fact));
                }
            }
        }
    }
    out
}

/// Names for the symbols of a part, told apart where a variable has several values.
fn symbol_names(p: &Json) -> HashMap<i128, String> {
    let symbols = p.get("symbols").and_then(list).unwrap_or(&[]);
    let all: Vec<(i128, &str)> =
        symbols.iter().filter_map(|s| Some((read_number(s.get("id")?)?, s.get("name")?.as_str()?))).collect();
    all.iter()
        .map(|(i, n)| {
            let same = all.iter().filter(|(_, m)| m == n).count();
            (*i, if same > 1 { format!("{}#{}", n, i) } else { n.to_string() })
        })
        .collect()
}

fn show_claim(c: Option<&Json>, names: &HashMap<i128, String>) -> String {
    let Some([what, rest @ ..]) = c.and_then(list) else { return "?".to_string() };
    match (what.as_str().unwrap_or(""), rest) {
        (op @ ("<=0" | "!=0"), [terms, constant]) => {
            let mut sides = [Vec::new(), Vec::new()];
            for t in list(terms).unwrap_or(&[]) {
                let [s, k] = list(t).unwrap_or(&[]) else { continue };
                let (Some(s), Some(k)) = (read_number(s), read_number(k)) else { continue };
                let name = names.get(&s).cloned().unwrap_or_default();
                sides[(k < 0) as usize].push(if k.abs() == 1 { name } else { format!("{} * {}", k.abs(), name) });
            }
            let n = read_number(constant).unwrap_or(0);
            if n != 0 || sides[0].is_empty() && sides[1].is_empty() {
                // Beside the other terms, or alone on its side.
                let alone = sides[1].is_empty() && !sides[0].is_empty();
                match (n > 0, alone, sides[0].is_empty()) {
                    (true, false, _) => sides[0].push(n.to_string()),
                    (false, _, true) => sides[0].push(n.to_string()),
                    (false, _, _) if !sides[1].is_empty() => sides[1].push(n.abs().to_string()),
                    _ => sides[1].push((-n).to_string()),
                }
            }
            let side = |s: &Vec<String>| if s.is_empty() { "0".to_string() } else { s.join(" + ") };
            format!("{} {} {}", side(&sides[0]), if op == "<=0" { "<=" } else { "!=" }, side(&sides[1]))
        }
        (op @ ("all" | "any"), [items]) => {
            let items: Vec<String> = list(items).unwrap_or(&[]).iter().map(|c| show_claim(Some(c), names)).collect();
            match items.len() {
                0 => (if op == "all" { "true" } else { "false" }).to_string(),
                _ => items.join(if op == "all" { " and " } else { " or " }),
            }
        }
        _ => "?".to_string(),
    }
}
