//! The CSS of a page, for `--target web`: what the classes and properties of a program come to, as CSS again.
//!
//! Each look is one class of its own, with all that its classes say in the order in which it counts: `c4` for a
//! `class`, `s4` for a `style`, which wins over that, and `o4` for constant properties of an element, which win over
//! both. So no rule has to be more specific than another one, and no layer is left. A `var()` is the value it has here,
//! unless that depends on a state. What the browser starts with, and what CSS leaves out of the rules of `ui { }`, is in
//! `runtime/web.css`.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::css::{self, closing, trim, Axis, Condition, Declaration, Sheet, Token};
use super::files::Files;
use super::style::{self, words};

/// Where a look is used: the first letter of its class.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Place {
    Class,
    Style,
    Own,
}

/// What a page needs of the looks of a program.
#[derive(Default)]
pub struct Page {
    rules: BTreeMap<(Place, i64), Vec<Block>>,
    /// The same for the parts of a `slider` or `progress`, by their numbers in [`css::Rule`].
    parts: BTreeMap<(Place, i64, usize), Vec<Block>>,
    /// Properties that change with a program and are texts: each value has a number.
    choices: BTreeMap<i64, Vec<(String, String)>>,
    /// By package and name: custom properties whose value depends on the system or the width, which `:root` has.
    shared: BTreeSet<(usize, String)>,
    /// `@keyframes`, and which package has them under which name.
    frames: Vec<(usize, String, String)>,
    /// Which elements the program has, by their names.
    pub elements: BTreeSet<&'static str>,
}

/// Properties that count together.
struct Block {
    when: Condition,
    pairs: Vec<(String, String)>,
}

/// What a custom property is in one look.
enum Value<'s> {
    Known(&'s [Token]),
    Nothing,
    /// It depends on a state. In the look itself, or for all of them.
    Open { is_shared: bool },
}

/// The values of custom properties for one look.
struct Values<'s> {
    sheet: &'s Sheet,
    own: Vec<(&'s Condition, &'s Declaration)>,
    shared: Vec<(&'s Condition, &'s Declaration)>,
    /// Those that a rule still has in it.
    open: BTreeSet<String>,
}

impl<'s> Values<'s> {
    fn new(sheet: &'s Sheet, own: Vec<(&'s Condition, &'s Declaration)>) -> Values<'s> {
        Values { sheet, own, shared: style::declarations(sheet, None, 0), open: BTreeSet::new() }
    }

    fn of(&self, name: &str) -> Value<'s> {
        for (all, is_shared) in [(&self.own, false), (&self.shared, true)] {
            // The last one counts, and if it always does, no other one matters.
            let Some((when, d)) = all.iter().rev().find(|(_, d)| d.name == name) else { continue };
            if !when.is_always() {
                return Value::Open { is_shared };
            }
            if d.value != [Token::Ident("initial".to_string())] {
                return Value::Known(&d.value);
            }
            break;
        }
        self.sheet.initial.get(name).map_or(Value::Nothing, |v| Value::Known(v))
    }

    /// `value` with what each `var()` is, or nothing if one has no value.
    fn put_in(&mut self, value: &[Token], depth: usize) -> Option<Vec<Token>> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < value.len() {
            if value[i] != Token::Function("var".to_string()) || depth > 30 {
                out.push(value[i].clone());
                i += 1;
                continue;
            }
            let end = closing(value, i).min(value.len());
            let inside = &value[i + 1..end];
            i = end + 1;
            let comma = inside.iter().position(|t| *t == Token::Delim(','));
            let [Token::Ident(name)] = trim(&inside[..comma.unwrap_or(inside.len())]) else { return None };
            let found = match self.of(name) {
                Value::Known(v) => self.put_in(v, depth + 1),
                Value::Nothing => None,
                Value::Open { .. } => {
                    self.open.insert(name.clone());
                    let mut kept = vec![Token::Function("var".to_string()), Token::Ident(name.clone())];
                    if let Some(other) = comma.and_then(|c| self.put_in(&inside[c + 1..], depth + 1)) {
                        kept.push(Token::Delim(','));
                        kept.extend(trim(&other).to_vec());
                    }
                    kept.push(Token::Close(')'));
                    Some(kept)
                }
            };
            match (found, comma) {
                (Some(v), _) => out.extend(trim(&v).to_vec()),
                (None, Some(c)) => out.extend(trim(&self.put_in(&inside[c + 1..], depth + 1)?).to_vec()),
                (None, None) => return None,
            }
        }
        Some(out)
    }
}

