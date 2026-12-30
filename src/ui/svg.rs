//! Icons: a file with SVG becomes numbers, which `runtime/window.m` draws. All shapes are paths of
//! lines and curves then, with their places in the icon, whose longer side is `SIDE`. What would
//! look different here than in a browser is an error, not left out.
//!
//! The numbers of an icon are its width, its height, and whether it has colors of its own (1) or
//! only that of the text (0). Then come steps, each with what it is first:
//!
//!     1 x y                                   goes there
//!     2 x y                                   a line
//!     3 x y x y x y                           a curve with two handles
//!     4                                       back to where this part began
//!     5 rule color                            fills all that, by `nonzero` (0) or `evenodd` (1)
//!     6 width cap join miter a b c d color    draws along it; `a` to `d` is what bends the pen
//!     7                                       forgets it
//!     8 alpha                                 what comes is one picture that lets the rest shine through
//!     9                                       until here
//!
//! A color is two numbers: 0 and `0xRRGGBBAA`, or 1 and how much the color of the text covers, up
//! to 255.

/// The longer side of each icon.
const SIDE: f64 = 24000.0;
/// What bends a pen, and other factors, are in these.
const PARTS: f64 = 1000.0;
/// No file may be larger, and none may have more in it.
pub const MOST_BYTES: usize = 1 << 20;
const MOST_NUMBERS: usize = 200_000;
const MOST_DEPTH: usize = 64;

/// What is wrong, and in which line.
#[derive(Debug, PartialEq)]
pub struct Wrong {
    pub line: usize,
    pub msg: String,
}

/// The numbers for the icon in `text`.
pub fn read(text: &str) -> Result<Vec<i64>, Wrong> {
    if text.len() > MOST_BYTES {
        return Err(Wrong { line: 1, msg: format!("it is larger than {} KB", MOST_BYTES / 1024) });
    }
    let mut r = Reader { text: text.strip_prefix('\u{feff}').unwrap_or(text), at: 0 };
    let Some(root) = r.document()? else { return Err(r.wrong("there is no `<svg>` in it")) };
    if root.name != "svg" {
        return Err(root.wrong(format!("it begins with `<{}>`, not with `<svg>`", root.name)));
    }
    let size = view_box(&root)?;
    let scale = SIDE / size[2].max(size[3]);
    let mut out = Icon { numbers: Vec::new(), has_color: false };
    let to_icon = Matrix([scale, 0.0, 0.0, scale, -size[0] * scale, -size[1] * scale]);
    out.element(&root, &State { matrix: to_icon, ..State::default() })?;
    let mut numbers = vec![whole(size[2] * scale), whole(size[3] * scale), i64::from(out.has_color)];
    numbers.append(&mut out.numbers);
    Ok(numbers)
}

/// One that is drawn with a round pen of 2 on 24 x 24, from the data of its path.
pub fn drawn(path: &str) -> Result<Vec<i64>, Wrong> {
    read(&format!("<svg viewBox=\"0 0 24 24\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"><path d=\"{}\"/></svg>", path))
}

fn whole(x: f64) -> i64 {
    x.round() as i64
}

// --- XML ----------------------------------------------------------------------

struct Element {
    name: String,
    line: usize,
    attributes: Vec<(String, String)>,
    children: Vec<Element>,
}

impl Element {
    fn wrong(&self, msg: impl Into<String>) -> Wrong {
        Wrong { line: self.line, msg: msg.into() }
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.attributes.iter().find(|(n, _)| n == name).map(|(_, v)| v.trim())
    }
}

struct Reader<'t> {
    text: &'t str,
    at: usize,
}

impl<'t> Reader<'t> {
    fn line(&self) -> usize {
        self.text.as_bytes()[..self.at].iter().filter(|b| **b == b'\n').count() + 1
    }

    fn wrong(&self, msg: impl Into<String>) -> Wrong {
        Wrong { line: self.line(), msg: msg.into() }
    }

    fn rest(&self) -> &'t str {
        &self.text[self.at..]
    }

    fn eat(&mut self, what: &str) -> bool {
        let is_here = self.rest().starts_with(what);
        if is_here {
            self.at += what.len();
        }
        is_here
    }

    /// What is before `end`, and goes on behind that.
    fn until(&mut self, end: &str) -> Result<&'t str, Wrong> {
        let rest = self.rest();
        let Some(n) = rest.find(end) else { return Err(self.wrong(format!("a `{}` is missing", end))) };
        self.at += n + end.len();
        Ok(&rest[..n])
    }

    fn spaces(&mut self) {
        self.at += self.rest().len() - self.rest().trim_start().len();
    }

    fn name(&mut self) -> Result<&'t str, Wrong> {
        let rest = self.rest();
        let n = rest.find(|c: char| !(c.is_alphanumeric() || matches!(c, ':' | '-' | '_' | '.'))).unwrap_or(rest.len());
        if n == 0 {
            return Err(self.wrong("a name is missing"));
        }
        self.at += n;
        Ok(&rest[..n])
    }

    /// The outermost element. Elements that are open are in a list, so no depth is too much for
    /// the stack.
    fn document(&mut self) -> Result<Option<Element>, Wrong> {
        let mut open: Vec<Element> = Vec::new();
        let mut root = None;
        loop {
            let rest = self.rest();
            let text = &rest[..rest.find('<').unwrap_or(rest.len())];
            let is_text = open.last().is_some_and(|e| !is_silent(&e.name)) && !text.trim().is_empty();
            if is_text {
                return Err(self.wrong("there is text in it, which is not supported"));
            }
            self.at += text.len();
            if self.rest().is_empty() {
                return match open.last() {
                    Some(e) => Err(e.wrong(format!("`<{}>` has no end", e.name))),
                    None => Ok(root),
                };
            }
            if self.eat("<!--") {
                self.until("-->")?;
            } else if self.eat("<?") {
                self.until("?>")?;
            } else if self.eat("<![CDATA[") {
                let line = self.line();
                let text = self.until("]]>")?;
                if open.last().is_some_and(|e| !is_silent(&e.name)) && !text.trim().is_empty() {
                    return Err(Wrong { line, msg: "there is text in it, which is not supported".to_string() });
                }
            } else if self.eat("<!") {
                if self.until(">")?.contains('[') {
                    return Err(self.wrong("a `<!DOCTYPE>` with definitions is not supported"));
                }
            } else if self.eat("</") {
                let name = self.name()?;
                self.spaces();
                if !self.eat(">") {
                    return Err(self.wrong("a `>` is missing"));
                }
                let Some(e) = open.pop() else { return Err(self.wrong(format!("`</{}>` has no beginning", name))) };
                if e.name != plain(name) {
                    return Err(self.wrong(format!("`</{}>` ends `<{}>` from line {}", name, e.name, e.line)));
                }
                close(e, &mut open, &mut root);
            } else {
                self.eat("<");
                if open.is_empty() && root.is_some() {
                    return Err(self.wrong("something is behind the end of the `<svg>`"));
                }
                let (e, is_whole) = self.tag()?;
                if is_whole {
                    close(e, &mut open, &mut root);
                } else {
                    if open.len() == MOST_DEPTH {
                        return Err(e.wrong(format!("more than {} elements are in each other", MOST_DEPTH)));
                    }
                    open.push(e);
                }
            }
        }
    }

    /// The element behind a `<`, and whether that is all of it.
    fn tag(&mut self) -> Result<(Element, bool), Wrong> {
        let line = self.line();
        let name = plain(self.name()?).to_string();
        let mut attributes: Vec<(String, String)> = Vec::new();
        loop {
            self.spaces();
            if self.eat("/>") {
                return Ok((Element { name, line, attributes, children: Vec::new() }, true));
            }
            if self.eat(">") {
                return Ok((Element { name, line, attributes, children: Vec::new() }, false));
            }
            let key = self.name()?;
            self.spaces();
            if !self.eat("=") {
                return Err(self.wrong(format!("`{}` has no value", key)));
            }
            self.spaces();
            let quote = if self.eat("\"") { "\"" } else if self.eat("'") { "'" } else { return Err(self.wrong(format!("the value of `{}` is not in quotes", key))) };
            let value = self.until(quote)?;
            let value = decoded(value).ok_or_else(|| self.wrong(format!("`{}` has a `&` in it that means nothing", key)))?;
            if attributes.iter().any(|(k, _)| k == key) {
                return Err(self.wrong(format!("`{}` is there twice", key)));
            }
            attributes.push((key.to_string(), value));
        }
    }
}

