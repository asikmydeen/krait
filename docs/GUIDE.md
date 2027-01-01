# A guide to Saanru

Saanru is a small Rust-flavoured systems language with two backends (an
interpreter and a C code generator) and contracts you can actually check.
This guide walks through the language feature by feature; `SPEC.md` is the
precise reference.

Every complete program here is valid Saanru, and `tests/guide_check.py`
(part of the test suite) checks them. Run one with `saanru run file.snru`.

## Getting started

```sh
cargo build --release                 # build the compiler
./target/release/saanru run hello.snru    # run a program
./target/release/saanru build hello.snru -o hello   # compile it natively
```

```
$ saanru run hello.snru
hello, saanru
```



```saanru
fn main() {
    println("hello, saanru");
}
```

`main` is the entry point. Its integer return value, if any, becomes the
process exit status. It may also return a `Result`: an `Err` is printed to stderr
and the exit status is 1.

## Values and variables

```saanru
fn main() {
    let answer = 42;              // immutable
    let mut count = 0;            // mutable
    count = count + 1;
    let pi = 3.5;                 // float
    let ok = true;                // bool
    let name = "saanru";           // str: an immutable string literal
    println(answer);
    println(count);
    println(pi);
    println(ok);
    println(name);
}
```

Types: `i8..i64`, `u8..u64`, `f32`, `f64`, `bool`, `str`, `String` (heap),
`[T; N]` arrays, `Buffer<T>` heap arrays, structs, enums, references and
function values. Integers of different widths may be mixed in arithmetic, which
gives the type that holds both; anything narrower needs a cast with `as`.

```saanru
fn main() {
    let n = 7;
    println(n as f64 / 2.0);
    println((n as u8));
}
```

## Constants

```saanru
const MAX: i64 = 100;
const DOUBLE_MAX: i64 = MAX * 2;
const NAME: str = "saanru";
const PI: f64 = 3.14;

fn main() {
    println(MAX);
    println(DOUBLE_MAX);
    println(NAME);
    println(PI);
}
```

Top-level `const` declarations are compile-time constants of scalar type.
They
are visible across modules as `module::NAME`, can be used in contracts and are
known to the range analysis.

## Control flow

```saanru
fn main() {
    let mut i = 0;
    while i < 3 {
        if i == 1 {
            println("one");
        } else {
            println(i);
        }
        i = i + 1;
    }

    for j in 0..3 {          // j = 0, 1, 2
        println(j);
    }
    for j in 0..=2 {         // j = 0, 1, 2 (inclusive)
        println(j);
    }
    i += 1;                  // compound assignment: i = i + 1
    let a = [10, 20];
    for x in a {
        println(x);
    }

    match i {
        3 => {
            println("three");
        }
        _ => {
            println("other");
        }
    }
}
```

`break` and `continue` work in `while` and `for` loops, including from inside a
`match` arm. `for` is sugar for a
`while` loop, so it parallelizes and proves like one.

`if`, `match` and blocks can also be values. Each branch ends in an expression
without `;`, or leaves:

```saanru
fn main() {
    let n = 7;
    let size = if n > 5 { "big" } else { "small" };
    let mut total = 0;
    for i in 0..6 {
        total += match i { 0 => continue, 1 | 2 => 10, _ => { let k = i * i; k + 1 } };
    }
    println(size, total);
}
```

`if let` and `while let` match a pattern directly:

```saanru
mod std;
use std::result::Maybe;

fn positive(n: i64) -> Maybe<i64> {
    if n > 0 {
        return Maybe::Yes<i64>(n);
    }
    return Maybe::No<i64>();
}

fn main() {
    if let Maybe::Yes(v) = positive(5) {
        println(v);
    }
    let mut i = 2;
    while let Maybe::Yes(v) = positive(i) {
        println(v);
        i -= 1;
    }
}
```

A `while` loop can state invariants that the compiler proves by induction, so
contracts about loop results can be proved statically:

```saanru
fn sum_to(n: i64) -> i64
    requires { n >= 0 }
    ensures { result >= 0 }
{
    let mut i = 0;
    let mut total = 0;
    while i < n
        invariant { i >= 0 }
        invariant { total >= 0 }
    {
        total = total + i;
        i = i + 1;
    }
    return total;
}

fn main() {
    println(sum_to(5));
}
```

## Functions and contracts

