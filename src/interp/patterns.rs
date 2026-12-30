//! Whether a value has the shape of a pattern, and what the pattern takes out of it.

use std::borrow::Cow;

use super::*;

/// The patterns to try for an arm, one after the other: see `Pattern::ways`. Nearly all have one,
/// which is their own.
pub(super) enum Ways<'a> {
    One(Option<&'a Pattern>),
    Several(std::vec::IntoIter<Pattern>),
}

impl<'a> Ways<'a> {
    pub(super) fn of(arm: &'a MatchArm) -> Ways<'a> {
        if arm.guard().is_some() && arm.pattern.splits() { Ways::Several(arm.pattern.ways().into_iter()) } else { Ways::One(Some(&arm.pattern)) }
    }
}

impl<'a> Iterator for Ways<'a> {
    type Item = Cow<'a, Pattern>;

    fn next(&mut self) -> Option<Cow<'a, Pattern>> {
        match self {
            Ways::One(p) => p.take().map(Cow::Borrowed),
            Ways::Several(ps) => ps.next().map(Cow::Owned),
        }
    }
}

/// Declares what `p` binds if `v` fits; false if not.
pub(super) fn declare<'a>(p: &Cow<'a, Pattern>, v: &Value, env: &mut Env<'a>) -> bool {
    match p {
        Cow::Borrowed(p) => {
            let mut bound: Vec<(&'a str, Value)> = Vec::new();
            let all = fits(p, v, &mut bound);
            bound.into_iter().filter(|_| all).for_each(|(n, v)| env.insert(n, v));
            all
        }
        Cow::Owned(p) => {
            let mut bound = Vec::new();
            let all = fits(p, v, &mut bound);
            bound.into_iter().filter(|_| all).for_each(|(n, v)| env.insert(n.to_string(), v));
            all
        }
    }
}

fn fits<'p>(p: &'p Pattern, v: &Value, out: &mut Vec<(&'p str, Value)>) -> bool {
    match (p, v) {
        (Pattern::Wildcard, _) => true,
        (Pattern::Name(n, inside), _) => {
            out.push((n, v.clone()));
            inside.as_ref().is_none_or(|p| fits(p, v, out))
        }
        (Pattern::Or(alts), _) => {
            let before = out.len();
            alts.iter().any(|p| {
                out.truncate(before);
                fits(p, v, out)
            })
        }
        (_, Value::Ref(cell)) => fits(p, &cell.borrow().clone(), out),
        (Pattern::Lit(e), _) => match (&e.kind, v) {
            (ExprKind::Str(a), Value::Str(b) | Value::OwnedStr(b)) => a.as_bytes() == b.as_slice(),
            (ExprKind::Bool(a), Value::Bool(b)) => a == b,
            _ => v.wide().is_some_and(|n| whole(e) == Some(n)),
        },
        (Pattern::Range { .. }, _) => {
            v.wide().zip(p.numbers()).is_some_and(|(n, (low, high))| low.is_none_or(|low| low <= n) && high.is_none_or(|high| n <= high))
        }
        (Pattern::Variant { variant, parts, .. }, Value::Enum(e)) => e.variant == *variant && parts.iter().zip(&e.payload).all(|(p, v)| fits(p, v, out)),
        (Pattern::Struct { fields, .. }, Value::Struct(s)) => {
            fields.iter().all(|(f, p)| s.fields.iter().find(|(g, _)| **g == **f).is_some_and(|(_, v)| fits(p, v, out)))
        }
        (Pattern::Tuple(parts), Value::Tuple(vs)) => parts.iter().zip(vs).all(|(p, v)| fits(p, v, out)),
        (Pattern::Tuple(parts), Value::Unit) => parts.is_empty(),
        (Pattern::Variant { .. } | Pattern::Struct { .. } | Pattern::Tuple(_), _) => false,
    }
}

/// Takes out of `v`, which has no name, what `p` has bound.
pub(super) fn take_bound(v: &mut Value, p: &Pattern) {
    match (v, p) {
        (v, Pattern::Name(..)) => *v = Value::Unit,
        (Value::Enum(e), Pattern::Variant { variant, parts, .. }) if e.variant == *variant => {
            Rc::make_mut(e).payload.iter_mut().zip(parts).for_each(|(v, p)| take_bound(v, p));
        }
        (Value::Struct(s), Pattern::Struct { fields, .. }) => {
            for (f, v) in Rc::make_mut(s).fields.iter_mut() {
                fields.iter().filter(|(g, _)| **g == **f).for_each(|(_, p)| take_bound(v, p));
            }
        }
        (Value::Tuple(vs), Pattern::Tuple(parts)) => vs.iter_mut().zip(parts).for_each(|(v, p)| take_bound(v, p)),
        (v, Pattern::Or(alts)) => {
            if let Some(p) = alts.iter().find(|p| fits(p, v, &mut Vec::new())) {
                take_bound(v, p);
            }
        }
        _ => {}
    }
}
