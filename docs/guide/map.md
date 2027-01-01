# Map

`Map<K, V>` from keys to values, in order of insertion. The first uses decide the types.

```saanru
mod std;
use std::map::Map;
use std::result::Maybe;
use std::vec::Vec;

struct Point { x: i64, y: i64 }

fn count(words: &Map<String, i64>, word: str) -> i64 { words.get(word) }

fn main() {
    let mut words = Map::new();
    for word in "b a b".split(" ") {
        words.insert(word, words.get(word) + 1);        // `get` of a new number is 0
    }
    let mut keys = words.keys();
    keys.sort();
    for key in keys { println(key, count(&words, key)); }
    for i in 0..words.len() {                           // in order of insertion
        println(words.key_at(i), words.value_at(i));
    }

    // Groups: change the value, and put it back.
    let mut groups = Map::new();
    for word in "one two three".split(" ") {
        let n = word.len();
        let mut group = groups.get_or(n, Vec::new());
        group.push(word);
        groups.insert(n, group);
    }
    println(groups.get(3).join(","));

    // A struct or an enum as a key is lent with `&`.
    let mut names = Map::new();
    names.insert(&Point { x: 1, y: 2 }, str_from("home"));
    match names.try_get(&Point { x: 2, y: 2 }) {
        Maybe::Yes(name) => println(name),
        Maybe::No => println("nothing there"),
    }
}
```

    Map::new()                    also `std::map::new()`
    insert(key, value: V)         new, or in place of the old value
    get(key) -> V                 0 for a missing number, else a missing key stops
    get_or(key, other: V) -> V    try_get(key) -> Maybe<V>
    contains(key) -> bool         len() -> i64
    remove(key) -> bool           whether it was there; takes time for a large map
    key_at(i: i64) -> K           value_at(i: i64) -> V
    keys() -> Vec<K>              values() -> Vec<V>, copies
    find(key) -> i64              its position or -1: `m.values[i].push(x)`
    get_or_insert(key, value: V) -> V       retain(keep: fn(&K, &V) -> bool)
    each(f: fn(&K, &V))

- Keys: whole numbers, `bool`, text, and tuples, arrays, structs and enums of these. No floats.
- A key that is text can be a literal, a `str` or a `String`, which stays yours. The map copies it.
- As the type of a parameter: `m: &mut Map<String, i64>`. `Map` alone means the same.
- By value, largest first: `keys.sort_by(|a: &String, b: &String| -> bool { m.get(a) > m.get(b) })`
  with `let m = &words;` before it.
