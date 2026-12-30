//! What the arms of a `match` say about values: guards, and which shapes no arm is for.

use super::*;
use std::collections::BTreeSet;

impl FnCtx<'_> {
    /// The condition behind a pattern. Where it is false another arm has its turn, with the same
    /// value, so nothing may have changed and nothing may be gone.
    pub(super) fn guard(&mut self, e: &Expr) {
        let before = self.scopes.clone();
        let t = self.condition(e);
        if t != Type::Bool && t != Type::Never {
            self.err(e.span, format!("a guard must be bool, found `{}`", t));
        }
        let mut changed = Vec::new();
        self.checked.writes_in(e, &self.steady, &mut Vec::new(), &mut changed);
        self.closure_writes(e, &mut changed);
        if let Some(name) = changed.first() {
            self.err(e.span, format!("a guard only looks at values, and this one changes `{}`; do that in the arm", name));
        }
        let gone = before.iter().zip(&self.scopes).find_map(|(a, b)| {
            let mut lost: Vec<(&String, Span)> = a.iter().filter(|(_, v)| v.moved.is_none()).filter_map(|(n, _)| Some((n, b.get(n)?.moved?))).collect();
            lost.sort_by_key(|(_, at)| (at.line, at.col));
            lost.first().map(|(n, at)| (n.to_string(), *at))
        });
        if let Some((name, at)) = gone {
            self.err(at, format!("a guard only looks at values, and this one gives `{0}` away; lend it with `&{0}`, or give `{0}.clone()`", name));
        }
        self.scopes = before;
    }

    /// What closures in `e` write to that is declared outside of them.
    fn closure_writes(&self, e: &Expr, out: &mut Vec<String>) {
        if let ExprKind::Closure(cl) = &e.kind {
            out.extend(self.writes.get(&cl.span).into_iter().flatten().cloned());
        }
        e.children().into_iter().for_each(|x| self.closure_writes(x, out));
    }
}

// Patterns: which types they are for, what they bind, and whether some arm takes each value.
// `check_pattern` in `check.rs` does the same for those that a `switch` can tell apart, without
// looking at two arms at once.

