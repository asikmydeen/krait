//! What the classes of an element come to: for each combination of states and widths of the
//! window that makes a difference, a row of properties with numbers. `std/ui/style.kr` reads
//! them with the same numbers (`Property`). No CSS is left when a program runs.

use std::collections::{BTreeSet, HashMap};

use super::css::{self, closing, split, trim, Condition, Declaration, Rule, Sheet, Spot, Token};

/// One property of a row: which it is, the kind of its value, and two numbers.
pub type Entry = [i64; 4];

// Kinds of lengths, as in `std/ui/layout.kr`, and two for the size of the window.
const AUTO: i64 = 0;
const LENGTH: i64 = 1;
const PART: i64 = 5;
const OF_WIDTH: i64 = 6;
const OF_HEIGHT: i64 = 7;
/// Times the size of the font, in 1/1000000.
const TIMES: i64 = 8;
const SHARE: i64 = 9;
/// The same, but what is inside inherits the length and not the factor.
const TIMES_HERE: i64 = 10;
/// 100 percent.
const WHOLE: f64 = 1e8;
/// A color that is the one of the text.
const CURRENT: i64 = 1;

/// The numbers of the properties. Of two next to each other the first is for x.
#[rustfmt::skip]
mod p {
    pub const DISPLAY: i64 = 1; pub const GONE: i64 = 2; pub const ABSOLUTE: i64 = 3; pub const CLIPS: i64 = 4;
    pub const WRAPS: i64 = 5; pub const GROW: i64 = 6; pub const SHRINK: i64 = 7; pub const BASIS: i64 = 8;
    pub const ORDER: i64 = 9; pub const SIZE: i64 = 10; pub const LEAST: i64 = 12; pub const MOST: i64 = 14;
    pub const RATIO: i64 = 16; pub const BEFORE: i64 = 17; pub const AFTER: i64 = 19;
    pub const MARGIN_BEFORE: i64 = 21; pub const MARGIN_AFTER: i64 = 23; pub const BORDER_BEFORE: i64 = 25;
    pub const BORDER_AFTER: i64 = 27; pub const INSET_BEFORE: i64 = 29; pub const INSET_AFTER: i64 = 31;
    pub const GAP: i64 = 33; pub const ALIGN_ITEMS: i64 = 35; pub const ALIGN_SELF: i64 = 36;
    pub const ALIGN_CONTENT: i64 = 37; pub const JUSTIFY_CONTENT: i64 = 38; pub const JUSTIFY_ITEMS: i64 = 39;
    pub const JUSTIFY_SELF: i64 = 40; pub const COLUMNS: i64 = 41; pub const ROWS: i64 = 44;
    pub const MORE_COLUMNS: i64 = 47; pub const MORE_ROWS: i64 = 50; pub const CELL: i64 = 53;
    pub const WAY: i64 = 55; pub const CLAMP: i64 = 56; pub const CLIPS_BELOW: i64 = 57;
    pub const FONT_SIZE: i64 = 60; pub const LINE_HEIGHT: i64 = 61; pub const SPACING: i64 = 62;
    pub const WHITE_SPACE: i64 = 63; pub const COLOR: i64 = 64; pub const WEIGHT: i64 = 65; pub const ITALIC: i64 = 66;
    pub const TEXT_ALIGN: i64 = 67; pub const LINES: i64 = 68; pub const FAMILY: i64 = 69; pub const ELLIPSIS: i64 = 70;
    pub const CURSOR: i64 = 71; pub const INVISIBLE: i64 = 72;
    pub const BACKGROUND: i64 = 80; pub const BORDER_COLOR: i64 = 81; pub const RADIUS: i64 = 85;
    pub const OPACITY: i64 = 90;
    pub const OUTLINE: i64 = 93; pub const OUTLINE_COLOR: i64 = 94; pub const OUTLINE_OFFSET: i64 = 95;
    pub const SHADOW: i64 = 96; pub const SHADOW_BLUR: i64 = 97; pub const SHADOW_COLOR: i64 = 98; pub const NO_SHADOWS: i64 = 99;
    pub const GRADIENT: i64 = 100; pub const STOP: i64 = 101;
    /// Only here: whether the line of a border (of four) or outline is `none`, whatever its width.
    pub const NO_BORDER: i64 = 200; pub const NO_OUTLINE: i64 = 204;
}

/// All that an element with some classes can be. `rows[i]` holds for the `i`-th combination.
pub struct Look {
    /// The bits of states that make a difference, from the lowest.
    pub states: u32,
    /// The widths of the window at which something changes, in 1/64 of a pixel.
    pub widths: Vec<i64>,
    /// For each part between the widths, for each combination of the states.
    pub rows: Vec<Vec<Entry>>,
}

/// What is wrong with the use of a class, and where in the CSS.
#[derive(Debug, PartialEq)]
pub struct Wrong {
    pub message: String,
    pub spot: Option<Spot>,
}

fn wrong(message: String, spot: Spot) -> Wrong {
    Wrong { message, spot: Some(spot) }
}

/// All rows that a program needs, for `table_text` in `std/ui/style.kr`. Number 0 is what has
/// no classes, and the first row of each kind is empty.
pub struct Table {
    looks: Vec<(u32, Vec<i64>, Vec<[usize; 3]>)>,
    /// What decides about places, what goes on to the texts inside, and what is only drawn.
    rows: [Vec<Vec<Entry>>; 3],
}

impl Table {
    pub fn new() -> Table {
        Table { looks: vec![(0, Vec::new(), vec![[0; 3]])], rows: std::array::from_fn(|_| vec![Vec::new()]) }
    }

    /// Returns the number of the look.
    pub fn add(&mut self, look: Look) -> i64 {
        let rows = look.rows.into_iter().map(|row| {
            std::array::from_fn(|kind| {
                let own: Vec<Entry> = row.iter().filter(|e| group(e[0]) == kind).copied().collect();
                let known = &mut self.rows[kind];
                known.iter().position(|r| *r == own).unwrap_or_else(|| {
                    known.push(own);
                    known.len() - 1
                })
            })
        }).collect();
        let new = (look.states, look.widths, rows);
        let at = self.looks.iter().position(|l| *l == new).unwrap_or_else(|| {
            self.looks.push(new);
            self.looks.len() - 1
        });
        at as i64
    }

    /// Numbers with a space between them.
    pub fn text(&self) -> String {
        let mut out: Vec<i64> = vec![self.looks.len() as i64];
        for (states, widths, rows) in &self.looks {
            out.extend([i64::from(*states), widths.len() as i64]);
            out.extend(widths);
            out.extend(rows.iter().flatten().map(|r| *r as i64));
        }
        for rows in &self.rows {
            out.push(rows.len() as i64);
            for r in rows {
                out.push(r.len() as i64);
                out.extend(r.iter().flatten());
            }
        }
        out.push(0);
        out.iter().map(i64::to_string).collect::<Vec<_>>().join(" ")
    }
}

fn group(id: i64) -> usize {
    match id {
        ..60 => 0,
        60..80 if id != p::ELLIPSIS => 1,
        _ => 2,
    }
}

/// The rows for properties that an element has itself: `width = "50%"`.
pub fn own(sheet: &Sheet, properties: &[(String, String)]) -> Result<Look, (usize, String)> {
    let mut rule = Rule { class: Some(String::new()), when: Condition::ALWAYS, declarations: Vec::new(), layer: Vec::new(), specificity: 0, order: 0, problem: None };
    for (i, (name, value)) in properties.iter().enumerate() {
        let value = css::value(value).map_err(|msg| (i, msg))?;
        rule.declarations.push(Declaration { name: name.clone(), value, is_important: false, spot: Spot { file: 0, line: i } });
    }
    rows(sheet, vec![&rule], "").map_err(|e| (e.spot.map_or(0, |s| s.line), e.message))
}

