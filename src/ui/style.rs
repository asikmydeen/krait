//! What the classes of an element come to: for each combination of states and of widths of the window or
//! of what is around it that makes a difference, a row of properties with numbers. `std/ui/style.snru` reads
//! them with the same numbers (`Property`). No CSS is left when a program runs.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::css::{self, closing, split, trim, Axis, Condition, Declaration, Rule, Sheet, Spot, Token};
use super::files::Files;
use super::fonts;

/// One property of a row: which it is, the kind of its value, and two numbers.
pub type Entry = [i64; 4];

// Kinds of lengths, as in `std/ui/layout.snru`, and two for the size of the window.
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
/// Pixels, and a part of `1rem`, which is as large as the user wants letters.
const OF_ROOT: i64 = 11;
/// What only comes out when the program runs, such as `max(1rem, env(safe-area-inset-left))`: so many of the next entries compute it,
/// each with what is there already. The last number is the part that is in percent.
const COMPUTED: i64 = 12;
// What these do: put a length on the others, or add it to the last one. Behind that is which one it is, as `Sum::terms` has them.
const PUSH: i64 = 30;
const ADD: i64 = 40;
// And with the last two, or with the last one and a factor in 1/1000000.
const LARGER: i64 = 50;
const SMALLER: i64 = 51;
const TOGETHER: i64 = 52;
const SCALED: i64 = 53;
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
    pub const CONTAINER: i64 = 58; pub const CONTAINER_NAME: i64 = 59;
    pub const FONT_SIZE: i64 = 60; pub const LINE_HEIGHT: i64 = 61; pub const SPACING: i64 = 62;
    pub const WHITE_SPACE: i64 = 63; pub const COLOR: i64 = 64; pub const WEIGHT: i64 = 65; pub const ITALIC: i64 = 66;
    pub const TEXT_ALIGN: i64 = 67; pub const LINES: i64 = 68; pub const FAMILY: i64 = 69; pub const ELLIPSIS: i64 = 70;
    pub const CURSOR: i64 = 71; pub const INVISIBLE: i64 = 72;
    pub const NO_POINTER: i64 = 73; pub const SELECT: i64 = 74;
    pub const BACKGROUND_BLEND: i64 = 89; pub const BLEND: i64 = 91; pub const ISOLATES: i64 = 92;
    pub const BACKGROUND: i64 = 80; pub const BORDER_COLOR: i64 = 81; pub const RADIUS: i64 = 85;
    pub const OPACITY: i64 = 90;
    pub const OUTLINE: i64 = 93; pub const OUTLINE_COLOR: i64 = 94; pub const OUTLINE_OFFSET: i64 = 95;
    pub const SHADOW: i64 = 96; pub const SHADOW_BLUR: i64 = 97; pub const SHADOW_COLOR: i64 = 98; pub const NO_SHADOWS: i64 = 99;
    pub const LEVEL: i64 = 109;
    pub const GRADIENT: i64 = 100; pub const STOP: i64 = 101; pub const GRADIENT_AT: i64 = 102; pub const GRADIENT_SIZE: i64 = 104;
    pub const FIT: i64 = 106; pub const FIT_AT: i64 = 107;
    // Lists: one entry for the property, whose kind is 1, and then those for each move or filter.
    pub const TRANSLATE: i64 = 110; pub const ROTATE: i64 = 111; pub const SCALE: i64 = 112; pub const TRANSFORM: i64 = 113;
    pub const MOVE: i64 = 114; pub const MOVE_TO: i64 = 115; pub const ORIGIN: i64 = 117; pub const PERSPECTIVE: i64 = 119;
    pub const PERSPECTIVE_ORIGIN: i64 = 120; pub const KEEPS_DEPTH: i64 = 122; pub const HIDES_BACK: i64 = 123;
    pub const FILTER: i64 = 124; pub const BACKDROP: i64 = 125; pub const FUNCTION: i64 = 126; pub const FUNCTION_AT: i64 = 127;
    pub const FUNCTION_COLOR: i64 = 128; pub const REFRACTION: i64 = 129;
    // The parts of `transition` and `animation`, which are lists too. `std/ui/style.snru` puts them together,
    // since they can come from different rows.
    pub const CHANGES: i64 = 130; pub const CHANGE_TIME: i64 = 131; pub const CHANGE_EASE: i64 = 132; pub const CHANGE_DELAY: i64 = 133;
    pub const FRAMES: i64 = 134; pub const FRAMES_TIME: i64 = 135; pub const FRAMES_EASE: i64 = 136; pub const FRAMES_DELAY: i64 = 137;
    pub const FRAMES_COUNT: i64 = 138; pub const FRAMES_WAY: i64 = 139; pub const FRAMES_FILL: i64 = 140; pub const FRAMES_PAUSED: i64 = 141;
    pub const ITEM: i64 = 145; pub const EASE: i64 = 146; pub const EASE_MORE: i64 = 147; pub const POINT: i64 = 148;
    /// Two more numbers of the last `MOVE`, in 1/1000000000, where the kind says which is the first.
    pub const MOVE_MORE: i64 = 150; pub const ORIGIN_DEPTH: i64 = 151;
    /// One gradient of the list that `GRADIENT` starts, and the place of its last `STOP`, or of a hint after that.
    pub const GRADIENT_OF: i64 = 152; pub const STOP_AT: i64 = 153; pub const HINT: i64 = 154;
    /// The last `STOP` in OKLab, times 1,000,000, when it was said as light: what no screen has can still be on the way.
    pub const STOP_LIGHT: i64 = 155;
    /// Lists with one entry (or two, for x and y) for each picture of the background, after one for the property.
    pub const BACKGROUND_SIZE: i64 = 160; pub const BACKGROUND_SIZE_OF: i64 = 161; pub const BACKGROUND_AT: i64 = 163; pub const BACKGROUND_AT_OF: i64 = 164;
    pub const BACKGROUND_REPEAT: i64 = 166; pub const BACKGROUND_REPEAT_OF: i64 = 167;
    /// `clip-path`: the kind of the shape, and then the lengths that `std/ui/clip.snru` has for it.
    pub const CLIP: i64 = 170; pub const CLIP_LENGTH: i64 = 171;
    /// Only here: whether the line of a border (of four) or outline is `none`, whatever its width.
    pub const NO_BORDER: i64 = 200; pub const NO_OUTLINE: i64 = 204;
}

// Kinds of moves, as in `std/ui/style.snru`.
const MOVE_BY: i64 = 1;
const SCALE_BY: i64 = 2;
const TURN_X: i64 = 3;
const TURN: i64 = 6;
const SKEW_X: i64 = 7;
const SKEW: i64 = 9;
const DEPTH: i64 = 10;
const MATRIX: i64 = 11;
const DEEP_MATRIX: i64 = 12;
const DROP_SHADOW: i64 = 10;

// What `GRADIENT_OF` is, and the bits of its last number, as in `std/ui/style.snru`.
const LINEAR: i64 = 0;
const RADIAL: i64 = 1;
const CONIC: i64 = 2;
/// A file, by its number. Its `GRADIENT_SIZE` is that of the picture in it.
const PICTURE: i64 = 3;
// Kinds of the first `BACKGROUND_SIZE_OF`.
const COVER: i64 = 20;
const CONTAIN: i64 = 21;
// Kinds of `CLIP`, and of a radius in it that is no length.
const INSET: i64 = 1;
const ROUND: i64 = 2;
const OVAL: i64 = 3;
const POLYGON: i64 = 4;
const CLOSEST: i64 = 22;
const FARTHEST: i64 = 23;
const REPEATS: i64 = 1;
const CIRCLE: i64 = 2;
/// Times one of `SPACES`.
const SPACE: i64 = 4;
const SPACES: [&str; 4] = ["srgb", "oklab", "oklch", "hsl"];
/// Times one of `HUES`: which way round a hue goes.
const HUE: i64 = 16;
/// Of `mix-blend-mode`, as in `std/ui/style.snru`.
const BLENDS: [&str; 17] = [
    "normal", "multiply", "screen", "overlay", "darken", "lighten", "color-dodge", "color-burn", "hard-light", "soft-light", "difference", "exclusion", "hue", "saturation", "color", "luminosity", "plus-lighter",
];
const HUES: [&str; 4] = ["shorter", "longer", "increasing", "decreasing"];

/// What `@keyframes` come to for an element: a `var()` in there has the value that the element gives it.
#[derive(Clone, Debug, PartialEq)]
pub struct Keyframes {
    steps: Vec<Step>,
}

#[derive(Clone, Debug, PartialEq)]
struct Step {
    /// In 1/100000000 of the whole.
    at: i64,
    entries: Vec<Entry>,
    ease: Option<Vec<Entry>>,
}

/// The lengths, in 1/64 of a pixel, from which on something is different. As in [`css::Span`] they are of something, and in `rem` or not.
#[derive(Clone, Debug, PartialEq)]
pub struct Marks {
    pub of: Axis,
    pub is_rem: bool,
    pub at: Vec<i64>,
}

impl Marks {
    /// What they are about, as `std/ui/style.snru` has it.
    fn code(&self) -> i64 {
        i64::from(self.is_rem) + 2 * match &self.of { Axis::Width => 0, Axis::Height => 1, Axis::Container(name) => 2 + css::container(name) }
    }
}

/// All that an element with some classes can be. `rows[i]` holds for the `i`-th combination.
pub struct Look {
    /// The bits of states that make a difference, from the lowest.
    pub states: u32,
    /// The lengths at which something changes.
    pub marks: Vec<Marks>,
    /// For each part between those of the first, for each part between those of the second, and so on, for each combination of the states.
    pub rows: Vec<Vec<Entry>>,
    /// Those that the rows name by number.
    frames: Vec<Keyframes>,
    /// The same for what is `COMPUTED`.
    programs: Vec<Program>,
    /// What the classes say about each of [`css::PARTS`], or nothing if that is nothing.
    parts: Vec<Look>,
    /// Fonts of `@font-face`: names, and the family of the system behind them. A row has their place here plus `fonts::GENERIC`, until `name_fonts`.
    pub families: Vec<(Vec<String>, i64)>,
    /// What somebody should know, and where in the CSS.
    pub notes: Vec<(Spot, String)>,
}

impl Look {
    /// Puts the numbers that the program has for `families` into the rows.
    pub fn name_fonts(&mut self, numbers: &[i64]) {
        for e in self.rows.iter_mut().flatten().filter(|e| e[0] == p::FAMILY && e[2] >= fonts::GENERIC) {
            e[2] = numbers[(e[2] - fonts::GENERIC) as usize];
        }
    }

    /// The color of the background, if it is the same in all states and not that of a text.
    pub fn color(&self) -> Option<i64> {
        let of = |row: &Vec<Entry>| row.iter().find(|e| e[0] == p::BACKGROUND).filter(|e| e[1] == 0).map(|e| e[2]);
        let first = of(self.rows.first()?)?;
        self.rows.iter().all(|r| of(r) == Some(first)).then_some(first)
    }
}

/// What computes a length: each of `PUSH` and so on, and its number.
pub type Program = Vec<[i64; 2]>;

/// What is wrong with the use of a class, and where in the CSS.
#[derive(Debug, PartialEq)]
pub struct Wrong {
    pub message: String,
    pub spot: Option<Spot>,
}

fn wrong(message: String, spot: Spot) -> Wrong {
    Wrong { message, spot: Some(spot) }
}

/// All rows that a program needs, for `table_text` in `std/ui/style.snru`. Number 0 is what has
/// no classes, and the first row of each kind is empty.
pub struct Table {
    /// The last three are the numbers of the looks of the parts, or 0.
    looks: Vec<(u32, Vec<Marks>, Vec<[usize; 3]>, [i64; 3])>,
    /// What decides about places, what goes on to the texts inside, and what is only drawn.
    rows: [Vec<Vec<Entry>>; 3],
    /// For each step of an animation: when, its rows for drawing and for texts, and its easing.
    frames: Vec<Vec<Vec<i64>>>,
    programs: Vec<Program>,
}

impl Table {
    pub fn new() -> Table {
        Table { looks: vec![(0, Vec::new(), vec![[0; 3]], [0; 3])], rows: std::array::from_fn(|_| vec![Vec::new()]), frames: Vec::new(), programs: Vec::new() }
    }

    /// The number of the row with those of `entries` that are of a kind.
    fn row(&mut self, kind: usize, entries: &[Entry]) -> usize {
        let own: Vec<Entry> = entries.iter().filter(|e| group(e[0]) == kind).copied().collect();
        let known = &mut self.rows[kind];
        known.iter().position(|r| *r == own).unwrap_or_else(|| {
            known.push(own);
            known.len() - 1
        })
    }

    /// Whether there is a picture in a background, or a gradient that does not just fill it.
    pub fn has_tiles(&self) -> bool {
        self.rows[2].iter().flatten().any(|e| (p::BACKGROUND_SIZE..=p::BACKGROUND_REPEAT_OF).contains(&e[0]) || e[0] == p::GRADIENT_OF && e[1] == PICTURE)
    }

    /// Whether something has a `clip-path`.
    pub fn has_clips(&self) -> bool {
        self.rows[2].iter().flatten().any(|e| e[0] == p::CLIP && e[1] != 0)
    }

    /// Whether something goes by what covers the edges of the window, and whether something goes by a keyboard. Then the program itself keeps out of the way.
    pub fn asks_covered(&self) -> [bool; 2] {
        let of = |which: std::ops::Range<i64>| self.programs.iter().flatten().any(|o| o[0] < LARGER && which.contains(&(o[0] % 10)));
        [of(COVERED..KEYBOARD), of(KEYBOARD..KEYBOARD + 1)]
    }

    /// Whether something is a container, or goes by the width of one.
    pub fn has_containers(&self) -> bool {
        self.rows[0].iter().flatten().any(|e| e[0] == p::CONTAINER && e[2] != 0) || self.looks.iter().any(|l| l.1.iter().any(|m| matches!(m.of, Axis::Container(_))))
    }

    /// Whether something that the program uses is `sticky`.
    pub fn has_sticky(&self) -> bool {
        self.rows[0].iter().flatten().any(|e| e[0] == p::ABSOLUTE && e[2] == 3)
    }

    fn keyframes(&mut self, k: Keyframes) -> i64 {
        let steps: Vec<Vec<i64>> = k.steps.into_iter().map(|s| {
            let mut out = vec![s.at, self.row(2, &s.entries) as i64, self.row(1, &s.entries) as i64, i64::from(s.ease.is_some())];
            if let Some(ease) = s.ease {
                let points: Vec<i64> = ease[2..].iter().flat_map(|e| [e[2], e[3]]).collect();
                out.extend([ease[0][1], ease[0][2], ease[0][3], ease[1][2], ease[1][3], points.len() as i64]);
                out.extend(points);
            }
            out
        }).collect();
        let at = self.frames.iter().position(|f| *f == steps).unwrap_or_else(|| {
            self.frames.push(steps);
            self.frames.len() - 1
        });
        at as i64
    }

    /// Returns the number of the look.
    pub fn add(&mut self, look: Look) -> i64 {
        let mut parts = [0; 3];
        for (part, l) in parts.iter_mut().zip(look.parts) {
            *part = self.add(l);
        }
        let programs: Vec<i64> = look.programs.into_iter().map(|new| {
            self.programs.iter().position(|p| *p == new).unwrap_or_else(|| {
                self.programs.push(new);
                self.programs.len() - 1
            }) as i64
        }).collect();
        let name = |row: &mut Vec<Entry>| row.iter_mut().filter(|e| e[1] == COMPUTED && is_length(e[0])).for_each(|e| e[2] = programs[e[2] as usize]);
        let frames: Vec<i64> = look.frames.into_iter().map(|mut k| {
            k.steps.iter_mut().for_each(|s| name(&mut s.entries));
            self.keyframes(k)
        }).collect();
        let rows = look.rows.into_iter().map(|mut row| {
            name(&mut row);
            let mut list = 0;
            for e in &mut row {
                if e[0] != p::ITEM {
                    list = e[0];
                } else if list == p::FRAMES && e[2] >= 0 {
                    e[2] = frames[e[2] as usize];
                }
            }
            std::array::from_fn(|kind| self.row(kind, &row))
        }).collect();
        let new = (look.states, look.marks, rows, parts);
        let at = self.looks.iter().position(|l| *l == new).unwrap_or_else(|| {
            self.looks.push(new);
            self.looks.len() - 1
        });
        at as i64
    }

    /// Numbers with a space between them.
    pub fn text(&self) -> String {
        let mut out: Vec<i64> = vec![self.looks.len() as i64];
        for (states, marks, rows, _) in &self.looks {
            out.extend([i64::from(*states), marks.len() as i64]);
            for m in marks {
                out.extend([m.code(), m.at.len() as i64]);
                out.extend(&m.at);
            }
            out.extend(rows.iter().flatten().map(|r| *r as i64));
        }
        for rows in &self.rows {
            out.push(rows.len() as i64);
            for r in rows {
                out.push(r.len() as i64);
                out.extend(r.iter().flatten());
            }
        }
        out.push(self.frames.len() as i64);
        for steps in &self.frames {
            out.push(steps.len() as i64);
            out.extend(steps.iter().flatten());
        }
        let parts: Vec<(usize, &[i64; 3])> = self.looks.iter().map(|l| &l.3).enumerate().filter(|(_, p)| **p != [0; 3]).collect();
        out.push(parts.len() as i64);
        for (i, p) in parts {
            out.push(i as i64);
            out.extend(p);
        }
        out.push(self.programs.len() as i64);
        for p in &self.programs {
            out.push(p.len() as i64);
            out.extend(p.iter().flatten());
        }
        out.iter().map(i64::to_string).collect::<Vec<_>>().join(" ")
    }
}

/// Whether the kind of this entry is one of a length.
fn is_length(id: i64) -> bool {
    matches!(id, 8 | 10..=15 | 17..=24 | 29..=34 | 41..=52 | 60 | 85..=88 | 102..=105 | 107 | 108 | 115..=118 | 120 | 121 | 153 | 154 | 161 | 162 | 164 | 165 | 171)
}

fn group(id: i64) -> usize {
    match id {
        ..60 => 0,
        60..80 if id != p::ELLIPSIS => 1,
        _ => 2,
    }
}

