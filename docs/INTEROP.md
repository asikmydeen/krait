# Interop: using other languages from Saanru

A program can use the packages of Python, Node.js and Rust, and any library with a C
interface, in its own process. It can also be a library for other languages.

| Language | How | More |
|---|---|---|
| Python | `use python::numpy as np;`, `extern python fn` | [below](#python-and-javascript) |
| JavaScript | `use npm::lodash;`, `use node::fs;`, `extern js fn` | [below](#python-and-javascript) |
| Rust | `use rust::regex::Regex;`, `extern rust fn` | [below](#rust) |
| C, and what has a C interface: C++, Zig, Swift, Go | `extern fn`; `[link]` with libraries, frameworks and source files, or `--link` | [FFI.md](FFI.md) |
| any program | `exec`, `std::py::run`, `std::node::run` | [below](#other-processes) |

In one program, after `saanru install rust regex`:

```saanru
mod std;
use node::path;
use python::statistics;
use rust::regex::Regex;
use std::result::Result;
use std::vec::Vec;

fn main() -> Result<(), String> {
    let mut counts: Vec<f64> = Vec::new();
    for found in Regex::new(r"\d+")?.find_iter("3 pears, 10 figs, 5 plums") {      // Rust
        counts.push(found.as_str().to_float());
    }
    let mean: f64 = statistics.mean(&counts);                                      // Python
    println(mean, path.join("fruit", "mean.txt"));                                 // JavaScript
    Result::Ok(())
}
```

```text
6.000000 fruit/mean.txt
```

All but the last row need native code, which `saanru run`, `saanru build` and `saanru test` give.
The interpreter (`saanru run --interp`) stops with an error at the first such call.

## Python and JavaScript

```saanru
mod std;
use std::vec::Vec;
use python::numpy as np;

fn main() {
    let mut samples: Vec<f64> = Vec::new();
    for i in 0..5 { samples.push((i * i) as f64); }

    let mean: f64 = np.mean(&samples);         // the memory of `samples`, without a copy
    println("mean", mean);

    let a = np.asarray(&samples);              // an object of Python
    let b = a[a > 3.0] * 10;
    println(b, b.shape, len(b));

    let back: Vec<f64> = b;                    // and back, with a check
    println(back[0], back.len());
}
```

```text
mean 6.000000
[ 40.  90. 160.] (3,) 3
40.000000 3
```

```saanru
mod std;
use std::vec::Vec;
use npm::lodash as _;
use node::path;

fn main() {
    let name: String = _.camelCase("hello from saanru");
    println(name);
    let groups = _.groupBy([1, 2, 3, 4], |n: i64| -> String {
        str_from(if n % 2 == 0 { "even" } else { "odd" })
    });
    println(groups, groups.even.length);
    let evens: Vec<i64> = groups.even;
    println(evens.len(), path.join("a", "..", "b"));
}
```

```text
helloFromSaanru
{ odd: [ 1, 3 ], even: [ 2, 4 ] } 2
2 b
```

The modules that come with Python and Node.js are there without anything else. For other packages,
make a project and install them in it:

```sh
saanru new demo
cd demo
saanru install pypi numpy
saanru install npm lodash
saanru run                      # src/main.snru
```

`saanru install pypi` and `saanru install npm` alone get again what the project has listed, on another
machine for example.

| Source | Commit these files | Where the packages are |
|---|---|---|
| PyPI | `interop/python/requirements.txt`, and wheels of your own that it names | `.saanru/python`, a virtual environment that pip fills |
| npm | `interop/npm/package.json` and `package-lock.json` | `interop/npm/node_modules` |

git ignores the packages themselves: `saanru install` writes a `.gitignore` next to them where there is none.
pip writes no lock. For the same versions everywhere, pin them all: `saanru install pypi 'numpy==2.3.5'`.
pip and npm can run code of the packages while they install them, with your permissions.

### Modules and names

| In the program | Meaning |
|---|---|
| `use python::numpy as np;` | a module of Python; `np.mean(..)` and `np::mean(..)` are the same |
| `use python::os::path::join;` | a name in a module |
| `python::len(x)`, `python::math::pi` | without a `use`; what is no module is a builtin function of Python |
| `use python::builtins as py;` | all builtin functions, as `py.dict(a = 1)` |
| `use npm::lodash;`, `use npm::"@scope/name";`, `use npm::"lodash/fp" as fp;` | a package of npm, also one of ES modules |
| `use node::fs;` | a module that comes with Node.js |
| `js::Math.max(1, 2)`, `js::JSON`, `js::undefined` | what every JavaScript program has |

A module is loaded when the program first uses it, so a missing one is a run-time error there. Python
modules next to the `.snru` file are found as well.

### Objects

What Python gives has the type `Py`, and what JavaScript gives the type `Js`. They work like values of
Saanru, and what they do is up to their language:

```saanru
use python::builtins as py;

fn main() {
    let d = py.dict(name = "Ann", scores = [3, 5]);     // names of arguments with `=`
    d["scores"].append(8);
    d["best"] = python::max(d["scores"]);
    for key in d { print(key, ""); }
    println(len(d), d["best"] + 1, d.get("other") == ());
    if d["scores"] { println(d["scores"][py.slice(0, 2)]); }

    let when = js::Date.new(0);                          // `new Date(0)`
    println(when.toISOString(), when.getTime() == 0);
}
```

```text
name scores best 3 9 True
[3, 5]
1970-01-01T00:00:00.000Z true
```

- Calls, methods, fields, `x[key]`, `+ - * / %`, comparisons, `& | ^ << >>`, `-x`, `!x`, `for`, `len`,
  `println`, `if` and `while` work, with a value of Saanru on either side of an operator.
- Fields and items can be set, and changed with `+=`.
- `==` is `==` in Python and `===` in JavaScript. `None` and `undefined` are `()`.
- Copies of an object are the same object. It is given back when the last copy goes.
- Named arguments come last. JavaScript has none, so they become one object at the end:
  `util.inspect(x, compact = true)`.
- There is no `with`, `**`, `//`, `is`, `typeof` or `[a:b]`. Call `__enter__`, `py.pow`, `py.slice`, or
  write a [function in that language](#functions-in-python-and-javascript).

### What becomes what

An object becomes a value of Saanru where a type asks for one: `let n: i64 = x;`, `x as i64`, an argument
or a result. Values of Saanru become objects when they are passed.

| Saanru | Python | JavaScript |
|---|---|---|
| `i8` to `u64` | `int` | `number`, and `bigint` past 2^53 |
| `f32`, `f64` | `float`; an `int` is taken too | `number` |
| `bool` | `bool` | `boolean` |
| `str`, `String` | `str`; `bytes` are taken too | `string`; a `Uint8Array` is taken too |
| `()` | `None` | `undefined` |
| `Maybe<T>` | the value or `None` | the value or `undefined`; `null` is taken too |
| `Vec<T>`, `[T; N]` | `list`; anything that `for` can go through is taken | `Array`; the same |
| `Vec` of numbers | the same, and arrays of numbers such as those of numpy | the same, and typed arrays |
| `Map<K, V>` | `dict` | an object when the keys are text, else a `Map` |
| `Set<T>` | `set` | `Set` |
| `(A, B)` | `tuple` | `Array` |
| `struct` | `dict` with its fields; an object with these attributes is taken too | an object |
| `enum` whose variants have no values | the name of the variant, a `str` | the name, a `string` |
| `fn(A) -> B` | a function | a function |

Nothing is guessed. A `float` is no `i64`, `410` is no `u8`, a list of three is no `(A, B)`. What does not
fit is an error that says where:

```saanru
mod std;
use std::result::Result;
use python::json;

struct User { name: String, age: u8 }

fn user(text: str) -> Result<User, String> {
    let u: User = json.loads(text)?;
    Result::Ok(u)
}

fn main() {
    for text in ["{\"name\": \"Ann\", \"age\": 41}", "{\"name\": \"Ann\", \"age\": 410}", "{\"name\""] {
        match user(text) {
            Result::Ok(u) => println(u.name, u.age),
            Result::Err(e) => println("error:", e),
        }
    }
}
```

```text
Ann 41
error: expected u8, found 410 at .age
error: json.decoder.JSONDecodeError: Expecting ':' delimiter: line 1 column 8 (char 7)
```

A `Buffer`, an `enum` with values in its variants, a `dyn` and an `extern type` have no counterpart. A `Py`
is none for JavaScript, and a `Js` none for Python: give the value a type of Saanru in between.

### Errors

`?` after an operation, or a `Result<T, String>` as its type, catches the exception. The text has its type
and its message. In a chain such as `o.first[1].second(2)?` the first operation that fails is the last
one that happens.

Without either, an exception is a run-time error. It prints the traceback and ends the program with status
2, or reaches the next [`std::task::attempt`](STDLIB.md#stdtask):

```text
Traceback (most recent call last):
  File "check.snru", line 6, in check
    raise ValueError(f"{x} is too much")
ValueError: 3 is too much
runtime error[E_RUNTIME_PYTHON] (python) in `check`: ValueError: 3 is too much
  --> check.snru:4:15
```

The code for JavaScript is `E_RUNTIME_JAVASCRIPT`. `sys.exit(2)` and `process.exit(2)` end the program with
that status.

### Functions in Python and JavaScript

```saanru
mod std;
use std::vec::Vec;

struct Point { x: f64, y: f64 }

extern python {
    import statistics

    def rounded(x):
        return round(x, 2)
}

extern python fn spread(xs: &Vec<f64>) -> f64 {
    return rounded(statistics.pstdev(xs))
}

extern python fn hypot(x: f64, y: f64) -> f64 = math.hypot;

impl Point {
    extern python fn moved(&self, by: f64) -> Point {
        return {"x": self["x"] + by, "y": self["y"]}
    }
}

extern js fn words(text: str) -> Vec<String> {
    return text.split(/\s+/).filter(w => w);
}

fn main() {
    let mut xs: Vec<f64> = Vec::new();
    for x in [1.0, 2.0, 4.0] { xs.push(x); }
    println(spread(&xs), hypot(3.0, 4.0));
    println(Point { x: 1.0, y: 2.0 }.moved(0.5).x);
    println(words(" to be  or not ").len());
}
```

```text
1.250000 5.000000
1.500000
4
```

- The code between the braces is of that language, and ends at the `}` that closes it. Errors in it name
  the lines of the `.snru` file.
- `extern python { .. }` and `extern js { .. }` have what the functions of the file share: imports, constants,
  helpers and classes. They run once, when the first of these functions is called. A `use` of the file is not visible in there. JavaScript gets modules with `require`.
- `= math.hypot;` names a function that is there already, and gives it types.
- The checker takes the declared types for granted, and the call checks them.
- They can have `requires` and `ensures`, which are checked when the program runs.
- A name that means something else there, such as `class`, cannot be the name of a parameter.
- They have no type parameters, and cannot return a reference.

### Functions of Saanru for them

A closure or the name of a function can be passed, stored and called there:

```saanru
mod std;
use std::result::Result;
use python::functools;

extern python fn total(prices: Py, tax: fn(f64) -> Result<f64, String>) -> f64 {
    return sum(tax(p) for p in prices)
}

fn main() {
    println(functools.reduce(|a: i64, b: i64| -> i64 { a * b }, [1, 2, 3, 4]));
    let tax = |x: f64| -> Result<f64, String> {
        if x < 0.0 { return Result::Err(str_from("a price is below 0")); }
        Result::Ok(x * 1.5)
    };
    println(total([1.0, 2.0], tax));
    let bad: Result<Py, String> = python::map(tax, [-1.0]).__next__();
    match bad { Result::Ok(x) => println(x), Result::Err(e) => println("error:", e) }
}
```

```text
24
4.500000
error: RuntimeError: a price is below 0
```

- An `Err` is raised there as an exception, which `except` and `catch` can handle.
- A run-time error, such as an index that is out of bounds, ends the program. With `std::task::attempt` around
  the call it runs `finally` in the other language first, and arrives at the `attempt` even if something caught it.
  When JavaScript calls the function later, from a timer or after an `await`, the error is only the exception there.
- The other language can keep the function, and what it captured stays as long. So it cannot capture a
  reference to a local variable.
- Python can call it only on the thread that made it.

### Waiting

`x.await` waits for a coroutine or a Promise, and other [tasks](STDLIB.md#stdtask) go on meanwhile.

```saanru
mod std;
use std::result::Result;
use python::asyncio;

extern python { import asyncio }

extern python async fn nap(ms: i64, name: str) -> String {
    await asyncio.sleep(ms / 1000)
    return name
}

extern js async fn later(ms: i64, name: str) -> String {
    return new Promise(done => setTimeout(() => done(name), ms));
}

fn main() -> Result<(), String> {
    let begun = monotonic_ms();
    let a = nap(100, "Python");
    let b = later(100, "JavaScript");
    let c = async { sleep_ms(100); "Saanru" };
    println(a.await, b.await, c.await);
    println(monotonic_ms() - begun < 200);

    let slow: Result<i64, String> = asyncio.wait_for(asyncio.sleep(10), timeout = 0.01).await;
    match slow { Result::Ok(n) => println(n), Result::Err(e) => println("error:", e) }
    Result::Ok(())
}
```

```text
Python JavaScript Saanru
true
error: TimeoutError
```

- A call of an `extern python async fn` or `extern js async fn` is a task that has begun. Other calls give the
  coroutine or the Promise itself, and a coroutine begins with its `.await`.
- Coroutines run in one event loop of asyncio, on a thread of its own. JavaScript runs in the event loop of
  Node.js, which takes turns with the tasks.
- A call without `.await` keeps all tasks waiting until it returns.
- A function of Saanru that waits gives JavaScript a Promise. In Python the call waits, and other tasks go
  on. In a program that also uses JavaScript that is an error.
- Node.js keeps the program until its timers and connections are done, also after the end of `main`, as it
  does with every script.

### Numbers without a copy

| Passed | Python gets | JavaScript gets |
|---|---|---|
| `&v` of a `Vec` of numbers | a read-only `memoryview` of the numbers, which numpy and others use in place | a copy, a typed array |
| `&mut v` | one that can write to them | a typed array of the numbers themselves |
| `v` | a new `list` | a new `Array` |

`v` alone copies the numbers even when `v` is a reference already, such as a parameter `v: &Vec<f64>`. Write
`np.mean(&v)` there too.

An object that keeps such a view has the memory as long as it needs it. It no longer shares the numbers
once the `Vec` has moved to a larger backing allocation. The view's length is fixed when it is created.

When several JavaScript calls should use the same typed array, create it once. Creating a fresh
view over a large vector on every call increases Node's external-memory accounting and can trigger
frequent garbage collection. Each call to `std::node::view` gives a new JavaScript object, as does each
direct `&mut v` argument. Passing the returned `Js` again preserves its identity.

```saanru
mod std;
use std::vec::Vec;

fn main() {
    let mut values: Vec<f64> = Vec::new();
    values.push(2.0);
    values.push(4.0);
    let samples = std::node::view(&mut values);
    samples.reverse();
    samples.fill(3.5, 0, 1);
    println(values[0], values[1]);     // 3.500000 2.000000
}
```

Arrays of numpy and typed arrays that become a `Vec` are copied, and their numbers are converted and checked.

### Threads

Every thread of the program can use Python. An object stays on the thread that made it, and Python itself runs
one thread at a time, unless a library such as numpy lets others go on. JavaScript is only for the thread
that `main` runs on.

### What a call costs

Nanoseconds for one operation, the best of five rounds of 250,000 or a million on an Apple M5 Pro with
macOS 27.3, Python 3.12.14 and Node.js 24.22.2, December 2026. A loop of Krait made the calls in these measurements.

| Operation | Python | JavaScript |
|---|---|---|
| call `f(i64, i64) -> i64` | 50 | 78 |
| call `f(str) -> i64` | 48 | 82 |
| call `f(Point) -> Point`, a struct of two floats | 68 | 296 |
| method, `c.add(1)` | 43 | 81 |
| field, `let x: i64 = c.n;` | 14 | 81 |
| `a + 4` | 14 | 78 |
| the other language calls a closure of Saanru | 22 | 92 |
| each number of a `Vec<f64>` that becomes a list | 10 | 12 |
| lend a `Vec<f64>` with 1,000 numbers | 128 | 328 |
| lend one with 1,000,000 numbers | 132 | 36,800 |

The rows for lending are `np.asarray(&v)`, and a function that takes `&mut Vec<f64>`. For JavaScript the
collector of Node.js counts the memory that is lent, and runs more often when it is much.

```sh
saanru run benchmarks/foreign/python.snru
saanru run benchmarks/foreign/javascript.snru
SAANRU_PYTHON=.saanru/python/bin/python saanru run benchmarks/foreign/numpy.snru
```

So do the loops over many small things on one side, and pass what is large at once.

### Which Python and Node.js

A build needs `python3` or `node`, and no development files or libraries for them.

| | Python | Node.js |
|---|---|---|
| Version | CPython 3.9 or newer, with a shared library | 20.12 or newer |
| Used | `SAANRU_PYTHON`, else `.saanru/python` of the project, else `python3` on `PATH` | `SAANRU_NODE`, else `node` on `PATH` |
| When the program runs | the library of that Python, or the one in `SAANRU_LIBPYTHON`; it is opened at the first use | that `node`, or the one in `SAANRU_NODE`, or the one on `PATH` |

- To choose Python when creating the project environment, run `SAANRU_PYTHON=/path/to/python saanru install pypi PACKAGE`. Later installs reuse that environment. Leave `SAANRU_PYTHON` unset when building to use the project's packages.
- Homebrew, python.org and uv have Pythons with the shared library. On Debian and Ubuntu it is in a package
  such as `libpython3.13`.
- A program that uses JavaScript is loaded by `node`: what you start runs `node`, which has the program as an
  addon. It appears as `node` in lists of processes, and cannot be a library (`--lib`).
- The program remembers where the packages are. After the project has moved, or for another machine, run
  `saanru install` and build again there. `node_modules` and `.saanru/python` cannot be put into the program.
- `saanru audit` reports the effects `python` and `javascript`, and `--allow-effects` can refuse them. What the
  other language does is not looked at. The same goes for proofs: they are about the Saanru side of a call.

### `std::py::call` and `std::node::call`

For names that are only known when the program runs, there are two functions that take the arguments as a JSON
array and give the result as JSON:

```saanru
mod std;
use std::result::Result;

fn main() -> Result<(), String> {
    println(std::py::call("math", "gcd", "[12, 18]")?);
    println(std::node::call("node:path", "join", "[\"a\", \"b\"]")?);
    Result::Ok(())
}
```

```text
6
"a/b"
```

The second argument can have dots, such as `Class.method`. An empty one calls the module itself. A coroutine or a
Promise is awaited. `Err` has the exception, and what is no JSON is an error as well.

### Other processes

`std::py::run(code)` and `std::node::run(code)` start `python3` or `node` from `PATH`, and give what it printed.
They work in the interpreter too, and take some ten milliseconds for each call.

```saanru
mod std;

fn main() {
    print(std::py::run("print(6 * 7)"));
    print(std::node::run_with_input("process.stdin.on('data', d => console.log(String(d).length))", "hello"));
}
```

```text
42
5
```

There are `run_file(path)` and `shell_quote(text)` as well.

### Not covered

- Subclasses in Saanru of a class of Python or JavaScript. Write them in an `extern python` block.
- Type stubs: `saanru check` does not know which names a module has, or their types.
- PyPy, and the builds of Python without the global lock. Deno and Bun.
- One file with the program, its Python and its packages.
- Windows.

## Rust

Crates of crates.io are used like modules, and a program can have functions of its own in Rust.
Rust is compiled into the program: a call costs as little as one of Saanru, and nothing has to be
there when the program runs.

### Crates

```sh
saanru new demo
cd demo
saanru install rust regex
saanru install rust serde_json
saanru install rust reqwest --features json      # with features of the crate
```

```saanru
mod std;
use rust::regex::Regex;
use std::result::Result;

fn main() -> Result<(), String> {
    let dates = Regex::new(r"(\d{4})-(\d\d)-(\d\d)")?;
    let text = "Founded on 2024-02-29, closed on 2025-12-31.";
    for m in dates.find_iter(text) {
        println(m.start(), m.as_str());
    }
    println(dates.replace_all(text, "$3.$2.$1"));
    Result::Ok(())
}
```

```text
11 2024-02-29
33 2025-12-31
Founded on 29.02.2024, closed on 31.12.2025.
```

`saanru install rust` reads the documentation of a crate, and writes a module of Saanru for it: its
functions, types, methods and constants with the types they have here, and with their comments. The
file is `.saanru/rust/regex/mod.snru`. It is the place to look up a signature, and at its end is what
has no counterpart, with the reason.

| In Rust | In Saanru |
|---|---|
| `&str`, `String`, `impl AsRef<str>`, `impl Into<String>`, `&Path`, `char` | `str` as a parameter, `String` as a result |
| `i8` to `u64`, `f32`, `f64`, `bool` | the same |
| `usize`, `isize`, `i128`, `u128` | `i64`; a number that does not fit is a run-time error |
| `Option<T>` | `Maybe<T>` |
| `Result<T, E>` | `Result<T, String>`: what the error says, and what led to it |
| `Vec<T>`, `&[T]`, `VecDeque<T>`, and iterators | `Vec<T>`, or `&Vec<T>` as a parameter |
| `HashMap`, `BTreeMap`; `HashSet`, `BTreeSet` | `Map`; `Set` |
| `&[u8]`, `Bytes` | `&Vec<u8>`; a text is lent as its bytes without a copy |
| `Duration` | `f64`, in seconds |
| `impl Read` | a `str` with all of the input |
| `impl Write`, `&mut Vec<u8>` | nothing; the function returns the `Vec<u8>` that was written |
| `impl Fn(A) -> B`, `FnMut`, `FnOnce` | `fn(A) -> B` |
| a struct with public fields alone, an enum with values that cross | a struct, an enum |
| any other type | a type that only Rust looks into, with its methods |
| `fn f<T: Serialize>(x: &T)` | `fn f<T>(x: &T)`; rustc says whether a type fits |
| `async fn` | a function that [waits](#waiting) |

- A `&mut self -> &mut Self` method gives the same value again, so that calls can be chained.
- A function that finds things by a text or by a number is there twice, as `get(key: str)` and
  `get_at(i: i64)`.
- When rustc refuses a function of a module, the module leaves it out. What is there compiles, but
  for functions with type parameters: those are compiled where they are used.
- Types of other crates that a crate shows are in its module, such as `rust::reqwest::Url`.

With [serde](https://serde.rs), structs and enums of Saanru are read and written as those of Rust are:

```saanru
mod std;
use rust::serde_json;
use std::result::Result;
use std::vec::Vec;

struct Track { title: String, seconds: i64, tags: Vec<String> }

fn main() -> Result<(), String> {
    let t: Track = serde_json::from_str("{\"title\": \"Blue\", \"seconds\": 185, \"tags\": [\"slow\"]}")?;
    println(t.title, t.seconds, t.tags[0]);
    println(serde_json::to_string(&t)?);
    Result::Ok(())
}
```

```text
Blue 185 slow
{"title":"Blue","seconds":185,"tags":["slow"]}
```

This needs `saanru install rust serde` too, which turns on the feature `derive`.

### Functions in Rust

What a module lacks, or what is simpler to say in Rust, goes into the program itself. This needs
`rustc`, and a project only when it uses crates.

```saanru
mod std;
use std::result::{Maybe, Result};
use std::vec::Vec;

extern rust {
    use std::collections::BTreeMap;
}

extern rust type Index = BTreeMap<String, Vec<i64>>;

impl Index {
    extern rust fn new() -> Index { BTreeMap::new() }
    extern rust fn add(&mut self, word: str, line: i64) { self.entry(word.to_string()).or_default().push(line); }
    extern rust fn lines(&self, word: str) -> Maybe<Vec<i64>> { self.get(word).cloned() }
    extern rust fn each(&self, f: fn(str, i64)) { for (word, lines) in self { f(word, lines.len() as i64) } }
}

struct Span { from: i64, to: i64 }

extern rust fn parse(text: str) -> Result<Span, String> {
    let (a, b) = text.split_once("..").ok_or("no `..` in it")?;
    Ok(Span { from: a.trim().parse()?, to: b.trim().parse()? })
}

fn main() {
    let mut index = Index::new();
    index.add("tea", 3);
    index.add("tea", 8);
    index.add("milk", 5);
    println(index.lines("tea").unwrap().len(), index.lines("salt").is_no());
    index.each(|word: str, n: i64| { println(word, n); });

    println(parse("2 .. 40").unwrap().to);
    println(parse("2 .. x").map(|s: Span| -> i64 { s.to }));
}
```

```text
2 true
milk 1
tea 2
40
std::result::Result<i64, String>::Err(invalid digit found in string)
```

| Declaration | Meaning |
|---|---|
| `extern rust { .. }` | code for this file: `use`, helpers, types |
| `extern rust fn f(x: f64) -> f64 = libm::sqrt;` | a function that Rust has, by its path |
| `extern rust fn f(x: str) -> String { .. }` | a function with its body in Rust |
| `extern rust fn f<T>(x: &T) -> String { .. }` | one with type parameters; rustc compiles it for each type it is used with, so its body needs no bounds |
| `extern rust type Index = BTreeMap<String, i64>;` | a type that Saanru keeps and lends, and does not look into. `impl` gives it methods |
| `extern rust struct P = geo::Point { x: f64, y: f64 }` | a struct that both know: all of its fields, with their types in Saanru. `extern rust enum` is the same for an enum |

In a body, the parameters have the types of the first table: a `str` is a `&str`, a `&Vec<f64>` a `&Vec<f64>`, a
struct of Saanru a struct with the same name. `?` turns any error with a text into the `String` of a
`Result<_, String>`. `println!` prints in order with what Saanru prints. An error of rustc has the line
of the `.snru` file.

### Who owns a value

As in Saanru, a value without `&` is given away, and `&` lends it for the call. A `Vec` of numbers, a text or
a struct of numbers is lent without a copy. Other values are converted, which takes some nanoseconds for each part.

- What Rust returns can refer to what it was lent, as the matches of a `Regex` refer to the text. Saanru keeps that
  as long as it is needed: give the type a lifetime, `extern rust type Found = regex::Match<'static>;`. A function
  whose result refers to some of its parameters only says so with `borrows { text }` after its result.
- A copy of a value that only Rust looks into, such as one read from a `Vec`, is the same value. When it has been
  given away, the other one is gone as well, and its use is a run-time error. A type with a `clone` in Rust can have
  the method here too: `extern rust fn clone(&self) -> Index { Clone::clone(self) }`.
- Such a value stays on the thread that made it.
- A value that a function of Saanru gets from Rust as a parameter `&T` is there for that call alone.

### Waiting

A function of Rust that is `async` is called like any other. The task that calls it waits, and others go on, as
with `sleep_ms`:

```saanru
mod std;
use rust::reqwest::Client;
use std::result::Result;

fn size(client: Client, url: str) -> Result<i64, String> {
    let page = client.get(url).send()?.text()?;
    Result::Ok(page.len())
}

fn main() -> Result<(), String> {
    let client = Client::new();
    let (one, two) = (client.clone(), client);
    let a = async { size(one, "https://www.rust-lang.org/") };
    let b = async { size(two, "https://docs.rs/") };
    println(a.await? + b.await?);              // both at the same time
    Result::Ok(())
}
```

- In a function of the program, `.await` in the body makes it wait. `extern rust async fn` starts a task and gives a
  `Task<T>`, as an `async fn` of Saanru does.
- Crates that need [tokio](https://tokio.rs) find its runtime, which `saanru` starts with the first call that can need it.
  The features of tokio are those that the crates ask for. For more, `saanru install rust tokio --features full`.
- A future runs on the thread of its task, so it does not have to be `Send`. What it spawns runs on the threads of the
  runtime, and has to be.
- When a task has to stop, because the one whose variables it uses has failed, its future is dropped.

### Errors

A panic is a run-time error, `E_RUNTIME_RUST`, with the text and the place of the panic. `std::task::attempt` catches it
like others. An `Err` that a function of Saanru returns to a crate which has no error type for it goes past the crate, to
the `Result` of the call. A run-time error of Saanru in such a function ends the program at its own place. With
`std::task::attempt` around the call it is a panic first, so that the crate drops what it has, and arrives at the `attempt`
even if the crate caught the panic.

### Building

- The first build of a project compiles its crates, which can take minutes. After that a change of the program
  compiles its own functions in Rust again, in about a second, and `saanru run` of a program that did not change starts at once.
- Commit `interop/rust/Cargo.toml` and `Cargo.lock`, with `saanru.rs` and `src/lib.rs` next to them. `saanru install` gets
  the crates again, and writes the modules. git ignores those, in `.saanru/`, and `interop/rust/target/`.
- A crate can run code of its own while it is built, with your permissions, and needs what it says, such as CMake.
- `saanru audit` reports the effect `extern` for each function that is used, with its path. It does not look into it.
- Cargo compiles crates for another system with `saanru build --target`, if rustup has that target.
- `extern "C"` functions in `interop/rust/src/lib.rs` are linked too, and `extern fn` declares them.

### What a call to Rust costs

Nanoseconds for one operation, the best of five rounds on the machine [above](#what-a-call-costs):

| Operation | ns |
|---|---|
| call `f(i64, i64) -> i64` | 0.5 |
| call `f(str) -> i64` | 3.7 |
| call `f(i64) -> String` | 28 |
| call `f(Point) -> Point`, a struct of two floats | 4.5 |
| call `f(i64) -> Maybe<i64>`, or `-> Result<i64, String>` | 0.5, 0.7 |
| method of a value that only Rust looks into | 2.0 |
| Rust calls a closure of Saanru | 0.7 |
| wait for a future that is ready | 20 |
| lend a `Vec<f64>`, of any length | 1.7 |
| each text of a `Vec<String>` that Rust returns | 28 |

```sh
saanru run benchmarks/foreign/rust.snru
```

### Not covered in Rust

- Traits: a type of Saanru cannot implement one of a crate.
- Closures that a crate calls from another thread, as those for `rayon` and many web servers are.
- A stream or an iterator that never ends, as a value: ask for one item at a time in a function of your own.
- `unsafe` functions, unions, constants as parameters, and macros. Call them in a function of your own.
- The interpreter, and Windows.

## Libraries with a C interface

A crate that already exports C symbols can be installed as well. From a
Saanru project, `saanru install rust ../path/to/saanru/examples/rustlib` installs
the repository's static-library example. Its existing `extern fn` declarations
work with `saanru run` and `saanru build` without manual link flags. Cargo builds
the dependency from source and Saanru links its exports into the program.

To build or link the library independently, expose functions with the C ABI.

```rust
// examples/rustlib/src/lib.rs
#[no_mangle]
pub extern "C" fn saanru_rust_add(a: i64, b: i64) -> i64 {
    a + b
}
```

```toml
# examples/rustlib/Cargo.toml
[lib]
crate-type = ["staticlib"]
```

```saanru
extern fn saanru_rust_add(a: i64, b: i64) -> i64;

fn main() {
    println(saanru_rust_add(2, 40));
}
```

```sh
(cd examples/rustlib && cargo build --release)
saanru build examples/native/interop_rust.snru -o /tmp/interop_rust \
    --link saanru_rustlib --cc-flags "-Lexamples/rustlib/target/release"
/tmp/interop_rust
```

`examples/native/interop_rust.snru` calls the library. `tests/native/rustlib.snru`
also checks full-width unsigned values and an extern struct.

The same works for C++ (`extern "C"`), Zig (`export fn`), Swift
(`@_cdecl`), Go (`//export` with cgo) and Objective-C.

### Messages from other threads

A library with threads of its own, such as a player or something that watches a folder, cannot call a function of Saanru from
them. It sends to a [`Port`](STDLIB.md#ports) instead, and a task of the program receives:

```saanru
mod std;
use std::result::Maybe;
use std::task::Port;

extern fn clock_start(to: &Port<i64>, ms: i64);

fn main() {
    let ticks: Port<i64> = Port::new(64);
    clock_start(&ticks, 100);
    while let Maybe::Yes(n) = ticks.receive() { println("tick", n); }
}
```

```c
#include "saanru_port.h"
#include <pthread.h>
#include <stdlib.h>
#include <unistd.h>

typedef struct { saanru_port *to; int64_t ms; } ticker;

static void *run(void *p) {
    ticker *c = p;
    for (int64_t n = 1; n <= 3; n++) { usleep((useconds_t)(c->ms * 1000)); saanru_port_send_i64(c->to, n); }
    saanru_port_close(c->to);
    saanru_port_drop(c->to);
    free(c);
    return NULL;
}

void clock_start(saanru_port *to, int64_t ms) {
    ticker *c = malloc(sizeof *c);
    pthread_t thread;
    c->to = saanru_port_keep(to);        /* or it is gone when the program drops it */
    c->ms = ms;
    pthread_create(&thread, NULL, run, c);
    pthread_detach(thread);
}
```

`saanru run clock.snru --cc-flags clock.c` builds both. In Objective-C it is the same:

```objc
void player_start(saanru_port *to) {
    saanru_port *port = saanru_port_keep(to);
    [NSNotificationCenter.defaultCenter addObserverForName:AVPlayerItemDidPlayToEndTimeNotification object:nil queue:nil
        usingBlock:^(NSNotification *n) { saanru_port_send_text(port, [n.name UTF8String], -1); }];
}
```

| Function | What it does |
|---|---|
| `saanru_port *saanru_port_keep(saanru_port *port)` | keeps the port, and returns it. An `extern fn` has it only for the call |
| `void saanru_port_drop(saanru_port *port)` | the other half, once for each time that it was kept |
| `bool saanru_port_send_i64(port, int64_t value)` | sends to a `Port<i64>` |
| `bool saanru_port_send_f64(port, double value)` | sends to a `Port<f64>` |
| `bool saanru_port_send_text(port, const char *text, int64_t length)` | sends a copy of so many bytes to a `Port<String>`, or of all before the first NUL if `length` is negative |
| `void saanru_port_close(port)` | nothing more comes: `receive` gives `Maybe::No` after what is in the queue |
| `bool saanru_port_is_closed(port)` | whether nobody gets what is sent any more, because it was closed or the program has dropped it. Then a thread can stop |

- All of them can be called from any thread, also from the one of the program during a call.
- Sending never waits for the program. It gives false, and nothing happens, if the queue is full or closed, or the program has
  dropped its port. Numbers allocate nothing. There is a lock, held for a copy of the value and, if the program
  sleeps, for the call of the system that wakes it.
- The first value wakes a task that waits. A window that waits shows the message in the next frame, with
  [`inbox.send_later_all`](STDLIB.md#stdui).
- Several kinds of messages: one port for each, or a `Port<String>`. A function for the wrong type stops the program (`E_RUNTIME_TYPE`).
- While C keeps a port, a program that waits for it is no deadlock. After the last `saanru_port_drop` it can be one.
- Files in `sources` of `saanru.toml` and in `--cc-flags` find `saanru_port.h` by themselves. For C that is built in another
  way, copy [`runtime/include/saanru_port.h`](../runtime/include/saanru_port.h), or declare the functions as in the table.
- A library that is made with `--lib` cannot have ports, as it cannot have tasks.

## Calling Saanru from other languages

`saanru build geo.snru --lib` writes `geo.dylib` (`libgeo.so` on Linux), `geo.h` and
`geo.py`, so C, C++, Rust, Python and anything else with a C FFI can call it:

```saanru
// geo.snru
/// Area of a rectangle.
fn area(w: i32, h: i32) -> i64 requires { w >= 0 } { w as i64 * h as i64 }

fn main() {}
```

```python
import geo
geo.area(3, 4)      # 12
geo.area(-1, 4)     # raises geo.SaanruError: contract in `area`: ...
```

- Exported: every non-generic function of the root file whose parameters and
  result are numbers, `bool`, `str`, `String` or buffers of numbers (below).
  Others are listed as notes, or are an error with `--strict-exports`. Functions
  of modules stay inside. `main` is optional. In C, `area` is `geo_area`.
- A run-time error does not end the host. The C function returns zero and
  `geo_error()` gives the message; it is NULL after a call that worked.
- A call owns the memory it allocates. When it fails, all of it is freed before the
  call returns, or, if threads it started still run, when the last of them ends.
  Not included is what the program got from C itself: a database handle, a file, a
  Python object. Close those before an operation that may fail.
- C frees returned strings with `geo_free`; the Python module does it itself.
- Text ends at the first NUL. Pass bytes as `&Buffer<u8>`.
- A failed call waits for the threads it lent something to, before it returns.
- An error inside a thread the library `spawn`ed still ends the process, and
  so does running out of stack, or C that calls a function of Saanru on another thread than the
  one that gave it to C.

### Linking a program with the library

```sh
cc host.c geo.dylib -o host                      # macOS
cc host.c "$PWD/libgeo.so" -o host               # Linux: with the whole path
rustc host.rs -C link-arg=geo.dylib              # Rust, the same way
```

The program starts from any folder. It finds the library by the whole path, which on macOS
is in the library and on Linux is what the linker was given. A `./libgeo.so` would only
work from the folder it is in.

So neither can move. To put both into one folder, wherever that will be, give the library
a name without a path, and let the program look next to itself:

```sh
saanru build geo.snru --lib --cc-flags "-install_name @rpath/geo.dylib"    # macOS
cc host.c geo.dylib -Wl,-rpath,@executable_path -o host

saanru build geo.snru --lib --cc-flags "-Wl,-soname,libgeo.so"             # Linux
cc host.c ./libgeo.so -Wl,-rpath,'$ORIGIN' -o host
```

A library that is built already gets such a name with
`install_name_tool -id @rpath/geo.dylib geo.dylib` on macOS, and with `patchelf --set-soname`
on Linux. `geo.py` loads the library that is next to it, and needs none of this.

### Buffers

A `Buffer` of `i8`..`i64`, `u8`..`u64`, `f32` or `f64` crosses as a pointer and a count:

| Saanru | C | Python |
|---|---|---|
| `b: &Buffer<u8>` | `const uint8_t *b, int64_t b_len` | anything with the buffer protocol: `bytes`, `bytearray`, `memoryview`, `array`, NumPy |
| `b: &mut Buffer<u8>` | `uint8_t *b, int64_t b_len` | the same, when writable |
| `b: Buffer<u8>` | `const uint8_t *b, int64_t b_len`, copied | the same |
| returns `Buffer<T>` or `Vec<T>` | `T*`, with the count in `int64_t *result_len`; free it with `geo_free` | `bytes` for `u8`, else `array.array` |

- The caller's memory is used in place when nothing the function calls could
  keep, free or replace a buffer of that type, which the compiler checks.
  Otherwise the function works on a copy, and a `&mut` copy is written back.
  Copies of read-only Python memory other than `bytes` are made too.
- A null pointer with a length, a negative length and unaligned memory are
  errors. That the memory is as long as the count says is up to the C caller.
- Buffers that are written to must not overlap others, or change during the
  call. After a failed call their contents are unspecified.
- Running out of memory is an error like others: `geo_error()` says so.

[examples/csv](../examples/csv/README.md) is a complete library that streams
files through its caller's memory.

## Objective-C on the iOS simulator

The UIKit integration fixture compiles the checked pixel library and its generated C
header from `examples/compute/pixels.snru`. A native text field and button send a UIKit
action to the controller, which calls `pixels_green`. The fixture reads both the visible
label and its accessibility value, then disposes the controller and label. The same
Saanru source also exports the browser compute kernel.

With Xcode and an installed iOS simulator runtime, run
`python3 -B tests/mobile/simulator.py target/release/saanru`. The driver creates its own
simulator, installs and launches the app, collects the result and deletes that simulator.
This exercises one native host on the simulator. Device signing, App Store distribution,
VoiceOver navigation and a general widget library have separate requirements.

## What is tested where

| Feature | Test |
|---|---|
| Python objects, conversions, functions, errors, waiting, threads | `tests/native/python_*.snru` |
| JavaScript objects, conversions, functions, errors, waiting | `tests/native/javascript_*.snru`, `tests/native/python_javascript.snru` |
| Errors with their places | `tests/native_fail/`, `tests/fail/python_*.snru`, `tests/fail/javascript_*.snru` |
| Ports that C sends to | `tests/native/port_*.snru`, `tests/native_fail/port_*.snru`, `tests/ui/window/port.snru` |
| C interface, callbacks, `saanru bind` | `tests/pass/ffi.snru`, `tests/pass/cstr.snru`, `tests/native/sqlite3.snru`, `tests/native/sqlite_cb.snru`, `tests/native/cstruct.snru` |
| Libraries for C and Python | `tests/library/` |
| Rust: values, types, closures, type parameters, waiting | `tests/native/rust_*.snru`, `tests/native_fail/rust_*.snru`, `tests/fail/rust_*.snru` |
| Modules of crates, tokio | `tests/rust_packages.py`, with the crates in `tests/crates/` |
| Rust static library | `tests/native/rustlib.snru` (built from `examples/rustlib`) |
| Installing packages, and calls to them | `tests/pypi_packages.py`, `tests/npm_packages.py`, `tests/rust_packages.py`, with packages made by the tests |
| Other processes | `tests/pass/interop_py.snru`, `tests/pass/interop_node.snru` |

`tests/pass` runs in both backends, which print the same. `tests/native` is native code only.