```saanru
fn abs(x: i64) -> i64
    ensures { result >= 0 }
{
    if x < 0 {
        return -x;
    }
    return x;
}

fn div(a: i64, b: i64) -> i64
    requires { b != 0 }
{
    return a / b;
}

fn main() {
    println(abs(-3));
    println(div(10, 2));
}
```

- `requires` is checked when the function is called; `ensures` when it returns,
  with `result` bound to the return value.
- `saanru contracts file.snru` reports which clauses are proved at compile time
  and which are checked at run time. The range analysis proves things like
  `result >= 0` for `abs`; everything unproved is still enforced at run time.
- In a native build, `--no-check` removes the run-time checks (fast mode).

## Structs, enums and matching

```saanru
struct Point {
    x: f64,
    y: f64,
}

enum Shape {
    Dot,
    Line(i64),
    Rect(i64, i64),
}

fn area(s: Shape) -> i64 {
    match s {
        Shape::Dot => {
            return 0;
        }
        Shape::Line(n) => {
            return n;
        }
        Shape::Rect(w, h) => {
            return w * h;
        }
    }
}

fn main() {
    let p = Point { x: 1.0, y: 2.0 };
    println(p.x + p.y);
    println(area(Shape::Rect(3, 4)));
    println(Shape::Dot);
}
```

A pattern can also be a range, `1..=5`, or a name for the value: `n => ...`, `n @ 1..=5 => ...`.
It can look into structs, tuples and enums as deep as they go:

```saanru
struct Point { x: i64, y: i64 }
enum Shape { Dot(Point), Line(Point, Point) }

fn about(s: &Shape) -> str {
    match s {
        Shape::Dot(Point { x: 0, y: 0 }) => "the origin",
        Shape::Dot(_) => "a dot",
        Shape::Line(Point { x: a, .. }, Point { x: b, .. }) if a == b => "upright",
        Shape::Line(_, _) => "a line",
    }
}

fn main() {
    println(about(&Shape::Line(Point { x: 2, y: 0 }, Point { x: 2, y: 5 })));
    let Point { x, y } = Point { x: 3, y: 4 };    // a `let` takes them, too
    println(match (x, y) { (0, _) | (_, 0) => "on an axis", (a, b) if a == b => "diagonal", _ => "off" });
}
```

A guard, `Shape::Line(n) if n > 9 => ...`, lets the next arm have its turn where it is false.
Matching must be exhaustive: every variant without a guard, or a `_` arm. Structs, enums and
arrays print as `[1, 2, 3]`, `Point { x: 1.000000, y: 2.000000 }` and
`Shape::Line(5)`.

### Passing errors on

`std::result` has `Result<T, E>` (`Ok` or `Err`) and `Maybe<T>` (`Yes` or `No`).
`e?` gives the value inside, or returns the failure from the function at once:

```saanru
mod std;
use std::result::Result;

fn check_port(n: i64) -> Result<i64, String> {
    if n < 1 || n > 65535 {
        return Result::Err(f"bad port {n}");
    }
    Result::Ok(n)
}

fn span(from: i64, to: i64) -> Result<i64, String> {
    Result::Ok(check_port(to)? - check_port(from)?)
}

fn main() {
    match span(80, 70000) {
        Result::Ok(n) => println(n),
        Result::Err(e) => println(e),
    }
}
```

The function must return the same kind: a `Result` with the same error type, or a
`Maybe`. `main` can return a `Result` too, so `?` works there:

```saanru
mod std;
use std::result::Result;

fn load(n: i64) -> Result<i64, String> {
    if n > 0 { Result::Ok(n * 10) } else { Result::Err(str_from("nothing to load")) }
}

fn main() -> Result<(), String> {
    println(load(4)?);
    Result::Ok(())
}
```

## Ownership

Saanru has move semantics. A value of a non-`Copy` type (structs, enums,
arrays of non-`Copy`, `String`, `Buffer`, closures) moves when used:

```saanru
struct P { x: i64 }

fn main() {
    let a = P { x: 1 };
    let b = a;
    println(b.x);
    // println(a.x);   // error: use of moved value `a`
}
```

Primitives, `bool`, `str`, references and arrays of `Copy` elements copy.
Reading through a place (`a[i]`, `p.x`) does not move.

## References