/// `svg:path` is `path`.
fn plain(name: &str) -> &str {
    name.strip_prefix("svg:").unwrap_or(name)
}

fn close(e: Element, open: &mut [Element], root: &mut Option<Element>) {
    match open.last_mut() {
        Some(around) => around.children.push(e),
        None => *root = Some(e),
    }
}

fn decoded(text: &str) -> Option<String> {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        let (name, after) = rest[i + 1..].split_once(';')?;
        out.push(match name {
            "amp" => '&',
            "lt" => '<',
            "gt" => '>',
            "quot" => '"',
            "apos" => '\'',
            _ => {
                let n = name.strip_prefix('#')?;
                char::from_u32(match n.strip_prefix('x') {
                    Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                    None => n.parse().ok()?,
                })?
            }
        });
        rest = after;
    }
    out.push_str(rest);
    Some(out)
}

// --- numbers ------------------------------------------------------------------

/// The numbers in a text with spaces and commas between them, and commands.
struct Numbers<'t> {
    text: &'t str,
}

impl Numbers<'_> {
    fn skip(&mut self) {
        self.text = self.text.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == ',');
    }

    /// `-1.5e3`. The next one can begin without a space: `1.5.5` is two, and so is `1-1`.
    fn next(&mut self) -> Option<f64> {
        self.skip();
        let b = self.text.as_bytes();
        let digits = |mut i: usize| {
            while b.get(i).is_some_and(u8::is_ascii_digit) {
                i += 1;
            }
            i
        };
        let start = usize::from(matches!(b.first(), Some(b'+' | b'-')));
        let mut end = digits(start);
        let mut count = end - start;
        if b.get(end) == Some(&b'.') {
            let more = digits(end + 1);
            count += more - end - 1;
            end = more;
        }
        if count == 0 {
            return None;
        }
        if matches!(b.get(end), Some(b'e' | b'E')) {
            let sign = usize::from(matches!(b.get(end + 1), Some(b'+' | b'-')));
            let more = digits(end + 1 + sign);
            if more > end + 1 + sign {
                end = more;
            }
        }
        let x: f64 = self.text[..end].parse().ok()?;
        self.text = &self.text[end..];
        x.is_finite().then_some(x)
    }

    /// A 0 or 1 of an arc, which needs no space behind it.
    fn flag(&mut self) -> Option<bool> {
        self.skip();
        let is_on = match self.text.as_bytes().first()? {
            b'0' => false,
            b'1' => true,
            _ => return None,
        };
        self.text = &self.text[1..];
        Some(is_on)
    }
}

fn all_numbers(text: &str) -> Option<Vec<f64>> {
    let mut n = Numbers { text };
    let mut out = Vec::new();
    loop {
        n.skip();
        if n.text.is_empty() {
            return Some(out);
        }
        out.push(n.next()?);
    }
}

fn length(e: &Element, name: &str) -> Result<Option<f64>, Wrong> {
    let Some(text) = e.get(name) else { return Ok(None) };
    let mut n = Numbers { text };
    match (n.next(), n.text) {
        (Some(x), "" | "px") => Ok(Some(x)),
        (Some(_), unit) => Err(e.wrong(format!("`{}` of `<{}>` is in `{}`; only plain numbers are supported", name, e.name, unit))),
        _ => Err(e.wrong(format!("`{}` of `<{}>` is no number: `{}`", name, e.name, text))),
    }
}

fn view_box(root: &Element) -> Result<[f64; 4], Wrong> {
    if root.get("preserveAspectRatio").is_some_and(|v| !matches!(v, "xMidYMid meet" | "xMidYMid" | "")) {
        return Err(root.wrong("`preserveAspectRatio` is not supported; an icon keeps its shape"));
    }
    let size = match root.get("viewBox") {
        Some(text) => match all_numbers(text).as_deref() {
            Some([x, y, w, h]) => [*x, *y, *w, *h],
            _ => return Err(root.wrong(format!("`viewBox` takes four numbers, not `{}`", text))),
        },
        None => match (length(root, "width")?, length(root, "height")?) {
            (Some(w), Some(h)) => [0.0, 0.0, w, h],
            _ => return Err(root.wrong("the `<svg>` has no `viewBox`")),
        },
    };
    let [x, y, w, h] = size;
    let is_sane = |n: f64| n > 1e-6 && n < 1e9;
    // Neither side can be less than one unit of an icon, or nothing would be there.
    if !is_sane(w) || !is_sane(h) || x.abs() > 1e9 || y.abs() > 1e9 || w / h > 1000.0 || h / w > 1000.0 {
        return Err(root.wrong(format!("it cannot be {} x {} large", w, h)));
    }
    Ok(size)
}

/// `x' = a x + c y + e` and `y' = b x + d y + f`.
#[derive(Clone, Copy, Debug)]
struct Matrix([f64; 6]);

impl Matrix {
    /// First `o`, then this.
    fn after(&self, o: &Matrix) -> Matrix {
        let ([a, b, c, d, e, f], [g, h, i, j, k, l]) = (self.0, o.0);
        Matrix([a * g + c * h, b * g + d * h, a * i + c * j, b * i + d * j, a * k + c * l + e, b * k + d * l + f])
    }

    fn of(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let [a, b, c, d, e, f] = self.0;
        [a * x + c * y + e, b * x + d * y + f]
    }
}

/// `translate(1 2) rotate(45)`: the last one is the first that is done.
fn transform(text: &str) -> Result<Matrix, String> {
    let mut all = Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);
    let mut rest = text.trim();
    while !rest.is_empty() {
        let bad = || format!("`transform` cannot be `{}`", text);
        let (name, after) = rest.split_once('(').ok_or_else(bad)?;
        let (inside, after) = after.split_once(')').ok_or_else(bad)?;
        let v = all_numbers(inside).ok_or_else(bad)?;
        let turn = |degrees: f64| {
            let (s, c) = degrees.to_radians().sin_cos();
            Matrix([c, s, -s, c, 0.0, 0.0])
        };
        let move_by = |x: f64, y: f64| Matrix([1.0, 0.0, 0.0, 1.0, x, y]);
        let one = match (name.trim(), v.as_slice()) {
            ("matrix", [a, b, c, d, e, f]) => Matrix([*a, *b, *c, *d, *e, *f]),
            ("translate", [x]) => move_by(*x, 0.0),
            ("translate", [x, y]) => move_by(*x, *y),
            ("scale", [x]) => Matrix([*x, 0.0, 0.0, *x, 0.0, 0.0]),
            ("scale", [x, y]) => Matrix([*x, 0.0, 0.0, *y, 0.0, 0.0]),
            ("rotate", [n]) => turn(*n),
            ("rotate", [n, x, y]) => move_by(*x, *y).after(&turn(*n)).after(&move_by(-x, -y)),
            ("skewX", [n]) => Matrix([1.0, 0.0, n.to_radians().tan(), 1.0, 0.0, 0.0]),
            ("skewY", [n]) => Matrix([1.0, n.to_radians().tan(), 0.0, 1.0, 0.0, 0.0]),
            _ => return Err(bad()),
        };
        all = all.after(&one);
        rest = after.trim_start_matches(|c: char| c.is_whitespace() || c == ',');
    }
    Ok(all)
}