impl FnCtx<'_> {
    /// Checks the pattern `p` for a value of type `t`, and collects what it binds. `of` is the
    /// value itself, if that is what `p` is for and not a part of it.
    pub(super) fn shape(&mut self, p: &Pattern, t: &Type, of: Option<&Expr>, at: Span, out: &mut Vec<(String, Type)>) {
        // What failed to check, or is not known yet, says nothing about patterns.
        let inner = if let Type::Ref(t, _) = t { t } else { t };
        match p {
            Pattern::Wildcard => {}
            Pattern::Name(name, inside) => {
                if self.checked.consts.contains_key(name) {
                    self.err(at, format!("`{0}` is a constant, and in a pattern it would be a new name for any value; write `x if x == {0}`", name));
                }
                out.push((name.clone(), pinned(t)));
                if let Some(p) = inside {
                    self.shape(p, t, of, at, out);
                }
            }
            _ if *inner == Type::Never => out.extend(p.binding_names().into_iter().map(|n| (n, Type::Never))),
            Pattern::Lit(e) => {
                let found = self.expr(e);
                let fits = match inner {
                    t if t.is_integer() => found.is_integer(),
                    Type::Str | Type::String => found == Type::Str,
                    t => *t == Type::Bool && found == Type::Bool,
                };
                if fits {
                    whole(e).into_iter().for_each(|n| self.check_literal_range(n, inner, e.span));
                } else {
                    self.err(e.span, format!("match pattern: expected `{}`, found `{}`", inner, found));
                }
            }
            Pattern::Range { low, high, .. } => {
                if !inner.is_integer() {
                    self.err(at, format!("match pattern: expected `{}`, found a range of whole numbers", inner));
                    return;
                }
                for e in low.iter().chain(high) {
                    whole(e).into_iter().for_each(|n| self.check_literal_range(n, inner, e.span));
                }
            }
            Pattern::Variant { enum_name, variant, parts } => {
                let payload = self.variant_of(enum_name, variant, inner, of, at);
                if let Some(payload) = payload.as_ref().filter(|payload| payload.len() != parts.len()) {
                    self.err(at, format!("`{}::{}` has {} payload value(s), pattern binds {}", enum_name, variant, payload.len(), parts.len()));
                }
                let payload = payload.unwrap_or_default();
                for (i, p) in parts.iter().enumerate() {
                    self.shape(p, payload.get(i).unwrap_or(&Type::Never), None, at, out);
                }
            }
            Pattern::Struct { name, fields, rest } => {
                let known = match self.kinds(inner) {
                    Kind::Parts(Some(of), known) if is_of(&of, name) => known,
                    _ => {
                        self.err(at, format!("pattern for struct `{}` used on a value of `{}`", name, inner));
                        Vec::new()
                    }
                };
                for (field, p) in fields {
                    let t = known.iter().find(|(f, _)| f == field).map(|(_, t)| t.clone());
                    if t.is_none() && !known.is_empty() {
                        self.err(at, format!("struct `{}` has no field `{}`", name, field));
                    }
                    self.shape(p, &t.unwrap_or(Type::Never), None, at, out);
                }
                let left: Vec<&str> = known.iter().map(|(f, _)| f.as_str()).filter(|f| !fields.iter().any(|(g, _)| g == f)).collect();
                if !rest && !left.is_empty() {
                    self.err(at, format!("this pattern leaves out `{}` of `{}`; write `..` behind the other fields", left.join("`, `"), name));
                }
            }
            Pattern::Tuple(parts) => {
                let known = match self.kinds(inner) {
                    Kind::Parts(None, known) if known.len() == parts.len() => known,
                    Kind::Parts(None, known) => {
                        self.err(at, format!("pattern for {} value(s) used on a tuple of {}", parts.len(), known.len()));
                        Vec::new()
                    }
                    _ => {
                        self.err(at, format!("pattern for a tuple used on a value of `{}`", inner));
                        Vec::new()
                    }
                };
                for (i, p) in parts.iter().enumerate() {
                    self.shape(p, known.get(i).map_or(&Type::Never, |(_, t)| t), None, at, out);
                }
            }
            Pattern::Or(alts) => {
                let mut agreed: Option<Vec<(String, Type)>> = None;
                for alt in alts {
                    let mut names = Vec::new();
                    self.shape(alt, t, of, at, &mut names);
                    names.sort_by(|a, b| a.0.cmp(&b.0));
                    if agreed.as_ref().is_some_and(|first| *first != names) {
                        self.err(at, "or-pattern alternatives must bind the same names with the same types".to_string());
                    }
                    agreed.get_or_insert(names);
                }
                out.extend(agreed.unwrap_or_default());
            }
        }
    }

    /// What the variant has inside, in a pattern for a value of type `t`.
    fn variant_of(&mut self, enum_name: &str, variant: &str, t: &Type, of: Option<&Expr>, at: Span) -> Option<Vec<Type>> {
        let payload_of = |all: &[(String, Vec<Type>)]| all.iter().find(|(v, _)| v == variant).map(|(_, payload)| payload.clone());
        let known = match t {
            Type::Named(n) => self.checked.enums.get(n).map(|all| (n.clone(), payload_of(all))),
            Type::App(b, ts) => self.open_variants(b, ts).map(|all| (t.to_string(), payload_of(&all))),
            _ => None,
        };
        let Some((name, payload)) = known else {
            self.err(at, format!("pattern for enum `{}` used on a value of `{}`", enum_name, t));
            return None;
        };
        if !is_of(&name, enum_name) {
            let hint = of.filter(|_| self.inside(t).is_some_and(|(inner, _)| is_of(&inner.to_string(), enum_name))).map(expr_source);
            let hint = hint.map_or(String::new(), |of| format!("; write `{0}?`, or `{0}.unwrap()`, for the one in it", of));
            self.err(at, format!("pattern for enum `{}` used on a value of `{}`{}", enum_name, name, hint));
            return None;
        }
        if payload.is_none() {
            self.err(at, format!("enum `{}` has no variant `{}`", enum_name, variant));
        }
        payload
    }

    /// Whether `t` is a struct or a tuple, or a reference to one.
    pub(super) fn has_parts(&self, t: &Type) -> bool {
        match t {
            Type::Ref(t, _) => self.has_parts(t),
            Type::Named(n) => self.checked.structs.contains_key(n) && !self.checked.opaque.contains_key(n),
            Type::App(b, _) => matches!(self.registry.generics.get(b), Some((_, crate::mono::Generic::Struct(_)))),
            t => matches!(t, Type::Unit | Type::Tuple(_)),
        }
    }

    /// What tells the values of type `t` apart.
    fn kinds(&self, t: &Type) -> Kind {
        match t {
            Type::Ref(t, _) => self.kinds(t),
            Type::IntLit => Kind::Numbers(i64::MIN.into(), i64::MAX.into()),
            Type::Bool => Kind::Bool,
            Type::Named(n) => match self.checked.enums.get(n) {
                Some(variants) => Kind::Enum(n.clone(), variants.clone()),
                None => match self.checked.structs.get(n).filter(|_| !self.checked.opaque.contains_key(n)) {
                    Some(fields) => Kind::Parts(Some(n.clone()), fields.clone()),
                    None => Kind::Other,
                },
            },
            Type::App(b, ts) => match (self.open_variants(b, ts), self.open_fields(b, ts)) {
                (Some(variants), _) => Kind::Enum(t.to_string(), variants),
                (_, Some(fields)) => Kind::Parts(Some(t.to_string()), fields),
                _ => Kind::Other,
            },
            Type::Unit => Kind::Parts(None, Vec::new()),
            Type::Tuple(ts) => Kind::Parts(None, ts.iter().enumerate().map(|(i, t)| (i.to_string(), t.clone())).collect()),
            t => int_type_range(t).map_or(Kind::Other, |(low, high)| Kind::Numbers(low, high)),
        }
    }

    /// Checks the pattern of `let P = e;`, where `e` has the type `t`. False if something is wrong, or
    /// the type is not known yet.
    pub(super) fn takes_apart(&mut self, arm: &MatchArm, e: &Expr, t: &Type) -> bool {
        let errors = self.errors.len();
        self.shape(&arm.pattern, t, Some(e), arm.span, &mut Vec::new());
        let open = type_contains(t, &HashMap::new(), &HashMap::new(), &|t| matches!(t, Type::Never | Type::Open(_)));
        if self.errors.len() == errors && !open {
            self.cases(std::slice::from_ref(arm), t, arm.span, true);
        }
        self.errors.len() == errors && !open
    }

    /// Reports the values of type `t` that no arm takes, and arms that no value gets to.
    pub(super) fn cases(&mut self, arms: &[MatchArm], t: &Type, at: Span, in_let: bool) {
        let alts = |p: &Pattern| if let Pattern::Or(alts) = p { alts.clone() } else { vec![p.clone()] };
        let each: Vec<(Vec<Pattern>, &MatchArm)> = arms.iter().map(|a| (alts(&a.pattern), a)).collect();
        let each: Vec<(&Pattern, &MatchArm)> = each.iter().flat_map(|(alts, a)| alts.iter().map(move |p| (p, *a))).collect();
        let rows = each.iter().enumerate().map(|(i, (p, a))| Row { cells: vec![p], arm: i, sure: a.guard().is_none() }).collect();
        let mut cases = Cases { of: self, reached: vec![false; each.len()], steps: 0 };
        let missing = cases.left(rows, vec![t.clone()]);
        let (reached, steps) = (cases.reached, cases.steps);
        if steps > MOST_STEPS {
            self.err(at, "this `match` has too many combinations of patterns to look at; put a `match` in one of its arms".to_string());
            return;
        }
        if !missing.is_empty() {
            let more = if missing.len() > SHOWN { ", and more" } else { "" };
            let missing: Vec<String> = missing.into_iter().take(SHOWN).map(|mut w| w.remove(0)).collect();
            let (place, hint) = if in_let { (" in `let`", "; write `if let`, or a `match` that says what to do then") } else { ("", "") };
            self.err(at, format!("non-exhaustive match{}; missing: {}{}{}", place, missing.join(", "), more, hint));
        }
        let mut rest = false;
        for (i, (p, a)) in each.iter().enumerate() {
            // A `_` that has nothing left, or arms behind it, do no harm.
            rest |= matches!(p, Pattern::Wildcard);
            if reached[i] || rest {
                continue;
            }
            match each[..i].iter().find(|(p, a)| a.guard().is_none() && matches!(p, Pattern::Name(..)) && p.takes_all()) {
                Some((Pattern::Name(n, _), _)) => self.err(a.span, format!("duplicate match arm for `{}`; `{}` before it is a name for any value", shown(p), n)),
                _ => self.err(a.span, format!("duplicate match arm for `{}`; the arms before it take all of that", shown(p))),
            }
        }
    }
}