```saanru
fn bump(n: &mut i64) {
    n = n + 1;
}

fn sum(a: &[i64; 3]) -> i64 {
    let mut s = 0;
    for i in 0..3 {
        s = s + a[i];
    }
    return s;
}

fn main() {
    let mut x = 10;
    bump(&mut x);
    println(x);
    let arr = [1, 2, 3];
    println(sum(&arr));

    let mut y = 1;
    {
        let mut r = &mut y;
        r = r + 41;
    }
    println(y);      // 42: the borrow ended with the scope
}
```

In a call, `&` also takes a value that is not in a variable:
`sum(&[1, 2, 3])`, `load(&Config { ... })`. `&mut` always needs a variable.

While a value is borrowed, it cannot be read, written or borrowed again. A
`&mut` borrow may not overlap another use of the same variable in one call.
Borrows end at the last use of the reference variable (NLL-style), so `y` is
usable again as soon as `r` is not used any more:

```saanru
fn main() {
    let mut y = 10;
    let s = &mut y;
    s = s + 5;
    println(s);      // 15
    println(y);      // 15: the borrow ended at s's last use
    y = y + 1;
    println(y);      // 16
}
```

Struct fields can hold references too, with the borrow lasting for the
enclosing scope:

```saanru
struct Acc {
    total: &mut i64,
}

impl Acc {
    fn add(&mut self, x: i64) {
        self.total = self.total + x;
    }
}

fn main() {
    let mut total = 0;
    {
        let mut acc = Acc { total: &mut total };
        acc.add(10);
        acc.add(5);
    }
    println(total);   // 15
}
```

## Tuples

Tuples group values of different types; fields are `.0`, `.1`, and `let (a, b) = ...` destructures:

```saanru
fn divmod(a: i64, b: i64) -> (i64, i64) {
    return (a / b, a % b);
}

fn main() {
    let (q, r) = divmod(17, 5);
    println(q);      // 3
    println(r);      // 2
    let t = (true, 2.5);
    println(t.0);
    println(t.1);
}
```

## Generics

```saanru
struct Pair<A, B> {
    first: A,
    second: B,
}

fn id<T>(x: T) -> T {
    return x;
}

fn main() {
    println(id<i64>(5));
    let p = Pair<i64, bool> { first: 1, second: true };
    println(p.second);
}
```

Type arguments may be left out where the arguments or the expected type settle
them: `id(5)`, `Pair { first: 1, second: true }`. Each use is
monomorphized, so there is no runtime cost and no dynamic dispatch.

A struct or enum can give defaults to its last type parameters:
`struct Pair<A, B = i64> { .. }`. Then `Pair<bool>` is a `Pair<bool, i64>`.

## Methods and traits

```saanru
struct Counter {
    value: i64,
}

impl Counter {
    fn new() -> Counter {
        return Counter { value: 0 };
    }
    fn bump(&mut self) {
        self.value = self.value + 1;
    }
    fn get(&self) -> i64 {
        return self.value;
    }
}

trait Show {
    fn show(&self) -> String;
}

impl Show for Counter {
    fn show(&self) -> String {
        return f"Counter({self.value})";
    }
}

fn describe<T: Show>(x: &T) -> String {
    return x.show();
}

fn main() {
    let mut c = Counter::new();
    c.bump();
    println(c.get());
    println(describe<Counter>(&c));
}
```

A `dyn Trait` holds any implementing type and dispatches at run time:

```saanru
trait Show {
    fn show(&self) -> String;
}

struct Label {
    text: String,
}

impl Show for Label {
    fn show(&self) -> String {
        return self.text;
    }
}

fn announce(x: dyn Show) -> String {
    return x.show();
}

fn main() {
    let d: dyn Show = Label { text: str_from("hello") };
    println(d.show());
    println(announce(d));
}
```

A reference to a trait object (`&dyn Trait`, `&mut dyn Trait`) lets a function
accept any implementer without taking ownership:

```saanru
trait Show {
    fn show(&self) -> String;
}

struct Label {
    text: String,
}

impl Show for Label {
    fn show(&self) -> String {
        return self.text;
    }
}

fn announce(x: &dyn Show) -> String {
    return x.show();
}

fn main() {
    let l = Label { text: str_from("hello") };
    println(announce(&l));
    println(l.show());
}
```

## Closures

```saanru
fn apply(f: fn(i64) -> i64, x: i64) -> i64 {
    return f(x);
}

fn main() {
    let base = 10;
    let add_base = |x: i64| -> i64 {
        return x + base;
    };
    println(add_base(5));
    println(apply(add_base, 1));
}
```

