# Krait in one page

Krait looks like Rust. Here is what differs, and the library with exact signatures. Rust that
does not exist here gets an error that says what to write. `krait guide TOPIC` has more on
`vec`, `string`, `map`, `set`, `io`, `async` (tasks), `ffi` (call C), `lib` (be called from C and
Python), `registry` (the packages `json`, `csv`, `args`, `dates`, `sqlite`), `packages` (of Python,
npm and Rust), `contracts`, `gpu` and `compute`.

```krait
// Counts the numbers on stdin, several on a line, and prints them in order.
mod std;    // the standard library is built in
use std::io::Reader;
use std::result::{Maybe, Result};
use std::vec::Vec;

fn main() -> Result<(), String> {          // an `Err` goes to stderr, with exit status 1
    let input = Reader::stdin();           // or `Reader::open(arg(1))?` for a file
    let mut numbers = Vec::new();          // the first `push` makes it a Vec<i64>
    let mut counts = std::map::new();      // the first `insert` makes it a Map<i64, i64>
    while let Maybe::Yes(line) = input.line()? {    // one at a time, until the end
        for word in line.split(" ") {
            if let Maybe::Yes(n) = word.try_to_int() {
                if !counts.contains(n) { numbers.push(n); }
                counts.insert(n, counts.get(n) + 1);    // `get` of a new number is 0
            }
        }
    }
    numbers.sort();
    for n in numbers {
        println(n, "x", counts.get(n));    // spaces between values
    }
    Result::Ok(())
}
```

## Check your work

    krait check f.kr --json    an object for each error: line, code, message, mostly a hint
    krait run f.kr             native code; arguments for the program go after `--`
    krait test f.kr            runs every `fn test_*()`; `assert(ok, "message")` in it
    krait build f.kr -o f      an optimized program, which keeps the run-time checks
    krait fmt f.kr --write

Exit status: 0 fine, 1 did not compile, 2 run-time error.

Check in proportion. Run the examples you were given. Then check the risky cases (limits,
empty input, ties) once against something independent: values you know, a slower version, a
few lines of Python. Then stop. `krait run --interp` runs the same program, so it says nothing
about your logic. Audits, contracts and benchmarks are for when they are asked for.

## Language

```krait
mod std;
use std::vec::Vec;
use std::result::{Maybe, Result};

const LIMIT: i64 = 1_000;    // a number, `bool` or `str`

struct Point { x: i64, y: i64 }

enum Shape { Circle(i64), Rect(i64, i64), Empty }
enum Tree { Leaf(i64), Node(Tree, Tree) }    // no Box

impl Point {
    fn new(x: i64) -> Point { Point { x: x, y: 0 } }
    fn shift(&mut self, dx: i64) { self.x += dx; }
}

fn area(s: &Shape) -> i64 {
    match s {
        Shape::Circle(r) => 3 * r * r,
        Shape::Rect(w, h) => w * h,
        Shape::Empty => 0,
    }
}

fn find<T>(v: &Vec<T>, want: T) -> Maybe<i64> {
    for i in 0..v.len() {
        if v[i] == want { return Maybe::Yes(i); }
    }
    Maybe::No
}

fn half(n: i64) -> Result<i64, String> {
    if n % 2 != 0 {
        return Result::Err(format("{} is odd", [int_to_str(n)]));
    }
    Result::Ok(n / 2)
}

fn double_all(v: &mut Vec<i64>, times: &mut i64) {
    for i in 0..v.len() { v[i] *= 2; }
    times += 1;    // never `*times`
}

fn main() {    // `fn main() -> i64` gives the exit status
    let mut p = Point::new(3);
    p.shift(2);
    let mut v = Vec::new();
    v.push(p.x);
    let mut times = 0;
    double_all(&mut v, &mut times);
    let add = |x: i64| -> i64 { x + LIMIT };       // types, `->` and a block
    println(add(v[0]), area(&Shape::Rect(2, 5)), half(8).unwrap());
    match find(&v, 10) {
        Maybe::Yes(i) => println("at", i),
        Maybe::No => println("missing"),
    }
}
```

- `str` is a view (a literal, a parameter), `String` owns text. A `String` passes as a `str`;
  the other way is `str_from(s)`. There is no `&str`.
- `Maybe { Yes(x), No }` is Rust's `Option`. `?` returns the `No` or `Err`.
- `println` takes values, and shows a float with 6 decimals. To fill in a template:
  `format("{} is {}", [a, b])`, with `String`s.
- Overflow, an index out of range and division by 0 stop the program, always. Whole numbers are
  `i64`, or `i8` to `u64`; mixed ones work. `x as u8` keeps the low bits, `b'a'` is a `u8`. Nothing wraps around, so
  a hash needs a mask: `(h * 31) & 0xFFFFFFFF`.
