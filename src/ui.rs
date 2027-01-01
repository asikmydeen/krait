//! `ui { }`: rewrites the elements of a window to calls of `std::ui::Frame`.
//!
//! This runs right after loading, before anything looks at types, so the checker, the prover
//! and both backends only see ordinary functions. One that gives a `Ui<M>` takes a
//! `&mut Frame<M>` and a slot instead, in types as well:
//!
//!     fn row(t: &Task) -> Ui<Msg> { ui { text(t.title) } }
//!
//!     fn row(__ui: &mut Frame<Msg>, __slot: i64, t: &Task) {
//!         let __b = __ui.enter(__slot, 7, 1, 0);
//!         let __n = __ui.nodes_of(__b);
//!         if __ui.is_new() { __ui.node(__n, -1, std::ui::TEXT); }
//!         __ui.set_text(__n, t.title);
//!     }
//!
//! The same code makes the nodes and brings them up to date, and says which message an event
//! is. Names that start with `__` cannot clash: programs have none. docs/UI_DESIGN.md says why
//! it is like this.

mod css;
pub mod files;
mod fonts;
mod icons;
mod page;
mod picture;
mod style;
mod svg;

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::ast::*;
use page::Place as Layer;

const UI: &str = "std::ui::Ui";
const FRAME: &str = "std::ui::Frame";
const MAYBE: &str = "std::result::Maybe";
/// What the source of an `image` can be: a path or a `Picture`.
const SOURCE: &str = "std::ui::pictures::Source";

struct Element {
    name: &'static str,
    /// The constant in `std::ui`.
    kind: &'static str,
    /// The property of an argument without a name.
    first: Option<&'static str>,
    properties: &'static [&'static str],
    /// The property, and the constant of the event.
    events: &'static [(&'static str, &'static str)],
    has_children: bool,
}

const ELEMENTS: &[Element] = &[
    Element { name: "column", kind: "COLUMN", first: None, properties: &["gap", "padding"], events: &[], has_children: true },
    Element { name: "row", kind: "ROW", first: None, properties: &["gap", "padding"], events: &[], has_children: true },
    Element { name: "grid", kind: "GRID", first: None, properties: &["columns", "gap", "padding"], events: &[], has_children: true },
    Element { name: "stack", kind: "STACK", first: None, properties: &["padding"], events: &[], has_children: true },
    Element { name: "scroll", kind: "SCROLL", first: None, properties: &["horizontal", "show", "gap", "padding"], events: &[], has_children: true },
    Element { name: "list", kind: "ROLL", first: None, properties: &["row_height", "header", "row_index", "show", "padding"], events: &[], has_children: true },
    Element { name: "dialog", kind: "DIALOG", first: None, properties: &["gap", "padding"], events: &[("on_close", "CLOSE")], has_children: true },
    Element { name: "window", kind: "WINDOW", first: Some("title"), properties: &["title", "width", "height", "min_width", "min_height", "glass", "has_title_bar", "resizable", "gap", "padding"], events: &[("on_close", "CLOSE")], has_children: true },
    Element { name: "text", kind: "TEXT", first: Some("text"), properties: &["text"], events: &[], has_children: false },
    Element { name: "button", kind: "BUTTON", first: None, properties: &["disabled"], events: &[("on_click", "CLICK")], has_children: true },
    Element { name: "input", kind: "INPUT", first: None, properties: &["value", "placeholder", "disabled"], events: &[("on_input", "INPUT_TEXT"), ("on_submit", "SUBMIT")], has_children: false },
    Element { name: "textarea", kind: "AREA", first: None, properties: &["value", "placeholder", "disabled", "rows"], events: &[("on_input", "INPUT_TEXT"), ("on_submit", "SUBMIT")], has_children: false },
    Element { name: "checkbox", kind: "CHECKBOX", first: None, properties: &["checked", "disabled"], events: &[("on_change", "CHANGE")], has_children: false },
    Element { name: "icon", kind: "ICON", first: Some("name"), properties: &["name"], events: &[], has_children: false },
    Element { name: "image", kind: "IMAGE", first: Some("src"), properties: &["src"], events: &[], has_children: false },
    Element { name: "select", kind: "SELECT", first: None, properties: &["disabled"], events: &[], has_children: true },
    Element { name: "menu", kind: "MENU", first: Some("label"), properties: &["label"], events: &[], has_children: true },
    Element { name: "item", kind: "ITEM", first: Some("text"), properties: &["text", "icon", "shortcut", "checked", "disabled"], events: &[("on_click", "CLICK")], has_children: false },
    Element { name: "separator", kind: "SEPARATOR", first: None, properties: &[], events: &[], has_children: false },
    Element { name: "canvas", kind: "CANVAS", first: None, properties: &["draw"], events: &[], has_children: false },
    Element { name: "slider", kind: "SLIDER", first: None, properties: &["value", "min", "max", "step", "disabled"], events: &[("on_input", "INPUT_TEXT"), ("on_change", "CHANGE")], has_children: false },
    Element { name: "progress", kind: "PROGRESS", first: None, properties: &["value", "max"], events: &[], has_children: false },
    Element { name: "tabs", kind: "TABS", first: None, properties: &["gap", "padding"], events: &[], has_children: true },
    Element { name: "tab", kind: "TAB", first: None, properties: &["selected", "disabled"], events: &[("on_click", "CLICK")], has_children: true },
    Element { name: "tray", kind: "TRAY", first: Some("label"), properties: &["label", "icon"], events: &[("on_click", "CLICK")], has_children: true },
];
/// The properties of a `slider` and a `progress` that are numbers, and the constant for each in `std/ui/gauge.snru`.
const AMOUNTS: [(&str, &str); 4] = [("value", "VALUE"), ("min", "MIN"), ("max", "MAX"), ("step", "STEP")];
const NESTED: &str = "a `ui { }` cannot stand in another one; its elements can, without the `ui { }` around them";
/// Properties of every element.
const COMMON: &[&str] = &["label", "hidden", "tip"];
/// Of these a `window` has its own: how large it is at first and at least, in pixels.
const WINDOW_SIZES: &[&str] = &["width", "height", "min_width", "min_height"];
/// The event of every element. It takes a function that gives a `Maybe` of a message.
const KEY: &str = "on_key";
/// More events of every element, with the constant and what gives their value: see `std/ui/pointer.snru`. `on_pointer` gives a `Maybe` too.
const HEARD: &[(&str, &str, &str)] = &[("on_pointer", "POINTER", "pointer_in"), ("on_hover", "HOVER", "is_in_now"), ("on_focus", "FOCUS", "is_in_now"), ("on_scroll", "SCROLLED", "scroll_now"), ("on_frame", "FRAME", "ms_now")];
/// What a view can ask about the system: the function, the method of `Frame`, and the variable that has the answer.
const ASKED: [(&str, &str, &str); 4] = [("std::ui::is_dark", "is_dark", "__dark"), ("std::ui::less_motion", "less_motion", "__calm"), ("std::ui::text_size", "text_size", "__letters"), ("std::ui::has_mouse", "is_with_mouse", "__mouse")];
/// The same for files that are dropped on it. It is one like those of `ELEMENTS`.
const DROP: (&str, &str) = ("on_drop", "DROP");
const STYLE: &str = "std::ui::style";
/// What `draw` of a `canvas` gets, and the type of its colors with the function that takes one as CSS has it.
const CANVAS: &str = "std::ui::Canvas";
const COLOR: &str = "std::ui::Color";
const COLOR_OF: &str = "std::ui::color";
/// Which arguments of the calls on a `Canvas` are colors.
const PAINTS: [(&str, &[usize]); 10] = [("rect", &[4]), ("round", &[5]), ("circle", &[3]), ("line", &[5]), ("fill", &[0]), ("stroke", &[1]), ("text", &[3]), ("linear", &[4, 5]), ("radial", &[3, 4]), ("stop", &[2])];

/// Whether `ui { }` has an element of this name. The loader asks for a name that the program
/// itself does not have, and writes `std::ui::` before it.
pub fn is_known(name: &str) -> bool {
    name == "style" || is_element(name)
}

fn is_element(name: &str) -> bool {
    ELEMENTS.iter().any(|e| e.name == name)
}

fn element(name: &str) -> Option<&'static Element> {
    let name = name.strip_prefix("std::ui::")?;
    ELEMENTS.iter().find(|e| e.name == name)
}

/// A handler is called where it stands.
fn lends(e: &mut Expr) {
    if let ExprKind::Closure(c) = &mut e.kind {
        c.lends = true;
    }
}

/// The `M` of a `Ui<M>`.
fn message_of(t: &Type) -> Option<&Type> {
    match t {
        Type::App(n, args) if n == UI => args.first(),
        _ => None,
    }
}

fn frame(m: &Type) -> Type {
    Type::Ref(Box::new(Type::App(FRAME.to_string(), vec![m.clone()])), true)
}

/// What a variable is, as far as it matters here.
#[derive(Clone, PartialEq)]
enum Known {
    /// A parameter of the type `Ui<M>`.
    Ui,
    /// A function that gives one.
    Component,
    /// Any other function.
    Function,
    /// A `&mut Canvas`, in calls on which a color can be a text.
    Canvas,
    Other,
}

type Scope = HashMap<String, Known>;

/// The code around an expression.
#[derive(Clone)]
struct Place {
    scope: Scope,
    /// The message type, in a function or closure that gives a `Ui`.
    message: Option<Type>,
    within: Within,
    /// Whether this is in a function or closure that gives a `Ui`, also in a closure in there.
    is_view: bool,
}

/// What elements are directly in, as far as that says which can stand there.
#[derive(Clone, Copy, PartialEq)]
enum Within {
    /// The start of a `ui { }`, or of the block of a component: only the running program knows.
    Any,
    /// The same of what is shown as a page, where nothing is around it for sure.
    Top,
    /// A `menu` or a `select`.
    Menu,
    Element,
}

/// What the `for` of a `list` needs to know: the element, where that is among those of its block, and the functions of the program that say
/// how high a row is and whether it is a header.
struct Sight {
    node: Expr,
    parent: i64,
    heights: Option<Expr>,
    headers: Option<Expr>,
    index: Option<Expr>,
}

struct Lower {
    /// All functions by name, and all types.
    functions: HashSet<String>,
    types: HashSet<String>,
    /// Those that give a `Ui`.
    fns: HashMap<String, FnDecl>,
    /// Methods that give a `Ui`, by name.
    methods: HashMap<String, FnDecl>,
    /// Variants of enums, and how many values they hold.
    variants: HashMap<String, usize>,
    errors: Vec<Problem>,
    sites: i64,
    /// Of each site, `Site::spans`.
    places: Vec<(i64, Vec<(i64, Span)>)>,
    loops: usize,
    said: Said,
    looks: Looks,
    icons: Icons,
    /// Functions whose elements are the outermost ones of a window.
    tops: HashSet<String>,
    /// For a page: the files of images that are named in the program, and whether anything wants to know about keys.
    images: Vec<String>,
    has_keys: bool,
    /// Whether an element hears one of `HEARD` or has something to `show`.
    has_ears: bool,
    has_canvas: bool,
    /// Whether one is a `slider` or `progress`, whether one is a `tab`, and whether one has a `tip`.
    has_gauges: bool,
    has_tabs: bool,
    has_tips: bool,
    /// Whether a `list` has rows of several heights or headers among them, and whether one has something that stays at its top.
    has_talls: bool,
    has_index: bool,
    has_stuck: bool,
    /// The `list` whose rows are looked for among what is in it.
    sight: Option<Sight>,
    /// Which of `ASKED` the function wants to know that is being rewritten.
    asks: [bool; ASKED.len()],
}

/// What the program says for what it became, for the messages of the checker.
#[derive(Default)]
pub struct Said {
    /// Which property a value is for, by where it is.
    pub properties: Vec<(Span, String)>,
    /// Where the arguments of components are, which get two more before them.
    pub arguments: Vec<Span>,
    /// `m.tasks[__i1]`, and the `t` of `for t in m.tasks`.
    pub elements: Vec<(String, String)>,
    /// Where the sources of images are that are no plain texts.
    sources: Vec<Span>,
    /// Where the numbers of sliders and so on are that are no plain numbers, and what a slider sends.
    amounts: Vec<Span>,
    slides: Vec<Span>,
    /// The files with the icons that the program uses, and those that its CSS names with `url()`.
    pub icons: Vec<PathBuf>,
    pub files: Vec<PathBuf>,
    /// What somebody should know, though nothing is wrong.
    pub notes: Vec<String>,
}

/// Where something is wrong.
pub enum At {
    Program(Span),
    /// A file with CSS, or `saanru.toml`, and the line.
    File(String, usize),
}

pub struct Problem {
    pub at: At,
    pub msg: String,
    pub is_style: bool,
}

/// The CSS of each package, once something asks for it, and what its classes come to.
struct Looks {
    /// By package: its files with their lines in `saanru.toml`, that file, and whether the first
    /// is what `saanru ui css` writes.
    packages: Vec<(Vec<(PathBuf, usize)>, String, bool)>,
    /// The package of each source file.
    of_file: BTreeMap<u32, usize>,
    sheets: HashMap<usize, css::Sheet>,
    /// The names of the files that were read. `css::Spot` counts them.
    files: Vec<String>,
    /// And the folder of each.
    folders: Vec<PathBuf>,
    known: HashMap<(usize, String), i64>,
    /// What `url()` names in the CSS that the program uses.
    named: files::Files,
    fonts: fonts::Fonts,
    notes: Vec<String>,
    table: style::Table,
    /// The same as CSS, for `--target web`.
    page: Option<page::Page>,
}

