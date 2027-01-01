//! Chooses one version of each package that suits everybody who asks for it: two versions
//! in one program would be two types with one name.
//!
//! It takes the best version of a package and goes on with what that one needs. When
//! somebody cannot be suited, it goes back to the last choice that had to do with it, and
//! leaves out the ones in between, which another choice would not help.

use super::version::{Requirement, Version};
use std::collections::{BTreeMap, BTreeSet};

/// More tries than any set of packages needs that people wrote for each other.
const MOST_TRIES: usize = 50_000;

/// Something that a package, or the project, needs.
#[derive(Clone, Debug)]
pub struct Need {
    pub name: String,
    pub wants: Wants,
}

#[derive(Clone, Debug)]
pub enum Wants {
    Version(Requirement),
    /// The package from a folder or a git repository, by its number at the `Offer`.
    This(usize),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Choice {
    Version(Version),
    This(usize),
}

/// Where the versions come from.
pub trait Offer {
    /// The version to keep if it suits everybody.
    fn locked(&mut self, name: &str) -> Result<Option<Version>, String>;
    /// Those that can be chosen, the best first.
    fn versions(&mut self, name: &str) -> Result<Vec<Version>, String>;
    fn needs(&mut self, name: &str, choice: &Choice) -> Result<Vec<Need>, String>;
    /// The version of a package from elsewhere, if it has one.
    fn version(&self, this: usize) -> Option<Version>;
    /// Where it is from, for a message.
    fn origin(&self, this: usize) -> String;
    /// What there is of `name`, also what cannot be chosen, for a message.
    fn on_offer(&mut self, name: &str) -> String;
}

/// A need and who has it: nothing for the project itself.
struct Ask {
    by: Option<String>,
    need: Need,
}

pub type Chosen = BTreeMap<String, Choice>;

enum End {
    Found,
    /// The packages of which another version could help. The project is none.
    Conflict(BTreeSet<String>),
}

struct Solver<'o, O> {
    offer: &'o mut O,
    asks: Vec<Ask>,
    chosen: Chosen,
    /// What was wrong with the best choices, which says more than what was wrong with the
    /// last ones.
    first_conflict: Option<String>,
    tries: usize,
}

pub fn resolve<O: Offer>(offer: &mut O, needs: Vec<Need>) -> Result<Chosen, String> {
    let (this, versions): (Vec<Need>, Vec<Need>) = needs.into_iter().partition(is_this);
    let asks = this.into_iter().chain(versions).map(|need| Ask { by: None, need }).collect();
    let mut solver = Solver { offer, asks, chosen: Chosen::new(), first_conflict: None, tries: 0 };
    match solver.go_on(0)? {
        End::Found => Ok(solver.chosen),
        End::Conflict(_) => Err(solver.first_conflict.unwrap_or_default()),
    }
}

/// These leave no choice, so they come before all others: `Solver::asks` has them first.
fn is_this(need: &Need) -> bool {
    matches!(need.wants, Wants::This(_))
}

