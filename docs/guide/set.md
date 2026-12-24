# Set

A set of texts, in order of insertion. There is no other element type.

```krait
mod std;
use std::set::Set;
use std::vec::Vec;

fn common(a: &Set, b: &Set) -> Vec<String> {
    let mut out = Vec::new();
    for i in 0..a.len() {
        if b.contains(a.key_at(i)) { out.push(a.key_at(i)); }
    }
    out
}

fn main() {
    let mut seen = std::set::new();
    for word in "b a b".split(" ") {
        if !seen.contains(word) { println("first time:", word); }
        seen.insert(word);
    }
    let mut other = Set::new();
    other.insert("a");
    other.insert(int_to_str(42));            // numbers as text
    println(seen.len(), common(&seen, &other).join(","), other.remove("a"));

    // Small whole numbers: a `Vec<bool>` is faster.
    let mut used: Vec<bool> = Vec::new();
    for i in 0..10 { used.push(false); }
    used[3] = true;
    println(used[3]);
}
```

    std::set::new() -> Set          `use std::set::Set;` for the type
    insert(key: str)                contains(key: str) -> bool
    remove(key: str) -> bool        whether it was there; takes time for a large set
    len() -> i64                    key_at(i: i64) -> String

A key can be a literal, a `str` or a `String`, which stays yours.