- `v[i]` is a copy; change it in place: `v[i].x = 1`, `f(&mut v[i])`. `v.clone()` shares its
  elements, `v.slice(0, v.len())` copies them. A scalar view may return from one shared parameter (SPEC §5).
- A closure takes what it uses, and copies numbers. To use a value again later, or to change
  one, lend it in a block: `{ let r = &mut sum; each(&v, |x: i64| { r += x; }); }`.
- An array has a fixed length: `let mut a = [0; 8];`, `len(a)`, `&[i64; 8]` as a parameter.
- None of these: `pub`, macros, attributes, lifetimes, `Self`, `usize`, `char`, slices,
  iterators, shadowing in a block, `mut` parameters, functions in functions, global variables.
- `mod name;` loads `name.kr`. `mod std;` is only in the file with `main`, and each file has its
  own `use` lines. `r"\d+"` has no escapes.

## Library

A `Reader` has one piece of a file or of stdin in memory:

    Reader::stdin() -> Reader   Reader::open(path: str) -> Result<Reader, String>
    line() -> Result<Maybe<String>, String>   `Yes("")` is a blank line, `No` the end
    chunk(most: i64), the same for the next bytes, when a line may not fit into memory

Functions. The first two read a whole document at once:

    stdin_read_all() -> String   file_read(path: str) -> String, or stops
    file_exists(path: str) -> bool   file_write(path: str, text: str) -> bool
    print(values, ...)   println(values, ...)
    arg_count() -> i64   arg(i: i64) -> str, where arg(0) is the program
    int_to_str(n: i64) -> String   float_to_str(x: f64, decimals: i64) -> String
    str_parse_int(s: str) -> i64   format(template: str, values: [String; N]) -> String
    str_from(s: str) -> String   str_push(s, part: str);  appends to `s`
    abs(x) min(a, b) max(a, b)   sqrt(x: f64) pow(x: f64, y: f64) floor(x: f64) -> f64

`String` and `str`. Positions count bytes, and a slice through an `é` stops:

    len() -> i64   byte(i: i64) -> u8   slice(from: i64, to: i64) -> String
    find(part: str, from = 0) -> i64, or -1
    contains(part: str) starts_with(part: str) ends_with(part: str) -> bool
    trim() upper() lower() clone() -> String   replace(from: str, to: str) -> String
    lines() -> Vec<String>   split(by: str) -> Vec<String>, "a,,b" in 3
    to_int() -> i64, to_float() -> f64, or stops   try_to_int() -> Maybe<i64>, `-` and digits
    try_to_float() -> Maybe<f64>, "-1.5", "2e-3"; float_shortest(x) gives such a text

`Vec<T>`, made by `Vec::new()`:

    push(x: T)   pop() -> T   last() -> T   remove(i: i64) -> T   try_get(i: i64) -> Maybe<T>
    len() -> i64   slice(from: i64, to: i64) -> Vec<T>   extend(other: &Vec<T>)
    sort(), contains(x) -> bool   only of `i64` and `String`; to sort others: `krait guide vec`
    join(by: str) -> String   only of `String`

`std::map::Map<K, V>`, made by `Map::new()`, and `std::set::Set<T>`, by `Set::new()`. Keys are
whole numbers, `bool`, text, and tuples, structs and enums of these; `&p` for a struct or enum:

    insert(key, value: V), of a set insert(key)
    get(key) -> V, 0 for a missing number, or stops   get_or(key, other: V) -> V
    try_get(key) -> Maybe<V>   contains(key) -> bool   remove(key) -> bool
    len() -> i64   keys() -> Vec<K>   key_at(i: i64) -> K   value_at(i: i64) -> V

`Maybe<T>` and `Result<T, E>`: `unwrap()`, or stops, `unwrap_or(x)` and `map(f)`. The first has
`is_yes()`, `is_no()`, `ok_or(error)`, the second `is_ok()`, `is_err()`, `ok()`, `map_err(f)`.

## Rarely needed

- Speed: `krait build` is optimized already. A `Vec<u8>` takes one byte for each element. Reading
  a `String` out of a `Vec` copies it, so pass `&Vec<T>`. `--parallel` uses more cores.
- `requires`, `ensures`, `where`, `forall`, and checks such as `--no-traps`: `krait guide contracts`.
- `krait laws`, `krait agent` (edits functions) and `krait lock` explain themselves with `--help`.
- `use python::math;`, `use npm::lodash;`, `use rust::regex::Regex;`: `krait guide packages`.
- `let t = async { f() }; t.await` waits for several things at once: `krait guide async`.
