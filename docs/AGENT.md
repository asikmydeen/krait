# Krait in one page

For anyone (or any model) about to write Krait. `krait guide` prints this page.

## Loop

    krait check f.kr --json     one JSON object per problem: file, line, col, code, message, hint
    krait run f.kr --json       run it: native code, built once and cached; errors as JSON
    krait build f.kr -o f       native binary, same behaviour
    krait build f.kr --lib      shared library + C header + Python module
    krait build f.kr --gpu fib  run the recursive function `fib` on the Apple GPU
    krait test f.kr --json      run every `fn test_*()`
    krait audit f.kr --json     where it may stop with an error; which effects it has
    krait check f.kr --no-traps --require-contracts --allow-effects print   demand more
    krait contracts f.kr --json which contracts are proved, which are checked at run time
    krait proofs f.kr           the facts each proof rests on; -o and --verify for evidence
    krait laws LAWS.kr --require NAME --json   verify named project laws
    krait agent symbols f.kr    typed root symbols and revision for agent edit
    krait compute --help        compile independent u32 kernels for CPU or Metal
    krait lock --verify         compare a package with its offline input lock
    krait fmt f.kr --write      format

Exit status: 0 fine, 1 did not compile, 2 run-time error.

## Language

```krait
mod std;                        // the standard library is built in
use std::vec::Vec;
use std::result::Maybe;

const LIMIT: i64 = 1_000;

struct Point { x: i64, y: i64 }

enum Shape { Circle(i64), Rect(i64, i64), Empty }

impl Point {
    fn norm1(&self) -> i64 { abs(self.x) + abs(self.y) }
    fn shift(&mut self, dx: i64) { self.x += dx; }
}

// The last expression, without `;`, is the result. `return` works too.
fn area(s: &Shape) -> i64 {
    match s {
        Shape::Circle(r) => 3 * r * r,
        Shape::Rect(w, h) => w * h,
        Shape::Empty => 0,
    }
}

// Contracts are proved at compile time when possible, else checked.
fn div(a: i64, b: i64) -> i64
    requires { b > 0 }
    ensures { result * b <= a || a < 0 }
{
    a / b
}

// Type arguments come from the arguments, the context or a later use:
// `choose(true, 3, 4)`, or `choose<i64>(...)`.
fn choose<T>(first: bool, a: T, b: T) -> T {
    if first { a } else { b }
}

fn find(v: &Vec<i64>, want: i64) -> Maybe<i64> {
    for i in 0..len(v) {
        if v[i] == want { return Maybe::Yes(i); }
    }
    Maybe::No
}

fn main() {
    let mut p = Point { x: 3, y: -4 };
    p.shift(2);
    println("norm", p.norm1());         // several arguments: spaces between

    let shape = Shape::Rect(2, 5);
    println(area(&shape), div(7, 2), choose(true, "a", "b"));

    let mut v = std::vec::new(4, 0);    // (capacity, a sample element)
    v.push(10);
    v.push(20);
    match find(&v, 20) {
        Maybe::Yes(i) => println("at", i),
        Maybe::No => println("missing"),
    }
    if let Maybe::Yes(i) = find(&v, 10) {
        println(i);
    }

    let double = |x: i64| -> i64 { x * 2 };
    println(double(LIMIT), 0xFF & 0b1010, 1 << 4);

    let name = str_from("krait");       // String: owned
    println(format("{} has {} letters", [name, int_to_str(5)]));
}
```

## Rules that surprise people

- `if`, `match` and `{ ... }` give a value anywhere an expression fits:
  `let x = if a > b { a } else { b };`. Every branch ends in an expression
  without `;`, or leaves with `return`, `break` or `continue`. No branch may be
  missing, and all have the same type (`str` and `String` differ).
- `f()?` gives the `Ok` or `Yes` payload, or returns the `Err` or `No` from this
  function (or closure), which must return the same enum with the same error
  type. `fn main() -> Result<(), String>` works: an `Err` prints
  `error: ...` to stderr and exits with 1.
  `map_err(r, describe)?` changes the error, `ok_or(m, error)?` turns
  a `Maybe` into a `Result`.
- A function's name is a value (`apply(double, 5)`), except builtins for several
  types (`len`, `println`); wrap those in a closure. Function values take
  references too: `fn(&Config) -> bool`, called as `f(&c)`.
- `()` is a value: a function that only succeeds or fails returns
  `Result<(), E>` and ends in `Result::Ok(())`. Match it with `Result::Ok(_)`.
- In one call, an argument cannot change what an earlier `&x`, `&mut x` or the
  receiver borrows: `v.push(v.pop())` needs a `let` for `v.pop()`.
- `print`/`println` take values, not a template. Templates: `format("{}", [a, b])`,
  where every element is a `String`.