/// The numbers of a property that a program can compute, and what it computes.
pub fn computed(name: &str) -> Option<(&'static [i64], Computed)> {
    use Computed::*;
    Some(match name {
        "width" => (&[p::SIZE], Pixels),
        "height" => (&[p::SIZE + 1], Pixels),
        "min-width" => (&[p::LEAST], Pixels),
        "min-height" => (&[p::LEAST + 1], Pixels),
        "max-width" => (&[p::MOST], Pixels),
        "max-height" => (&[p::MOST + 1], Pixels),
        "flex-basis" => (&[p::BASIS], Pixels),
        "gap" => (&[p::GAP, p::GAP + 1], Pixels),
        "column-gap" => (&[p::GAP], Pixels),
        "row-gap" => (&[p::GAP + 1], Pixels),
        "padding" => (&[p::BEFORE, p::BEFORE + 1, p::AFTER, p::AFTER + 1], Pixels),
        "padding-left" => (&[p::BEFORE], Pixels),
        "padding-top" => (&[p::BEFORE + 1], Pixels),
        "padding-right" => (&[p::AFTER], Pixels),
        "padding-bottom" => (&[p::AFTER + 1], Pixels),
        "margin" => (&[p::MARGIN_BEFORE, p::MARGIN_BEFORE + 1, p::MARGIN_AFTER, p::MARGIN_AFTER + 1], Pixels),
        "margin-left" => (&[p::MARGIN_BEFORE], Pixels),
        "margin-top" => (&[p::MARGIN_BEFORE + 1], Pixels),
        "margin-right" => (&[p::MARGIN_AFTER], Pixels),
        "margin-bottom" => (&[p::MARGIN_AFTER + 1], Pixels),
        "inset" => (&[p::INSET_BEFORE, p::INSET_BEFORE + 1, p::INSET_AFTER, p::INSET_AFTER + 1], Pixels),
        "left" => (&[p::INSET_BEFORE], Pixels),
        "top" => (&[p::INSET_BEFORE + 1], Pixels),
        "right" => (&[p::INSET_AFTER], Pixels),
        "bottom" => (&[p::INSET_AFTER + 1], Pixels),
        "border-width" => (&[p::BORDER_BEFORE, p::BORDER_BEFORE + 1, p::BORDER_AFTER, p::BORDER_AFTER + 1], Pixels),
        "border-radius" => (&[p::RADIUS, p::RADIUS + 1, p::RADIUS + 2, p::RADIUS + 3], Pixels),
        "outline-width" => (&[p::OUTLINE], Pixels),
        "font-size" => (&[p::FONT_SIZE], Pixels),
        "line-height" => (&[p::LINE_HEIGHT], Pixels),
        "letter-spacing" => (&[p::SPACING], Pixels),
        "flex-grow" => (&[p::GROW], Number),
        "flex-shrink" => (&[p::SHRINK], Number),
        "opacity" => (&[p::OPACITY], Number),
        "order" => (&[p::ORDER], Whole),
        "font-weight" => (&[p::WEIGHT], Whole),
        "line-clamp" => (&[p::CLAMP], Whole),
        "color" => (&[p::COLOR], Color),
        "background" | "background-color" => (&[p::BACKGROUND], Color),
        "border-color" => (&[p::BORDER_COLOR, p::BORDER_COLOR + 1, p::BORDER_COLOR + 2, p::BORDER_COLOR + 3], Color),
        "outline-color" => (&[p::OUTLINE_COLOR], Color),
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Computed {
    Pixels,
    /// An `f64`, kept in 1/1000.
    Number,
    Whole,
    Color,
}

/// Whether `set` knows a property.
pub fn is_property(name: &str) -> bool {
    computed(name).is_some() || PROPERTIES.contains(&name) || matches!(side_of(name), (base, sides) if !sides.is_empty() && matches!(base.as_str(), "padding" | "margin" | "inset" | "border" | "border-width" | "border-color"))
}

/// Those that `computed` does not have.
const PROPERTIES: [&str; 56] = [
    "display", "flex-direction", "flex-wrap", "flex-flow", "flex", "aspect-ratio", "align-items", "align-self", "align-content", "justify-content",
    "justify-items", "justify-self", "place-items", "place-self", "place-content", "grid-template-columns", "grid-template-rows", "grid-auto-columns",
    "grid-auto-rows", "grid-auto-flow", "grid-column", "grid-row", "grid-column-start", "grid-column-end", "grid-row-start", "grid-row-end", "position",
    "overflow", "overflow-x", "overflow-y", "box-sizing", "visibility", "white-space", "font-style", "text-align", "text-decoration", "text-decoration-line",
    "text-overflow", "font-family", "background-image", "border", "border-style", "border-top-left-radius", "border-top-right-radius",
    "border-bottom-right-radius", "border-bottom-left-radius", "box-shadow", "cursor", "outline-offset", "outline-style", "outline", "inline-size",
    "block-size", "min-inline-size", "max-inline-size", "border-start-start-radius",
];

/// The rows for the classes in `text`.
pub fn look(sheet: &Sheet, text: &str) -> Result<Look, Wrong> {
    let mut rules: Vec<&Rule> = Vec::new();
    for class in text.split_whitespace() {
        let own: Vec<&Rule> = sheet.rules.iter().filter(|r| r.class.as_deref() == Some(class)).collect();
        if own.is_empty() {
            let near = crate::suggest::closest(class, sheet.rules.iter().filter_map(|r| r.class.as_deref()));
            let hint = near.first().map(|n| format!("; did you mean `{}`?", n)).unwrap_or_default();
            return Err(Wrong { message: format!("no CSS has a class `{}`{}", class, hint), spot: None });
        }
        for r in own {
            if let Some((spot, msg)) = &r.problem {
                return Err(wrong(format!("the class `{}` cannot be used: {}", class, msg), *spot));
            }
            if r.when.is_possible() && !rules.iter().any(|o| std::ptr::eq(*o, r)) {
                rules.push(r);
            }
        }
    }
    rows(sheet, rules, text)
}

fn rows(sheet: &Sheet, rules: Vec<&Rule>, text: &str) -> Result<Look, Wrong> {
    let shared: Vec<&Rule> = sheet.rules.iter().filter(|r| r.class.is_none() && r.problem.is_none()).collect();
    let used = |f: &mut dyn FnMut(&Condition)| {
        rules.iter().for_each(|r| f(&r.when));
        // What is not about a class only gives values to `var()`.
        shared.iter().filter(|r| r.declarations.iter().any(|d| d.name.starts_with("--"))).for_each(|r| f(&r.when));
    };
    let mut states = 0;
    let mut widths = BTreeSet::new();
    used(&mut |c| {
        states |= c.is | c.is_not;
        for x in [c.from, c.to] {
            if x > 0.0 && x.is_finite() {
                widths.insert((x * 64.0).round() as i64);
            }
        }
    });
    let bits: Vec<u32> = (0..32).map(|b| 1 << b).filter(|b| states & b != 0).collect();
    let count = (widths.len() + 1) << bits.len();
    if count > 1024 {
        return Err(Wrong { message: format!("`{}` has {} combinations of states and widths, and there may be 1024", text, count), spot: None });
    }
    let widths: Vec<i64> = widths.into_iter().collect();
    let mut rows = Vec::new();
    for w in 0..=widths.len() {
        let width = if w == 0 { 0.0 } else { widths[w - 1] as f64 / 64.0 };
        for combination in 0..1u32 << bits.len() {
            let now = bits.iter().enumerate().filter(|(i, _)| combination >> i & 1 == 1).fold(0, |a, (_, b)| a | b);
            let holds = |r: &&&Rule| r.when.holds(now, width);
            let mut out = Row { sheet, custom: HashMap::new(), values: HashMap::new(), font: None };
            out.cascade(shared.iter().filter(holds).copied().collect(), rules.iter().filter(holds).copied().collect())?;
            rows.push(out.entries());
        }
    }
    Ok(Look { states, widths, rows })
}

/// A length or number: the sum of its parts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Sum {
    number: f64,
    px: f64,
    percent: f64,
    em: f64,
    of_width: f64,
    of_height: f64,
}

impl Sum {
    fn parts(&self) -> [f64; 6] {
        [self.number, self.px, self.percent, self.em, self.of_width, self.of_height]
    }

    fn of(x: [f64; 6]) -> Sum {
        Sum { number: x[0], px: x[1], percent: x[2], em: x[3], of_width: x[4], of_height: x[5] }
    }

    fn map2(&self, o: &Sum, f: impl Fn(f64, f64) -> f64) -> Sum {
        let (a, b) = (self.parts(), o.parts());
        Sum::of(std::array::from_fn(|i| f(a[i], b[i])))
    }

    fn times(&self, x: f64) -> Sum {
        // `infinity * 1px`, with parts that are 0.
        Sum::of(self.parts().map(|p| if p == 0.0 { 0.0 } else { (p * x).clamp(-1e7, 1e7) }))
    }

    /// Whether it is nothing but a number.
    fn is_number(&self) -> bool {
        self.parts()[1..].iter().all(|p| *p == 0.0)
    }

    /// The only part of it, or that of 0.
    fn only(&self) -> Option<usize> {
        let mut all = (0..6).filter(|i| self.parts()[*i] != 0.0);
        let first = all.next().unwrap_or(6);
        all.next().is_none().then_some(first)
    }
}

struct Row<'s> {
    sheet: &'s Sheet,
    /// The values of custom properties, `--name`.
    custom: HashMap<String, &'s Declaration>,
    values: HashMap<i64, Vec<Entry>>,
    /// The size of the font in pixels, when the classes say it.
    font: Option<f64>,
}

type Value<T> = Result<T, String>;

impl<'s> Row<'s> {
    fn cascade(&mut self, shared: Vec<&'s Rule>, own: Vec<&'s Rule>) -> Result<(), Wrong> {
        // Those that win come last. With `!important` the order of layers is the other way.
        let mut all: Vec<(&'s Rule, &'s Declaration)> = Vec::new();
        for rules in [shared, own] {
            let start = all.len();
            for r in rules {
                all.extend(r.declarations.iter().map(|d| (r, d)));
            }
            all[start..].sort_by(|(a, x), (b, y)| {
                let layers = if x.is_important { b.layer.cmp(&a.layer) } else { a.layer.cmp(&b.layer) };
                x.is_important.cmp(&y.is_important).then(layers).then(a.specificity.cmp(&b.specificity)).then(a.order.cmp(&b.order))
            });
        }
        for (_, d) in all.iter().filter(|(_, d)| d.name.starts_with("--")) {
            self.custom.insert(d.name.clone(), d);
        }
        // The font first: `em` is about it.
        let is_font = |d: &Declaration| d.name == "font-size";
        let own = all.iter().filter(|(r, d)| r.class.is_some() && !d.name.starts_with("--"));
        let (fonts, rest): (Vec<_>, Vec<_>) = own.partition(|(_, d)| is_font(d));
        for (r, d) in fonts.into_iter().chain(rest) {
            let class = r.class.as_deref().unwrap_or_default();
            let fail = |msg: String| wrong(if class.is_empty() { msg } else { format!("the class `{}` cannot be used: `{}`: {}", class, d.name, msg) }, d.spot);
            let value = self.with_values(&d.value, 0).map_err(fail)?;
            // Without a value for a `var()` the property does nothing.
            if let Some(value) = value {
                self.set(&d.name, trim(&value)).map_err(fail)?;
            }
        }
        Ok(())
    }

    fn entries(&self) -> Vec<Entry> {
        let is_none = |id: i64| self.values.get(&id).is_some_and(|v| v[0][2] == 1);
        let mut all: Vec<Entry> = Vec::new();
        let mut ids: Vec<&i64> = self.values.keys().filter(|id| **id < p::NO_BORDER).collect();
        ids.sort();
        for id in ids {
            let line = [p::BORDER_BEFORE, p::BORDER_BEFORE + 1, p::BORDER_AFTER, p::BORDER_AFTER + 1].iter().position(|b| b == id);
            if line.is_some_and(|i| is_none(p::NO_BORDER + i as i64)) || *id == p::OUTLINE && is_none(p::NO_OUTLINE) {
                all.push([*id, 0, 0, 0]);
            } else {
                all.extend(&self.values[id]);
            }
        }
        all
    }

    /// `value` with what each `var()` is, or nothing if one has no value.
    fn with_values(&self, value: &[Token], depth: usize) -> Value<Option<Vec<Token>>> {
        if depth > 30 {
            return Err("a `var()` needs itself".to_string());
        }
        let mut out = Vec::new();
        let mut i = 0;
        while i < value.len() {
            let Token::Function(f) = &value[i] else {
                out.push(value[i].clone());
                i += 1;
                continue;
            };
            if f != "var" {
                out.push(value[i].clone());
                i += 1;
                continue;
            }
            let end = closing(value, i);
            let inside = &value[i + 1..end];
            let comma = inside.iter().position(|t| *t == Token::Delim(','));
            let name = trim(&inside[..comma.unwrap_or(inside.len())]);
            let [Token::Ident(name)] = name else { return Err("a `var()` has no name in it".to_string()) };
            let set = self.custom.get(name).map(|d| d.value.as_slice()).filter(|v| *v != [Token::Ident("initial".to_string())]);
            let found = match set.or(self.sheet.initial.get(name).map(|v| v.as_slice())) {
                Some(v) => self.with_values(v, depth + 1)?,
                None => None,
            };
            match (found, comma) {
                (Some(v), _) => out.extend(v),
                (None, Some(c)) => match self.with_values(&inside[c + 1..], depth + 1)? {
                    Some(v) => out.extend(trim(&v).to_vec()),
                    None => return Ok(None),
                },
                (None, None) => return Ok(None),
            }
            i = end + 1;
        }
        Ok(Some(out))
    }

    fn put(&mut self, id: i64, kind: i64, a: i64, b: i64) {
        self.values.insert(id, vec![[id, kind, a, b]]);
    }

    fn number(&mut self, id: i64, a: i64) {
        self.put(id, 0, a, 0);
    }

    fn size(&self, t: &[Token]) -> Value<[i64; 3]> {
        if let [Token::Ident(w)] = t {
            return match w.as_str() {
                "auto" | "none" | "content" | "normal" => Ok([AUTO, 0, 0]),
                "min-content" => Ok([2, 0, 0]),
                "max-content" => Ok([3, 0, 0]),
                "fit-content" => Ok([4, 0, 0]),
                "medium" => Ok([LENGTH, 3 * 64, 0]),
                _ => Err(format!("`{}` is no length that is supported", w)),
            };
        }
        self.length(&sum(t)?)
    }

    fn length(&self, s: &Sum) -> Value<[i64; 3]> {
        if s.number != 0.0 {
            return Err("a number needs a unit here, such as `px`".to_string());
        }
        let mut px = s.px;
        if s.em != 0.0 {
            px += s.em * self.font.ok_or("`em` needs a `font-size` in `px` or `rem` from the same classes")?;
        }
        let px = (px.clamp(-1e7, 1e7) * 64.0).round() as i64;
        let part = |x: f64| (x * WHOLE / 100.0).round() as i64;
        match (s.percent != 0.0, s.of_width != 0.0, s.of_height != 0.0) {
            (false, false, false) => Ok([LENGTH, px, 0]),
            (true, false, false) => Ok([PART, px, part(s.percent)]),
            (false, true, false) => Ok([OF_WIDTH, px, part(s.of_width)]),
            (false, false, true) => Ok([OF_HEIGHT, px, part(s.of_height)]),
            _ => Err("only one of `%`, `vw` and `vh` can be in a sum".to_string()),
        }
    }

    fn set_size(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let mut s = self.size(t)?;
        // `0%` depends on what is around it, as other percentages do.
        if matches!(t, [Token::Percent(_)]) {
            s[0] = PART;
        }
        self.put(id, s[0], s[1], s[2]);
        Ok(())
    }

    /// One to four values for the four sides, `ids` for left, top, right and bottom.
    fn sides(&mut self, ids: [i64; 4], t: &[Token], set: fn(&mut Self, i64, &[Token]) -> Value<()>) -> Value<()> {
        let v = words(t);
        let at = |i: usize| -> &[Token] {
            match (v.len(), i) {
                (1, _) => &v[0],
                (2, i) => &v[i % 2],
                (3, 3) => &v[1],
                (_, i) => &v[i],
            }
        };
        if v.is_empty() || v.len() > 4 {
            return Err("it takes one to four values".to_string());
        }
        for (i, id) in [ids[1], ids[2], ids[3], ids[0]].into_iter().enumerate() {
            set(self, id, at(i))?;
        }
        Ok(())
    }

    /// One or two values for the start and the end.
    fn both(&mut self, ids: [i64; 2], t: &[Token], set: fn(&mut Self, i64, &[Token]) -> Value<()>) -> Value<()> {
        let v = words(t);
        let (Some(a), Some(b)) = (v.first(), v.get(1).or(v.first())) else { return Err("it has no value".to_string()) };
        set(self, ids[0], a)?;
        set(self, ids[1], b)
    }

    fn set_color(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let (kind, c) = color(t)?;
        self.put(id, kind, c, 0);
        Ok(())
    }

    fn set_way(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let words: Vec<&str> = t.iter().filter_map(|t| if let Token::Ident(w) = t { Some(w.as_str()) } else { None }).collect();
        let last = words.last().copied().unwrap_or_default();
        self.number(id, match last {
            "normal" | "auto" => 0,
            "start" | "flex-start" | "self-start" | "left" => 1,
            "center" => 2,
            "end" | "flex-end" | "self-end" | "right" => 3,
            "stretch" => 4,
            "baseline" => 5,
            "space-between" => 6,
            "space-around" => 7,
            "space-evenly" => 8,
            _ => return Err(format!("`{}` is not supported", last)),
        });
        if words.first() == Some(&"safe") {
            return Err("`safe` is not supported".to_string());
        }
        Ok(())
    }

    fn set_border_width(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let s = if let [Token::Ident(w)] = t {
            match w.as_str() {
                "thin" => 64,
                "medium" => 3 * 64,
                "thick" => 5 * 64,
                _ => return Err(format!("`{}` is not supported", w)),
            }
        } else {
            let s = self.size(t)?;
            if s[0] != LENGTH {
                return Err("a border is as wide as a fixed length".to_string());
            }
            s[1]
        };
        self.number(id, s);
        Ok(())
    }

    fn set_line(&mut self, id: i64, t: &[Token]) -> Value<()> {
        match t {
            [Token::Ident(w)] if matches!(w.as_str(), "solid" | "none" | "hidden") => {
                self.number(id, i64::from(w != "solid"));
                Ok(())
            }
            _ => Err(format!("`{}` is not supported; borders can be `solid`", text_of(t))),
        }
    }

    fn set_radius(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let first = words(t).into_iter().next().unwrap_or_default();
        self.set_size(id, &first)
    }

    fn tracks(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let mut out = vec![[id, 0, 0, 0]];
        if !matches!(t, [Token::Ident(n)] if n == "none") {
            for word in words(t) {
                if let Some(Token::Function(f)) = word.first() {
                    if f == "repeat" {
                        let args = split(&word[1..word.len() - 1], ',');
                        let [count, what @ ..] = args.as_slice() else { return Err("`repeat()` needs a number and tracks".to_string()) };
                        let [Token::Number(n)] = count.as_slice() else { return Err(format!("`repeat({}, ...)` is not supported; it takes a number", text_of(count))) };
                        let what = words(&what.join(&Token::Delim(',')));
                        for _ in 0..(*n as usize).min(1000) {
                            for w in &what {
                                out.extend(self.track(id, w)?);
                            }
                        }
                        continue;
                    }
                }
                out.extend(self.track(id, &word)?);
            }
        }
        self.values.insert(id, out);
        Ok(())
    }

    fn track(&self, id: i64, t: &[Token]) -> Value<[Entry; 2]> {
        if let [Token::Function(f), inside @ .., Token::Close(_)] = t {
            if f == "minmax" {
                let args = split(inside, ',');
                let [least, most] = args.as_slice() else { return Err("`minmax()` takes two lengths".to_string()) };
                let least = self.size(least)?;
                let most = if let [Token::Length(n, u)] = most.as_slice() { if u == "fr" { [SHARE, (n * 1000.0).round() as i64, 0] } else { self.size(most)? } } else { self.size(most)? };
                return Ok([[id + 1, least[0], least[1], least[2]], [id + 2, most[0], most[1], most[2]]]);
            }
        }
        if let [Token::Length(n, u)] = t {
            if u == "fr" {
                return Ok([[id + 1, AUTO, 0, 0], [id + 2, SHARE, (n * 1000.0).round() as i64, 0]]);
            }
        }
        let s = self.size(t)?;
        Ok([[id + 1, s[0], s[1], s[2]], [id + 2, s[0], s[1], s[2]]])
    }

    /// `span 2 / span 2`, `1 / -1`, `2 / 4`, `3`.
    fn cell(&mut self, a: i64, t: &[Token], only: Option<bool>) -> Value<()> {
        let parts: Vec<Vec<Token>> = split(t, '/');
        let one = |t: &[Token]| -> Value<(Option<i64>, Option<i64>)> {
            match words(t).iter().map(|w| w.as_slice()).collect::<Vec<_>>().as_slice() {
                [[Token::Ident(w)]] if w == "auto" => Ok((None, None)),
                [[Token::Ident(w)], n] if w == "span" => Ok((None, Some(sum(n)?.number as i64))),
                [n] => Ok((Some(sum(n)?.number as i64), None)),
                _ => Err(format!("`{}` is not supported", text_of(t))),
            }
        };
        let before = self.values.get(&(p::CELL + a)).map_or((0, 1), |v| (v[0][2], v[0][3]));
        let (start, end) = match only {
            Some(true) => (one(t)?, if before.1 != 1 { (None, Some(before.1)) } else { (None, None) }),
            Some(false) => (if before.0 != 0 { (Some(before.0), None) } else { (None, None) }, one(t)?),
            None => (one(&parts[0])?, parts.get(1).map_or(Ok((None, None)), |e| one(e))?),
        };
        let span = start.1.or(end.1);
        let (from, count) = match (start.0, end.0, span) {
            (Some(1), Some(-1), _) => (1, -1),
            (Some(s), Some(e), _) if s > 0 && e > s => (s, e - s),
            (Some(s), None, n) if s > 0 => (s, n.unwrap_or(1)),
            (None, Some(e), n) if e > n.unwrap_or(1) => (e - n.unwrap_or(1), n.unwrap_or(1)),
            (None, None, n) => (0, n.unwrap_or(1)),
            _ => return Err(format!("`{}` is not supported", text_of(t))),
        };
        self.put(p::CELL + a, 0, from, count);
        Ok(())
    }

    fn shadows(&mut self, t: &[Token]) -> Value<()> {
        let mut out = vec![[p::NO_SHADOWS, 0, 0, 0]];
        if !matches!(t, [Token::Ident(w)] if w == "none") {
            for one in split(t, ',') {
                let (mut lengths, mut of, mut is_inset) = (Vec::new(), (CURRENT, 0), false);
                for w in words(&one) {
                    match w.as_slice() {
                        [Token::Ident(n)] if n == "inset" => is_inset = true,
                        [Token::Number(_) | Token::Length(..)] => lengths.push(self.fixed(&w)?),
                        [Token::Function(f), ..] if f == "calc" => lengths.push(self.fixed(&w)?),
                        _ => of = color(&w)?,
                    }
                }
                if lengths.len() < 2 {
                    return Err("a shadow needs how far it is moved, `0 1px`".to_string());
                }
                // Tailwind has a place for each shadow, and those that are not there are clear.
                if of == (0, 0) {
                    continue;
                }
                let at = |i: usize| lengths.get(i).copied().unwrap_or(0);
                out.push([p::SHADOW, i64::from(is_inset), at(0), at(1)]);
                out.push([p::SHADOW_BLUR, 0, at(2), at(3)]);
                out.push([p::SHADOW_COLOR, of.0, of.1, 0]);
            }
        }
        self.values.insert(p::SHADOW, out);
        Ok(())
    }

    fn fixed(&self, t: &[Token]) -> Value<i64> {
        let s = sum(t)?;
        if s == Sum::default() {
            return Ok(0);
        }
        match self.length(&s)? {
            [LENGTH, px, _] => Ok(px),
            _ => Err("only fixed lengths are supported here".to_string()),
        }
    }

    /// `linear-gradient(to right, red, blue 50%)`.
    fn gradient(&mut self, t: &[Token]) -> Value<()> {
        let [Token::Function(f), inside @ .., Token::Close(_)] = t else {
            return match t {
                [Token::Ident(w)] if w == "none" => {
                    self.values.remove(&p::GRADIENT);
                    Ok(())
                }
                _ => Err(format!("`{}` is not supported", text_of(t))),
            };
        };
        if f != "linear-gradient" {
            return Err(format!("`{}()` is not supported; there is `linear-gradient()`", f));
        }
        let mut parts = split(inside, ',');
        let mut angle = 180.0;
        let first = parts.first().cloned().unwrap_or_default();
        let way: Vec<Token> = first.iter().take_while(|t| !matches!(t, Token::Ident(w) if w == "in")).cloned().collect();
        let names: Vec<&str> = way.iter().filter_map(|t| if let Token::Ident(w) = t { Some(w.as_str()) } else { None }).collect();
        let is_way = matches!(first.first(), Some(Token::Ident(w)) if w == "to" || w == "in") || matches!(first.first(), Some(Token::Length(_, u)) if u == "deg" || u == "turn" || u == "rad");
        if is_way {
            parts.remove(0);
            match (names.as_slice(), first.first()) {
                (["to", rest @ ..], _) => {
                    let (x, y) = (rest.contains(&"right") as i32 - rest.contains(&"left") as i32, rest.contains(&"bottom") as i32 - rest.contains(&"top") as i32);
                    // Into a corner it depends on the size of the box: `std/ui/style.kr` knows 1,000 and more as that.
                    angle = match (x, y) {
                        (0, -1) => 0.0,
                        (1, 0) => 90.0,
                        (0, 1) => 180.0,
                        (-1, 0) => 270.0,
                        (1, -1) => 1045.0,
                        (1, 1) => 1135.0,
                        (-1, 1) => 1225.0,
                        (-1, -1) => 1315.0,
                        _ => return Err("this direction is not supported".to_string()),
                    };
                }
                (_, Some(Token::Length(n, u))) => angle = degrees(*n, u).unwrap_or(180.0),
                _ => {}
            }
        }
        let mut out = vec![[p::GRADIENT, 0, (angle * 64.0f64).round() as i64, 0]];
        for s in &parts {
            let w = words(s);
            let is_color = |t: &[Token]| !matches!(t, [Token::Percent(_) | Token::Length(..) | Token::Number(_)]);
            let Some(c) = w.iter().find(|t| is_color(t)) else { return Err("a hint between two colors is not supported".to_string()) };
            let (kind, c) = color(c)?;
            let places: Vec<&Vec<Token>> = w.iter().filter(|t| !is_color(t)).collect();
            if places.is_empty() {
                out.push([p::STOP, kind, c, -1]);
            }
            for place in places {
                let s = self.length(&sum(place)?)?;
                if s[0] != PART && s[1] != 0 {
                    return Err("colors of a gradient have their place in percent".to_string());
                }
                out.push([p::STOP, kind, c, s[2]]);
            }
        }
        self.values.insert(p::GRADIENT, out);
        Ok(())
    }

    fn set(&mut self, name: &str, t: &[Token]) -> Value<()> {
        let word = if let [Token::Ident(w)] = t { w.to_ascii_lowercase() } else { String::new() };
        let not = |what: &str| Err(format!("`{}` is not supported; there is {}", text_of(t), what));
        if name == "-webkit-line-clamp" && word == "unset" {
            self.number(p::CLAMP, 0);
            return Ok(());
        }
        if matches!(word.as_str(), "inherit" | "unset" | "revert" | "revert-layer" | "initial") {
            return Err(format!("`{}` is not supported", word));
        }
        const PADDING: [i64; 4] = [p::BEFORE, p::BEFORE + 1, p::AFTER, p::AFTER + 1];
        const MARGIN: [i64; 4] = [p::MARGIN_BEFORE, p::MARGIN_BEFORE + 1, p::MARGIN_AFTER, p::MARGIN_AFTER + 1];
        const INSET: [i64; 4] = [p::INSET_BEFORE, p::INSET_BEFORE + 1, p::INSET_AFTER, p::INSET_AFTER + 1];
        const BORDER: [i64; 4] = [p::BORDER_BEFORE, p::BORDER_BEFORE + 1, p::BORDER_AFTER, p::BORDER_AFTER + 1];
        const COLORS: [i64; 4] = [p::BORDER_COLOR, p::BORDER_COLOR + 1, p::BORDER_COLOR + 2, p::BORDER_COLOR + 3];
        // The name without its side, and which sides those are.
        let (base, sides) = side_of(name);
        let four = match base.as_str() {
            "padding" => Some((PADDING, Self::set_size as fn(&mut Self, i64, &[Token]) -> Value<()>)),
            "margin" => Some((MARGIN, Self::set_size as _)),
            "inset" => Some((INSET, Self::set_size as _)),
            "border-width" => Some((BORDER, Self::set_border_width as _)),
            "border-color" => Some((COLORS, Self::set_color as _)),
            "border-style" => Some(([p::NO_BORDER, p::NO_BORDER + 1, p::NO_BORDER + 2, p::NO_BORDER + 3], Self::set_line as _)),
            _ => None,
        };
        if let Some((ids, set)) = four {
            return match sides.as_slice() {
                [] => self.sides(ids, t, set),
                [one] => set(self, ids[*one], t),
                [a, b] => self.both([ids[*a], ids[*b]], t, set),
                _ => Ok(()),
            };
        }
        if base == "border" {
            let which: Vec<usize> = if sides.is_empty() { vec![0, 1, 2, 3] } else { sides };
            for w in words(t) {
                for side in &which {
                    match w.as_slice() {
                        [Token::Ident(s)] if s == "solid" || s == "none" => self.set_line(p::NO_BORDER + *side as i64, &w)?,
                        [Token::Number(_) | Token::Length(..)] => self.set_border_width(BORDER[*side], &w)?,
                        [Token::Function(f), ..] if f == "calc" => self.set_border_width(BORDER[*side], &w)?,
                        _ => self.set_color(COLORS[*side], &w)?,
                    }
                }
            }
            return Ok(());
        }
        match name {
            "display" => {
                let (gone, flow) = match word.as_str() {
                    "none" => (1, None),
                    // Whether it is a row is up to the element, or to `flex-direction`.
                    "flex" => (0, Some(0)),
                    "grid" => (0, Some(2)),
                    // The second goes with `line-clamp`.
                    "block" | "flow-root" | "-webkit-box" => (0, Some(1)),
                    _ => return not("`flex`, `grid`, `block` and `none`"),
                };
                self.number(p::GONE, gone);
                if let Some(f) = flow {
                    self.number(p::DISPLAY, f);
                }
            }
            "flex-direction" => {
                let way = match word.as_str() {
                    "row" => 0,
                    "column" => 1,
                    _ => return not("`row` and `column`"),
                };
                self.number(p::WAY, way);
            }
            "flex-wrap" => self.number(p::WRAPS, match word.as_str() { "wrap" => 1, "nowrap" => 0, _ => return not("`wrap` and `nowrap`") }),
            "flex-flow" => {
                for w in words(t) {
                    let is_way = matches!(w.as_slice(), [Token::Ident(n)] if n == "row" || n == "column");
                    self.set(if is_way { "flex-direction" } else { "flex-wrap" }, &w)?;
                }
            }
            "flex-grow" => self.number(p::GROW, thousandths(t)?),
            "flex-shrink" => self.number(p::SHRINK, thousandths(t)?),
            "flex-basis" => self.set_size(p::BASIS, t)?,
            "flex" => {
                let w = words(t);
                let (mut grow, mut shrink, mut basis) = (1000, 1000, [PART, 0, 0]);
                match word.as_str() {
                    "none" => (grow, shrink, basis) = (0, 0, [AUTO, 0, 0]),
                    "auto" => basis = [AUTO, 0, 0],
                    _ => {
                        let mut numbers = 0;
                        for v in &w {
                            let n = sum(v).ok().filter(|s| s.is_number() && !matches!(v.as_slice(), [Token::Percent(_) | Token::Length(..)]));
                            match (n, numbers) {
                                (Some(n), 0) => grow = (n.number * 1000.0).round() as i64,
                                (Some(n), 1) => shrink = (n.number * 1000.0).round() as i64,
                                _ => {
                                    basis = self.size(v)?;
                                    if matches!(v.as_slice(), [Token::Percent(_)]) {
                                        basis[0] = PART;
                                    }
                                }
                            }
                            numbers += 1;
                        }
                    }
                }
                self.number(p::GROW, grow);
                self.number(p::SHRINK, shrink);
                self.put(p::BASIS, basis[0], basis[1], basis[2]);
            }
            "order" => self.number(p::ORDER, sum(t)?.number as i64),
            "width" | "inline-size" => self.set_size(p::SIZE, t)?,
            "height" | "block-size" => self.set_size(p::SIZE + 1, t)?,
            "min-width" | "min-inline-size" => self.set_size(p::LEAST, t)?,
            "min-height" | "min-block-size" => self.set_size(p::LEAST + 1, t)?,
            "max-width" | "max-inline-size" => self.set_size(p::MOST, t)?,
            "max-height" | "max-block-size" => self.set_size(p::MOST + 1, t)?,
            "aspect-ratio" => {
                if word == "auto" {
                    self.put(p::RATIO, 0, 0, 0);
                } else {
                    let v: Vec<f64> = split(t, '/').iter().map(|x| sum(x).map(|s| s.number)).collect::<Value<_>>()?;
                    let (a, b) = (v[0], v.get(1).copied().unwrap_or(1.0));
                    if a <= 0.0 || b <= 0.0 {
                        return Err("both parts have to be more than 0".to_string());
                    }
                    let scale = if a.fract() == 0.0 && b.fract() == 0.0 { 1.0 } else { 1000.0 };
                    self.put(p::RATIO, 0, (a * scale).round() as i64, (b * scale).round() as i64);
                }
            }
            "gap" | "grid-gap" => {
                let v = words(t);
                let row = v.first().ok_or("it has no value")?.clone();
                let column = v.get(1).cloned().unwrap_or_else(|| row.clone());
                self.set_gap(p::GAP, &column)?;
                self.set_gap(p::GAP + 1, &row)?;
            }
            "column-gap" => self.set_gap(p::GAP, t)?,
            "row-gap" => self.set_gap(p::GAP + 1, t)?,
            "align-items" => self.set_way(p::ALIGN_ITEMS, t)?,
            "align-self" => self.set_way(p::ALIGN_SELF, t)?,
            "align-content" => self.set_way(p::ALIGN_CONTENT, t)?,
            "justify-content" => self.set_way(p::JUSTIFY_CONTENT, t)?,
            "justify-items" => self.set_way(p::JUSTIFY_ITEMS, t)?,
            "justify-self" => self.set_way(p::JUSTIFY_SELF, t)?,
            "place-items" => self.both([p::ALIGN_ITEMS, p::JUSTIFY_ITEMS], t, Self::set_way)?,
            "place-self" => self.both([p::ALIGN_SELF, p::JUSTIFY_SELF], t, Self::set_way)?,
            "place-content" => self.both([p::ALIGN_CONTENT, p::JUSTIFY_CONTENT], t, Self::set_way)?,
            "grid-template-columns" => self.tracks(p::COLUMNS, t)?,
            "grid-template-rows" => self.tracks(p::ROWS, t)?,
            "grid-auto-columns" => self.tracks(p::MORE_COLUMNS, t)?,
            "grid-auto-rows" => self.tracks(p::MORE_ROWS, t)?,
            "grid-auto-flow" => if word != "row" { return not("`row`") },
            "grid-column" => self.cell(0, t, None)?,
            "grid-row" => self.cell(1, t, None)?,
            "grid-column-start" => self.cell(0, t, Some(true))?,
            "grid-column-end" => self.cell(0, t, Some(false))?,
            "grid-row-start" => self.cell(1, t, Some(true))?,
            "grid-row-end" => self.cell(1, t, Some(false))?,
            "position" => self.number(p::ABSOLUTE, match word.as_str() { "absolute" => 1, "relative" => 2, "static" => 0, _ => return not("`relative` and `absolute`") }),
            "overflow" => self.both([p::CLIPS, p::CLIPS_BELOW], t, Self::set_overflow)?,
            "overflow-x" => self.set_overflow(p::CLIPS, t)?,
            "overflow-y" => self.set_overflow(p::CLIPS_BELOW, t)?,
            "box-sizing" => if word != "border-box" { return not("`border-box`") },
            "visibility" => self.number(p::INVISIBLE, match word.as_str() { "visible" => 0, "hidden" => 1, _ => return not("`visible` and `hidden`") }),
            "color" => self.set_color(p::COLOR, t)?,
            "font-size" => {
                let s = self.size(t)?;
                if s[0] != LENGTH {
                    return Err("it has to be a fixed length".to_string());
                }
                self.font = Some(s[1] as f64 / 64.0);
                self.number(p::FONT_SIZE, s[1]);
            }
            "line-height" => {
                if word == "normal" {
                    self.put(p::LINE_HEIGHT, TIMES, 1200000, 0);
                } else {
                    let s = sum(t)?;
                    let times = s.number + s.em + s.percent / 100.0;
                    if s.px != 0.0 || s == Sum::default() && matches!(t, [Token::Length(..)]) {
                        self.put(p::LINE_HEIGHT, LENGTH, self.fixed(t)?, 0);
                    } else {
                        self.put(p::LINE_HEIGHT, if s.is_number() { TIMES } else { TIMES_HERE }, (times * 1e6).round() as i64, 0);
                    }
                }
            }
            "letter-spacing" => {
                let s = if word == "normal" { Sum::default() } else { sum(t)? };
                if s.em != 0.0 && s.px == 0.0 {
                    self.put(p::SPACING, TIMES, (s.em * 1e6).round() as i64, 0);
                } else {
                    let px = self.length(&s)?;
                    self.put(p::SPACING, LENGTH, px[1], 0);
                }
            }
            "white-space" => self.number(p::WHITE_SPACE, match word.as_str() { "normal" => 0, "nowrap" => 1, "pre-wrap" => 2, _ => return not("`normal`, `nowrap` and `pre-wrap`") }),
            "font-weight" => self.number(p::WEIGHT, match word.as_str() { "normal" => 400, "bold" => 700, "" => sum(t)?.number as i64, _ => return not("a number, `normal` and `bold`") }),
            "font-style" => self.number(p::ITALIC, match word.as_str() { "normal" => 0, "italic" => 1, _ => return not("`normal` and `italic`") }),
            "text-align" => self.number(p::TEXT_ALIGN, match word.as_str() { "left" | "start" => 1, "center" => 2, "right" | "end" => 3, _ => return not("`left`, `center` and `right`") }),
            "text-decoration-line" | "text-decoration" => {
                let mut lines = 0;
                for w in t.iter().filter(|t| **t != Token::Space) {
                    lines |= match w {
                        Token::Ident(w) if w == "underline" => 1,
                        Token::Ident(w) if w == "line-through" => 2,
                        Token::Ident(w) if w == "overline" => 4,
                        Token::Ident(w) if w == "none" => 0,
                        _ => return not("`underline`, `overline`, `line-through` and `none`"),
                    };
                }
                self.number(p::LINES, lines);
            }
            "text-overflow" => self.number(p::ELLIPSIS, match word.as_str() { "ellipsis" => 1, "clip" => 0, _ => return not("`ellipsis` and `clip`") }),
            "-webkit-line-clamp" | "line-clamp" => self.number(p::CLAMP, if word == "none" { 0 } else { sum(t)?.number as i64 }),
            "font-family" => {
                // The first that says what kind it is: the system has a font for each.
                let names = t.iter().filter_map(|t| match t { Token::Ident(n) | Token::Text(n) => Some(n.to_ascii_lowercase()), _ => None });
                let kind = names.filter_map(|n| match n.as_str() {
                    "sans-serif" | "system-ui" | "ui-sans-serif" | "-apple-system" => Some(0),
                    "serif" | "ui-serif" => Some(1),
                    "monospace" | "ui-monospace" => Some(2),
                    _ => None,
                }).next();
                self.number(p::FAMILY, kind.ok_or("it needs `sans-serif`, `serif` or `monospace` in it; other fonts are not supported yet")?);
            }
            "background-color" => self.set_color(p::BACKGROUND, t)?,
            "background-image" => self.gradient(t)?,
            "background" => {
                if matches!(t.first(), Some(Token::Function(f)) if f.ends_with("gradient")) { self.gradient(t)? } else { self.set_color(p::BACKGROUND, t)? }
            }
            "border-radius" => {
                if t.contains(&Token::Delim('/')) {
                    return Err("corners are round, not oval; there can be no `/`".to_string());
                }
                // Clockwise from the upper left.
                self.sides([p::RADIUS + 3, p::RADIUS, p::RADIUS + 1, p::RADIUS + 2], t, Self::set_radius)?;
            }
            "border-top-left-radius" | "border-start-start-radius" => self.set_radius(p::RADIUS, t)?,
            "border-top-right-radius" | "border-start-end-radius" => self.set_radius(p::RADIUS + 1, t)?,
            "border-bottom-right-radius" | "border-end-end-radius" => self.set_radius(p::RADIUS + 2, t)?,
            "border-bottom-left-radius" | "border-end-start-radius" => self.set_radius(p::RADIUS + 3, t)?,
            "box-shadow" => self.shadows(t)?,
            "opacity" => {
                let s = sum(t)?;
                self.number(p::OPACITY, ((s.number + s.percent / 100.0).clamp(0.0, 1.0) * 1000.0).round() as i64);
            }
            "cursor" => self.number(p::CURSOR, match word.as_str() {
                "auto" | "default" => 0, "pointer" => 1, "text" => 2, "not-allowed" => 3, "grab" => 4, "grabbing" => 5, "move" => 6, "wait" => 7,
                "ew-resize" | "col-resize" => 8, "ns-resize" | "row-resize" => 9, "crosshair" => 10, "help" => 11, "none" => 12,
                _ => return not("`pointer`, `text` and other common ones"),
            }),
            "outline-width" => self.set_border_width(p::OUTLINE, t)?,
            "outline-color" => self.set_color(p::OUTLINE_COLOR, t)?,
            "outline-offset" => {
                let x = self.fixed(t)?;
                self.number(p::OUTLINE_OFFSET, x);
            }
            "outline-style" => self.set_line(p::NO_OUTLINE, t)?,
            "outline" => {
                for w in words(t) {
                    match w.as_slice() {
                        [Token::Ident(s)] if s == "solid" || s == "none" => self.set_line(p::NO_OUTLINE, &w)?,
                        [Token::Number(_) | Token::Length(..)] => self.set_border_width(p::OUTLINE, &w)?,
                        _ => self.set_color(p::OUTLINE_COLOR, &w)?,
                    }
                }
            }
            // Tailwind writes these next to others. They change nothing here.
            "-webkit-box-orient" | "-webkit-font-smoothing" | "-moz-osx-font-smoothing" | "--tw" | "user-select" | "-webkit-user-select" => {}
            _ => return Err("this property is not supported".to_string()),
        }
        Ok(())
    }

    fn set_overflow(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let how = match t {
            [Token::Ident(w)] => match w.as_str() { "visible" => 0, "hidden" | "clip" => 1, "auto" | "scroll" => 2, _ => 3 },
            _ => 3,
        };
        if how == 3 {
            return Err(format!("`{}` is not supported; there is `visible`, `hidden`, `auto` and `scroll`", text_of(t)));
        }
        self.number(id, how);
        Ok(())
    }

    fn set_gap(&mut self, id: i64, t: &[Token]) -> Value<()> {
        if matches!(t, [Token::Ident(w)] if w == "normal") {
            self.put(id, LENGTH, 0, 0);
            return Ok(());
        }
        self.set_size(id, t)
    }
}

/// `padding-inline-start` is `padding`, and the side 0 of left, top, right and bottom. Text goes
/// from left to right.
fn side_of(name: &str) -> (String, Vec<usize>) {
    if matches!(name, "left" | "top" | "right" | "bottom") {
        return ("inset".to_string(), side_of(&format!("inset-{}", name)).1);
    }
    const SIDES: [(&str, &[usize]); 10] = [("-inline-start", &[0]), ("-inline-end", &[2]), ("-block-start", &[1]), ("-block-end", &[3]), ("-inline", &[0, 2]), ("-block", &[1, 3]), ("-left", &[0]), ("-top", &[1]), ("-right", &[2]), ("-bottom", &[3])];
    for (part, sides) in SIDES {
        if let Some(i) = name.find(part) {
            let rest = &name[i + part.len()..];
            if rest.is_empty() || matches!(rest, "-width" | "-color" | "-style") {
                return (format!("{}{}", &name[..i], rest), sides.to_vec());
            }
        }
    }
    (name.to_string(), Vec::new())
}

/// The values that spaces divide.
fn words(t: &[Token]) -> Vec<Vec<Token>> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < t.len() {
        if t[i] == Token::Space {
            i += 1;
        } else if matches!(t[i], Token::Function(_) | Token::Open(_)) {
            let end = closing(t, i).min(t.len() - 1);
            out.push(t[i..=end].to_vec());
            i = end + 1;
        } else {
            out.push(vec![t[i].clone()]);
            i += 1;
        }
    }
    out
}