// --- what is drawn ------------------------------------------------------------

#[derive(Clone, Copy, PartialEq)]
enum Paint {
    Nothing,
    /// The color of the text, and how much of it.
    Text(i64),
    Color(i64),
}

/// What an element gets from those around it.
#[derive(Clone)]
struct State {
    matrix: Matrix,
    fill: Paint,
    is_even_odd: bool,
    fill_opacity: f64,
    stroke: Paint,
    stroke_opacity: f64,
    width: f64,
    cap: i64,
    join: i64,
    miter: f64,
    /// `color`, which `currentColor` is if somebody in the file says it.
    color: Option<i64>,
}

impl Default for State {
    /// As in SVG, but that what says no color has that of the text and is not black.
    fn default() -> State {
        State { matrix: Matrix([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]), fill: Paint::Text(255), is_even_odd: false, fill_opacity: 1.0, stroke: Paint::Nothing, stroke_opacity: 1.0, width: 1.0, cap: 0, join: 0, miter: 4.0, color: None }
    }
}

/// Elements that draw nothing, with all that is in them.
fn is_silent(name: &str) -> bool {
    matches!(name, "title" | "desc" | "metadata") || name.contains(':')
}

/// What `style="..."` and attributes can say that changes the picture and is not supported,
/// unless it is what it would be anyway.
const UNSUPPORTED: [(&str, &[&str]); 16] = [
    ("filter", &["none"]), ("mask", &["none"]), ("clip-path", &["none"]), ("marker", &["none"]), ("marker-start", &["none"]), ("marker-mid", &["none"]), ("marker-end", &["none"]),
    ("stroke-dasharray", &["none", "0"]), ("vector-effect", &["none"]), ("paint-order", &["normal", "fill", "fill stroke", "fill stroke markers", "stroke fill markers"]), ("visibility", &["visible"]),
    ("mix-blend-mode", &["normal"]), ("transform-origin", &["0 0", "0px 0px"]), ("transform-box", &["view-box"]), ("clip", &["auto"]), ("rotate", &["none"]),
];

struct Icon {
    numbers: Vec<i64>,
    has_color: bool,
}

impl Icon {
    fn element(&mut self, e: &Element, around: &State) -> Result<(), Wrong> {
        if is_silent(&e.name) {
            return Ok(());
        }
        if e.name == "defs" {
            // It only counts when something else uses it, which is an error there. CSS counts by itself.
            return match e.children.iter().find(|c| c.name == "style") {
                Some(css) => Err(css.wrong("`<style>` is not supported; colors stand at the shapes")),
                None => Ok(()),
            };
        }
        let mut state = around.clone();
        let mut opacity = 1.0;
        let mut is_gone = false;
        let mut said: Vec<(&str, &str)> = e.attributes.iter().filter(|(n, _)| n != "style").map(|(n, v)| (n.as_str(), v.trim())).collect();
        // What `style` says wins.
        for one in e.get("style").unwrap_or_default().split(';').filter(|s| !s.trim().is_empty()) {
            let (name, value) = one.split_once(':').ok_or_else(|| e.wrong(format!("`style` of `<{}>` has `{}` in it, which has no value", e.name, one.trim())))?;
            said.push((name.trim(), value.trim().trim_end_matches("!important").trim_end()));
        }
        for (name, value) in said {
            let bad = || e.wrong(format!("`{}` cannot be `{}`", name, value));
            if value == "inherit" {
                continue;
            }
            match name {
                "transform" => {
                    if value != "none" {
                        state.matrix = around.matrix.after(&transform(value).map_err(|m| e.wrong(m))?);
                    }
                }
                "fill" => state.fill = paint(value).map_err(|m| e.wrong(format!("`fill`: {}", m)))?,
                "stroke" => state.stroke = paint(value).map_err(|m| e.wrong(format!("`stroke`: {}", m)))?,
                "color" => {
                    if let Paint::Color(c) = paint(value).map_err(|m| e.wrong(format!("`color`: {}", m)))? {
                        state.color = Some(c);
                    }
                }
                "fill-rule" => state.is_even_odd = match value { "nonzero" => false, "evenodd" => true, _ => return Err(bad()) },
                "fill-opacity" => state.fill_opacity = share(value).ok_or_else(bad)?,
                "stroke-opacity" => state.stroke_opacity = share(value).ok_or_else(bad)?,
                "opacity" => opacity = share(value).ok_or_else(bad)?,
                "stroke-width" => state.width = one_number(value).filter(|n| *n >= 0.0).ok_or_else(bad)?,
                "stroke-miterlimit" => state.miter = one_number(value).filter(|n| (1.0..=1e6).contains(n)).ok_or_else(bad)?,
                "stroke-linecap" => state.cap = match value { "butt" => 0, "round" => 1, "square" => 2, _ => return Err(bad()) },
                "stroke-linejoin" => state.join = match value { "miter" => 0, "round" => 1, "bevel" => 2, _ => return Err(bad()) },
                "display" => is_gone = value == "none",
                _ => {
                    if UNSUPPORTED.iter().any(|(n, same)| *n == name && !same.contains(&value)) {
                        return Err(e.wrong(format!("`{}` is not supported", name)));
                    }
                }
            }
        }
        if is_gone || opacity == 0.0 {
            return Ok(());
        }
        let is_group = matches!(e.name.as_str(), "g" | "svg");
        if is_group {
            let one = opacity < 1.0;
            if one {
                self.push(e, &[8, whole(opacity * 255.0)])?;
            }
            for c in &e.children {
                if c.name == "svg" {
                    return Err(c.wrong("a `<svg>` in another one is not supported"));
                }
                self.element(c, &state)?;
            }
            if one {
                self.push(e, &[9])?;
            }
            return Ok(());
        }
        let Some(steps) = shape(e)? else {
            let more = if matches!(e.name.as_str(), "style" | "text" | "image" | "use") { "" } else { "; there are `path`, `rect`, `circle`, `ellipse`, `line`, `polyline`, `polygon` and `g`" };
            return Err(e.wrong(format!("`<{}>` is not supported{}", e.name, more)));
        };
        if let Some(c) = e.children.iter().find(|c| !is_silent(&c.name)) {
            return Err(c.wrong(format!("`<{}>` in a `<{}>` is not supported", c.name, e.name)));
        }
        if steps.is_empty() {
            return Ok(());
        }
        let given = |p: Paint, share: f64| match p {
            Paint::Text(alpha) => match state.color {
                Some(c) => faded(c, share * alpha as f64 / 255.0),
                None => Some([1, whole(alpha as f64 * share)]).filter(|c| c[1] > 0),
            },
            Paint::Color(c) => faded(c, share),
            Paint::Nothing => None,
        };
        let has_both = given(state.fill, 1.0).is_some() && given(state.stroke, 1.0).is_some() && opacity < 1.0;
        let own = if has_both { 1.0 } else { opacity };
        let fill = given(state.fill, state.fill_opacity * own);
        // The pen is a circle that the matrix makes larger and bends. What it bends is kept apart
        // from how large it is, so that no number gets too small.
        let [a, b, c, d, ..] = state.matrix.0;
        let larger = (a * d - b * c).abs().sqrt();
        let stroke = given(state.stroke, state.stroke_opacity * own).filter(|_| whole(state.width * larger) > 0);
        if fill.is_none() && stroke.is_none() {
            return Ok(());
        }
        self.has_color |= [&fill, &stroke].into_iter().flatten().any(|c| c[0] == 0);
        if has_both {
            self.push(e, &[8, whole(opacity * 255.0)])?;
        }
        for s in &steps {
            let mut out = [s.kind, 0, 0, 0, 0, 0, 0];
            for (i, p) in s.points().iter().enumerate() {
                let p = state.matrix.of(*p);
                if !(p[0].abs() < 1e12 && p[1].abs() < 1e12) {
                    return Err(e.wrong(format!("a place in `<{}>` is too far away", e.name)));
                }
                out[1 + i * 2] = whole(p[0]);
                out[2 + i * 2] = whole(p[1]);
            }
            self.push(e, &out[..1 + s.points().len() * 2])?;
        }
        if let Some([kind, c]) = fill {
            self.push(e, &[5, i64::from(state.is_even_odd), kind, c])?;
        }
        if let Some([kind, c]) = stroke {
            let bend = |x: f64| whole(x / larger * PARTS);
            let width = state.width * larger;
            if width > 1e12 || [a, b, c_of(&state.matrix), d].iter().any(|x| (x / larger).abs() > 1e6) {
                return Err(e.wrong(format!("the line of `<{}>` is too thick", e.name)));
            }
            self.push(e, &[6, whole(width), state.cap, state.join, whole(state.miter * PARTS), bend(a), bend(b), bend(c_of(&state.matrix)), bend(d), kind, c])?;
        }
        self.push(e, &[7])?;
        if has_both {
            self.push(e, &[9])?;
        }
        Ok(())
    }

