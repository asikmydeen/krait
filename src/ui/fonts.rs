//! The fonts of a program: what `@font-face` names, as far as a `font-family` asks for it. Their files go into the program (`files.rs`), and what is in
//! which file goes into it as numbers, which `runtime/window/fonts.c` reads. A page gets the same `@font-face` again. In the table of looks a
//! family is 0 for `sans-serif`, 1 for `serif`, 2 for `monospace`, and from 3 on one of the `Stack`s here.

use std::path::{Path, PathBuf};

use super::css::{Face, Spot};
use super::files::Files;

/// How many families are those of the system.
pub const GENERIC: i64 = 3;

struct Family {
    package: usize,
    name: String,
    faces: Vec<Part>,
}

/// One file of a family: its number, from which weight to which it has, and whether it is italic.
struct Part {
    file: usize,
    weights: (i64, i64),
    is_italic: bool,
}

/// What one `font-family` says: the families that the program has, and the one of the system for all signs that none of these has.
#[derive(PartialEq)]
struct Stack {
    families: Vec<usize>,
    generic: i64,
}

#[derive(Default)]
pub struct Fonts {
    families: Vec<Family>,
    stacks: Vec<Stack>,
}

impl Fonts {
    /// The number for these names, which `faces` have, and the family of the system behind them. `folders` are those of the CSS files. An error has
    /// the name, and where its `@font-face` is.
    pub fn stack(&mut self, package: usize, names: &[String], generic: i64, faces: &[Face], folders: &[PathBuf], files: &mut Files) -> Result<i64, (String, String, Spot)> {
        let mut families = Vec::new();
        for name in names {
            let known = self.families.iter().position(|f| f.package == package && f.name == *name);
            families.push(match known {
                Some(i) => i,
                None => {
                    let parts = faces.iter().filter(|f| f.is_called(name)).map(|f| part(f, &folders[f.spot.file], files).map_err(|msg| (name.clone(), msg, f.spot))).collect::<Result<Vec<_>, _>>()?;
                    self.families.push(Family { package, name: name.clone(), faces: parts });
                    self.families.len() - 1
                }
            });
        }
        let new = Stack { families, generic };
        let at = self.stacks.iter().position(|s| *s == new).unwrap_or_else(|| {
            self.stacks.push(new);
            self.stacks.len() - 1
        });
        Ok(GENERIC + at as i64)
    }

    /// For a window: the families, each with its faces, and then the stacks, each with its families.
    pub fn text(&self) -> String {
        let mut out = vec![self.families.len() as i64];
        for f in &self.families {
            out.push(f.faces.len() as i64);
            f.faces.iter().for_each(|p| out.extend([p.file as i64, p.weights.0, p.weights.1, i64::from(p.is_italic)]));
        }
        out.push(self.stacks.len() as i64);
        for s in &self.stacks {
            out.extend([s.generic, s.families.len() as i64]);
            out.extend(s.families.iter().map(|f| *f as i64));
        }
        out.iter().map(i64::to_string).collect::<Vec<_>>().join(" ")
    }

    /// For a test: each stack as CSS writes it, in a line of its own.
    pub fn names(&self) -> String {
        let of = |s: &Stack| s.families.iter().map(|f| self.families[*f].name.as_str()).chain([["sans-serif", "serif", "monospace"][s.generic as usize]]).collect::<Vec<_>>().join(", ");
        self.stacks.iter().map(of).collect::<Vec<_>>().join("\n")
    }

    /// For a page, with the files next to it.
    pub fn css(&self, files: &Files) -> String {
        let mut out = String::new();
        for f in &self.families {
            for p in &f.faces {
                let (from, to) = p.weights;
                let weight = if from == to { from.to_string() } else { format!("{} {}", from, to) };
                let style = if p.is_italic { ";font-style:italic" } else { "" };
                out += &format!("@font-face{{font-family:{};src:url(\"{}\");font-weight:{}{}}}", quoted(&name_in_page(f.package, &f.name)), files.address(p.file), weight, style);
            }
        }
        out
    }

    /// What a page shows most of its texts with, so that it can ask for it at once: the address, and whether it is an OpenType font.
    pub fn first(&self, files: &Files) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        for f in &self.families {
            let Some(p) = f.faces.iter().find(|p| !p.is_italic && (p.weights.0..=p.weights.1).contains(&400)) else { continue };
            let at = files.address(p.file);
            if !out.iter().any(|(known, _)| *known == at) {
                out.push((at, files.bytes(p.file).starts_with(b"OTTO")));
            }
        }
        out
    }
}

/// Fonts of two packages can have one name.
pub fn name_in_page(package: usize, name: &str) -> String {
    if package == 0 { name.to_string() } else { format!("p{}-{}", package, name) }
}

fn quoted(name: &str) -> String {
    super::css::written(&[super::css::Token::Text(name.to_string())])
}

fn part(face: &Face, folder: &Path, files: &mut Files) -> Result<Part, String> {
    if let Some(why) = &face.problem {
        return Err(why.clone());
    }
    // One that a window cannot use is left out if there is another one.
    let is_web = |path: &str| path.to_ascii_lowercase().rsplit('.').next().is_some_and(|e| e.starts_with("woff"));
    let path = face.files.iter().find(|f| !is_web(f)).or(face.files.first()).ok_or("its `src` names no file; write `src: url(\"fonts/Inter.ttf\")`, with the path as seen from the CSS")?;
    if path.contains("://") || path.starts_with("//") || path.starts_with("data:") {
        return Err(format!("`url(\"{}\")` is no file of the project; put the font into it, and name it as seen from the CSS", path.chars().take(60).collect::<String>()));
    }
    let clean = path.split(['?', '#']).next().unwrap_or(path);
    let whole = folder.join(clean);
    if !whole.is_file() {
        return Err(format!("there is no file `{}`, as seen from the CSS", clean));
    }
    let file = files.add(&whole)?;
    check(files.bytes(file), clean)?;
    Ok(Part { file, weights: face.weights, is_italic: face.is_italic })
}