fn text_of(t: &[Token]) -> String {
    t.iter().map(|t| match t {
        Token::Ident(n) => n.clone(),
        Token::Function(n) => format!("{}(", n),
        Token::At(n) => format!("@{}", n),
        Token::Hash(n) => format!("#{}", n),
        Token::Text(n) => format!("\"{}\"", n),
        Token::Number(n) => n.to_string(),
        Token::Percent(n) => format!("{}%", n),
        Token::Length(n, u) => format!("{}{}", n, u),
        Token::Open(c) | Token::Close(c) | Token::Delim(c) => c.to_string(),
        Token::Space => " ".to_string(),
    }).collect()
}

fn thousandths(t: &[Token]) -> Value<i64> {
    let s = sum(t)?;
    if !s.is_number() || s.number < 0.0 {
        return Err("it has to be a number".to_string());
    }
    Ok((s.number * 1000.0).round() as i64)
}

/// The value of a number, a length, or a `calc()`.
fn sum(t: &[Token]) -> Value<Sum> {
    let t: Vec<&Token> = t.iter().filter(|t| **t != Token::Space).collect();
    let mut at = 0;
    let out = add(&t, &mut at)?;
    if at < t.len() {
        return Err(format!("`{}` is no length or number", text_of(&t.into_iter().cloned().collect::<Vec<_>>())));
    }
    Ok(out)
}