    fn push(&mut self, e: &Element, numbers: &[i64]) -> Result<(), Wrong> {
        self.numbers.extend(numbers);
        if self.numbers.len() > MOST_NUMBERS {
            return Err(e.wrong("there is too much in it for an icon; show it as an `image`"));
        }
        Ok(())
    }
}

fn c_of(m: &Matrix) -> f64 {
    m.0[2]
}

/// `color` with this much of it, or nothing if that cannot be seen.
fn faded(color: i64, share: f64) -> Option<[i64; 2]> {
    let alpha = whole((color & 255) as f64 * share);
    (alpha > 0).then_some([0, color >> 8 << 8 | alpha])
}

fn one_number(text: &str) -> Option<f64> {
    let mut n = Numbers { text };
    let x = n.next()?;
    matches!(n.text, "" | "px").then_some(x)
}

/// `0.5` or `50%`, between 0 and 1.
fn share(text: &str) -> Option<f64> {
    let mut n = Numbers { text };
    let x = n.next()?;
    Some(match n.text { "" => x, "%" => x / 100.0, _ => return None }.clamp(0.0, 1.0))
}

fn paint(text: &str) -> Result<Paint, String> {
    if text == "none" {
        return Ok(Paint::Nothing);
    }
    if text.starts_with("url(") {
        return Err("a gradient or a pattern is not supported".to_string());
    }
    let (is_text, c) = super::style::paint(text)?;
    Ok(if is_text { Paint::Text(c) } else if c & 255 == 0 { Paint::Nothing } else { Paint::Color(c) })
}

// --- shapes -------------------------------------------------------------------

/// A step of a path, with up to three places.
struct Step {
    kind: i64,
    places: [[f64; 2]; 3],
}

impl Step {
    fn points(&self) -> &[[f64; 2]] {
        &self.places[..match self.kind { 1 | 2 => 1, 3 => 3, _ => 0 }]
    }
}

fn go(p: [f64; 2]) -> Step {
    Step { kind: 1, places: [p; 3] }
}

fn line(p: [f64; 2]) -> Step {
    Step { kind: 2, places: [p; 3] }
}

fn curve(a: [f64; 2], b: [f64; 2], p: [f64; 2]) -> Step {
    Step { kind: 3, places: [a, b, p] }
}

fn back() -> Step {
    Step { kind: 4, places: [[0.0; 2]; 3] }
}

/// The path of a shape, or `None` for what is none.
fn shape(e: &Element) -> Result<Option<Vec<Step>>, Wrong> {
    let get = |name: &str| length(e, name).map(|x| x.unwrap_or(0.0));
    let radius = |name: &str| -> Result<Option<f64>, Wrong> {
        if e.get(name) == Some("auto") {
            return Ok(None);
        }
        match length(e, name)? {
            Some(r) if r < 0.0 => Err(e.wrong(format!("`{}` is less than 0", name))),
            r => Ok(r),
        }
    };
    let mut out = Vec::new();
    match e.name.as_str() {
        "path" => {
            if let Some(d) = e.get("d").filter(|d| *d != "none") {
                path(d, &mut out).map_err(|m| e.wrong(m))?;
            }
        }
        "rect" => {
            let (x, y, w, h) = (get("x")?, get("y")?, get("width")?, get("height")?);
            if w < 0.0 || h < 0.0 {
                return Err(e.wrong("a `<rect>` is smaller than 0"));
            }
            let (rx, ry) = (radius("rx")?, radius("ry")?);
            let (rx, ry) = (rx.or(ry).unwrap_or(0.0).min(w / 2.0), ry.or(rx).unwrap_or(0.0).min(h / 2.0));
            if w > 0.0 && h > 0.0 {
                let (r, b) = (x + w, y + h);
                if rx > 0.0 && ry > 0.0 {
                    let corner = |out: &mut Vec<Step>, from: [f64; 2], to: [f64; 2]| arc(from, [rx, ry], 0.0, false, true, to, out);
                    out.extend([go([x + rx, y]), line([r - rx, y])]);
                    corner(&mut out, [r - rx, y], [r, y + ry]);
                    out.push(line([r, b - ry]));
                    corner(&mut out, [r, b - ry], [r - rx, b]);
                    out.push(line([x + rx, b]));
                    corner(&mut out, [x + rx, b], [x, b - ry]);
                    out.push(line([x, y + ry]));
                    corner(&mut out, [x, y + ry], [x + rx, y]);
                } else {
                    out.extend([go([x, y]), line([r, y]), line([r, b]), line([x, b])]);
                }
                out.push(back());
            }
        }
        "circle" | "ellipse" => {
            let (x, y) = (get("cx")?, get("cy")?);
            let (rx, ry) = if e.name == "circle" { (radius("r")?, None) } else { (radius("rx")?, radius("ry")?) };
            let (rx, ry) = (rx.or(ry).unwrap_or(0.0), ry.or(rx).unwrap_or(0.0));
            if rx > 0.0 && ry > 0.0 {
                let (right, left) = ([x + rx, y], [x - rx, y]);
                out.push(go(right));
                arc(right, [rx, ry], 0.0, false, true, left, &mut out);
                arc(left, [rx, ry], 0.0, false, true, right, &mut out);
                out.push(back());
            }
        }
        "line" => out.extend([go([get("x1")?, get("y1")?]), line([get("x2")?, get("y2")?])]),
        "polyline" | "polygon" => {
            let text = e.get("points").unwrap_or_default();
            let v = all_numbers(text).filter(|v| v.len() % 2 == 0).ok_or_else(|| e.wrong(format!("`points` of `<{}>` has to be pairs of numbers", e.name)))?;
            out.extend(v.chunks(2).enumerate().map(|(i, p)| if i == 0 { go([p[0], p[1]]) } else { line([p[0], p[1]]) }));
            if e.name == "polygon" && !out.is_empty() {
                out.push(back());
            }
        }
        _ => return Ok(None),
    }
    Ok(Some(out))
}