impl Page {
    /// The look with this number is that of the classes in `text`.
    pub fn classes(&mut self, sheet: &Sheet, files: &Files, package: usize, place: Place, id: i64, text: &str) {
        if id != 0 && !self.rules.contains_key(&(place, id)) {
            let blocks = self.blocks(sheet, files, package, style::declarations(sheet, Some(text), 0));
            self.rules.insert((place, id), blocks);
            for part in 1..=css::PARTS.len() {
                let all = style::declarations(sheet, Some(text), part);
                if !all.is_empty() {
                    let blocks = self.blocks(sheet, files, package, all);
                    self.parts.insert((place, id, part), blocks);
                }
            }
        }
    }

    /// The same for constant properties of an element.
    pub fn own(&mut self, sheet: &Sheet, files: &Files, package: usize, id: i64, properties: &[(String, String)]) {
        if id != 0 && !self.rules.contains_key(&(Place::Own, id)) {
            let blocks = self.properties(sheet, files, package, properties);
            self.rules.insert((Place::Own, id), blocks);
        }
    }

    /// And for one that the program chooses.
    pub fn choice(&mut self, sheet: &Sheet, files: &Files, package: usize, id: i64, property: &(String, String)) {
        if id != 0 && !self.choices.contains_key(&id) {
            let blocks = self.properties(sheet, files, package, std::slice::from_ref(property));
            self.choices.insert(id, blocks.into_iter().flat_map(|b| b.pairs).collect());
        }
    }

    fn properties(&mut self, sheet: &Sheet, files: &Files, package: usize, properties: &[(String, String)]) -> Vec<Block> {
        let all: Vec<Declaration> = properties.iter().filter_map(|(name, value)| Some(Declaration { name: name.clone(), value: css::value(value).ok()?, is_important: false, spot: css::Spot::default() })).collect();
        static ALWAYS: Condition = Condition::ALWAYS;
        self.blocks(sheet, files, package, all.iter().map(|d| (&ALWAYS, d)).collect())
    }

