//! How large the pictures are that CSS names with `url()`. The compiler reads that, so a page, a test and the first frame of
//! a window know it at once. `size_of` in `std/ui/pictures.snru` does the same for an `image` when a program runs.

use std::path::Path;

use super::css::{self, Sheet, Token};
use super::files::Files;

impl Files {
    /// The number of a picture, and its width and height in pixels.
    pub fn picture(&mut self, path: &str) -> Result<(usize, [i64; 2]), String> {
        let is_address = path.starts_with("data:") || path.starts_with('#') || path.contains("://") || path.starts_with("//");
        if path.is_empty() || is_address {
            return Err(format!("`url({})` is no file of the program; write the path of a picture, which goes into it", if path.len() > 40 { "..." } else { path }));
        }
        let i = self.add(Path::new(path))?;
        let size = size_of(self.bytes(i)).filter(|s| s[0] > 0 && s[1] > 0);
        Ok((i, size.ok_or_else(|| format!("{} is no picture that a background can have; there are PNG, JPEG, GIF and WebP", path))?))
    }
}

impl Files {
    /// Makes the paths in `url()` what these files are called next to a page. One that is not there stays: then it is in a property that does nothing.
    pub fn name_in(&self, value: &mut [Token]) {
        for i in 1..value.len() {
            let is_url = matches!(&value[i - 1], Token::Function(f) if f == "url");
            if let Token::Text(path) = &mut value[i] {
                let own = Path::new(&*path).canonicalize().ok().and_then(|p| self.paths().iter().position(|q| *q == p));
                if let (true, Some(k)) = (is_url, own) {
                    *path = self.address(k);
                }
            }
        }
    }
}

/// Makes the paths in `url()` those from here. In a file of CSS they are from the folder that it is in.
pub fn from_folder(value: &mut [Token], folder: &Path) {
    for i in 1..value.len() {
        let is_url = matches!(&value[i - 1], Token::Function(f) if f == "url");
        if let Token::Text(path) = &mut value[i] {
            if is_url && !path.is_empty() && !path.starts_with('#') && !path.starts_with("data:") && !path.contains("//") {
                *path = folder.join(&*path).to_string_lossy().into_owned();
            }
        }
    }
}

/// The same for a value as a text.
pub fn text_from(value: &str, folder: &Path) -> String {
    let Ok(mut all) = css::value(value) else { return value.to_string() };
    from_folder(&mut all, folder);
    css::written(&all)
}

impl Sheet {
    /// The same for all rules that came from the file with this number.
    pub fn name_from(&mut self, file: usize, folder: &Path) {
        let steps = self.keyframes.values_mut().flat_map(|k| k.steps.iter_mut().flat_map(|s| s.1.iter_mut()));
        for d in self.rules.iter_mut().flat_map(|r| r.declarations.iter_mut()).chain(steps).filter(|d| d.spot.file == file) {
            from_folder(&mut d.value, folder);
        }
    }
}

fn size_of(b: &[u8]) -> Option<[i64; 2]> {
    let is_at = |i: usize, what: &[u8]| b.get(i..i + what.len()) == Some(what);
    if is_at(0, b"\x89PNG") && is_at(12, b"IHDR") {
        return Some([large(b, 16, 4)?, large(b, 20, 4)?]);
    }
    if is_at(0, b"GIF8") {
        return Some([small(b, 6, 2)?, small(b, 8, 2)?]);
    }
    if is_at(0, b"RIFF") && is_at(8, b"WEBP") {
        return match b.get(12..16)? {
            b"VP8 " => Some([small(b, 26, 2)? % 16384, small(b, 28, 2)? % 16384]),
            b"VP8L" => { let both = small(b, 21, 4)?; Some([both % 16384 + 1, both / 16384 % 16384 + 1]) }
            b"VP8X" => Some([small(b, 24, 3)? + 1, small(b, 27, 3)? + 1]),
            _ => None,
        };
    }
    if !is_at(0, b"\xff\xd8") {
        return None;
    }
    let (mut at, mut is_turned) = (2, false);
    while *b.get(at)? == 0xff {
        let kind = *b.get(at + 1)?;
        match kind {
            0xff => { at += 1; continue; }
            // Those that start the picture, but not the tables that have a number in between.
            0xc0..=0xcf if !matches!(kind, 0xc4 | 0xc8 | 0xcc) => {
                let (w, h) = (large(b, at + 7, 2)?, large(b, at + 5, 2)?);
                return Some(if is_turned { [h, w] } else { [w, h] });
            }
            0xda | 0xd9 => return None,
            0xe1 if is_at(at + 4, b"Exif") => is_turned |= turns(b.get(at + 10..)?).unwrap_or(false),
            _ => {}
        }
        at += 2 + large(b, at + 2, 2)?.max(2) as usize;
    }
    None
}