/// The `d` of a path.
fn path(text: &str, out: &mut Vec<Step>) -> Result<(), String> {
    let mut n = Numbers { text };
    let (mut at, mut start) = ([0.0, 0.0], [0.0, 0.0]);
    // The last handle, for `S` (true) and `T`.
    let mut handle: Option<(bool, [f64; 2])> = None;
    let mut command = ' ';
    loop {
        n.skip();
        let Some(c) = n.text.chars().next() else { return Ok(()) };
        if c.is_ascii_alphabetic() {
            command = c;
            n.text = &n.text[1..];
            if out.is_empty() && !matches!(c, 'M' | 'm') {
                return Err(format!("a path begins with `M`, not with `{}`", c));
            }
        } else if matches!(command, ' ' | 'Z' | 'z') {
            return Err(format!("a path cannot go on with `{}`", n.text.chars().take(12).collect::<String>()));
        }
        // A step can make a few more, but no path of a file of 1 MB makes too many for `push`.
        let is_relative = command.is_ascii_lowercase();
        let from = if is_relative { at } else { [0.0, 0.0] };
        let missing = || format!("`{}` in a path needs more numbers", command);
        let mut place = || -> Result<[f64; 2], String> { Ok([from[0] + n.next().ok_or_else(missing)?, from[1] + n.next().ok_or_else(missing)?]) };
        let mirrored = |is_cubic: bool| match handle {
            Some((k, h)) if k == is_cubic => [2.0 * at[0] - h[0], 2.0 * at[1] - h[1]],
            _ => at,
        };
        let quadratic = |h: [f64; 2], to: [f64; 2]| {
            let near = |p: [f64; 2]| [p[0] + (h[0] - p[0]) * 2.0 / 3.0, p[1] + (h[1] - p[1]) * 2.0 / 3.0];
            curve(near(at), near(to), to)
        };
        let mut next = None;
        match command.to_ascii_uppercase() {
            'M' => {
                at = place()?;
                start = at;
                out.push(go(at));
                // More places behind the first are lines.
                command = if is_relative { 'l' } else { 'L' };
            }
            'L' => {
                at = place()?;
                out.push(line(at));
            }
            'H' => {
                at[0] = from[0] + n.next().ok_or_else(missing)?;
                out.push(line(at));
            }
            'V' => {
                at[1] = from[1] + n.next().ok_or_else(missing)?;
                out.push(line(at));
            }
            'C' => {
                let (a, b, to) = (place()?, place()?, place()?);
                out.push(curve(a, b, to));
                (at, next) = (to, Some((true, b)));
            }
            'S' => {
                let a = mirrored(true);
                let (b, to) = (place()?, place()?);
                out.push(curve(a, b, to));
                (at, next) = (to, Some((true, b)));
            }
            'Q' => {
                let (h, to) = (place()?, place()?);
                out.push(quadratic(h, to));
                (at, next) = (to, Some((false, h)));
            }
            'T' => {
                let h = mirrored(false);
                let to = place()?;
                out.push(quadratic(h, to));
                (at, next) = (to, Some((false, h)));
            }
            'A' => {
                let r = [n.next().ok_or_else(missing)?.abs(), n.next().ok_or_else(missing)?.abs()];
                let turn = n.next().ok_or_else(missing)?;
                let (is_large, is_clockwise) = (n.flag().ok_or_else(missing)?, n.flag().ok_or_else(missing)?);
                let to = [from[0] + n.next().ok_or_else(missing)?, from[1] + n.next().ok_or_else(missing)?];
                arc(at, r, turn, is_large, is_clockwise, to, out);
                at = to;
            }
            'Z' => {
                at = start;
                out.push(back());
            }
            _ => return Err(format!("`{}` is no command of a path", command)),
        }
        handle = next;
    }
}

/// An arc of an ellipse as curves, each for at most a quarter of it: from its ends to its middle
/// as in appendix B.2.4 of SVG 2.
fn arc(from: [f64; 2], radius: [f64; 2], turn: f64, is_large: bool, is_clockwise: bool, to: [f64; 2], out: &mut Vec<Step>) {
    if from == to {
        return;
    }
    let [mut rx, mut ry] = radius;
    if rx == 0.0 || ry == 0.0 {
        out.push(line(to));
        return;
    }
    let (sin, cos) = turn.to_radians().sin_cos();
    let (dx, dy) = ((from[0] - to[0]) / 2.0, (from[1] - to[1]) / 2.0);
    let (x, y) = (cos * dx + sin * dy, cos * dy - sin * dx);
    // One that is too small to reach gets as large as it has to be.
    let short = (x / rx).powi(2) + (y / ry).powi(2);
    if short > 1.0 {
        rx *= short.sqrt();
        ry *= short.sqrt();
    }
    let (p, q) = ((rx * y).powi(2), (ry * x).powi(2));
    let k = (((rx * ry).powi(2) - p - q) / (p + q)).max(0.0).sqrt() * if is_large == is_clockwise { -1.0 } else { 1.0 };
    let (cx, cy) = (k * rx * y / ry, -k * ry * x / rx);
    let middle = [cos * cx - sin * cy + (from[0] + to[0]) / 2.0, sin * cx + cos * cy + (from[1] + to[1]) / 2.0];
    let first = ((y - cy) / ry).atan2((x - cx) / rx);
    let last = ((-y - cy) / ry).atan2((-x - cx) / rx);
    let mut way = last - first;
    if is_clockwise && way < 0.0 {
        way += std::f64::consts::TAU;
    } else if !is_clockwise && way > 0.0 {
        way -= std::f64::consts::TAU;
    }
    if !way.is_finite() {
        out.push(line(to));
        return;
    }
    // A quarter is one curve, also when it comes out a little longer.
    let count = ((way.abs() / std::f64::consts::FRAC_PI_2 - 1e-6).ceil() as usize).clamp(1, 4);
    let each = way / count as f64;
    let reach = 4.0 / 3.0 * (each / 4.0).tan();
    let on = |a: f64, b: f64| [middle[0] + cos * rx * a - sin * ry * b, middle[1] + sin * rx * a + cos * ry * b];
    for i in 0..count {
        let (s1, c1) = (first + each * i as f64).sin_cos();
        let (s2, c2) = (first + each * (i + 1) as f64).sin_cos();
        let end = if i + 1 == count { to } else { on(c2, s2) };
        out.push(curve(on(c1 - reach * s1, s1 + reach * c1), on(c2 + reach * s2, s2 - reach * c2), end));
    }
}

