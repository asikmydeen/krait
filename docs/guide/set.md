# Set

`Set<T>`: different values, in order of insertion. The first use decides the type.

```saanru
mod std;
use std::set::Set;
use std::vec::Vec;

fn common(a: &Set<String>, b: &Set<String>) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..a.len() {
        if b.contains(a.key_at(i)) { out.push(a.key_at(i)); }
    }
    out
}

fn main() {
    let mut seen = Set::new();
    for word in "b a b".split(" ") {
        if !seen.contains(word) { println("first time:", word); }
        seen.insert(word);
    }
    let mut other = Set::new();
    other.insert("a");
    println(seen.len(), common(&seen, &other).join(","), other.remove("a"));

    let mut visited = Set::new();
    visited.insert((3, -4));                 // a tuple of numbers
    println(visited.contains((3, -4)));

    // Small whole numbers: a `Vec<bool>` is faster.
    let mut used: Vec<bool> = Vec::new();
    for i in 0..10 { used.push(false); }
    used[3] = true;
    println(used[3]);
}
```

    Set::new()                      also `std::set::new()`
    insert(key)                     contains(key) -> bool
    remove(key) -> bool             whether it was there; takes time for a large set
    len() -> i64                    key_at(i: i64) -> T
    each(f: fn(&T))

- Elements are what a `Map` takes as keys: whole numbers, `bool`, text, and tuples, arrays,
  structs and enums of these. A struct or an enum is lent: `s.contains(&p)`.
- `Set` alone, as the type of a parameter, means `Set<String>`.