/// Whether a camera was held upright, so that width and height change places: tag 0x112 of Exif.
fn turns(b: &[u8]) -> Option<bool> {
    let number = |i: usize, count: usize| if b.starts_with(b"MM") { large(b, i, count) } else { small(b, i, count) };
    let list = number(4, 4)? as usize;
    for i in 0..number(list, 2)? as usize {
        let one = list + 2 + i * 12;
        if number(one, 2)? == 0x112 {
            return Some((5..=8).contains(&number(one + 8, 2)?));
        }
    }
    None
}

/// The number in `count` bytes with the largest part first.
fn large(b: &[u8], i: usize, count: usize) -> Option<i64> {
    Some(b.get(i..i + count)?.iter().fold(0, |n, x| n * 256 + i64::from(*x)))
}

/// The same with the smallest part first.
fn small(b: &[u8], i: usize, count: usize) -> Option<i64> {
    Some(b.get(i..i + count)?.iter().rev().fold(0, |n, x| n * 256 + i64::from(*x)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_say_how_large_they_are() {
        let png = b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\x01\x02\0\0\0\x03\x08\x06\0\0\0";
        assert_eq!(size_of(png), Some([258, 3]));
        assert_eq!(size_of(b"GIF89a\x07\0\x05\x01\0\0"), Some([7, 261]));
        let webp = |kind: &[u8], rest: &[u8]| [b"RIFF\0\0\0\0WEBP", kind, rest].concat();
        assert_eq!(size_of(&webp(b"VP8 ", &[0, 0, 0, 0, 0, 0, 0, 0x9d, 1, 0x2a, 40, 0, 30, 0])), Some([40, 30]));
        assert_eq!(size_of(&webp(b"VP8L", &[0, 0, 0, 0, 0x2f, 39, 0x40, 7, 0])), Some([40, 30]));
        assert_eq!(size_of(&webp(b"VP8X", &[0, 0, 0, 0, 0, 0, 0, 0, 39, 0, 0, 29, 0, 0])), Some([40, 30]));
        // With and without a camera that was held upright.
        let start = b"\xff\xc0\0\x11\x08\0\x1e\0\x28\x03";
        let exif = |turn: u8| [b"\xff\xd8\xff\xe1\0\x22Exif\0\0MM\0\x2a\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0" as &[u8], &[turn], b"\0\0\0\0\0\0", start].concat();
        assert_eq!((size_of(&exif(1)), size_of(&exif(6))), (Some([40, 30]), Some([30, 40])));
        for other in [&b""[..], b"\x89PNG", b"\xff\xd8\xff", b"\xff\xd8\xff\xda\0\x02", b"<svg/>", b"RIFF\0\0\0\0WEBPVP8 "] {
            assert_eq!(size_of(other), None);
        }
    }

    #[test]
    fn paths_are_from_the_folder_of_the_css() {
        let mut all = css::value("url(a.png), url(/b.png), url(#c), url(data:x), url(https://d)").unwrap();
        from_folder(&mut all, Path::new("/x"));
        assert_eq!(css::written(&all), "url(\"/x/a.png\"),url(\"/b.png\"),url(\"#c\"),url(\"data:x\"),url(\"https://d\")");
        for path in ["#c", "https://d", ""] {
            assert!(Files::default().picture(path).unwrap_err().contains("is no file of the program"));
        }
    }
}