    fn blocks<'s>(&mut self, sheet: &'s Sheet, files: &Files, package: usize, all: Vec<(&'s Condition, &'s Declaration)>) -> Vec<Block> {
        let mut values = Values::new(sheet, all.iter().filter(|(_, d)| d.name.starts_with("--")).copied().collect());
        let mut out: Vec<(Condition, String, Vec<Token>)> = Vec::new();
        for (when, d) in all.iter().filter(|(_, d)| !d.name.starts_with("--")) {
            let Some(mut value) = values.put_in(&d.value, 0) else { continue };
            if matches!(d.name.as_str(), "animation" | "animation-name") {
                self.animations(&mut values, files, package, &mut value);
            }
            if d.name == "font-family" && package > 0 {
                value = own_fonts(sheet, package, &value);
            }
            files.name_in(&mut value);
            // What always counts from here on is what was said before for nothing.
            if when.is_always() {
                out.retain(|(_, name, _)| *name != d.name);
            }
            out.push(((*when).clone(), d.name.clone(), value));
        }
        // What is left of custom properties, each with all that sets it. A value of one can need more of them.
        let mut done = BTreeSet::new();
        let mut custom = Vec::new();
        while let Some(name) = values.open.iter().find(|n| !done.contains(*n)).cloned() {
            done.insert(name.clone());
            let own: Vec<_> = values.own.iter().filter(|(_, d)| d.name == name).copied().collect();
            let below = Values { sheet, own: Vec::new(), shared: values.shared.clone(), open: BTreeSet::new() }.of(&name);
            if let Value::Open { is_shared: true } = below {
                self.shared.insert((package, name.clone()));
            } else if own.first().is_none_or(|(when, _)| !when.is_always()) {
                // It is not that of an element around this one.
                let start = match below { Value::Known(v) => values.put_in(v, 0), _ => None };
                custom.push((Condition::ALWAYS, name.clone(), start.unwrap_or(vec![Token::Ident("initial".to_string())])));
            }
            for (when, d) in own {
                let value = values.put_in(&d.value, 0).unwrap_or(vec![Token::Ident("initial".to_string())]);
                custom.push((when.clone(), name.clone(), value));
            }
        }
        let mut blocks: Vec<Block> = Vec::new();
        for (when, name, value) in custom.into_iter().chain(out) {
            let pairs = if name.starts_with("--") { vec![(own_name(package, &name), written(&value, package))] } else { pairs(&name, &value, package) };
            match blocks.last_mut() {
                Some(b) if b.when == when => b.pairs.extend(pairs),
                _ => blocks.push(Block { when, pairs }),
            }
        }
        blocks.retain(|b| !b.pairs.is_empty());
        blocks
    }

    /// Gives each name of `@keyframes` in `value` the one it has in the page.
    fn animations(&mut self, values: &mut Values, files: &Files, package: usize, value: &mut [Token]) {
        for t in value {
            let (Token::Ident(name) | Token::Text(name)) = &*t else { continue };
            let Some(frames) = values.sheet.keyframes.get(name) else { continue };
            // A `var()` in there is that of the element, which has to say it.
            let mut text = String::new();
            for (places, own) in &frames.steps {
                let at: Vec<String> = places.iter().map(|p| format!("{}%", (p * 1e6).round() / 1e4)).collect();
                let mut inside = Vec::new();
                for d in own.iter().filter(|d| !d.is_important) {
                    let names = d.value.windows(2).filter_map(|w| if let [Token::Function(f), Token::Ident(n)] = w { (f == "var").then(|| n.clone()) } else { None });
                    values.open.extend(names);
                    let mut value = d.value.clone();
                    files.name_in(&mut value);
                    inside.extend(pairs(&d.name, &value, package).into_iter().map(|(n, v)| format!("{}:{}", n, v)));
                }
                text += &format!("{}{{{}}}", at.join(","), inside.join(";"));
            }
            let known = self.frames.iter().position(|(p, n, _)| (*p, n) == (package, name));
            let number = known.unwrap_or_else(|| {
                self.frames.push((package, name.clone(), text));
                self.frames.len() - 1
            });
            *t = Token::Ident(format!("a{}", number));
        }
    }

    /// All rules, after those of `runtime/web.css`. `sheets` are those of the packages.
    pub fn css(&self, sheets: &HashMap<usize, Sheet>) -> String {
        let mut out = String::new();
        // What `absolute` means goes before everything that a program says.
        for ((place, id), blocks) in &self.rules {
            for b in blocks.iter().filter(|b| is_absolute(&b.pairs)) {
                let selector = format!("{}{}", class(*place, *id), self.states(&b.when));
                out += &within(&b.when, &format!(":where({}){{grid-area:auto}}:where(button,input,textarea,select):where({}){{justify-self:stretch}}", selector, selector));
            }
        }
        let mut wanted = self.shared.clone();
        let mut root = Vec::new();
        for (package, sheet) in sheets {
            let mut values = Values::new(sheet, Vec::new());
            let mut done = BTreeSet::new();
            while let Some(name) = wanted.iter().find(|(p, n)| p == package && !done.contains(n)).map(|w| w.1.clone()) {
                for (when, d) in values.shared.clone().into_iter().filter(|(_, d)| d.name == name) {
                    let value = values.put_in(&d.value, 0).unwrap_or(vec![Token::Ident("initial".to_string())]);
                    root.push(within(when, &format!(":root{{{}:{}}}", own_name(*package, &name), written(&value, *package))));
                }
                wanted.extend(values.open.iter().map(|n| (*package, n.clone())));
                done.insert(name);
            }
        }
        root.sort_by_key(|r| r.starts_with('@'));
        out += &root.concat();
        for ((place, id), blocks) in &self.rules {
            for b in blocks {
                let selector = format!("{}{}", class(*place, *id), self.states(&b.when));
                let is_asked = |n: &str| match n { ALIGNED => self.elements.contains("image"), MARK => self.elements.contains("checkbox"), BEHIND => self.elements.contains("select"), _ => true };
                let (shows, rest): (Vec<_>, Vec<_>) = b.pairs.iter().filter(|(n, _)| is_asked(n)).partition(|(n, _)| n == "display");
                let (edges, rest): (Vec<_>, Vec<_>) = rest.into_iter().partition(|(n, _)| is_loose(blocks) && is_edge(n));
                let mut rules = String::new();
                for (selector, all) in [(selector.clone(), rest), (format!("{}:where(.f)", selector), edges)] {
                    if !all.is_empty() {
                        rules += &format!("{}{{{}}}", selector, all.iter().map(|(n, v)| format!("{}:{}", n, v)).collect::<Vec<_>>().join(";"));
                    }
                }
                if let Some((_, how)) = shows.last() {
                    // A text is laid out as one, whatever it says, and what has parts for these.
                    let not = if self.has_gauges() { "p,.z" } else { "p" };
                    rules += &if matches!(how.as_str(), "none" | "-webkit-box") { format!("{}{{display:{}}}", selector, how) } else { format!(":where(p){}{{display:block}}:where(:not({})){}{{display:{}}}", selector, not, selector, how) };
                }
                out += &within(&b.when, &rules);
            }
        }
        if self.has_gauges() {
            for ((place, id, part), blocks) in &self.parts {
                for b in blocks {
                    let selector = format!("{}{}", class(*place, *id), self.states(&b.when));
                    // How large a part is also decides where the others are, so `runtime/web_controls.css` has it from the element.
                    let (sizes, rest): (Vec<_>, Vec<_>) = b.pairs.iter().filter(|(n, _)| n != MARK).partition(|(n, _)| matches!(n.as_str(), "width" | "height"));
                    let mut rules = String::new();
                    if !sizes.is_empty() {
                        let all: Vec<String> = sizes.iter().map(|(n, v)| format!("--{}{}:{}", ["k", "f", "t"][part - 1], &n[..1], if v == "auto" { "initial" } else { v })).collect();
                        rules += &format!("{}:where(.z){{{}}}", selector, all.join(";"));
                    }
                    if !rest.is_empty() {
                        let all: Vec<String> = rest.iter().map(|(n, v)| format!("{}:{}", n, if n == "display" && v != "none" { "block" } else { v })).collect();
                        rules += &format!("{}>.z{}{{{}}}", selector, part, all.join(";"));
                    }
                    out += &within(&b.when, &rules);
                }
            }
        }
        for (i, (_, _, steps)) in self.frames.iter().enumerate() {
            out += &format!("@keyframes a{}{{{}}}", i, steps);
        }
        out
    }

    fn has_gauges(&self) -> bool {
        self.elements.contains("slider") || self.elements.contains("progress")
    }

    /// The states of an element. Those of a `slider` are of the `<input>` in it, and a `tab` is no box that is checked.
    fn states(&self, when: &Condition) -> String {
        let all = states(when);
        if self.elements.contains("slider") || self.elements.contains("tab") { all_ways(&all, self.elements.contains("slider"), self.elements.contains("tab")) } else { all }
    }

    /// The looks that make an element `absolute`, by their class.
    pub fn absolute(&self) -> Vec<String> {
        self.those(|blocks| blocks.iter().any(|b| is_absolute(&b.pairs)))
    }

    /// The looks that say what the `position` of an element is, if there are others with a `left` or `top` that do not:
    /// those edges only count together with one of these. An element that has them gets the class `f`.
    pub fn placed(&self) -> Vec<String> {
        if self.rules.values().any(|b| is_loose(b)) { self.those(|blocks| !is_loose(blocks) && blocks.iter().any(|b| b.pairs.iter().any(|(n, _)| n == "position"))) } else { Vec::new() }
    }

    fn those(&self, is: impl Fn(&[Block]) -> bool) -> Vec<String> {
        self.rules.iter().filter(|(_, blocks)| is(blocks)).map(|((place, id), _)| class(*place, *id)[1..].to_string()).collect()
    }

    pub fn choices(&self) -> impl Iterator<Item = (i64, &[(String, String)])> {
        self.choices.iter().map(|(id, pairs)| (*id, pairs.as_slice()))
    }
}

