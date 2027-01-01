# Errors by code

The code is stable, the wording is not. Each example fails with the code above it.

## E_MOVED_VALUE

Values that own memory move when passed or assigned. Lend with `&`.

```saanru error E_MOVED_VALUE
fn size(s: String) -> i64 { str_len(s) }
fn main() {
    let s = str_from("abc");
    println(size(s));
    println(s);
}
```

```saanru
fn size(s: &String) -> i64 { str_len(s) }
fn main() {
    let s = str_from("abc");
    println(size(&s));
    println(s);
}
```

## E_BORROW

Something is changed or moved while a reference to it is still used. End the use
first, or copy out what you need.

```saanru error E_BORROW
fn main() {
    let mut x = 1;
    let r = &x;
    x = 2;
    println(r);
}
```

## E_IMMUTABLE

Declare with `let mut`, or take `&mut`.

```saanru error E_IMMUTABLE
fn main() {
    let x = 1;
    x = 2;
}
```

A closure has a copy of a number from outside, so it cannot change it. Lend it: put
`let r = &mut n;` and the closure in a block of their own, and write to `r`.

```saanru error E_IMMUTABLE
fn main() {
    let mut n = 0;
    let add = |x: i64| { n += x; };
    add(2);
    println(n);
}
```

## E_TYPE_MISMATCH

The message has both types. For text, `str` is a view and `String` owns:
`str_from(view)` makes a `String`. Integers convert with `as`. For a collection that
was declared without a type it also has the place of the use that decided it.

```saanru error E_TYPE_MISMATCH
fn main() {
    let s: String = "abc";
}
```

## E_LITERAL_RANGE

```saanru error E_LITERAL_RANGE
fn main() {
    let b: u8 = 256;
}
```

## E_UNSUPPORTED

A type that cannot go to or come from another language. A result is a value of its
own, never a reference. What can cross is in `saanru guide packages`.

```saanru error E_UNSUPPORTED
mod std;
use std::vec::Vec;
extern python fn first(words: &Vec<String>) -> &String { return words[0] }
fn main() {}
```

```saanru
mod std;
use std::vec::Vec;
extern python fn first(words: &Vec<String>) -> String { return words[0] }
fn main() {}
```

## E_NOT_EXHAUSTIVE

Add the missing arms, or `_ =>`.

```saanru error E_NOT_EXHAUSTIVE
enum Light { Red, Green }
fn main() {
    match Light::Red {
        Light::Red => println("stop"),
    }
}
```

## E_CANNOT_INFER

Neither the context nor a later use says what a type argument is. Write it, or give the
variable a type: `let x: Opt<i64> = Opt::None;`.

```saanru error E_CANNOT_INFER
enum Opt<T> { Some(T), None }
fn main() {
    let x = Opt::None;
}
```

## E_UNKNOWN_NAME, E_ARITY

Read `saanru guide` for the name; the `hint` often has it. `std::` needs `mod std;`.

```saanru error E_UNKNOWN_NAME
fn main() {
    println(lenght([1, 2]));
}
```

## E_UI

`ui { }` has something in it that cannot be there, or stands where it cannot. Or the function around it does
more than compute, such as printing or reading the clock: do that in `update`, and keep the result in the model.
An `icon` that is in no folder of `saanru.toml` and not in the compiler is this error as well, and so is a file with SVG that cannot be drawn.

```saanru error E_UI
mod std;
use std::ui::Ui;

fn view() -> Ui<i64> {
    ui { input(value = "") }
}

fn main() {}
```

```saanru
mod std;
use std::ui::Ui;

fn view() -> Ui<i64> {
    ui { input(label = "Name", value = "") }
}

fn main() {}
```

## E_UI_STYLE

A class or a property of CSS in a `ui { }` cannot be used: no CSS file has the class, or it needs something that is not
supported. The message has the place in the CSS. Classes come from the files that `saanru.toml` names: `[ui]`, `styles = ["src/app.css"]`.
With `tailwind = "src/app.css"` there, `saanru ui css` writes those of Tailwind; run it again after using a new class.

```saanru error E_UI_STYLE
mod std;
use std::ui::Ui;

fn view() -> Ui<i64> {
    ui { column(width = "3 pixels") { text("a") } }
}

fn main() {}
```

```saanru
mod std;
use std::ui::Ui;

fn view() -> Ui<i64> {
    ui { column(width = 3) { text("a") } }
}

fn main() {}
```

## E_THREAD

A thread that borrows must be joined in the same block, and what it is given must
not hide shared storage. Write the closure inside `spawn(...)`, and return results
through a `&mut`.

```saanru error E_THREAD
fn main() {
    let b = buffer_filled(1, 0);
    let f = || { buffer_set(b, 0, 1); };
    join(spawn(f));
}
```

```saanru
fn main() {
    let mut n = 0;
    {
        let out = &mut n;
        let t = spawn(|| { out = 42; });
        join(t);
    }
    println(n);
}
```

## E_CONTRACT

A precondition that is false at a call, or a loop invariant that may not hold at the
start or after a round. The second is often an invariant too strong for the last
round: `i <= n`, not `i < n`.

```saanru error E_CONTRACT
fn half(n: i64) -> i64
    requires { n >= 0 }
{
    n / 2
}
fn main() {
    println(half(-2));
}
```

## E_UNPROVED_CONTRACT, E_UNPROVED_TRAP, E_MISSING_CONTRACT, E_EFFECT

Only with `--require-proved`, `--no-traps`, `--require-contracts` and
`--allow-effects`. See [contracts.md](contracts.md).

## At run time

| Code | Cause |
|---|---|
| E_RUNTIME_BOUNDS | an index, a slice, a slice through the middle of a character, or `get` of a key that a map does not have |
| E_RUNTIME_OVERFLOW | the result does not fit in the type |
| E_RUNTIME_DIV_ZERO | division or remainder by zero |
| E_RUNTIME_CONTRACT | a contract or `assert` that was not proved is false, or `unwrap` found an error or no value |
| E_RUNTIME_STACK | recursion too deep; write a loop |
| E_RUNTIME_PYTHON, E_RUNTIME_JAVASCRIPT | an exception, or a value that does not fit the type it should become. `?`, or a `Result<T, String>` as its type, catches it |
| E_RUNTIME_RUST | a panic in Rust, with its place, or the use of a value of Rust that was given away before. `std::task::attempt` catches it |
| E_RUNTIME_DEADLOCK | every task waits for another one, such as a `receive` from a channel that nobody closes |
| E_RUNTIME_UNSUPPORTED | `--interp` cannot do this: C, Python, JavaScript, Rust or sockets |