fn add(t: &[&Token], at: &mut usize) -> Value<Sum> {
    let mut out = multiply(t, at)?;
    while let Some(Token::Delim(c @ ('+' | '-'))) = t.get(*at) {
        *at += 1;
        let next = multiply(t, at)?;
        out = out.map2(&next, |a, b| if *c == '+' { a + b } else { a - b });
    }
    Ok(out)
}

fn multiply(t: &[&Token], at: &mut usize) -> Value<Sum> {
    let mut out = single(t, at)?;
    while let Some(Token::Delim(c @ ('*' | '/'))) = t.get(*at) {
        *at += 1;
        let next = single(t, at)?;
        out = match (c, out.is_number(), next.is_number()) {
            ('*', _, true) => out.times(next.number),
            ('*', true, _) => next.times(out.number),
            ('/', _, true) if next.number != 0.0 => out.times(1.0 / next.number),
            ('/', _, true) => return Err("it divides by 0".to_string()),
            _ => return Err("two lengths cannot be multiplied or divided".to_string()),
        };
    }
    Ok(out)
}

fn single(t: &[&Token], at: &mut usize) -> Value<Sum> {
    let zero = Sum::default();
    let Some(token) = t.get(*at) else { return Err("a number is missing".to_string()) };
    *at += 1;
    Ok(match token {
        Token::Number(n) => Sum { number: *n, ..zero },
        Token::Percent(n) => Sum { percent: *n, ..zero },
        Token::Length(n, u) => match u.as_str() {
            "px" => Sum { px: *n, ..zero },
            "rem" => Sum { px: n * 16.0, ..zero },
            "pt" => Sum { px: n * 4.0 / 3.0, ..zero },
            "in" => Sum { px: n * 96.0, ..zero },
            "cm" => Sum { px: n * 96.0 / 2.54, ..zero },
            "mm" => Sum { px: n * 9.6 / 2.54, ..zero },
            "em" => Sum { em: *n, ..zero },
            "vw" | "dvw" | "svw" | "lvw" => Sum { of_width: *n, ..zero },
            "vh" | "dvh" | "svh" | "lvh" => Sum { of_height: *n, ..zero },
            _ => return Err(format!("the unit `{}` is not supported", u)),
        },
        Token::Ident(n) if n == "infinity" => Sum { number: 1e7, ..zero },
        Token::Ident(n) if n == "pi" => Sum { number: std::f64::consts::PI, ..zero },
        Token::Delim('-') => single(t, at)?.times(-1.0),
        Token::Delim('+') => single(t, at)?,
        Token::Open('(') => {
            let out = add(t, at)?;
            close(t, at)?;
            out
        }
        Token::Function(f) => {
            let mut args = vec![add(t, at)?];
            while t.get(*at) == Some(&&Token::Delim(',')) {
                *at += 1;
                args.push(add(t, at)?);
            }
            close(t, at)?;
            let pick = |a: &Sum, b: &Sum, least: bool| -> Value<Sum> {
                let (x, y) = (a.only(), b.only());
                let part = match (x, y) {
                    (Some(x), Some(y)) if x == y || y == 6 => x,
                    (Some(6), Some(y)) => y,
                    _ => return Err(format!("`{}()` of different units is not supported", f)),
                };
                let of = |s: &Sum| if part == 6 { 0.0 } else { s.parts()[part] };
                Ok(if (of(a) <= of(b)) == least { *a } else { *b })
            };
            match (f.as_str(), args.as_slice()) {
                ("calc" | "", [one]) => *one,
                ("min" | "max", [first, rest @ ..]) => rest.iter().try_fold(*first, |a, b| pick(&a, b, f == "min"))?,
                ("clamp", [least, x, most]) => pick(least, &pick(x, most, true)?, false)?,
                _ => return Err(format!("`{}()` is not supported here", f)),
            }
        }
        t => return Err(format!("`{}` is no length or number", text_of(&[(*t).clone()]))),
    })
}