/// The fonts of a package have the names that its `@font-face` gets in the page.
fn own_fonts(sheet: &Sheet, package: usize, value: &[Token]) -> Vec<Token> {
    let parts = css::split(value, ',').into_iter().map(|part| match css::font_name(&part).filter(|n| sheet.faces.iter().any(|f| f.is_called(n))) {
        Some(n) => vec![Token::Text(super::fonts::name_in_page(package, &n))],
        None => part,
    });
    parts.collect::<Vec<_>>().join(&Token::Delim(','))
}

/// How far something is from the edges around it.
fn is_edge(name: &str) -> bool {
    matches!(name, "left" | "top" | "right" | "bottom") || name.starts_with("inset")
}

/// Whether a look has such edges and does not say what they are about. An element without a `position` stays where it is.
fn is_loose(blocks: &[Block]) -> bool {
    let has = |f: &dyn Fn(&str) -> bool| blocks.iter().any(|b| b.pairs.iter().any(|(n, _)| f(n)));
    has(&is_edge) && !has(&|n| n == "position")
}

fn is_absolute(pairs: &[(String, String)]) -> bool {
    pairs.iter().any(|(n, v)| n == "position" && v == "absolute")
}

fn class(place: Place, id: i64) -> String {
    format!(".{}{}", match place { Place::Class => 'c', Place::Style => 's', Place::Own => 'o' }, id)
}

