//! `saanru build --target web`: a folder that any web server can hand out, with the page, the program as WebAssembly, what
//! joins them and the CSS. The elements of `ui { }` are those of HTML: `std/ui/web.snru` says what is new, and `runtime/web_ui.js`
//! does it. Nothing in there is made for one program but `app.wasm`, the CSS and the tables of [`Looks`].

use std::cell::{Cell, RefCell};
use std::path::{Component, Path};

use crate::flags::Line;

/// What the compiler knows of `ui { }` in a program and only the page needs.
#[derive(Default)]
pub struct Looks {
    pub css: String,
    /// The classes that make an element `absolute`.
    pub absolute: Vec<String>,
    /// Those that say its `position`, if that is not clear without them.
    pub placed: Vec<String>,
    /// By number, properties with a value that the program chooses.
    pub choices: Vec<(i64, Vec<(String, String)>)>,
    /// The `viewBox` of each icon, and what is in it.
    pub icons: Vec<(String, String)>,
    /// The files of images that are named in the program.
    pub images: Vec<String>,
    /// Whether anything in it wants to know about keys.
    pub has_keys: bool,
    /// The fonts that it needs first: where they are, and whether each is an OpenType font.
    pub fonts: Vec<(String, bool)>,
    /// Whether it draws in a `canvas`, which needs `runtime/web_canvas.js`.
    pub has_canvas: bool,
    /// Whether it needs [`CONTROLS`].
    pub has_controls: bool,
    /// Whether its CSS asks what covers the edges of the page, and how high a keyboard on it is.
    pub asks_covered: [bool; 2],
}

thread_local! {
    static IS_ON: Cell<bool> = const { Cell::new(false) };
    static LOOKS: RefCell<Looks> = RefCell::default();
}

/// From now on programs are for a page.
pub fn enable() {
    IS_ON.set(true);
}

pub fn is_on() -> bool {
    IS_ON.get()
}

/// `ui.rs` has read them.
pub fn keep(looks: Looks) {
    LOOKS.set(looks);
}

const HOST: &str = include_str!("../runtime/web.js");
const UI: &str = include_str!("../runtime/web_ui.js");
const CANVAS: &str = include_str!("../runtime/web_canvas.js");
const NET: &str = include_str!("../runtime/web_net.js");
const STORE: &str = include_str!("../runtime/web_store.js");
const CSS: &str = include_str!("../runtime/web.css");
/// What `slider`, `progress`, `tabs` and a `tip` need, and how they start.
const CONTROLS: &str = include_str!("../runtime/web_controls.js");
const CONTROLS_CSS: &str = include_str!("../runtime/web_controls.css");

/// The first component cannot occupy a generated file, even on a case-insensitive volume.
pub fn check_asset_name(path: &Path) -> Result<(), String> {
    let Some(name) = path.components().find(|c| *c != Component::CurDir).and_then(|c| match c {
        Component::Normal(n) => n.to_str(), _ => None,
    }) else { return Ok(()) };
    if ["index.html", "app.wasm", "app.css", "app.js"].iter().any(|f| name.eq_ignore_ascii_case(f)) {
        return Err(format!("web asset `{}` uses the reserved page name `{name}`; choose a different file or folder name", path.display()));
    }
    Ok(())
}

/// Writes the folder `out` for the program with this C.
pub fn build(line: &Line, source: &str, out: &str, title: &str, c: &str) -> Result<(), String> {
    let manifest = crate::bundle::page_resources(source)?;
    let looks = LOOKS.take();
    let files = crate::ui::files::take();
    for f in &files { check_asset_name(Path::new(&f.name))?; }
    for image in &looks.images { check_asset_name(Path::new(image))?; }
    let folder = Path::new(out);
    std::fs::create_dir_all(folder).map_err(|e| format!("cannot make the folder {}: {}", out, e))?;
    let made = folder.join(".app.wasm");
    crate::wasi::build(line, source, &made.display().to_string(), c)?;
    let module = std::fs::read(&made).map_err(|e| format!("cannot read {}: {}", made.display(), e));
    let _ = std::fs::remove_file(&made);
    let (module, wasm) = marked(module?);
    put(&folder.join("app.wasm"), &module)?;
    if let Some(m) = manifest { crate::bundle::beside_a_page(&m, folder)?; }
    for f in files {
        put(&folder.join(&f.name), &f.bytes)?;
    }
    let mut images = Vec::new();
    for path in &looks.images {
        if let Some(mark) = copy_image(path, source, folder)? {
            images.push((path.as_str(), mark));
        }
    }
    let script = script(&looks, &images, &wasm, c.contains("\nstatic void saanru_page_open("), c.contains("\nstatic saanru_net* saanru_net_page(void)"), c.contains("\nstatic saanru_string saanru_store_read("));
    let css = small_css(CSS) + &if looks.has_controls { small_css(CONTROLS_CSS) } else { String::new() } + &looks.css;
    put(&folder.join("app.js"), script.as_bytes())?;
    put(&folder.join("app.css"), css.as_bytes())?;
    // The last one, because it names the others.
    put(&folder.join("index.html"), page(title, &mark(css.as_bytes()), &wasm, &mark(script.as_bytes()), &looks.fonts, looks.asks_covered[0]).as_bytes())
}

