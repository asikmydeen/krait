# Map

A map from text to `i64`, in order of insertion. There is no other key or value type.

```krait
mod std;
use std::vec::Vec;

struct Person { name: String, age: i64 }

fn main() {
    let mut counts = std::map::new();
    for word in "b a b".split(" ") {
        counts.insert(word, counts.get(word) + 1);      // `get` of a new key is 0
    }
    let mut keys = counts.keys();                       // a Vec<String>
    keys.sort();
    for key in keys { println(key, counts.get(key)); }
    for i in 0..counts.len() {                          // in order of insertion
        println(counts.key_at(i), counts.value_at(i));
    }

    // Other values: keep them in a `Vec`, and their positions in the map.
    let mut people = Vec::new();
    let mut place = std::map::new();
    place.insert("ada", people.len());
    people.push(Person { name: str_from("ada"), age: 36 });
    if place.contains("ada") { println(people[place.get("ada")].age); }

    // Other keys: as text.
    let mut seen = std::map::new();
    let (x, y) = (3, -4);
    seen.insert(format("{},{}", [int_to_str(x), int_to_str(y)]), 1);
    println(seen.contains("3,-4"));
}
```

    std::map::new() -> Map          `use std::map::Map;` for the type: `m: &mut Map`
    insert(key: str, value: i64)    new, or in place of the old value
    get(key: str) -> i64            0 when it is not there: ask `contains`
    contains(key: str) -> bool
    remove(key: str) -> bool        whether it was there; takes time for a large map
    len() -> i64
    key_at(i: i64) -> String        value_at(i: i64) -> i64
    keys() -> Vec<String>           values() -> Vec<i64>, copies

- A key can be a literal, a `str` or a `String`, which stays yours.
- By value, largest first: sort numbers that hold the value and the position, see
  `krait guide vec`.
- For small whole numbers as keys a `Vec` indexed by them is faster.