/// What the message says of missing cases, at most.
const SHOWN: usize = 3;
/// Patterns in patterns can have more combinations than anybody has time for.
const MOST_STEPS: usize = 200_000;

fn shown(p: &Pattern) -> String {
    p.text(&mut expr_source)
}

/// Whether the enum or struct called `name` in the program with its types is `written` in a pattern.
fn is_of(name: &str, written: &str) -> bool {
    name == written || name.strip_prefix(written).is_some_and(|rest| rest.starts_with('<'))
}

/// `Maybe::Yes` for `std::result::Maybe<i64>`.
fn short(name: &str) -> &str {
    let name = name.split('<').next().unwrap_or(name);
    name.rsplit("::").next().unwrap_or(name)
}

/// See `FnCtx::kinds`.
enum Kind {
    Enum(String, Vec<(String, Vec<Type>)>),
    /// A struct with its name, or a tuple, whose fields are numbers. There is only one shape.
    Parts(Option<String>, Vec<(String, Type)>),
    Bool,
    /// Whole numbers from the first to the last.
    Numbers(i128, i128),
    /// Text, and all that patterns only have names for.
    Other,
}

/// An arm, as far as it is still to be looked at: the patterns for the parts of the value that are left.
struct Row<'p> {
    cells: Vec<&'p Pattern>,
    arm: usize,
    /// It has no guard.
    sure: bool,
}

