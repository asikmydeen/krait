//! What `tests/rust_packages.py` makes modules of: an item for each thing that they can do.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::fmt;
use std::future::Future;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::str::FromStr;
use std::time::Duration;

pub mod tools;

/// A shop and what is in it.
///
/// Its fields are its own.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shop {
    name: String,
    stock: BTreeMap<String, u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Size {
    Small,
    Large(u16),
}

/// All that it has is there for everyone.
#[derive(Clone, Debug)]
pub struct Item {
    pub name: String,
    pub count: usize,
    pub size: Size,
    pub tags: Vec<String>,
}

#[derive(Debug)]
pub enum Trouble {
    Missing(String),
    Io(io::Error),
}
impl fmt::Display for Trouble {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Trouble::Missing(what) => write!(f, "there is no {what}"),
            Trouble::Io(_) => write!(f, "cannot read"),
        }
    }
}
impl std::error::Error for Trouble {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        if let Trouble::Io(e) = self { Some(e) } else { None }
    }
}
impl From<io::Error> for Trouble {
    fn from(e: io::Error) -> Trouble {
        Trouble::Io(e)
    }
}
pub type Result<T> = std::result::Result<T, Trouble>;

/// The most of one thing.
pub const MOST: u32 = 1000;
pub const GREETING: &str = "welcome";

impl Shop {
    pub fn new(name: impl Into<String>) -> Self {
        Shop { name: name.into(), stock: BTreeMap::new() }
    }
    /// Gives the shop back, so that calls can follow each other.
    pub fn add(&mut self, what: &str, n: u32) -> &mut Self {
        *self.stock.entry(what.to_string()).or_default() += n;
        self
    }
    pub fn with(mut self, what: &str) -> Self {
        self.add(what, 1);
        self
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn count(&self, what: impl AsRef<str>) -> Option<u32> {
        self.stock.get(what.as_ref()).copied()
    }
    pub fn take(&mut self, what: &str, n: usize) -> Result<usize> {
        let left = self.stock.get_mut(what).ok_or_else(|| Trouble::Missing(what.to_string()))?;
        *left = left.saturating_sub(n as u32);
        Ok(*left as usize)
    }
    pub fn names(&self) -> impl Iterator<Item = &str> + '_ {
        self.stock.keys().map(String::as_str)
    }
    pub fn stock(&self) -> &BTreeMap<String, u32> {
        &self.stock
    }
    pub fn each(&self, mut f: impl FnMut(&str, u32) -> bool) {
        for (k, v) in &self.stock {
            if !f(k, *v) {
                return;
            }
        }
    }
    pub fn items(&self) -> Vec<Item> {
        self.stock.iter().map(|(k, n)| Item { name: k.clone(), count: *n as usize, size: Size::Small, tags: vec![] }).collect()
    }
    pub fn put_all(&mut self, items: &[Item]) {
        items.iter().for_each(|i| drop(self.add(&i.name, i.count as u32)));
    }
    /// The first thing, as long as the shop is there.
    pub fn first(&self) -> Option<Shelf<'_>> {
        self.stock.iter().next().map(|(name, n)| Shelf { name, n: *n })
    }
    pub async fn open(name: &str) -> Result<Shop> {
        std::future::ready(()).await;
        if name.is_empty() { Err(Trouble::Missing("name".into())) } else { Ok(Shop::new(name)) }
    }
    pub fn close(self) -> impl Future<Output = usize> {
        async move { self.stock.len() }
    }
    pub fn later<'a>(&'a self, n: i32) -> Pin<Box<dyn Future<Output = String> + Send + 'a>> {
        Box::pin(async move { format!("{} {n}", self.name) })
    }
    /// Only code that is `unsafe` can call it.
    ///
    /// # Safety
    /// None.
    pub unsafe fn raw(&self) -> *const u8 {
        self.name.as_ptr()
    }
}
impl fmt::Display for Shop {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        write!(f, "{} with {}", self.name, self.stock.len())
    }
}
impl FromStr for Shop {
    type Err = Trouble;
    fn from_str(s: &str) -> Result<Shop> {
        if s.is_empty() { Err(Trouble::Missing("text".into())) } else { Ok(s.split(' ').skip(1).fold(Shop::new(s.split(' ').next().unwrap()), Shop::with)) }
    }
}

/// What is on a shelf of a `Shop`.
#[derive(Debug)]
pub struct Shelf<'a> {
    name: &'a str,
    n: u32,
}
impl<'a> Shelf<'a> {
    pub fn label(&self) -> String {
        format!("{}: {}", self.name, self.n)
    }
    pub fn name(&self) -> &'a str {
        self.name
    }
}

/// Counts down.
pub struct Countdown(u8);
impl Countdown {
    pub fn from(n: u8) -> Countdown {
        Countdown(n)
    }
}
impl Iterator for Countdown {
    type Item = u8;
    fn next(&mut self) -> Option<u8> {
        self.0 = self.0.checked_sub(1)?;
        Some(self.0)
    }
}

pub trait Price {
    fn price(&self) -> f64;
    fn twice(&self) -> f64 {
        self.price() * 2.0
    }
}
impl Price for Size {
    fn price(&self) -> f64 {
        match self {
            Size::Small => 1.5,
            Size::Large(n) => *n as f64,
        }
    }
}

/// Reads a file.
pub fn read(path: impl AsRef<Path>) -> Result<String> {
    Ok(std::fs::read_to_string(path)?)
}
pub fn parent(path: PathBuf) -> Option<PathBuf> {
    path.parent().map(Path::to_path_buf)
}
pub fn letters<R: Read>(mut from: R) -> io::Result<usize> {
    let mut s = String::new();
    from.read_to_string(&mut s)?;
    Ok(s.chars().count())
}
pub fn stars<W: Write>(mut to: W, n: usize) -> io::Result<()> {
    to.write_all("*".repeat(n).as_bytes())
}
pub fn longer(d: Duration) -> Duration {
    d * 2
}
pub fn apply<F: Fn(i64) -> i64>(f: F, x: i64) -> i64 {
    f(f(x))
}
pub fn biggest<T: Ord + Clone>(all: &[T]) -> Option<T> {
    all.iter().max().cloned()
}
pub fn sum(all: impl IntoIterator<Item = i64>) -> i64 {
    all.into_iter().sum()
}
pub fn group(words: Vec<String>) -> HashMap<usize, Vec<String>> {
    let mut m: HashMap<usize, Vec<String>> = HashMap::new();
    words.into_iter().for_each(|w| m.entry(w.len()).or_default().push(w));
    m
}
pub fn unique(all: &[i32]) -> HashSet<i32> {
    all.iter().copied().collect()
}
pub fn checksum(data: &[u8]) -> [u8; 2] {
    [data.iter().fold(0, |a, b| a ^ b), data.len() as u8]
}
pub fn half(n: u128) -> u128 {
    n / 2
}
/// Nothing in Saanru lives as long as the program.
pub fn forever(text: &'static str) -> usize {
    text.len()
}
#[deprecated]
pub fn old() {}

/// What only rustc knows the answer to: whether the text of an error in Saanru is a `Fault`.
pub trait Fault {}
impl Fault for i64 {}
pub trait Visit {
    fn visit<E: Fault>(&self) -> std::result::Result<i64, E>;
}
impl Visit for Countdown {
    fn visit<E>(&self) -> std::result::Result<i64, E> {
        Ok(self.0 as i64)
    }
}