/// All icons of a program as one text of numbers: how many there are, and each with how many it has.
pub fn text(icons: &[Vec<i64>]) -> String {
    let mut out = icons.len().to_string();
    for icon in icons {
        for n in std::iter::once(&(icon.len() as i64)).chain(icon) {
            out.push(' ');
            out.push_str(&n.to_string());
        }
    }
    out
}

/// A number as SVG and CSS have it, without the 0 before its point.
fn short(x: f64) -> String {
    let s = ((x * 1000.0).round() / 1000.0).to_string();
    s.strip_prefix("0.").map(|r| format!(".{}", r)).or_else(|| s.strip_prefix("-0.").map(|r| format!("-.{}", r))).unwrap_or(s)
}

/// The numbers of an icon as SVG again, for a page: its `viewBox`, and what is in it. All shapes are paths there.
pub fn page(icon: &[i64]) -> (String, String) {
    let at = |i: usize| icon.get(i).copied().unwrap_or(0);
    // To hundredths, on a side of 24.
    let unit = |x: f64| (x / 10.0).round() / 100.0;
    let share = |name: &str, x: i64| if x >= 255 { String::new() } else { format!(" {}=\"{}\"", name, short(x as f64 / 255.0)) };
    let color = |i: usize| if at(i) == 0 { (format!("#{:06x}", at(i + 1) >> 8 & 0xffffff), at(i + 1) & 255) } else { ("currentColor".to_string(), at(i + 1)) };
    let mut path: Vec<(char, Vec<[f64; 2]>)> = Vec::new();
    let data = |path: &[(char, Vec<[f64; 2]>)], to: &dyn Fn([f64; 2]) -> [f64; 2]| -> String {
        path.iter().map(|(c, all)| format!("{}{}", c, all.iter().map(|p| { let [x, y] = to(*p); format!("{} {}", short(unit(x)), short(unit(y))) }).collect::<Vec<_>>().join(" "))).collect()
    };
    let mut out = String::new();
    let mut i = 3;
    while i < icon.len() {
        let points = |count: usize| (0..count).map(|k| [at(i + 1 + 2 * k) as f64, at(i + 2 + 2 * k) as f64]).collect::<Vec<_>>();
        i += match at(i) {
            kind @ 1..=4 => {
                let count = [1, 1, 3, 0][kind as usize - 1];
                path.push((['M', 'L', 'C', 'Z'][kind as usize - 1], points(count)));
                1 + 2 * count
            }
            5 => {
                let (c, alpha) = color(i + 2);
                let rule = if at(i + 1) == 1 { " fill-rule=\"evenodd\"" } else { "" };
                out += &format!("<path d=\"{}\" fill=\"{}\"{}{}/>", data(&path, &|p| p), c, share("fill-opacity", alpha), rule);
                4
            }
            6 => {
                let (paint, alpha) = color(i + 9);
                let [a, b, c, d]: [f64; 4] = std::array::from_fn(|k| at(i + 5 + k) as f64 / PARTS);
                let whole = a * d - b * c;
                // What bends the pen would bend the line as well, so that goes the other way first.
                let is_bent = [a, b, c, d] != [1.0, 0.0, 0.0, 1.0] && whole != 0.0;
                let line = if is_bent { data(&path, &|[x, y]| [(d * x - c * y) / whole, (a * y - b * x) / whole]) } else { data(&path, &|p| p) };
                let bend = if is_bent { format!(" transform=\"matrix({} {} {} {} 0 0)\"", short(a), short(b), short(c), short(d)) } else { String::new() };
                let cap = ["", " stroke-linecap=\"round\"", " stroke-linecap=\"square\""][at(i + 2).clamp(0, 2) as usize];
                let join = match at(i + 3) { 0 => format!(" stroke-miterlimit=\"{}\"", short(at(i + 4) as f64 / PARTS)), 1 => " stroke-linejoin=\"round\"".to_string(), _ => " stroke-linejoin=\"bevel\"".to_string() };
                out += &format!("<path d=\"{}\" fill=\"none\" stroke=\"{}\"{} stroke-width=\"{}\"{}{}{}/>", line, paint, share("stroke-opacity", alpha), short(unit(at(i + 1) as f64)), cap, join, bend);
                11
            }
            7 => { path.clear(); 1 }
            8 => { out += &format!("<g opacity=\"{}\">", short(at(i + 1) as f64 / 255.0)); 2 }
            _ => { out += "</g>"; 1 }
        };
    }
    (format!("0 0 {} {}", short(unit(at(0) as f64)), short(unit(at(1) as f64))), out)
}