/// Goes through all values, by what the first part can be, and drops the arms that do not take it.
struct Cases<'c, 'a> {
    of: &'c FnCtx<'a>,
    reached: Vec<bool>,
    steps: usize,
}

impl<'p> Cases<'_, '_> {
    /// Values that no row takes, one pattern for each of `types`. Not all of them: more than are shown.
    fn left(&mut self, rows: Vec<Row<'p>>, types: Vec<Type>) -> Vec<Vec<String>> {
        self.steps += 1;
        if self.steps > MOST_STEPS {
            return Vec::new();
        }
        if types.is_empty() {
            for r in &rows {
                self.reached[r.arm] = true;
                if r.sure {
                    return Vec::new();
                }
            }
            return vec![Vec::new()];
        }
        if rows.is_empty() {
            return vec![types.iter().map(|_| "_".to_string()).collect()];
        }
        // Names say nothing, and each alternative is a row.
        let mut open: Vec<Row<'p>> = Vec::new();
        for r in rows {
            spread(r, &mut open);
        }
        let rest = &types[1..];
        // The rows for values whose first part is one with these `parts`.
        let taking = |fits: &dyn Fn(&'p Pattern) -> Option<Vec<&'p Pattern>>| -> Vec<Row<'p>> {
            let cells = |r: &Row<'p>| fits(r.cells[0]).map(|mut cells| {
                cells.extend(&r.cells[1..]);
                cells
            });
            open.iter().filter_map(|r| cells(r).map(|cells| Row { cells, arm: r.arm, sure: r.sure })).collect()
        };
        let any = |p: &'p Pattern| matches!(p, Pattern::Wildcard);
        let mut out = Vec::new();
        let kind = self.of.kinds(&types[0]);
        match kind {
            _ if open.iter().all(|r| any(r.cells[0])) => {
                let left = self.left(taking(&|_| Some(Vec::new())), rest.to_vec());
                out.extend(left.into_iter().map(|w| [vec!["_".to_string()], w].concat()));
            }
            Kind::Enum(name, variants) => {
                let named: HashSet<&str> = open.iter().filter_map(|r| if let Pattern::Variant { variant, .. } = r.cells[0] { Some(variant.as_str()) } else { None }).collect();
                // All others are taken by the same rows.
                let mut others = None;
                for (v, payload) in &variants {
                    let wild = || payload.iter().map(|_| &ANY).collect::<Vec<_>>();
                    let show = |parts: &[String]| format!("{}::{}{}", short(&name), v, if parts.is_empty() { String::new() } else { format!("({})", parts.join(", ")) });
                    if !named.contains(v.as_str()) {
                        let left = others.get_or_insert_with(|| self.left(taking(&|p| any(p).then(Vec::new)), rest.to_vec()));
                        out.extend(left.iter().map(|w| [vec![show(&wild().iter().map(|_| "_".to_string()).collect::<Vec<_>>())], w.clone()].concat()));
                        continue;
                    }
                    let rows = taking(&|p| match p {
                        Pattern::Variant { variant, parts, .. } if variant == v && parts.len() == payload.len() => Some(parts.iter().collect()),
                        Pattern::Wildcard => Some(wild()),
                        _ => None,
                    });
                    let left = self.left(rows, payload.iter().chain(rest).cloned().collect());
                    out.extend(left.into_iter().map(|w| [vec![show(&w[..payload.len()])], w[payload.len()..].to_vec()].concat()));
                }
            }
            Kind::Parts(name, fields) => {
                let rows = taking(&|p| match p {
                    Pattern::Struct { fields: some, .. } => Some(fields.iter().map(|(f, _)| some.iter().find(|(g, _)| f == g).map_or(&ANY, |(_, p)| p)).collect()),
                    Pattern::Tuple(parts) if parts.len() == fields.len() => Some(parts.iter().collect()),
                    Pattern::Wildcard => Some(fields.iter().map(|_| &ANY).collect()),
                    _ => None,
                });
                let show = |parts: &[String]| match &name {
                    None if parts.len() == 1 => format!("({},)", parts[0]),
                    None => format!("({})", parts.join(", ")),
                    Some(name) => {
                        let mut some: Vec<String> = fields.iter().zip(parts).filter(|(_, p)| *p != "_").map(|((f, _), p)| format!("{}: {}", f, p)).collect();
                        some.extend((some.len() < fields.len()).then(|| "..".to_string()));
                        format!("{} {{ {} }}", short(name), some.join(", "))
                    }
                };
                let left = self.left(rows, fields.iter().map(|(_, t)| t).chain(rest).cloned().collect());
                out.extend(left.into_iter().map(|w| [vec![show(&w[..fields.len()])], w[fields.len()..].to_vec()].concat()));
            }
            Kind::Bool => {
                for b in [true, false] {
                    let rows = taking(&|p| (any(p) || matches!(p, Pattern::Lit(Expr { kind: ExprKind::Bool(x), .. }) if *x == b)).then(Vec::new));
                    out.extend(self.left(rows, rest.to_vec()).into_iter().map(|w| [vec![b.to_string()], w].concat()));
                }
            }
            Kind::Numbers(low, high) => {
                // Between two ends of ranges next to each other the same rows take every number.
                let ends = |p: &Pattern| p.numbers().map(|(a, b)| (a.unwrap_or(low).max(low), b.unwrap_or(high).min(high)));
                let mut starts: Vec<i128> = open.iter().filter_map(|r| ends(r.cells[0])).flat_map(|(a, b)| [a, b + 1]).chain([low]).filter(|n| (low..=high).contains(n)).collect();
                starts.sort_unstable();
                starts.dedup();
                let mut before: Option<(i128, Vec<Vec<String>>)> = None;
                let mut parts = Vec::new();
                for (i, from) in starts.iter().enumerate() {
                    let to = starts.get(i + 1).map_or(high, |next| next - 1);
                    let rows = taking(&|p| (any(p) || ends(p).is_some_and(|(a, b)| a <= *from && to <= b)).then(Vec::new));
                    let left = self.left(rows, rest.to_vec());
                    // What is missing in the same way is one range.
                    match &mut before {
                        Some((_, same)) if *same == left => {}
                        _ => parts.extend(before.replace((*from, left)).map(|(start, left)| (start, from - 1, left))),
                    }
                }
                parts.extend(before.map(|(start, left)| (start, high, left)));
                for (a, b, left) in parts {
                    let text = match (a == low, b == high) {
                        (true, true) => "_".to_string(),
                        _ if a == b => a.to_string(),
                        (true, _) if low < 0 => format!("..={}", b),
                        (_, true) if high >= i64::MAX.into() => format!("{}..", a),
                        _ => format!("{}..={}", a, b),
                    };
                    out.extend(left.into_iter().map(|w| [vec![text.clone()], w].concat()));
                }
            }
            // Its type is not known yet.
            Kind::Other if open.iter().any(|r| !any(r.cells[0]) && !matches!(r.cells[0], Pattern::Lit(_))) => open.iter().for_each(|r| self.reached[r.arm] = true),
            Kind::Other => {
                let texts: BTreeSet<&str> = open.iter().filter_map(|r| if let Pattern::Lit(Expr { kind: ExprKind::Str(s), .. }) = r.cells[0] { Some(s.as_str()) } else { None }).collect();
                for text in texts {
                    let rows = taking(&|p| (any(p) || matches!(p, Pattern::Lit(Expr { kind: ExprKind::Str(s), .. }) if s == text)).then(Vec::new));
                    out.extend(self.left(rows, rest.to_vec()).into_iter().map(|w| [vec![format!("{:?}", text)], w].concat()));
                }
                let left = self.left(taking(&|p| any(p).then(Vec::new)), rest.to_vec());
                out.extend(left.into_iter().map(|w| [vec!["_".to_string()], w].concat()));
            }
        }
        out.truncate(SHOWN + 1);
        out
    }
}

static ANY: Pattern = Pattern::Wildcard;

/// `r`, or a row for each alternative that its first pattern has, without the names there.
fn spread<'p>(r: Row<'p>, out: &mut Vec<Row<'p>>) {
    let with = |p: &'p Pattern| Row { cells: std::iter::once(p).chain(r.cells[1..].iter().copied()).collect(), arm: r.arm, sure: r.sure };
    match r.cells[0] {
        Pattern::Name(_, None) => out.push(with(&ANY)),
        Pattern::Name(_, Some(p)) => spread(with(p), out),
        Pattern::Or(alts) => alts.iter().for_each(|p| spread(with(p), out)),
        _ => out.push(r),
    }
}