/// The rows for properties that an element has itself: `width = "50%"`.
pub fn own(sheet: &Sheet, files: &RefCell<Files>, properties: &[(String, String)]) -> Result<Look, (usize, String)> {
    let mut rule = Rule { class: Some(String::new()), part: 0, when: Condition::ALWAYS, declarations: Vec::new(), layer: Vec::new(), specificity: 0, order: 0, problem: None };
    for (i, (name, value)) in properties.iter().enumerate() {
        let value = css::value(value).map_err(|msg| (i, msg))?;
        rule.declarations.push(Declaration { name: name.clone(), value, is_important: false, spot: Spot { file: 0, line: i } });
    }
    rows(sheet, files, vec![&rule], 0, "").map_err(|e| (e.spot.map_or(0, |s| s.line), e.message))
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
        "z-index" => (&[p::LEVEL], Whole),
        "font-weight" => (&[p::WEIGHT], Whole),
        "line-clamp" => (&[p::CLAMP], Whole),
        "color" => (&[p::COLOR], Color),
        "background" | "background-color" => (&[p::BACKGROUND], Color),
        "border-color" => (&[p::BORDER_COLOR, p::BORDER_COLOR + 1, p::BORDER_COLOR + 2, p::BORDER_COLOR + 3], Color),
        "outline-color" => (&[p::OUTLINE_COLOR], Color),
        "rotate" => (&[p::ROTATE], Degrees),
        "scale" => (&[p::SCALE], Number),
        "perspective" => (&[p::PERSPECTIVE], Pixels),
        "refraction" => (&[p::REFRACTION], Pixels),
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq)]
pub enum Computed {
    Pixels,
    /// An `f64`, kept in 1/1000.
    Number,
    /// The same, which is `deg` in CSS.
    Degrees,
    Whole,
    Color,
}

/// Whether `set` knows a property.
pub fn is_property(name: &str) -> bool {
    computed(name).is_some() || PROPERTIES.contains(&name) || matches!(side_of(name), (base, sides) if !sides.is_empty() && matches!(base.as_str(), "padding" | "margin" | "inset" | "border" | "border-width" | "border-color"))
}

/// Those that `computed` does not have.
const PROPERTIES: [&str; 91] = [
    "display", "flex-direction", "flex-wrap", "flex-flow", "flex", "aspect-ratio", "align-items", "align-self", "align-content", "justify-content",
    "justify-items", "justify-self", "place-items", "place-self", "place-content", "grid-template-columns", "grid-template-rows", "grid-auto-columns",
    "grid-auto-rows", "grid-auto-flow", "grid-column", "grid-row", "grid-column-start", "grid-column-end", "grid-row-start", "grid-row-end", "position",
    "overflow", "overflow-x", "overflow-y", "box-sizing", "visibility", "white-space", "overflow-wrap", "font-style", "text-align", "text-decoration", "text-decoration-line",
    "text-overflow", "font-family", "background-image", "background-size", "background-position", "background-repeat", "border", "border-style", "border-top-left-radius", "border-top-right-radius",
    "border-bottom-right-radius", "border-bottom-left-radius", "box-shadow", "cursor", "outline-offset", "outline-style", "outline", "inline-size",
    "block-size", "min-inline-size", "max-inline-size", "border-start-start-radius", "translate", "transform", "transform-origin", "transform-style",
    "perspective-origin", "backface-visibility", "filter", "backdrop-filter", "transition", "transition-property", "transition-duration",
    "transition-timing-function", "transition-delay", "transition-behavior", "animation", "animation-name", "animation-duration",
    "animation-timing-function", "animation-delay", "animation-iteration-count", "animation-direction", "animation-fill-mode",
    "animation-play-state", "pointer-events", "user-select", "object-fit", "object-position", "clip-path", "mix-blend-mode", "isolation", "background-blend-mode",
];

/// The numbers of what changes with a property that `transition-property` names. None for one that never
/// changes here, or only at once.
fn changing(name: &str) -> Vec<i64> {
    let can = |id: &i64| matches!(id, 6..=8 | 10..=15 | 17..=34 | 80..=95 | 110..=129) || *id == p::COLOR;
    match name {
        "all" => return vec![0],
        "background" => return vec![p::BACKGROUND, p::GRADIENT, p::BACKGROUND_SIZE, p::BACKGROUND_AT],
        "background-size" => return vec![p::BACKGROUND_SIZE],
        "background-position" => return vec![p::BACKGROUND_AT],
        "background-image" => return vec![p::GRADIENT],
        "flex" => return vec![p::GROW, p::SHRINK, p::BASIS],
        "inline-size" => return vec![p::SIZE],
        "block-size" => return vec![p::SIZE + 1],
        "outline" => return vec![p::OUTLINE, p::OUTLINE_COLOR],
        "outline-offset" => return vec![p::OUTLINE_OFFSET],
        "border-top-left-radius" => return vec![p::RADIUS],
        "border-top-right-radius" => return vec![p::RADIUS + 1],
        "border-bottom-right-radius" => return vec![p::RADIUS + 2],
        "border-bottom-left-radius" => return vec![p::RADIUS + 3],
        "box-shadow" => return vec![p::SHADOW],
        "translate" => return vec![p::TRANSLATE],
        "transform" => return vec![p::TRANSFORM],
        "transform-origin" => return vec![p::ORIGIN],
        "perspective-origin" => return vec![p::PERSPECTIVE_ORIGIN],
        "filter" => return vec![p::FILTER],
        "backdrop-filter" | "-webkit-backdrop-filter" => return vec![p::BACKDROP],
        "-saanru-refraction" => return vec![p::REFRACTION],
        "clip-path" => return vec![p::CLIP],
        _ => {}
    }
    if let Some((ids, _)) = computed(name) {
        return ids.iter().copied().filter(can).collect();
    }
    let (base, sides) = side_of(name);
    let firsts: &[i64] = match base.as_str() {
        "padding" => &[p::BEFORE],
        "margin" => &[p::MARGIN_BEFORE],
        "inset" => &[p::INSET_BEFORE],
        "border-width" => &[p::BORDER_BEFORE],
        "border-color" => &[p::BORDER_COLOR],
        "border" => &[p::BORDER_BEFORE, p::BORDER_COLOR],
        _ => &[],
    };
    let sides = if sides.is_empty() { vec![0, 1, 2, 3] } else { sides };
    firsts.iter().flat_map(|f| sides.iter().map(move |s| f + *s as i64)).collect()
}

/// The declarations of `rules`, those that win last. With `!important` the order of layers is the other way.
fn by_weight<'s>(rules: Vec<&'s Rule>) -> Vec<(&'s Rule, &'s Declaration)> {
    let mut all: Vec<(&Rule, &Declaration)> = rules.into_iter().flat_map(|r| r.declarations.iter().map(move |d| (r, d))).collect();
    all.sort_by(|(a, x), (b, y)| {
        let layers = if x.is_important { b.layer.cmp(&a.layer) } else { a.layer.cmp(&b.layer) };
        x.is_important.cmp(&y.is_important).then(layers).then(a.specificity.cmp(&b.specificity)).then(a.order.cmp(&b.order))
    });
    all
}

/// The same for the classes in `text`, which `look` has found to be right, or for what is about no class. `part` is that of [`Rule`].
pub fn declarations<'s>(sheet: &'s Sheet, text: Option<&str>, part: usize) -> Vec<(&'s Condition, &'s Declaration)> {
    let is_meant = |r: &&Rule| match (&r.class, text) {
        (Some(c), Some(text)) => r.part == part && text.split(' ').any(|w| w == c) && r.when.is_possible(),
        (None, None) => r.problem.is_none() && r.when.is_possible(),
        _ => false,
    };
    by_weight(sheet.rules.iter().filter(is_meant).collect()).into_iter().map(|(r, d)| (&r.when, d)).collect()
}

/// The rows for the classes in `text`.
pub fn look(sheet: &Sheet, files: &RefCell<Files>, text: &str) -> Result<Look, Wrong> {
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
    let own = |part: usize| -> Vec<&Rule> { rules.iter().filter(|r| r.part == part || r.part == 0 && r.declarations.iter().any(|d| d.name.starts_with("--"))).copied().collect() };
    let mut out = rows(sheet, files, own(0), 0, text)?;
    if rules.iter().any(|r| r.part > 0) {
        for r in rules.iter().filter(|r| r.part > 0) {
            if let Some(d) = r.declarations.iter().find(|d| !is_for_a_part(&d.name)) {
                let class = r.class.as_deref().unwrap_or_default();
                return Err(wrong(format!("the class `{}` cannot be used: `{}`: this property is not supported for `::{}`; there are its size, background, border, shadow, outline and `opacity`", class, d.name, css::PARTS[r.part - 1]), d.spot));
            }
        }
        for part in 1..=css::PARTS.len() {
            let is_said = rules.iter().any(|r| r.part == part);
            out.parts.push(rows(sheet, files, if is_said { own(part) } else { Vec::new() }, part, text)?);
        }
    }
    Ok(out)
}

/// Whether a part of a `slider` or `progress` can have it: it is only a box, whose place goes by the value.
fn is_for_a_part(name: &str) -> bool {
    let (base, sides) = side_of(name);
    name.starts_with("--") || matches!(name, "width" | "height" | "display" | "color" | "opacity" | "box-shadow" | "background" | "background-color" | "background-image" | "background-size" | "background-position" | "background-repeat" | "border-style")
        || name.starts_with("outline") || name.starts_with("border-") && name.ends_with("radius") || !sides.is_empty() && base.starts_with("border") || matches!(base.as_str(), "border" | "border-width" | "border-color")
}

fn rows(sheet: &Sheet, files: &RefCell<Files>, rules: Vec<&Rule>, part: usize, text: &str) -> Result<Look, Wrong> {
    let shared: Vec<&Rule> = sheet.rules.iter().filter(|r| r.class.is_none() && r.problem.is_none()).collect();
    let used = |f: &mut dyn FnMut(&Condition)| {
        rules.iter().for_each(|r| f(&r.when));
        // What is not about a class only gives values to `var()`.
        shared.iter().filter(|r| r.declarations.iter().any(|d| d.name.starts_with("--"))).for_each(|r| f(&r.when));
    };
    let mut states = 0;
    // Most of what is for a mouse is about what the pointer is over, which nothing is without one. Only the rest needs to know whether there is a mouse.
    let mut mouse = css::MOUSE;
    used(&mut |c| {
        if c.is_not & css::MOUSE != 0 || c.is & css::MOUSE != 0 && c.is & css::HOVER == 0 { mouse = 0; }
    });
    let mut all: BTreeMap<(Axis, bool), BTreeSet<i64>> = BTreeMap::new();
    used(&mut |c| {
        states |= (c.is | c.is_not) & !mouse;
        for s in &c.spans {
            let marks = all.entry((s.of.clone(), s.is_rem)).or_default();
            // Below the first mark of a container is that there is none.
            if matches!(s.of, Axis::Container(_)) {
                marks.insert(0);
            }
            marks.extend([s.from, s.to].iter().filter(|x| **x > 0.0 && x.is_finite()).map(|x| (x * 64.0).round() as i64));
        }
    });
    let marks: Vec<Marks> = all.into_iter().filter(|(_, at)| !at.is_empty()).map(|((of, is_rem), at)| Marks { of, is_rem, at: at.into_iter().collect() }).collect();
    let bits: Vec<u32> = (0..32).map(|b| 1 << b).filter(|b| states & b != 0).collect();
    let places = marks.iter().fold(1usize, |n, m| n.saturating_mul(m.at.len() + 1));
    let count = places.saturating_mul(1 << bits.len());
    if count > 1024 {
        return Err(Wrong { message: format!("`{}` has {} combinations of states and widths, and there may be 1024", text, count), spot: None });
    }
    let mut rows = Vec::new();
    let (mut frames, mut programs) = (Vec::new(), Vec::new());
    let (mut families, mut notes) = (Vec::new(), Vec::new());
    for place in 0..places {
        // How long each of these is there: the last one changes first.
        let mut left = place;
        let mut lengths = vec![0.0; marks.len()];
        for (m, x) in marks.iter().zip(&mut lengths).rev() {
            let i = left % (m.at.len() + 1);
            left /= m.at.len() + 1;
            *x = if i == 0 { -1.0 } else { m.at[i - 1] as f64 / 64.0 };
        }
        let length = |of: &Axis, is_rem: bool| {
            let found = marks.iter().position(|m| m.of == *of && m.is_rem == is_rem).map_or(0.0, |i| lengths[i]);
            if matches!(of, Axis::Container(_)) { found } else { found.max(0.0) }
        };
        for combination in 0..1u32 << bits.len() {
            let now = bits.iter().enumerate().filter(|(i, _)| combination >> i & 1 == 1).fold(0, |a, (_, b)| a | b);
            let holds = |r: &&&Rule| r.when.holds(now | mouse, length);
            let mut out = Row { sheet, files, custom: HashMap::new(), values: HashMap::new(), font: None, names: None, frames: std::mem::take(&mut frames), families: std::mem::take(&mut families), programs: RefCell::new(std::mem::take(&mut programs)), note: None, notes: std::mem::take(&mut notes) };
            out.cascade(shared.iter().filter(holds).copied().collect(), rules.iter().filter(holds).copied().collect(), part)?;
            rows.push(out.entries());
            (frames, families, programs, notes) = (out.frames, out.families, out.programs.into_inner(), out.notes);
        }
    }
    Ok(Look { states, marks, rows, frames, programs, parts: Vec::new(), families, notes })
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
    degrees: f64,
    seconds: f64,
    rem: f64,
    /// How much of the window is covered on the left, above, on the right and below, and by a keyboard.
    covered: [f64; 5],
}

/// How many parts a sum has.
const PARTS: usize = 14;
/// The place of the first of `covered` in [`Sum::terms`].
const COVERED: i64 = 4;
const KEYBOARD: i64 = 8;

impl Sum {
    fn parts(&self) -> [f64; PARTS] {
        let [a, b, c, d, e] = self.covered;
        [self.number, self.px, self.percent, self.em, self.of_width, self.of_height, self.degrees, self.seconds, self.rem, a, b, c, d, e]
    }

    fn of(x: [f64; PARTS]) -> Sum {
        Sum { number: x[0], px: x[1], percent: x[2], em: x[3], of_width: x[4], of_height: x[5], degrees: x[6], seconds: x[7], rem: x[8], covered: [x[9], x[10], x[11], x[12], x[13]] }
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
        let mut all = (0..PARTS).filter(|i| self.parts()[*i] != 0.0);
        let first = all.next().unwrap_or(PARTS);
        all.next().is_none().then_some(first)
    }

    /// With each `rem` as the pixels that it is for who has letters of the usual size.
    fn usual(&self) -> Sum {
        Sum { px: self.px + self.rem * 16.0, rem: 0.0, ..*self }
    }

    /// The size of letters, whose pixels grow as `grown` in `std/ui/style.snru` lets them. What goes with the window stays as it is.
    fn grown(&self) -> Sum {
        let px = self.usual().px;
        let all = px.clamp(0.0, 16.0);
        Sum { px: px - all, rem: all / 16.0, ..*self }
    }

    /// The parts of a length as a program counts them: pixels, `rem`, and how much of the window in both directions and of what covers it.
    fn terms(&self) -> [i64; 9] {
        let part = |x: f64| (x * WHOLE).round() as i64;
        let [a, b, c, d, e] = self.covered.map(part);
        [to_64(self.px), part(self.rem), part(self.of_width / 100.0), part(self.of_height / 100.0), a, b, c, d, e]
    }
}

/// Pixels in 1/64.
fn to_64(px: f64) -> i64 {
    (px.clamp(-1e7, 1e7) * 64.0).round() as i64
}

/// What a value comes to: a sum, or what only a running program can tell.
#[derive(Clone, Debug, PartialEq)]
enum Calc {
    Sum(Sum),
    /// The smallest or the largest of these.
    Pick { is_least: bool, of: Vec<Calc> },
    Together(Box<[Calc; 2]>),
    Scaled(Box<Calc>, f64),
}

impl Calc {
    fn plus(self, o: Calc) -> Calc {
        match (self, o) {
            (Calc::Sum(a), Calc::Sum(b)) => Calc::Sum(a.map2(&b, |a, b| a + b)),
            (a, b) => Calc::Together(Box::new([a, b])),
        }
    }

    fn times(self, x: f64) -> Calc {
        match self {
            Calc::Sum(s) => Calc::Sum(s.times(x)),
            c => Calc::Scaled(Box::new(c), x),
        }
    }

    /// The one of `a` and `b` that is less, or that is not. Nobody knows how much a percentage is before everything has its place.
    fn pick(a: Calc, b: Calc, is_least: bool, name: &str) -> Value<Calc> {
        if let (Calc::Sum(a), Calc::Sum(b)) = (&a, &b) {
            let part = match (a.only(), b.only()) {
                (Some(x), Some(y)) if x == y || y == PARTS => Some(x),
                (Some(PARTS), Some(y)) => Some(y),
                _ => None,
            };
            if let Some(part) = part {
                let of = |s: &Sum| if part == PARTS { 0.0 } else { s.parts()[part] };
                return Ok(Calc::Sum(if (of(a) <= of(b)) == is_least { *a } else { *b }));
            }
        }
        if a.has(&|s| s.percent != 0.0) || b.has(&|s| s.percent != 0.0) {
            return Err(format!("`{}()` with `%` and another unit is not supported; there are `min-width` and `max-width`", name));
        }
        if a.has(&|s| s.number != 0.0 || s.degrees != 0.0 || s.seconds != 0.0) || b.has(&|s| s.number != 0.0 || s.degrees != 0.0 || s.seconds != 0.0) {
            return Err(format!("`{}()` of different units is not supported", name));
        }
        Ok(Calc::Pick { is_least, of: vec![a, b] })
    }

    fn has(&self, what: &dyn Fn(&Sum) -> bool) -> bool {
        match self {
            Calc::Sum(s) => what(s),
            Calc::Pick { of, .. } => of.iter().any(|c| c.has(what)),
            Calc::Together(two) => two.iter().any(|c| c.has(what)),
            Calc::Scaled(c, _) => c.has(what),
        }
    }

    /// What it is for who has letters of the usual size, if that does not depend on the window.
    fn usual(&self) -> Option<Sum> {
        match self {
            Calc::Sum(s) => Some(*s),
            Calc::Pick { is_least, of } => {
                let all: Vec<f64> = of.iter().map(|c| c.usual().map(|s| s.usual()).filter(|s| matches!(s.only(), Some(1 | PARTS))).map(|s| s.px)).collect::<Option<_>>()?;
                let px = all.into_iter().reduce(|a, b| if *is_least { a.min(b) } else { a.max(b) })?;
                Some(Sum { px, ..Sum::default() })
            }
            Calc::Together(two) => Some(two[0].usual()?.map2(&two[1].usual()?, |a, b| a + b)),
            Calc::Scaled(c, x) => Some(c.usual()?.times(*x)),
        }
    }

    fn grown(&self) -> Calc {
        match self {
            Calc::Sum(s) => Calc::Sum(s.grown()),
            Calc::Pick { is_least, of } => Calc::Pick { is_least: *is_least, of: of.iter().map(Calc::grown).collect() },
            Calc::Together(two) => Calc::Together(Box::new([two[0].grown(), two[1].grown()])),
            Calc::Scaled(c, x) => Calc::Scaled(Box::new(c.grown()), *x),
        }
    }