impl Looks {
    /// Reads the CSS for the program at `span`, and returns its package.
    fn open(&mut self, span: Span) -> Result<usize, Problem> {
        let package = self.of_file.get(&span.file).copied().unwrap_or(0);
        if self.sheets.contains_key(&package) {
            return Ok(package);
        }
        // Whatever is wrong with it is said once.
        self.sheets.insert(package, css::Sheet::default());
        let (files, manifest, has_tailwind) = self.packages.get(package).cloned().unwrap_or_default();
        let mut sheet = css::Sheet::default();
        for (i, (f, line)) in files.into_iter().enumerate() {
            let name = f.display().to_string();
            crate::loader::seen::note(&f);
            let text = crate::watch::read_to_string(&f).map_err(|e| {
                let msg = if i == 0 && has_tailwind && e.kind() == std::io::ErrorKind::NotFound {
                    format!("there is no {}; write it with `saanru ui css`", name)
                } else {
                    format!("cannot read {}: {}", name, e)
                };
                Problem { at: At::File(manifest.clone(), line), msg, is_style: true }
            })?;
            // As `saanru.toml` has it.
            let folder = std::path::Path::new(&manifest).parent().unwrap_or(Path::new(""));
            self.files.push(f.strip_prefix(folder).map_or(name.clone(), |p| p.display().to_string()));
            self.folders.push(f.parent().unwrap_or(std::path::Path::new("")).to_path_buf());
            sheet.read(&text, self.files.len() - 1).map_err(|(line, msg)| Problem { at: At::File(name, line), msg, is_style: true })?;
            sheet.name_from(self.files.len() - 1, f.parent().unwrap_or(Path::new("")));
        }
        self.sheets.insert(package, sheet);
        Ok(package)
    }

    /// The number of the look for the classes in `text`.
    fn classes(&mut self, text: &str, span: Span, layer: Layer) -> Result<i64, Problem> {
        let package = self.open(span)?;
        let words = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if words.is_empty() {
            return Ok(0);
        }
        if let Some(id) = self.known.get(&(package, words.clone())).copied() {
            self.to_page(package, layer, id, &words);
            return Ok(id);
        }
        let files = RefCell::new(std::mem::take(&mut self.named));
        let look = style::look(&self.sheets[&package], &files, &words);
        self.named = files.into_inner();
        let mut look = look.map_err(|e| {
            let mut msg = e.message;
            if let Some(s) = e.spot {
                msg = format!("{} ({}:{})", msg, self.files[s.file], s.line);
            } else if self.packages.get(package).is_some_and(|p| p.2) {
                let (what, near) = msg.split_once("; ").map_or((&*msg, String::new()), |(what, near)| (what, format!(", or {}", near)));
                msg = format!("{}; run `saanru ui css` if Tailwind has it{}", what, near);
            } else if self.packages.get(package).is_none_or(|p| p.0.is_empty()) {
                msg = format!("{}; name the file that has it in `saanru.toml`: `[ui]`, `styles = [\"src/app.css\"]`", msg);
            }
            Problem { at: At::Program(span), msg, is_style: true }
        })?;
        self.name_fonts(package, &mut look, span)?;
        for (s, msg) in &look.notes {
            self.note(format!("{}:{}: {}", self.files[s.file], s.line, msg));
        }
        let id = self.table.add(look);
        self.to_page(package, layer, id, &words);
        self.known.insert((package, words), id);
        Ok(id)
    }

    fn note(&mut self, text: String) {
        if !self.notes.contains(&text) {
            self.notes.push(text);
        }
    }

    /// Gives the fonts of `look` that are in the program their numbers, and reads their files.
    fn name_fonts(&mut self, package: usize, look: &mut style::Look, span: Span) -> Result<(), Problem> {
        let mut numbers = Vec::new();
        for (names, generic) in &look.families {
            let number = self.fonts.stack(package, names, *generic, &self.sheets[&package].faces, &self.folders, &mut self.named);
            numbers.push(number.map_err(|(name, msg, spot)| Problem { at: At::Program(span), msg: format!("the font `{}` cannot be used: {} ({}:{})", name, msg, self.files[spot.file], spot.line), is_style: true })?);
        }
        look.name_fonts(&numbers);
        Ok(())
    }

    /// The color that CSS means with `text`, as `0xRRGGBBAA`.
    fn color(&mut self, text: &str, span: Span) -> Result<i64, Problem> {
        let package = self.open(span)?;
        let wrong = |msg: String| Problem { at: At::Program(span), msg, is_style: true };
        let look = style::own(&self.sheets[&package], &RefCell::default(), &[("background-color".to_string(), text.to_string())]).map_err(|(_, msg)| wrong(msg))?;
        match look.color() {
            Some(c) => Ok(c),
            None if look.rows.len() > 1 => Err(wrong(format!("`{}` is another color when the window is dark or has another size, and a drawing does not notice; ask `std::ui::is_dark()`, and write both", text))),
            None => Err(wrong(format!("`{}` is no color by itself; write one such as `#3b82f6`", text))),
        }
    }

    fn to_page(&mut self, package: usize, layer: Layer, id: i64, words: &str) {
        if let Some(page) = &mut self.page {
            page.classes(&self.sheets[&package], &self.named, package, layer, id, words);
        }
    }

    /// The same for properties of an element, each with its place.
    /// `is_choice` says that it is one of several values that the program chooses.
    fn own(&mut self, properties: &[(String, String, Span)], is_choice: bool) -> Result<i64, Problem> {
        let package = self.open(properties[0].2)?;
        // In a program paths are from the folder with `saanru.toml`.
        let folder = self.packages.get(package).and_then(|p| Path::new(&p.1).parent()).unwrap_or(Path::new(""));
        let pairs: Vec<(String, String)> = properties.iter().map(|(n, v, _)| (n.clone(), if v.contains("url(") { picture::text_from(v, folder) } else { v.clone() })).collect();
        let files = RefCell::new(std::mem::take(&mut self.named));
        let look = style::own(&self.sheets[&package], &files, &pairs);
        self.named = files.into_inner();
        let mut look = look.map_err(|(i, msg)| {
            let (name, _, span) = &properties[i];
            Problem { at: At::Program(*span), msg: format!("`{}`: {}", name.replace('-', "_"), msg), is_style: true }
        })?;
        self.name_fonts(package, &mut look, properties[0].2)?;
        for (s, msg) in &look.notes {
            let span = properties[s.line].2;
            let file = crate::ast::module_files().get(span.file as usize).cloned().unwrap_or_default();
            self.note(format!("{}:{}: {}", file, span.line, msg));
        }
        let id = self.table.add(look);
        if let Some(page) = &mut self.page {
            let sheet = &self.sheets[&package];
            if is_choice { page.choice(sheet, &self.named, package, id, &pairs[0]) } else { page.own(sheet, &self.named, package, id, &pairs) }
        }
        Ok(id)
    }
}

/// The icons that a program uses, each once.
struct Icons {
    /// By package: the folder with its files and the line in `saanru.toml`, and that file.
    packages: Vec<(Option<(PathBuf, usize)>, String)>,
    of_file: BTreeMap<u32, usize>,
    /// The names of the files in each folder, without `.svg`.
    folders: HashMap<usize, Vec<String>>,
    known: HashMap<(usize, String), i64>,
    names: Vec<String>,
    shapes: Vec<Vec<i64>>,
    files: Vec<PathBuf>,
}

impl Icons {
    /// The names in the folder of `package`, if it has one.
    fn folder(&mut self, package: usize) -> Result<&[String], Problem> {
        if !self.folders.contains_key(&package) {
            // Whatever is wrong with it is said once.
            self.folders.insert(package, Vec::new());
            if let Some((Some((dir, line)), manifest)) = self.packages.get(package) {
                let all = std::fs::read_dir(dir).map_err(|e| {
                    let msg = if e.kind() == std::io::ErrorKind::NotFound { format!("there is no folder {}", dir.display()) } else { format!("cannot read the folder {}: {}", dir.display(), e) };
                    Problem { at: At::File(manifest.clone(), *line), msg, is_style: false }
                })?;
                let mut names: Vec<String> = all.flatten().filter_map(|f| Some(f.file_name().to_str()?.strip_suffix(".svg")?.to_string())).collect();
                names.sort();
                self.folders.insert(package, names);
            }
        }
        Ok(&self.folders[&package])
    }

    /// The number of the icon with this name, for the program at `span`.
    fn find(&mut self, name: &str, span: Span) -> Result<i64, Problem> {
        let package = self.of_file.get(&span.file).copied().unwrap_or(0);
        if let Some(id) = self.known.get(&(package, name.to_string())) {
            return Ok(*id);
        }
        let at = |msg: String| Problem { at: At::Program(span), msg, is_style: false };
        let is_name = !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.')) && !name.starts_with('.');
        let folder = self.packages.get(package).and_then(|p| p.0.clone()).map(|f| f.0);
        // Asked for by its exact name, also where a file is found by `Trash.svg` and `trash.svg` alike.
        let is_own = self.folder(package)?.iter().any(|n| n == name);
        let mut shape = None;
        if let Some(path) = folder.as_ref().filter(|_| is_name).map(|f| f.join(format!("{}.svg", name))) {
            // One that is not there yet would come before the one of the compiler.
            crate::loader::seen::note(&path);
            if is_own {
                let text = crate::watch::read_to_string(&path).map_err(|e| at(format!("cannot read {}: {}", path.display(), e)))?;
                shape = Some(svg::read(&text).map_err(|w| at(format!("the icon `{}` cannot be used: {} ({}:{})", name, w.msg, path.display(), w.line)))?);
                self.files.push(path);
            }
        }
        let Some(shape) = shape.or_else(|| svg::built_in(name)) else {
            let own = self.folders[&package].iter().map(String::as_str);
            let near: Vec<String> = crate::suggest::closest(name, own.chain(icons::ICONS.iter().map(|i| i.0))).into_iter().take(3).map(|n| format!("`{}`", n)).collect();
            let or = match &folder {
                _ if !is_name => "a name has letters, digits, `-`, `_` and `.` in it".to_string(),
                _ if !near.is_empty() => format!("did you mean {}?", near.join(" or ")),
                Some(f) => format!("put `{}.svg` into {}", name, f.display()),
                None => "name a folder with SVG files in `saanru.toml`: `[ui]`, `icons = \"src/icons\"`".to_string(),
            };
            return Err(at(format!("there is no icon `{}`; {}", name, or)));
        };
        // Those of two packages can have one name, and not be the same.
        let id = (0..self.names.len()).find(|i| self.names[*i] == name && self.shapes[*i] == shape).unwrap_or_else(|| {
            self.names.push(name.to_string());
            self.shapes.push(shape);
            self.names.len() - 1
        }) as i64;
        self.known.insert((package, name.to_string()), id);
        Ok(id)
    }
}

/// Where a class is in the CSS of the package of a source file, and what it does.
pub struct Found {
    pub file: String,
    pub line: usize,
    pub text: String,
}

/// For an editor: the first rule for `class` says where, and all say what.
pub fn rule_of(source: &str, class: &str) -> Option<Found> {
    let path = crate::manifest::find(std::path::Path::new(source))?;
    let package = crate::manifest::load(&path).ok()?;
    let mut sheet = css::Sheet::default();
    let mut files = Vec::new();
    for (f, _) in &package.styles {
        let f = package.dir.join(f);
        let text = std::fs::read_to_string(&f).ok()?;
        sheet.read(&text, files.len()).ok()?;
        files.push((f.display().to_string(), text));
    }
    let spots: Vec<css::Spot> = sheet.rules.iter().filter(|r| r.class.as_deref() == Some(class)).flat_map(|r| &r.declarations).map(|d| d.spot).collect();
    let first = spots.first()?;
    let mut lines: Vec<&str> = spots.iter().filter_map(|s| files[s.file].1.lines().nth(s.line - 1)).map(str::trim).filter(|l| l.len() < 300).collect();
    lines.dedup();
    let text = format!(".{} {{\n{}}}", class, lines.iter().map(|l| format!("  {}\n", l)).collect::<String>());
    Some(Found { file: files[first.file].0.clone(), line: first.line, text })
}

/// What one `{ }` of elements has: how many nodes and slots, and the statements that make
/// what never changes.
#[derive(Default)]
struct Site {
    nodes: i64,
    slots: i64,
    make: Vec<Stmt>,
    /// Where the program has each element, by its number among `nodes`.
    spans: Vec<(i64, Span)>,
}