impl<O: Offer> Solver<'_, O> {
    fn suits(&self, wants: &Wants, choice: &Choice) -> bool {
        match (wants, choice) {
            (Wants::Version(r), Choice::Version(v)) => r.fits(v),
            (Wants::Version(r), Choice::This(this)) => self.offer.version(*this).is_some_and(|v| r.fits(&v)),
            (Wants::This(a), Choice::This(b)) => a == b,
            (Wants::This(_), Choice::Version(_)) => false,
        }
    }

    fn suits_all(&self, name: &str, choice: &Choice) -> bool {
        self.asks.iter().filter(|a| a.need.name == name).all(|a| self.suits(&a.need.wants, choice))
    }

    /// The packages that ask for `name`.
    fn askers(&self, name: &str) -> BTreeSet<String> {
        self.asks.iter().filter(|a| a.need.name == name).filter_map(|a| a.by.clone()).collect()
    }

    /// Answers the asks from number `next` on.
    fn go_on(&mut self, mut next: usize) -> Result<End, String> {
        let name = loop {
            let Some(ask) = self.asks.get(next) else { return Ok(End::Found) };
            let name = ask.need.name.clone();
            match self.chosen.get(&name) {
                None => break name,
                Some(choice) if self.suits(&ask.need.wants, choice) => next += 1,
                Some(_) => {
                    self.conflict(&name);
                    let mut culprits = self.askers(&name);
                    culprits.insert(name);
                    return Ok(End::Conflict(culprits));
                }
            }
        };
        let mut culprits = self.askers(&name);
        let given = self.asks.iter().find_map(|a| match a.need.wants {
            Wants::This(this) if a.need.name == name => Some(Choice::This(this)),
            _ => None,
        });
        // What the lock has comes first, and without a question to the registry.
        let locked = if given.is_some() { None } else { self.offer.locked(&name)?.map(Choice::Version) };
        let mut any = false;
        let mut candidates: Vec<Choice> = given.iter().chain(&locked).filter(|c| self.suits_all(&name, c)).cloned().collect();
        let mut asked = given.is_some();
        loop {
            for choice in std::mem::take(&mut candidates) {
                any = true;
                match self.try_one(&name, choice, next)? {
                    End::Found => return Ok(End::Found),
                    End::Conflict(found) if !found.contains(&name) => return Ok(End::Conflict(found)),
                    End::Conflict(found) => culprits.extend(found),
                }
            }
            if std::mem::replace(&mut asked, true) {
                break;
            }
            let versions = self.offer.versions(&name).map_err(|e| self.asked_by(&name, e))?;
            candidates = versions.into_iter().map(Choice::Version).filter(|c| Some(c) != locked.as_ref() && self.suits_all(&name, c)).collect();
        }
        if !any {
            self.conflict(&name);
        }
        culprits.remove(&name);
        Ok(End::Conflict(culprits))
    }

    fn try_one(&mut self, name: &str, choice: Choice, next: usize) -> Result<End, String> {
        self.tries += 1;
        if self.tries > MOST_TRIES {
            let why = self.first_conflict.take().unwrap_or_default();
            return Err(format!("gave up after {} tries to find versions that suit everybody; the first problem was this: {}", MOST_TRIES, why));
        }
        let before = self.asks.len();
        let (this, versions): (Vec<Need>, Vec<Need>) = self.offer.needs(name, &choice)?.into_iter().partition(is_this);
        let ask = |need| Ask { by: Some(name.to_string()), need };
        let first = next + 1..next + 1 + this.len();
        self.asks.splice(next + 1..next + 1, this.into_iter().map(ask));
        self.asks.extend(versions.into_iter().map(ask));
        self.chosen.insert(name.to_string(), choice);
        let end = self.go_on(next + 1)?;
        if let End::Conflict(_) = end {
            self.asks.drain(first);
            self.asks.truncate(before);
            self.chosen.remove(name);
        }
        Ok(end)
    }

    fn who(&self, by: &Option<String>) -> String {
        let Some(name) = by else { return "saanru.toml".to_string() };
        match self.chosen.get(name) {
            Some(Choice::Version(v)) => format!("`{}` {}", name, v),
            Some(Choice::This(this)) => self.offer.version(*this).map_or_else(|| format!("`{}`", name), |v| format!("`{}` {}", name, v)),
            None => format!("`{}`", name),
        }
    }

    /// Adds to a message about `name` who asked for it, if that is not the project.
    fn asked_by(&self, name: &str, msg: String) -> String {
        match self.asks.iter().find(|a| a.need.name == name) {
            Some(ask) if ask.by.is_some() => format!("{} ({} asks for it)", msg, self.who(&ask.by)),
            _ => msg,
        }
    }

    /// Notes who asks for what of `name`, if this is the first conflict.
    fn conflict(&mut self, name: &str) {
        if self.first_conflict.is_some() {
            return;
        }
        let asks: Vec<(String, String)> = self
            .asks
            .iter()
            .filter(|a| a.need.name == name)
            .map(|a| {
                let what = match &a.need.wants {
                    Wants::Version(r) => format!("`{}`", r),
                    Wants::This(this) => format!("the one from {}", self.offer.origin(*this)),
                };
                (self.who(&a.by), what)
            })
            .collect();
        let offer = self.offer.on_offer(name);
        self.first_conflict = Some(match asks.as_slice() {
            [(who, what)] => format!("no version of `{}` fits {}, which {} asks for; {}", name, what, who, offer),
            all => {
                let lines: String = all.iter().map(|(who, what)| format!("\n  {} asks for {}", who, what)).collect();
                format!("no version of `{}` suits everybody:{}\n  {}", name, lines, offer)
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `name version: need requirement, ...` a line, and what the lock has.
    struct Table {
        rows: Vec<(String, Version, Vec<Need>)>,
        locked: Vec<(String, Version)>,
        asked: usize,
    }

    fn needs(text: &str) -> Vec<Need> {
        let each = text.split(';').map(str::trim).filter(|n| !n.is_empty());
        each.map(|n| {
            let (name, r) = n.split_once(' ').unwrap();
            Need { name: name.to_string(), wants: Wants::Version(Requirement::parse(r).unwrap()) }
        })
        .collect()
    }

    fn table(rows: &str, locked: &str) -> Table {
        let split = |r: &str| r.trim().split_once(' ').map(|(n, v)| (n.to_string(), Version::parse(v.trim()).unwrap())).unwrap();
        let rows = rows.lines().filter(|l| !l.trim().is_empty()).map(|l| {
            let (package, all) = l.split_once(':').unwrap();
            let (name, version) = split(package);
            (name, version, needs(all))
        });
        Table { rows: rows.collect(), locked: locked.split(';').filter(|l| !l.is_empty()).map(split).collect(), asked: 0 }
    }

    impl Offer for Table {
        fn locked(&mut self, name: &str) -> Result<Option<Version>, String> {
            Ok(self.locked.iter().find(|(n, _)| n == name).map(|(_, v)| v.clone()))
        }
        fn versions(&mut self, name: &str) -> Result<Vec<Version>, String> {
            self.asked += 1;
            let mut all: Vec<Version> = self.rows.iter().filter(|r| r.0 == name).map(|r| r.1.clone()).collect();
            all.sort_by(|a, b| b.cmp(a));
            if all.is_empty() { Err(format!("no `{}`", name)) } else { Ok(all) }
        }
        fn needs(&mut self, name: &str, choice: &Choice) -> Result<Vec<Need>, String> {
            let row = self.rows.iter().find(|r| r.0 == name && Choice::Version(r.1.clone()) == *choice);
            Ok(row.unwrap().2.clone())
        }
        fn version(&self, _: usize) -> Option<Version> {
            None
        }
        fn origin(&self, _: usize) -> String {
            String::new()
        }
        fn on_offer(&mut self, _: &str) -> String {
            "that is all".to_string()
        }
    }

    fn solve(t: &mut Table, root: &str) -> String {
        match resolve(t, needs(root)) {
            Ok(all) => all.iter().map(|(n, c)| format!("{} {}", n, if let Choice::Version(v) = c { v.to_string() } else { String::new() })).collect::<Vec<_>>().join("; "),
            Err(e) => e,
        }
    }

    #[test]
    fn resolve_goes_back() {
        // The newest `a` needs a `c` that `b` cannot take.
        let rows = "a 1.0.0: c 1\n a 2.0.0: c 2\n b 1.0.0: c 1\n c 1.0.0:\n c 1.5.0:\n c 2.0.0:";
        assert_eq!(solve(&mut table(rows, ""), "a *; b *"), "a 1.0.0; b 1.0.0; c 1.5.0");
        assert_eq!(solve(&mut table(rows, "c 1.0.0"), "a *; b *"), "a 1.0.0; b 1.0.0; c 1.0.0");
        assert_eq!(
            solve(&mut table(rows, ""), "a 2; b *"),
            "no version of `c` suits everybody:\n  `a` 2.0.0 asks for `2`\n  `b` 1.0.0 asks for `1`\n  that is all"
        );
        assert_eq!(solve(&mut table(rows, ""), "c 3"), "no version of `c` fits `3`, which saanru.toml asks for; that is all");
        assert_eq!(solve(&mut table("a 1.0.0: x 1", ""), "a 1"), "no `x` (`a` 1.0.0 asks for it)");
        // A cycle, and a lock that has everything: nobody is asked.
        let mut t = table("a 1.0.0: b 1\n b 1.0.0: a 1\n b 1.1.0: a 1", "a 1.0.0;b 1.0.0");
        assert_eq!((solve(&mut t, "a 1").as_str(), t.asked), ("a 1.0.0; b 1.0.0", 0));
    }

    #[test]
    fn resolve_leaves_out_choices_that_do_not_help() {
        // 30 packages with 10 versions each between the choice and its conflict.
        let mut rows = String::from("bad 1.0.0:\nbad 2.0.0: end 2\nend 1.0.0:\nend 2.0.0:\nlast 1.0.0: end 1\n");
        let mut root = String::from("bad *;");
        for i in 0..30 {
            (0..10).for_each(|v| rows.push_str(&format!("p{} 1.{}.0:\n", i, v)));
            root.push_str(&format!("p{} 1;", i));
        }
        root.push_str("last 1");
        let got = solve(&mut table(&rows, ""), &root);
        assert!(got.starts_with("bad 1.0.0; end 1.0.0; last 1.0.0; p0 1.9.0"), "{}", got);
    }

    /// Against a search through all choices, on small random sets of packages.
    #[test]
    fn resolve_finds_what_there_is() {
        let mut seed = 7u64;
        let mut random = |n: u64| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let (mut found, mut none) = (0, 0);
        for _ in 0..3000 {
            let mut rows = String::new();
            for p in 0..4 {
                for v in 1..=3 {
                    let mut line = format!("p{} {}.0.0:", p, v);
                    for q in 0..4 {
                        if q != p && random(3) == 0 {
                            line.push_str(&format!("p{} {};", q, ["1", "2", "3", "<3", ">=2", "*"][random(6) as usize]));
                        }
                    }
                    rows.push_str(&line);
                    rows.push('\n');
                }
            }
            let root = "p0 *;p1 <3";
            let mut t = table(&rows, "");
            // A choice is good if each package that is reached has a version that fits.
            let good = |pick: [u64; 4]| {
                let mut asks = needs(root);
                let mut seen = BTreeSet::new();
                while let Some(ask) = asks.pop() {
                    let p = ask.name[1..].parse::<usize>().unwrap();
                    let version = Version::parse(&format!("{}.0.0", pick[p])).unwrap();
                    let Wants::Version(r) = &ask.wants else { return false };
                    if !r.fits(&version) {
                        return false;
                    }
                    if seen.insert(p) {
                        asks.extend(t.rows.iter().find(|r| r.0 == ask.name && r.1 == version).unwrap().2.clone());
                    }
                }
                true
            };
            let possible = (0..81u64).any(|n| good([n % 3 + 1, n / 3 % 3 + 1, n / 9 % 3 + 1, n / 27 + 1]));
            match resolve(&mut t, needs(root)) {
                Ok(all) => {
                    let mut pick = [1; 4];
                    for (name, choice) in &all {
                        let Choice::Version(v) = choice else { panic!() };
                        pick[name[1..].parse::<usize>().unwrap()] = v.major;
                    }
                    // `good` borrowed the table before; the rows are what they were.
                    let fits = all.iter().all(|(name, choice)| {
                        let own = t.rows.iter().find(|r| r.0 == *name && Choice::Version(r.1.clone()) == *choice).unwrap();
                        own.2.iter().chain(&needs(root)).all(|n| match (&n.wants, all.get(&n.name)) {
                            (Wants::Version(r), Some(Choice::Version(v))) => r.fits(v),
                            _ => false,
                        })
                    });
                    assert!(possible && fits, "{}{:?}", rows, pick);
                    found += 1;
                }
                Err(_) => {
                    assert!(!possible, "{}", rows);
                    none += 1;
                }
            }
        }
        assert!(found > 300 && none > 100, "{} {}", found, none);
    }
}
