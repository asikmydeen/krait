# Packages of Python, npm and Rust

What comes with Python and Node.js needs no installing. For the rest, in a project (`saanru new demo`):

    saanru install pypi numpy        saanru install npm lodash
    saanru install rust regex

```saanru
mod std;
use std::result::Result;
use std::vec::Vec;
use python::statistics as st;           // `use python::numpy as np;`
use node::path;                         // `use npm::lodash as _;`

struct User { name: String, age: i64 }

extern python {
    import json
}
extern python fn user(text: str) -> Result<User, String> {
    return json.loads(text)             # Python, to the closing brace
}
extern js fn shout(s: str) -> String { return s.toUpperCase() + "!"; }
extern rust fn words(s: str) -> Vec<String> { s.split(' ').map(str::to_string).collect() }

fn main() -> Result<(), String> {
    let mut v: Vec<f64> = Vec::new();
    v.push(1.0);
    v.push(4.0);
    let mean: f64 = st.mean(&v);        // a type makes it a value of Saanru
    println(mean, path.join("a", "b"), shout("hi"), words("a b").len());
    println(user("{\"name\": \"Ann\", \"age\": 41}")?.name);

    let d = python::dict(a = 1);        // builtins, and names of arguments
    d["b"] = [2, 3];                    // an object, used as in Python
    for key in d { println(key, d[key]); }
    println(python::sorted([3, 1, 2], key = |x: i64| -> i64 { -x }));
    let n: i64 = python::int("x")?;     // an exception is an `Err`
    println(n);
    Result::Ok(())
}
```

- Without a type the result is a `Py` or `Js`: calls, fields, `x[i]`, operators, `len`, `for`, `println`.
  `x as i64`, `let s: String = x;` or an argument makes it a value. What does not fit is an error.
- `Vec` is a list, `Map` a dict, a struct a dict or object, `Maybe::No` is `None`, `()` too.
- `&v` lends a `Vec` of numbers to numpy without a copy, `&mut v` to write; `v` alone copies.
- `let view = std::node::view(&mut v);` gives a JavaScript typed array to reuse across calls.
- `js::Math.max(1, 2)`; `new Date(0)` is `js::Date.new(0)`; there are no `**`, `with`, `x[a:b]`.
- `x.await` waits for a coroutine or a promise. `extern js async fn` gives a task.
- Rust: after `saanru install rust regex`, `use rust::regex::Regex;`. All signatures are in
  `.saanru/rust/regex/mod.snru`. An `async fn` is called without `await`: its task waits.
- Commit `interop/`. git ignores the packages; `saanru install` gets them again.
- Only native code can do this, not `--interp`. More: `docs/INTEROP.md`.
