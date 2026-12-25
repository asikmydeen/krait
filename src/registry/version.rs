//! Versions and what `[dependencies]` asks of them, as Cargo and npm read `^1.2`.

use std::cmp::Ordering;
use std::fmt;

/// `1.2.3` or `1.2.3-beta.1`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    pub major: u64,
    pub minor: u64,
    pub patch: u64,
    pub pre: Vec<Part>,
}

/// One part of what follows the `-`. A number comes before a word.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Part {
    Number(u64),
    Word(String),
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Op {
    Less,
    AtMost,
    AtLeast,
    More,
}

/// What a dependency asks for. All of its limits hold together.
#[derive(Clone, Debug)]
pub struct Requirement {
    text: String,
    limits: Vec<(Op, Version)>,
    /// The prereleases that it names. Others of that same version fit too, and no more.
    named: Vec<Version>,
}

impl Version {
    fn new(major: u64, minor: u64, patch: u64) -> Self {
        Version { major, minor, patch, pre: Vec::new() }
    }

    pub fn parse(text: &str) -> Result<Version, String> {
        match partial(text)? {
            (Version { major, minor, patch, pre }, 3) => Ok(Version { major, minor, patch, pre }),
            _ => Err(format!("`{}` is not a version; write three numbers, as in `1.2.0`", text)),
        }
    }

    fn triple(&self) -> (u64, u64, u64) {
        (self.major, self.minor, self.patch)
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        // A prerelease comes before its version.
        let pre = || match (self.pre.is_empty(), other.pre.is_empty()) {
            (true, true) => Ordering::Equal,
            (true, false) => Ordering::Greater,
            (false, true) => Ordering::Less,
            (false, false) => self.pre.cmp(&other.pre),
        };
        self.triple().cmp(&other.triple()).then_with(pre)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.patch)?;
        for (i, part) in self.pre.iter().enumerate() {
            f.write_str(if i == 0 { "-" } else { "." })?;
            match part {
                Part::Number(n) => write!(f, "{}", n)?,
                Part::Word(w) => f.write_str(w)?,
            }
        }
        Ok(())
    }
}

/// A version of which the end may be missing or `*`, and how many numbers it has.
fn partial(text: &str) -> Result<(Version, usize), String> {
    let wrong = || format!("`{}` is not a version; write three numbers, as in `1.2.0`", text);
    if text.contains('+') {
        return Err(format!("`{}` has build metadata, which versions here do not; leave out the `+` and the rest", text));
    }
    let (numbers, pre) = text.split_once('-').map_or((text, None), |(n, p)| (n, Some(p)));
    // Two versions that are equal must not be written in two ways.
    let number = |s: &str| if s.len() > 1 && s.starts_with('0') || !s.bytes().all(|b| b.is_ascii_digit()) { None } else { s.parse::<u64>().ok() };
    let mut found = [0; 3];
    let mut given = 0;
    let mut open = false;
    for (i, part) in numbers.split('.').enumerate() {
        match part {
            "*" if i > 0 && i < 3 => open = true,
            _ if i < 3 && !open => {
                found[i] = number(part).ok_or_else(wrong)?;
                given += 1;
            }
            _ => return Err(wrong()),
        }
    }
    let mut version = Version::new(found[0], found[1], found[2]);
    if let Some(pre) = pre {
        if given < 3 {
            return Err(wrong());
        }
        for part in pre.split('.') {
            let word = !part.is_empty() && part.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
            let digits = part.bytes().all(|b| b.is_ascii_digit());
            version.pre.push(match number(part) {
                Some(n) if word => Part::Number(n),
                None if word && !digits => Part::Word(part.to_string()),
                _ => return Err(wrong()),
            });
        }
    }
    Ok((version, given))
}

/// Whether a string in `[dependencies]` is a requirement. Any other one is a path.
pub fn is_requirement(text: &str) -> bool {
    text.starts_with(|c: char| c.is_ascii_digit() || "^~=<>*".contains(c))
}

impl Requirement {
    pub fn any() -> Self {
        Requirement { text: "*".to_string(), limits: Vec::new(), named: Vec::new() }
    }

    pub fn parse(text: &str) -> Result<Requirement, String> {
        let mut all = Requirement { text: text.trim().to_string(), limits: Vec::new(), named: Vec::new() };
        for part in text.split(',') {
            all.add(part.trim()).map_err(|why| format!("`{}` is no requirement: {}", text.trim(), why))?;
        }
        Ok(all)
    }

    fn add(&mut self, part: &str) -> Result<(), String> {
        if part == "*" {
            return Ok(());
        }
        let ops = ["<=", ">=", "<", ">", "=", "~", "^"];
        let op = ops.into_iter().find(|op| part.starts_with(op)).unwrap_or("");
        let written = part[op.len()..].trim_start();
        if written.is_empty() {
            return Err("a version is missing; write one, as in `1.2` or `>=1.2, <2`".to_string());
        }
        let (low, given) = partial(written)?;
        // The first version after all that begin with the first `n` numbers of `low`.
        let after = |n: usize| match n {
            1 => Version::new(low.major.saturating_add(1), 0, 0),
            2 => Version::new(low.major, low.minor.saturating_add(1), 0),
            _ => Version::new(low.major, low.minor, low.patch.saturating_add(1)),
        };
        if !low.pre.is_empty() {
            self.named.push(low.clone());
        }
        let full = given == 3;
        let limits = match op {
            "<" => vec![(Op::Less, low)],
            ">=" => vec![(Op::AtLeast, low)],
            "<=" if full => vec![(Op::AtMost, low)],
            "<=" => vec![(Op::Less, after(given))],
            ">" if full => vec![(Op::More, low)],
            ">" => vec![(Op::AtLeast, after(given))],
            "=" if full => vec![(Op::AtLeast, low.clone()), (Op::AtMost, low)],
            "=" => vec![(Op::Less, after(given)), (Op::AtLeast, low)],
            "~" => vec![(Op::Less, after(given.min(2))), (Op::AtLeast, low)],
            // The first number that is not 0 stays as it is.
            _ => {
                let fixed = match (low.major, low.minor) {
                    (1.., _) => 1,
                    (0, 1..) => 2,
                    (0, 0) => 3,
                };
                vec![(Op::Less, after(fixed.min(given))), (Op::AtLeast, low)]
            }
        };
        self.limits.extend(limits);
        Ok(())
    }