/// One that the compiler has.
pub fn built_in(name: &str) -> Option<Vec<i64>> {
    let (_, d) = super::icons::ICONS.iter().find(|(n, _)| *n == name)?;
    drawn(d).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(inside: &str) -> Vec<i64> {
        read(&format!("<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 24 24\">{}</svg>", inside)).unwrap()[2..].to_vec()
    }

    fn wrong(text: &str) -> (usize, String) {
        let w = read(text).unwrap_err();
        (w.line, w.msg)
    }

    #[test]
    fn commands_of_a_path() {
        // Each one absolute and relative, with and without spaces.
        assert_eq!(of("<path d=\"M1 2L3 4H5V6Z\"/>"), of("<path d='m1,2 2 2h2v2z'/>"));
        assert_eq!(of("<path d=\"M1 2C1 3 2 4 3 4S5 5 6 6\"/>"), of("<path d='M1 2c0 1 1 2 2 2s2 1 3 2'/>"));
        assert_eq!(of("<path d=\"M0 0Q3 0 3 3T6 6\"/>"), of("<path d='m0 0q3 0 3 3t3 3'/>"));
        assert_eq!(of("<path d=\"M0 0Q3 0 3 3\"/>")[1..], [1, 0, 0, 3, 2000, 0, 3000, 1000, 3000, 3000, 5, 0, 1, 255, 7]);
        // `1.5.5` and `1-1` are two numbers each, and flags need no space behind them.
        assert_eq!(of("<path d=\"M1.5.5l1-1a1 1 0 0110 0\"/>"), of("<path d='M1.5 0.5 l1 -1 a1 1 0 0 1 10 0'/>"));
        assert_eq!(of("<path d=\"M1e1 1\"/>")[..4], [0, 1, 10000, 1000]);
        // Behind a `z` it goes on from where that part began.
        assert_eq!(of("<path d=\"M1 1h2v2zl1 1\"/>")[1..], [1, 1000, 1000, 2, 3000, 1000, 2, 3000, 3000, 4, 2, 2000, 2000, 5, 0, 1, 255, 7]);
    }

    #[test]
    fn a_page_gets_svg_again() {
        let (size, inside) = page(&drawn("M4.5 12.5l5 5L19.5 7z").unwrap());
        assert_eq!(size, "0 0 24 24");
        assert_eq!(inside, "<path d=\"M4.5 12.5L9.5 17.5L19.5 7Z\" fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\"/>");
        // The same numbers come out of it, also with a pen that is bent, and with colors.
        for inside in ["<g transform=\"scale(1 2)\"><path d=\"M2 2L6 4\" stroke=\"#ff000080\" fill=\"none\"/></g>", "<g opacity=\"0.4\"><circle cx=\"5\" cy=\"5\" r=\"2\"/><rect width=\"4\" height=\"4\" fill-rule=\"evenodd\" fill=\"blue\"/></g>"] {
            let icon = read(&format!("<svg viewBox=\"0 0 24 24\">{}</svg>", inside)).unwrap();
            let (size, inside) = page(&icon);
            let again = read(&format!("<svg viewBox=\"{}\">{}</svg>", size, inside)).unwrap();
            assert_eq!(icon.len(), again.len(), "{}", inside);
            assert!(icon.iter().zip(&again).all(|(a, b)| (a - b).abs() <= 12), "{}: {:?} {:?}", inside, icon, again);
        }
    }

    #[test]
    fn arcs_are_curves() {
        // A quarter of a circle, with the handles that are usual for it.
        assert_eq!(of("<path d=\"M10 0A10 10 0 0 1 0 10\"/>")[1..11], [1, 10000, 0, 3, 10000, 5523, 5523, 10000, 0, 10000]);
        // A half has two, and one that is too small is made larger.
        assert_eq!(of("<path d=\"M0 0a5 5 0 0 1 10 0\"/>"), of("<path d=\"M0 0a1 1 0 0 1 10 0\"/>"));
        let half = of("<path d=\"M0 0a5 5 0 0 1 10 0\"/>");
        assert_eq!((half[4], half[9], half[10], half[11]), (3, 5000, -5000, 3));
        // The long way round is three quarters.
        assert_eq!(of("<path d=\"M10 0A10 10 0 1 0 0 10\"/>").iter().filter(|n| **n == 3).count(), 3);
        // Without a radius it is a line, and to the same place nothing.
        assert_eq!(of("<path d=\"M0 0A0 5 0 0 1 1 1\"/>"), of("<path d=\"M0 0L1 1\"/>"));
        assert_eq!(of("<path d=\"M1 1A5 5 0 0 1 1 1h1\"/>"), of("<path d=\"M1 1h1\"/>"));
        // An ellipse that is turned by 90 degrees is one with the radii the other way round.
        assert_eq!(of("<path d=\"M0 0A6 3 90 0 1 6 0\"/>"), of("<path d=\"M0 0A3 6 0 0 1 6 0\"/>"));
    }

    #[test]
    fn shapes() {
        assert_eq!(of("<rect x=\"1\" y=\"2\" width=\"3\" height=\"4\"/>"), of("<path d=\"M1 2H4V6H1Z\"/>"));
        assert_eq!(of("<rect width=\"4\" height=\"8\" rx=\"9\"/>"), of("<path d=\"M2 0L2 0A2 4 0 0 1 4 4L4 4A2 4 0 0 1 2 8L2 8A2 4 0 0 1 0 4L0 4A2 4 0 0 1 2 0Z\"/>"));
        assert_eq!(of("<circle cx=\"5\" cy=\"5\" r=\"2\"/>"), of("<ellipse cx=\"5\" cy=\"5\" rx=\"2\" ry=\"2\"/>"));
        assert_eq!(of("<polygon points=\"0,0 1,0 1,1\"/>"), of("<path d=\"M0 0L1 0L1 1Z\"/>"));
        assert_eq!(of("<polyline points=\"0 0 1 0\"/>"), of("<line x2=\"1\"/>"));
        assert_eq!(of("<rect width=\"0\" height=\"4\"/><circle r=\"0\"/><path/><polygon/>"), [0]);
    }

    #[test]
    fn colors_and_lines() {
        let paints = |inside: &str| of(inside)[4..].to_vec();
        // What says no color has that of the text.
        assert_eq!(paints("<path d=\"M0 0\"/>"), [5, 0, 1, 255, 7]);
        assert_eq!(paints("<path d=\"M0 0\" fill=\"currentColor\" fill-rule=\"evenodd\" fill-opacity=\"50%\"/>"), [5, 1, 1, 128, 7]);
        assert_eq!(paints("<g fill=\"red\"><path d=\"M0 0\" style=\"fill:#00f; opacity:.5\"/></g>"), [5, 0, 0, 0x0000ff80, 7]);
        assert_eq!(of("<path d=\"M0 0\" fill=\"#f00\"/>")[0], 1);
        assert_eq!(paints("<g color=\"#010203\"><path d=\"M0 0\"/></g>"), [5, 0, 0, 0x010203ff, 7]);
        assert_eq!(of("<path d=\"M0 0\" fill=\"none\"/><path d=\"M0 0\" display=\"none\"/><g opacity=\"0\"><path d=\"M0 0\"/></g>"), [0]);
        let line = "fill=\"none\" stroke=\"currentColor\" stroke-width=\"2\"";
        assert_eq!(paints(&format!("<path d=\"M0 0\" {} stroke-linecap=\"round\" stroke-linejoin=\"bevel\"/>", line)), [6, 2000, 1, 2, 4000, 1000, 0, 0, 1000, 1, 255, 7]);
        // The width grows with the picture, and what bends the pen stays apart from it.
        assert_eq!(paints(&format!("<path d=\"M0 0\" transform=\"scale(4 1)\" {}/>", line)), [6, 4000, 0, 0, 4000, 2000, 0, 0, 500, 1, 255, 7]);
        // One that is filled and has a line is one picture before anything shines through.
        assert_eq!(of("<path d=\"M0 0\" stroke=\"red\" opacity=\"0.5\"/>")[1..], [8, 128, 1, 0, 0, 5, 0, 1, 255, 6, 1000, 0, 0, 4000, 1000, 0, 0, 1000, 0, 0xff0000ff, 7, 9]);
    }

    #[test]
    fn places_of_a_picture() {
        let first = |attributes: &str, inside: &str| read(&format!("<svg {}>{}</svg>", attributes, inside)).unwrap()[..6].to_vec();
        // The longer side is always as long, wherever it begins.
        assert_eq!(first("viewBox=\"-10 -10 20 10\"", "<path d=\"M0 0h1\"/>"), [24000, 12000, 0, 1, 12000, 12000]);
        assert_eq!(first("width=\"48\" height=\"48px\"", "<path d=\"M2 4\"/>"), [24000, 24000, 0, 1, 1000, 2000]);
        assert_eq!(of("<g transform=\"translate(1 2) scale(2)\"><path d=\"M1 1\" transform=\"rotate(90)\"/></g>")[1..4], [1, -1000, 4000]);
        assert_eq!(of("<path d=\"M1 1\" transform=\"rotate(180 2 2)\"/>")[1..4], [1, 3000, 3000]);
        assert_eq!(of("<path d=\"M1 1\" transform=\"matrix(1 0 0 1 5 6), skewX(45)\"/>")[1..4], [1, 7000, 7000]);
    }

    #[test]
    fn what_editors_write_around_it() {
        let text = "\u{feff}<?xml version=\"1.0\"?>\n<!DOCTYPE svg PUBLIC \"-//W3C//DTD SVG 1.1//EN\" \"x\">\n<!-- a > b -->\n<svg:svg xmlns:svg=\"s\" viewBox=\"0 0 24 24\" p-id=\"3\"><title>A &amp; B</title>\
            <sodipodi:namedview><inkscape:grid/>text</sodipodi:namedview><defs><linearGradient id=\"a\"/></defs><metadata><![CDATA[x]]></metadata>\
            <svg:path class=\"a\" style=\"font-size:1px;-inkscape-stroke:none;stroke-dasharray:none\" d=\"&#77;1 1\"/></svg:svg>\n";
        assert_eq!(read(text).unwrap()[2..], of("<path d=\"M1 1\"/>"));
    }

    #[test]
    fn what_is_not_supported_is_said() {
        for (inside, want) in [
            ("<path d=\"M0 0\" fill=\"url(#a)\"/>", "`fill`: a gradient or a pattern is not supported"),
            ("<text x=\"1\">a</text>", "there is text in it, which is not supported"),
            ("<text x=\"1\"/>", "`<text>` is not supported"),
            ("<image href=\"a.png\"/>", "`<image>` is not supported"),
            ("<use href=\"#a\"/>", "`<use>` is not supported"),
            ("<style>.a { fill: red }</style>", "there is text in it, which is not supported"),
            ("<defs><style/></defs>", "`<style>` is not supported; colors stand at the shapes"),
            ("<g filter=\"url(#a)\"/>", "`filter` is not supported"),
            ("<g style=\"mask: url(#a)\"/>", "`mask` is not supported"),
            ("<g clip-path=\"url(#a)\"/>", "`clip-path` is not supported"),
            ("<path stroke-dasharray=\"1 2\"/>", "`stroke-dasharray` is not supported"),
            ("<path d=\"M0 0\"><animate/></path>", "`<animate>` in a `<path>` is not supported"),
            ("<svg/>", "a `<svg>` in another one is not supported"),
            ("<path d=\"L0 0\"/>", "a path begins with `M`, not with `L`"),
            ("<path d=\"M0\"/>", "`M` in a path needs more numbers"),
            ("<path d=\"M0 0 X\"/>", "`X` is no command of a path"),
            ("<path d=\"M0 0z 1 1\"/>", "a path cannot go on with `1 1`"),
            ("<path d=\"M0 0é\"/>", "`L` in a path needs more numbers"),
            ("<path d=\"M1e999 0\"/>", "`M` in a path needs more numbers"),
            ("<path d=\"M1e300 0\"/>", "a place in `<path>` is too far away"),
            ("<path d=\"M0 0\" fill=\"reed\"/>", "`fill`: `reed` is no color that is supported"),
            ("<rect width=\"50%\" height=\"1\"/>", "`width` of `<rect>` is in `%`; only plain numbers are supported"),
            ("<rect width=\"-1\" height=\"1\"/>", "a `<rect>` is smaller than 0"),
            ("<circle r=\"-1\"/>", "`r` is less than 0"),
            ("<polygon points=\"1 2 3\"/>", "`points` of `<polygon>` has to be pairs of numbers"),
            ("<g transform=\"turn(1)\"/>", "`transform` cannot be `turn(1)`"),
            ("<path stroke-linecap=\"flat\"/>", "`stroke-linecap` cannot be `flat`"),
        ] {
            assert!(wrong(&format!("<svg viewBox=\"0 0 24 24\">\n{}</svg>", inside)).1.starts_with(want), "{}: {:?}", inside, wrong(&format!("<svg viewBox=\"0 0 24 24\">\n{}</svg>", inside)));
        }
        assert_eq!(wrong("<svg viewBox=\"0 0 24 24\">\n\n<g>\n<use/></g></svg>").0, 4);
    }

    #[test]
    fn broken_files() {
        for (text, want) in [
            ("", "there is no `<svg>` in it"),
            ("PNG", "there is no `<svg>` in it"),
            ("<html></html>", "it begins with `<html>`, not with `<svg>`"),
            ("<svg", "a name is missing"),
            ("<svg viewBox", "`viewBox` has no value"),
            ("<svg viewBox=0>", "the value of `viewBox` is not in quotes"),
            ("<svg viewBox=\"0 0 24 24>", "a `\"` is missing"),
            ("<svg viewBox=\"0 0 24 24\">", "`<svg>` has no end"),
            ("<svg viewBox=\"0 0 24 24\"><g></svg>", "`</svg>` ends `<g>` from line 1"),
            ("</svg>", "`</svg>` has no beginning"),
            ("<svg/>", "the `<svg>` has no `viewBox`"),
            ("<svg viewBox=\"0 0 24\"/>", "`viewBox` takes four numbers, not `0 0 24`"),
            ("<svg viewBox=\"0 0 0 24\"/>", "it cannot be 0 x 24 large"),
            ("<svg viewBox=\"0 0 -1 24\"/>", "it cannot be -1 x 24 large"),
            ("<svg viewBox=\"0 0 1 1e8\"/>", "it cannot be 1 x 100000000 large"),
            ("<svg viewBox=\"0 0 1 1\" preserveAspectRatio=\"none\"/>", "`preserveAspectRatio` is not supported"),
            ("<svg viewBox=\"&bad;\"/>", "`viewBox` has a `&` in it that means nothing"),
            ("<svg a=\"1\" a=\"2\"/>", "`a` is there twice"),
            ("<svg viewBox=\"0 0 1 1\"/><svg/>", "something is behind the end of the `<svg>`"),
            ("<!DOCTYPE svg [<!ENTITY a \"b\">]><svg/>", "a `<!DOCTYPE>` with definitions is not supported"),
            ("<!-- <svg/>", "a `-->` is missing"),
        ] {
            assert!(wrong(text).1.starts_with(want), "{}: {:?}", text, wrong(text));
        }
        let deep = format!("<svg viewBox=\"0 0 1 1\">{}", "<g>".repeat(100_000));
        assert_eq!(wrong(&deep).1, "more than 64 elements are in each other");
        let large = format!("<svg viewBox=\"0 0 24 24\"><path d=\"M0 0{}\"/></svg>", "h1".repeat(100_000));
        assert_eq!(wrong(&large).1, "there is too much in it for an icon; show it as an `image`");
        assert_eq!(wrong(&" ".repeat(MOST_BYTES + 1)).1, "it is larger than 1024 KB");
        // Whatever is cut off or changed, it is read or is an error.
        let whole = "<?xml?><svg viewBox=\"0 0 24 24\" fill=\"none\"><g transform=\"rotate(45 1 2)\"><path d=\"M1.5.5a1 1 0 0110 0S1-1 2é 3z\" style=\"stroke:#f00;opacity:50%\"/></g><rect rx=\"1\"/></svg>";
        for i in (0..whole.len()).filter(|i| whole.is_char_boundary(*i)) {
            let _ = read(&whole[..i]);
            let _ = read(&whole[i..]);
            for other in ["<", ">", "\"", "/", "&", "-", "e9", "é", "0", "(", "%"] {
                let _ = read(&format!("{}{}{}", &whole[..i], other, &whole[i..]));
            }
        }
    }

    #[test]
    fn each_built_in_icon_is_drawn_inside() {
        let mut names: Vec<&str> = Vec::new();
        for (name, d) in super::super::icons::ICONS {
            let n = drawn(d).unwrap_or_else(|w| panic!("{}: {}", name, w.msg));
            assert_eq!((n[0], n[1], n[2]), (24000, 24000, 0), "{}", name);
            let mut at = 3;
            while n[at] <= 4 {
                let count = [0, 2, 2, 6, 0][n[at] as usize];
                // The pen is as wide as 1 on each side.
                assert!(n[at + 1..at + 1 + count].iter().all(|x| (1000..=23000).contains(x)), "{} leaves its picture: {:?}", name, &n[at..at + 1 + count]);
                at += 1 + count;
            }
            assert!(!names.contains(name), "{} is there twice", name);
            names.push(name);
        }
        assert!(built_in("trash").is_some() && built_in("no-such-icon").is_none());
    }
}