    /// The same as CSS, for a length without `env()`.
    fn css(&self) -> String {
        match self {
            Calc::Sum(s) => {
                let all: Vec<String> = [(s.px, "px"), (s.rem, "rem"), (s.of_width, "vw"), (s.of_height, "vh")].iter().filter(|(x, _)| *x != 0.0).map(|(x, unit)| format!("{}{}", x, unit)).collect();
                if all.len() == 1 { all[0].clone() } else if all.is_empty() { "0px".to_string() } else { format!("calc({})", all.join(" + ")) }
            }
            Calc::Pick { is_least, of } => format!("{}({})", if *is_least { "min" } else { "max" }, of.iter().map(Calc::css).collect::<Vec<_>>().join(", ")),
            Calc::Together(two) => format!("calc({} + {})", two[0].css(), two[1].css()),
            Calc::Scaled(c, x) => format!("calc({} * {})", c.css(), x),
        }
    }
}

struct Row<'s> {
    sheet: &'s Sheet,
    files: &'s RefCell<Files>,
    /// The values of custom properties, `--name`.
    custom: HashMap<String, &'s Declaration>,
    values: HashMap<i64, Vec<Entry>>,
    /// The size of the font in pixels, when the classes say it.
    font: Option<f64>,
    /// `animation-name`, until all that a `var()` can ask for is known.
    names: Option<Vec<Option<String>>>,
    frames: Vec<Keyframes>,
    families: Vec<(Vec<String>, i64)>,
    programs: RefCell<Vec<Program>>,
    /// What there is to say about the declaration that was just set.
    note: Option<String>,
    notes: Vec<(Spot, String)>,
}

type Value<T> = Result<T, String>;

const FIXED: &str = "only fixed lengths are supported here";

impl<'s> Row<'s> {
    /// Of rules about another part than `part` only the custom properties count, which it inherits.
    fn cascade(&mut self, shared: Vec<&'s Rule>, own: Vec<&'s Rule>, part: usize) -> Result<(), Wrong> {
        let (mine, around): (Vec<_>, Vec<_>) = own.into_iter().partition(|r| r.part == part);
        let all = [by_weight(shared), by_weight(around), by_weight(mine)].concat();
        for (_, d) in all.iter().filter(|(_, d)| d.name.starts_with("--")) {
            self.custom.insert(d.name.clone(), d);
        }
        // The font first: `em` is about it.
        let is_font = |d: &Declaration| d.name == "font-size";
        let own = all.iter().filter(|(r, d)| r.class.is_some() && r.part == part && !d.name.starts_with("--"));
        let (fonts, rest): (Vec<_>, Vec<_>) = own.partition(|(_, d)| is_font(d));
        let mut named = None;
        for (r, d) in fonts.into_iter().chain(rest) {
            let class = r.class.as_deref().unwrap_or_default();
            let fail = |msg: String| wrong(if class.is_empty() { msg } else { format!("the class `{}` cannot be used: `{}`: {}", class, d.name, msg) }, d.spot);
            let value = self.with_values(&d.value, 0).map_err(fail)?;
            // Without a value for a `var()` the property does nothing.
            if let Some(value) = value {
                self.set(&d.name, trim(&value)).map_err(fail)?;
                if let Some(note) = self.note.take().filter(|n| !self.notes.iter().any(|(s, m)| *s == d.spot && m == n)) {
                    self.notes.push((d.spot, note));
                }
                if matches!(d.name.as_str(), "animation" | "animation-name") {
                    named = Some((class, d));
                }
            }
        }
        if let (Some(names), Some((class, d))) = (self.names.take(), named) {
            let mut out = vec![[p::FRAMES, 0, 0, 0]];
            for name in names {
                let number = match name {
                    Some(n) => self.keyframes(&n).map_err(|(msg, spot)| {
                        let msg = if class.is_empty() { msg } else { format!("the class `{}` cannot be used: `{}`: {}", class, d.name, msg) };
                        wrong(msg, spot.filter(|_| !class.is_empty()).unwrap_or(d.spot))
                    })? as i64,
                    None => -1,
                };
                out.push([p::ITEM, 0, number, 0]);
            }
            self.values.insert(p::FRAMES, out);
        }
        Ok(())
    }

    /// The number of what `@keyframes` with a name come to here.
    fn keyframes(&mut self, name: &str) -> Result<usize, (String, Option<Spot>)> {
        let sheet = self.sheet;
        let Some(found) = sheet.keyframes.get(name) else {
            let near = crate::suggest::closest(name, sheet.keyframes.keys().map(String::as_str));
            let hint = near.first().map(|n| format!("; did you mean `{}`?", n)).unwrap_or_default();
            return Err((format!("no CSS has `@keyframes {}`{}", name, hint), None));
        };
        if let Some((spot, msg)) = &found.problem {
            return Err((msg.clone(), Some(*spot)));
        }
        // Later blocks for the same time add to it. Of `!important` CSS says that it means nothing here.
        let mut places: BTreeMap<i64, Vec<&Declaration>> = BTreeMap::new();
        for (all, own) in &found.steps {
            for at in all {
                places.entry((at * WHOLE).round() as i64).or_default().extend(own.iter().filter(|d| !d.is_important));
            }
        }
        let mut steps = Vec::new();
        for (at, own) in places {
            let mut row = Row { sheet, files: self.files, custom: self.custom.clone(), values: HashMap::new(), font: self.font, names: None, frames: Vec::new(), families: Vec::new(), programs: RefCell::new(self.programs.take()), note: None, notes: Vec::new() };
            let mut ease = None;
            for d in own {
                let fail = |msg: String| (format!("`{}` in `@keyframes {}`: {}", d.name, name, msg), Some(d.spot));
                if d.name.starts_with("--") {
                    return Err(fail("the value of a `var()` cannot change with time".to_string()));
                }
                let Some(value) = row.with_values(&d.value, 0).map_err(fail)? else { continue };
                if d.name == "animation-timing-function" {
                    ease = Some(easing(trim(&value)).map_err(fail)?);
                } else if !d.name.starts_with("animation") && !d.name.starts_with("transition") {
                    let before: Vec<i64> = row.values.keys().copied().collect();
                    row.set(&d.name, trim(&value)).map_err(fail)?;
                    for id in row.values.keys().filter(|id| !before.contains(id)) {
                        if group(*id) == 0 || (p::NO_BORDER..p::NO_OUTLINE).contains(id) {
                            return Err(fail("this is for layout, which an animation cannot change; there are `translate`, `scale` and what is only drawn".to_string()));
                        }
                        if group(*id) == 1 && *id != p::COLOR || *id == p::ELLIPSIS {
                            return Err(fail("an animation can change what is drawn, and of a text only its `color`".to_string()));
                        }
                    }
                }
            }
            steps.push(Step { at, entries: row.entries(), ease });
            self.programs = row.programs;
        }
        let new = Keyframes { steps };
        Ok(self.frames.iter().position(|k| *k == new).unwrap_or_else(|| {
            self.frames.push(new);
            self.frames.len() - 1
        }))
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
        match calc(t)? {
            Calc::Sum(s) => self.length(&s),
            c => self.computed(&c),
        }
    }

    /// The kind of a length, and its two numbers.
    fn length(&self, s: &Sum) -> Value<[i64; 3]> {
        let s = self.without_em(s)?;
        let [px, rem, of_width, of_height, covered @ ..] = s.terms();
        let part = (s.percent * WHOLE / 100.0).round() as i64;
        if covered == [0; 5] {
            match (part != 0, rem != 0, of_width != 0, of_height != 0) {
                (false, false, false, false) => return Ok([LENGTH, px, 0]),
                (true, false, false, false) => return Ok([PART, px, part]),
                (false, true, false, false) => return Ok([OF_ROOT, px, rem]),
                (false, false, true, false) => return Ok([OF_WIDTH, px, of_width]),
                (false, false, false, true) => return Ok([OF_HEIGHT, px, of_height]),
                _ => {}
            }
        }
        self.computed(&Calc::Sum(s))
    }

    /// The same with a program that computes it.
    fn computed(&self, c: &Calc) -> Value<[i64; 3]> {
        let (mut out, mut percent) = (Program::new(), 0.0);
        self.compute(c, 1.0, &mut out, &mut percent)?;
        let mut all = self.programs.borrow_mut();
        let at = all.iter().position(|p| *p == out).unwrap_or_else(|| {
            all.push(out);
            all.len() - 1
        });
        Ok([COMPUTED, at as i64, (percent * WHOLE / 100.0).round() as i64])
    }

    /// Writes what puts `c` on top of the lengths that are there. Percentages, which are never in a `max()`, count `times` as much in the end.
    fn compute(&self, c: &Calc, times: f64, out: &mut Program, percent: &mut f64) -> Value<()> {
        match c {
            Calc::Sum(s) => {
                let s = self.without_em(s)?;
                *percent += s.percent * times;
                let terms = s.terms();
                let mut is_first = true;
                for (i, x) in terms.iter().enumerate().filter(|(i, x)| **x != 0 || *i == 0 && terms == [0; 9]) {
                    out.push([if is_first { PUSH } else { ADD } + i as i64, *x]);
                    is_first = false;
                }
            }
            Calc::Pick { is_least, of } => {
                for (i, c) in of.iter().enumerate() {
                    self.compute(c, times, out, percent)?;
                    if i > 0 {
                        out.push([if *is_least { SMALLER } else { LARGER }, 0]);
                    }
                }
            }
            Calc::Together(two) => {
                self.compute(&two[0], times, out, percent)?;
                self.compute(&two[1], times, out, percent)?;
                out.push([TOGETHER, 0]);
            }
            Calc::Scaled(c, x) => {
                self.compute(c, times * x, out, percent)?;
                out.push([SCALED, millionths(*x)]);
            }
        }
        Ok(())
    }

    /// `em` as pixels and `rem`: letters of up to 16 pixels grow as much as the user wants, and larger ones by as many pixels (`grown` in `std/ui/style.snru`).
    fn without_em(&self, s: &Sum) -> Value<Sum> {
        if s.number != 0.0 {
            return Err("a number needs a unit here, such as `px`".to_string());
        }
        if s.degrees != 0.0 || s.seconds != 0.0 {
            return Err("this is no length".to_string());
        }
        if s.em == 0.0 {
            return Ok(*s);
        }
        let font = self.font.ok_or("`em` needs a `font-size` in `px` or `rem` from the same classes")?;
        let grows = font.min(16.0);
        Ok(Sum { em: 0.0, px: s.px + s.em * (font - grows), rem: s.rem + s.em * grows / 16.0, ..*s })
    }

    /// The same as `length` for what is counted from the other side, so each `rem` is that of letters of the usual size.
    fn plain(&self, s: &Sum) -> Value<[i64; 3]> {
        self.length(&self.without_em(s)?.usual())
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

    /// Fonts of the program up to the first name that says what kind it is, for which the system has a font.
    fn font_family(&mut self, t: &[Token]) -> Value<()> {
        let sheet = self.sheet;
        let mut names = Vec::new();
        let mut generic = None;
        for (i, part) in split(t, ',').iter().enumerate() {
            let name = css::font_name(part).ok_or("it takes names with a `,` between them")?;
            generic = match name.to_ascii_lowercase().as_str() {
                "sans-serif" | "system-ui" | "ui-sans-serif" | "-apple-system" | "blinkmacsystemfont" => Some(0),
                "serif" | "ui-serif" => Some(1),
                "monospace" | "ui-monospace" => Some(2),
                _ => None,
            };
            if generic.is_some() {
                break;
            }
            if let Some(face) = sheet.faces.iter().find(|f| f.is_called(&name)) {
                if !names.contains(&face.family) {
                    names.push(face.family.clone());
                }
            } else if i == 0 && !matches!(name.to_ascii_lowercase().as_str(), "cursive" | "fantasy" | "math" | "emoji" | "fangsong" | "ui-rounded") {
                self.note = Some(format!("no `@font-face` has the font `{}`, so this is another one; name its file: `@font-face {{ font-family: \"{}\"; src: url(\"fonts/{}.ttf\") }}`", name, name, name.replace(' ', "")));
            }
        }
        if names.is_empty() {
            self.number(p::FAMILY, generic.ok_or("it needs `sans-serif`, `serif` or `monospace` in it, or a font that an `@font-face` names")?);
            return Ok(());
        }
        let new = (names, generic.unwrap_or(0));
        let at = self.families.iter().position(|f| *f == new).unwrap_or_else(|| {
            self.families.push(new);
            self.families.len() - 1
        });
        self.number(p::FAMILY, fonts::GENERIC + at as i64);
        Ok(())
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
            self.fixed(t).map_err(|e| if e == FIXED { "a border is as wide as a fixed length".to_string() } else { e })?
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
            for (place, one) in split(t, ',').into_iter().enumerate() {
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
                // Tailwind has a place for each shadow, and those that are not there are clear. The others keep
                // their place, by which a transition finds what belongs together.
                if of == (0, 0) {
                    continue;
                }
                let at = |i: usize| lengths.get(i).copied().unwrap_or(0);
                out.push([p::SHADOW, i64::from(is_inset) + 2 * place as i64, at(0), at(1)]);
                out.push([p::SHADOW_BLUR, 0, at(2), at(3)]);
                out.push([p::SHADOW_COLOR, of.0, of.1, 0]);
            }
        }
        self.values.insert(p::SHADOW, out);
        Ok(())
    }

    /// In 1/64 of a pixel, for who has letters of the usual size.
    fn fixed(&self, t: &[Token]) -> Value<i64> {
        let s = sum(t)?;
        if s == Sum::default() {
            return Ok(0);
        }
        match self.plain(&s)? {
            [LENGTH, px, _] => Ok(px),
            _ => Err(FIXED.to_string()),
        }
    }

    /// `none`, or gradients and pictures with commas between them. The first is above the others.
    fn gradients(&mut self, t: &[Token]) -> Value<()> {
        let mut out = vec![[p::GRADIENT, 0, 0, 0]];
        let layers = split(t, ',');
        if !layers.iter().all(|one| is_none(one)) {
            for one in layers {
                // One without anything has its place in the other lists all the same.
                if is_none(&one) { out.push([p::GRADIENT_OF, PICTURE, -1, 0]) } else { out.extend(self.gradient(&one)?) }
            }
        }
        self.values.insert(p::GRADIENT, out);
        Ok(())
    }

    /// Gradients and pictures, each with its place, size and repetition, and a color behind them. What is not said is none, whatever other
    /// rules say.
    fn background(&mut self, t: &[Token]) -> Value<()> {
        // The 1 says that the lists of the others are empty too.
        let mut out = vec![[p::GRADIENT, 1, 0, 0]];
        let mut paint = (0, 0);
        let mut lists = [p::BACKGROUND_SIZE, p::BACKGROUND_AT, p::BACKGROUND_REPEAT].map(|id| vec![[id, 0, 0, 0]]);
        let layers = split(t, ',');
        for (i, layer) in layers.iter().enumerate() {
            let mut has_picture = false;
            let (mut at, mut size, mut repeat, mut is_after) = (Vec::new(), Vec::new(), Vec::new(), false);
            // `center/cover` has no space in it.
            let mut apart = Vec::new();
            let mut depth = 0;
            for t in layer {
                match t {
                    Token::Function(_) | Token::Open(_) => depth += 1,
                    Token::Close(_) => depth -= 1,
                    _ => {}
                }
                if *t == Token::Delim('/') && depth == 0 { apart.extend([Token::Space, t.clone(), Token::Space]) } else { apart.push(t.clone()) }
            }
            for w in words(&apart) {
                if is_none(&w) {
                    continue;
                }
                let is_place = matches!(w.as_slice(), [Token::Ident(n)] if matches!(n.as_str(), "left" | "right" | "top" | "bottom" | "center" | "auto" | "cover" | "contain"))
                    || matches!(w.first(), Some(Token::Length(..) | Token::Percent(_) | Token::Number(_))) || matches!(w.first(), Some(Token::Function(f)) if matches!(f.as_str(), "calc" | "min" | "max" | "clamp"));
                if matches!(w.first(), Some(Token::Function(f)) if f.ends_with("gradient") || f == "url") {
                    if has_picture {
                        return Err("a comma is missing between two gradients or pictures".to_string());
                    }
                    has_picture = true;
                    out.extend(self.gradient(&w)?);
                } else if w == [Token::Delim('/')] && !at.is_empty() && !is_after {
                    is_after = true;
                } else if is_place {
                    if is_after { size.push(w) } else { at.push(w) }
                } else if matches!(w.as_slice(), [Token::Ident(n)] if n.contains("repeat") || n == "space" || n == "round") {
                    repeat.push(w);
                } else if i + 1 == layers.len() {
                    paint = color(&w)?;
                } else {
                    return Err(format!("`{}` is not supported; there are gradients and pictures with their place, size and repetition, and with the last one a color", text_of(&w)));
                }
            }
            if is_after && size.is_empty() {
                return Err("the size after the `/` is missing".to_string());
            }
            if has_picture {
                lists[0].extend(Self::background_size(self, if size.is_empty() { &[] } else { &size })?);
                lists[1].extend(Self::background_at(self, &at)?);
                lists[2].extend(Self::background_repeat(self, &repeat)?);
            }
        }
        self.values.insert(p::GRADIENT, out);
        for list in lists {
            self.values.remove(&list[0][0]);
            // What only says how it is anyway is left out: such a gradient just fills the box.
            if list[1..].iter().any(|e| e[2..] != [0, 0] || e[1] == COVER || e[1] == CONTAIN || e[0] == p::BACKGROUND_SIZE_OF && e[1] != AUTO) {
                self.values.insert(list[0][0], list);
            }
        }
        self.put(p::BACKGROUND, paint.0, paint.1, 0);
        Ok(())
    }

    /// One of the lists that say more about the pictures of a background.
    fn backgrounds(&mut self, id: i64, t: &[Token], one: impl Fn(&Self, &[Vec<Token>]) -> Value<Vec<Entry>>) -> Value<()> {
        let mut out = vec![[id, 0, 0, 0]];
        for part in split(t, ',') {
            let w = words(&part);
            if w.is_empty() {
                return Err("a value is missing between two commas".to_string());
            }
            out.extend(one(self, &w)?);
        }
        self.values.insert(id, out);
        Ok(())
    }

    /// `cover`, `contain`, or one or two lengths, of which each can be `auto`.
    fn background_size(&self, w: &[Vec<Token>]) -> Value<Vec<Entry>> {
        let both = |x: [i64; 3], y: [i64; 3]| Ok(vec![[p::BACKGROUND_SIZE_OF, x[0], x[1], x[2]], [p::BACKGROUND_SIZE_OF + 1, y[0], y[1], y[2]]]);
        let one = |t: &[Token]| -> Value<[i64; 3]> {
            if is_word(t, "auto") {
                return Ok([AUTO, 0, 0]);
            }
            let s = self.length(&sum(t)?)?;
            if s[1] < 0 && s[2] <= 0 || s[2] < 0 && s[1] <= 0 { Err("a picture cannot have less than no size".to_string()) } else { Ok(s) }
        };
        match w {
            [] => both([AUTO, 0, 0], [AUTO, 0, 0]),
            [t] if is_word(t, "cover") => both([COVER, 0, 0], [AUTO, 0, 0]),
            [t] if is_word(t, "contain") => both([CONTAIN, 0, 0], [AUTO, 0, 0]),
            [x] => both(one(x)?, [AUTO, 0, 0]),
            [x, y] => both(one(x)?, one(y)?),
            _ => Err("a size is `cover`, `contain`, or one or two lengths, of which each can be `auto`".to_string()),
        }
    }