Closures capture by value at creation and are `Copy`. What a closure would write to a
number from outside is lost, so the compiler refuses it. Lend the variable instead, in a
block that ends the borrow:

```saanru
fn each(xs: &[i64; 3], f: fn(i64)) {
    for x in xs { f(x); }
}

fn main() {
    let mut total = 0;
    {
        let sum = &mut total;
        each(&[1, 2, 3], |x: i64| { sum += x; });
    }
    println(total);
}
```

The name of a function works as a value too:

```saanru
fn apply(f: fn(i64) -> i64, x: i64) -> i64 { f(x) }
fn double(x: i64) -> i64 { x * 2 }

fn main() {
    println(apply(double, 4));
}
```

So does a variant with a value in it: `read(path).map_err(Error::Io)`.

Function values can take references, so large values need no copy:

```saanru
struct Config { name: String, limit: i64 }

fn check(c: &Config, rule: fn(&Config) -> bool) -> bool { rule(c) }
fn named(c: &Config) -> bool { str_len(c.name) > 0 }

fn main() {
    let mut c = Config { name: str_from("web"), limit: 5 };
    let raise = |c: &mut Config| { c.limit += 1; };
    raise(&mut c);
    println(check(&c, named), check(&c, |c: &Config| -> bool { c.limit > 5 }));
}
```

## Strings

`str` is a borrowed literal; `String` is an owned heap string.

```saanru
fn main() {
    let mut s = str_new();
    str_push(s, "hello");
    str_push(s, ", world");
    println(s);
    println(str_len(s));
    println(str_find(s, "world"));
    println(str_upper(s));
    println(str_slice(s, 0, 5));
    println(int_to_str(42));
    let (a, b) = (1, 2);
    println(f"{a} + {b} = {a + b}");                   // the text of any value
    println(f"[{a:>4}] [{a:04}] [{2.5:.2}] [{"x":^5}]");  // [   1] [0001] [2.50] [  x  ]
    s += "!";                                         // the same as `str_push(s, "!");`
    println(s + " " + s);                             // a new text
    let x = str_parse_float("2.5e-3");
    println(float_to_str(x, 4), float_shortest(x));    // 0.0025 0.0025
}
```

A `String` can be passed where a `str` is expected.

## Modules and packages

```saanru
// main.snru   (guide: fragment - needs math.snru next to it)
mod math;
use math::square;

fn main() {
    println(square(5));
    println(math::cube(3));
}
```

```saanru
// math.snru   (guide: fragment)
fn square(n: i64) -> i64 {
    return n * n;
}
fn cube(n: i64) -> i64 {
    return n * square(n);
}
```

`mod name;` loads `name.snru` or `name/mod.snru`; items are namespaced and `use`
imports them. A package has a `saanru.toml`:

```toml
[package]
name = "demo"
version = "0.1.0"
entry = "src/main.snru"

[dependencies]
libx = "../libx"

[link]
libs = "sqlite3 m"
sources = ["interop/shop.c"]
```

`saanru new demo` scaffolds one. With a manifest you can run `saanru run` with no
file argument.

## The standard library

`mod std;` brings in `std/`:

| Module | Contents |
|---|---|
| `std::vec` | `Vec<T>`: `Vec::new()` or `empty<T>()`, `new<T>(cap, seed)` and methods `len`, `capacity`, `is_empty`, `get`, `set`, `push`, `pop`, `remove`, `first`, `last`, `clear`, `extend`, `insert`, `swap`, `reverse`, `contains`, `index_of`, `position`, `find`, `any`, `all`, `sort`, `sort_by`, `sort_by_key`, `retain`, `dedup`, `each`, `map`, `filter`, `fold`; on `Vec<i64>`: `min`, `max`, `sum`; on `Vec<String>`: `join` |
| `std::str` | `String` methods: len, char_at, index_of, to_upper, to_lower, to_int, try_to_int, to_float, try_to_float, split, replace, starts_with, ends_with, repeat, pad_left, lines |
| `std::map` | `Map<K, V>`: `Map::new()` and methods insert, get, get_or, try_get, contains, remove, len, find, key_at, value_at, keys, values |
| `std::set` | `Set<T>`: `Set::new()` and methods insert, contains, remove, len, key_at |
| `std::result` | `Maybe<T>`, `Result<T, E>`, is_yes, is_ok |
| `std::json` | flat-object JSON: escape, quote, object, parse (returns a JsonObject) |
| `std::py` | run Python code in a child process: run, run_with_input, run_file |
| `std::node` | run Node.js code in a child process: run, run_with_input, run_file |
| `std::path` | join, basename, dirname, extension |
| `std::hash` | `sha256(text)`, `sha256_bytes(&bytes)` |
| `std::io` | `Reader`: `open`, `stdin` or `text`, and methods line, chunk |
| `std::fs` | read_lines, write_lines, read_dir, read, replace, copy, rename, create_dirs, modified, watch |
| `std::dirs` | data, cache, config, music, downloads |
| `std::settings` | `open` gives a `Settings`: get, set and the same for other types, save |