    pub fn fits(&self, v: &Version) -> bool {
        let within = self.limits.iter().all(|(op, limit)| match op {
            Op::Less => v < limit,
            Op::AtMost => v <= limit,
            Op::AtLeast => v >= limit,
            Op::More => v > limit,
        });
        within && (v.pre.is_empty() || self.named.iter().any(|n| n.triple() == v.triple()))
    }
}

impl fmt::Display for Requirement {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(&self.text)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(text: &str) -> Version {
        Version::parse(text).unwrap()
    }

    #[test]
    fn versions_in_order() {
        // The order that semver.org gives as an example, and numbers that are no text.
        let sorted = [
            "0.0.1", "0.1.0", "0.9.0", "0.10.0", "1.0.0-alpha", "1.0.0-alpha.1", "1.0.0-alpha.beta", "1.0.0-beta", "1.0.0-beta.2",
            "1.0.0-beta.11", "1.0.0-rc.1", "1.0.0", "1.0.1", "2.0.0", "18446744073709551615.0.0",
        ];
        for (i, a) in sorted.iter().enumerate() {
            assert_eq!(v(a).to_string(), *a);
            for (j, b) in sorted.iter().enumerate() {
                assert_eq!(v(a).cmp(&v(b)), i.cmp(&j), "{} {}", a, b);
            }
        }
        for wrong in [
            "", "1", "1.2", "1.2.*", "1.2.3.4", "01.2.3", "1.2.03", "1.2.3-", "1.2.3-a..b", "1.2.3-01", "1.2.3+b", "v1.2.3", "1.2.x", "-1.2.3",
            "1.2.3-é", "1.2.3/..", " 1.2.3", "+1.2.3", "18446744073709551616.0.0",
        ] {
            assert!(Version::parse(wrong).is_err(), "{:?}", wrong);
        }
    }

    #[test]
    fn requirements_choose_versions() {
        let all = [
            "0.0.3", "0.0.4", "0.1.0", "0.1.9", "0.2.0", "1.0.0-rc.1", "1.0.0", "1.2.0-beta.2", "1.2.0", "1.2.3", "1.3.0", "1.5.0", "2.0.0-rc.1",
            "2.0.0",
        ];
        for (requirement, fitting) in [
            ("*", "0.0.3 0.0.4 0.1.0 0.1.9 0.2.0 1.0.0 1.2.0 1.2.3 1.3.0 1.5.0 2.0.0"),
            ("1", "1.0.0 1.2.0 1.2.3 1.3.0 1.5.0"),
            ("1.2", "1.2.0 1.2.3 1.3.0 1.5.0"),
            ("^1.2.1", "1.2.3 1.3.0 1.5.0"),
            ("1.2.*", "1.2.0 1.2.3 1.3.0 1.5.0"),
            ("0", "0.0.3 0.0.4 0.1.0 0.1.9 0.2.0"),
            ("0.1", "0.1.0 0.1.9"),
            ("0.0", "0.0.3 0.0.4"),
            ("0.0.3", "0.0.3"),
            ("=1.2.3", "1.2.3"),
            ("= 1.2", "1.2.0 1.2.3"),
            ("~1.2", "1.2.0 1.2.3"),
            ("~1.2.1", "1.2.3"),
            ("~1", "1.0.0 1.2.0 1.2.3 1.3.0 1.5.0"),
            (">=1.2, <1.5", "1.2.0 1.2.3 1.3.0"),
            (">1.2", "1.3.0 1.5.0 2.0.0"),
            (">1.2.0,<=1.3", "1.2.3 1.3.0"),
            ("<=0.1.0", "0.0.3 0.0.4 0.1.0"),
            ("<1.0.0", "0.0.3 0.0.4 0.1.0 0.1.9 0.2.0"),
            ("=1.2.0-beta.2", "1.2.0-beta.2"),
            ("1.2.0-beta.1", "1.2.0-beta.2 1.2.0 1.2.3 1.3.0 1.5.0"),
            (">=2.0.0-alpha", "2.0.0-rc.1 2.0.0"),
            (">3", ""),
        ] {
            let r = Requirement::parse(requirement).unwrap();
            let got: Vec<&str> = all.into_iter().filter(|a| r.fits(&v(a))).collect();
            assert_eq!(got.join(" "), fitting, "{}", requirement);
        }
        for wrong in ["", "^", ">=1.2,", "1.2 1.3", "=>1", "~*", "1.*.2", "latest", "1.2-beta", "^^1"] {
            assert!(Requirement::parse(wrong).is_err(), "{:?}", wrong);
        }
    }
}