    /// `center`, `left 20%`, or `right 5px bottom 25%`.
    fn background_at(&self, w: &[Vec<Token>]) -> Value<Vec<Entry>> {
        let at = match w {
            [] => [[PART, 0, 0]; 2],
            [_, _, _, ..] => self.from_sides(w)?,
            _ => self.position(w)?,
        };
        Ok((0..2).map(|i| [p::BACKGROUND_AT_OF + i as i64, at[i][0], at[i][1], at[i][2]]).collect())
    }

    /// Sides with how far something is from each.
    fn from_sides(&self, w: &[Vec<Token>]) -> Value<[[i64; 3]; 2]> {
        let bad = || "a place is one or two lengths or words, or two sides that can have a length each, such as `right 5px bottom 25%`".to_string();
        let mut at: [Option<[i64; 3]>; 2] = [None; 2];
        let mut centers = 0;
        let mut i = 0;
        while i < w.len() {
            let [Token::Ident(side)] = w[i].as_slice() else { return Err(bad()) };
            i += 1;
            let (axis, is_far) = match side.as_str() {
                "left" => (0, false), "right" => (0, true), "top" => (1, false), "bottom" => (1, true),
                "center" => { centers += 1; continue; }
                _ => return Err(bad()),
            };
            let mut far = [PART, 0, 0];
            if let Some(next) = w.get(i).filter(|n| !matches!(n.as_slice(), [Token::Ident(_)])) {
                far = self.plain(&sum(next)?)?;
                i += 1;
            }
            if is_far {
                if !matches!(far[0], LENGTH | PART) {
                    return Err(format!("how far it is from the {} side has to be in pixels or percent", side));
                }
                far = [PART, -far[1], WHOLE as i64 - far[2]];
            }
            if at[axis].replace(far).is_some() {
                return Err(bad());
            }
        }
        if centers + at.iter().flatten().count() != 2 {
            return Err(bad());
        }
        Ok(at.map(|a| a.unwrap_or([PART, 0, WHOLE as i64 / 2])))
    }

    /// `no-repeat`, `repeat-x`, or one word for each direction.
    fn background_repeat(&self, w: &[Vec<Token>]) -> Value<Vec<Entry>> {
        let one = |t: &[Token]| one_of(t, &["repeat", "no-repeat", "space", "round"]);
        let (x, y) = match w {
            [] => (0, 0),
            [t] if is_word(t, "repeat-x") => (0, 1),
            [t] if is_word(t, "repeat-y") => (1, 0),
            [t] => (one(t)?, one(t)?),
            [a, b] => (one(a)?, one(b)?),
            _ => return Err("there are one or two words, such as `no-repeat`".to_string()),
        };
        Ok(vec![[p::BACKGROUND_REPEAT_OF, 0, x, y]])
    }

    /// `inset(10px round 8px)`, `circle(40% at 50% 0)`, `ellipse(50% 30%)` or `polygon(50% 0, 100% 100%, 0 100%)`.
    fn clip(&self, t: &[Token]) -> Value<Vec<Entry>> {
        let shapes = "there are `inset()`, `circle()`, `ellipse()` and `polygon()`, about the box with its border";
        let w: Vec<Vec<Token>> = words(t).into_iter().filter(|w| !is_word(w, "border-box")).collect();
        let [shape] = w.as_slice() else { return Err(format!("`{}` is not supported; {}", text_of(t), shapes)) };
        let [Token::Function(name), inside @ .., Token::Close(_)] = shape.as_slice() else { return Err(format!("`{}` is not supported; {}", text_of(t), shapes)) };
        let length = |t: &[Token]| self.length(&sum(t)?);
        let all = words(inside);
        let round = |t: &[Token]| -> Value<[i64; 3]> {
            match t {
                [Token::Ident(n)] if n == "closest-side" => Ok([CLOSEST, 0, 0]),
                [Token::Ident(n)] if n == "farthest-side" => Ok([FARTHEST, 0, 0]),
                t => { let r = length(t)?; if r[1] < 0 && r[2] <= 0 || r[2] < 0 && r[1] <= 0 { Err("a radius cannot be less than 0".to_string()) } else { Ok(r) } }
            }
        };
        let (kind, is_odd, lengths) = match name.as_str() {
            "inset" => {
                let at = all.iter().position(|w| is_word(w, "round")).unwrap_or(all.len());
                let mut out = on_sides(&all[..at].iter().map(|w| length(w)).collect::<Value<Vec<_>>>()?).ok_or("`inset()` takes one to four lengths, and then `round` with those of the corners")?;
                let corners = if at < all.len() { inside.iter().position(|t| matches!(t, Token::Ident(n) if n == "round")).map_or(&[][..], |i| trim(&inside[i + 1..])) } else { &[] };
                let parts = split(corners, '/');
                if parts.len() > 2 || at < all.len() && corners.is_empty() {
                    return Err("after `round` are one to four lengths, and after a `/` those from above".to_string());
                }
                let of = |t: &[Token]| -> Value<Vec<[i64; 3]>> {
                    let r = words(t).iter().map(|w| round(w)).collect::<Value<Vec<_>>>()?;
                    on_sides(&r).filter(|r| r.iter().all(|r| r[0] < CLOSEST)).ok_or_else(|| "after `round` are one to four lengths, and after a `/` those from above".to_string())
                };
                let across = if corners.is_empty() { vec![[LENGTH, 0, 0]; 4] } else { of(&parts[0])? };
                let down = if parts.len() == 2 { of(&parts[1])? } else { across.clone() };
                out.extend(across);
                out.extend(down);
                (INSET, false, out)
            }
            "circle" | "ellipse" => {
                let at = all.iter().position(|w| is_word(w, "at")).unwrap_or(all.len());
                let mut out = if at < all.len() { if all.len() - at > 3 { self.from_sides(&all[at + 1..])? } else { self.position(&all[at + 1..])? } } else { [[PART, 0, WHOLE as i64 / 2]; 2] }.to_vec();
                let is_circle = name == "circle";
                let radii = all[..at].iter().map(|w| round(w)).collect::<Value<Vec<_>>>()?;
                match (radii.len(), is_circle) {
                    (0, _) => out.extend(vec![[CLOSEST, 0, 0]; if is_circle { 1 } else { 2 }]),
                    (1, true) | (2, false) => out.extend(radii),
                    _ => return Err("a circle has one radius, and an ellipse has two".to_string()),
                }
                (if is_circle { ROUND } else { OVAL }, false, out)
            }
            "polygon" => {
                let mut points = split(inside, ',');
                let rule = points.first().filter(|f| matches!(f.as_slice(), [Token::Ident(n)] if n == "evenodd" || n == "nonzero")).cloned();
                if rule.is_some() {
                    points.remove(0);
                }
                let mut out = Vec::new();
                for point in &points {
                    let [x, y] = words(point).try_into().map_err(|_| format!("`{}` is no corner of a `polygon()`; each is two lengths, and a comma goes before the next one", text_of(point)))?;
                    out.extend([length(&x)?, length(&y)?]);
                }
                if points.len() < 3 {
                    return Err("a `polygon()` has at least three corners".to_string());
                }
                // The shaders look at each line for each pixel.
                if points.len() > 256 {
                    return Err(format!("this `polygon()` has {} corners, and there may be 256", points.len()));
                }
                (POLYGON, rule.is_some_and(|r| is_word(&r, "evenodd")), out)
            }
            _ => return Err(format!("`{}()` is not supported; {}", name, shapes)),
        };
        let mut out = vec![[p::CLIP, kind, i64::from(is_odd), 0]];
        out.extend(lengths.iter().map(|l| [p::CLIP_LENGTH, l[0], l[1], l[2]]));
        Ok(out)
    }

    /// `url(leaves.png)`, a file that goes into the program.
    fn picture(&self, t: &[Token]) -> Value<Vec<Entry>> {
        let [Token::Function(_), Token::Text(path), Token::Close(_)] = t else { return Err(format!("`{}` names no file", text_of(t))) };
        let (number, size) = self.files.borrow_mut().picture(path)?;
        Ok(vec![[p::GRADIENT_OF, PICTURE, number as i64, 0], [p::GRADIENT_SIZE, LENGTH, size[0] * 64, 0], [p::GRADIENT_SIZE + 1, LENGTH, size[1] * 64, 0]])
    }

    /// `linear-gradient(to right, red, blue 50%)`, `repeating-conic-gradient(from 45deg at 20% top, red 0 10deg, blue 0 20deg)`.
    fn gradient(&self, t: &[Token]) -> Value<Vec<Entry>> {
        let [Token::Function(f), inside @ .., Token::Close(_)] = t else { return Err(format!("`{}` is not supported; there are gradients, and `url()` with a file", text_of(t))) };
        if f == "url" {
            return self.picture(t);
        }
        let (kind, repeats) = match f.as_str() {
            "linear-gradient" => (LINEAR, 0),
            "radial-gradient" => (RADIAL, 0),
            "conic-gradient" => (CONIC, 0),
            "repeating-linear-gradient" => (LINEAR, REPEATS),
            "repeating-radial-gradient" => (RADIAL, REPEATS),
            "repeating-conic-gradient" => (CONIC, REPEATS),
            _ => return Err(format!("`{}()` is not supported; there are `linear-gradient()`, `radial-gradient()` and `conic-gradient()`, the same with `repeating-`, and `url()`", f)),
        };
        let parts = split(inside, ',');
        let first = parts.first().map(|p| words(p)).unwrap_or_default();
        // What comes before the colors: no color begins with a number, and none has these names.
        let has_head = match first.first().and_then(|w| w.first()) {
            Some(Token::Ident(w)) => matches!(w.as_str(), "to" | "from" | "at" | "in" | "circle" | "ellipse" | "closest-side" | "closest-corner" | "farthest-side" | "farthest-corner"),
            Some(Token::Function(f)) => matches!(f.as_str(), "calc" | "min" | "max" | "clamp"),
            Some(Token::Length(..) | Token::Percent(_) | Token::Number(_)) => !first.iter().any(|w| color(w).is_ok()),
            _ => false,
        };
        let head = if has_head { first } else { Vec::new() };
        let (space, head) = space_of(&head)?;
        let mut out = match kind {
            LINEAR => vec![[p::GRADIENT_OF, LINEAR, (way_of(&head)? * 64.0).round() as i64, 0]],
            RADIAL => self.radial(&head)?,
            _ => self.conic(&head)?,
        };
        out[0][3] += repeats;
        // Tailwind gives it only a shape until there are colors.
        let has_new = self.stops(&parts[usize::from(has_head)..], kind == CONIC, &mut out)?;
        // Without a word about it, colors that are not of a screen are mixed as light.
        out[0][3] += space.unwrap_or(if has_new { SPACE } else { 0 });
        Ok(out)
    }

    /// `circle closest-side at 50% 20%`.
    fn radial(&self, all: &[Vec<Token>]) -> Value<Vec<Entry>> {
        let at = all.iter().position(|w| is_word(w, "at")).unwrap_or(all.len());
        let (mut extent, mut is_circle, mut sizes) = (0, None, Vec::new());
        for w in &all[..at] {
            match w.as_slice() {
                [Token::Ident(n)] => match n.as_str() {
                    "circle" => is_circle = Some(true),
                    "ellipse" => is_circle = Some(false),
                    "farthest-corner" => extent = 0,
                    "closest-side" => extent = 1,
                    "farthest-side" => extent = 2,
                    "closest-corner" => extent = 3,
                    _ => return Err(format!("`{}` is no shape of a `radial-gradient()`", n)),
                },
                w => sizes.push(self.length(&sum(w)?)?),
            }
        }
        // One length is the radius of a circle.
        if sizes.len() == 1 && is_circle != Some(false) {
            if sizes[0][0] == PART {
                return Err("the radius of a circle cannot be in percent".to_string());
            }
            is_circle = Some(true);
            sizes.push(sizes[0]);
        } else if !matches!(sizes.len(), 0 | 2) || sizes.len() == 2 && is_circle == Some(true) {
            return Err("a circle has one radius, and an ellipse has two".to_string());
        }
        let mut out = vec![[p::GRADIENT_OF, RADIAL, extent, if is_circle == Some(true) { CIRCLE } else { 0 }]];
        self.middle(&all[at..], &mut out)?;
        out.extend(sizes.iter().enumerate().map(|(i, s)| [p::GRADIENT_SIZE + i as i64, s[0], s[1].max(0), s[2].max(0)]));
        Ok(out)
    }

    /// `from 45deg at 50% 20%`.
    fn conic(&self, all: &[Vec<Token>]) -> Value<Vec<Entry>> {
        let at = all.iter().position(|w| is_word(w, "at")).unwrap_or(all.len());
        let angle = match &all[..at] {
            [] => 0.0,
            [from, a] if is_word(from, "from") => turn(a)?,
            other => return Err(format!("`{}` is not supported; before the colors of a `conic-gradient()` there can be `from 45deg at 50% 20%`", text_of(&other.join(&Token::Space)))),
        };
        let mut out = vec![[p::GRADIENT_OF, CONIC, (angle * 64.0).round() as i64, 0]];
        self.middle(&all[at..], &mut out)?;
        Ok(out)
    }

    /// `at 50% 20%`, or nothing.
    fn middle(&self, at: &[Vec<Token>], out: &mut Vec<Entry>) -> Value<()> {
        if !at.is_empty() {
            let place = self.position(&at[1..])?;
            out.extend((0..2).map(|i| [p::GRADIENT_AT + i as i64, place[i][0], place[i][1], place[i][2]]));
        }
        Ok(())
    }

    /// Returns whether one of the colors is not of a screen, such as `oklch()`.
    fn stops(&self, parts: &[Vec<Token>], is_conic: bool, out: &mut Vec<Entry>) -> Value<bool> {
        let place = |t: &[Token]| -> Value<[i64; 3]> {
            let s = sum(t)?;
            let own = Sum { degrees: 0.0, percent: s.percent + if is_conic { s.degrees / 3.6 } else { 0.0 }, ..s };
            if is_conic && (Sum { percent: 0.0, ..own }) != Sum::default() {
                return Err(format!("`{}` is no place in a `conic-gradient()`; there are angles and percentages", text_of(t)));
            }
            self.length(&if is_conic { own } else { s })
        };
        let mut has_new = false;
        let mut was_hint = true;
        for (i, s) in parts.iter().enumerate() {
            let w = words(s);
            let is_color = |t: &[Token]| !matches!(t, [Token::Percent(_) | Token::Length(..) | Token::Number(_)]) && !matches!(t, [Token::Function(f), ..] if matches!(f.as_str(), "calc" | "min" | "max" | "clamp"));
            let places: Vec<[i64; 3]> = w.iter().filter(|t| !is_color(t)).map(|t| place(t)).collect::<Value<_>>()?;
            let Some(c) = w.iter().find(|t| is_color(t)) else {
                // Where the colors before and after it are half and half.
                let [at] = places.as_slice() else { return Err("a color of a gradient is missing".to_string()) };
                if was_hint || i + 1 == parts.len() {
                    return Err(format!("`{}` has to be between two colors, or after one", text_of(s)));
                }
                was_hint = true;
                out.push([p::HINT, at[0], at[1], at[2]]);
                continue;
            };
            was_hint = false;
            if places.len() > 2 || w.iter().filter(|t| is_color(t)).count() > 1 {
                return Err(format!("`{}` is not supported; a color of a gradient can have two places, and a comma goes before the next one", text_of(s)));
            }
            let light = if let Ok(Err(c)) = plain_color(c) { Some([p::STOP_LIGHT, millionths(c.l), millionths(c.a), millionths(c.b)]) } else { None };
            has_new |= light.is_some();
            let (kind, c) = color(c)?;
            for i in 0..places.len().max(1) {
                out.push([p::STOP, kind, c, 0]);
                out.extend(light);
                out.extend(places.get(i).map(|at| [p::STOP_AT, at[0], at[1], at[2]]));
            }
        }
        Ok(has_new)
    }

    /// Two lengths for x and y, of which each can be a word: `top`, `left 20px`, `center`.
    fn position(&self, v: &[Vec<Token>]) -> Value<[[i64; 3]; 2]> {
        let middle = || vec![Token::Percent(50.0)];
        let is = |w: &[Token], names: [&str; 2]| matches!(w, [Token::Ident(n)] if names.contains(&n.as_str()));
        let (mut x, mut y) = match v {
            [one] if is(one, ["top", "bottom"]) => (middle(), one.clone()),
            [one] => (one.clone(), middle()),
            [a, b] => (a.clone(), b.clone()),
            _ => return Err("a place is one or two lengths or words, such as `top left` or `50% 20px`".to_string()),
        };
        if is(&x, ["top", "bottom"]) || is(&y, ["left", "right"]) {
            std::mem::swap(&mut x, &mut y);
        }
        let one = |w: &[Token], names: [&str; 2]| -> Value<[i64; 3]> {
            match w {
                [Token::Ident(n)] if n == names[0] => Ok([PART, 0, 0]),
                [Token::Ident(n)] if n == names[1] => Ok([PART, 0, WHOLE as i64]),
                [Token::Ident(n)] if n == "center" => Ok([PART, 0, WHOLE as i64 / 2]),
                _ => self.length(&sum(w)?),
            }
        };
        Ok([one(&x, ["left", "right"])?, one(&y, ["top", "bottom"])?])
    }

    fn set_position(&mut self, id: i64, v: &[Vec<Token>]) -> Value<()> {
        let at = self.position(v)?;
        self.values.insert(id, (0..2).map(|i| [id + i as i64, at[i][0], at[i][1], at[i][2]]).collect());
        Ok(())
    }

    /// In pixels.
    fn depth(&self, t: &[Token]) -> Value<f64> {
        Ok(self.fixed(t)? as f64 / 64.0)
    }

    fn move_by(&self, x: &[Token], y: &[Token], z: f64) -> Value<Vec<Entry>> {
        let (x, y) = (self.length(&sum(x)?)?, self.length(&sum(y)?)?);
        Ok(vec![[p::MOVE, MOVE_BY, millionths(z), 0], [p::MOVE_TO, x[0], x[1], x[2]], [p::MOVE_TO + 1, y[0], y[1], y[2]]])
    }

    fn translate(&mut self, t: &[Token]) -> Value<()> {
        let mut out = vec![[p::TRANSLATE, 1, 0, 0]];
        if !is_none(t) {
            let v = words(t);
            if v.len() > 3 {
                return Err("it takes one to three lengths".to_string());
            }
            let zero = vec![Token::Number(0.0)];
            let z = v.get(2).map_or(Ok(0.0), |z| self.depth(z))?;
            out.extend(self.move_by(&v[0], v.get(1).unwrap_or(&zero), z)?);
        }
        self.values.insert(p::TRANSLATE, out);
        Ok(())
    }