/// Files are asked for with a mark of what is in them, `app.js?v=...`. So no cache gives a file of another build,
/// whatever the server says about caching, and no old files stay behind.
pub fn mark(data: &[u8]) -> String {
    crate::lock::sha256(data)[..16].to_string()
}

/// The module says its own mark in a section at its end. With that `runtime/web.js` notices when the files were
/// replaced while the page was loading.
fn marked(mut module: Vec<u8>) -> (Vec<u8>, String) {
    let mark = mark(&module);
    let name = b"saanru_mark";
    module.extend([0, (1 + name.len() + mark.len()) as u8, name.len() as u8]);
    module.extend(name);
    module.extend(mark.as_bytes());
    (module, mark)
}

/// Writes a file of the folder in one step, for a server that hands it out meanwhile. One that is the same stays, and
/// keeps its date. What somebody compressed goes with the old one.
fn put(to: &Path, data: &[u8]) -> Result<(), String> {
    if std::fs::read(to).is_ok_and(|old| old == data) {
        return Ok(());
    }
    let beside = |end: &str| to.with_file_name(format!("{}{}", to.file_name().unwrap_or_default().to_string_lossy(), end));
    let fresh = beside(".new");
    std::fs::write(&fresh, data).and_then(|_| {
        [".br", ".gz"].iter().for_each(|end| drop(std::fs::remove_file(beside(end))));
        std::fs::rename(&fresh, to)
    }).map_err(|e| format!("cannot write {}: {}", to.display(), e))
}

fn page(title: &str, css: &str, wasm: &str, script: &str, fonts: &[(String, bool)], covers: bool) -> String {
    // The browser asks for a font once there is a text in it, which is after all the rest.
    let fonts: String = fonts.iter().map(|(at, is_open)| format!("<link rel=\"preload\" href=\"{}\" as=\"font\" type=\"font/{}\" crossorigin>\n", at, if *is_open { "otf" } else { "ttf" })).collect();
    let title = title.replace('&', "&amp;").replace('<', "&lt;");
    // A page that asks what covers its edges has all of the screen. The others are where nothing does. A keyboard makes both lower.
    let fit = if covers { ",viewport-fit=cover" } else { "" };
    format!(
        "<!doctype html>\n<html lang=\"en\">\n<meta charset=\"utf-8\">\n<meta name=\"viewport\" content=\"width=device-width{fit},interactive-widget=resizes-content\">\n<title>{title}</title>\n<link rel=\"stylesheet\" href=\"app.css?v={css}\">\n\
         <link rel=\"preload\" href=\"app.wasm?v={wasm}\" as=\"fetch\" type=\"application/wasm\" crossorigin>\n{fonts}<script type=\"module\" src=\"app.js?v={script}\"></script>\n<div id=\"app\"></div>\n"
    )
}