/// Custom properties of two packages can have one name.
fn own_name(package: usize, name: &str) -> String {
    if package == 0 { name.to_string() } else { format!("--p{}{}", package, &name[1..]) }
}

fn written(value: &[Token], package: usize) -> String {
    let own: Vec<Token> = value.iter().map(|t| match t {
        Token::Ident(n) if n.starts_with("--") => Token::Ident(own_name(package, n)),
        t => t.clone(),
    }).collect();
    css::written(trim(&own))
}

// What `runtime/web.css` asks for, since no CSS can: how what is in an element is aligned, since a picture that nobody aligns
// keeps its shape, which mark a checkbox has (`--cw` is white, and `--cd` as a text), and the room on the right of a `select`, where its arrows are.
const ALIGNED: &str = "--ai";
const MARK: &str = "--ck";
const BEHIND: &str = "--pr";

/// A property as a browser has it, where that is not the same.
fn pairs(name: &str, tokens: &[Token], package: usize) -> Vec<(String, String)> {
    let value = written(tokens, package);
    if value.is_empty() {
        return Vec::new();
    }
    let one = |n: &str, v: &str| (n.to_string(), v.to_string());
    match (name, value.as_str()) {
        // Everything is a column unless it says something else.
        ("display", "block" | "flow-root") => vec![one("display", "flex"), one("flex-direction", "column")],
        // What is `absolute` in it is about it all the same.
        ("position", "static") => vec![one("position", "relative")],
        ("line-clamp", "none") => vec![one("-webkit-line-clamp", "none")],
        ("line-clamp", _) => vec![one("overflow", "hidden"), one("display", "-webkit-box"), one("-webkit-box-orient", "vertical"), one("-webkit-line-clamp", &value)],
        ("user-select", _) => vec![one("-webkit-user-select", &value), one(name, &value)],
        ("align-items", _) => vec![one(name, &value), one(ALIGNED, &value)],
        ("place-items", _) => vec![one(name, &value), one(ALIGNED, value.split(' ').next().unwrap_or_default())],
        ("background" | "background-color", _) => vec![one(name, &value), one(MARK, if matches!(value.as_str(), "transparent" | "none" | "#0000") { "var(--cd)" } else { "var(--cw)" })],
        ("font-size" | "line-height", _) => vec![one(name, &style::letters(tokens).map(grown).or_else(|| style::letters_in_window(tokens).filter(|_| name == "font-size")).unwrap_or(value.clone()))],
        ("padding", _) => { let v = words(trim(tokens)); vec![one(name, &value), one(BEHIND, &written(v.get(1).unwrap_or(&v[0]), package))] }
        ("padding-right" | "padding-inline-end", _) => vec![one(name, &value), one(BEHIND, &value)],
        ("padding-inline", _) => { let v = words(trim(tokens)); vec![one(name, &value), one(BEHIND, &written(v.get(1).unwrap_or(&v[0]), package))] }
        // No browser bends what is behind something.
        ("refraction" | "-saanru-refraction", _) => Vec::new(),
        _ => vec![(name.to_string(), value)],
    }
}