    fn rotate(&mut self, t: &[Token]) -> Value<()> {
        let mut out = vec![[p::ROTATE, 1, 0, 0]];
        if !is_none(t) {
            let v = words(t);
            let axis = |w: &[Token]| match w {
                [Token::Ident(n)] => ["x", "y", "z"].iter().position(|a| n.eq_ignore_ascii_case(a)).map(|i| TURN_X + i as i64),
                _ => None,
            };
            match v.as_slice() {
                [a] => out.push([p::MOVE, TURN_X + 2, millionths(turn(a)?), 0]),
                [a, b] if axis(a).is_some() => out.push([p::MOVE, axis(a).unwrap_or(TURN_X), millionths(turn(b)?), 0]),
                [a, b] if axis(b).is_some() => out.push([p::MOVE, axis(b).unwrap_or(TURN_X), millionths(turn(a)?), 0]),
                [x, y, z, a] | [a, x, y, z] if turn(a).is_ok() && factor(x).is_ok() => out.extend(around([x, y, z], a)?),
                _ => return Err("it takes an angle such as `45deg`, and before it `x`, `y`, `z` or the three numbers of an axis".to_string()),
            }
        }
        self.values.insert(p::ROTATE, out);
        Ok(())
    }

    fn scale(&mut self, t: &[Token]) -> Value<()> {
        let mut out = vec![[p::SCALE, 1, 0, 0]];
        if !is_none(t) {
            let v: Vec<f64> = words(t).iter().map(|w| factor(w)).collect::<Value<_>>()?;
            match v.as_slice() {
                [a] => out.extend(scale_by(*a, *a, 1.0)),
                [a, b] => out.extend(scale_by(*a, *b, 1.0)),
                [a, b, c] => out.extend(scale_by(*a, *b, *c)),
                _ => return Err("it takes one to three numbers".to_string()),
            }
        }
        self.values.insert(p::SCALE, out);
        Ok(())
    }

    fn transform(&mut self, t: &[Token]) -> Value<()> {
        let mut out = vec![[p::TRANSFORM, 1, 0, 0]];
        for w in if is_none(t) { Vec::new() } else { words(t) } {
            let [Token::Function(f), inside @ .., Token::Close(_)] = w.as_slice() else { return Err(format!("`{}` is no function of `transform`", text_of(&w))) };
            let args = split(inside, ',');
            let zero = [Token::Number(0.0)];
            let one = |kind: i64, x: f64| [p::MOVE, kind, millionths(x), 0];
            match (f.as_str(), args.as_slice()) {
                ("translate", [x]) | ("translatex", [x]) => out.extend(self.move_by(x, &zero, 0.0)?),
                ("translate", [x, y]) => out.extend(self.move_by(x, y, 0.0)?),
                ("translatey", [y]) => out.extend(self.move_by(&zero, y, 0.0)?),
                ("translatez", [z]) => out.extend(self.move_by(&zero, &zero, self.depth(z)?)?),
                ("translate3d", [x, y, z]) => out.extend(self.move_by(x, y, self.depth(z)?)?),
                ("scale", [x]) => out.extend(scale_by(factor(x)?, factor(x)?, 1.0)),
                ("scale", [x, y]) => out.extend(scale_by(factor(x)?, factor(y)?, 1.0)),
                ("scalex", [x]) => out.extend(scale_by(factor(x)?, 1.0, 1.0)),
                ("scaley", [y]) => out.extend(scale_by(1.0, factor(y)?, 1.0)),
                ("scalez", [z]) => out.extend(scale_by(1.0, 1.0, factor(z)?)),
                ("scale3d", [x, y, z]) => out.extend(scale_by(factor(x)?, factor(y)?, factor(z)?)),
                ("rotate" | "rotatez", [a]) => out.push(one(TURN_X + 2, turn(a)?)),
                ("rotatex", [a]) => out.push(one(TURN_X, turn(a)?)),
                ("rotatey", [a]) => out.push(one(TURN_X + 1, turn(a)?)),
                ("rotate3d", [x, y, z, a]) => out.extend(around([x, y, z], a)?),
                ("skewx", [x]) => out.push(one(SKEW_X, turn(x)?)),
                ("skewy", [y]) => out.push(one(SKEW_X + 1, turn(y)?)),
                ("skew", [x]) => out.push(one(SKEW, turn(x)?)),
                ("skew", [x, y]) => out.push([p::MOVE, SKEW, millionths(turn(x)?), millionths(turn(y)?)]),
                ("perspective", [d]) if matches!(d.as_slice(), [Token::Ident(n)] if n == "none") => out.push(one(DEPTH, 0.0)),
                // As in browsers, nobody is nearer than a pixel.
                ("perspective", [d]) => out.push(one(DEPTH, self.depth(d)?.max(1.0))),
                ("matrix", [_, _, _, _, _, _]) => {
                    let v: Vec<f64> = args.iter().map(|x| factor(x)).collect::<Value<_>>()?;
                    out.extend(matrix(MATRIX, [v[0], v[2], 0.0, v[4], v[1], v[3], 0.0, v[5], 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]));
                }
                // CSS has them column by column.
                ("matrix3d", v) if v.len() == 16 => {
                    let v: Vec<f64> = v.iter().map(|x| factor(x)).collect::<Value<_>>()?;
                    out.extend(matrix(DEEP_MATRIX, std::array::from_fn(|i| v[i % 4 * 4 + i / 4])));
                }
                ("matrix", _) => return Err("`matrix()` takes six numbers".to_string()),
                ("matrix3d", _) => return Err("`matrix3d()` takes sixteen numbers".to_string()),
                ("translate" | "translatex" | "translatey" | "translatez" | "translate3d" | "scale" | "scalex" | "scaley" | "scalez" | "scale3d" | "rotate" | "rotatex" | "rotatey" | "rotatez"
                    | "rotate3d" | "skew" | "skewx" | "skewy" | "perspective", _) => return Err(format!("`{}()` takes another number of values", f)),
                _ => return Err(format!("`{}()` is not supported in `transform`", f)),
            }
        }
        self.values.insert(p::TRANSFORM, out);
        Ok(())
    }

    fn filter(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let mut out = vec![[id, 1, 0, 0]];
        for w in if is_none(t) { Vec::new() } else { words(t) } {
            let [Token::Function(f), inside @ .., Token::Close(_)] = w.as_slice() else { return Err(format!("`{}` is no function of a filter", text_of(&w))) };
            let inside = trim(inside);
            let kind = match f.as_str() {
                "blur" => 1,
                "brightness" => 2,
                "contrast" => 3,
                "grayscale" => 4,
                "hue-rotate" => 5,
                "invert" => 6,
                "saturate" => 7,
                "sepia" => 8,
                "opacity" => 9,
                "drop-shadow" => DROP_SHADOW,
                _ => return Err(format!("`{}()` is not supported in a filter", f)),
            };
            if kind == DROP_SHADOW {
                let (mut lengths, mut of) = (Vec::new(), (CURRENT, 255));
                for w in words(inside) {
                    match w.as_slice() {
                        [Token::Number(_) | Token::Length(..)] => lengths.push(self.fixed(&w)?),
                        [Token::Function(f), ..] if f == "calc" => lengths.push(self.fixed(&w)?),
                        _ => of = color(&w)?,
                    }
                }
                let (x, y, blur) = match lengths.as_slice() {
                    [x, y] => (*x, *y, 0),
                    [x, y, blur] if *blur >= 0 => (*x, *y, *blur),
                    _ => return Err("a `drop-shadow()` has two or three lengths, `0 1px 2px`, and a color".to_string()),
                };
                out.extend([[p::FUNCTION, kind, millionths(blur as f64 / 64.0), 0], [p::FUNCTION_AT, 0, x, y], [p::FUNCTION_COLOR, of.0, of.1, 0]]);
                continue;
            }
            let amount = match f.as_str() {
                "blur" if inside.is_empty() => 0.0,
                "blur" => self.depth(inside)?,
                "hue-rotate" if inside.is_empty() => 0.0,
                "hue-rotate" => turn(inside)?,
                _ if inside.is_empty() => 1.0,
                "grayscale" | "invert" | "sepia" | "opacity" => factor(inside)?.min(1.0),
                _ => factor(inside)?,
            };
            if amount < 0.0 && f != "hue-rotate" {
                return Err(format!("`{}()` cannot be less than 0", f));
            }
            out.push([p::FUNCTION, kind, millionths(amount), 0]);
        }
        self.values.insert(id, out);
        Ok(())
    }

    /// A list of numbers, or of easings, as a part of `transition` or `animation`.
    fn set_items(&mut self, id: i64, items: Vec<Entry>) {
        self.values.insert(id, [vec![[id, 0, 0, 0]], items].concat());
    }

    fn set_list(&mut self, id: i64, t: &[Token], one: fn(&[Token]) -> Value<i64>) -> Value<()> {
        let items = split(t, ',').iter().map(|x| one(x).map(|n| [p::ITEM, 0, n, 0])).collect::<Value<_>>()?;
        self.set_items(id, items);
        Ok(())
    }

    fn set_eases(&mut self, id: i64, t: &[Token]) -> Value<()> {
        let items = split(t, ',').iter().map(|x| easing(x)).collect::<Value<Vec<_>>>()?;
        self.set_items(id, items.concat());
        Ok(())
    }

    /// The names of properties, each with its place: one that nothing here has is left out, and the times
    /// of the others stay theirs.
    fn set_changes(&mut self, names: &[Vec<Token>]) -> Value<()> {
        let mut items = Vec::new();
        for (i, name) in names.iter().enumerate() {
            match name.as_slice() {
                [Token::Ident(n)] if n == "none" && names.len() == 1 => {}
                [Token::Ident(n)] => items.extend(changing(&n.to_ascii_lowercase()).into_iter().map(|what| [p::ITEM, i as i64, what, 0])),
                _ => return Err(format!("`{}` is no name of a property", text_of(name))),
            }
        }
        self.set_items(p::CHANGES, items);
        Ok(())
    }

    /// `opacity 0.2s ease-in 0.1s, transform 1s`.
    fn transition(&mut self, t: &[Token]) -> Value<()> {
        let (mut names, mut times, mut eases, mut delays) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
        for one in split(t, ',') {
            let (mut name, mut ease, mut own) = (vec![Token::Ident("all".to_string())], easing(&[Token::Ident("ease".to_string())])?, Vec::new());
            for w in words(&one) {
                if is_time(&w) {
                    own.push(time(&w)?);
                } else if let Ok(e) = easing(&w) {
                    ease = e;
                } else if !matches!(w.as_slice(), [Token::Ident(n)] if n == "normal" || n == "allow-discrete") {
                    if matches!(w.as_slice(), [Token::Function(_), ..]) {
                        return easing(&w).map(|_| ());
                    }
                    name = w;
                }
            }
            names.push(name);
            times.push([p::ITEM, 0, own.first().copied().unwrap_or(0).max(0), 0]);
            delays.push([p::ITEM, 0, own.get(1).copied().unwrap_or(0), 0]);
            eases.extend(ease);
        }
        self.set_changes(&names)?;
        self.set_items(p::CHANGE_TIME, times);
        self.set_items(p::CHANGE_EASE, eases);
        self.set_items(p::CHANGE_DELAY, delays);
        Ok(())
    }