fn close(t: &[&Token], at: &mut usize) -> Value<()> {
    if t.get(*at) != Some(&&Token::Close(')')) {
        return Err("a `)` is missing".to_string());
    }
    *at += 1;
    Ok(())
}

fn degrees(n: f64, unit: &str) -> Option<f64> {
    Some(match unit {
        "deg" | "" => n,
        "turn" => n * 360.0,
        "rad" => n.to_degrees(),
        "grad" => n * 0.9,
        _ => return None,
    })
}

/// A color as light, not yet as numbers of a screen: OKLab, and how much covers what is below.
#[derive(Clone, Copy)]
struct Color {
    l: f64,
    a: f64,
    b: f64,
    alpha: f64,
}

/// A color: its kind, and `0xRRGGBBAA`.
fn color(t: &[Token]) -> Value<(i64, i64)> {
    if matches!(trim(t), [Token::Ident(w)] if w.eq_ignore_ascii_case("currentcolor")) {
        return Ok((CURRENT, 0xff));
    }
    // `color-mix(in oklab, currentcolor 50%, transparent)`: the color of the text, with this alpha.
    if let [Token::Function(f), inside @ .., Token::Close(_)] = trim(t) {
        if f == "color-mix" {
            let parts = split(inside, ',');
            if let [_, first, second] = parts.as_slice() {
                let is_clear = matches!(second.as_slice(), [Token::Ident(w)] if w == "transparent");
                if let (true, [Token::Ident(w), Token::Space, Token::Percent(n)]) = (is_clear, first.as_slice()) {
                    if w.eq_ignore_ascii_case("currentcolor") {
                        return Ok((CURRENT, (n * 2.55).round() as i64));
                    }
                }
            }
        }
    }
    let direct = plain_color(t)?;
    Ok((0, match direct {
        Ok(c) => c,
        Err(c) => to_screen(c),
    }))
}