/// Rewrites every `ui { }` and every function that has to do with a `Ui`, and returns what is
/// wrong with them. `file` is that of `main`.
pub fn lower(program: &mut Program, file: &str, graph: &crate::registry::graph::Graph) -> Result<Said, Vec<Problem>> {
    let is_loaded = program.items.iter().any(|i| matches!(i, Item::Struct(s) if s.name == FRAME));
    if !is_loaded && !program.ui {
        return Ok(Said::default());
    }
    // Styles and icons can read additional project files during lowering.
    crate::watch::outside_summary();
    let looks = Looks {
        packages: graph.packages.iter().map(|p| (p.styles.clone(), p.dir.join("saanru.toml").display().to_string(), p.has_tailwind)).collect(),
        of_file: program.file_packages.clone(),
        sheets: HashMap::new(),
        files: Vec::new(),
        known: HashMap::new(),
        named: files::Files::default(),
        folders: Vec::new(),
        fonts: fonts::Fonts::default(),
        notes: Vec::new(),
        table: style::Table::new(),
        page: crate::web::is_on().then(page::Page::default),
    };
    let icons = Icons {
        packages: graph.packages.iter().map(|p| (p.icons.clone(), p.dir.join("saanru.toml").display().to_string())).collect(),
        of_file: program.file_packages.clone(),
        folders: HashMap::new(),
        known: HashMap::new(),
        names: Vec::new(),
        shapes: Vec::new(),
        files: Vec::new(),
    };
    let functions = program.items.iter().filter_map(|i| if let Item::Fn(f) = i { Some(f.name.clone()) } else { None }).collect();
    let types = program.items.iter().filter_map(|i| match i {
        Item::Struct(StructDecl { name, .. }) | Item::Enum(EnumDecl { name, .. }) => Some(name.clone()),
        _ => None,
    });
    let mut l = Lower { functions, types: types.collect(), fns: HashMap::new(), methods: HashMap::new(), variants: HashMap::new(), errors: Vec::new(), sites: 0, places: Vec::new(), loops: 0, said: Said::default(), looks, icons, tops: HashSet::new(), images: Vec::new(), has_keys: false, has_ears: false, has_canvas: false, has_gauges: false, has_tabs: false, has_tips: false, has_talls: false, has_index: false, has_stuck: false, sight: None, asks: [false; ASKED.len()] };
    for item in &program.items {
        match item {
            Item::Fn(f) if message_of(&f.ret).is_some() => {
                l.fns.insert(f.name.clone(), signature(f));
            }
            Item::Impl { ty, methods, .. } => {
                for f in methods.iter().filter(|f| message_of(&f.ret).is_some()) {
                    if f.params.first().is_some_and(|(n, _)| n == "self") {
                        l.methods.insert(f.name.clone(), signature(f));
                    } else {
                        let of = ty.to_string();
                        l.fns.insert(format!("{}::{}", of.split('<').next().unwrap_or(&of), f.name), signature(f));
                    }
                }
            }
            Item::Enum(e) => l.variants.extend(e.variants.iter().map(|(v, held)| (format!("{}::{}", e.name, v), held.len()))),
            _ => {}
        }
    }
    if crate::web::is_on() {
        l.for_page(program);
    }
    for item in &mut program.items {
        match item {
            Item::Fn(f) => l.function(f),
            Item::Impl { methods, .. } => methods.iter_mut().for_each(|f| l.function(f)),
            Item::Trait(t) => {
                for m in &mut t.methods {
                    l.signature_types(&mut m.params, &mut m.ret, m.span);
                }
            }
            Item::Struct(s) if s.name != UI => s.fields.iter_mut().for_each(|(_, t)| l.kept(t, s.span)),
            Item::Enum(e) => e.variants.iter_mut().flat_map(|(_, held)| held).for_each(|t| l.kept(t, e.span)),
            Item::Const(c) => {
                let place = Place { scope: Scope::new(), message: None, within: Within::Any, is_view: false };
                l.expr(&mut c.value, &place);
            }
            _ => {}
        }
    }
    if !l.errors.is_empty() {
        return Err(l.errors);
    }
    l.has_stuck |= l.looks.table.has_sticky();
    let (has_tiles, has_clips, has_containers) = (l.looks.table.has_tiles(), l.looks.table.has_clips(), l.looks.table.has_containers());
    // A page has all that as CSS and SVG, which the program does not see.
    if let Some(page) = l.looks.page.take() {
        crate::web::keep(crate::web::Looks {
            css: l.looks.fonts.css(&l.looks.named) + &page.css(&l.looks.sheets),
            fonts: l.looks.fonts.first(&l.looks.named),
            absolute: page.absolute(),
            placed: page.placed(),
            choices: page.choices().map(|(id, pairs)| (id, pairs.to_vec())).collect(),
            icons: l.icons.shapes.iter().map(|i| svg::page(i)).collect(),
            images: std::mem::take(&mut l.images),
            has_keys: l.has_keys,
            has_canvas: l.has_canvas,
            has_controls: l.has_gauges || l.has_tabs || l.has_tips,
            asks_covered: l.looks.table.asks_covered(),
        });
        (l.looks.table, l.icons.shapes) = (style::Table::new(), Vec::new());
    }
    let mut texts = [
        ("std::ui::style::table_text", l.looks.table.text()),
        ("std::ui::pictures::icon_names", l.icons.names.join(" ")),
        ("std::ui::pictures::icon_shapes", svg::text(&l.icons.shapes)),
        ("std::ui::fonts::table", l.looks.fonts.text()),
        ("std::ui::fonts::names", l.looks.fonts.names()),
        ("std::ui::sizes::table", places(&l.places, file)),
    ];
    // These say whether something is there that this program does not have.
    let switches: [(bool, &[&str]); 13] = [
        (l.has_ears, &["std::ui::pointer::is_used"]),
        (l.has_talls, &["std::ui::rows::is_used"]),
        (l.has_index, &["std::ui::rows::uses_index"]),
        (l.has_stuck, &["std::ui::stuck::is_used"]),
        (has_tiles, &["std::ui::tiles::is_used", "std::ui::tiles::has_tiles"]),
        (has_clips, &["std::ui::clip::is_used", "std::ui::clip::has_clip"]),
        (has_containers, &["std::ui::style::has_containers"]),
        (std::env::var_os(crate::sizes::ASKED).is_some(), &["std::ui::sizes::is_asked"]),
        (crate::preview::is_on(), &["std::ui::preview::is_on"]),
        (l.has_canvas, &["std::ui::canvas::is_used"]),
        (l.has_gauges, &["std::ui::gauge::is_used", "std::ui::gauge::is_gauge", "std::ui::gauge::is_held"]),
        (l.has_tabs, &["std::ui::tabs::is_used"]),
        (l.has_tips, &["std::ui::tip::is_used"]),
    ];
    let off: Vec<&str> = switches.iter().filter(|s| !s.0).flat_map(|s| s.1).copied().collect();
    for item in &mut program.items {
        match item {
            Item::Fn(f) if f.name.starts_with("std::ui::") => leave_out(&mut f.body, &off),
            Item::Impl { ty, methods, .. } if ty.to_string().starts_with("std::ui::") => methods.iter_mut().for_each(|f| leave_out(&mut f.body, &off)),
            _ => {}
        }
        if let Item::Fn(f) = item {
            if let Some((_, text)) = texts.iter_mut().find(|t| t.0 == f.name) {
                let span = f.span;
                f.body = block(vec![Stmt { kind: StmtKind::Return(Some(at(ExprKind::Str(std::mem::take(text)), span))), span }], span);
            }
            if off.contains(&f.name.as_str()) {
                let span = f.span;
                f.body = block(vec![Stmt { kind: StmtKind::Return(Some(at(ExprKind::Bool(false), span))), span }], span);
            }
        }
    }
    l.said.icons = l.icons.files;
    l.said.files = l.looks.named.paths();
    l.said.notes = std::mem::take(&mut l.looks.notes);
    l.looks.named.keep();
    // What is in an element is longer, and comes first.
    l.said.elements.sort_by_key(|(long, _)| std::cmp::Reverse(long.len()));
    Ok(l.said)
}

/// The text of `table` in `std/ui/sizes.snru`.
fn places(all: &[(i64, Vec<(i64, Span)>)], file: &str) -> String {
    let mut files: Vec<String> = Vec::new();
    let mut lines = Vec::new();
    // As short as the user would write them.
    let here = std::env::current_dir().map_or(String::new(), |d| format!("{}/", d.display()));
    for (site, spans) in all {
        let Some((_, first)) = spans.first() else { continue };
        let name = first.file_name(file);
        let name = name.strip_prefix(&here).map_or(name.clone(), str::to_string);
        let at = files.iter().position(|f| *f == name).unwrap_or_else(|| {
            files.push(name);
            files.len() - 1
        });
        let spots: Vec<String> = spans.iter().map(|(n, s)| format!("{}:{}:{}", n, s.line, s.col)).collect();
        lines.push(format!("{} {} {}", site, at, spots.join(" ")));
    }
    let count = files.len().to_string();
    [vec![count], files, lines].concat().join("\n")
}