    /// `spin 1s linear infinite, pulse 2s`.
    fn animation(&mut self, t: &[Token]) -> Value<()> {
        let mut names = Vec::new();
        // Time, easing, delay, count, direction, fill and whether it is paused, in the order of the numbers.
        let mut lists: [Vec<Entry>; 7] = Default::default();
        for one in split(t, ',') {
            let (mut name, mut ease, mut own) = (None, easing(&[Token::Ident("ease".to_string())])?, Vec::new());
            let (mut count, mut way, mut fill, mut paused) = (1_000_000, 0, 0, 0);
            for w in words(&one) {
                if is_time(&w) {
                    own.push(time(&w)?);
                } else if let Ok(e) = easing(&w) {
                    ease = e;
                } else if let Ok(n) = run_count(&w) {
                    count = n;
                } else if let Ok(n) = direction(&w) {
                    way = n;
                } else if let Ok(n) = fill_mode(&w) {
                    fill = n;
                } else if let Ok(n) = play_state(&w) {
                    paused = n;
                } else {
                    match w.as_slice() {
                        [Token::Ident(n) | Token::Text(n)] => name = Some(n.clone()),
                        [Token::Function(_), ..] => return easing(&w).map(|_| ()),
                        _ => return Err(format!("`{}` is nothing that an animation has", text_of(&w))),
                    }
                }
            }
            names.push(name);
            let numbers = [own.first().copied().unwrap_or(0).max(0), 0, own.get(1).copied().unwrap_or(0), count, way, fill, paused];
            for (i, n) in numbers.into_iter().enumerate() {
                if i == 1 { lists[i].extend(&ease) } else { lists[i].push([p::ITEM, 0, n, 0]) }
            }
        }
        self.names = Some(names);
        for (i, items) in lists.into_iter().enumerate() {
            self.set_items(p::FRAMES_TIME + i as i64, items);
        }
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
            "z-index" => if word == "auto" { self.put(p::LEVEL, 1, 0, 0) } else { self.number(p::LEVEL, (sum(t)?.number as i64).clamp(-1_000_000, 1_000_000)) },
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
            "container-type" => self.number(p::CONTAINER, match word.as_str() { "normal" => 0, "inline-size" => 1, _ => return not("`inline-size` and `normal`") }),
            "container-name" => {
                let [Token::Ident(n)] = t else { return not("one name, or `none`") };
                self.number(p::CONTAINER_NAME, css::container(if word == "none" { "" } else { n }));
            }
            "container" => {
                let parts = split(t, '/');
                self.set("container-name", trim(&parts[0]))?;
                self.set("container-type", parts.get(1).map_or(&[Token::Ident("normal".to_string())][..], |w| trim(w)))?;
            }
            "position" => self.number(p::ABSOLUTE, match word.as_str() { "absolute" => 1, "relative" => 2, "sticky" => 3, "static" => 0, _ => return not("`relative`, `absolute` and `sticky`") }),
            "overflow" => self.both([p::CLIPS, p::CLIPS_BELOW], t, Self::set_overflow)?,
            "overflow-x" => self.set_overflow(p::CLIPS, t)?,
            "overflow-y" => self.set_overflow(p::CLIPS_BELOW, t)?,
            "box-sizing" => if word != "border-box" { return not("`border-box`") },
            "visibility" => self.number(p::INVISIBLE, match word.as_str() { "visible" => 0, "hidden" => 1, _ => return not("`visible` and `hidden`") }),
            "color" => self.set_color(p::COLOR, t)?,
            "font-size" => {
                let c = calc(t)?;
                if c.has(&|s| s.percent != 0.0) {
                    return Err("it cannot be in percent; there are `rem`, `px` and `vw`".to_string());
                }
                // How large it is for who has letters of the usual size. The program lets it grow.
                match c.usual().map(|s| s.usual()).filter(|s| matches!(s.only(), Some(1 | PARTS))) {
                    Some(s) => {
                        self.font = Some(to_64(s.px) as f64 / 64.0);
                        self.number(p::FONT_SIZE, to_64(s.px));
                    }
                    None => {
                        let s = match c.grown() { Calc::Sum(s) => self.length(&s)?, c => self.computed(&c)? };
                        self.font = None;
                        self.put(p::FONT_SIZE, s[0], s[1], s[2]);
                    }
                }
            }
            "line-height" => {
                if word == "normal" {
                    self.put(p::LINE_HEIGHT, TIMES, 1200000, 0);
                } else {
                    let s = sum(t)?;
                    let times = s.number + s.em + s.percent / 100.0;
                    if s.px != 0.0 || s.rem != 0.0 || s == Sum::default() && matches!(t, [Token::Length(..)]) {
                        self.put(p::LINE_HEIGHT, LENGTH, self.fixed(t)?, 0);
                    } else {
                        self.put(p::LINE_HEIGHT, if s.is_number() { TIMES } else { TIMES_HERE }, (times * 1e6).round() as i64, 0);
                    }
                }
            }
            "letter-spacing" => {
                let s = if word == "normal" { Sum::default() } else { sum(t)? };
                if s.em != 0.0 && s.px == 0.0 && s.rem == 0.0 {
                    self.put(p::SPACING, TIMES, (s.em * 1e6).round() as i64, 0);
                } else {
                    let px = self.plain(&s)?;
                    self.put(p::SPACING, LENGTH, px[1], 0);
                }
            }
            "white-space" => self.number(p::WHITE_SPACE, match word.as_str() { "normal" => 0, "nowrap" => 1, "pre-wrap" => 2, _ => return not("`normal`, `nowrap` and `pre-wrap`") }),
            // A word that is longer than its line always breaks.
            "overflow-wrap" => if word != "break-word" { return not("`break-word`") },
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
            "font-family" => self.font_family(t)?,
            "background-color" => self.set_color(p::BACKGROUND, t)?,
            "background-image" => self.gradients(t)?,
            "background" => self.background(t)?,
            "background-size" => self.backgrounds(p::BACKGROUND_SIZE, t, Self::background_size)?,
            "background-position" => self.backgrounds(p::BACKGROUND_AT, t, Self::background_at)?,
            "background-repeat" => self.backgrounds(p::BACKGROUND_REPEAT, t, Self::background_repeat)?,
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
            "object-fit" => self.number(p::FIT, match word.as_str() { "fill" => 0, "contain" => 1, "cover" => 2, "none" => 3, "scale-down" => 4, _ => return not("`fill`, `contain`, `cover`, `none` and `scale-down`") }),
            "object-position" => self.place(p::FIT_AT, t)?,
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
            "translate" => self.translate(t)?,
            "rotate" => self.rotate(t)?,
            "scale" => self.scale(t)?,
            "transform" => self.transform(t)?,
            "transform-origin" => {
                let v = words(t);
                let (place, depth) = if v.len() == 3 { (&v[..2], self.fixed(&v[2])?) } else { (&v[..], 0) };
                self.set_position(p::ORIGIN, place)?;
                if depth != 0 {
                    self.values.entry(p::ORIGIN).or_default().push([p::ORIGIN_DEPTH, 0, depth, 0]);
                }
            }
            "perspective" => {
                let x = if word == "none" { 0 } else { self.fixed(t)?.max(64) };
                self.put(p::PERSPECTIVE, LENGTH, x, 0);
            }
            "perspective-origin" => self.set_position(p::PERSPECTIVE_ORIGIN, &words(t))?,
            "transform-style" => self.number(p::KEEPS_DEPTH, match word.as_str() { "preserve-3d" => 1, "flat" => 0, _ => return not("`flat` and `preserve-3d`") }),
            "backface-visibility" => self.number(p::HIDES_BACK, match word.as_str() { "hidden" => 1, "visible" => 0, _ => return not("`visible` and `hidden`") }),
            "filter" => self.filter(p::FILTER, t)?,
            "backdrop-filter" | "-webkit-backdrop-filter" => self.filter(p::BACKDROP, t)?,
            "refraction" | "-saanru-refraction" => {
                let x = if word == "none" { 0 } else { self.fixed(t)?.max(0) };
                self.put(p::REFRACTION, LENGTH, x, 0);
            }
            "transition" => self.transition(t)?,
            "transition-property" => self.set_changes(&split(t, ','))?,
            "transition-duration" => self.set_list(p::CHANGE_TIME, t, duration)?,
            "transition-timing-function" => self.set_eases(p::CHANGE_EASE, t)?,
            "transition-delay" => self.set_list(p::CHANGE_DELAY, t, time)?,
            "animation" => self.animation(t)?,
            "animation-name" => {
                self.names = Some(split(t, ',').iter().map(|n| match n.as_slice() {
                    [Token::Ident(n)] if n == "none" => Ok(None),
                    [Token::Ident(n) | Token::Text(n)] => Ok(Some(n.clone())),
                    _ => Err(format!("`{}` is no name of `@keyframes`", text_of(n))),
                }).collect::<Value<_>>()?);
            }
            "animation-duration" => self.set_list(p::FRAMES_TIME, t, duration)?,
            "animation-timing-function" => self.set_eases(p::FRAMES_EASE, t)?,
            "animation-delay" => self.set_list(p::FRAMES_DELAY, t, time)?,
            "animation-iteration-count" => self.set_list(p::FRAMES_COUNT, t, run_count)?,
            "animation-direction" => self.set_list(p::FRAMES_WAY, t, direction)?,
            "animation-fill-mode" => self.set_list(p::FRAMES_FILL, t, fill_mode)?,
            "animation-play-state" => self.set_list(p::FRAMES_PAUSED, t, play_state)?,
            "pointer-events" => self.number(p::NO_POINTER, match word.as_str() { "none" => 1, "auto" => 0, _ => return not("`auto` and `none`") }),
            "user-select" | "-webkit-user-select" => self.number(p::SELECT, match word.as_str() { "auto" => 0, "text" => 1, "all" => 2, "none" => 3, _ => return not("`auto`, `text`, `all` and `none`") }),
            "clip-path" | "-webkit-clip-path" => {
                let v = if is_none(t) { vec![[p::CLIP, 0, 0, 0]] } else { self.clip(t)? };
                self.values.insert(p::CLIP, v);
            }
            "mix-blend-mode" => self.number(p::BLEND, one_of(t, &BLENDS)?),
            "isolation" => self.number(p::ISOLATES, one_of(t, &["auto", "isolate"])?),
            "background-blend-mode" => {
                let modes = split(t, ',').iter().map(|m| one_of(m, &BLENDS[..16])).collect::<Value<Vec<_>>>()?;
                // Nothing but `normal` is none.
                let modes = if modes.iter().all(|m| *m == 0) { &[0][..] } else { &modes };
                self.values.insert(p::BACKGROUND_BLEND, modes.iter().enumerate().map(|(i, m)| [p::BACKGROUND_BLEND, 0, *m, i as i64]).collect());
            }
            // Tailwind writes these next to others. They change nothing here.
            "transition-behavior" | "will-change" => {}
            "-webkit-box-orient" | "-webkit-font-smoothing" | "-moz-osx-font-smoothing" | "--tw" => {}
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

    /// `center`, `right top`, `25% 10px`, `right 10px bottom 5px`: how far something is from the
    /// left and the upper edge, where a percentage is one of the room that is left.
    fn place(&mut self, id: i64, t: &[Token]) -> Value<()> {
        // Which way it goes, and the edge that it is about.
        let edge = |w: &[Token]| match w {
            [Token::Ident(w)] => match w.as_str() {
                "left" => Some((Some(0), 0)),
                "right" => Some((Some(0), WHOLE as i64)),
                "top" => Some((Some(1), 0)),
                "bottom" => Some((Some(1), WHOLE as i64)),
                "center" => Some((None, WHOLE as i64 / 2)),
                _ => None,
            },
            _ => None,
        };
        let bad = || format!("`{}` is no place that is supported", text_of(t));
        let w = words(t);
        let mut found: [Option<[i64; 3]>; 2] = [None, None];
        if let [a, x, b, y] = w.as_slice() {
            for (e, by) in [(a, x), (b, y)] {
                let (Some((Some(axis), far)), None) = (edge(e), edge(by)) else { return Err(bad()) };
                let s = self.plain(&sum(by)?)?;
                found[axis] = Some(if far == 0 { [PART, s[1], s[2]] } else { [PART, -s[1], far - s[2]] });
            }
        } else {
            if w.is_empty() || w.len() > 2 {
                return Err(bad());
            }
            // `top left` is `left top`.
            let is_turned = w.len() == 2 && (edge(&w[0]).is_some_and(|e| e.0 == Some(1)) || edge(&w[1]).is_some_and(|e| e.0 == Some(0)));
            for (i, one) in w.iter().enumerate() {
                let axis = if is_turned { 1 - i } else { i };
                match edge(one) {
                    Some((own, part)) if own.is_none_or(|o| o == axis || w.len() == 1) => found[own.unwrap_or(axis)] = Some([PART, 0, part]),
                    Some(_) => return Err(bad()),
                    None if is_turned => return Err(bad()),
                    None => {
                        let s = self.length(&sum(one)?)?;
                        found[axis] = Some(if s[0] == LENGTH { [PART, s[1], 0] } else { s });
                    }
                }
            }
        }
        for (axis, s) in found.into_iter().enumerate() {
            let s = s.unwrap_or([PART, 0, WHOLE as i64 / 2]);
            self.put(id + axis as i64, s[0], s[1], s[2]);
        }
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

fn is_word(t: &[Token], name: &str) -> bool {
    matches!(t, [Token::Ident(n)] if n.eq_ignore_ascii_case(name))
}

/// One to four values for the sides, clockwise from above.
fn on_sides(v: &[[i64; 3]]) -> Option<Vec<[i64; 3]>> {
    let at = |i: usize| v.get(i).copied();
    let (top, right) = (at(0)?, at(1).or(at(0))?);
    (v.len() <= 4).then(|| vec![top, right, at(2).unwrap_or(top), at(3).unwrap_or(right)])
}

/// In what the colors of a gradient are mixed, as bits of `GRADIENT_OF`, if it says that, and what else it says.
fn space_of(head: &[Vec<Token>]) -> Value<(Option<i64>, Vec<Vec<Token>>)> {
    let Some(at) = head.iter().position(|w| is_word(w, "in")) else { return Ok((None, head.to_vec())) };
    let space = head.get(at + 1).ok_or("the name of a color space is missing after `in`")?;
    let number = one_of(space, &SPACES)?;
    let (mut end, mut hue) = (at + 2, 0);
    if number > 1 && head.get(at + 3).is_some_and(|w| is_word(w, "hue")) {
        hue = one_of(&head[at + 2], &HUES)?;
        end = at + 4;
    }
    Ok((Some(number * SPACE + hue * HUE), [&head[..at], &head[end..]].concat()))
}

/// The angle of a `linear-gradient()`.
fn way_of(head: &[Vec<Token>]) -> Value<f64> {
    if head.is_empty() {
        return Ok(180.0);
    }
    if let [a] = head {
        return turn(a);
    }
    let has = |name: &str| head.iter().any(|w| is_word(w, name)) as i32;
    // Into a corner it depends on the size of the box: `std/ui/style.snru` knows 1,000 and more as that.
    Ok(match (head.len(), has("to"), has("right") - has("left"), has("bottom") - has("top")) {
        (2, 1, 0, -1) => 0.0,
        (2, 1, 1, 0) => 90.0,
        (2, 1, 0, 1) => 180.0,
        (2, 1, -1, 0) => 270.0,
        (3, 1, 1, -1) => 1045.0,
        (3, 1, 1, 1) => 1135.0,
        (3, 1, -1, 1) => 1225.0,
        (3, 1, -1, -1) => 1315.0,
        _ => return Err(format!("`{}` is no direction of a gradient, such as `45deg` or `to right`", text_of(&head.join(&Token::Space)))),
    })
}

/// What a list of functions is without any. Tailwind can leave a place for each, and nothing in them.
fn is_none(t: &[Token]) -> bool {
    t.is_empty() || matches!(t, [Token::Ident(w)] if w == "none")
}

fn millionths(x: f64) -> i64 {
    (x.clamp(-1e12, 1e12) * 1e6).round() as i64
}

/// 1 is 100%.
fn factor(t: &[Token]) -> Value<f64> {
    let s = sum(t)?;
    if (Sum { number: 0.0, percent: 0.0, ..s }) != Sum::default() {
        return Err(format!("`{}` has to be a number or a percentage", text_of(t)));
    }
    Ok(s.number + s.percent / 100.0)
}

fn billionths(x: f64) -> i64 {
    (x.clamp(-9e9, 9e9) * 1e9).round() as i64
}

fn scale_by(x: f64, y: f64, z: f64) -> Vec<Entry> {
    let mut out = vec![[p::MOVE, SCALE_BY, millionths(x), millionths(y)]];
    if z != 1.0 {
        out.push([p::MOVE_MORE, 2, billionths(z), 0]);
    }
    out
}

/// Its numbers row by row.
fn matrix(kind: i64, v: [f64; 16]) -> Vec<Entry> {
    let mut out = vec![[p::MOVE, kind, 0, 0]];
    out.extend((0..8).map(|i| [p::MOVE_MORE, i as i64 * 2, billionths(v[i * 2]), billionths(v[i * 2 + 1])]));
    out
}

/// An angle in degrees.
fn turn(t: &[Token]) -> Value<f64> {
    let s = sum(t)?;
    if (Sum { degrees: 0.0, ..s }) != Sum::default() {
        return Err(format!("`{}` is no angle, such as `45deg`", text_of(t)));
    }
    Ok(s.degrees)
}

/// A turn around an axis of any length. Around one without a length nothing turns.
fn around(axis: [&Vec<Token>; 3], angle: &[Token]) -> Value<Vec<Entry>> {
    let v: Vec<f64> = axis.iter().map(|x| factor(x)).collect::<Value<_>>()?;
    let angle = turn(angle)?;
    let mut parts = v.iter().enumerate().filter(|(_, x)| **x != 0.0);
    Ok(match (parts.next(), parts.next()) {
        (None, _) => vec![[p::MOVE, TURN_X + 2, 0, 0]],
        (Some((i, x)), None) if *x > 0.0 => vec![[p::MOVE, TURN_X + i as i64, millionths(angle), 0]],
        _ => {
            // Only its direction counts, so no axis is too short for the numbers of the table.
            let long = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            vec![[p::MOVE, TURN, millionths(angle), 0], [p::MOVE_MORE, 0, billionths(v[0] / long), billionths(v[1] / long)], [p::MOVE_MORE, 2, billionths(v[2] / long), 0]]
        }
    })
}

fn is_time(t: &[Token]) -> bool {
    matches!(t, [Token::Length(_, u)] if u == "s" || u == "ms") || matches!(t, [Token::Function(f), ..] if f == "calc")
}

/// In microseconds.
fn time(t: &[Token]) -> Value<i64> {
    let s = sum(t)?;
    if (Sum { seconds: 0.0, ..s }) != Sum::default() {
        return Err(format!("`{}` is no time, such as `200ms`", text_of(t)));
    }
    Ok(millionths(s.seconds))
}

fn duration(t: &[Token]) -> Value<i64> {
    time(t).and_then(|x| if x < 0 { Err("it cannot be less than 0".to_string()) } else { Ok(x) })
}

fn one_of(t: &[Token], names: &[&str]) -> Value<i64> {
    let at = if let [Token::Ident(w)] = t { names.iter().position(|n| w.eq_ignore_ascii_case(n)) } else { None };
    at.map(|i| i as i64).ok_or_else(|| format!("`{}` is not supported; there is `{}`", text_of(t), names.join("`, `")))
}

/// In 1/1000000, or less than 0 for `infinite`.
fn run_count(t: &[Token]) -> Value<i64> {
    if one_of(t, &["infinite"]).is_ok() {
        return Ok(-1_000_000);
    }
    match sum(t) {
        Ok(s) if s.is_number() && s.number >= 0.0 && !matches!(t, [Token::Length(..) | Token::Percent(_)]) => Ok(millionths(s.number)),
        _ => Err(format!("`{}` is not supported; there are numbers and `infinite`", text_of(t))),
    }
}

fn direction(t: &[Token]) -> Value<i64> {
    one_of(t, &["normal", "reverse", "alternate", "alternate-reverse"])
}

fn fill_mode(t: &[Token]) -> Value<i64> {
    one_of(t, &["none", "forwards", "backwards", "both"])
}

fn play_state(t: &[Token]) -> Value<i64> {
    one_of(t, &["running", "paused"])
}

/// The entries for an easing: its kind with two numbers, two more, and the points of a `linear()`.
fn easing(t: &[Token]) -> Value<Vec<Entry>> {
    let of = |kind: i64, x: [f64; 4]| {
        let x = x.map(millionths);
        vec![[p::EASE, kind, x[0], x[1]], [p::EASE_MORE, 0, x[2], x[3]]]
    };
    let bad = || format!("`{}` is no easing that is supported", text_of(t));
    match t {
        [Token::Ident(w)] => Ok(match w.to_ascii_lowercase().as_str() {
            "linear" => of(0, [0.0, 0.0, 1.0, 1.0]),
            "ease" => of(0, [0.25, 0.1, 0.25, 1.0]),
            "ease-in" => of(0, [0.42, 0.0, 1.0, 1.0]),
            "ease-out" => of(0, [0.0, 0.0, 0.58, 1.0]),
            "ease-in-out" => of(0, [0.42, 0.0, 0.58, 1.0]),
            "step-start" => of(1, [1.0, 1.0, 0.0, 0.0]),
            "step-end" => of(1, [1.0, 0.0, 0.0, 0.0]),
            _ => return Err(bad()),
        }),
        [Token::Function(f), inside @ .., Token::Close(_)] => {
            let args = split(inside, ',');
            match f.as_str() {
                "cubic-bezier" => {
                    let x: Vec<f64> = args.iter().map(|a| factor(a)).collect::<Value<_>>()?;
                    match x.as_slice() {
                        [a, b, c, d] if (0.0..=1.0).contains(a) && (0.0..=1.0).contains(c) => Ok(of(0, [*a, *b, *c, *d])),
                        _ => Err("`cubic-bezier()` takes four numbers, of which the first and the third are from 0 to 1".to_string()),
                    }
                }
                "steps" => {
                    let count = factor(&args[0])?;
                    let jump = match args.get(1) {
                        None => 0,
                        Some(w) => one_of(w, &["jump-end", "jump-start", "jump-none", "jump-both", "end", "start"])? % 4,
                    };
                    let least = if jump == 2 { 2.0 } else { 1.0 };
                    if count < least || count > 1e6 || count.fract() != 0.0 || args.len() > 2 {
                        return Err(format!("`steps()` takes a whole number from {} on", least));
                    }
                    Ok(of(1, [count, jump as f64, 0.0, 0.0]))
                }
                "linear" => {
                    let mut out = of(2, [0.0; 4]);
                    out.extend(points(&args)?.iter().map(|(y, x)| [p::POINT, 0, millionths(*y), millionths(*x)]));
                    Ok(out)
                }
                _ => Err(bad()),
            }
        }
        _ => Err(bad()),
    }
}

/// The points of a `linear()`, each with its output and its input. Those without an input share the way
/// between the others.
fn points(args: &[Vec<Token>]) -> Value<Vec<(f64, f64)>> {
    let mut all: Vec<(f64, Option<f64>)> = Vec::new();
    for a in args {
        let (places, outputs): (Vec<_>, Vec<_>) = words(a).into_iter().partition(|w| matches!(w.as_slice(), [Token::Percent(_)]));
        let [y] = outputs.as_slice() else { return Err("each part of `linear()` has a number, and up to two percentages".to_string()) };
        let y = factor(y)?;
        if places.len() > 2 {
            return Err("each part of `linear()` has a number, and up to two percentages".to_string());
        }
        if places.is_empty() {
            all.push((y, None));
        }
        for x in &places {
            all.push((y, Some(factor(x)?)));
        }
    }
    let last = all.len() - 1;
    if last == 0 {
        return Err("`linear()` needs two parts or more".to_string());
    }
    all[0].1.get_or_insert(0.0);
    all[last].1.get_or_insert(1.0);
    let mut most = f64::NEG_INFINITY;
    for (_, x) in &mut all {
        if let Some(x) = x {
            *x = x.max(most);
            most = *x;
        }
    }
    let mut out: Vec<(f64, f64)> = Vec::new();
    for i in 0..all.len() {
        let x = all[i].1.unwrap_or_else(|| {
            // The one before has its input by now.
            let next = all.iter().enumerate().skip(i).find_map(|(k, p)| p.1.map(|x| (k, x))).unwrap_or((last, 1.0));
            let before = out[i - 1].1;
            before + (next.1 - before) / (next.0 - i + 1) as f64
        });
        out.push((all[i].0, x));
    }
    Ok(out)
}

/// The values that spaces divide.
pub fn words(t: &[Token]) -> Vec<Vec<Token>> {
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

/// The value of a number, a length, or a `calc()` that does not depend on the window.
fn sum(t: &[Token]) -> Value<Sum> {
    match calc(t)? {
        Calc::Sum(s) => Ok(s),
        c => c.usual().ok_or_else(|| "`min()`, `max()` and `clamp()` of different units are not supported here".to_string()),
    }
}

/// How large letters or a line with this size are, in pixels, for who has letters of the usual size, if that is a length and does not depend on the window.
pub fn letters(t: &[Token]) -> Option<f64> {
    let s = calc(t).ok()?.usual()?.usual();
    (s.only() == Some(1)).then_some(s.px)
}

/// The size of letters that depends on the window, as the CSS of a page has it.
pub fn letters_in_window(t: &[Token]) -> Option<String> {
    let c = calc(t).ok().filter(|c| !c.has(&|s| s.covered != [0.0; 5] || s.percent != 0.0 || s.em != 0.0))?;
    Some(c.grown().css())
}

/// The same for what can have the largest or the smallest of several lengths in it.
fn calc(t: &[Token]) -> Value<Calc> {
    let t: Vec<&Token> = t.iter().filter(|t| **t != Token::Space).collect();
    let mut at = 0;
    let out = add(&t, &mut at)?;
    if at < t.len() {
        return Err(format!("`{}` is no length or number", text_of(&t.into_iter().cloned().collect::<Vec<_>>())));
    }
    Ok(out)
}

fn add(t: &[&Token], at: &mut usize) -> Value<Calc> {
    let mut out = multiply(t, at)?;
    while let Some(Token::Delim(c @ ('+' | '-'))) = t.get(*at) {
        *at += 1;
        let next = multiply(t, at)?;
        out = out.plus(if *c == '+' { next } else { next.times(-1.0) });
    }
    Ok(out)
}

fn multiply(t: &[&Token], at: &mut usize) -> Value<Calc> {
    let number = |c: &Calc| if let Calc::Sum(s) = c { s.is_number().then_some(s.number) } else { None };
    let mut out = single(t, at)?;
    while let Some(Token::Delim(c @ ('*' | '/'))) = t.get(*at) {
        *at += 1;
        let next = single(t, at)?;
        out = match (c, number(&out), number(&next)) {
            ('*', _, Some(n)) => out.times(n),
            ('*', Some(n), _) => next.times(n),
            ('/', _, Some(n)) if n != 0.0 => out.times(1.0 / n),
            ('/', _, Some(_)) => return Err("it divides by 0".to_string()),
            _ => return Err("two lengths cannot be multiplied or divided".to_string()),
        };
    }
    Ok(out)
}

fn single(t: &[&Token], at: &mut usize) -> Value<Calc> {
    let zero = Sum::default();
    let Some(token) = t.get(*at) else { return Err("a number is missing".to_string()) };
    *at += 1;
    Ok(Calc::Sum(match token {
        Token::Number(n) => Sum { number: *n, ..zero },
        Token::Percent(n) => Sum { percent: *n, ..zero },
        Token::Length(n, u) => match u.as_str() {
            "px" => Sum { px: *n, ..zero },
            "rem" => Sum { rem: *n, ..zero },
            "pt" => Sum { px: n * 4.0 / 3.0, ..zero },
            "in" => Sum { px: n * 96.0, ..zero },
            "cm" => Sum { px: n * 96.0 / 2.54, ..zero },
            "mm" => Sum { px: n * 9.6 / 2.54, ..zero },
            "em" => Sum { em: *n, ..zero },
            "vw" | "dvw" | "svw" | "lvw" => Sum { of_width: *n, ..zero },
            "vh" | "dvh" | "svh" | "lvh" => Sum { of_height: *n, ..zero },
            "s" => Sum { seconds: *n, ..zero },
            "ms" => Sum { seconds: n / 1000.0, ..zero },
            _ => match degrees(*n, u) {
                Some(d) => Sum { degrees: d, ..zero },
                None => return Err(format!("the unit `{}` is not supported", u)),
            },
        },
        Token::Ident(n) if n == "infinity" => Sum { number: 1e7, ..zero },
        Token::Ident(n) if n == "pi" => Sum { number: std::f64::consts::PI, ..zero },
        Token::Delim('-') => return Ok(single(t, at)?.times(-1.0)),
        Token::Delim('+') => return single(t, at),
        Token::Open('(') => {
            let out = add(t, at)?;
            close(t, at)?;
            return Ok(out);
        }
        Token::Function(f) if f == "env" => return env(t, at),
        Token::Function(f) => {
            let mut args = vec![add(t, at)?];
            while t.get(*at) == Some(&&Token::Delim(',')) {
                *at += 1;
                args.push(add(t, at)?);
            }
            close(t, at)?;
            let is_clamp = f == "clamp" && args.len() == 3;
            let mut args = args.into_iter();
            let first = args.next().unwrap_or(Calc::Sum(zero));
            return match f.as_str() {
                "calc" | "" if args.len() == 0 => Ok(first),
                "min" | "max" => args.try_fold(first, |a, b| Calc::pick(a, b, f == "min", f)),
                "clamp" if is_clamp => {
                    let [x, most] = [0; 2].map(|_| args.next().unwrap_or(Calc::Sum(zero)));
                    Calc::pick(first, Calc::pick(x, most, true, f)?, false, f)
                }
                _ => Err(format!("`{}()` is not supported here", f)),
            };
        }
        t => return Err(format!("`{}` is no length or number", text_of(&[(*t).clone()]))),
    }))
}

/// `env(safe-area-inset-top)`, and behind a comma there can be what counts for a name that nobody knows.
fn env(t: &[&Token], at: &mut usize) -> Value<Calc> {
    const NAMES: [&str; 5] = ["safe-area-inset-left", "safe-area-inset-top", "safe-area-inset-right", "safe-area-inset-bottom", "keyboard-inset-height"];
    let Some(Token::Ident(name)) = t.get(*at) else { return Err("`env()` needs a name, such as `safe-area-inset-top`".to_string()) };
    *at += 1;
    let other = if t.get(*at) == Some(&&Token::Delim(',')) {
        *at += 1;
        Some(add(t, at)?)
    } else {
        None
    };
    close(t, at)?;
    match (NAMES.iter().position(|n| n == name), other) {
        (Some(i), _) => Ok(Calc::Sum(Sum { covered: std::array::from_fn(|k| f64::from(u8::from(k == i))), ..Sum::default() })),
        (None, Some(other)) => Ok(other),
        (None, None) => Err(format!("`env({})` is not supported; there are `{}`", name, NAMES.join("`, `"))),
    }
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

/// The color in `text`, as in an icon: whether it is that of the text, and then how much of it up to
/// 255, or else `0xRRGGBBAA`.
pub fn paint(text: &str) -> Result<(bool, i64), String> {
    let (kind, c) = color(&css::value(text)?)?;
    Ok((kind == CURRENT, c))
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
        look(&sheet(css), &RefCell::default(), class).map_err(|e| e.message).unwrap().rows.swap_remove(0)
    }

    #[test]
    fn values_of_variables_and_sums() {
        let css = "@layer theme { :root { --spacing: 0.25rem } } .p { padding: calc(var(--spacing) * 4) } .w { width: calc(100% - 2px) } .m { margin-top: var(--no, 3px) }";
        assert_eq!(first(css, "p"), [17, 18, 19, 20].map(|id| [id, OF_ROOT, 0, 100000000]));
        assert_eq!(first(css, "w m"), [[10, 5, -128, 100000000], [22, 1, 192, 0]]);
    }

    #[test]
    fn fonts_of_the_program() {
        let css = sheet("@font-face { font-family: 'My Font'; src: url(a.ttf); font-weight: 900 100 } @font-face { font-family: Other; src: local('x'), url(b.woff2) format('woff2'), url(b.otf); font-style: italic; font-weight: bold } \
            .a { font-family: my font, OTHER, Nobody, serif, monospace } .b { font-family: 'Other' } .c { font-family: Inter, monospace, Other } .d { font-family: cursive, serif } .e { font-family: Inter } .f { font-family: 3px }");
        assert_eq!(css.faces.iter().map(|f| (f.family.as_str(), f.files.join(" "), f.weights, f.is_italic)).collect::<Vec<_>>(), [("My Font", "a.ttf".to_string(), (100, 900), false), ("Other", "b.woff2 b.otf".to_string(), (700, 700), true)]);
        let of = |class| look(&css, &RefCell::default(), class).map(|l| (l.families, l.notes.len(), l.rows[0][0])).map_err(|e| e.message);
        let row = |family| [p::FAMILY, 0, family, 0];
        assert_eq!(of("a").unwrap(), (vec![(vec!["My Font".to_string(), "Other".to_string()], 1)], 0, row(fonts::GENERIC)));
        assert_eq!(of("b").unwrap(), (vec![(vec!["Other".to_string()], 0)], 0, row(fonts::GENERIC)));
        assert_eq!(of("c").unwrap(), (Vec::new(), 1, row(2)));
        assert_eq!(of("d").unwrap(), (Vec::new(), 0, row(1)));
        assert!(of("e").unwrap_err().contains("or a font that an `@font-face` names"));
        assert!(of("f").unwrap_err().contains("it takes names"));
        let mut l = look(&css, &RefCell::default(), "a").map_err(|e| e.message).unwrap();
        l.name_fonts(&[7]);
        assert_eq!(l.rows[0][0], row(7));
        for (text, says) in [("font-weight: 100 200 300", "from which one to which"), ("font-style: oblique 10deg", "`normal` or `italic`"), ("unicode-range: U+26", "not supported"), ("size-adjust: 90%", "not supported")] {
            assert!(sheet(&format!("@font-face {{ font-family: A; src: url(a.ttf); {} }}", text)).faces[0].problem.as_ref().is_some_and(|e| e.contains(says)), "{}", text);
        }
        assert!(sheet("@media print { @font-face { font-family: A; src: url(a.ttf) } }").faces[0].problem.is_some());
    }

    /// The entries of one property on an element.
    fn one(name: &str, value: &str) -> Result<Vec<Entry>, String> {
        own(&Sheet::default(), &RefCell::default(), &[(name.to_string(), value.to_string())]).map(|mut l| l.rows.swap_remove(0)).map_err(|e| e.1)
    }

    #[test]
    fn moves_of_a_transform() {
        assert_eq!(one("translate", "10px 50%").unwrap(), [[110, 1, 0, 0], [114, 1, 0, 0], [115, 1, 640, 0], [116, 5, 0, 50000000]]);
        assert_eq!(one("rotate", "calc(12deg * -1)").unwrap(), [[111, 1, 0, 0], [114, 5, -12000000, 0]]);
        assert_eq!(one("rotate", "0 0 2 0.5turn").unwrap(), [[111, 1, 0, 0], [114, 5, 180000000, 0]]);
        assert_eq!(one("rotate", "0 0 -2 0.5turn").unwrap(), [[111, 1, 0, 0], [114, 6, 180000000, 0], [150, 0, 0, 0], [150, 2, -1000000000, 0]]);
        assert_eq!(one("rotate", "3 0 4 9deg").unwrap(), one("rotate", "9deg 3 0 4").unwrap());
        assert_eq!(one("rotate", "9deg 1 0 0").unwrap(), [[111, 1, 0, 0], [114, 3, 9000000, 0]]);
        assert_eq!(one("transform", "rotate3d(3, 0, 4, 9deg)").unwrap(), [[113, 1, 0, 0], [114, 6, 9000000, 0], [150, 0, 600000000, 0], [150, 2, 800000000, 0]]);
        assert_eq!(one("transform", "rotate3d(0, 0, 0, 9deg)").unwrap(), [[113, 1, 0, 0], [114, 5, 0, 0]]);
        assert_eq!(one("scale", "50%").unwrap(), [[112, 1, 0, 0], [114, 2, 500000, 500000]]);
        assert_eq!(one("scale", "1 2 3").unwrap(), [[112, 1, 0, 0], [114, 2, 1000000, 2000000], [150, 2, 3000000000, 0]]);
        assert_eq!(one("transform", "rotateX(1rad) perspective(0)").unwrap(), [[113, 1, 0, 0], [114, 3, 57295780, 0], [114, 10, 1000000, 0]]);
        let m = |v: [i64; 16]| (0..8).map(|i| [150, i * 2, v[i as usize * 2] * 1000000000, v[i as usize * 2 + 1] * 1000000000]).collect::<Vec<_>>();
        let head = |kind| vec![[113, 1, 0, 0], [114, kind, 0, 0]];
        assert_eq!(one("transform", "matrix(1, 2, 3, 4, 5, 6)").unwrap(), [head(11), m([1, 3, 0, 5, 2, 4, 0, 6, 0, 0, 1, 0, 0, 0, 0, 1])].concat());
        assert_eq!(one("transform", "matrix3d(1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16)").unwrap(), [head(12), m([1, 5, 9, 13, 2, 6, 10, 14, 3, 7, 11, 15, 4, 8, 12, 16])].concat());
        assert_eq!(one("transform", "none").unwrap(), [[113, 1, 0, 0]]);
        assert_eq!(one("transform-origin", "top right").unwrap(), [[117, 5, 0, 100000000], [118, 5, 0, 0]]);
        assert_eq!(one("transform-origin", "top right 3px").unwrap(), [[117, 5, 0, 100000000], [118, 5, 0, 0], [151, 0, 192, 0]]);
        for (name, value, says) in [
            ("transform", "matrix(1, 0, 0, 1, 0)", "`matrix()` takes six numbers"), ("transform", "matrix3d(1, 0)", "takes sixteen numbers"), ("transform", "matrix(1, 0, 0, 1, 3px, 0)", "a number or a percentage"),
            ("transform-origin", "1px 2px 3%", "only fixed lengths"), ("rotate", "1 1 9deg", "the three numbers of an axis"), ("transform", "rotate(3)", "`3` is no angle"),
            ("transform", "scale(1px)", "a number or a percentage"), ("rotate", "3px", "no angle"), ("translate", "3deg", "no length"), ("transform", "translateX()", "a number is missing"),
            ("transform", "translateX(1px, 2px)", "another number of values"), ("transform-origin", "left right", "`left`"), ("filter", "blur(-1px)", "less than 0"), ("filter", "url(#a)", "`url()` is not supported"),
            ("perspective", "50%", "fixed lengths"), ("filter", "brightness(1px)", "a number or a percentage"),
        ] {
            let e = one(name, value).unwrap_err();
            assert!(e.contains(says), "{}: {}: {}", name, value, e);
        }
    }

    #[test]
    fn gradients_and_their_stops() {
        let of = |t: &str| one("background-image", t).unwrap()[1..].to_vec();
        assert_eq!(of("linear-gradient(red, lime 10px 50%)"), [[152, 0, 11520, 0], [101, 0, 0xff0000ff, 0], [101, 0, 0x00ff00ff, 0], [153, 1, 640, 0], [101, 0, 0x00ff00ff, 0], [153, 5, 0, 50000000]]);
        assert_eq!(of("repeating-conic-gradient(from 0.25turn at left, red 0 10deg, 20deg, currentcolor 90deg)"),
            [[152, 2, 5760, 1], [102, 5, 0, 0], [103, 5, 0, 50000000], [101, 0, 0xff0000ff, 0], [153, 1, 0, 0], [101, 0, 0xff0000ff, 0], [153, 5, 0, 2777778], [154, 5, 0, 5555556], [101, 1, 255, 0], [153, 5, 0, 25000000]]);
        // Which space the colors are mixed in: as CSS says, or by what they are.
        let bits = |t: &str| of(t)[0][3];
        assert_eq!(bits("linear-gradient(in oklch longer hue to right, red, blue)"), 2 * 4 + 16);
        assert_eq!(bits("repeating-radial-gradient(circle in hsl, red, blue)"), 1 + 2 + 3 * 4);
        assert_eq!((bits("conic-gradient(red, blue)"), bits("conic-gradient(red, oklch(0.5 0.1 20))"), bits("conic-gradient(in srgb, red, oklch(0.5 0.1 20))")), (0, 4, 0));
        assert_eq!(of("none, linear-gradient(red, blue), none, radial-gradient(red, blue)").iter().filter(|e| e[0] == 152).map(|e| e[1]).collect::<Vec<_>>(), [3, 0, 3, 1]);
        assert_eq!(of("linear-gradient(oklch(0.5 0.1 0) 10%, red)")[1..4], [[101, 0, 0x904961ff, 0], [155, 500000, 100000, 0], [153, 5, 0, 10000000]]);
        assert_eq!(one("background-blend-mode", "normal, screen").unwrap(), [[89, 0, 0, 0], [89, 0, 2, 1]]);
        assert_eq!(one("background-blend-mode", "normal, normal").unwrap(), [[89, 0, 0, 0]]);
        assert_eq!((one("mix-blend-mode", "plus-lighter").unwrap(), one("isolation", "isolate").unwrap()), (vec![[91, 0, 16, 0]], vec![[92, 0, 1, 0]]));
        assert!(one("mix-blend-mode", "plus-darker").unwrap_err().contains("`plus-darker` is not supported"));
        // `background` says all of it.
        let css = ".a { background-image: linear-gradient(red, blue); background-color: red } .b { background: none } .c { background: linear-gradient(red, blue), linear-gradient(red, blue) lime }";
        assert_eq!(first(css, "a b"), [[80, 0, 0, 0], [100, 1, 0, 0]]);
        assert_eq!(first(css, "a c")[0], [80, 0, 0x00ff00ff, 0]);
        for (value, says) in [
            ("conic-gradient(red 3px, blue)", "no place in a `conic-gradient()`"), ("linear-gradient(red, 10%)", "between two colors"), ("linear-gradient(10%, red, blue)", "no angle"), ("linear-gradient(red, 10%, 20%, blue)", "between two colors"),
            ("linear-gradient(in lab, red, blue)", "`lab` is not supported"), ("linear-gradient(to up, red, blue)", "no direction"), ("conic-gradient(45deg, red, blue)", "there can be `from 45deg"), ("linear-gradient(red blue)", "a comma goes before"),
            ("url(no.png)", "cannot read no.png"), ("radial-gradient(circle 1px 2px, red, blue)", "one radius"),
        ] {
            let e = one("background-image", value).unwrap_err();
            assert!(e.contains(says), "{}: {}", value, e);
        }
        assert!(one("background", "red, linear-gradient(red, blue)").unwrap_err().contains("with the last one a color"));
    }

    #[test]
    fn shapes_of_a_clip_path() {
        let of = |t: &str| one("clip-path", t).unwrap();
        let px = |x: i64| [171, 1, x * 64, 0];
        let part = |x: i64| [171, 5, 0, x * 1000000];
        assert_eq!(of("none"), [[170, 0, 0, 0]]);
        assert_eq!(of("inset(1px 2px)")[..5], [[170, 1, 0, 0], px(1), px(2), px(1), px(2)]);
        assert_eq!(of("inset(1px 2px 3px 4px round 5px 6px / 7px)"), [[170, 1, 0, 0], px(1), px(2), px(3), px(4), px(5), px(6), px(5), px(6), px(7), px(7), px(7), px(7)]);
        assert_eq!(of("circle()"), [[170, 2, 0, 0], part(50), part(50), [171, 22, 0, 0]]);
        assert_eq!(of("circle(farthest-side at right 25%) border-box"), [[170, 2, 0, 0], part(100), part(25), [171, 23, 0, 0]]);
        assert_eq!(of("ellipse(30% 5px at 1px 2px)"), [[170, 3, 0, 0], px(1), px(2), part(30), px(5)]);
        assert_eq!(of("polygon(evenodd, 50% 0, 100% 100%, 0 100%)"), [[170, 4, 1, 0], part(50), [171, 1, 0, 0], part(100), part(100), [171, 1, 0, 0], part(100)]);
        for (value, why) in [
            ("url(#a)", "`url()` is not supported"), ("path(\"M0 0\")", "`path()` is not supported"), ("circle(5px) padding-box", "about the box with its border"), ("polygon(0 0, 1px 1px)", "at least three corners"), ("polygon(0, 1px 1px, 2px 2px)", "each is two lengths"),
            ("circle(1px 2px)", "one radius"), ("circle(-3px)", "less than 0"), ("ellipse(3px)", "an ellipse has two"), ("inset(1px 2px 3px 4px 5px)", "one to four lengths"), ("inset(1px round)", "after `round`"), ("inset()", "one to four lengths"),
        ] {
            let e = one("clip-path", value).unwrap_err();
            assert!(e.contains(why), "{}: {}", value, e);
        }
    }

    #[test]
    fn backgrounds_have_a_size_a_place_and_a_repetition() {
        let of = |name: &str, t: &str| one(name, t).unwrap()[1..].to_vec();
        assert_eq!(of("background-size", "cover, 50% auto, 20px"), [[161, 20, 0, 0], [162, 0, 0, 0], [161, 5, 0, 50000000], [162, 0, 0, 0], [161, 1, 1280, 0], [162, 0, 0, 0]]);
        assert_eq!(of("background-position", "center, bottom 5px left"), [[164, 5, 0, 50000000], [165, 5, 0, 50000000], [164, 5, 0, 0], [165, 5, -320, 100000000]]);
        assert_eq!(of("background-position", "right 5px bottom 25%"), [[164, 5, -320, 100000000], [165, 5, 0, 75000000]]);
        assert_eq!(of("background-position", "top 3px center"), [[164, 5, 0, 50000000], [165, 1, 192, 0]]);
        assert_eq!(of("background-repeat", "repeat-x, no-repeat, space round"), [[167, 0, 0, 1], [167, 0, 1, 1], [167, 0, 2, 3]]);
        // All of it in one property. A layer without a picture has no place in the lists.
        let all = one("background", "linear-gradient(red, blue) center/20px 10% no-repeat, radial-gradient(red, blue) round left top, lime").unwrap();
        let only = |from: i64, to: i64| all.iter().filter(|e| e[0] >= from && e[0] <= to).copied().collect::<Vec<_>>();
        assert_eq!(only(160, 162), [[160, 0, 0, 0], [161, 1, 1280, 0], [162, 5, 0, 10000000], [161, 0, 0, 0], [162, 0, 0, 0]]);
        assert_eq!(only(163, 165), [[163, 0, 0, 0], [164, 5, 0, 50000000], [165, 5, 0, 50000000], [164, 5, 0, 0], [165, 5, 0, 0]]);
        assert_eq!(only(166, 167), [[166, 0, 0, 0], [167, 0, 1, 1], [167, 0, 3, 3]]);
        assert_eq!(only(80, 80), [[80, 0, 0x00ff00ff, 0]]);
        for (name, value, why) in [
            ("background-size", "cover 3px", "no length"), ("background-size", "-3px", "less than no size"), ("background-size", "1px 2px 3px", "one or two lengths"), ("background-size", "1px,,2px", "between two commas"),
            ("background-position", "left right top", "two sides"), ("background-position", "right 5vw top", "in pixels or percent"), ("background-position", "1px 2px 3px", "two sides"),
            ("background-repeat", "twice", "`repeat`, `no-repeat`, `space`"), ("background", "linear-gradient(red, blue) center/", "size after the `/`"), ("background", "url(https://a/b.png)", "no file of the program"),
        ] {
            let e = one(name, value).unwrap_err();
            assert!(e.contains(why), "{}: {}: {}", name, value, e);
        }
    }

    #[test]
    fn filters_and_places_that_can_be_empty() {
        let css = "@property --c { syntax: '*'; inherits: false } .a { --b: blur(8px); filter: var(--a,) var(--b,) var(--c,) } .b { --b: ; } .c { filter: drop-shadow(0 1px 2px) opacity(150%) }";
        assert_eq!(first(css, "a"), [[124, 1, 0, 0], [126, 1, 8000000, 0]]);
        assert_eq!(first(css, "a b"), [[124, 1, 0, 0]]);
        assert_eq!(first(css, "c"), [[124, 1, 0, 0], [126, 10, 2000000, 0], [127, 0, 0, 64], [128, 1, 255, 0], [126, 9, 1000000, 0]]);
    }

    #[test]
    fn times_and_easings() {
        // What nothing here has is left out, and the others keep their place in the list.
        assert_eq!(one("transition-property", "opacity, --x, fill, scale").unwrap(), [[130, 0, 0, 0], [145, 0, 90, 0], [145, 3, 112, 0]]);
        assert_eq!(one("transition-duration", "150ms, 1.5s").unwrap(), [[131, 0, 0, 0], [145, 0, 150000, 0], [145, 0, 1500000, 0]]);
        assert_eq!(one("transition-timing-function", "steps(4, start)").unwrap(), [[132, 0, 0, 0], [146, 1, 4000000, 1000000], [147, 0, 0, 0]]);
        assert_eq!(one("transition-timing-function", "linear(0, 0.2, 1 80%, 1)").unwrap()[2..], [[147, 0, 0, 0], [148, 0, 0, 0], [148, 0, 200000, 400000], [148, 0, 1000000, 800000], [148, 0, 1000000, 1000000]]);
        assert_eq!(one("transition", "none").unwrap()[0..2], [[130, 0, 0, 0], [131, 0, 0, 0]]);
        for (name, value) in [("transition", "opacity 1s cubic-bezier(2, 0, 0, 1)"), ("transition-duration", "-1s"), ("transition-duration", "3"), ("transition-timing-function", "steps(0)"), ("animation-iteration-count", "-1"), ("animation-direction", "back")] {
            assert!(one(name, value).is_err(), "{}: {}", name, value);
        }
    }

    #[test]
    fn keyframes_become_rows() {
        let css = "@layer a { @keyframes turn { to { opacity: 0 } } @keyframes grow { from { width: 1px } } @keyframes text { to { font-size: 3px } } }
            @keyframes turn { from, 50% { rotate: var(--by, 1deg); animation-timing-function: linear } 50% { color: red } 100% { opacity: 0.5 !important; scale: 2 } }
            @keyframes bad { 10px { opacity: 0 } }
            .a { animation: turn 1s infinite } .b { --by: 2deg } .c { animation-name: grow } .d { animation-name: none, turm } .e { animation-name: text } .f { animation-name: bad }";
        let s = sheet(css);
        let l = look(&s, &RefCell::default(), "a").unwrap();
        assert_eq!(l.rows[0][..2], [[134, 0, 0, 0], [145, 0, 0, 0]]);
        let steps = &l.frames[0].steps;
        let turn = |x: i64| [[111, 1, 0, 0], [114, 5, x, 0]];
        assert_eq!(steps.iter().map(|s| (s.at, s.ease.is_some())).collect::<Vec<_>>(), [(0, true), (50000000, true), (100000000, false)]);
        assert_eq!(steps[0].entries, turn(1000000));
        assert_eq!(steps[1].entries, [vec![[64, 0, 0xff0000ff, 0]], turn(1000000).to_vec()].concat());
        assert_eq!(steps[2].entries, [[112, 1, 0, 0], [114, 2, 2000000, 2000000]]);
        // A `var()` in there is that of the element, so these are others.
        let mut t = Table::new();
        for class in ["a", "a b", "b a"] {
            t.add(look(&s, &RefCell::default(), class).unwrap());
        }
        assert_eq!((t.looks.len(), t.frames.len()), (3, 2));
        assert_eq!(t.rows[2].iter().filter(|r| r.contains(&[145, 0, 1, 0])).count(), 1);
        for (class, says) in [("c", "`width` in `@keyframes grow`: this is for layout"), ("d", "no CSS has `@keyframes turm`; did you mean `turn`?"), ("e", "of a text only its `color`"), ("f", "the steps of `@keyframes` are")] {
            let e = look(&s, &RefCell::default(), class).err().unwrap();
            assert!(e.message.contains(says), "{}", e.message);
        }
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
        let l = look(&sheet(css), &RefCell::default(), "a").unwrap();
        assert_eq!((l.states, l.rows.len()), (css::HOVER | css::DISABLED | css::DARK, 16));
        assert_eq!(l.marks, [Marks { of: Axis::Width, is_rem: true, at: vec![640 * 64] }]);
        let order = |row: usize| l.rows[row][0][2];
        assert_eq!([order(0), order(1), order(4), order(6)], [1, 2, 4, 1]);
        // In a wide window `:hover` still wins: it says more.
        assert_eq!([order(8), order(9)], [3, 2]);
        let l = look(&sheet(".a { order: 1 } .a:drop-target:not(:hover) { order: 2 }"), &RefCell::default(), "a").unwrap();
        assert_eq!((l.states, [0, 1, 2, 3].map(|row| l.rows[row][0][2])), (css::HOVER | css::DROP_TARGET, [1, 1, 2, 1]));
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
    fn where_a_picture_goes() {
        let of = |t: &str| own(&Sheet::default(), &RefCell::default(), &[("object-position".to_string(), t.to_string())]).map(|l| {
            let r = &l.rows[0];
            assert_eq!((r[0][0], r[1][0], r[0][1], r[1][1]), (107, 108, PART, PART));
            [r[0][2] / 64, r[0][3] / 1000000, r[1][2] / 64, r[1][3] / 1000000]
        }).ok();
        for (t, want) in [
            ("center", [0, 50, 0, 50]), ("left", [0, 0, 0, 50]), ("bottom", [0, 50, 0, 100]), ("right top", [0, 100, 0, 0]), ("top right", [0, 100, 0, 0]), ("center left", [0, 0, 0, 50]),
            ("25%", [0, 25, 0, 50]), ("10px 75%", [10, 0, 0, 75]), ("0 0", [0, 0, 0, 0]), ("left 5px", [0, 0, 5, 0]), ("right 10px bottom 5px", [-10, 100, -5, 100]), ("top 5px left 20%", [0, 20, 5, 0]),
        ] {
            assert_eq!(of(t), Some(want), "{}", t);
        }
        for wrong in ["", "left right", "top bottom", "5px left", "left 1px 2px", "1px 2px 3px 4px", "middle"] {
            assert_eq!(of(wrong), None, "{}", wrong);
        }
    }

    #[test]
    fn what_cannot_be_done_is_said_where_it_is_used() {
        let css = ".a {\n  float: left;\n}\n.b > .c { order: 1 }\n.d::before { order: 1 }\n.e { order: 1 }";
        let s = sheet(css);
        let e = look(&s, &RefCell::default(), "a").err().unwrap();
        assert_eq!((e.message.as_str(), e.spot), ("the class `a` cannot be used: `float`: this property is not supported", Some(Spot { file: 0, line: 2 })));
        assert!(look(&s, &RefCell::default(), "c").err().unwrap().message.contains("depends on other elements"));
        assert!(look(&s, &RefCell::default(), "d").err().unwrap().message.contains("`::before` is not supported"));
        assert!(look(&s, &RefCell::default(), "e").is_ok());
        assert!(look(&s, &RefCell::default(), "f").err().unwrap().message.starts_with("no CSS has a class `f`"));
    }

    #[test]
    fn a_row_for_each_length_that_something_can_have() {
        let css = ".a { order: 1 } @media (width >= 500px) { .a { order: 2 } } @media (height < 30rem) and (orientation: landscape) { .a { order: 3 } }
            @container (width >= 10rem) { .a { order: 4 } } @container side (max-width: 100px) { .a { order: 5 } } @container not (width >= 10rem) { .b { order: 6 } }";
        let l = look(&sheet(css), &RefCell::default(), "a").unwrap();
        let marks = |of: Axis, is_rem: bool, at: &[i64]| Marks { of, is_rem, at: at.to_vec() };
        assert_eq!(l.marks, [
            marks(Axis::Width, false, &[500 * 64]), marks(Axis::Height, true, &[480 * 64]),
            marks(Axis::Container(String::new()), true, &[0, 160 * 64]), marks(Axis::Container("side".to_string()), false, &[0, 100 * 64 + 1]),
        ]);
        assert_eq!((l.states, l.rows.len()), (css::PORTRAIT, 2 * 2 * 3 * 3 * 2));
        // How many marks of each are reached, and whether the window is higher than wide.
        let order = |w: usize, h: usize, c: usize, side: usize, tall: usize| l.rows[(((w * 2 + h) * 3 + c) * 3 + side) * 2 + tall][0][2];
        assert_eq!([order(0, 1, 0, 0, 0), order(1, 1, 0, 0, 0), order(1, 0, 0, 0, 1), order(1, 0, 0, 0, 0)], [1, 2, 2, 3]);
        // Without a container none of these holds, not even one about less than so much.
        assert_eq!([order(1, 0, 1, 0, 0), order(1, 0, 2, 0, 0), order(1, 0, 2, 1, 0), order(1, 0, 2, 2, 0)], [3, 4, 5, 4]);
        let b = look(&sheet(css), &RefCell::default(), "b").unwrap();
        assert_eq!(b.rows.iter().map(Vec::len).collect::<Vec<_>>(), [0, 1, 0]);
        let fail = |css: &str| look(&sheet(css), &RefCell::default(), "a").map(|_| ()).unwrap_err().message;
        assert!(fail("@container (height > 1px) { .a { order: 1 } }").ends_with("`(height: ...)` is not supported in `@container`"));
        assert!(fail(".a { container-type: size }").ends_with("`size` is not supported; there is `inline-size` and `normal`"));
        assert_eq!(first(".a { container: side / inline-size }", "a"), [[p::CONTAINER, 0, 1, 0], [p::CONTAINER_NAME, 0, css::container("side"), 0]]);
    }

    #[test]
    fn what_only_a_running_program_knows() {
        let programs = |value: &str| -> (Vec<Entry>, Vec<Program>) {
            let l = look(&sheet(&format!(".a {{ width: {} }}", value)), &RefCell::default(), "a").map_err(|e| e.message).unwrap();
            (l.rows[0].clone(), l.programs)
        };
        let whole = WHOLE as i64;
        // Units that can be compared are compared now.
        assert_eq!(programs("max(1rem, 2rem, 1.5rem)"), (vec![[10, OF_ROOT, 0, 2 * whole]], vec![]));
        assert_eq!(programs("clamp(1rem, 4vw, 30px)"), (vec![[10, COMPUTED, 0, 0]], vec![vec![[PUSH + 1, whole], [PUSH + 2, whole / 25], [PUSH, 30 * 64], [SMALLER, 0], [LARGER, 0]]]));
        assert_eq!(programs("calc(100% - max(16px, env(safe-area-inset-left)) * 2)"), (vec![[10, COMPUTED, 0, whole]], vec![vec![[PUSH, 0], [PUSH, 1024], [PUSH + 4, whole], [LARGER, 0], [SCALED, 2000000], [SCALED, -1000000], [TOGETHER, 0]]]));
        assert_eq!(programs("calc(100% - 2rem)"), (vec![[10, COMPUTED, 0, whole]], vec![vec![[PUSH + 1, -2 * whole]]]));
        assert_eq!(programs("env(keyboard-inset-height)").1, [[[PUSH + 8, whole]]]);
        assert_eq!(programs("env(fold-width, 3px)").0, [[10, LENGTH, 192, 0]]);
        // `em` grows as letters of its size do.
        assert_eq!(first(".a { font-size: 24px; width: 2em }", "a"), [[10, OF_ROOT, 16 * 64, 2 * whole], [60, 0, 24 * 64, 0]]);
        assert_eq!(first(".a { font-size: 0.5rem; width: 2em }", "a"), [[10, OF_ROOT, 0, whole], [60, 0, 8 * 64, 0]]);
        // Where it has to be a fixed length, it is that for letters of the usual size.
        assert_eq!(first(".a { border-width: max(1rem, 10px) }", "a")[0], [25, 0, 1024, 0]);
        let fail = |value: &str| look(&sheet(&format!(".a {{ width: {} }}", value)), &RefCell::default(), "a").map(|_| ()).unwrap_err().message;
        assert!(fail("min(100%, 10px)").ends_with("`min()` with `%` and another unit is not supported; there are `min-width` and `max-width`"));
        assert!(fail("env(fold-width)").contains("`env(fold-width)` is not supported; there are `safe-area-inset-left`"));
        // Equal ones are there once in a program.
        let s = sheet(".a { width: max(1rem, 1vw) } .b { height: max(1rem, 1vw); width: max(2rem, 1vw) }");
        let mut t = Table::new();
        for c in ["a", "b"] { t.add(look(&s, &RefCell::default(), c).unwrap()); }
        assert_eq!((t.programs.len(), t.rows[0][2].clone()), (2, vec![[10, COMPUTED, 1, 0], [11, COMPUTED, 0, 0]]));
        assert!(t.asks_covered() == [false; 2] && !t.has_containers());
        t.add(look(&sheet(".a { padding-top: env(safe-area-inset-top); container-type: inline-size }"), &RefCell::default(), "a").unwrap());
        assert!(t.asks_covered() == [true, false] && t.has_containers());
        t.add(look(&sheet(".a { bottom: calc(env(keyboard-inset-height) + 1px) }"), &RefCell::default(), "a").unwrap());
        assert_eq!(t.asks_covered(), [true; 2]);
    }

    #[test]
    fn equal_rows_are_there_once() {
        let s = sheet(".a { order: 1; color: red } .b { order: 1; color: blue } .c { order: 1; color: red }");
        let mut t = Table::new();
        let ids: Vec<i64> = ["a", "b", "c"].iter().map(|c| t.add(look(&s, &RefCell::default(), c).unwrap())).collect();
        assert_eq!(ids, [1, 2, 1]);
        assert_eq!(t.rows.each_ref().map(Vec::len), [2, 3, 1]);
        assert!(t.text().ends_with(" 1 0 0 0 0"));
    }

    #[test]
    fn parts_of_a_slider_are_looks_of_their_own() {
        let s = sheet(".a { --c: #ff0000; opacity: 0.5 } .a::slider-thumb { background: var(--c); width: 20px } .a:hover::slider-thumb { opacity: 0 } .b { opacity: 0.5 } .c { &::slider-fill { background: blue } }");
        let mut t = Table::new();
        let ids: Vec<i64> = ["a", "b", "c"].iter().map(|c| t.add(look(&s, &RefCell::default(), c).unwrap())).collect();
        // What `.a` and `.b` say about the element itself is the same, but not what they are.
        assert_ne!(ids[0], ids[1]);
        assert_eq!(t.looks[ids[0] as usize].2, t.looks[ids[1] as usize].2);
        let thumb = look(&s, &RefCell::default(), "a").unwrap().parts.remove(2);
        assert_eq!((thumb.states, thumb.rows.len()), (css::HOVER, 2));
        assert!(thumb.rows[0].contains(&[p::BACKGROUND, 0, 0xff0000ff, 0]) && !thumb.rows[0].iter().any(|e| e[0] == p::OPACITY));
        assert_eq!(t.looks[ids[2] as usize].3.map(|p| p > 0), [false, true, false]);
        assert!(t.text().ends_with(&format!(" 2 {} 0 0 {} {} 0 {} 0 0", ids[0], t.looks[ids[0] as usize].3[2], ids[2], t.looks[ids[2] as usize].3[1])));
        for (css, words) in [(".x::slider-thumb { margin: 1px }", "`margin`: this property is not supported for `::slider-thumb`"), (".x::slider-thumb:hover { opacity: 1 }", "write a state before it, as in `:hover::slider-thumb`")] {
            assert!(look(&sheet(css), &RefCell::default(), "x").err().unwrap().message.contains(words), "{}", css);
        }
    }

    #[test]
    fn each_property_is_known() {
        let s = Sheet::default();
        for name in PROPERTIES {
            let e = own(&s, &RefCell::default(), &[(name.to_string(), "?".to_string())]).err().map(|e| e.1).unwrap_or_default();
            assert!(!e.contains("this property is not supported"), "{}", name);
        }
    }
}