/// Colors that are numbers of a screen stay exactly those; others are in OKLab.
fn plain_color(t: &[Token]) -> Value<Result<i64, Color>> {
    let bad = || format!("`{}` is no color that is supported", text_of(t));
    match trim(t) {
        [Token::Hash(h)] => {
            let digits: Vec<i64> = h.chars().map(|c| c.to_digit(16).map(i64::from)).collect::<Option<_>>().ok_or_else(bad)?;
            let two = |i: usize| digits[i] * 16 + digits[i + 1];
            let one = |i: usize| digits[i] * 17;
            let (r, g, b, a) = match digits.len() {
                3 => (one(0), one(1), one(2), 255),
                4 => (one(0), one(1), one(2), one(3)),
                6 => (two(0), two(2), two(4), 255),
                8 => (two(0), two(2), two(4), two(6)),
                _ => return Err(bad()),
            };
            Ok(Ok(r << 24 | g << 16 | b << 8 | a))
        }
        [Token::Ident(n)] => named(&n.to_ascii_lowercase()).map(Ok).ok_or_else(bad),
        [Token::Function(f), inside @ .., Token::Close(_)] => {
            if f == "color-mix" {
                return mix(inside).map(Err);
            }
            let slash = inside.iter().position(|t| *t == Token::Delim('/'));
            let mut v: Vec<Vec<Token>> = words(&inside[..slash.unwrap_or(inside.len())]).into_iter().filter(|w| w.as_slice() != [Token::Delim(',')]).collect();
            if let Some(i) = slash {
                v.push(trim(&inside[i + 1..]).to_vec());
            }
            // A number, or a percentage of `whole`.
            let at = |i: usize, whole: f64| -> Value<f64> {
                match v.get(i).map(|x| x.as_slice()) {
                    None => Ok(whole),
                    Some([Token::Ident(w)]) if w == "none" => Ok(0.0),
                    Some([Token::Length(n, u)]) => degrees(*n, u).ok_or_else(bad),
                    Some(x) => {
                        let s = sum(x)?;
                        Ok(s.number + s.percent / 100.0 * whole)
                    }
                }
            };
            let alpha = at(3, 1.0)?.clamp(0.0, 1.0);
            let byte = |x: f64| x.clamp(0.0, 255.0).round() as i64;
            match f.as_str() {
                "rgb" | "rgba" => Ok(Ok(byte(at(0, 255.0)?) << 24 | byte(at(1, 255.0)?) << 16 | byte(at(2, 255.0)?) << 8 | byte(alpha * 255.0))),
                "hsl" | "hsla" => {
                    let number = |i: usize| -> Value<f64> { at(i, 100.0).map(|x| x.clamp(0.0, 100.0) / 100.0) };
                    let (h, s, l) = (at(0, 360.0)?.rem_euclid(360.0), number(1)?, number(2)?);
                    let part = |n: f64| {
                        let k = (n + h / 30.0) % 12.0;
                        byte(255.0 * (l - s * l.min(1.0 - l) * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0)))
                    };
                    Ok(Ok(part(0.0) << 24 | part(8.0) << 16 | part(4.0) << 8 | byte(alpha * 255.0)))
                }
                "oklch" => {
                    let (l, c, h) = (at(0, 1.0)?, at(1, 0.4)?, at(2, 360.0)?.to_radians());
                    Ok(Err(Color { l: l.clamp(0.0, 1.0), a: c * h.cos(), b: c * h.sin(), alpha }))
                }
                "oklab" => Ok(Err(Color { l: at(0, 1.0)?.clamp(0.0, 1.0), a: at(1, 0.4)?, b: at(2, 0.4)?, alpha })),
                _ => Err(bad()),
            }
        }
        _ => Err(bad()),
    }
}