```saanru
mod std;

fn main() {
    let mut v = std::vec::empty();      // `push` says what it holds
    v.push(10);
    v.push(20);
    v[1] = 99;
    println(len(v));
    println(v[0] + v[1]);
    for x in v {
        println(x);
    }

    let parts = str_from("a,b,c").split(",");
    println(parts.len());
    let mut m = std::map::new();
    m.insert("k", m.get("k") + 1);
    println(m.len(), m.get("k"));
    let mut names = std::map::new();    // from `i64` to `String`
    names.insert(7, str_from("seven"));
    println(names.get(7), names.get_or(8, str_from("none")));
}
```

## IO

A `Reader` goes through a file or stdin one line after the other. It has only that line in memory, so the
file can have any size:

```saanru
mod std;
use std::io::Reader;
use std::result::{Maybe, Result};

fn main() -> Result<(), String> {
    let input = if arg_count() > 1 { Reader::open(arg(1))? } else { Reader::stdin() };
    let mut blank = 0;
    while let Maybe::Yes(line) = input.line()? {
        if line == "" { blank += 1; }
    }
    println("blank lines:", blank);
    Result::Ok(())
}
```

`line()` has three results. A line is `Maybe::Yes`, also a blank one, the end is `Maybe::No`, and what
cannot be read is an `Err`, which the `?` hands on. For lines that may be too long for the memory there is
`chunk(most)`, which gives the next bytes ([STDLIB.md](STDLIB.md#stdio)).

`file_read` has the whole text at once, for programs that need all of it:

```saanru
fn main() {
    println(arg_count());
    let path = arg(1);
    if file_exists(path) {
        let text = file_read(path);
        println(str_len(text));
        file_write("/tmp/copy.txt", text);
        file_append("/tmp/copy.txt", str_from("\n"));
        println(list_dir("/tmp"));
    }
    print("name? ");
    println("hello", read_line());
    println(env("HOME"));
    println(exec("echo hi"));
}
```

## Calling C

```saanru
extern fn atan2(y: f64, x: f64) -> f64;

extern struct Timespec {
    tv_sec: i64,
    tv_nsec: i64,
}

extern fn clock_gettime(clk: i32, ts: &mut Timespec) -> i32;

fn main() {
    println(atan2(1.0, 1.0));
    let mut ts = Timespec { tv_sec: 0, tv_nsec: 0 };
    println(clock_gettime(0, &mut ts));
    println(ts.tv_sec > 0);
}
```

`saanru bind sqlite3.h --out sqlite3.snru` writes the declarations for a C header, with the
structs and callbacks they need ([FFI.md](FFI.md)).

Link libraries with `--link m` or `[link] libs` in the manifest, which can also have source files and frameworks
([FFI.md](FFI.md#linking-libraries)). `CStr` and
`Ptr` cross the boundary; C can call back into Saanru closures. See
`tests/native/` for sqlite3 examples (native only - the interpreter has no real
pointers).

## Threads

```saanru
fn fill(b: &mut Buffer<i64>, index: i64, value: i64) {
    buffer_set(b, index, value);
}

fn main() {
    let t = spawn(|| {
        println("from the thread");
    });
    join(t);
    println("from main");
}
```

`spawn(f: fn()) -> Thread` runs a zero-argument closure on another thread and
`join(t)` waits for it. In a program with tasks, `t.await` waits too, and lets the other
tasks go on. The interpreter runs the closure immediately (it is
single-threaded), so only programs that join before observing results behave
the same on both backends. There are no data races: what a thread writes is its
own, and nobody writes what is lent to it with `&` ([SPEC.md](SPEC.md), "Concurrency").

## Tasks

A program that waits for several things at once uses tasks. `async` starts one, and `.await` waits for
its value:

```saanru
mod std;

async fn load(name: String, ms: i64) -> String {
    sleep_ms(ms);                      // or a request, see WEB.md
    format("{} loaded", [name])
}

fn main() {
    let begun = monotonic_ms();
    let users = load(str_from("users"), 50);
    let orders = load(str_from("orders"), 40);
    println(users.await);
    println(orders.await);
    println(monotonic_ms() - begun < 85);
}
```

```text
users loaded
orders loaded
true
```

Tasks take turns on one thread: while one waits, the others go on. Between two waits nothing else of that
thread runs, so what they share needs no locks. Any function can wait, also one without `async`. Work
that computes is for `spawn`, or for `std::task::on_thread` if a task waits for its value. Channels, ports between threads, time
limits and errors in tasks are in [STDLIB.md](STDLIB.md#stdtask).

## Python, JavaScript and Rust

The packages of Python and npm are used like modules, and so are crates of Rust. Functions in these languages can be
in the program itself:

```saanru
mod std;
use std::result::Result;
use python::statistics;
use node::url;

extern python fn share(part: i64, all: i64) -> String {
    return f"{part / all:.1%}"
}

extern rust fn initials(name: str) -> String {
    name.split(' ').filter_map(|part| part.chars().next()).collect()
}

fn main() -> Result<(), String> {
    println(statistics.median([3, 1, 2]), share(1, 8), initials("Ada Lovelace"));
    let u = url.URL.new("https://saanru.example/docs?page=2");
    let page: String = u.searchParams.get("page");
    println(page, u.hostname);
    let n: i64 = python::int("12a")?;      // an exception is an `Err`
    println(n);
    Result::Ok(())
}
```

```text
2 12.5% AL
2 saanru.example
error: ValueError: invalid literal for int() with base 10: '12a'
```

`saanru install pypi numpy`, `saanru install npm lodash` and `saanru install rust regex` add packages to a project, for
`use python::numpy;`, `use npm::lodash;` and `use rust::regex::Regex;`. [INTEROP.md](INTEROP.md) has the conversions, functions as callbacks, arrays without a copy and what a
call costs.

## Backends and errors

- `saanru run` compiles the program once and reuses the binary; `--interp` uses
  the interpreter (the reference semantics), as does a machine without a C
  compiler.
- `saanru build` emits C11 and compiles it with `cc` (`--target`, `--opt-level`,
  `--native`, `--lto`, `--memoize`, `--parallel` are available).
- `saanru check --json` prints machine-readable diagnostics; runtime errors and
  compile errors carry stable codes such as `E_MOVED_VALUE` or
  `E_RUNTIME_BOUNDS`.
- `saanru doc` renders Markdown from `///` item comments and `//!` module
  comments.
- `saanru fmt` formats, `saanru check --watch` re-checks on change,
  `saanru lsp` speaks the Language Server Protocol, and `saanru test` runs every
  zero-argument function named `test_*` (a test passes when it returns `true`
  or `()`, or fails with a runtime error such as a failed `assert`).

## Where to go next

- [SPEC.md](SPEC.md) - the precise language reference.
- [STDLIB.md](STDLIB.md) - every standard library function and builtin.
- [CLI.md](CLI.md) - every command, flag, environment variable and exit code.
- [FFI.md](FFI.md) - using existing C libraries, callbacks, `saanru bind`.
- [INTEROP.md](INTEROP.md) - packages of Python, npm and Rust in a program, and Saanru in other languages.
- [WEB.md](WEB.md) - web servers and clients, HTTPS and WebSockets.
- [PERFORMANCE.md](PERFORMANCE.md) - how Saanru is fast and the benchmark numbers.
- [SEMANTICS.md](SEMANTICS.md) - evaluation, traps, analyses and soundness notes.
- [DEVELOPING.md](DEVELOPING.md) - compiler architecture and how to extend it.
- [THESIS.md](THESIS.md) - how Saanru compares with Rattle, with measured numbers.
- [TRUST.md](TRUST.md) - what is trusted, and the known holes.
- [ROADMAP.md](ROADMAP.md) - what is done and what is planned.

## Examples

Runnable programs live in `examples/`:

```sh
saanru run examples/hello.snru
saanru run examples/fib.snru
saanru run examples/closures.snru
saanru run examples/json.snru
saanru run examples/threads.snru
saanru run examples/wordfreq.snru examples/sample.txt
```