/// Whether these are the bytes of a font that all systems know.
fn check(b: &[u8], path: &str) -> Result<(), String> {
    let name = Path::new(path).file_stem().unwrap_or_default().to_string_lossy();
    match b.get(..4).unwrap_or_default() {
        [0, 1, 0, 0] | b"OTTO" | b"true" => {}
        b"wOFF" | b"wOF2" => return Err(format!("`{}` is a WOFF file, which only browsers read; take the font as TTF or OTF, or make that of it: `pip install fonttools brotli`, `python3 -c \"from fontTools.ttLib import TTFont; f = TTFont('{}'); f.flavor = None; f.save('{}.ttf')\"`", path, path, name)),
        b"ttcf" => return Err(format!("`{}` has several fonts in it; take one that is a TTF or OTF file by itself", path)),
        _ => return Err(format!("`{}` is no font; it has to be a TTF or OTF file", path)),
    }
    // A file that is cut off would show nothing, or something else on each system.
    let two = |i: usize| b.get(i..i + 2).map(|x| usize::from(x[0]) << 8 | usize::from(x[1]));
    let tables: Option<Vec<(&[u8], usize)>> = (0..two(4).unwrap_or(0)).map(|i| {
        let t = b.get(12 + i * 16..28 + i * 16)?;
        let four = |k: usize| t[k..k + 4].iter().fold(0usize, |n, x| n << 8 | usize::from(*x));
        Some((&t[..4], four(8).checked_add(four(12))?))
    }).collect();
    let is_whole = tables.is_some_and(|t| t.iter().all(|(_, end)| *end <= b.len()) && [&b"cmap"[..], b"head", b"hhea", b"hmtx", b"maxp"].iter().all(|n| t.iter().any(|(name, _)| name == n)));
    if is_whole { Ok(()) } else { Err(format!("the font `{}` is damaged, or not all of the file is there", path)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font with these tables, which are empty.
    fn font(tables: &[&[u8; 4]]) -> Vec<u8> {
        let mut out = vec![0, 1, 0, 0, 0, tables.len() as u8, 0, 0, 0, 0, 0, 0];
        for t in tables {
            out.extend(*t);
            out.extend([0; 12]);
        }
        out
    }

    #[test]
    fn what_a_font_is() {
        let needed = [b"cmap", b"head", b"hhea", b"hmtx", b"maxp"];
        let whole = font(&needed);
        assert_eq!(check(&whole, "a.ttf"), Ok(()));
        for (bytes, says) in [(&whole[..80], "damaged"), (&font(&needed[1..]), "damaged"), (b"wOFF", "only browsers read"), (b"wOF2....", "only browsers read"), (b"ttcf", "several fonts"), (b"", "no font"), (b"<svg", "no font")] {
            assert!(check(bytes, "a.ttf").unwrap_err().contains(says), "{}", says);
        }
        let mut long = whole.clone();
        long[24..28].fill(255);
        assert!(check(&long, "a.ttf").unwrap_err().contains("damaged"));
    }

    #[test]
    fn families_and_stacks_have_numbers() {
        let dir = std::env::temp_dir().join(format!("saanru-fonts-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.ttf"), font(&[b"cmap", b"head", b"hhea", b"hmtx", b"maxp"])).unwrap();
        let mut sheet = super::super::css::Sheet::default();
        sheet.read("@font-face { font-family: A; src: url(a.woff2), url(a.ttf); font-weight: 100 900 } @font-face { font-family: A; src: url(a.ttf?x#y); font-style: italic } @font-face { font-family: B; src: url(a.ttf) } @font-face { font-family: C; src: url(https://x/a.ttf) }", 0).unwrap();
        let (mut fonts, mut files, folders) = (Fonts::default(), Files::default(), [dir.clone()]);
        let mut stack = |package, names: &[&str], generic| fonts.stack(package, &names.iter().map(|n| n.to_string()).collect::<Vec<_>>(), generic, &sheet.faces, &folders, &mut files).map_err(|e| e.1);
        assert_eq!([stack(0, &["A", "B"], 1), stack(0, &["B"], 0), stack(0, &["A", "B"], 1), stack(0, &["A", "B"], 2), stack(1, &["B"], 0)], [Ok(3), Ok(4), Ok(3), Ok(5), Ok(6)]);
        assert!(stack(0, &["C"], 0).unwrap_err().contains("no file of the project"));
        assert_eq!(fonts.text(), "3 2 0 100 900 0 0 400 400 1 1 0 400 400 0 1 0 400 400 0 4 1 2 0 1 0 1 1 2 2 0 1 0 1 2");
        assert_eq!(fonts.names(), "A, B, serif\nB, sans-serif\nA, B, monospace\nB, sans-serif");
        let css = fonts.css(&files);
        assert!(css.starts_with("@font-face{font-family:\"A\";src:url(\"a.ttf?v=") && css.contains("font-weight:100 900}") && css.contains("font-style:italic}") && css.contains("\"p1-B\""), "{}", css);
        assert_eq!(fonts.first(&files), [(files.address(0), false)]);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
