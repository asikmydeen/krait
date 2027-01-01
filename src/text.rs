//! What stands behind a `:` in `f"{x:>8.2}"` and in the template of `format`: how wide the text of
//! a value is at least, where in that room it stands, and how much of it there is.
//!
//! `[[fill]<^>][0][width][.most]`. `saanru_layout` in the C runtime reads the same.

/// The widest room, and the most characters or decimals.
pub const MOST: usize = 1000;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Side {
    /// Where values of its type stand: numbers on the right, others on the left.
    Own,
    Left,
    Middle,
    Right,
    /// On the right, with zeros between the sign of a number and its digits.
    Zeros,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Layout {
    pub fill: char,
    pub side: Side,
    pub width: usize,
    /// Behind the `.`: decimals of a number, characters of a text.
    pub most: Option<usize>,
}

impl Layout {
    pub fn parse(text: &str) -> Option<Layout> {
        let side = |c: char| match c {
            '<' => Some(Side::Left),
            '^' => Some(Side::Middle),
            '>' => Some(Side::Right),
            _ => None,
        };
        let mut layout = Layout { fill: ' ', side: Side::Own, width: 0, most: None };
        let mut chars = text.chars();
        let mut rest = text;
        match (chars.next(), chars.next()) {
            (Some(fill), Some(c)) if side(c).is_some() => {
                (layout.fill, layout.side, rest) = (fill, side(c)?, chars.as_str());
            }
            (Some(c), _) if side(c).is_some() => (layout.side, rest) = (side(c)?, &text[1..]),
            (Some('0'), Some(_)) => (layout.fill, layout.side, rest) = ('0', Side::Zeros, &text[1..]),
            _ => {}
        }
        let plain = |digits: &str| (digits == "0" || !digits.starts_with('0')) && digits.bytes().all(|b| b.is_ascii_digit());
        let number = |digits: &str| digits.parse().ok().filter(|n| *n <= MOST && plain(digits));
        let (width, most) = rest.split_once('.').map_or((rest, None), |(width, most)| (width, Some(most)));
        if !width.is_empty() {
            layout.width = number(width).filter(|n| *n > 0)?;
        }
        if let Some(most) = most {
            layout.most = Some(number(most)?);
        }
        // `0.2` and `.2` have no width that could be filled.
        (layout.side != Side::Zeros || layout.width > 0).then_some(layout)
    }

    /// Adds `text` to `out` with what fills the room. Characters count, not bytes.
    pub fn add(&self, text: &[u8], number: bool, out: &mut Vec<u8>) {
        let starts = |b: &u8| *b & 0xC0 != 0x80;
        let have = if self.width == 0 { 0 } else { text.iter().filter(|b| starts(b)).count() };
        let room = self.width.saturating_sub(have);
        let before = match self.side {
            Side::Own if number => room,
            Side::Own | Side::Left => 0,
            Side::Middle => room / 2,
            Side::Right | Side::Zeros => room,
        };
        let mut four = [0; 4];
        let fill = self.fill.encode_utf8(&mut four).as_bytes();
        let sign = usize::from(self.side == Side::Zeros && matches!(text.first(), Some(b'-' | b'+')));
        out.extend_from_slice(&text[..sign]);
        (0..before).for_each(|_| out.extend_from_slice(fill));
        out.extend_from_slice(&text[sign..]);
        (before..room).for_each(|_| out.extend_from_slice(fill));
    }

    /// The first characters of `text`, as many as there may be.
    pub fn cut<'t>(&self, text: &'t [u8]) -> &'t [u8] {
        let Some(most) = self.most else { return text };
        let starts = |(_, b): &(usize, &u8)| **b & 0xC0 != 0x80;
        text.iter().enumerate().filter(starts).nth(most).map_or(text, |(end, _)| &text[..end])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layouts_are_read_as_they_are_written() {
        let shown = |spec: &str, text: &str, number: bool| {
            let layout = Layout::parse(spec).unwrap_or_else(|| panic!("{spec}"));
            let mut out = Vec::new();
            layout.add(layout.cut(text.as_bytes()), number, &mut out);
            String::from_utf8(out).unwrap()
        };
        for (spec, text, number, want) in [
            ("5", "ab", false, "ab   "), ("5", "42", true, "   42"), (">5", "é", false, "    é"), ("^5", "ab", false, " ab  "), ("*<4", "ab", false, "ab**"),
            ("→^5", "é", false, "→→é→→"), ("05", "-42", true, "-0042"), ("0>5", "-42", true, "00-42"), (".2", "日本語", false, "日本"), ("4.1", "日本語", false, "日   "),
            ("", "ab", false, "ab"), ("2", "abc", false, "abc"), (">>4", "a", false, ">>>a"), ("<", "a", false, "a"), (".0", "abc", false, ""),
        ] {
            assert_eq!(shown(spec, text, number), want, "{spec}");
        }
        for wrong in ["x", "?", "0", "5x", ">", ".", "5.", "1001", "+5", ">05", "00", ".-1", "#?", "5 ", " 5", "-5", ".+2"] {
            assert_eq!(Layout::parse(wrong).is_none(), wrong != ">", "{wrong}");
        }
    }
}