/// `in oklab, red 50%, transparent`
fn mix(inside: &[Token]) -> Value<Color> {
    let parts = split(inside, ',');
    let [space, first, second] = parts.as_slice() else { return Err("`color-mix()` takes two colors".to_string()) };
    let is_known = matches!(space.as_slice(), [Token::Ident(i), Token::Space, Token::Ident(s)] if i == "in" && matches!(s.as_str(), "oklab" | "srgb" | "lab"));
    if !is_known {
        return Err(format!("`color-mix({}, ...)` is not supported; there is `in oklab`", text_of(space)));
    }
    let is_screen = matches!(space.last(), Some(Token::Ident(s)) if s == "srgb");
    let one = |t: &[Token]| -> Value<(Color, Option<f64>)> {
        let share = words(t).iter().find_map(|w| if let [Token::Percent(n)] = w.as_slice() { Some(n / 100.0) } else { None });
        let rest: Vec<Token> = words(t).into_iter().filter(|w| !matches!(w.as_slice(), [Token::Percent(_)])).flatten().collect();
        let c = match plain_color(&rest)? {
            Ok(c) => from_screen(c),
            Err(c) => c,
        };
        Ok((c, share))
    };
    let ((x, p), (y, q)) = (one(first)?, one(second)?);
    let (p, q) = match (p, q) {
        (None, None) => (0.5, 0.5),
        (Some(p), None) => (p, 1.0 - p),
        (None, Some(q)) => (1.0 - q, q),
        (Some(p), Some(q)) => (p, q),
    };
    let all = p + q;
    if all <= 0.0 {
        return Err("both parts of `color-mix()` are 0".to_string());
    }
    let (p, q) = (p / all, q / all);
    let alpha = x.alpha * p + y.alpha * q;
    if is_screen {
        let (x, y) = (screen_parts(x), screen_parts(y));
        let part = |i: usize| if alpha == 0.0 { 0.0 } else { (x[i] * x[3] * p + y[i] * y[3] * q) / alpha };
        let mut c = from_parts([part(0), part(1), part(2)]);
        c.alpha = alpha * all.min(1.0);
        return Ok(c);
    }
    let part = |f: fn(&Color) -> f64| if alpha == 0.0 { 0.0 } else { (f(&x) * x.alpha * p + f(&y) * y.alpha * q) / alpha };
    Ok(Color { l: part(|c| c.l), a: part(|c| c.a), b: part(|c| c.b), alpha: alpha * all.min(1.0) })
}

/// Red, green and blue as light, from 0 to 1 where a screen has them.
fn light(c: Color) -> [f64; 3] {
    let l = (c.l + 0.3963377774 * c.a + 0.2158037573 * c.b).powi(3);
    let m = (c.l - 0.1055613458 * c.a - 0.0638541728 * c.b).powi(3);
    let s = (c.l - 0.0894841775 * c.a - 1.2914855480 * c.b).powi(3);
    [
        4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l - 0.7034186147 * m + 1.7076147010 * s,
    ]
}

