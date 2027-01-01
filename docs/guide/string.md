# Text

`String` owns text. `str` is a view of one: a literal, or a parameter. A `String` can be
passed as a `str`; the other way is `str_from(s)`.

```saanru
mod std;
use std::vec::Vec;

fn initials(name: str) -> String {
    let mut out = str_new();
    for word in name.split(" ") {
        if word.len() > 0 {
            str_push(out, word.slice(0, 1).upper());
        }
    }
    out
}

fn digits(text: str) -> i64 {
    let mut n = 0;
    for i in 0..text.len() {
        let b = text.byte(i);                            // a u8
        if b >= b'0' && b <= b'9' { n += 1; }
    }
    n
}

fn main() {
    println(initials("ada king lovelace"), digits("a1b22"));
    let n = 7;
    println(f"{n} of ten, {n:>4}, {2.5:.1}");
    let mut parts = Vec::new();
    parts.push(int_to_str(n).pad_left(3, "0"));
    parts.push(str_from("x"));
    println(parts.join("-"), "b" > "a", initials("a") == "A");
}
```

    len() -> i64                    byte(i: i64) -> u8
    slice(from: i64, to: i64) -> String    `to` is not in it
    trim() trim_start() trim_end() upper() lower() clone() -> String
    split(by: str) -> Vec<String>   "a,,b" gives 3 parts, "" gives 1
    lines() -> Vec<String>          without the "\n", and nothing after the last
    find(part: str) -> i64          first position, or -1; find(part, from: i64)
    contains(part: str) starts_with(part: str) ends_with(part: str) -> bool
    replace(from: str, to: str) -> String    all of them
    repeat(n: i64) -> String        pad_left(width: i64, fill: str) -> String
    to_int() -> i64                 to_float() -> f64, or an error
    try_to_int() -> Maybe<i64>      `-` and digits, within i64
    try_to_float() -> Maybe<f64>    "-1.5", "2", ".5", "1e-3"

    str_new() -> String             str_from(s: str) -> String
    str_push(s, part: str);         the same as `s += part;`
    int_to_str(n: i64) -> String    float_to_str(x: f64, decimals: i64) -> String
    float_shortest(x: f64) -> String    "0.1", "1.5e-7": reads back as x
    format(template: str, values: [String; N]) -> String    `{}` or `{:>5}` for each

- Lengths and positions count bytes. A `slice` through the middle of a character such as
  `é`, or out of range, stops the program.
- `f"{x}"` shows what `println` does; `{x:<8}`, `{x:^8}` and `{n:05}` fill 8 or 5
  characters, `{x:>8.2}` has 2 decimals, and `{{` is a brace.
- `s + t` is a new text; `s += t` appends.
- A letter from its number: `str_slice("abcdefghijklmnopqrstuvwxyz", i, i + 1)`.