fn script(looks: &Looks, images: &[(&str, String)], wasm: &str, has_ui: bool, has_net: bool, has_store: bool) -> String {
    let mut out = small_js(HOST);
    let mut more = String::new();
    if has_net { out += &small_js(NET); more += ",net"; }
    if has_store { out += &small_js(STORE); more += ",store"; }
    if !has_ui {
        return out + &format!("start(fetch(new URL(\"app.wasm?v={}\",import.meta.url)){})\n", wasm, more);
    }
    let text = crate::json_str;
    let list = |all: Vec<String>| format!("[{}]", all.join(","));
    let pair = |a: &str, b: &str| format!("[{},{}]", text(a), text(b));
    let choices = looks.choices.iter().map(|(id, pairs)| format!("{}:{}", id, list(pairs.iter().map(|(n, v)| pair(n, v)).collect()))).collect::<Vec<_>>();
    out += &small_js(UI);
    let canvas = if looks.has_canvas { out += &small_js(CANVAS); ",canvas:drawing" } else { "" };
    let controls = if looks.has_controls { out += &small_js(CONTROLS); ",controls" } else { "" };
    out + &format!(
        "start(fetch(new URL(\"app.wasm?v={}\",import.meta.url)),page({{absolute:{},placed:{},choices:{{{}}},icons:{},images:{{{}}},keys:{}{}{}{}}}){})\n",
        wasm, list(looks.absolute.iter().map(|c| text(c)).collect()), list(looks.placed.iter().map(|c| text(c)).collect()), choices.join(","), list(looks.icons.iter().map(|(size, inside)| pair(size, inside)).collect()),
        images.iter().map(|(path, mark)| format!("{}:{}", text(path), text(mark))).collect::<Vec<_>>().join(","), looks.has_keys, canvas, controls, if looks.asks_covered[1] { ",keyboard:true" } else { "" }, more
    )
}

/// Without the lines that are only comments, and without what indents the others. The files are written so that this
/// is enough: a comment has lines of its own, and no text goes over several lines.
fn small_js(text: &str) -> String {
    let mut out = String::new();
    let mut is_comment = false;
    for line in text.lines().map(str::trim) {
        is_comment |= line.starts_with("/*");
        if !is_comment && !line.is_empty() && !line.starts_with("//") {
            out.push_str(line.strip_prefix("export ").unwrap_or(line));
            out.push('\n');
        }
        is_comment &= !line.ends_with("*/");
    }
    out
}

fn small_css(text: &str) -> String {
    let mut out = String::new();
    for (i, part) in text.split("/*").enumerate() {
        // What is in quotes there has no space that could go.
        for (j, c) in if i == 0 { part } else { part.split_once("*/").map_or("", |p| p.1) }.split('"').enumerate() {
            if j > 0 { out.push('"'); }
            if j % 2 == 1 { out.push_str(c); continue; }
            let mut words = String::new();
            for w in c.split_inclusive(char::is_whitespace) {
                let is_first = words.is_empty();
                let w = if w.trim().is_empty() && (is_first || words.ends_with(' ')) { "" } else { w };
                words.push_str(w.trim_end());
                if w.ends_with(char::is_whitespace) { words.push(' '); }
            }
            for sign in ["{", "}", ";", ":", ",", ">"] {
                // `a :where(b)` is not `a:where(b)`, and only a `:` has a space that means something before it.
                if sign != ":" { words = words.replace(&format!(" {}", sign), sign); }
                words = words.replace(&format!("{} ", sign), sign);
            }
            out.push_str(&words);
        }
    }
    out.trim().to_string()
}

/// An image that the program names by its path is found by the page under the same path. Returns its mark.
fn copy_image(path: &str, source: &str, folder: &Path) -> Result<Option<String>, String> {
    let relative = Path::new(path);
    if path.contains("://") || !relative.components().all(|c| matches!(c, Component::Normal(_) | Component::CurDir)) {
        return Ok(None);
    }
    let project = crate::packages::root(Path::new(source)).unwrap_or_default();
    // Whoever hands out the page may add it.
    let Some(from) = [relative.to_path_buf(), project.join(relative)].into_iter().find(|p| p.is_file()) else {
        eprintln!("note: there is no file {} to copy into {}", path, folder.display());
        return Ok(None);
    };
    let to = folder.join(relative);
    let data = to.parent().map_or(Ok(()), std::fs::create_dir_all).and_then(|_| std::fs::read(&from));
    let data = data.map_err(|e| format!("cannot copy {} to {}: {}", from.display(), to.display(), e))?;
    put(&to, &data)?;
    Ok(Some(mark(&data)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_get_smaller() {
        assert_eq!(small_js("// one\n/** two\n  three */\nexport function f() {\n  return 1 // all\n}\n"), "function f() {\nreturn 1 // all\n}\n");
        assert_eq!(small_css("/* a */\n.x, .y > p { color: red; background: url(\"a b , c\") }\n:where(.z) :where(p) { gap: 1px }\n"), ".x,.y>p{color:red;background:url(\"a b , c\")}:where(.z) :where(p){gap:1px}");
    }
}