fn curve(x: f64) -> f64 {
    if x <= 0.0031308 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }
}

/// The parts of a color as a screen has them. One that no screen has gets less colorful until
/// one has it, as CSS Color 4 says.
fn screen_parts(c: Color) -> [f64; 4] {
    let fits = |c: Color| light(c).iter().all(|x| (-0.0001..=1.0001).contains(x));
    let clipped = |c: Color| light(c).map(|x| x.clamp(0.0, 1.0));
    let mut out = clipped(c);
    if !fits(c) {
        if c.l >= 1.0 || c.l <= 0.0 {
            out = [c.l.clamp(0.0, 1.0).round(); 3];
        } else {
            // Until cutting off is no visible difference.
            let (mut low, mut high) = (0.0, 1.0);
            let mut best = clipped(Color { a: 0.0, b: 0.0, ..c });
            while high - low > 0.0001 {
                let k = (low + high) / 2.0;
                let tried = Color { a: c.a * k, b: c.b * k, ..c };
                let cut = clipped(tried);
                let back = from_light(cut);
                let far = ((back.l - tried.l).powi(2) + (back.a - tried.a).powi(2) + (back.b - tried.b).powi(2)).sqrt();
                if fits(tried) || far < 0.02 {
                    low = k;
                    best = cut;
                } else {
                    high = k;
                }
            }
            out = best;
        }
    }
    let [r, g, b] = out.map(curve);
    [r, g, b, c.alpha]
}

fn to_screen(c: Color) -> i64 {
    screen_parts(c).iter().fold(0, |n, x| n << 8 | (x.clamp(0.0, 1.0) * 255.0).round() as i64)
}

fn from_light([r, g, b]: [f64; 3]) -> Color {
    let l = (0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b).cbrt();
    let m = (0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b).cbrt();
    let s = (0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b).cbrt();
    Color {
        l: 0.2104542553 * l + 0.7936177850 * m - 0.0040720468 * s,
        a: 1.9779984951 * l - 2.4285922050 * m + 0.4505937099 * s,
        b: 0.0259040371 * l + 0.7827717662 * m - 0.8086757660 * s,
        alpha: 1.0,
    }
}

fn from_parts(parts: [f64; 3]) -> Color {
    from_light(parts.map(|x| if x <= 0.04045 { x / 12.92 } else { ((x + 0.055) / 1.055).powf(2.4) }))
}

fn from_screen(c: i64) -> Color {
    let part = |shift: i64| (c >> shift & 255) as f64 / 255.0;
    Color { alpha: part(0), ..from_parts([part(24), part(16), part(8)]) }
}

/// Names of colors. The others of CSS are hardly used, and the error names what to write.
fn named(name: &str) -> Option<i64> {
    let rgb = match name {
        "transparent" => return Some(0),
        "black" => 0x000000,
        "white" => 0xffffff,
        "red" => 0xff0000,
        "green" => 0x008000,
        "lime" => 0x00ff00,
        "blue" => 0x0000ff,
        "yellow" => 0xffff00,
        "cyan" | "aqua" => 0x00ffff,
        "magenta" | "fuchsia" => 0xff00ff,
        "gray" | "grey" => 0x808080,
        "silver" => 0xc0c0c0,
        "maroon" => 0x800000,
        "olive" => 0x808000,
        "navy" => 0x000080,
        "purple" => 0x800080,
        "teal" => 0x008080,
        "orange" => 0xffa500,
        "pink" => 0xffc0cb,
        "brown" => 0xa52a2a,
        "gold" => 0xffd700,
        "indigo" => 0x4b0082,
        "violet" => 0xee82ee,
        "tomato" => 0xff6347,
        "crimson" => 0xdc143c,
        "salmon" => 0xfa8072,
        "coral" => 0xff7f50,
        "rebeccapurple" => 0x663399,
        "whitesmoke" => 0xf5f5f5,
        "lightgray" | "lightgrey" => 0xd3d3d3,
        "darkgray" | "darkgrey" => 0xa9a9a9,
        "dimgray" | "dimgrey" => 0x696969,
        "lightblue" => 0xadd8e6,
        "skyblue" => 0x87ceeb,
        "steelblue" => 0x4682b4,
        "royalblue" => 0x4169e1,
        "dodgerblue" => 0x1e90ff,
        "slategray" | "slategrey" => 0x708090,
        _ => return None,
    };
    Some(rgb << 8 | 0xff)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sheet(text: &str) -> Sheet {
        let mut s = Sheet::default();
        s.read(text, 0).unwrap();
        s
    }

    fn first(css: &str, class: &str) -> Vec<Entry> {
        look(&sheet(css), class).map_err(|e| e.message).unwrap().rows.swap_remove(0)
    }

    #[test]
    fn values_of_variables_and_sums() {
        let css = "@layer theme { :root { --spacing: 0.25rem } } .p { padding: calc(var(--spacing) * 4) } .w { width: calc(100% - 2px) } .m { margin-top: var(--no, 3px) }";
        assert_eq!(first(css, "p"), [[17, 1, 1024, 0], [18, 1, 1024, 0], [19, 1, 1024, 0], [20, 1, 1024, 0]]);
        assert_eq!(first(css, "w m"), [[10, 5, -128, 100000000], [22, 1, 192, 0]]);
    }

    #[test]
    fn who_wins() {
        // Layers, then `!important`, then the order in the file. That of the classes means nothing.
        let css = "@layer a, b; @layer b { .x { order: 1 } } @layer a { .x { order: 2 } .y { order: 3 !important } } .z { order: 4 } .w { order: 5 }";
        assert_eq!(first(css, "x"), [[9, 0, 1, 0]]);
        assert_eq!(first(css, "x y z"), [[9, 0, 3, 0]]);
        assert_eq!(first(css, "w z"), [[9, 0, 5, 0]]);
    }

    #[test]
    fn a_line_that_is_none_has_no_width() {
        let css = ".a { border-width: 2px } .b { border-style: none } .c { border-top: 1px solid red } .d { outline: none; outline-width: 3px } .e { border: 1px solid red; border-left: none }";
        assert_eq!(first(css, "a b"), [[25, 0, 0, 0], [26, 0, 0, 0], [27, 0, 0, 0], [28, 0, 0, 0]]);
        assert_eq!(first(css, "b c")[0], [26, 0, 64, 0]);
        assert_eq!(first(css, "d"), [[93, 0, 0, 0]]);
        assert_eq!(first(css, "e")[..2], [[25, 0, 0, 0], [26, 0, 64, 0]]);
    }

    #[test]
    fn a_row_for_each_combination() {
        let css = ".a { order: 1; &:hover { order: 2 } } @media (width >= 40rem) { .a { order: 3 } } @media (prefers-color-scheme: dark) { .a:not(:disabled) { order: 4 } }";
        let l = look(&sheet(css), "a").unwrap();
        assert_eq!((l.states, l.widths.clone(), l.rows.len()), (css::HOVER | css::DISABLED | css::DARK, vec![640 * 64], 16));
        let order = |row: usize| l.rows[row][0][2];
        assert_eq!([order(0), order(1), order(4), order(6)], [1, 2, 4, 1]);
        // In a wide window `:hover` still wins: it says more.
        assert_eq!([order(8), order(9)], [3, 2]);
    }

    #[test]
    fn colors() {
        let of = |t: &str| {
            let css = format!(".a {{ color: {} }}", t);
            first(&css, "a")[0][2]
        };
        assert_eq!(of("#1da1f2"), 0x1da1f2ff);
        assert_eq!(of("rgb(29 161 242 / 50%)"), 0x1da1f280);
        assert_eq!(of("hsl(120 100% 25%)"), 0x008000ff);
        // What browsers show for these.
        assert_eq!(of("oklch(62.3% 0.214 259.815)"), 0x2b7fffff);
        assert_eq!(of("oklch(70.4% 0.04 256.788)"), 0x90a1b9ff);
        assert_eq!(of("color-mix(in oklab, #fff 50%, transparent)"), 0xffffff80);
        assert_eq!(of("color-mix(in oklab, oklch(62.3% 0.214 259.815) 25%, transparent)"), 0x2b7fff40);
    }

    #[test]
    fn what_cannot_be_done_is_said_where_it_is_used() {
        let css = ".a {\n  float: left;\n}\n.b > .c { order: 1 }\n.d::before { order: 1 }\n.e { order: 1 }";
        let s = sheet(css);
        let e = look(&s, "a").err().unwrap();
        assert_eq!((e.message.as_str(), e.spot), ("the class `a` cannot be used: `float`: this property is not supported", Some(Spot { file: 0, line: 2 })));
        assert!(look(&s, "c").err().unwrap().message.contains("depends on other elements"));
        assert!(look(&s, "d").err().unwrap().message.contains("`::before` is not supported"));
        assert!(look(&s, "e").is_ok());
        assert!(look(&s, "f").err().unwrap().message.starts_with("no CSS has a class `f`"));
    }

    #[test]
    fn equal_rows_are_there_once() {
        let s = sheet(".a { order: 1; color: red } .b { order: 1; color: blue } .c { order: 1; color: red }");
        let mut t = Table::new();
        let ids: Vec<i64> = ["a", "b", "c"].iter().map(|c| t.add(look(&s, c).unwrap())).collect();
        assert_eq!(ids, [1, 2, 1]);
        assert_eq!(t.rows.each_ref().map(Vec::len), [2, 3, 1]);
    }

    #[test]
    fn each_property_is_known() {
        let s = Sheet::default();
        for name in PROPERTIES {
            let e = own(&s, &[(name.to_string(), "?".to_string())]).err().map(|e| e.1).unwrap_or_default();
            assert!(!e.contains("this property is not supported"), "{}", name);
        }
    }
}