fn states(when: &Condition) -> String {
    const NAMES: [(u32, &str); 10] = [
        (css::HOVER, ":hover"), (css::FOCUS, ":focus"), (css::FOCUS_VISIBLE, ":focus-visible"), (css::FOCUS_WITHIN, ":focus-within"), (css::ACTIVE, ":active"),
        (css::DISABLED, ":disabled"), (css::CHECKED, ":checked"), (css::PLACEHOLDER, ":placeholder-shown"), (css::ENABLED, ":enabled"),
        // `web_ui.js` sets it.
        (css::DROP_TARGET, "[data-drop]"),
    ];
    let with = |bits: u32| NAMES.iter().filter(move |(b, _)| bits & b != 0).map(|(_, n)| *n);
    let all: String = with(when.is).map(str::to_string).chain(with(when.is_not).map(|n| format!(":not({})", n))).collect();
    // One class counts as much as another one, whatever state it is about.
    if all.is_empty() { all } else { format!(":where({})", all) }
}

/// The same states where they can also be those of something in the element, or have another name.
fn all_ways(states: &str, has_slider: bool, has_tab: bool) -> String {
    // They are `:where(:hover:not(:focus))`, so each name has a sign behind it.
    let mut out = states.to_string();
    for name in [":focus-visible", ":focus", ":disabled", ":enabled"].iter().filter(|_| has_slider) {
        for end in [":", ")"] {
            out = out.replace(&format!("{}{}", name, end), &format!(":is({},:has(>.z0{})){}", name, name.replace(':', "\u{1}"), end));
        }
    }
    if has_tab {
        for end in [":", ")"] {
            out = out.replace(&format!(":checked{}", end), &format!(":is(:checked,[aria-selected=true]){}", end));
        }
    }
    out.replace('\u{1}', ":")
}

/// `rules` in the `@media` and the `@container` that `when` needs.
fn within(when: &Condition, rules: &str) -> String {
    let mut out = rules.to_string();
    let mut window = Vec::new();
    for (bit, yes, no) in [
        (css::DARK, "(prefers-color-scheme:dark)", "(prefers-color-scheme:light)"), (css::LESS_MOTION, "(prefers-reduced-motion:reduce)", "(prefers-reduced-motion:no-preference)"),
        (css::MOUSE, "(hover:hover)", "(hover:none)"), (css::PORTRAIT, "(orientation:portrait)", "(orientation:landscape)"),
    ] {
        if when.is & bit != 0 { window.push(yes.to_string()); }
        if when.is_not & bit != 0 { window.push(no.to_string()); }
    }
    for s in &when.spans {
        let length = |x: f64| if s.is_rem { format!("{}rem", x / 16.0) } else { format!("{}px", x) };
        let what = if s.of == Axis::Height { "height" } else { "width" };
        let mut all = Vec::new();
        if s.from > 0.0 || !s.to.is_finite() { all.push(format!("({}>={})", what, length(s.from))); }
        if s.to.is_finite() { all.push(format!("({}<{})", what, length(s.to))); }
        match &s.of {
            Axis::Container(name) => out = format!("@container {}{}{}{{{}}}", name, if name.is_empty() { "" } else { " " }, all.join(" and "), out),
            _ => window.extend(all),
        }
    }
    if window.is_empty() { out } else { format!("@media {}{{{}}}", window.join(" and "), out) }
}