- `str` is a borrowed view (literals, parameters), `String` owns text. Passing a
  `String` to a `str` parameter works; the other way needs `str_from(s)`.
- Struct, enum, `String` and `Vec` values move. Pass `&x` or `&mut x` to keep them.
- `&` in a call takes any value: `area(&Shape::Empty)`, `load(&Config { ... })`.
  `&mut` and `let r = &...` need a variable.
- An enum may contain itself: `enum Tree { Leaf(i64), Branch(Tree, Tree) }`, matched
  by `Tree::Branch(l, r) => sum(&l) + sum(&r)`. A struct may through an enum
  (`next: Maybe<Node>`) or a `Vec` (`kids: Vec<Node>`). There is no `Box`.
- `x.clone()` copies any value without a `Vec` in it; for a `Vec` use
  `v.slice(0, len(v))`.
- `Vec` elements change in place: `v[i].x = 1`, `f(&mut v[i])`, `v[i].push(x)`.
  `let e = v[i]` is a copy, and `let r = &mut v[i]` is not allowed.
- References cannot be returned.
- Integers trap on overflow at the width of their type. Mixed widths give the
  type that holds both (`u8 + i32` is `i32`). Convert with `x as u8`: integers
  keep their low bits, floats saturate.
- `u64` holds all of `0..=18446744073709551615`; a literal above `i64::MAX` is a
  `u64`. `+ - * / %` and comparisons of a `u64` with a signed integer are exact; the
  result is an `i64` and traps if it does not fit. `& | ^ min max` need an `as`.
- `<<` drops bits past 64; `>>` keeps the sign; a shift outside `0..=63` traps.
  `&`, `|` and `^` bind tighter than comparisons, unlike in C.
- `loop { ... }` is `while true { ... }`; there is no `break` with a value.
- A reference is read and assigned like the variable itself: `n += 1` for an
  `n: &mut i64`, never `*n`.
- `mod std;` goes only into the file with `main` (or the tests); every file needs
  its own `use std::vec::Vec;`.
- `decreases { n }` after `ensures` (or after a `while` condition) says why
  recursion ends: `n` gets smaller and is not negative. Proved, or checked at run
  time. `assert(c, msg)` is proved the same way, and helps the prover after it.
- `fn at(n: i64 where { n > 0 }, i: i64 where { 0 <= i && i < n }) -> i64 where { result > 0 }`:
  like `requires` and `ensures`, but each call and the result must be proved, or it
  does not compile, `--no-check` or not. An `if` around the call is enough proof. A
  clause names its own parameter and earlier ones. `forall i in 0..4 { n > i }` works in
  any contract, for up to 256 values.
- Closure parameters need types: `|x: i64| -> i64 { x + 1 }`.
- There are no exceptions and no global mutable state.
- A generic function nobody calls is not checked.

## Builtins

    print println assert(cond, msg) len(x) abs min max pow sqrt floor sin cos
    str_from str_push(s, t); str_concat(a, b) str_slice(s, from, to) str_len
    str_byte(s, i) str_find str_contains str_eq str_upper str_lower str_trim str_parse_int
    int_to_str float_to_str format(template, [strings])
    file_read file_write file_append file_exists file_size remove_file
    list_dir create_dir is_file is_dir env arg arg_count read_line
    stdin_read_all exec exec_status clock_ms monotonic_ms sleep_ms rand_i64
    spawn(closure) join(thread)      a thread never shares storage that anyone writes

`str_push(s, t);` appends to the variable `s`; as a value it takes `s` and gives
the longer string. `str_concat` takes two `String`s. The others only read, and
`&x` works for them as well as `x`. On strings, `s.len()`, `clone`, `trim`,
`upper`, `lower`, `slice(from, to)`, `byte(i)`, `find(t)` and `contains(t)` are
short for them. Lengths and `str_slice` positions count bytes; a slice through the middle of a
character is a run-time error.

## Standard library

    std::vec     Vec::new() new; push pop remove get set len first last extend reverse
                 sort contains
                 (i64 only: index_of map filter fold sum min max each)
    std::map     new; insert get contains remove len keys values      String -> i64, hashed
    std::set     new; insert contains remove len key_at               String
    String       split replace lines starts_with ends_with to_int try_to_int char_at
    std::result  Maybe<T> { Yes(T), No }   Result<T, E> { Ok(T), Err(E) }
    std::fs std::path std::json std::py std::node

## Other languages

- Call C: `extern fn puts(s: CStr) -> i32;`, `--link <lib>`, or `krait bind header.h`.
- Be called: `krait build geo.kr --lib` exports functions over numbers, `bool`
  and strings as `geo_area(...)` in C and `geo.area(...)` in Python. A run-time
  error leaves the host running: `geo_error()` in C, `KraitError` in Python.
- Python and Node objects from Krait: `std::py`, `std::node`.