/// Leaves out what `std::ui` does only behind one of the switches in `off`, so that `loader::prune` leaves out the functions for it as well.
fn leave_out(b: &mut Block, off: &[&str]) {
    for mut s in std::mem::take(&mut b.stmts) {
        if let StmtKind::If { cond, then_block, else_block } = &mut s.kind {
            if let Some(is) = switched(cond, off) {
                let Some(mut kept) = (if is { Some(std::mem::replace(then_block, block(Vec::new(), s.span))) } else { else_block.take() }) else { continue };
                leave_out(&mut kept, off);
                // Nothing comes after these.
                match kept.stmts.last().map(|s| &s.kind) {
                    Some(StmtKind::Give(_)) => return b.stmts.extend(kept.stmts),
                    Some(StmtKind::Return(_)) => return b.stmts.push(Stmt { kind: StmtKind::Block(kept), ..s }),
                    _ => b.stmts.push(Stmt { kind: StmtKind::Block(kept), ..s }),
                }
                continue;
            }
        }
        match &mut s.kind {
            StmtKind::Let { init: e, .. } | StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Return(Some(e)) | StmtKind::Guard(e) => leave_out_of(e, off),
            StmtKind::Assign { target, value } => {
                leave_out_of(target, off);
                leave_out_of(value, off);
            }
            StmtKind::If { cond, then_block, else_block } => {
                leave_out_of(cond, off);
                leave_out(then_block, off);
                else_block.iter_mut().for_each(|b| leave_out(b, off));
            }
            StmtKind::While { cond, body, .. } => {
                leave_out_of(cond, off);
                leave_out(body, off);
            }
            StmtKind::Block(b) => leave_out(b, off),
            StmtKind::Match { scrutinee, arms } => {
                leave_out_of(scrutinee, off);
                arms.iter_mut().for_each(|a| leave_out(&mut a.body, off));
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
        b.stmts.push(s);
    }
}

fn leave_out_of(e: &mut Expr, off: &[&str]) {
    if let Some(is) = switched(e, off) {
        e.kind = ExprKind::Bool(is);
        return;
    }
    match &mut e.kind {
        ExprKind::Closure(c) => leave_out(&mut c.body, off),
        ExprKind::Value(b) => leave_out(b, off),
        _ => e.children_mut().into_iter().for_each(|x| leave_out_of(x, off)),
    }
}

/// What a condition in `std::ui` is, if that is clear from switches that are off. What stands before one in an `&&` only looks at something.
fn switched(e: &Expr, off: &[&str]) -> Option<bool> {
    match &e.kind {
        ExprKind::Call(name, _) if off.contains(&name.as_str()) => Some(false),
        ExprKind::Unary(UnOp::Not, x) => switched(x, off).map(|is| !is),
        ExprKind::Binary(BinOp::And, a, b) if switched(a, off) == Some(false) || switched(b, off) == Some(false) => Some(false),
        ExprKind::Binary(BinOp::Or, a, _) if switched(a, off) == Some(true) => Some(true),
        _ => None,
    }
}

/// Calls `f` for each expression in a function, but not in its elements.
fn every(b: &Block, f: &mut dyn FnMut(&Expr)) {
    fn of(e: &Expr, f: &mut dyn FnMut(&Expr)) {
        f(e);
        match &e.kind {
            ExprKind::Closure(c) => every(&c.body, f),
            ExprKind::Value(b) => every(b, f),
            _ => e.children().into_iter().for_each(|x| of(x, f)),
        }
    }
    for s in &b.stmts {
        match &s.kind {
            StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) | StmtKind::Let { init: e, .. } => of(e, f),
            StmtKind::Assign { target, value } => {
                of(target, f);
                of(value, f);
            }
            StmtKind::If { cond, then_block, else_block } => {
                of(cond, f);
                std::iter::once(then_block).chain(else_block).for_each(|b| every(b, f));
            }
            StmtKind::While { cond, body, .. } => {
                of(cond, f);
                every(body, f);
            }
            StmtKind::Block(b) => every(b, f),
            StmtKind::Match { scrutinee, arms } => {
                of(scrutinee, f);
                arms.iter().for_each(|a| every(&a.body, f));
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }
}

/// `f` without its body.
fn signature(f: &FnDecl) -> FnDecl {
    FnDecl { body: Block { stmts: Vec::new(), span: f.span }, requires: Vec::new(), ensures: Vec::new(), decreases: Vec::new(), ..f.clone() }
}

/// What an error in the file `at` of `std` says about the source of an `image` or the numbers of a `slider`, and where that is.
pub fn of_source(msg: &str, at: &str, said: &Said) -> Option<(Span, String)> {
    let cast = msg.strip_prefix("cannot cast `").and_then(|t| t.strip_suffix('`')).filter(|_| at.ends_with("std/ui/mod.snru"));
    let (places, msg) = if let Some(ty) = cast.and_then(|t| t.strip_suffix("` to `f64")) {
        (&said.amounts, format!("the numbers of a `slider` and a `progress` are an `i64` or an `f64`, not `{}`", ty))
    } else if let Some(ty) = cast.and_then(|t| t.strip_prefix("f64` to `")) {
        (&said.slides, format!("a `slider` sends an `i64` or an `f64`, not `{}`", ty))
    } else {
        let (ty, _) = msg.strip_prefix('`')?.split_once(&format!("` does not implement trait `{}`", SOURCE))?;
        (&said.sources, format!("an `image` takes a path, which is a text, or a `std::ui::Picture`, not `{}`", ty))
    };
    // The checker does not say for which one, so it may be another.
    let lines: Vec<String> = places.iter().map(|s| s.line.to_string()).collect();
    let msg = if lines.len() == 1 { msg } else { format!("{}; it is one of those in the lines {}", msg, lines.join(", ")) };
    Some((*places.first()?, msg))
}

/// A message of the checker in the words of the program: with the elements it has, not the
/// calls that they became.
/// `is_there` says whether the message is about the place that it gets.
pub fn plain(msg: &str, said: &Said, is_there: impl Fn(&Span) -> bool) -> String {
    let mut out = msg.to_string();
    let property = said.properties.iter().find(|(span, _)| is_there(span)).map(|(_, p)| p.as_str());
    for (long, name) in &said.elements {
        out = out.replace(long, name);
    }
    // The program does not see the first two arguments of a component.
    if let Some((n, rest)) = out.strip_prefix("argument ").and_then(|t| t.split_once(' ')) {
        if let Some(n) = n.parse::<usize>().ok().filter(|n| *n > 2 && said.arguments.iter().any(&is_there)) {
            out = format!("argument {} {}", n - 2, rest);
        }
    }
    // "argument 2 of `std::ui::Frame<Msg>::set_text`" is about a property.
    while let Some(at) = out.find("::set_") {
        let Some(from) = out[..at].rfind('`').filter(|from| out[*from..at].contains(FRAME)) else { break };
        let from = out[..from].rfind("argument ").filter(|a| out[*a..from].len() < 16).unwrap_or(from);
        let Some(end) = out[at..].find('`').map(|n| at + n) else { break };
        let property = property.unwrap_or(out[at + "::set_".len()..end].trim_start_matches("window_")).to_string();
        out.replace_range(from..=end, &format!("`{}`", property));
    }
    for (method, words) in [("answers", "the message of an event"), ("replies", "what `on_key` gives"), ("takes", "what `on_pointer` gives"), ("row", "the `key` of a row")] {
        while let Some(at) = out.find(&format!("::{}`", method)) {
            let Some(from) = out[..at].rfind('`').filter(|from| out[*from..at].contains(FRAME)) else { break };
            let from = out[..from].rfind("argument ").filter(|a| out[*a..from].len() < 16).unwrap_or(from);
            out.replace_range(from..at + method.len() + 3, words);
        }
    }
    // `fn(&mut std::ui::Frame<Msg>, i64, &Model) -> ()` is `fn(&Model) -> Ui<Msg>`.
    let open = format!("fn(&mut {}<", FRAME);
    while let Some(from) = out.find(&open) {
        let inner = from + open.len();
        let Some(end) = closing(&out[inner..], '<', '>').map(|n| inner + n) else { break };
        let message = out[inner..end].to_string();
        let Some(rest) = out[end..].strip_prefix(">, i64") else { break };
        let start = out.len() - rest.len();
        let Some(close) = closing(rest, '(', ')').map(|n| start + n) else { break };
        let params = out[start..close].trim_start_matches(", ").to_string();
        let after = if out[close + 1..].starts_with(" -> ()") { close + 1 + " -> ()".len() } else { close + 1 };
        let text = if params.is_empty() && after == close + 1 { format!("Ui<{}>", message) } else { format!("fn({}) -> Ui<{}>", params, message) };
        out.replace_range(from..after, &text);
    }
    out
}

/// Where the bracket is closed that was open before `text`.
fn closing(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0;
    let mut before = ' ';
    for (i, c) in text.char_indices() {
        if c == open {
            depth += 1;
        } else if c == close && !(close == '>' && before == '-') {
            if depth == 0 {
                return Some(i);
            }
            depth -= 1;
        }
        before = c;
    }
    None
}

// --- pieces of code ---------------------------------------------------------

fn at(kind: ExprKind, span: Span) -> Expr {
    Expr { kind, span }
}

fn var(name: &str, span: Span) -> Expr {
    at(ExprKind::Var(name.to_string()), span)
}

fn int(n: i64, span: Span) -> Expr {
    at(ExprKind::Int(n), span)
}

fn plus(name: &str, n: i64, span: Span) -> Expr {
    if n == 0 {
        return var(name, span);
    }
    at(ExprKind::Binary(BinOp::Add, Box::new(var(name, span)), Box::new(int(n, span))), span)
}

/// `__ui.method(args)`
fn ask(method: &str, args: Vec<Expr>, span: Span) -> Expr {
    at(ExprKind::MethodCall(Box::new(var("__ui", span)), method.to_string(), args), span)
}

fn run(e: Expr) -> Stmt {
    Stmt { span: e.span, kind: StmtKind::Expr(e) }
}

fn bind(name: &str, mutable: bool, init: Expr) -> Stmt {
    let span = init.span;
    Stmt { kind: StmtKind::Let { name: name.to_string(), ty: None, mutable, init }, span }
}

fn block(stmts: Vec<Stmt>, span: Span) -> Block {
    Block { stmts, span }
}

/// A `Color` with this number.
fn color(number: Expr) -> Expr {
    let span = number.span;
    at(ExprKind::StructLit(COLOR.to_string(), Vec::new(), vec![("number".to_string(), number)]), span)
}

fn nothing(span: Span) -> Expr {
    at(ExprKind::Bool(false), span)
}

/// Whether it is the same each time.
fn is_constant(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Int(_) | ExprKind::Big(_) | ExprKind::Float(_) | ExprKind::Str(_) | ExprKind::Bool(_) => true,
        ExprKind::Unary(UnOp::Neg, x) => is_constant(x),
        _ => false,
    }
}

/// What the first branch gives.
fn first_leaf(e: &Expr) -> Option<&Expr> {
    fn of(b: &Block) -> Option<&Expr> {
        match &b.stmts.last()?.kind {
            StmtKind::Give(e) => first_leaf(e),
            StmtKind::Block(b) | StmtKind::If { then_block: b, .. } => of(b),
            StmtKind::Match { arms, .. } => of(&arms.first()?.body),
            _ => None,
        }
    }
    match &e.kind {
        ExprKind::Value(b) => of(b),
        _ => Some(e),
    }
}

/// Whether it is no number of pixels, but `percent(...)` or texts.
fn is_length(e: &Expr, functions: &HashSet<String>) -> bool {
    matches!(&e.kind, ExprKind::Call(n, _) if matches!(n.as_str(), "percent" | "rem") && !functions.contains(n))
        || matches!(e.kind, ExprKind::Value(_)) && first_leaf(e).is_some_and(|l| matches!(l.kind, ExprKind::Str(_)))
}

/// Whether it is a variable or something in one, which can be written twice.
fn is_place(e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Var(_) => true,
        ExprKind::Field(x, _) => is_place(x),
        ExprKind::Index(x, i) => is_place(x) && (is_constant(i) || is_place(i)),
        _ => false,
    }
}

/// `gap = 8` in the arguments of a call, or a value without a name.
fn named(e: Expr) -> (Option<String>, Expr) {
    match e.kind {
        ExprKind::StructLit(n, _, mut fields) if n == NAMED && fields.len() == 1 => {
            let (name, value) = fields.remove(0);
            (Some(name), value)
        }
        kind => (None, Expr { kind, span: e.span }),
    }
}

/// A key and those that are held with it, as `std/ui/menu.snru` has them: `cmd+shift+o`.
fn shortcut(text: &str) -> Result<i64, String> {
    // From 1 on they are the numbers of `KeyCode`.
    const KEYS: [&str; 13] = ["enter", "escape", "tab", "backspace", "delete", "up", "down", "left", "right", "home", "end", "pageup", "pagedown"];
    let low = text.to_ascii_lowercase();
    // The last `+` can be the key itself.
    let (held, key) = match low.strip_suffix("++") {
        Some(held) => (Some(held), "+"),
        None => low.rsplit_once('+').filter(|(_, key)| !key.is_empty()).map_or((None, low.as_str()), |(held, key)| (Some(held), key)),
    };
    let mut mods = 0;
    for h in held.into_iter().flat_map(|h| h.split('+')) {
        let bit = match h {
            "shift" => 1,
            "ctrl" => 2,
            "alt" => 4,
            "cmd" => 8,
            _ => return Err(format!("`{}` in the shortcut `{}` is no key that is held; there are `cmd`, `shift`, `alt` and `ctrl`", h, text)),
        };
        if mods & bit != 0 {
            return Err(format!("`{}` is twice in the shortcut `{}`", h, text));
        }
        mods |= bit;
    }
    let mut signs = key.chars();
    let number = match (signs.next(), signs.next()) {
        (Some(c), None) if !c.is_whitespace() && !c.is_control() => {
            if mods & !1 == 0 {
                return Err(format!("the shortcut `{}` is what one types; write `cmd+{}`, or another one with `cmd`, `ctrl` or `alt`", text, key));
            }
            1000 + i64::from(u32::from(c))
        }
        _ => match (KEYS.iter().position(|k| *k == key), key.strip_prefix('f').and_then(|n| n.parse::<i64>().ok())) {
            (Some(i), _) => i as i64 + 1,
            (None, Some(n @ 1..=20)) => 100 + n,
            _ => return Err(format!("the shortcut `{}` has no key; that is a letter, a digit, a sign, `f1` to `f20`, or {}", text, listed(KEYS.iter().copied()))),
        },
    };
    Ok(number * 16 + mods)
}

/// Whether an `icon` or `image` says what it shows.
fn is_named(args: &[Expr]) -> bool {
    args.iter().any(|a| matches!(&a.kind, ExprKind::StructLit(n, _, fields) if n == NAMED && fields.len() == 1 && fields[0].0 == "label" && !matches!(&fields[0].1.kind, ExprKind::Str(s) if s.trim().is_empty())))
}

/// Whether a screen reader has something to say for what is in these elements.
fn has_text(b: &Block) -> bool {
    b.stmts.iter().any(|s| match &s.kind {
        StmtKind::If { then_block, else_block, .. } => has_text(then_block) || else_block.as_ref().is_some_and(has_text),
        StmtKind::Match { arms, .. } => arms.iter().any(|a| has_text(&a.body)),
        StmtKind::Expr(Expr { kind: ExprKind::Ui(ui), .. }) => matches!(&**ui, Ui::Rows(r) if has_text(&r.body)),
        StmtKind::Expr(Expr { kind: ExprKind::Call(name, args), .. }) => match element(name) {
            Some(e) if e.has_children => args.iter().any(|a| matches!(&a.kind, ExprKind::Ui(ui) if matches!(&**ui, Ui::Nodes(b) if has_text(b)))),
            // A component says what it has.
            Some(e) => e.name == "text" || matches!(e.name, "icon" | "image") && is_named(args),
            None => true,
        },
        StmtKind::Expr(_) => true,
        _ => false,
    })
}

impl Lower {
    fn is_type(&self, name: &str) -> bool {
        self.types.contains(name)
    }

    /// Finds the views that `std::ui::run` and the like get by name, and what no page can do.
    fn for_page(&mut self, program: &Program) {
        // How many arguments come after the view.
        const RUNS: [(&str, usize); 4] = [("std::ui::run", 0), ("std::ui::run_with", 0), ("std::ui::run_as", 0), ("std::ui::run_guarded", 1)];
        let mut folders = Vec::new();
        // One of the program itself has nothing to do with it.
        let mut has_own = false;
        let mut look = |e: &Expr| match &e.kind {
            ExprKind::Call(n, args) | ExprKind::GenericCall(n, _, args) => {
                let after = RUNS.iter().find(|(run, _)| run == n).map(|(_, after)| *after);
                if let Some(Expr { kind: ExprKind::Var(view), .. }) = after.and_then(|after| args.iter().rev().nth(after)) {
                    self.tops.insert(view.clone());
                }
            }
            ExprKind::MethodCall(_, m, _) if m == "open_folder" => folders.push(e.span),
            _ => {}
        };
        for item in &program.items {
            match item {
                Item::Fn(f) => every(&f.body, &mut look),
                Item::Impl { ty, methods, .. } => {
                    has_own |= !ty.to_string().starts_with("std::ui::Inbox") && methods.iter().any(|f| f.name == "open_folder");
                    methods.iter().for_each(|f| every(&f.body, &mut look));
                }
                _ => {}
            }
        }
        for span in folders.into_iter().filter(|_| !has_own) {
            self.error(span, "a page cannot open a folder; let the user choose files with `open_file`".to_string());
        }
    }

    fn error(&mut self, span: Span, msg: String) {
        self.errors.push(Problem { at: At::Program(span), msg, is_style: false });
    }

    // --- types --------------------------------------------------------------

    /// The types of the parameters and of the result of a function. Returns the message type
    /// of what gives a `Ui`.
    fn signature_types(&mut self, params: &mut Vec<(String, Type)>, ret: &mut Type, span: Span) -> Option<Type> {
        params.iter_mut().for_each(|(_, t)| self.parameter(t, span));
        let Some(message) = message_of(ret).cloned() else {
            self.kept(ret, span);
            return None;
        };
        *ret = Type::Unit;
        let own = params.first().is_some_and(|(n, _)| n == "self") as usize;
        params.splice(own..own, [("__ui".to_string(), frame(&message)), ("__slot".to_string(), Type::I64)]);
        Some(message)
    }

    fn parameter(&mut self, t: &mut Type, span: Span) {
        match t {
            Type::App(n, args) if n == UI && args.len() == 1 => *t = Type::Fn(vec![frame(&args[0]), Type::I64], Box::new(Type::Unit)),
            _ => self.kept(t, span),
        }
    }

    /// A type of something that stays, which a `Ui` does not.
    fn kept(&mut self, t: &mut Type, span: Span) {
        match t {
            Type::Fn(params, ret) => {
                params.iter_mut().for_each(|p| self.parameter(p, span));
                match message_of(ret).cloned() {
                    Some(message) => {
                        params.splice(0..0, [frame(&message), Type::I64]);
                        **ret = Type::Unit;
                    }
                    None => self.kept(ret, span),
                }
            }
            Type::App(n, _) if n == UI => {
                self.error(span, "a `Ui` cannot be kept; it is only the result or a parameter of a function".to_string());
                *t = Type::Unit;
            }
            Type::App(_, args) | Type::Tuple(args) => args.iter_mut().for_each(|a| self.kept(a, span)),
            Type::Array(x, _) | Type::Ref(x, _) => self.kept(x, span),
            _ => {}
        }
    }

    // --- functions ----------------------------------------------------------

    fn function(&mut self, f: &mut FnDecl) {
        match &f.ret {
            Type::App(n, _) if n == "Ui" && !self.is_type("Ui") => return self.error(f.span, "unknown type `Ui`; add `use std::ui::Ui;`".to_string()),
            Type::App(_, held) if f.is_async && held.first().is_some_and(|t| message_of(t).is_some()) => {
                return self.error(f.span, format!("`{}` gives a `Ui`, so it cannot be `async`; load what it shows in a task, and keep that in the model", f.name));
            }
            _ => {}
        }
        let gives = message_of(&f.ret).is_some();
        if gives {
            if f.is_extern || f.foreign.is_some() {
                self.error(f.span, format!("`{}` gives a `Ui`, so it cannot be `extern`", f.name));
            }
            if !f.ensures.is_empty() {
                self.error(f.span, format!("`{}` gives a `Ui`, which `ensures` cannot say anything about", f.name));
                f.ensures.clear();
            }
            self.returns(&f.body, &format!("`{}`", f.name), f.span);
        }
        let scope = parameters(&f.params);
        let message = self.signature_types(&mut f.params, &mut f.ret, f.span);
        let mut place = Place { scope, is_view: message.is_some(), message, within: if self.tops.contains(&f.name) { Within::Top } else { Within::Any } };
        self.view_body(&mut f.body, &mut place);
    }

    fn returns(&mut self, body: &Block, what: &str, span: Span) {
        if !crate::check::always_returns(body) {
            self.error(span, format!("{} has to end with a `ui {{ }}`, or another `Ui`, on every path", what));
        }
    }

    fn closure(&mut self, c: &mut ClosureExpr, place: &Place) {
        if message_of(&c.ret).is_some() {
            self.returns(&c.body, "this closure", c.span);
        }
        let mut scope = place.scope.clone();
        scope.extend(parameters(&c.params));
        let message = self.signature_types(&mut c.params, &mut c.ret, c.span);
        self.view_body(&mut c.body, &mut Place { scope, is_view: place.is_view || message.is_some(), message, within: Within::Any });
    }

    /// The same as `body`. What a view asks about the system it asks once, before anything else, so that closures in it can use the answer.
    fn view_body(&mut self, b: &mut Block, place: &mut Place) {
        if place.message.is_none() {
            return self.body(b, place);
        }
        let outer = std::mem::take(&mut self.asks);
        self.body(b, place);
        let asks = std::mem::replace(&mut self.asks, outer);
        let answers = ASKED.iter().zip(asks).filter(|(_, is)| *is).map(|((_, method, name), _)| bind(name, false, ask(method, Vec::new(), b.span)));
        b.stmts.splice(0..0, answers.collect::<Vec<_>>());
    }

    /// Statements of Saanru. `return` gives the `Ui` of the function, if it has one.
    fn body(&mut self, b: &mut Block, place: &mut Place) {
        let outer = place.scope.clone();
        for s in &mut b.stmts {
            self.stmt(s, place);
        }
        place.scope = outer;
    }

    fn stmt(&mut self, s: &mut Stmt, place: &mut Place) {
        match &mut s.kind {
            StmtKind::Return(Some(e)) if place.message.is_some() => {
                // `return if a { x } else { y };` returns from each branch.
                if let ExprKind::Value(b) = &mut e.kind {
                    let mut b = std::mem::replace(&mut **b, block(Vec::new(), s.span));
                    crate::sugar::gives_return(&mut b);
                    self.body(&mut b, place);
                    s.kind = StmtKind::Block(b);
                    return;
                }
                let e = std::mem::replace(e, nothing(s.span));
                let mut stmts = Vec::new();
                self.render(e, var("__slot", s.span), place, &mut stmts);
                stmts.push(Stmt { kind: StmtKind::Return(None), span: s.span });
                s.kind = StmtKind::Block(block(stmts, s.span));
            }
            StmtKind::Let { name, ty, init, .. } => {
                self.expr(init, place);
                if let Some(t) = ty {
                    self.kept(t, s.span);
                }
                let is_closure = matches!(init.kind, ExprKind::Closure(_));
                place.scope.insert(name.clone(), ty.as_ref().map_or(if is_closure { Known::Function } else { Known::Other }, known));
            }
            StmtKind::Assign { target, value } => {
                self.expr(target, place);
                self.expr(value, place);
            }
            StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => self.expr(e, place),
            StmtKind::If { cond, then_block, else_block } => {
                self.expr(cond, place);
                self.body(then_block, place);
                if let Some(b) = else_block {
                    self.body(b, place);
                }
            }
            StmtKind::While { cond, body, .. } => {
                self.expr(cond, place);
                self.body(body, place);
            }
            StmtKind::Block(b) => self.body(b, place),
            StmtKind::Match { scrutinee, arms } => {
                self.expr(scrutinee, place);
                for a in arms {
                    let outer = place.scope.clone();
                    place.scope.extend(a.pattern.binding_names().into_iter().map(|n| (n, Known::Other)));
                    self.body(&mut a.body, place);
                    place.scope = outer;
                }
            }
            StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
        }
    }

    /// An expression that is no element. What gives a `Ui` has no place here.
    fn expr(&mut self, e: &mut Expr, place: &Place) {
        let misplaced = match &mut e.kind {
            ExprKind::Call(n, _) | ExprKind::Var(n) if ASKED.iter().any(|a| a.0 == n) => {
                let i = ASKED.iter().position(|a| a.0 == n).unwrap_or(0);
                let is_call = matches!(&e.kind, ExprKind::Call(_, args) if args.is_empty());
                if is_call && place.is_view {
                    self.asks[i] = true;
                    *e = var(ASKED[i].2, e.span);
                    return;
                }
                Some(format!("`{}()` can only be asked in a function or closure that gives a `Ui`; hand on to others what it says", ASKED[i].0))
            }
            ExprKind::Ui(_) if place.message.is_none() => Some("`ui { }` can only be the result of a function or closure that returns a `Ui<M>`; write that type behind `->`".to_string()),
            ExprKind::Ui(_) => Some("`ui { }` can only be the result of the function, or an argument of a component".to_string()),
            ExprKind::Var(n) if place.scope.get(n) == Some(&Known::Ui) => Some(format!("`{}` is a `Ui`, which can only stand between elements, or be handed on to a component", n)),
            ExprKind::Call(n, _) | ExprKind::GenericCall(n, ..) if self.gives_ui(n, place) => {
                Some(format!("`{}` gives a `Ui`, which can only stand between elements, or be the result of a function", n))
            }
            ExprKind::Closure(c) => {
                self.closure(c, place);
                None
            }
            // `style("p-4")`: the number of what these classes come to.
            ExprKind::Call(n, args) if n == STYLE => {
                match args.as_mut_slice() {
                    [text] => {
                        self.class_ids(text, Layer::Style);
                        *n = "std::ui::styled".to_string();
                        None
                    }
                    _ => Some("`style` takes one text with classes".to_string()),
                }
            }
            ExprKind::Value(b) => {
                self.body(b, &mut place.clone());
                None
            }
            // `color("#3b82f6")`, which is a number when the program runs.
            ExprKind::Call(n, args) if n == COLOR_OF => match std::mem::take(args).as_mut_slice() {
                [text] => {
                    self.leaves(text, &mut |l, text, span| l.looks.color(text, span), "`color` takes a text in the program, or an `if` or `match` that gives texts: the compiler has to see them all; for a color that is computed there are `rgb`, `rgba` and `hsl`");
                    self.expr(text, place);
                    *e = color(std::mem::replace(text, nothing(e.span)));
                    return;
                }
                _ => Some("`color` takes one text with a color, such as `\"#3b82f6\"`".to_string()),
            },
            ExprKind::MethodCall(base, m, args) if matches!(&base.kind, ExprKind::Var(n) if place.scope.get(n) == Some(&Known::Canvas)) => {
                for i in PAINTS.iter().find(|p| p.0 == m).map_or(&[][..], |p| p.1) {
                    if let Some(a) = args.get_mut(*i) {
                        self.paint(a);
                    }
                }
                None
            }
            ExprKind::Cast(_, t) => {
                self.kept(t, e.span);
                None
            }
            _ => None,
        };
        if let Some(msg) = misplaced {
            self.error(e.span, msg);
            *e = nothing(e.span);
            return;
        }
        for x in e.children_mut() {
            self.expr(x, place);
        }
    }

    /// A color in a call on a `Canvas`: a text, or `rgb(0x3b82f6)`, is a `Color`, and one that the program has is only looked at.
    fn paint(&mut self, e: &mut Expr) {
        if matches!(e.kind, ExprKind::Borrow(..)) {
            return;
        }
        self.color_value(e, false);
        let span = e.span;
        *e = at(ExprKind::Borrow(Box::new(std::mem::replace(e, nothing(span))), false), span);
    }

    /// With `is_given` a color of the program has to be a copy, since a branch gives it away.
    fn color_value(&mut self, e: &mut Expr, is_given: bool) {
        let span = e.span;
        let is_kept = is_given && is_place(e);
        match &mut e.kind {
            ExprKind::Str(text) => {
                let number = self.looks.color(text, span).unwrap_or_else(|p| {
                    self.errors.push(p);
                    0
                });
                *e = color(int(number, span));
            }
            ExprKind::Int(n) => {
                let msg = format!("a color is written `rgb(0x{:06x})`, or as in CSS: `\"#{:06x}\"`", n, n);
                self.error(span, msg);
            }
            // Those of a property of CSS, here without a `use`.
            ExprKind::Call(n, args) if matches!(n.as_str(), "rgb" | "rgba") && !self.functions.contains(n) && args.len() == 1 => {
                let x = Box::new(args.remove(0));
                let times = |op, a: Box<Expr>, n| Box::new(at(ExprKind::Binary(op, a, Box::new(int(n, span))), span));
                *e = color(*if n == "rgb" { times(BinOp::Add, times(BinOp::Mul, times(BinOp::Rem, x, 1 << 24), 256), 255) } else { times(BinOp::Rem, x, 1 << 32) });
            }
            ExprKind::Value(b) => self.color_branches(b),
            _ if is_kept => *e = at(ExprKind::MethodCall(Box::new(std::mem::replace(e, nothing(span))), "clone".to_string(), Vec::new()), span),
            _ => {}
        }
    }

    fn color_branches(&mut self, b: &mut Block) {
        match b.stmts.last_mut().map(|s| &mut s.kind) {
            Some(StmtKind::Give(e)) => self.color_value(e, true),
            Some(StmtKind::Block(b)) => self.color_branches(b),
            Some(StmtKind::If { then_block, else_block, .. }) => std::iter::once(then_block).chain(else_block).for_each(|b| self.color_branches(b)),
            Some(StmtKind::Match { arms, .. }) => arms.iter_mut().for_each(|a| self.color_branches(&mut a.body)),
            _ => {}
        }
    }

    fn gives_ui(&self, name: &str, place: &Place) -> bool {
        match place.scope.get(name) {
            Some(k) => *k == Known::Component,
            None => self.fns.contains_key(name),
        }
    }

    // --- what gives a `Ui` --------------------------------------------------

    /// The statements that put what `e` gives into `slot`.
    fn render(&mut self, mut e: Expr, slot: Expr, place: &Place, out: &mut Vec<Stmt>) {
        let span = e.span;
        let lead = |slot: Expr| [var("__ui", span), slot];
        match &mut e.kind {
            ExprKind::Ui(ui) => {
                if let Ui::Nodes(b) = std::mem::replace(&mut **ui, Ui::Nodes(block(Vec::new(), span))) {
                    out.push(self.nodes(b, slot, place));
                }
            }
            ExprKind::Var(n) if place.scope.get(n) == Some(&Known::Ui) => {
                out.push(run(at(ExprKind::Call(n.clone(), lead(slot).into()), span)));
            }
            ExprKind::Call(n, args) if place.scope.get(n) == Some(&Known::Component) => {
                self.said.arguments.extend(args.iter().map(|a| a.span));
                args.iter_mut().for_each(|a| self.expr(a, place));
                args.splice(0..0, lead(slot));
                out.push(run(e));
            }
            ExprKind::Call(n, args) | ExprKind::GenericCall(n, _, args) if self.gives_ui(n, place) => {
                let decl = self.fns[n.as_str()].clone();
                let given = self.arguments(&decl, std::mem::take(args), span, place);
                *args = lead(slot).into_iter().chain(given).collect();
                out.push(run(e));
            }
            ExprKind::MethodCall(base, m, args) | ExprKind::GenericMethod(base, m, _, args) if self.methods.contains_key(m.as_str()) => {
                self.expr(base, place);
                let decl = self.methods[m.as_str()].clone();
                let given = self.arguments(&decl, std::mem::take(args), span, place);
                *args = lead(slot).into_iter().chain(given).collect();
                out.push(run(e));
            }
            // A function in a field: the checker knows what it gives.
            ExprKind::CallValue(callee, args) => {
                self.expr(callee, place);
                self.said.arguments.extend(args.iter().map(|a| a.span));
                args.iter_mut().for_each(|a| self.expr(a, place));
                args.splice(0..0, lead(slot));
                out.push(run(e));
            }
            ExprKind::Call(n, _) | ExprKind::Var(n) if is_element(n) && !place.scope.contains_key(n.as_str()) => {
                self.error(span, format!("`{}` is an element, which stands in a `ui {{ }}`; write `ui {{ {}(...) }}`", n, n));
            }
            ExprKind::Call(n, _) | ExprKind::GenericCall(n, ..) => {
                let close: Vec<&str> = ELEMENTS.iter().map(|e| e.name).collect();
                let shown: Vec<String> = close.iter().map(|c| format!("`{}`", c)).collect();
                let msg = format!("`{}` is no element, and no function that returns a `Ui`; there are {}", n, shown.join(", "));
                self.error(span, msg);
            }
            ExprKind::Var(n) => self.error(span, format!("`{}` is no `Ui`; an element that shows it is `text({})`", n, n)),
            ExprKind::Str(_) => self.error(span, "a text is no element; write `text(\"...\")`".to_string()),
            _ => self.error(span, "this is no `Ui`; an element, a component or `ui { }` has to stand here".to_string()),
        }
    }

    /// The arguments of a component in the order of its parameters.
    fn arguments(&mut self, f: &FnDecl, args: Vec<Expr>, span: Span, place: &Place) -> Vec<Expr> {
        let name = f.name.rsplit("::").next().unwrap_or(&f.name);
        let params: Vec<&(String, Type)> = f.params.iter().filter(|(n, _)| n != "self").collect();
        let mut found: Vec<Option<Expr>> = params.iter().map(|_| None).collect();
        let mut next = 0;
        for a in args {
            let here = a.span;
            let (label, value) = named(a);
            // The block behind the call is for the last parameter that is a `Ui`.
            let is_block = label.is_none() && matches!(&value.kind, ExprKind::Ui(ui) if matches!(&**ui, Ui::Nodes(b) if b.span == value.span));
            let to = match &label {
                Some(l) => params.iter().position(|(n, _)| n == l),
                None if is_block => params.iter().rposition(|(_, t)| message_of(t).is_some()),
                None => {
                    next += 1;
                    Some(next - 1).filter(|i| *i < params.len())
                }
            };
            match (to, label) {
                (Some(i), _) if found[i].is_none() => found[i] = Some(value),
                (Some(i), _) => self.error(here, format!("duplicate argument `{}` of `{}`", params[i].0, name)),
                (None, Some(l)) => self.error(here, format!("`{}` has no parameter `{}`; it has {}", name, l, listed(params.iter().map(|(n, _)| n.as_str())))),
                (None, None) if is_block => self.error(here, format!("`{}` takes no block; it has no parameter of the type `Ui`", name)),
                (None, None) => self.error(here, format!("`{}` takes {} argument(s)", name, params.len())),
            }
        }
        let mut out = Vec::new();
        for ((param, ty), value) in params.into_iter().zip(found) {
            out.push(match (value, message_of(ty)) {
                (Some(v), Some(_)) => self.lent(v, place),
                (Some(mut v), None) => {
                    self.said.arguments.push(v.span);
                    self.expr(&mut v, place);
                    v
                }
                (None, _) => match left_out(ty, f, place) {
                    Some(no) => at(no, span),
                    None => {
                        self.error(span, format!("`{}` needs its argument `{}`", name, param));
                        nothing(span)
                    }
                },
            });
        }
        out
    }

    /// A `Ui` as an argument: a closure that puts it where the component says.
    fn lent(&mut self, e: Expr, place: &Place) -> Expr {
        let span = e.span;
        if matches!(&e.kind, ExprKind::Var(n) if place.scope.get(n) == Some(&Known::Ui)) {
            return e;
        }
        let Some(message) = place.message.clone() else { return nothing(span) };
        let mut stmts = Vec::new();
        self.render(e, var("__slot", span), &Place { within: Within::Any, ..place.clone() }, &mut stmts);
        let params = vec![("__ui".to_string(), frame(&message)), ("__slot".to_string(), Type::I64)];
        at(ExprKind::Closure(ClosureExpr { params, ret: Type::Unit, body: block(stmts, span), span, lends: true }), span)
    }

    // --- elements -----------------------------------------------------------

    /// `{ ... }` of elements in `slot`.
    fn nodes(&mut self, b: Block, slot: Expr, place: &Place) -> Stmt {
        let span = b.span;
        self.sites += 1;
        let number = self.sites;
        let mut site = Site::default();
        let mut each = Vec::new();
        // The rows of a `list` are in no block within it.
        let outer = self.sight.take();
        self.children(b.stmts, -1, &mut site, &mut each, place);
        self.sight = outer;
        self.places.push((number, std::mem::take(&mut site.spans)));
        let mut stmts = vec![
            bind("__b", false, ask("enter", vec![slot, int(number, span), int(site.nodes, span), int(site.slots, span)], span)),
            bind("__n", false, ask("nodes_of", vec![var("__b", span)], span)),
            bind("__s", false, ask("slots_of", vec![var("__b", span)], span)),
        ];
        if !site.make.is_empty() {
            stmts.push(Stmt { kind: StmtKind::If { cond: ask("is_new", Vec::new(), span), then_block: block(site.make, span), else_block: None }, span });
        }
        stmts.extend(each);
        Stmt { kind: StmtKind::Block(block(stmts, span)), span }
    }

    fn children(&mut self, stmts: Vec<Stmt>, parent: i64, site: &mut Site, each: &mut Vec<Stmt>, place: &Place) {
        let mut place = place.clone();
        // Its variables are not those of the elements around it.
        let has_let = stmts.iter().any(|s| matches!(s.kind, StmtKind::Let { .. }));
        let span = stmts.first().map_or_else(Span::default, |s| s.span);
        let mut own = Vec::new();
        let out = if has_let { &mut own } else { &mut *each };
        for mut s in stmts {
            match s.kind {
                StmtKind::Let { .. } => {
                    self.stmt(&mut s, &mut place);
                    out.push(s);
                }
                StmtKind::Expr(e) => self.node(e, parent, site, out, &place),
                _ => {
                    let slot = self.hole("hole", parent, site, s.span);
                    out.push(self.choice(s, slot, &place));
                }
            }
        }
        if has_let {
            each.push(Stmt { kind: StmtKind::Block(block(own, span)), span });
        }
    }

    /// A place among the elements where something can change. Returns its slot.
    fn hole(&mut self, kind: &str, parent: i64, site: &mut Site, span: Span) -> Expr {
        let slot = plus("__s", site.slots, span);
        let args = vec![plus("__n", site.nodes, span), above(parent, span), slot.clone()];
        site.make.push(run(ask(kind, args, span)));
        site.nodes += 1;
        site.slots += 1;
        slot
    }

    /// An `if` or `match` whose branches go to `slot`.
    fn choice(&mut self, mut s: Stmt, slot: Expr, place: &Place) -> Stmt {
        let span = s.span;
        match &mut s.kind {
            StmtKind::If { cond, then_block, else_block } => {
                self.expr(cond, place);
                self.branch(then_block, &slot, place);
                self.branch(else_block.get_or_insert_with(|| block(Vec::new(), span)), &slot, place);
            }
            StmtKind::Match { scrutinee, arms } => {
                self.expr(scrutinee, place);
                for a in arms {
                    let mut place = place.clone();
                    place.scope.extend(a.pattern.binding_names().into_iter().map(|n| (n, Known::Other)));
                    // No element, and it stays the first of the statements.
                    let mut guard = a.guard().is_some().then(|| a.body.stmts.remove(0));
                    if let Some(Stmt { kind: StmtKind::Guard(e), .. }) = &mut guard {
                        self.expr(e, &place);
                    }
                    self.branch(&mut a.body, &slot, &place);
                    a.body.stmts.splice(..0, guard);
                }
            }
            _ => self.error(span, "this cannot stand between elements".to_string()),
        }
        s
    }

    fn branch(&mut self, b: &mut Block, slot: &Expr, place: &Place) {
        let span = b.span;
        let mut stmts = std::mem::take(&mut b.stmts);
        let stmt = match stmts.as_slice() {
            [] => run(ask("clear", vec![slot.clone()], span)),
            // `else if`
            [Stmt { kind: StmtKind::If { .. } | StmtKind::Match { .. }, .. }] => self.choice(stmts.remove(0), slot.clone(), place),
            _ => self.nodes(block(stmts, span), slot.clone(), place),
        };
        b.stmts = vec![stmt];
    }

    fn node(&mut self, e: Expr, parent: i64, site: &mut Site, out: &mut Vec<Stmt>, place: &Place) {
        let span = e.span;
        match e.kind {
            ExprKind::Ui(ui) => match *ui {
                Ui::Rows(r) => {
                    let slot = self.hole("list", parent, site, span);
                    let sight = self.sight.take_if(|s| s.parent == parent);
                    let stmt = self.rows(r, slot, sight, span, place);
                    out.push(stmt);
                }
                // Only a `(` in front of it makes this more than a name and its block.
                Ui::Nodes(_) => self.error(span, NESTED.to_string()),
            },
            ExprKind::Call(name, _) if name == "ui" && !place.scope.contains_key("ui") => self.error(span, NESTED.to_string()),
            ExprKind::Call(name, args) => match element(&name) {
                Some(kind) => self.element(kind, args, span, parent, site, out, place),
                None => {
                    let slot = self.hole("hole", parent, site, span);
                    self.render(at(ExprKind::Call(name, args), span), slot, place, out);
                }
            },
            kind => {
                let slot = self.hole("hole", parent, site, span);
                self.render(at(kind, span), slot, place, out);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn element(&mut self, el: &'static Element, args: Vec<Expr>, span: Span, parent: i64, site: &mut Site, out: &mut Vec<Stmt>, place: &Place) {
        let is_entry = matches!(el.name, "menu" | "item" | "separator");
        let is_tray = el.name == "tray";
        let is_window = el.name == "window";
        if place.within == Within::Menu && !is_entry {
            self.error(span, format!("`{}` cannot stand in a menu, which the system shows; there are `item`, `menu` and `separator`, also in an `if`, `match` or `for`", el.name));
        } else if place.within == Within::Element && is_entry && el.name != "menu" {
            self.error(span, format!("`{}` can only stand in a `menu` or a `select`", el.name));
        } else if crate::web::is_on() && is_window {
            self.error(span, "a page cannot open a `window`; show what is in it as a `dialog`, or in a part of the page with an `if`".to_string());
        } else if place.within == Within::Top && el.name == "menu" {
            self.error(span, "a page has no menu bar; put the `menu` in an element, whose context menu it is then, or use buttons".to_string());
        } else if crate::web::is_on() && is_tray {
            self.error(span, "a page has no `tray`; show what is in it in the page itself".to_string());
        } else if place.within != Within::Any && place.within != Within::Top && is_tray {
            self.error(span, "a `tray` can only stand at the outermost level of the `ui { }` of the main window, also in an `if`, `match` or `for` there; write `ui { column { ... } tray(\"Name\") { ... } }`".to_string());
        } else if place.within != Within::Any && place.within != Within::Top && is_window {
            self.error(span, "a `window` can only stand at the outermost level of a `ui { }`, also in an `if`, `match` or `for` there; write `ui { column { ... } window(\"Title\") { ... } }`".to_string());
        }
        if let Some(page) = &mut self.looks.page {
            page.elements.insert(el.name);
        }
        self.has_gauges |= matches!(el.name, "slider" | "progress");
        self.has_tabs |= matches!(el.name, "tab" | "tabs");
        let within = &Place { within: if matches!(el.name, "menu" | "select" | "tray") { Within::Menu } else { Within::Element }, ..place.clone() };
        let own = site.nodes;
        site.nodes += 1;
        site.spans.push((own, span));
        site.make.push(run(ask("node", vec![plus("__n", own, span), above(parent, span), var(&format!("std::ui::{}", el.kind), span)], span)));
        let mut inside = None;
        let mut is_named = false;
        let mut seen = HashSet::new();
        let mut own_look: Vec<(String, String, Span)> = Vec::new();
        let mut of_rows = [None, None, None];
        for a in args {
            let here = a.span;
            let (label, mut value) = named(a);
            if let (None, ExprKind::Ui(ui)) = (&label, &mut value.kind) {
                if let Ui::Nodes(b) = std::mem::replace(&mut **ui, Ui::Nodes(block(Vec::new(), here))) {
                    inside = Some(b);
                }
                continue;
            }
            let Some(property) = label.or(el.first.filter(|f| !seen.contains(*f)).map(str::to_string)) else {
                self.error(here, format!("`{}` takes {} argument(s) without a name; its properties are written `name = value`", el.name, usize::from(el.first.is_some())));
                continue;
            };
            if (is_entry || is_tray) && !el.properties.contains(&property.as_str()) && !el.events.iter().any(|(p, _)| *p == property) {
                let has = el.properties.iter().copied().chain(el.events.iter().map(|(p, _)| *p));
                self.error(here, format!("`{}` has no property `{}`; the system shows it, and it has {}", el.name, property, listed(has)));
            } else if is_window && matches!(property.as_str(), "label" | "hidden" | "tip" | "max_width" | "max_height") {
                let instead = match property.as_str() {
                    "label" => "a screen reader says its title",
                    "tip" => "give one to an element in it",
                    "hidden" => "it is there as long as the view has it, so put it in an `if`",
                    _ => "the user can make it as large as the screen, or with `resizable = false` not change it",
                };
                self.error(here, format!("`window` has no property `{}`; {}", property, instead));
            } else if is_window && (WINDOW_SIZES.contains(&property.as_str()) || matches!(property.as_str(), "glass" | "has_title_bar" | "resizable")) {
                if WINDOW_SIZES.contains(&property.as_str()) && (is_length(&value, &self.functions) || matches!(value.kind, ExprKind::Str(_) | ExprKind::Float(_))) {
                    self.error(here, format!("`{}` of a `window` is a whole number of pixels; write `{} = 320`", property, property));
                    continue;
                }
                self.said.properties.push((value.span, property.clone()));
                self.set(&format!("set_window_{}", property), own, value, here, site, out, place);
            } else if property == "shortcut" && is_entry {
                self.has_keys = true;
                match &value.kind {
                    ExprKind::Str(text) => match shortcut(text) {
                        Ok(key) => site.make.push(run(ask("set_shortcut", vec![plus("__n", own, here), int(key, here)], here))),
                        Err(msg) => self.error(here, msg),
                    },
                    _ => self.error(here, "`shortcut` takes a text in the program, such as `\"cmd+shift+o\"`".to_string()),
                }
            } else if property == KEY {
                self.has_keys = true;
                let reply = self.reply(value, ask("pressed", Vec::new(), here), "`on_key` takes a function; write `on_key = |k: Key| -> Maybe<Msg> { ... }`, which gives `Maybe::No` for other keys", place);
                let asked = ask("asks_key", vec![plus("__n", own, here)], here);
                let then_block = block(vec![run(ask("replies", vec![reply], here))], here);
                out.push(Stmt { kind: StmtKind::If { cond: asked, then_block, else_block: None }, span: here });
            } else if let Some((_, event, value_of)) = HEARD.iter().find(|h| h.0 == property) {
                self.has_ears = true;
                let event_is = var(&format!("std::ui::{}", event), here);
                site.make.push(run(ask("hears", vec![plus("__n", own, here), event_is.clone()], here)));
                let (asked, answer) = if *event == "POINTER" {
                    let given = ask(value_of, vec![plus("__n", own, here)], here);
                    let reply = self.reply(value, given, "`on_pointer` takes a function; write `on_pointer = |p: Pointer| -> Maybe<Msg> { ... }`, which gives `Maybe::No` for what it does not take", place);
                    (ask("asks_pointer", vec![plus("__n", own, here)], here), ask("takes", vec![plus("__n", own, here), reply], here))
                } else {
                    let message = self.message(value, Some(value_of), place);
                    (ask("asks", vec![plus("__n", own, here), event_is], here), ask("answers", vec![message], here))
                };
                out.push(Stmt { kind: StmtKind::If { cond: asked, then_block: block(vec![run(answer)], here), else_block: None }, span: here });
            } else if el.name == "canvas" && property == "draw" {
                self.said.properties.push((value.span, property.clone()));
                let is_function = match &value.kind {
                    ExprKind::Var(n) => place.scope.get(n).map_or_else(|| self.functions.contains(n), |k| *k == Known::Function),
                    k => matches!(k, ExprKind::Closure(_)),
                };
                if !is_function {
                    self.error(here, "`draw` takes a function; write `draw = |c: &mut Canvas| { ... }`, or the name of one that takes a `&mut Canvas`".to_string());
                }
                lends(&mut value);
                self.expr(&mut value, place);
                out.push(run(ask("set_draw", vec![plus("__n", own, here), value], here)));
            } else if let (true, Some((_, which))) = (matches!(el.name, "slider" | "progress") && el.properties.contains(&property.as_str()), AMOUNTS.iter().find(|a| a.0 == property)) {
                // An `i64` or an `f64`, which is known once there are types.
                let constant = is_constant(&value);
                if !matches!(value.kind, ExprKind::Int(_) | ExprKind::Float(_)) {
                    self.said.amounts.push(value.span);
                }
                self.expr(&mut value, place);
                let set = run(ask("set_amount", vec![plus("__n", own, here), var(&format!("std::ui::gauge::{}", which), here), value], here));
                if constant { site.make.push(set) } else { out.push(set) }
            } else if el.name == "list" && property == "row_index" {
                self.has_talls = true;
                self.has_index = true;
                self.has_stuck = true;
                self.said.properties.push((value.span, property.clone()));
                self.expr(&mut value, place);
                of_rows[2] = Some(value);
            } else if el.name == "list" && (property == "header" || property == "row_height" && self.is_function(&value, place)) {
                if !self.is_function(&value, place) {
                    self.error(here, "`header` of a `list` takes a function that says which rows are headers, `header = |i: i64| -> bool { ... }`; one above all rows stands in the block, before the `for`".to_string());
                    continue;
                }
                self.has_talls = true;
                self.has_stuck |= property == "header";
                self.said.properties.push((value.span, property.clone()));
                lends(&mut value);
                self.expr(&mut value, place);
                of_rows[usize::from(property == "header")] = Some(value);
            } else if property == "show" && el.properties.contains(&"show") {
                self.has_ears = true;
                self.said.properties.push((value.span, property.clone()));
                self.set(if el.name == "list" { "set_show" } else { "set_show_label" }, own, value, here, site, out, place);
            } else if let Some((_, event)) = el.events.iter().chain([&DROP]).find(|(p, _)| *p == property) {
                if property == DROP.0 {
                    site.make.push(run(ask("can_drop", vec![plus("__n", own, here)], here)));
                } else if is_window {
                    // Only then it has a button for it.
                    site.make.push(run(ask("can_close", vec![plus("__n", own, here)], here)));
                } else if is_tray {
                    site.make.push(run(ask("can_press", vec![plus("__n", own, here)], here)));
                }
                let node = plus("__n", own, here);
                let value_of = match *event {
                    "INPUT_TEXT" | "CHANGE" if el.name == "slider" => Some("slid"),
                    "INPUT_TEXT" => Some("typed"),
                    "CHANGE" => Some("checked_now"),
                    "DROP" => Some("dropped"),
                    _ => None,
                };
                if value_of == Some("slid") {
                    self.said.slides.push(value.span);
                }
                let message = self.message(value, value_of, place);
                let asked = ask("asks", vec![node, var(&format!("std::ui::{}", event), here)], here);
                let then_block = block(vec![run(ask("answers", vec![message], here))], here);
                out.push(Stmt { kind: StmtKind::If { cond: asked, then_block, else_block: None }, span: here });
            } else if el.name == "icon" && property == "name" {
                self.leaves(&mut value, &mut |l, text, span| l.icons.find(text, span), "`icon` takes its name as a text, or an `if` or `match` that gives texts: the compiler has to see them all; write `icon(if m.done { \"check\" } else { \"x\" })`");
                self.set("set_icon", own, value, here, site, out, place);
            } else if (el.name == "item" || is_tray) && property == "icon" {
                // One more than its number: an item can have none, which is 0.
                self.leaves(&mut value, &mut |l, text, span| if text.is_empty() { Ok(0) } else { l.icons.find(text, span).map(|i| i + 1) }, "`icon` of an `item` or a `tray` takes a name as a text, or an `if` or `match` that gives texts: the compiler has to see them all; write `icon = \"trash\"`, or `icon = if m.done { \"check\" } else { \"\" }`");
                self.set("set_item_icon", own, value, here, site, out, place);
            } else if el.name == "image" && property == "src" {
                // It is only looked at, whether it is a text or a picture.
                match &value.kind {
                    ExprKind::Str(path) => self.images.push(path.clone()),
                    _ => self.said.sources.push(value.span),
                }
                self.said.properties.push((value.span, property.clone()));
                if is_place(&value) {
                    value = at(ExprKind::Borrow(Box::new(value), false), here);
                }
                self.set("set_src", own, value, here, site, out, place);
            } else if property == "class" {
                self.class_ids(&mut value, Layer::Class);
                self.set("set_class", own, value, here, site, out, place);
            } else if property == "style" {
                self.expr(&mut value, place);
                match value.kind {
                    ExprKind::Call(n, mut args) if n == "std::ui::styled" && args.len() == 1 => {
                        let id = args.remove(0);
                        let is_same = is_constant(&id);
                        let set = run(ask("set_style", vec![plus("__n", own, here), id], here));
                        if is_same { site.make.push(set) } else { out.push(set) }
                    }
                    kind => {
                        let value = at(kind, here);
                        let value = if is_place(&value) { at(ExprKind::Borrow(Box::new(value), false), here) } else { value };
                        let method = if matches!(value.kind, ExprKind::Borrow(..)) { "set_style_of" } else { "take_style" };
                        self.said.properties.push((here, "style".to_string()));
                        out.push(run(ask(method, vec![plus("__n", own, here), value], here)));
                    }
                }
            } else if let (Some(text), true) = (self.literal(&property, &value), style::is_property(&property.replace('_', "-")) && !(el.properties.contains(&property.as_str()) && matches!(value.kind, ExprKind::Int(_)))) {
                own_look.push((property.replace('_', "-"), text, here));
            } else if style::is_property(&property.replace('_', "-")) && !(el.properties.contains(&property.as_str()) && !is_length(&value, &self.functions)) {
                self.look(&property, value, own, here, out, place);
            } else if el.properties.contains(&property.as_str()) || COMMON.contains(&property.as_str()) {
                is_named |= property == "label";
                self.has_tips |= property == "tip";
                let constant = is_constant(&value);
                self.expr(&mut value, place);
                let set = run(ask(&format!("set_{}", property), vec![plus("__n", own, here), value], here));
                if constant { site.make.push(set) } else { out.push(set) }
            } else {
                let common = if is_window { &[] } else { COMMON };
                let has = el.properties.iter().chain(common).copied().chain(el.events.iter().map(|(p, _)| *p)).chain([KEY, DROP.0]).chain(HEARD.iter().map(|h| h.0)).chain(["class", "style"]);
                self.error(here, format!("`{}` has no property `{}`; it has {}, and those of CSS such as `width`", el.name, property, listed(has)));
            }
            seen.insert(property);
        }
        if !own_look.is_empty() {
            match self.looks.own(&own_look, false) {
                Ok(id) => site.make.push(run(ask("set_look", vec![plus("__n", own, span), int(id, span)], span))),
                Err(e) => self.errors.push(e),
            }
        }
        if let Some(first) = el.first.filter(|f| !seen.contains(*f)) {
            self.error(span, format!("`{}` needs its {}; write `{}(...)`", el.name, first, el.name));
        }
        let needs_name = match el.name {
            "input" | "textarea" | "checkbox" | "select" | "dialog" | "slider" | "progress" => !is_named,
            "button" | "tab" => !is_named && !inside.as_ref().is_some_and(has_text),
            _ => false,
        };
        if needs_name {
            let or = if matches!(el.name, "button" | "tab") { "a `text` in it or " } else { "" };
            self.error(span, format!("`{}` needs {}a `label`, which is what a screen reader says; write `label = \"...\"`", el.name, or));
        }
        if el.name == "canvas" {
            self.has_canvas = true;
            if !seen.contains("draw") {
                self.error(span, "`canvas` needs what it draws; write `canvas(width = 300, height = 80, draw = |c: &mut Canvas| { ... })`".to_string());
            }
            // One of these can make it higher than nothing.
            if !["class", "style", "height", "min_height", "flex_grow", "flex", "inset", "bottom", "aspect_ratio"].iter().any(|p| seen.contains(*p)) {
                self.error(span, "`canvas` has no size of its own; write `width = 300, height = 80`, or give it a `class` that says it".to_string());
            }
        }
        if el.name == "image" && !is_named {
            self.error(span, "`image` needs a `label`, which is what a screen reader says; write `label = \"...\"`, or `label = \"\"` for one that says nothing new".to_string());
        }
        if el.name == "list" {
            if seen.contains("row_index") && (seen.contains("row_height") || seen.contains("header")) {
                self.error(span, "`row_index` supplies both row heights and headers; leave out `row_height` and `header`".to_string());
            } else if !seen.contains("row_height") && !seen.contains("row_index") {
                self.error(span, "`list` needs the height of each row; write `row_height = 32`, in pixels".to_string());
            }
            let stmts = inside.map(|b| b.stmts).unwrap_or_default();
            let is_for = |s: &Stmt| matches!(&s.kind, StmtKind::Expr(Expr { kind: ExprKind::Ui(ui), .. }) if matches!(&**ui, Ui::Rows(_)));
            if stmts.iter().filter(|s| is_for(s)).count() != 1 || !stmts.last().is_some_and(is_for) {
                self.error(span, "`list` takes one `for` with its rows, and before that only the header above them; put other elements above or below the `list`".to_string());
                return;
            }
            self.has_stuck |= stmts.iter().any(|s| !is_for(s) && !matches!(s.kind, StmtKind::Let { .. }));
            let [heights, headers, index] = of_rows;
            let outer = self.sight.replace(Sight { node: plus("__n", own, span), parent: own, heights, headers, index });
            self.children(stmts, own, site, out, within);
            self.sight = outer;
            return;
        }
        match inside {
            Some(b) if el.has_children => self.children(b.stmts, own, site, out, within),
            Some(b) => self.error(b.span, format!("`{}` takes no block; nothing can be in it", el.name)),
            None => {}
        }
    }

    /// A property with a number, which only runs again when it can change.
    #[allow(clippy::too_many_arguments)]
    fn set(&mut self, method: &str, node: i64, mut value: Expr, here: Span, site: &mut Site, out: &mut Vec<Stmt>, place: &Place) {
        let constant = is_constant(&value);
        self.expr(&mut value, place);
        let set = run(ask(method, vec![plus("__n", node, here), value], here));
        if constant { site.make.push(set) } else { out.push(set) }
    }

    /// Puts numbers in place of texts with classes, also in an `if` or `match`.
    fn class_ids(&mut self, e: &mut Expr, layer: Layer) {
        self.leaves(e, &mut |l, text, span| l.looks.classes(text, span, layer), "`class` takes a text, or an `if` or `match` that gives texts: the compiler has to see them all; write `class = if m.done { \"opacity-50\" } else { \"\" }`");
    }

    fn leaves(&mut self, e: &mut Expr, id: &mut dyn FnMut(&mut Lower, &str, Span) -> Result<i64, Problem>, otherwise: &str) {
        let span = e.span;
        match &mut e.kind {
            ExprKind::Str(text) => {
                let text = std::mem::take(text);
                let id = id(self, &text, span).unwrap_or_else(|p| {
                    self.errors.push(p);
                    0
                });
                e.kind = ExprKind::Int(id);
            }
            ExprKind::Value(b) => self.leaves_of(b, id, otherwise),
            _ => self.error(span, otherwise.to_string()),
        }
    }

    fn leaves_of(&mut self, b: &mut Block, id: &mut dyn FnMut(&mut Lower, &str, Span) -> Result<i64, Problem>, otherwise: &str) {
        let Some(last) = b.stmts.last_mut() else { return };
        match &mut last.kind {
            StmtKind::Give(e) => self.leaves(e, id, otherwise),
            StmtKind::Block(b) => self.leaves_of(b, id, otherwise),
            StmtKind::If { then_block, else_block, .. } => {
                self.leaves_of(then_block, id, otherwise);
                if let Some(b) = else_block {
                    self.leaves_of(b, id, otherwise);
                }
            }
            StmtKind::Match { arms, .. } => arms.iter_mut().for_each(|a| self.leaves_of(&mut a.body, id, otherwise)),
            _ => self.error(last.span, otherwise.to_string()),
        }
    }

    /// Whether this is a function of the program, and not what a property of CSS has it for. A `use` for colors of a `canvas` does no harm.
    fn is_other(&self, name: &str) -> bool {
        self.functions.contains(name) && !matches!(name, "std::ui::rgb" | "std::ui::rgba")
    }

    /// The value of a property of CSS as CSS has it, when the program says it with a constant.
    fn literal(&self, property: &str, e: &Expr) -> Option<String> {
        let kind = style::computed(&property.replace('_', "-")).map(|c| c.1);
        let number = |e: &Expr| -> Option<f64> {
            match &e.kind {
                ExprKind::Int(n) => Some(*n as f64),
                ExprKind::Float(x) => Some(*x),
                ExprKind::Unary(UnOp::Neg, x) => match &x.kind {
                    ExprKind::Int(n) => Some(-(*n as f64)),
                    ExprKind::Float(x) => Some(-*x),
                    _ => None,
                },
                _ => None,
            }
        };
        if let ExprKind::Str(text) = &e.kind {
            return Some(text.clone());
        }
        if let (ExprKind::Call(name, args), false) = (&e.kind, matches!(&e.kind, ExprKind::Call(n, _) if self.is_other(n))) {
            let [x] = args.as_slice() else { return None };
            return match (name.as_str(), &x.kind) {
                ("percent", _) => number(x).map(|x| format!("{}%", x)),
                ("rem", _) => number(x).map(|x| format!("{}rem", x)),
                ("rgb" | "std::ui::rgb", ExprKind::Int(n)) if (0..1 << 24).contains(n) => Some(format!("#{:06x}", n)),
                ("rgba" | "std::ui::rgba", ExprKind::Int(n)) if (0..1 << 32).contains(n) => Some(format!("#{:08x}", n)),
                _ => None,
            };
        }
        // `line_height = 1.5` is a factor, as in CSS.
        let is_factor = property == "line_height" && matches!(e.kind, ExprKind::Float(_));
        // `0xff0000` could be a number of anything.
        let x = number(e).filter(|_| kind != Some(style::Computed::Color))?;
        Some(if kind == Some(style::Computed::Pixels) && !is_factor { format!("{}px", x) } else if kind == Some(style::Computed::Degrees) { format!("{}deg", x) } else { x.to_string() })
    }

    /// A property of CSS that the program computes.
    fn look(&mut self, property: &str, mut value: Expr, node: i64, here: Span, out: &mut Vec<Stmt>, place: &Place) {
        let css = property.replace('_', "-");
        let name = css.clone();
        let computed = style::computed(&css);
        // Texts in an `if`: each is a look of its own.
        if matches!(value.kind, ExprKind::Value(_)) && first_leaf(&value).is_some_and(|l| matches!(l.kind, ExprKind::Str(_))) {
            self.leaves(&mut value, &mut |l, text, span| l.looks.own(&[(name.clone(), text.to_string(), span)], true), &format!("each value of `{}` has to be a text here", property));
            self.expr(&mut value, place);
            let first = computed.map_or(css.bytes().fold(1000, |n, b| (n * 31 + i64::from(b)) % 1_000_000 + 1000), |c| c.0[0]);
            out.push(run(ask("set_choice", vec![plus("__n", node, here), int(first, here), value], here)));
            return;
        }
        let Some((ids, kind)) = computed else {
            self.error(here, format!("`{}` takes a text, such as `{} = \"...\"`, or an `if` or `match` that gives texts", property, property));
            return;
        };
        let mut method = match kind {
            style::Computed::Pixels => "set_pixels",
            style::Computed::Number | style::Computed::Degrees => "set_number",
            style::Computed::Whole => "set_whole",
            style::Computed::Color => "",
        };
        if let ExprKind::Call(f, args) = &mut value.kind {
            if !self.is_other(f) && args.len() == 1 {
                let of = match (f.as_str(), kind) {
                    ("percent", style::Computed::Pixels) => "set_percent",
                    ("rgb" | "std::ui::rgb", style::Computed::Color) => "set_rgb",
                    ("rgba" | "std::ui::rgba", style::Computed::Color) => "set_rgba",
                    ("rem", _) => {
                        self.error(here, "`rem` takes a constant; compute the pixels instead, 16 for each `rem`".to_string());
                        return;
                    }
                    _ => "",
                };
                if !of.is_empty() {
                    method = of;
                    value = args.remove(0);
                }
            }
        }
        if method.is_empty() {
            self.error(here, format!("`{}` takes a color: `rgb(0x1e293b)`, `rgba(0x1e293b80)`, or a text such as `\"white\"`", property));
            return;
        }
        self.said.properties.push((value.span, property.to_string()));
        self.expr(&mut value, place);
        let id = |i: usize| int(ids.get(i).copied().unwrap_or(0), here);
        out.push(run(ask(method, vec![plus("__n", node, here), id(0), id(1), id(2), id(3), value], here)));
    }

    /// Whether it is a closure or the name of a function.
    fn is_function(&self, e: &Expr, place: &Place) -> bool {
        match &e.kind {
            ExprKind::Var(n) => place.scope.get(n).map_or_else(|| self.functions.contains(n), |k| *k == Known::Function),
            ExprKind::Closure(_) => true,
            _ => false,
        }
    }

    /// What `on_key` makes of the key that is pressed, or `on_pointer` of the pointer: `given`.
    fn reply(&mut self, mut e: Expr, given: Expr, otherwise: &str, place: &Place) -> Expr {
        let span = e.span;
        let is_function = self.is_function(&e, place);
        lends(&mut e);
        self.expr(&mut e, place);
        match e.kind {
            ExprKind::Var(n) if is_function => at(ExprKind::Call(n, vec![given]), span),
            ExprKind::Closure(_) => at(ExprKind::CallValue(Box::new(e), vec![given]), span),
            _ => {
                self.error(span, otherwise.to_string());
                e
            }
        }
    }

    /// The message that an event is, from what the program gives for it: that, or what a variant or a function makes
    /// of the value of the event, if it has one. `value` is the method that gives that.
    fn message(&mut self, mut e: Expr, value: Option<&str>, place: &Place) -> Expr {
        let span = e.span;
        let takes = match &e.kind {
            ExprKind::Var(n) => match place.scope.get(n) {
                Some(k) => *k == Known::Function,
                None => self.functions.contains(n) || self.variants.get(n).is_some_and(|held| *held > 0),
            },
            ExprKind::Closure(_) => true,
            _ => false,
        };
        lends(&mut e);
        self.expr(&mut e, place);
        let Some(value) = value.filter(|_| takes) else { return e };
        let value = ask(value, Vec::new(), span);
        match e.kind {
            ExprKind::Var(n) => at(ExprKind::Call(n, vec![value]), span),
            _ => at(ExprKind::CallValue(Box::new(e), vec![value]), span),
        }
    }

    /// `for t in m.tasks key t.id { ... }`: a loop over indexes, in which `t` is
    /// `m.tasks[i]`. It cannot be a variable: a borrow of an element cannot be kept, and a
    /// copy would cost something for each row.
    ///
    /// In a `list`, which `sight` is, the loop only goes over the rows that can be seen.
    fn rows(&mut self, r: Rows, slot: Expr, sight: Option<Sight>, span: Span, place: &Place) -> Stmt {
        self.loops += 1;
        let id = self.loops;
        let (index, list, kept, row) = (format!("__i{}", id), format!("__l{}", id), format!("__v{}", id), format!("__r{}", id));
        let Rows { name, mut over, end, mut key, mut body } = r;
        let mut place = place.clone();
        let mut stmts = Vec::new();
        let is_range = end.is_some();
        let (from, to, many) = (format!("__s{}", id), format!("__e{}", id), format!("__c{}", id));
        // The header of the rows that can be seen may be far above them.
        let next = |start: &str| match &sight {
            Some(s) if is_range && (s.headers.is_some() || s.index.is_some()) => {
                let node = &s.node;
                let row = at(ExprKind::Binary(BinOp::Sub, Box::new(var(&index, span)), Box::new(var(start, span))), span);
                plus_expr(var(start, span), ask("row_after", vec![node.clone(), row], span), span)
            }
            Some(s) if s.headers.is_some() || s.index.is_some() => ask("row_after", vec![s.node.clone(), var(&index, span)], span),
            _ => plus_expr(var(&index, span), int(1, span), span),
        };
        let next = next(&from);
        // From the number of rows on: what the program says about each, the first index, and the condition.
        let seen = |start: Expr, total: Expr, s: &Sight| {
            let n = &s.node;
            let mut out = Vec::new();
            let mut count = total;
            for (of, method) in [(&s.heights, "set_row_heights"), (&s.headers, "set_row_headers"), (&s.index, "set_row_index")] {
                let Some(of) = of else { continue };
                if out.is_empty() {
                    out.push(bind(&many, false, std::mem::replace(&mut count, var(&many, span))));
                }
                out.push(run(ask(method, vec![n.clone(), count.clone(), of.clone()], of.span)));
            }
            let first = ask("rows_from", vec![n.clone(), count], span);
            let end = plus_expr(start.clone(), ask("rows_to", vec![n.clone()], span), span);
            out.extend([bind(&index, true, plus_expr(start, first, span)), bind(&to, false, end)]);
            out
        };
        let below = |end: Expr| at(ExprKind::Binary(BinOp::Lt, Box::new(var(&index, span)), Box::new(end)), span);
        let cond = match end {
            Some((mut end, inclusive)) => {
                self.expr(&mut over, &place);
                self.expr(&mut end, &place);
                if let Some(n) = &sight {
                    stmts.push(bind(&from, false, over));
                    let mut total = at(ExprKind::Binary(BinOp::Sub, Box::new(end), Box::new(var(&from, span))), span);
                    if inclusive {
                        total = plus_expr(total, int(1, span), span);
                    }
                    stmts.extend(seen(var(&from, span), total, n));
                    below(var(&to, span))
                } else {
                    stmts.push(bind(&index, true, over));
                    stmts.push(bind(&kept, false, end));
                    let op = if inclusive { BinOp::Le } else { BinOp::Lt };
                    at(ExprKind::Binary(op, Box::new(var(&index, span)), Box::new(var(&kept, span))), span)
                }
            }
            None => {
                if let ExprKind::Borrow(x, false) = over.kind {
                    over = *x;
                }
                self.expr(&mut over, &place);
                if !is_place(&over) {
                    stmts.push(bind(&kept, false, over));
                    over = var(&kept, span);
                }
                let element = at(ExprKind::Index(Box::new(over.clone()), Box::new(var(&index, span))), span);
                self.said.elements.push((crate::check::expr_source(&element), name.clone()));
                let mut swap = Swap { name: &name, with: &element, inside: Vec::new(), clashes: Vec::new() };
                roots(&element, &mut swap.inside);
                if let Some(k) = &mut key {
                    swap.expr(k);
                }
                swap.block(&mut body);
                for (at, n) in swap.clashes {
                    self.error(at, format!("`{}` is already declared outside of this `for`, which needs it; give this one another name", n));
                }
                let length = at(ExprKind::Call("len".to_string(), vec![over]), span);
                if let Some(n) = &sight {
                    stmts.extend(seen(int(0, span), length, n));
                    below(var(&to, span))
                } else {
                    stmts.push(bind(&index, true, int(0, span)));
                    below(length)
                }
            }
        };
        stmts.push(bind(&list, false, ask("rows", vec![slot], span)));
        place.scope.insert(name.clone(), Known::Other);
        let mut inner = Vec::new();
        if crate::web::is_on() {
            // An event is about one row. All others are as they were.
            let next = Stmt { kind: StmtKind::Assign { target: var(&index, span), value: next.clone() }, span };
            let then_block = block(vec![next, Stmt { kind: StmtKind::Continue, span }], span);
            inner.push(Stmt { kind: StmtKind::If { cond: ask("skips", vec![var(&list, span)], span), then_block, else_block: None }, span });
        }
        if is_range {
            inner.push(bind(&name, false, var(&index, span)));
        }
        let key = match key {
            Some(mut k) => {
                self.expr(&mut k, &place);
                at(ExprKind::Call("hash".to_string(), vec![k]), span)
            }
            None => var(&index, span),
        };
        inner.push(bind(&row, false, ask("row", vec![var(&list, span), key], span)));
        inner.push(self.nodes(body, var(&row, span), &place));
        inner.push(Stmt { kind: StmtKind::Assign { target: var(&index, span), value: next }, span });
        stmts.push(Stmt { kind: StmtKind::While { cond, invariants: Vec::new(), decreases: Vec::new(), body: block(inner, span) }, span });
        stmts.push(run(ask("end_rows", vec![var(&list, span)], span)));
        Stmt { kind: StmtKind::Block(block(stmts, span)), span }
    }
}

fn plus_expr(a: Expr, b: Expr, span: Span) -> Expr {
    at(ExprKind::Binary(BinOp::Add, Box::new(a), Box::new(b)), span)
}

fn above(parent: i64, span: Span) -> Expr {
    if parent < 0 { int(-1, span) } else { plus("__n", parent, span) }
}

fn listed<'n>(names: impl Iterator<Item = &'n str>) -> String {
    let all: Vec<String> = names.map(|n| format!("`{}`", n)).collect();
    if all.is_empty() { "none".to_string() } else { all.join(", ") }
}

fn known(t: &Type) -> Known {
    match t {
        Type::Ref(c, true) if matches!(&**c, Type::Named(n) if n == CANVAS) => Known::Canvas,
        Type::Fn(_, r) if message_of(r).is_some() => Known::Component,
        Type::Fn(..) => Known::Function,
        t if message_of(t).is_some() => Known::Ui,
        _ => Known::Other,
    }
}

fn parameters(params: &[(String, Type)]) -> Scope {
    params.iter().map(|(n, t)| (n.clone(), known(t))).collect()
}

/// `Maybe::No` for a parameter of `f` that is left out. Its type is written, because what is
/// inferred goes by place, and the call has the same one.
fn left_out(t: &Type, f: &FnDecl, place: &Place) -> Option<ExprKind> {
    let Type::App(n, args) = t else { return None };
    let mut held = args.first().filter(|_| n == MAYBE)?.clone();
    if let (Some(message), Some(own)) = (&place.message, message_of(&f.ret)) {
        if held == *own {
            held = message.clone();
        }
    }
    let open = |t: &Type| f.type_params.iter().any(|(p, _)| mentions(t, p));
    (!open(&held) || Some(&held) == place.message.as_ref()).then(|| ExprKind::GenericCall(format!("{}::No", MAYBE), vec![held], Vec::new()))
}

/// Whether the type parameter `p` is in `t`.
fn mentions(t: &Type, p: &str) -> bool {
    match t {
        Type::Param(n) | Type::Named(n) => n == p,
        Type::App(_, ts) | Type::Tuple(ts) => ts.iter().any(|t| mentions(t, p)),
        Type::Array(t, _) | Type::Ref(t, _) => mentions(t, p),
        Type::Fn(ps, r) => ps.iter().any(|t| mentions(t, p)) || mentions(r, p),
        _ => false,
    }
}

/// The variables that `e` mentions.
fn roots(e: &Expr, out: &mut Vec<String>) {
    if let ExprKind::Var(n) = &e.kind {
        out.push(n.clone());
    }
    e.children().into_iter().for_each(|x| roots(x, out));
}

/// Puts an expression where the variable `name` was.
struct Swap<'s> {
    name: &'s str,
    with: &'s Expr,
    /// The variables in `with`: nothing may hide them where it goes.
    inside: Vec<String>,
    clashes: Vec<(Span, String)>,
}

impl Swap<'_> {
    /// Whether what follows still means the same variable after this one is declared.
    fn goes_on(&mut self, declared: &str, span: Span) -> bool {
        if declared != self.name && self.inside.iter().any(|n| n == declared) {
            self.clashes.push((span, declared.to_string()));
        }
        declared != self.name
    }

    fn block(&mut self, b: &mut Block) {
        for s in &mut b.stmts {
            let span = s.span;
            match &mut s.kind {
                StmtKind::Let { name, init, .. } => {
                    self.expr(init);
                    if !self.goes_on(name, span) {
                        return;
                    }
                }
                StmtKind::Assign { target, value } => {
                    self.expr(target);
                    self.expr(value);
                }
                StmtKind::Expr(e) | StmtKind::Give(e) | StmtKind::Guard(e) | StmtKind::Return(Some(e)) => self.expr(e),
                StmtKind::If { cond, then_block, else_block } => {
                    self.expr(cond);
                    self.block(then_block);
                    if let Some(b) = else_block {
                        self.block(b);
                    }
                }
                StmtKind::While { cond, invariants, decreases, body } => {
                    self.expr(cond);
                    invariants.iter_mut().chain(decreases).for_each(|e| self.expr(e));
                    self.block(body);
                }
                StmtKind::Block(b) => self.block(b),
                StmtKind::Match { scrutinee, arms } => {
                    self.expr(scrutinee);
                    for a in arms {
                        let names = a.pattern.binding_names();
                        if names.iter().fold(true, |on, n| self.goes_on(n, a.span) && on) {
                            self.block(&mut a.body);
                        }
                    }
                }
                StmtKind::Return(None) | StmtKind::Break | StmtKind::Continue => {}
            }
        }
    }

    fn expr(&mut self, e: &mut Expr) {
        let span = e.span;
        match &mut e.kind {
            ExprKind::Var(n) if n == self.name => {
                *e = self.with.clone();
                e.span = span;
                return;
            }
            ExprKind::Call(n, args) if n == self.name => {
                let args = std::mem::take(args);
                e.kind = ExprKind::CallValue(Box::new(Expr { span, ..self.with.clone() }), args);
                if let ExprKind::CallValue(_, args) = &mut e.kind {
                    args.iter_mut().for_each(|a| self.expr(a));
                }
                return;
            }
            ExprKind::Closure(c) => {
                if c.params.iter().fold(true, |on, (n, _)| self.goes_on(n, span) && on) {
                    self.block(&mut c.body);
                }
            }
            ExprKind::Value(b) => self.block(b),
            ExprKind::Ui(ui) => match &mut **ui {
                Ui::Nodes(b) => self.block(b),
                Ui::Rows(r) => {
                    self.expr(&mut r.over);
                    r.end.iter_mut().for_each(|(e, _)| self.expr(e));
                    if self.goes_on(&r.name, span) {
                        r.key.iter_mut().for_each(|k| self.expr(k));
                        self.block(&mut r.body);
                    }
                }
            },
            _ => {}
        }
        for x in e.children_mut() {
            self.expr(x);
        }
    }
}