/// The size of letters or of a line as `grown` in `std/ui/style.snru` has it: up to 16 pixels it is as many times larger as the user wants letters, and
/// what is larger than that grows by as many pixels.
fn grown(px: f64) -> String {
    if px <= 16.0 { format!("{}rem", px / 16.0) } else { format!("calc({}px + 1rem)", px - 16.0) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn css(text: &str, classes: &str) -> String {
        css_with(text, classes, &[])
    }

    fn css_with(text: &str, classes: &str, elements: &[&'static str]) -> String {
        let mut sheet = Sheet::default();
        sheet.read(text, 0).unwrap();
        let mut page = Page::default();
        page.elements.extend(elements);
        page.classes(&sheet, &Files::default(), 0, Place::Class, 1, classes);
        page.css(&HashMap::from([(0, sheet)]))
    }

    #[test]
    fn a_look_is_one_class() {
        // What wins comes last, whatever made it win.
        assert_eq!(css("@layer a, b; @layer b { .x { color: red } } @layer a { .y { color: blue; opacity: 0.5 } }", "x y"), ".c1{opacity:.5;color:red}");
        assert_eq!(css(".x { width: 1px !important } .y { width: 2px }", "x y"), ".c1{width:1px}");
        assert_eq!(css(".x { color: red } .x:hover { color: blue } @media (min-width: 40rem) { .x { gap: 4px } }", "x"), ".c1{color:red}@media (width>=40rem){.c1{gap:4px}}.c1:where(:hover){color:blue}");
        assert_eq!(css(".x { color: red } .z { color: blue }", "x"), ".c1{color:red}");
    }

    #[test]
    fn values_are_put_in() {
        assert_eq!(css(":root { --s: 4px; --t: calc(var(--s) * 2) } .x { padding: var(--t, 1px); margin: var(--no, 3px); gap: var(--no) }", "x"), ".c1{padding:calc(4px*2);margin:3px}");
        // What depends on a state stays, and starts as it is without one.
        let ring = "@property --r { syntax: \"*\"; inherits: false; initial-value: 0 0 #0000 } .x { box-shadow: var(--r), 0 1px red } .y:focus { --r: 0 0 0 2px blue }";
        assert_eq!(css(ring, "x"), ".c1{box-shadow:0 0 #0000,0 1px red}");
        assert_eq!(css(ring, "x y"), ".c1{--r:0 0 #0000}.c1:where(:focus){--r:0 0 0 2px blue}.c1{box-shadow:var(--r),0 1px red}");
        assert_eq!(css(":root { --b: white } @media (prefers-color-scheme: dark) { :root { --b: black } } .x { background: var(--b) }", "x"), ":root{--b:white}@media (prefers-color-scheme:dark){:root{--b:black}}.c1{background:var(--b)}");
    }

    #[test]
    fn what_is_different_in_a_browser() {
        assert_eq!(css(".x { display: grid }", "x"), ":where(p).c1{display:block}:where(:not(p)).c1{display:grid}");
        assert_eq!(css(".x { display: none }", "x"), ".c1{display:none}");
        assert_eq!(css(".x { animation: spin 1s linear infinite } @keyframes spin { to { rotate: 360deg } }", "x"), ".c1{animation:a0 1s linear infinite}@keyframes a0{100%{rotate:360deg}}");
        assert!(css(".x { position: absolute; left: 0 }", "x").starts_with(":where(.c1){grid-area:auto}"));
        assert_eq!(css(".x { left: 0; color: red }", "x"), ".c1{color:red}.c1:where(.f){left:0}");
    }

    #[test]
    fn letters_grow() {
        assert_eq!(css(".x { font-size: 12px; line-height: 20px }", "x"), ".c1{font-size:0.75rem;line-height:calc(4px + 1rem)}");
        // What goes with the window does not.
        assert_eq!(css(".x { font-size: min(30px, 15vw) }", "x"), ".c1{font-size:min(calc(14px + 1rem), 15vw)}");
        assert_eq!(css(".x { font-size: clamp(8px, 1rem + 2vw, 2rem) }", "x"), ".c1{font-size:max(0.5rem, min(calc(1rem + 2vw), calc(16px + 1rem)))}");
    }

    #[test]
    fn fonts_of_a_package_have_their_own_names() {
        for (package, wanted) in [(0, ".c1{font-family:inter,Arial,serif}"), (2, ".c1{font-family:\"p2-inter\",Arial,serif}")] {
            let mut sheet = Sheet::default();
            sheet.read("@font-face { font-family: Inter; src: url(a.ttf) } .x { font-family: inter, Arial, serif }", 0).unwrap();
            let mut page = Page::default();
            page.classes(&sheet, &Files::default(), package, Place::Class, 1, "x");
            assert_eq!(page.css(&HashMap::from([(package, sheet)])), wanted);
        }
    }

    #[test]
    fn parts_of_a_slider_are_elements_in_it() {
        let text = ".x { opacity: 0.5 } .x::slider-thumb { width: 20px; background: red } .x:focus::slider-track { height: auto; display: none }";
        assert_eq!(css_with(text, "x", &["slider"]), ".c1{opacity:.5}.c1:where(:is(:focus,:has(>.z0:focus))):where(.z){--kh:initial}.c1:where(:is(:focus,:has(>.z0:focus)))>.z1{display:none}.c1:where(.z){--tw:20px}.c1>.z3{background:red}");
        // Without one of them they say nothing.
        assert_eq!(css(text, "x"), ".c1{opacity:.5}");
        assert_eq!(css_with(".x:checked { color: red }", "x", &["tab"]), ".c1:where(:is(:checked,[aria-selected=true])){color:red}");
    }
}
