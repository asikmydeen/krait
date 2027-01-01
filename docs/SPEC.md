# Saanru language specification (v0.1)

This describes what `saanru` implements today. It is a living document: anything
not listed under "Semantics" is not part of the language yet.

## 1. Program structure

LF, CRLF and CR each end a source line, including a line comment. A string literal keeps the line-ending bytes written inside it.

A program is a sequence of items: `fn`, `const`, `struct`, `enum`, `trait` and
`impl` declarations (plus `mod` and `use`).
Declarations are order-independent; a
function may call, or a constant refer to, one declared later.
Exactly one
function must be named `main`, and it is the entry point.

```
program := item*
item    := fnDecl | constDecl | structDecl | enumDecl | traitDecl | implDecl | modDecl | useDecl
         | externDecl
```

### Constants

```
const NAME: Type = expr;
```

- Top-level, compile-time constants of scalar type: any integer type, `f32`,
  `f64`, `bool` or `str`.
- The value must be a constant expression: literals, other constants, unary
`-`/`!`, arithmetic and comparisons, and casts.
- The value is checked to fit the declared type (`const SMALL: u8 = 300;` is a
  compile error) and evaluated once; later uses are substituted with the literal
  value, including in contracts and in the range analysis.
- Constants are immutable: assigning to one or taking `&mut` of one is a
  compile error.
They can be read anywhere, including from another module as
  `module::NAME`.

```saanru
const MAX: i64 = 100;
const DOUBLE_MAX: i64 = MAX * 2;

fn clamp(x: i64) -> i64
    requires { MAX > 0 }
    ensures { result <= MAX }
{
    if x > MAX {
        return MAX;
    }
    return x;
}
```

## 2. Modules and packages

A crate is the root file plus every file reachable through `mod`:

- `mod name;` loads `name.snru` or `name/mod.snru` next to the current file.
  Modules nest: a module declared inside `name.snru` is `name::child`.
- Items are namespaced: `math::square`, `math::Point`. Names are resolved
  relative to the current module, then its ancestors, then the crate root.
- A file is loaded once. If several modules declare it, they all name the same
  module, and `std` is the same in every file with a `mod std;`.
- The plain name of a trait also finds the trait of another module, if only one
  has it: `impl Area for Room` for `shape::Area`. Those of `std` only count if no
  other module has one.
- `use a::b::c;` imports `c` into the current module, and `use a::b::c as d;` under
  another name. `use a::b::{c, d as e, f::g};` is one `use` for each name in the braces,
  and `self` in them is `a::b` itself. `c` is a function, a type, a constant, a trait or a
  module; `use a::b;` for a module makes `b::c` a path.
- The crate root's items are unqualified, and `main` must be at the root.

Module and item names are flattened to fully qualified names before checking,
so two modules may define the same short name.

A package is a directory with a `saanru.toml`:

```toml
[package]
name = "demo"
version = "0.1.0"
entry = "src/main.snru"

[dependencies]
libx = "../libx"      # a folder; `mod libx;` loads libx/src/lib.snru
router = "1.2"        # a version from the registry, which `saanru install` gets

[link]
libs = "sqlite3 m"    # C libraries passed to the compiler as -lsqlite3 -lm

[link.macos]          # `[link.linux]` is the same for Linux
frameworks = ["AVFoundation"]
sources = ["interop/playback.m"]
flags = ["-fobjc-arc"]
```

`saanru run`, `saanru check` and `saanru build` use `entry` when no file is given,
searching upward from the current directory (or the given file) for the
manifest. `saanru new <dir>` creates a package. `[dependencies]` maps a module
name to a package: `mod libx;` then loads `libx/src/lib.snru` (or `src/main.snru`,
`mod.snru`, `<name>.snru`) when it is not found next to the file or in the working
directory. `libx = { path = "../libx" }` is the same. Versions, git repositories,
other names and the registry are in [PACKAGES.md](PACKAGES.md). `SAANRU_PATH` is a
colon-separated list of module roots searched after that. If `mod std;` is found
nowhere, the copy of the standard library built into the compiler is used. Unknown
sections and keys are accepted and ignored, but not in `[link]`: there they are errors.

`[link]` counts for the program and for the packages that it loads. Its `sources` are files of C, C++ and Objective-C that become a part
of the program, so they have the effect `extern`, whoever calls them. [FFI.md](FFI.md#linking-libraries) has all
keys.

A package looks up `mod NAME;` next to its files and in its own `[dependencies]`,
and not in the working directory. Its names resolve inside of it, never in the
program that uses it. Each package is loaded once, whoever names it, so its types
are the same everywhere.

`saanru install` leaves the packages of other languages to npm, pip or Cargo. They are used
as in [Python and JavaScript](#python-and-javascript) and [Rust](#rust).

## 3. Lexical elements

- Identifiers: `[A-Za-z_][A-Za-z0-9_]*`.
- Line comments: `// ...`.
- Literals: integers (`42`), floats (`1.5`, requires a digit on both sides of
  the dot), strings (`"..."` with `\n \t \r \0 \\ \"` escapes), `true`, `false`,
  and bytes: `b'a'` is a `u8`, with the same escapes and `\'`. In a pattern it is the
  number, and matches any integer type.
- `r"..."` is a string without escapes, such as `r"\d+"`. It ends at the first `"`, or with
  `r#"..."#` at the first `"#`, and so on with more `#`.
- `f"{name}: {n:>5}"` is a text with values in it (§11). `f` before a quote means that and
  nothing else.
- Keywords: `fn let mut return if else while for in struct enum match const as requires
  ensures true false break continue trait impl mod use extern`.
- `loop`, `dyn`, `invariant`, `decreases`, `async`, `await`, `type`, `python`, `js`, `npm`,
  `node`, `rust` and `borrows` have a meaning in some places only, and are names elsewhere.

## 4. Generics

Functions may declare type parameters. Calls may give the type arguments or
leave them to be inferred from the arguments and from the type the context
expects (`let e: Maybe<str> = Maybe::No;`):

```saanru
fn id<T>(x: T) -> T { return x; }
fn first<A, B>(a: A, b: B) -> A { return a; }

fn main() {
    println(id<i64>(5));
    println(first(7, true));
}
```

Type parameters are opaque inside the body: only operations valid for every
type (such as `println`) are allowed. Each call is monomorphized into a
specialized copy before checking, so a type error inside a body is reported
for the instantiation that triggers it. Type argument counts are checked.
Structs may be generic too, and are monomorphized the same way:

```saanru
struct Pair<A, B> { first: A, second: B }

fn swap<A, B>(p: Pair<A, B>) -> Pair<B, A> {
    return Pair<B, A> { first: p.second, second: p.first };
}
```

Type arguments nest (`Wrap<Pair<i64, bool>>`) and may be array types
(`Wrap<[i64; 3]>`). Enums may be generic too (`enum Maybe<T> { Yes(T), No }`),
constructed as `Maybe::Yes(5)` or `Maybe::Yes<i64>(5)` and matched by their base name
(`Maybe::Yes(v)` on a `Maybe<i64>`). A generic item that is never used is not
checked.

What an expression leaves open is decided by a later use in the same function,
the first that needs one particular type: a method, an argument, an assignment, a
comparison, a `return`.

```saanru
mod std;
use std::vec::Vec;
use std::result::Maybe;

fn main() {
    let mut names = Vec::new();
    let mut last = Maybe::No;
    for i in 0..3 {
        names.push(int_to_str(i));       // so `names` is a `Vec<String>`
        last = Maybe::Yes(i);            // and `last` a `Maybe<i64>`
    }
    println(names.join(","), last);
}
```

The last type parameters of a struct or an enum can have defaults, for arguments that are
left out where a type is written, and for those that no use decides:

```saanru
struct Tagged<T, N = i64> { value: T, tag: N }

fn next(t: &Tagged<bool>) -> i64 { t.tag + 1 }      // a `Tagged<bool, i64>`
```

A default cannot mention the other parameters. A name alone, such as `Map`, is a type
when all of its parameters have one.

`Lent<T>` stands for the type in which a function takes a `T` that it only reads: `str`
for a `String`, `T` itself when it is copied (§13), and `&T` for everything else. A generic
function with a parameter `key: Lent<K>` can then be called with a literal, a number or
`&point`; `key.clone()` gives a `K` of its own.

An integer literal only says that something is a number: `v.push(1)` makes a
`Vec<i64>` unless another use asks for another number type. When uses disagree, the
error names the use that decided and the one that does not fit. When none decides, as
`v.len()` does not, the type has to be written: `let v: Vec<i64> = Vec::new();` or
`Vec::new<i64>()`.

## 5. References

`&T` and `&mut T` are reference parameters. Inside the function the reference
is used like the value it points to (implicit dereference): reading gives the
referent, and assigning to a `&mut` parameter writes through it, including
nested places such as `a[i] = v`.

```saanru
fn bump(n: &mut i64) { n = n + 1; }
fn first(a: &[i64; 3]) -> i64 { return a[0]; }

fn main() {
    let mut x = 10;
    bump(&mut x);          // x is now 11
    println(first(&[1, 2, 3]));
}
```

Rules:
- For a parameter whose type is copied (§13), such as `i64` or `str`, `&value` is the same as
  `value`.
- Call arguments use `&value` or `&mut place`. A place is a variable or a field
  or element of one; `&mut place` requires the root to be a mutable variable (or
  a `&mut` parameter). Any other value lent with `&`, such as
  `f(&Config { ... })` or `f(&make())`, is kept until the statement ends.
- Outside a call, in `let r = &x` or a struct field, only a place can be
  borrowed.
- An element of a `Vec` is a place too: `v[i].x = 1`, `f(&mut v[i])` and
  `v[i].push(x)` change it where it is, and `v` must be mutable. A borrow of one
  lasts for one call; it cannot be kept with `let r = &v[i]` or in a struct.
  `let e = v[i]` makes a copy.
- An index of a `Vec` must be below its length; the capacity does not count.
- A struct may contain itself only through an enum, `Vec`, `Buffer`, function
  or reference: `struct Node { kids: Vec<Node> }`. Stored directly, it would have
  no size, which is an error.
- Copies of a `Vec` share their elements. When a callee could reach the element
  through such a copy as well, it works on a copy of the element, which is stored
  back when the call returns.
- `&mut T` can be passed where `&T` is expected, not the other way round.
- Within one call, a mutable borrow may not overlap another argument. Two fields
  of one variable do not overlap: `f(self.text, &mut self.place)`. A field and
  what it is part of do, and so do two elements of one `Vec` or array. A closure
  uses the whole of each variable in it.
- A `&mut T` parameter is assignable; a `&T` parameter is not.
- Local bindings may hold references: `let r = &mut x;` borrows `x` until the
  last use of `r` (NLL-style) or the end of its scope, whichever comes first.
  While borrowed, `x` cannot be read, written or borrowed again (a second
  `&mut`, or `&mut` while shared, is an error). After `r`'s last use, `x` is
  usable again. If a closure captures a reference, the borrow lasts to the end
  of the scope.
- Struct fields may hold references (`struct Cursor { data: &Vec<i64> }`).
  Constructing one with `&place` / `&mut place` starts a lexical borrow lasting
  until the end of the enclosing scope; reading a reference field reads the
  referent, and assigning through a `&mut` field writes to it.
- A plain function with exactly one shared parameter can return a shared reference
  to a number or `bool`. Write `fn count(p: &Point) -> &i64 { &p.count }`.
  Every return, including an early exit, must trace to that parameter through
  named shared reborrows and inline record fields. A direct call to another such
  function can forward its result. Bind a call with `let v = count(&p);`
  to keep its source borrowed through the last use of `v`. A captured view or
  a reference kept in a record extends that borrow to the enclosing scope.
  The checker rejects temporary origins, indexed projections, multiple parameters,
  mutable returns, receiver methods, contracts on these functions, erasure into
  a function value, and records containing reference, function or dynamic fields
  as origins. A result with its own storage can use the ordinary return rules.

## 6. Enums and matching

```saanru
enum Shape {
    Circle(f64),
    Rect(f64, f64),
    Empty,
}

fn area(s: Shape) -> f64 {
    match s {
        Shape::Circle(r) => { return 3.0 * r * r; }
        Shape::Rect(w, h) => { return w * h; }
        Shape::Empty => { return 0.0; }
    }
}
```

- Variants may carry payloads; `Shape::Circle(2.0)` constructs a value and a
  zero-payload variant can be written bare (`Shape::Empty`).
- `match` is a statement or a value (see §12). Patterns are `Enum::Variant`, `Enum::Variant(a, b)`
  (binding the payload by value), a literal (`0`, `-1`, `true`, `"text"`), `_`,
  a range of whole numbers or bytes (`1..=5`, `1..5` without the 5, `5..`, `..5`, `..=5`,
  `b'a'..=b'z'`), or alternatives joined with `|` (`Shape::Circle(r) | Shape::Square(r)`, `0 |
  2 | 4`, `"yes" | "true"`). Arms are tried in order and each has a braced
  body, or a single expression, `return`, `break` or `continue` followed by `,`.
  Alternatives of an or-pattern must bind the same names with the same
  types.
- A name takes every value, and stands for it in the arm: `n => n + 1`. `n @ P` takes what
  `P` takes: `n @ 1..=5`, `n @ (1 | 7)`, `some @ Maybe::Yes(_)`. The name gets the value as a
  payload does. It begins with a small letter and is no constant, since that would read as a
  comparison: write `n if n == LIMIT`.
- A pattern can look into a struct, `Point { x: 0, y }`, where `y` is short for `y: y` and `..`
  stands for the fields that are left out, and into a tuple, `(0, n)`. What is inside a variant, a
  struct or a tuple is a pattern again: `Shape::Line(Point { x: 0, .. }, _)`,
  `(Maybe::Yes(n @ 1..=9), true)`. A tuple and a variant need a pattern for each part, `_` if
  nothing else. Through a reference a pattern sees what it refers to.
- What an arm gives a name to comes out of the value, which is then gone, as with a payload.
  Behind a reference (`match &p { ... }`, `let Point { x, .. } = &p;`) it stays, and the
  names get copies.
- `if c` behind a pattern is a guard: `Shape::Line(n) if n > 9 => "long",`. The arm runs
  when the pattern fits and `c` is true. Otherwise the next arm has its turn with the same
  value, so an arm with a guard does not count for "all cases". A guard only looks at
  values: it uses what the pattern binds and all that is in scope, but does not give a
  value away, change a variable, contain `?`, or have statements in it. When the
  alternatives of an or-pattern bind names, the guard is asked for each one that fits.
  In the arm, and where the pattern takes every value also in the arms behind it, the
  prover knows what the guard said (`tests/pass/match_facts.snru`).
- Literals and ranges work on integer, bool, `str` and `String` values, variants on enums,
  fields on structs, `()` on `()`, and names on values of every type. A `String` scrutinee matches `str` literals by text.
- `==` and `!=` compare numbers, bools, `str` and `String` (String and str
  literals compare by text) without consuming the operands, and compare
  structs, enums, arrays and tuples structurally (field by field / element by
  element). References, and values with a `Vec`, a `Buffer` or a function in them,
  cannot be compared. `<`, `<=`, `>`,
  `>=` order numbers or strings (lexicographically by bytes) and also borrow
  their operands.
- Matching must be exhaustive: some arm without a guard takes each value. That is every variant,
  `true` and `false`, every number of the type (`0..=127` and `128..=255` for a `u8`), or a
  name or `_`. The error has examples of what is missing: `10..=19, Maybe::No`, or
  `(true, Maybe::No), Point { x: 1.., .. }`. An arm that no value gets to is an error too, but for
  `_` and what comes after it. A `match` whose patterns can be combined in very many ways is
  refused with the advice to split it.
- An enum may hold values of its own type, directly or through structs, tuples,
  arrays and other enums: `enum Tree { Leaf(i64), Branch(Tree, Tree) }`. They are
  values like all others. A copy never changes with the original and no value can
  contain itself, so every one is finite. Native code keeps such a payload behind
  a counted pointer: copying a tree or taking a part of it out costs the same
  however large it is. A struct can only contain itself through an enum (such as
  `Maybe<Node>`) or a `Vec`.
- `_` in a pattern ignores a payload and may stand several times. An arm that
  binds nothing does not move the matched variable.
- Enum values have move semantics; `println` renders them as
  `Enum::Variant(payload)` in both backends.

## 7. Methods

```saanru
impl Counter {
    fn new() -> Counter { return Counter { value: 0 }; }
    fn get(&self) -> i64 { return self.value; }
    fn bump(&mut self) { self.value = self.value + 1; }
    fn add(self, n: i64) -> Counter { return Counter { value: self.value + n }; }
}

fn main() {
    let mut c = Counter::new();
    c.bump();
    println(c.get());
}
```

- `impl Type { ... }` adds inherent methods; `x.m(a)` calls the method whose
  receiver is `x`.
- Receivers: `self` moves the value, `&self` borrows it, `&mut self` needs a
  mutable variable and writes back.
- Methods are resolved statically by the receiver's type; on structs and enums.
- Impl blocks may be generic (`impl<T> Vec<T> { ... }`): each method is
  instantiated for every specialization of the type, so `v.push(x)` needs no
  explicit type arguments. One that compares elements, with `==` or `<`, is an error for a type
  without that only when something calls it for this type. A method of `impl Vec<i64>` comes before one
  of the same name in `impl<T> Vec<T>`. Generic trait impls (`impl<T> Show for Pair<T, T>`)
  work the same way: the trait is registered for each specialization.
- An `impl` can be for some of the types only: `impl<V> Map<String, V>` has methods for each `Map` with texts as keys, and
  `impl<T> Pair<T, T>` for a `Pair` of two of the same type. A type argument is a type parameter alone or a type without
  one, so there is no `impl<T> Vec<Maybe<T>>`.
- A method can have type parameters of its own, `fn map<U>(&self, f: fn(T) -> U) -> U`. A call
  gives them as `x.map<i64>(f)` or leaves them to be inferred, like those of a function.
- A function without `self` in a generic impl is a generic function, called by its
  path: `Vec::new()`, or `Vec::new<i64>()`.
- `impl` also works on the builtin `String` type; `str` values can call the
  same methods.
- A method with the name `drop` is no destructor. If it takes only `self` and nothing calls one, it is
  an error: see [Memory](#23-not-implemented-yet).
### Traits

```saanru
trait Show {
    fn show(&self) -> String;
}

impl Show for Point {
    fn show(&self) -> String { return "point"; }
}

fn describe<T: Show>(value: &T) -> String { return value.show(); }
```

Traits declare method signatures; a method may also have a default body, which
`impl Trait for Type` inherits unless it defines its own. Impls must otherwise
provide each method with the declared number of arguments.

#### Trait objects

`dyn Trait` is a value that holds any type implementing the trait, and calls
its methods dynamically:

```saanru
let a: dyn Show = Point { x: 1, y: 2 };
println(a.show());              // dispatches to Point's impl

fn announce(x: dyn Show) -> String {
    return format("shape: {}", [x.show()]);
}
println(announce(a));
```

- A concrete type coerces to `dyn Trait` wherever the trait is implemented for
  it (let, assignment, arguments, returns, array elements).
- Methods are dispatched at run time. `&self` and `&mut self` receivers work;
  `self` by value works by copying the value.
- In the C backend a `dyn Trait` is a closed-world tagged union over every
  implementing type in the program; the interpreter dispatches on the concrete
  value. The two produce identical results.
- `&dyn Trait` and `&mut dyn Trait` parameters work: a `&Concrete` /
  `&mut Concrete` argument where the concrete type implements the trait, or a
  `&dyn`/`&mut dyn` value passed along. Inside the callee the reference
  dereferences to a `dyn Trait`, so methods dispatch dynamically. For
  `&mut dyn` in the C backend the value is copied into a temporary, mutated
  there, and copied back after the call.
- `let` bindings of type `&dyn Trait` and `&mut dyn Trait` work
  (`let r: &dyn Trait = &p;`, `let r: &mut dyn Trait = &mut p;`): the dyn
  value lives in a hidden variable of the same scope and is dropped when the
  scope ends; a `&mut dyn` binding copies its (possibly mutated) value back
  into the original place at scope exit.
- `println` renders a `dyn` value as the concrete value it holds, in both
  backends.
- Not supported yet: comparing `dyn` values.
  An array literal of mixed concrete types needs `dyn`-typed bindings first,
  since array literals require homogeneous element types. Generic parameters may carry
bounds (`<T: Show, U>`), checked when the generic is instantiated: the concrete
type must have an impl of every bound. Dispatch is static - each instantiation
calls the impl's method - so there are no trait objects, default methods,
associated types or generic impls yet. Bounds only work for struct and enum
types, since `impl` is restricted to them.

## 8. Types

| Type | Description |
|---|---|
| `i8 i16 i32 i64 u8 u16 u32 u64` | integers (computed in 64 bits, checked against their own width) |
| `f32 f64` | IEEE 754 floats of 32 and 64 bits; `+ - * /` on `f32` round to `f32`. Every operation rounds: `a * b + c` never becomes one instruction that rounds once |
| `bool` | boolean |
| `str` | string |
| `[T; N]` | fixed-size array of `N > 0` elements |
| `Name` | struct, enum, [`extern type`](#handles-of-c) or [`extern rust type`](#rust) |
| `Py` `Js` | an object of Python or JavaScript ([below](#python-and-javascript)) |
| `()` | unit, the implicit return type; its only value is written `()` |

Integer literals may be decimal, `0xFF`, `0b1010` or `0o17`; floats may have an
exponent (`2.5e-3`); `_` may separate digits (`1_000_000`).

Arithmetic on two integer types gives the narrowest type that holds both
(`u8 + i32` is `i32`, `u32 + i32` is `i64`) and traps when the result does not
fit that type. `as` between integers keeps the low bits; a float saturates.

No type holds both a `u64` and a signed integer. Comparing them is exact
(`-1 < 18446744073709551615` is true), and `+ - * / %` compute the exact result as an
`i64`, which traps when it does not fit. `&`, `|`, `^`, `min` and `max` of the two are
errors: convert one with `as`. A literal takes the type of the other side, so `x + 300`
and `max(x, 300)` trap when `x` is a `u8`. One above `i64::MAX` is a `u64`.

Binary operators, tightest first: `as`; `* / %`; `+ -`; `<< >>`; `&`; `^`; `|`;
`< <= > >=`; `== !=`; `&&`; `||`. The bitwise ones need integers. `<<` drops
bits past the 64th, `>>` keeps the sign (a `u64` has none), and a shift amount outside `0..=63`
traps.

The last expression of a function or closure body, written without `;`, is its
result, also through the branches of a final `if` or `match`. A match arm may
be a single expression: `Shape::Empty => 0,`.

Names are capitalised by convention for structs; a struct literal `Point { x: 1, y: 2 }`
is recognised when an identifier is followed by `{` and starts uppercase.

## 9. Tuples

```saanru
fn divmod(a: i64, b: i64) -> (i64, i64) {
    return (a / b, a % b);
}

fn main() {
    let (q, r) = divmod(17, 5);   // destructuring
    let t = (true, 2.5);
    println(t.0);
    println(q);
}
```

Tuples group values of any types, accessed with `.0`, `.1`, ... and
destructured with `let (a, b) = e;` (each name may be made mutable with
`let mut (a, b) = e;`). A `let` takes every pattern of a `match` (§6) that all values fit:
`let Point { x, .. } = p;`, `let (n, Pair { first, second: _ }) = e;`. The value is evaluated once,
and the names get their parts from left to right. Where a value may not fit, the error says so and
gives an example: write `if let`, or a `match`. A one-element parenthesised type is just that type.
An inferred tuple literal type may contain up to 16,384 expanded type nodes,
counting the tuple itself and each occurrence of its members. A named struct
refers to its declaration in one node.

## 10. Closures

```saanru
fn apply(f: fn(i64) -> i64, x: i64) -> i64 { return f(x); }

fn main() {
    let base = 100;
    let add_base = |x: i64| -> i64 { return x + base; };
    println(apply(add_base, 5));
}
```

- `fn(A, B) -> C` is a function type; `|x: i64, y: i64| -> i64 { ... }` is a
  closure. A missing `-> T` means the closure returns `()`.
- Closures capture the variables they use **by value** at creation (non-Copy
  captures move). A number, or anything else that is Copy, is a copy in there, and each
  call starts from it again. A write to one would be lost, so it is an error
  (`E_IMMUTABLE`). To change a variable from outside, capture a reference:
  `let r = &mut total;` before the closure, and `r += x;` in it. That borrow lasts to the
  end of its block.
- Closure parameters must be annotated.
- The name of a function, builtin or generic function is a value too:
  `apply(double, 5)`, `map_err(r, describe)`. It is a closure that calls the
  function; a generic one takes its types from the context. Builtins that accept
  several types (`len`, `println`, `min`, ...) need a closure.
- So is the name of a variant with values in it, where a function is wanted: `r.map_err(Error::Io)`,
  `m.map(Maybe::Yes)`. Where that function takes a `&T`, the variant gets a copy. Anywhere else
  `Error::Io` without its value is an error.
- Function values take `&T` and `&mut T` parameters, with the same rules as a
  direct call: `f(&c)`, `f(&mut c)`, or `f(r)` for a variable that is a
  reference. A closure cannot return a reference or a struct that holds one.
- Function values are Copy, passable as arguments and stored in variables.
  Calling `f(x)` where `f` is a variable of function type, or a reference to one, is an indirect call,
  also where a function or builtin has the same name. Its contracts then say nothing about the call.
- There is no trait-object-style dynamic dispatch: closures are concrete values.

### Tasks

```saanru
mod std;
use std::result::Result;

async fn half(n: i64) -> Result<i64, String> {
    sleep_ms(10);
    if n % 2 != 0 { return Result::Err(format("{} is odd", [int_to_str(n)])); }
    Result::Ok(n / 2)
}

fn main() -> Result<(), String> {
    let a = half(8);                       // both sleep at the same time
    let b = async { sleep_ms(10); "b" };
    println(a.await?, b.await);
    Result::Ok(())
}
```

- `async { .. }`, or `async -> T { .. }`, is an expression of the type `std::task::Task<T>`. The block
  runs at once, until it first has to wait. Then what is behind the expression goes on.
- `async fn f(..) -> T` is a function that returns a `Task<T>`, and `f(..)` starts it. It has no
  contracts and no parameters that are references. Methods can be `async`, closures cannot.
- `t.await` waits for the task and is its value. It consumes `t`. Any function can use it, and
  can wait in other ways: `async` says what the caller need not wait for.
- The tasks of a thread take turns. One gives way only where it waits: at `.await`, also of a [thread](#concurrency), in `sleep_ms`,
  in the network functions of `std`, in `Channel::send` and `Channel::receive`, in `pause`, and where stdin
  or a pipe has nothing yet to read. Between these no other task of the thread runs.
- `return` and `?` in the block leave the task, with its value.
- The block captures as a closure does: what it uses moves into it, and to change a variable from outside
  it needs a `&mut` made before. A task that borrows a variable has to be awaited, or its block has
  to end, before others use the variable. It cannot be returned (`E_BORROW`). When the last variable or
  value goes that has such a task, at the end of a block, a call or a statement, that waits for its end.
- Dropping a `Task` does not end it. It goes on until it is done or `main` returns.
- A run-time error in a task ends the program, unless `std::task::attempt` is around the
  code that started it or the task calls it itself.
- When every task of the program waits for another one, it stops with `E_RUNTIME_DEADLOCK`. With an
  `attempt` in progress only that ends, the last one that began.
- A `Task`, and the `Shared` and `Channel` of `std::task`, stay on the thread that made them (`E_THREAD`). A
  [`Port`](#concurrency) does not.
- `async` needs `mod std;`. The functions are in [STDLIB.md](STDLIB.md#stdtask).

The interpreter and native code let tasks go on in the same order.

### Elements of a window

```saanru
fn view(m: &Model) -> Ui<Msg> {
    ui {
        row(gap = 8) {
            button(on_click = Msg::Add, disabled = m.draft == "") { text("Add") }
            for t in m.tasks key t.id { text(t.title) }
        }
    }
}
```

```
ui       := "ui" "{" node* "}"
node     := element | "if" .. | "match" .. | "for" .. | "let" .. ";"
element  := path args? ("{" node* "}")? | name
for      := "for" name "in" (expr | range) ("key" expr)? "{" node* "}"
```

This is a part of [the design](UI_DESIGN.md). `std::ui::run` shows a window on macOS and Linux. Everywhere programs can
open one in a [test](STDLIB.md#stdui).

- `ui { }` is the result of a function or closure that returns a `std::ui::Ui<M>`, where `M` is the type of its messages.
  In the header of an `if`, `while`, `for` or `match`, `ui` is a variable.
- Elements are `column`, `row`, `grid`, `stack`, `scroll`, `list`, `dialog`, `window`, `text`, `button`, `input`, `textarea`, `checkbox`, `icon`, `image`, `select`, `menu`, `item`, `separator`, `canvas`, `slider`, `progress`, `tabs`, `tab` and `tray`. A function of the program with such a name
  comes first. Properties are `name = value`, behind what has no name. There is no `;` between elements.
- A function that returns a `Ui<M>` is a component. It can stand between elements and take a block, which goes to its last
  parameter of the type `Ui<M>`. Its arguments can have names, and one of the type `Maybe<T>` can be left out.
- `for` goes through a `Vec`, an array or a range. In its block the name stands for the element itself, as `m.tasks[i]`
  does, so it is not moved. `key` says which row is which when their order changes; without it, that is the place.
- `icon` takes the name of an icon: a text, or an `if` or `match` that gives such texts. It is a file `NAME.svg` in the folder that
  [`saanru.toml`](PACKAGES.md#what-saanrutoml-can-say) names, or else one of those that [the compiler has](STDLIB.md#icons-and-images). A name that
  neither has is an error. Only the icons that a program uses are in it. An `item` and a `tray` take one as `icon`, where `""` is none.
- What the user selects of the texts belongs to the window: `view` does not run for it, and no message says it. `user_select` says what can be selected, see
  [STDLIB](STDLIB.md#selecting-texts).
- `image` takes the path of a file, relative to the folder where the program runs, or a `&std::ui::Picture`. It needs a `label`, which is `""`
  for one that says nothing new.
- `canvas` takes a function `fn(&mut Canvas)` as `draw`, which says what is drawn in it and is no message. It needs a `width` and a `height`, or a `class` or another property that can give it one, since nothing
  in it does. It takes no block. `draw` runs when the view does, and also when the element has got another size. In a call on a `Canvas` a color is a text as in CSS, also in an `if` or `match`,
  which the compiler reads, or a `std::ui::Color`. A text whose color depends on the window or on the text around it is an error there. [STDLIB](STDLIB.md#drawing) has the calls.
- An event property takes a message. `on_input` and `on_change` also take a variant with one value, or a function: they
  get the text, or whether the box is checked now.
- `value`, `min`, `max` and `step` of a `slider`, and `value` and `max` of a `progress`, are each an `i64` or an `f64`. Without them a `slider` goes from 0 to 100 by 1, and a `progress` to 1. `step = 0` allows any number.
  A `slider` has only the numbers that are whole steps from `min` on, and shows the nearest one. Its `on_input` gets each new number while the user moves it, and `on_change` the last one when the user lets go of it, as the
  type that they take: `i64` or `f64`. What `on_input` makes of the model is what it shows; while nobody hears `on_input` it stays with the user until the end. An `f64` that a program with `i64` gets is cut to a whole number.
- A `tab` can only stand in a `tabs`, also with other elements or a component between them. Where it does not, the running program stops. `selected` says which one is chosen, and nothing changes that but the model. An arrow key
  sends the `on_click` of the next `tab` that is not disabled.
- `tip` is a text that the window shows when the pointer rests on the element or the keyboard brought the focus to it, and that a screen reader says after the name. `view` does not run for that. `""` is none.
- A `Ui` cannot be in a variable, a field or a `Vec`. A function that gives one cannot be `async` or `extern`, or have `ensures`.
- `on_key` takes a function `fn(Key) -> Maybe<Msg>`. A key goes to the innermost element around the one with the focus
  for which that gives a message. A single-line input can handle unmodified Up and Down with
  its own `on_key`. Otherwise the input keeps its usual caret movement.
- `on_pointer` takes a function `fn(Pointer) -> Maybe<Msg>`. When a button of the mouse goes down, the innermost element there gets it for which that gives a
  message, and then has the pointer: each `Move` and the `Up` are for it alone, wherever the pointer is, or a `Cancel` when a `dialog`, a question of the system or
  `hidden` comes in between. The element does nothing else with it then: nothing is selected, and its `on_click` sends nothing. A `button`, `input`, `textarea`, `checkbox`,
  `select`, `slider` or `tab` that is not disabled keeps what goes down on it from the elements around it, and so does a `dialog`. A bar at the side comes before all of them.
- `on_hover` and `on_focus` take a `bool`: whether the pointer or the focus is in the element now, or in something in it. First come the messages of the elements that are left, the inner ones first, and
  then those of the elements that are entered, the outer ones first. An element that is gone sends none. `on_scroll` takes a `Scroll`, at most once for each frame, and `on_frame` the milliseconds
  since the last frame, as long as some of the element can be seen. Each takes a message, a variant with one value, or a function, as `on_input` does. A `menu`, `item`, `separator` and `tray` have none of these.
- `show` of a `list` is the place of a row, and of a `scroll` the `label` of an element in it. When that is another one than before, the `list` or `scroll` moves as far as it needs until one can see it. A row
  that is not there, or `""`, shows nothing.
- `row_height` of a `list` is a number of pixels for all rows, or a function `fn(i64) -> i64` that says it for the row with this place, from 0 on. It is that for letters of the usual size, and grows with them. A height that is not more than 0 stops the program.
  `header` takes a function `fn(i64) -> bool`: such a row stays at the top of the `list` while a row of its part can be seen, which ends at the next header. The functions are asked for all rows after
  each message, and see what the view sees. A `list` may instead take `row_index`, a `std::ui::rows::Index` that holds both values. Its length must equal the number of rows in the `for`. Giving it together with `row_height` or `header` is an error.
  What stands before the `for` of a `list` is above all rows, and stays there.
- `std::ui::is_dark()` and `std::ui::less_motion()` say what the system wants, `std::ui::text_size()` how large letters are, in percent, and `std::ui::has_mouse()` whether there is a mouse. Only a function or closure that gives a `Ui` can ask, also in the closures in it. It runs again when the answer changes.
- `on_drop` takes files that the user drops on the element or on what is in it, unless something in there takes them itself. A variant with one value
  or a function gets their paths, a `Vec<String>`. An element that is disabled takes none.
- In a `menu`, a `select` and a `tray` are only `item`, `menu` and `separator`, also from `if`, `match`, `for` and components, and `item` and `separator` are
  nowhere else. Where a component hides that from the compiler, the running program stops. They have no box and take no room. An
  `item` whose `shortcut` is pressed is chosen, and the key does not go to `on_key`.
- A `tray` is the icon of the program beside the clock, whose menu has what is in it. It can only stand at the outermost level of what `view` gives for the main window, as a
  `window` can, and a second one at the same time stops the program. With `on_click` a press of the icon sends that message, and without it opens the menu. A page has none.
- A `window` is another window of the program, and there as long as the view has it. It can only stand at the outermost level of what `view` gives, also in an `if`,
  `match` or `for` there, or in a component that is used there. Elsewhere it is an error, and where a component hides that from the compiler, the running program
  stops. Its first argument is its title. `width`, `height`, `min_width` and `min_height` are whole numbers of pixels, and count, with `glass`, `has_title_bar` and `resizable`, only
  when it opens. It has no `label`, no `hidden` and no `tip`. [STDLIB](STDLIB.md#more-windows) says what belongs to each window.
- What a block or a handler uses stays where it is: the code around it can still use it.
- How often such a function runs is not specified, so it and all it calls must do nothing but compute: no printing, files,
  clock, random numbers, threads, tasks or code of other languages. A function that is handed on as a value counts as
  called. What a function in a field of the model does is not checked.
- Copies of a `Vec` share their elements. To sort a list only for the window, sort `v.slice(0, v.len())`, not `v.clone()`.

Elements are laid out by the rules of CSS: `row` and `column` as flex containers, `grid` with columns of
`minmax(0, 1fr)`, and `stack` as a grid with one cell. Lengths are whole numbers of 1/64 of a pixel, so places are the same on
every system. An `image` has the size and the shape of its picture, as an `<img>` does, but is only stretched where something says so. The window itself is a `column`.

What is wrong with elements, or with what such a function does, is `E_UI`.

#### Classes and properties of CSS

```saanru
fn card<M>(title: str, look: std::ui::Style, inside: Ui<M>) -> Ui<M> {
    ui {
        column(class = "card", style = look, max_width = 320) {
            text(title, font_weight = "bold", color = rgb(0x1e293b))
            inside
        }
    }
}
```

- `class` takes a text with classes, or an `if` or `match` that gives such texts. The classes are in the CSS files that
  [`saanru.toml`](PACKAGES.md#what-saanrutoml-can-say) names. The compiler reads them, and nothing of them is left when the program runs. [`saanru ui css`](CLI.md#saanru-ui-css---watch) has Tailwind write such a file.
- `std::ui::style("p-4")` is a value of the type `std::ui::Style`, which a component can take. An element takes one as `style`.
- Other properties have the names of CSS with `_` for `-`: `max_width`, `margin_left`, `box_shadow`. Their value is a text as in
  CSS, also in an `if`, or a number: an `i64` of pixels for lengths, an `f64` for `opacity`, `flex_grow` and `flex_shrink`, and
  `rgb(0xRRGGBB)` or `rgba(0xRRGGBBAA)` for colors. `percent(n)` is a length too, and `rem(1.5)` one if it is constant. What is no text can be computed.
- Single properties win over `style`, and that over `class`. Among classes it is as in CSS: `!important`, layers, specificity,
  and then the order in the files, not that in the text.
- `:hover` and other states, the size of the window or of an element, the size of letters and whether it is dark choose another look without a run of the function.
- Texts inherit the color, the font and what belongs to it from the elements around them.
- `button`, `input`, `checkbox` and `select` have a look of their own as long as they have neither `class` nor `style`.
- `font-family` takes the first of its names that an `@font-face` in the same CSS files has, those after it for signs that this font does not have, and the font of the system for `sans-serif`, `serif` or `monospace`. The
  file of an `@font-face` is as seen from its CSS file, and goes into the program if something uses that font. When no `@font-face` has the first name, the compiler says so in a note, and goes on.
- `absolute` goes by the edges of the element around it, whether that is `relative` or not. `display: flex` does not make a `column` a row;
  `flex-direction` does.

A class that no file has, or one that needs what is not supported, is `E_UI_STYLE` where the program uses it. The
[design](UI_DESIGN.md#which-css) lists what is supported.

## 11. Expressions

Precedence, loosest first:

1. `||`
2. `&&`
3. `== !=`
4. `< <= > >=`
5. `+ -`
6. `* / %`
7. `as T` (numeric cast)
8. unary `-` `!`
9. calls `f(a, b)`, indexing `a[i]`, field access `p.x`, `.await`, `?`

Array literals are `[a, b, c]` and repeat literals are `[value; N]` with a
literal count `N`; `value` is evaluated once.

All elements have one type. The type the context asks for decides it if there is one,
otherwise the first element that is not an integer literal; literals take the type of
the others. This holds in each place of a tuple: when `x` is a `u8`, `[(0, 1), (x, 300)]`
has the type `[(u8, i64); 2]`, and `[(x, 1), (300, 2)]` is an error, because 300 is no
`u8`. What nothing decides is an `i64`, in `let t = (0, 1);` as in `let n = 0;`.

`f"{name}: {n:>5} {x:.2}"` is a new `String` with the values in the braces, each as `println` shows it.
A value is any expression on one line, also with quotes in it. It is only looked at, as by `println`, and the
values are evaluated from left to right. `{{` and `}}` are braces, and the escapes are those of other
strings. Behind a `:` stands the layout, `[[fill]<^>][0][width][.n]`:

- `>`, `<` or `^` puts the text on the right, on the left or in the middle of `width` characters. Without
  one of them numbers are on the right and all others on the left. Longer texts stay as they are. The rest
  is filled with spaces, or with the character in front: `{x:*^9}`.
- `0` fills with zeros between the sign and the digits of a number: `{n:05}`.
- `.n` is the number of decimals of a float, 0 to 100, and the most characters of a text.

A width goes up to 1000 and is written as a number; for one that is computed there is `pad_left`, which counts
bytes. `format("{:>5}", [s])` has the same layouts for its values, which are texts. There, braces that read as no
layout stay as they are.

`a + b` of two texts, `String` or `str`, is a new `String`, and both stay what they were. `s = s + x;` and `s += x;`
append to `s`, as `str_push(s, x);` does, unless `x` uses `s` too. For a number and a text write `f"{n}{s}"`.

`&&` and `||` short-circuit. Integer arithmetic is checked: overflow, division
by zero and `i64::MIN / -1` are runtime errors.

## 12. Statements

```
let [mut] name [: T] = expr;
lvalue = expr;              // lvalue := var | lvalue[i] | lvalue.field
lvalue += expr;             // also -= *= /= %= : sugar for lvalue = lvalue <op> expr
expr;
return [expr];
if expr block [else (block | ifStmt)]
if let pattern = expr block [else (block | ifStmt)]
while expr block         // break / continue allowed inside
while let pattern = expr block
{ ... }                  // nested block
```

`if`, `if let`, `match` and `{ ... }` are also expressions:

```
let size = if n > 100 { "big" } else { "small" };
total += match kind { 0 => continue, 1 => 10, _ => { let k = f(kind); k * 2 } };
```

- Every branch ends in an expression without `;`, which is its value, or leaves
  with `return`, `break` or `continue`. An `if` needs its `else`.
- All branches have one type. The type the context asks for decides it if there
  is one, otherwise the first branch that is not an integer literal; literals
  take the type of the others. `str` and `String` are not mixed.
- A branch cannot give a value that holds a borrow of a local.
- At the start of a statement, `if`, `match` and `{` begin a statement. In the
  head of an `if`, `while`, `match` or `for`, a `{ ... }` value or a struct literal goes in
  parentheses, unless it is in some already: `if m.contains(&Point { x: 1 }) { ... }`.
- Contracts and loop invariants cannot contain them.
- `break` and `continue` in a `while` condition belong to the loop around it.

`e?` works on `std::result::Result` and `std::result::Maybe`:

```
fn sum(a: str, b: str) -> Result<i64, String> {
    Result::Ok(parse(a)? + parse(b)?)
}
```

It is `match e { Result::Ok(v) => v, Result::Err(x) => return Result::Err(x) }`,
or the same with `Maybe::Yes(v)` and `Maybe::No`.

- The enclosing function, or closure if there is one, returns the same enum. A
  `Result` has the same error type; convert another one with
  `std::result::map_err`, or a `Maybe` with `std::result::ok_or`. The other
  payload type may differ.
- It binds like a call or a field access: `-f()?` is `-(f()?)`, and `f()?.x` and
  `f()??` work.
- Like `match`, it moves the variable it is applied to.
- Contracts and loop invariants cannot contain it.

Operands, arguments, elements and the fields of a struct literal are evaluated in
the order in which they are written. An assignment evaluates its value first, then
the indexes in its target. A call borrows a variable from the moment it reaches
that argument (a method call, its receiver first), so no later argument may change
that variable.

In a place inside of a variable, such as `m[i][f()].x`, all indexes come first, from
left to right. Then the elements are looked up, from the outside in, so `f` also runs
when there is no `m[i]`. What a call gives is there before its index, and is looked up
before the next one.

Where several parts of a statement fail, the program stops with the error of the first
one: `v[8] + v[9]` says that 8 is out of bounds. Native code does the same, whatever the
C compiler evaluates first.

`if let` and `while let` are desugared by the parser into `match`:

- `if let P = e { A } else { B }` is `match e { P => A, _ => B }` (the
  trailing `_` arm is omitted when `P` is `_`).
- `while let P = e { A }` is `while true { match e { P => A, _ => { break; } } }`,
  so `e` is re-evaluated on every iteration and `break`/`continue` work inside
  the body.
- `P` is any pattern of a `match` (§6).
  Bindings made by `P` are available in the block.

```saanru
mod std;
use std::result::Maybe;

fn maybe_positive(n: i64) -> Maybe<i64> {
    if n > 0 {
        return Maybe::Yes<i64>(n);
    }
    return Maybe::No<i64>();
}

fn main() {
    if let Maybe::Yes(v) = maybe_positive(5) {
        println(v);
    }
    let mut i = 3;
    while let Maybe::Yes(v) = maybe_positive(i) {
        println(v);
        i -= 1;
    }
}
```

Compound assignment (`+=`, `-=`, `*=`, `/=`, `%=`) is desugared by the parser
into an ordinary assignment whose value is `lvalue <op> expr`; index
expressions in the place are evaluated once into hidden bindings.
`saanru fmt`
prints the expanded form.

Recursion and `while` loops may say why they end, in a `decreases` clause after
the other clauses:

```saanru
fn ack(m: i64, n: i64) -> i64
    requires { m >= 0 && n >= 0 }
    ensures { result >= 0 }
    decreases { m, n }
{
    if m == 0 { return n + 1; }
    if n == 0 { return ack(m - 1, 1); }
    ack(m - 1, ack(m, n - 1))
}

fn halvings(n: i64) -> i64 {
    let mut left = n;
    let mut steps = 0;
    while left > 1 decreases { left } {
        left = left / 2;
        steps += 1;
    }
    steps
}
```

The values are `i64`. From one call to the next, or one pass of the loop to the
next, the first value that changes must get smaller, and must not have been
negative before. The compiler turns this into an `assert` at each recursive call
and at the end of each pass, `continue` included. Like every `assert`, it is
proved where possible and checked at run time otherwise, so a mistake stops the
program instead of running for ever. In functions that call each other, all need
a `decreases` with the same number of values. Methods cannot have one, and calls
through function values are not covered. The arguments that the clause needs are
evaluated before the others.

An `assert` that is proved is no longer a place where `saanru audit` says the
program may stop, and what an `assert` says is known after it. `saanru contracts`
lists asserts with their status. The message is evaluated only when the assert
fails: `assert(i < n, format("no place {}", [int_to_str(i)]));` costs no more than
the comparison.

A `while` loop may carry `invariant { P }` clauses:

```saanru
while i < n
    invariant { i >= 0 }
    invariant { total >= 0 }
{
    total = total + i;
    i = i + 1;
}
```

The range analysis proves each invariant by induction and rejects the program
when it cannot: `P` must hold on entry, and must hold again after the body
(which assumes `P`). After the loop, `P` and the negated condition are assumed.
This is what lets contracts about loop results be proved statically.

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
```

`for` loops iterate a range or an array:

```saanru
for i in 0..n { ... }      // i = 0, 1, ..., n-1
for i in 0..=n { ... }     // i = 0, 1, ..., n (inclusive)
for x in array { ... }     // each element, in order (arrays and Vec); moves it
for x in &array { ... }    // the same, and it stays usable
```

Both are desugared into a block and a `while` loop, so `break` and `continue`
work (the counter advances before the body), the loop variable is scoped to
the loop, and the loop is a candidate for parallelization like any other.
`if`/`while` conditions must be `bool`. A function whose return type is not `()`
must return on every control path (checked structurally on the last statement).

## 13. Ownership

Values of struct and array type have move semantics:

- Reading a variable of non-`Copy` type as a value moves it; any later use is a
  compile error (`use of moved value`).
- Assigning to a variable re-initialises it.
- Reading through a place (`a[i]`, `p.x`) does **not** move the container.
- Primitives, `bool`, `str` and arrays of `Copy` elements are `Copy`.
- Branches merge conservatively: if any path moved a value, it counts as moved
  afterwards.

References (`&T`, `&mut T`) borrow instead of moving: see §5.
A `String`
passed to a `str` parameter is a borrowed view and is not moved either. A function whose result, or
whose `&mut` parameter, could still have that view afterwards takes none: `E_BORROW`. If only a function that is kept
there could have it, that is an error only when the text can reach a closure, in what is called or in what that calls.
A method that may change its receiver cannot be given a view of the receiver's own
text: write `d.add(d.text.clone())`.
Shared scalar views follow the single-origin rule in §5. Saanru infers their
origin from the shared parameter.

## 14. Contracts

```
fn f(x: i64) -> i64
    requires { x > 0 }
    ensures  { result >= x }
{ ... }
```

- `requires` is checked on entry, `ensures` on exit with `result` bound to the
  return value. Both must be `bool`.
- Contracts may appear in any order and multiple times.
- `saanru contracts file.snru` prints each contract as `proved` (discharged at
  compile time) or `runtime-checked`. Proved clauses name the rule: `proved:
  constant` for constant `true`, `proved: interval` when the interval analysis
  alone suffices, and `proved: linear` when the Fourier-Motzkin prover was
  needed. `--json` prints one JSON object per clause with
  `file`, `line`, `col`, `fn`, `kind`, `text`, `status`, `rule`, `role` and `id`. An `ensures` clause is proved when
  constant evaluation, the range analysis (intervals with path refinement and
  loop invariants) or a small linear-arithmetic prover shows it holds on every
  return path; `requires` clauses are assumed by the analysis.
- The linear prover checks whether the assumptions (intervals, `a <= b` and
  `a < b` facts, branch conditions) together with the negation of a clause are
  infeasible over the rationals by Fourier-Motzkin elimination. Rational
  infeasibility implies integer infeasibility, so its proofs are sound; when
  it cannot decide, the clause stays `runtime-checked`. It handles goals such
  as `result == a + b`, `result >= b` given `a >= 0`, `b >= a + 1` given
  `a < b`, or `a + b == b + a`.
- Integer refinements: `x < y` is recorded as the strict fact `x < y` (i.e.
  `x <= y - 1`), and refining `x != 0` tightens an interval that touches
  zero (`x >= 0 && x != 0` becomes `x >= 1`). Non-strict assumptions never
  prove strict conclusions.
- A proof counts only when a separate checker accepts it; the same checker decides
  which array bounds and overflow checks are left out. `saanru proofs file.snru` shows
  each obligation, its stable ID and what its proof rests on, and can write and
  re-check evidence (TRUST.md, "How a proof is checked").
- Clauses about what data contains are proved by following the functions they use:

  ```saanru
  enum Tree { Leaf, Node(Tree, i64, Tree) }

  fn sorted(t: &Tree, lo: i64, hi: i64) -> bool {
      match t {
          Tree::Leaf => true,
          Tree::Node(l, v, r) => lo <= v && v <= hi && sorted(&l, lo, v) && sorted(&r, v, hi),
      }
  }

  fn insert(t: Tree, x: i64, lo: i64, hi: i64) -> Tree
      requires { sorted(&t, lo, hi) && lo <= x && x <= hi }
      ensures { sorted(&result, lo, hi) }       // proved
  { ... }
  ```

  This works for functions like `sorted`: no loops, assignments or effects;
  parameters and result of integers, `bool`, tuples, structs and enums (also by
  `&`); `+ - *`, comparisons, `min`, `max`, `abs`, `if`, `match` and other such
  functions, but no guards. If one gets back to itself, it has to take one value apart in every
  call, as in [LAWS.md](LAWS.md). A claim about all of a tree is written as such a
  function; there are no quantifiers. The compiler replaces a call by what the
  definition says as soon as the `match` or `if` in it is decided. Induction comes
  from the `ensures` of the recursive call. What it does not find by itself is a
  second induction, such as "sorted between 1 and 5 is also sorted between 0 and
  9": state it as the `ensures` of a function that is called where it is needed.
  Give the function `ensures { result >= 0 }` when a proof needs that, too.
- "Proved" means that a clause is true whenever its evaluation comes to an end. It is
  still evaluated in checked builds, and may itself stop with an overflow, or use up
  the stack for very deep data.
- `saanru check --require-proved` (also `saanru build --require-proved`) turns
  any `ensures` clause or call obligation that is only `runtime-checked` into
  a compile error with code `E_UNPROVED_CONTRACT`.
- **Modular preconditions**: at each call to a function with `requires`, the
  compiler checks the precondition against the caller's abstract state. It
  reports a `caller -> callee call` obligation in `saanru contracts`: `proved`
  when the precondition is implied at the call site, `runtime-checked`
  otherwise. A precondition that is provably false at a call site is a compile
  error (`precondition of `f` cannot hold here`).
- `saanru run --no-check` skips runtime contract checks. Bounds and overflow stay
  checked.
- A violated contract is a runtime error and exits with status 2.

## 15. Builtins

A function of the program with the name of a builtin takes its place in the file
that declares it, and is called `self::name` in reports. Other modules and `std` go
on using the builtin.

| Call | Type | Notes |
|---|---|---|
| `print(v)` | `()` | prints without newline |
| `println([v])` | `()` | prints with newline |
| `len(a)` | `i64` | array length or string byte length |
| `sqrt(x) floor(x) sin(x) cos(x)` | `f64` | |
| `pow(a, b)` | `f64` | |
| `abs(x)` | numeric | |
| `min(a, b) max(a, b)` | numeric | |
| `hash(x)` | `i64` | equal for equal values; `x` is made of whole numbers, `bool` and text |

Printing: integers in decimal, booleans as `true`/`false`, strings as their
raw bytes, and floats with exactly six fractional digits (as C's `%.6f`), or as `nan`,
`inf` and `-inf`.
Both backends print identically by construction. Text elements in an array print without
quotes. For example, the arrays `["a, b"]` and `["a", "b"]` both display as `[a, b]`.
For a byte stream that another program can parse, the registry JSON package's
`Value::to_text()` quotes strings and preserves array boundaries.

`print` and `println` take values, not a template. A literal with `{}` in it that
comes first, with more values after it, is an error, since the braces would be
printed: write `println(f"{a} is {b}")`. `format` only reads what is in
its brackets, as `println` does: `a` and `b` can be used again. A value with a `Vec`, a `Buffer`
or a function in it cannot be printed; print the elements in a loop.

### Python and JavaScript

This is the reference. [INTEROP.md](INTEROP.md) has examples, the cost of a call, and how to install
packages.

```
useDecl     := "use" source "::" part ("::" part)* ("as" name)? ";"
source      := "python" | "npm" | "node" | "js"
part        := name | string
externDecl  := "extern" "python" "{" python "}"
             | "extern" "js" "{" javascript "}"
             | "extern" "python" "async"? "fn" name "(" params ")" ("->" type)? contracts
               ( "{" python "}" | "=" name ("." name)* ";" )
             | "extern" "js" "async"? "fn" (the same, with javascript)
argument    := expr | name "=" expr
```

`python::a::b` is the name `b` in the module `a`, or the module `a.b`; a single name that is no module is a
builtin function. `npm::x` is the package, `node::x` the module that comes with Node.js, and `js::X` a
global name of JavaScript. A module is loaded at the first use. `mod` with one of these names takes its place.

**Operations.** A `Py` or a `Js` takes every call, method, field, index, arithmetic, bitwise or comparison
operator, unary `-` and `!`, `len`, `print`, `for`, and stands where a `bool` is needed in `if`, `while`, `!`,
`&&` and `||`. Each does what the other language does for it, and its result is an object again, or a `bool`
for `!`, or an `i64` for `len`. `==` is `===` in JavaScript, and `f.new(..)` is `new f(..)`. The
other operand can be any value that converts. `x.f = v`, `x[k] = v` and `x.f += v` change the object. Objects
are `Copy`: every copy is the same object. They cannot be hashed, or matched with patterns.

**Evaluation order.** Left to right, as elsewhere: the object, then each argument or index, then the
operation. In `x[i] = v` the index comes before the value. Named arguments come last and are evaluated in the
order they are written. `&&` and `||` short-circuit, and are `bool`, not one of the objects.

**From Saanru.** An argument, an operand or a value that is stored is converted by its type:

| Saanru | Python | JavaScript |
|---|---|---|
| integers | `int` | `number` from -2^53 to 2^53, else `bigint` |
| `f32`, `f64` | `float` | `number` |
| `bool` | `bool` | `boolean` |
| `str`, `String`, `CStr` | `str`; bytes that are no UTF-8 as with `surrogateescape` | `string` |
| `()` | `None` | `undefined` |
| `Maybe<T>` | the value, or `None` | the value, or `undefined` |
| `[T; N]`, `Vec<T>` | `list` | `Array` |
| `(A, B)` | `tuple` | `Array` |
| `Map<K, V>` | `dict` | object if `K` is text, else `Map` |
| `Set<T>` | `set` | `Set` |
| struct | `dict` of its fields | object |
| enum without values | the name of the variant | the name of the variant |
| function value | a callable | a function |
| `&v` of a `Vec` of numbers | read-only `memoryview` of its memory | typed array, a copy |
| `&mut v` of a `Vec` of numbers | writable `memoryview` of its memory | typed array of its memory |
| `Py`, `Js` | the object | the object |

A `Py` cannot be given to JavaScript, nor a `Js` to Python. An enum whose variants have values, a `Buffer`, a
`dyn` value and an `extern type` cannot be given to either (`E_CHECK`).

**To Saanru.** An object is converted where a type of Saanru is expected: a `let` with a type, an argument, a
field, a result, an operand of a Saanru operator that needs it, or with `as T`. The same table applies from right
to left, and these are taken as well:

- an `int` for a float, and a `bool` for an integer, in Python, and a `bigint` for either in JavaScript;
- `bytes` for text in Python, and a `Uint8Array` in JavaScript;
- anything that can be iterated for a `Vec`, and arrays of numbers through their buffer;
- an object with attributes for a struct. A field that is missing or `None` is `Maybe::No` when the field is a
  `Maybe`, else an error. Fields that the struct does not have are ignored;
- `null` for `()` and `Maybe::No` in JavaScript.

An integer has to be whole and in the range of its type, a float is never rounded to one, and a tuple or an
array has to have the exact length. What does not fit is an exception of its own, with the place inside of the
value: `expected u8, found 410 at .age`.

**Errors.** `e?` after an operation gives `Result::Err(text)` to the caller when an exception was thrown
anywhere in the chain `e`, and so does an `e` where a `Result<T, String>` is expected. The text is
`TYPE: MESSAGE`. An error in an argument of Saanru is not part of the chain. Without either it is a run-time
error, `E_RUNTIME_PYTHON` or `E_RUNTIME_JAVASCRIPT`, at the operation. In the other direction, a function value
that returns `Result::Err(e)` raises `RuntimeError`, or throws an `Error`. A run-time error of Saanru
in such a function ends the program there. Inside of a `std::task::attempt` or a library it is an exception
in the other language first, and then the same error again after the operation, also when it was caught
there.

**Functions.** The body of an `extern python fn` or `extern js fn` is text of that language up to its closing
brace. The parameters have their names there. The call converts the arguments and the result by the declared
types. `requires` and `ensures` are checked by Saanru, and never proved from the body. With type
parameters, `extern python fn first<T>(all: Vec<T>) -> T`, each call converts by the types that it has. The
result can be no reference (`E_UNSUPPORTED`). In an `impl`, `&self` is a parameter
`self`. The blocks and functions of one file are one module of that language, in the order of the file.
It is loaded once, when the program first calls one of its functions.

**Waiting.** `x.await` on a coroutine, a future or a Promise gives its result, and other tasks of the thread
go on meanwhile. An `extern python async fn` or `extern js async fn` returns a `Task`.

**Threads.** A `Py` or `Js` stays on its thread (`E_THREAD`). Every thread can use Python. Only the thread of
`main` can use JavaScript.

**Effects.** `python` and `javascript`. Such code never counts as pure, is not run on several threads by
`--parallel`, and cannot be used in a contract. The interpreter stops at the first operation, with
`E_RUNTIME_UNSUPPORTED`.

### Rust

This is the reference. [INTEROP.md](INTEROP.md#rust) has examples, the modules for crates, and the cost of a call.

```
externDecl := "extern" "rust" "{" rust "}"
            | "extern" "rust" "async"? "fn" name typeParams? "(" params ")" ("->" type)? borrows? contracts
              ( "{" rust "}" | "=" path ";" )
            | "extern" "rust" "type" Name "=" rustType ";"
            | "extern" "rust" "struct" Name "=" path "{" fields "}"
            | "extern" "rust" "enum" Name "=" path "{" variants "}"
borrows    := "borrows" "{" (name ("," name)*)? "}"
```

`rust::a::b` is the name `b` in the module that `saanru install rust` has written for the crate `a`, in
`.saanru/rust/a/mod.snru`. Nothing declares these modules. `mod rust;` takes their place.

**Code.** The blocks and the bodies in one file are one module of Rust, at the lines they have in the file. The
crates of the project are in scope, and the types of the program that its functions use, by their short
names. `saanru build` gives this to rustc, whose errors are `E_CODEGEN` at the place in the file; `saanru check`
does not look into it. In a body, `?` turns an error that can be displayed into the `String` of a
`Result<T, String>`, and `println!` writes where Saanru does.

**Types.** A parameter or a result can be a number, `bool`, `String`, `()`, an array, a tuple of up to six,
`Vec`, `Map`, `Set`, `Maybe`, `Result<T, String>`, a struct or enum of the program without type
parameters, or a type of Rust, and any of these in one another. Rust has them as `String`, `()`, `[T; N]`, `(A, B)`,
`Vec`, `HashMap`, `HashSet`, `Option`, `Result<T, saanru::Error>`, and a struct or enum with the same name and parts. A
parameter can also be:

| Saanru | Rust | |
|---|---|---|
| `str` | `&str` | text that is no UTF-8 is a run-time error |
| `&T` | `&T` | a list of numbers, a text and a type of Rust are not copied |
| `&mut T` | `&mut T` | the new value is there after the call; not for arrays and tuples |
| `&Vec<u8>` | `&Vec<u8>` | a `str` or `String` can be the argument, and is lent as its bytes |
| `fn(A) -> B` | `impl Fn(A) -> B + Clone` | `A` can be a `str`, or a `&T` that is lent for that call |

Other references cannot be results, and what has no counterpart is `E_CHECK`.

**A type of Rust.** `extern rust type T = path;` is a value that only Rust looks into. It moves, is lent with `&`
and dropped by Rust when its variable ends. It has no fields, cannot be compared or hashed, and stays
on its thread (`E_THREAD`). `println` shows it if it has a method `to_string(&self) -> String`. Reading one out of
a `Vec` or a field gives the same value again, not a copy. A
function that takes it by value takes it from all of these: using it later is a run-time error.
A function that has a `&mut T` alone and returns a `T` can return that one again, as `fn add(&mut self) -> &mut Self` does.

**What a result refers to.** A type with a lifetime is written with `'static`, `= regex::Match<'static>`. What it is made of
has to stay: a result with such a type keeps the parameters that were lent to its function, or only those in
`borrows { }`. Saanru keeps their owners until the result is dropped. A value of Rust that something else
refers to cannot be lent as `&mut` or given away before that: this is a run-time error. What a function of Saanru makes from a `&T` that Rust has lent to it cannot
outlive that call, which is checked when it returns.

**Structs and enums** that are declared with `extern rust struct` or `enum` have all the public parts of the one in Rust,
with the types of the table, and are converted at each call. A part `_0` is the first one of a tuple struct.

**Type parameters.** `extern rust fn f<T>(x: &T) -> String` is compiled once for each type it is called with, which
is `T` in its body. So the body needs no bounds, and what the type lacks is an error of rustc at the declaration.

**Waiting.** A body with `.await` in it, or a path to a function that gives a future, makes the call wait for the result, and
other tasks of the thread go on meanwhile. `extern rust async fn` returns a `Task<T>`; it can take no references. The
future is polled on the stack of its task. If a crate of the project uses tokio with its feature `rt`, functions find a runtime
of it. A future is dropped when its task has to stop.

**Errors.** A panic is a run-time error with the kind `rust`, `E_RUNTIME_RUST`, at the declaration, with the place of the
panic in its text. An `Err` from a function of Saanru is that function's result in Rust.

**Contracts and effects.** `requires` and `ensures` are checked by Saanru, and never proved from the body. The effect is
`extern`, with the path of the import. Such a call never counts as pure, and the interpreter stops at
it with `E_RUNTIME_UNSUPPORTED`.

### Handles of C

```
externDecl := "extern" "type" Name "{" ("clone" ":" name ",")? "drop" ":" name "}"
```

An `extern type` is a pointer that a C library made and that Saanru frees, with the function after `drop`, when
its variable ends. It moves like a `String` and has no fields. With `clone`, a function that adds an owner,
it can be copied. [FFI.md](FFI.md#handles) has the details.

## 16. Targets

`saanru build --target <triple>` selects the target architecture. Because the
backend emits C, targets are exactly those the C compiler supports:

| Triple | Toolchain flags |
|---|---|
| `aarch64-apple-darwin`, `arm64-apple-darwin` | `-arch arm64` (macOS host) |
| `x86_64-apple-darwin` | `-arch x86_64` (macOS host) |
| `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu` | `--target=<triple>` + a cross toolchain |
| `x86_64-unknown-linux-musl`, `aarch64-unknown-linux-musl` | as above, `--static` allowed |

Unknown triples are rejected. `CC` names another C compiler, without flags;
those go in `--cc-flags`.
Cross-compiling to Linux from macOS additionally needs the target's C
toolchain and sysroot installed. `tests/linux_check.sh` verifies the emitted C
by compiling and running it on Linux (aarch64) inside a container: 49/49
programs matched the host outputs. The emitted C defines `_POSIX_C_SOURCE
200809L` so POSIX functions are declared under strict C11.

## 17. Testing

`saanru test [file.snru] [--json]` runs every zero-argument function whose name
starts with `test_` (in the root module or any module). A test passes when it
returns `true` or `()`, fails when it returns `false` or hits a runtime error
(e.g. a failing `assert`). Tests run as native code, each in its own process, or
in the interpreter with `--interp`. It prints one line per test, a summary, and exits 1
if anything failed. Test files need no `main`. `--json` prints one JSON object
per test plus a final `{"tests": N, "failed": M}`.

`--list` prints the qualified names after checking the program. `--filter <text>`
selects a case-sensitive substring of the qualified name, and `--exact` with
the filter selects the whole name. Listing an empty selection succeeds. Running
a filtered selection with no matches exits 1.

## 18. Language server

`saanru lsp` uses stdio and full-document sync. It publishes diagnostics and provides hover
and definition for top-level declarations. `textDocument/documentSymbol` returns flat symbol
locations for parsed declarations and methods in the open document. `textDocument/foldingRange`
returns complete multiline brace blocks in that buffer. Both return an empty array for a
closed document. Lines and UTF-16 character offsets start at zero. Lifecycle messages are
`initialize`, `shutdown` and `exit`. `textDocument/prepareRename` and
`textDocument/rename` identify Saanru free functions and constants by their bindings in
the entry's module graph. Rename returns a checked workspace edit over the current
buffers. Clients that advertise `workspaceEdit.documentChanges` receive document versions.

## 19. Watching

`saanru check --watch file.snru` runs the same check, with the same policies and
output, whenever the file, a module it imports or `saanru.toml` changes, and
reports each check's duration and the edit-to-diagnostic latency. It exits
when `--max-checks N` checks have run (used by the test suite) or on
interrupt.

## 20. Formatting

`saanru fmt file.snru` prints a canonically formatted program; `--write` rewrites
the file. Formatting is idempotent and never changes behaviour (both are
property-tested). Comments are preserved by re-attaching them to the following
node, so their exact placement may shift.

## 21. Backends

There are two, and they must agree:

- **The interpreter** (`saanru run --interp`) is the reference semantics.
- **The C backend** (`saanru run file.snru`, `saanru build file.snru -o out`) emits portable C11 and
  compiles it with `$CC` (default `cc`, `-O2`). Arrays and structs map to C
  structs so value semantics come from C's struct assignment.

`saanru build` accepts `--opt-level <0-3|s>`, `--native`, `--lto`,
`--cc-flags "<flags>"` to tune the C compiler invocation, `--memoize` to cache
pure, self-recursive functions, and `--parallel` to run independent loops on
several threads (both described below). `--gpu` runs named functions on the
GPU ([GPU.md](GPU.md)).

By default both check contracts and bounds at run time, and integer overflow is
an error. Native code omits the array bounds checks and integer overflow checks
that are proved unnecessary; the interpreter keeps them. `saanru run --no-check`
leaves out the contracts, in both backends, and nothing else. `saanru build
--no-check` also leaves out overflow checks and the bounds checks of arrays:
overflow wraps (the C compiler gets `-fwrapv`, so signed overflow stays defined)
and an index outside an array is undefined behaviour. Division by zero and the
bounds of `Vec` and `Buffer` are still checked. `tests/run.sh` runs every test
program through both backends and diffs the output.

Memoization (`--memoize`): a function is memoized when it is pure (it never
prints, directly or transitively - Saanru has no other effects or global
mutable state), self-recursive, takes 1-4 integer or bool parameters, returns
an integer or bool, and has no contracts. Results are cached in a
direct-mapped table of 4096 entries per function with exact comparison of
every parameter, so a collision causes recomputation, never an incorrect
result.

Auto-parallelization (`--parallel`): a `while i < bound` loop is split across
threads only when every variable written in its body is the induction
variable (written exactly once, as `i = i + 1`), declared inside the body, or
an integer reduction `acc = acc <op> e` (op in `+ * & |`, associative, and
every read of `acc` is inside such a statement); and the body has no effects,
no `break`/`continue`/`return`, no writes through an index or field of an outer
variable (except disjoint element writes `a[i] = v`, where `a` is a `&mut`
handle or `Buffer`, `i` is the induction variable and the only other accesses
to `a` are reads of the same element `a[i]`; `buffer_set` and `buffer_get` count
alike), no other use of outer storage than reading it, and no shadowing of outer
names. A loop runs serially when, as it starts, a second handle leads to storage
that it writes. `bound` must not depend on anything
the loop writes. Each thread accumulates reductions privately and the results
are combined in the original order-independent operator; `SAANRU_THREADS`
overrides the thread count (default: online CPUs, capped at 64), and loops
under 64 iterations run serially. Anything not provably independent runs
serially. An error is the one that a single thread finds first. When a sum or product
comes so near the ends of `i64` that a single thread might have an overflow on the way, the loop
runs again on one thread to find out; so a loop with such a sum that also computes
elements from what they were, as in `a[i] = a[i] + 1`, runs serially, unless it is proved that nothing overflows.

`--parallel` also runs recursion on several threads. No annotation is needed:

```saanru
fn sum(t: &Tree) -> i64 {
    match t {
        Tree::Leaf(v) => v,
        Tree::Branch(l, r) => sum(&l) + sum(&r),
    }
}
```

A function qualifies when it has no effects and calls itself, directly or by way
of other functions, at least twice where neither call needs the other's result:
as operands of one operator (not `&&` or `||`), as arguments of one call or
literal, or in `let`s and calls that follow each other. The calls may read
storage that existed before them, and change what they get as `&mut` if it is a
variable of numbers, `bool`, structs, arrays or enums that nothing beside the
call uses:

```saanru
fn count(t: &Tree, c: &mut Count) {
    let mut l = Count { leaves: 0 };
    let mut r = Count { leaves: 0 };
    match t {
        Tree::Leaf(v) => { c.leaves = c.leaves + 1; }
        Tree::Branch(a, b) => {
            count(&a, &mut l);      // side by side
            count(&b, &mut r);
            c.leaves = c.leaves + l.leaves + r.leaves;
        }
    }
}
```

Two fields of one variable do not count as separate. A function that changes a
shared buffer, or whose second call depends on the first, runs serially. So does everything in `--library` and
`--memoize` builds.

The result is that of the serial program. If several calls fail, the error
reported is the one the serial program would have stopped at. Work starts on the
calling thread, and more threads join the longer the first calls take: from
about 0.1 ms on, one more for every 0.4 ms. Finding that out costs some tens of
nanoseconds per call from outside, which only shows in a program that makes
millions of tiny ones. Tasks can use more stack than the serial
program, so recursion that nearly fills the stack may overflow with
`--parallel`.

Both backends hold every integer in 64 bits, signed ones and those narrower than
`u64` with a sign. A value that would leave its type traps.

### String and IO builtins

`str` is an immutable borrowed string (a literal). `String` is an owned,
growable, heap-allocated string with move semantics.

| Call | Type |
|---|---|
| `str_new()` | `String` |
| `str_from(s)` | `String` |
| `str_push(s, t)` | `String` (consumes `s`); as a statement, appends to the place `s` |
| `str_concat(a, b)` | `String` (consumes both) |
| `str_len(s)` | `i64` |
| `str_slice(s, start, end)` | `String` |
| `str_byte(s, i)` | `u8` |
| `str_find(s, needle[, from])` | `i64`: the first place at `from` or after it, or -1 |
| `str_contains(s, needle)` | `bool` |
| `str_eq(a, b)` | `bool` |
| `str_upper(s)` `str_lower(s)` `str_trim(s)` | `String` |
| `str_parse_int(s)` `str_parse_float(s)` | `i64`, `f64` (runtime error if invalid) |
| `int_to_str(n)` `float_to_str(x[, decimals])` `float_shortest(x)` | `String` |
| `arg_count()` `arg(i)` | `i64`, `str` |
| `env(name)` | `String` (empty when unset) |
| `stdin_read_all()` | `String` - everything left on stdin; runtime error if it cannot be read |
| `assert(cond, msg)` | `()` - runtime error with `msg` when `cond` is false; `msg` is evaluated only then |
| `exec(cmd)` `exec_status(cmd)` | `String` (stdout) / `i64` (exit status) - runs `cmd` with `sh -c` |
| `clock_ms()` `monotonic_ms()` `sleep_ms(ms)` | wall-clock milliseconds, monotonic milliseconds, sleep |
| `rand_i64(lo, hi)` | `i64` in `[lo, hi)` |
| `process_id()` | `i64` process id |
| `spawn(f)` | `Thread` - runs the zero-argument closure on another thread |
| `join(t)`, `t.await` | `()` - waits for a thread to finish; with `.await` other tasks go on meanwhile |

### Concurrency

`spawn(f: fn()) -> Thread` starts a new OS thread that runs `f`; `join(t)`
waits for it, and does not let other [tasks](#tasks) of its own thread go on. `t.await` waits
for it as for a task: the others go on. So what blocks, such as a call of C that takes long, can be on a
thread, while a window or a server goes on:

```saanru fragment
async fn load(path: String) -> i64 {
    let mut found = 0;
    {
        let to = &mut found;
        let t = spawn(|| { to = decode(cstr_from(path)); });    // an `extern fn` that blocks
        t.await;
    }
    found
}
```

`std::task::on_thread(|| -> i64 { decode(cstr_from(path)) })` does the same in one call, and gives a `Task`. Its closure cannot
borrow.

Either one consumes `t`. The C
backend uses pthreads. The interpreter is single-threaded
(Rust `Rc` values cannot cross threads), so it runs the closure immediately
when `spawn` is called and `join` returns at once; `t.await` gives the other tasks a turn. For race-free programs the
observable result is the same. Programs whose output depends on thread
interleaving, or on how much other tasks do until a thread ends, are not portable between the backends.

Safe Saanru has no data races. Variables follow the borrow rules: a `&mut` belongs
to one thread, and nobody writes what is lent with `&`. Copies of a `Buffer` or
`Vec` share their elements otherwise, but never with another thread:

- What moves into a thread, or is lent to it with `&mut`, gets storage of its own
  when the thread starts, if another handle leads to the same storage. Writes by
  the thread do not show in older copies, nor the other way round.
- What is lent with `&` is copied for the thread. The compiler leaves the copy out
  when the storage has one handle, and the thread, and the code up to its `join`,
  only read it: indexing, `len`, methods and functions that do no more than that. Where
  another task could have a turn before the `join`, and with `t.await`, there is a copy.
  Threads that read one large `Vec` then share it.
- A function value whose type could hide shared storage or a `&mut` cannot be
  given to a thread (`E_THREAD`); write the closure in the `spawn` call. Neither
  can a struct that holds a reference.
- `rand_i64`, the tables of `--memoize` and the tasks are separate in each thread.

A `std::task::Port<T>` is a queue between threads: `port.send(x)` moves `x` to the thread that calls
`port.receive()`, or copies it whole if another handle leads to a part of it. `T` can be what a thread can be given. A thread gets a
port by its `clone()`. C gets one as `&Port<i64>`, `&Port<f64>` or `&Port<String>` and can send from any thread
([INTEROP.md](INTEROP.md#messages-from-other-threads)). While another thread or C has a port, a task that waits
there is no deadlock. The functions are in [STDLIB.md](STDLIB.md#ports).

What C code does with its own memory, or through a `Ptr`, is up to that code. Lines
that threads print at the same time may mix.
The `Thread` handle cannot be copied. A thread that is never joined runs to its end, unless the program ends first. As a
statement, `spawn(|| { ... });` leaves nothing behind then; a handle that is kept but never joined holds
the stack of its thread until the program ends.
| `file_read(path)` `file_write(path, contents)` `file_exists(path)` | `String`, `bool`, `bool` |
| `file_read(path, from[, size[, end]])` | `String` - from byte `from` on, at least `size` bytes and then up to the next `end`, which is `"\n"` unless given; with `""`, up to the end of the character. Empty at the end of the file. Reading on where a piece ended reads the same file, even if its name belongs to another one by then |
| `file_append(path, contents)` `remove_file(path)` `create_dir(path)` | `bool` |
| `list_dir(path)` | `String` - entries sorted, one per line (empty when the directory cannot be read) |
| `file_size(path)` | `i64` bytes, or `-1` when the path does not exist |
| `is_file(path)` `is_dir(path)` | `bool` |
| `read_line()` | `String` - the next line of stdin without its end, empty also at the end of stdin; runtime error if it cannot be read. `Reader` of `std::io` has a result for each: [STDLIB.md](STDLIB.md#stdio) |
| `ptr_offset(p, bytes)` `ptr_read_i64(p)` `ptr_read_ptr(p)` `ptr_read_str(p)` | unsafe reads through a `Ptr` |
| `buffer_ptr(b)` | `Ptr` to a `Buffer`'s first element |
| `format(template, args)` | `String` - `{}` is replaced in order from an array of `String`, and `{:>5}` with a layout (§11); `{{` and `}}` are literal braces |

A `String`, or a reference to one, may be passed where a `str` is expected (the
callee only reads it and cannot store it), so `str_find(s, "x")` and
`str_find(&s, "x")` work with `s: String`, and the
read-only string builtins (`str_len`, `str_find`, `str_contains`, `str_eq`,
`str_slice`, `str_upper`, `str_lower`, `str_trim`, `str_parse_int`, `str_parse_float`,
`file_write`, `file_append`) accept both `str` and `String`.

Read-only builtin arguments are borrowed, not moved: `println(s)` and
`str_len(s)` leave `s` usable, and `&s` there means the same as `s`. `str_push`
and `str_concat` consume their arguments because they may reallocate. `a + b` and `f"{a}"` leave theirs. As a
statement of its own, `str_push(s, t);` means `s = str_push(s, t);`, for a
variable, field or element `s`; so does `str_push(&mut s, t);`.

`loop { B }` means `while true { B }`. A function may end in such a loop without
a `return` after it when no `break` leaves the loop. `let _ = e;` evaluates `e`
and declares nothing.

These methods of `String` and `str` are the builtins of the same name:
`len`, `trim`, `upper`, `lower`, `slice`, `byte`, `find`, `contains`, and
`clone` or `to_string` for `str_from`. A method declared in an `impl String`
comes first.

`x.clone()` works on every other value too, except on an `extern type` of C or
Rust that has no `clone`. The copy shares the elements of a `Vec` or `Buffer`, and what a
function or a `dyn` value holds: after `let w = v.clone();`, `w[0] = 1` changes
`v[0]` too. Use `v.slice(0, len(v))` for a new `Vec`. A type's own method `clone`
comes first.
A parameter declared `str` in a user function, method, trait
method or function value is borrowed too: passing a `String` variable (or a
`Vec<String>` element) to `fn width(s: str)` does not move it, so the variable
stays usable afterwards.
Parameters of every other type keep move semantics.

`String` methods can be called on a `str` value (a literal, a `str` constant,
a `str` parameter, a field or an array element), because the callee only reads
it: the receiver is passed as a read-only view.
Because a `str` is an
immutable borrowed view, only `&self` methods are allowed on it: a
`String` method taking `&mut self` or `self` by value is rejected with
`E_BORROW`.

Heap memory is reference-counted and freed deterministically: every variable
of a heap-owning type (String, CStr, Buffer, closures, and aggregates
containing them) owns one reference; passing or copying a value into another
variable, argument, field, element or return value clones it when the source is
a place; and scope exit, assignment and `return` drop every owning variable
exactly once.

Temporaries created inside an expression are dropped too: at a position that
only reads a value (arguments of `print`, comparisons, read-only builtins, a
`match` scrutinee), a fresh owning temporary is bound to a hidden variable and
dropped when the statement ends (or before an early `return`). Loop conditions
create and drop their temporaries on every iteration. When the right-hand side
of `&&` or `||` needs temporaries, they are created and dropped only when that
operand is actually evaluated, preserving short-circuit evaluation.

## 22. Error model

- Compile errors (lex, parse, check) print
  `error[CODE]: ... --> file:line:col` with the source line, and exit with
  status 1. Codes are stable strings such as `E_MOVED_VALUE`,
  `E_TYPE_MISMATCH`, `E_NOT_EXHAUSTIVE`, `E_BORROW`, `E_LITERAL_RANGE`,
  `E_UNKNOWN_NAME`, `E_DUPLICATE`, `E_ARITY`, `E_UNRESOLVED`, `E_LOAD`,
  `E_MONO`, `E_IMMUTABLE`, `E_CANNOT_INFER`, `E_THREAD`, `E_UI`, `E_UI_STYLE`, `E_CONTRACT` (a precondition or
  loop invariant that is false or may be); runtime errors use `E_RUNTIME_BOUNDS`, `E_RUNTIME_OVERFLOW`,
  `E_RUNTIME_DIV_ZERO`, `E_RUNTIME_CONTRACT`, `E_RUNTIME_TYPE`,
  `E_RUNTIME_STACK`, `E_RUNTIME_DEADLOCK`, `E_RUNTIME_PYTHON`, `E_RUNTIME_JAVASCRIPT`, `E_RUNTIME_RUST`,
  `E_RUNTIME_UNSUPPORTED`. `--json` emits the same code in
  a JSON object.
- Runtime errors exit with status 2.
- Otherwise the process exit status is `main`'s integer return value (its low
  byte), in both the interpreter and native builds; a unit `main` exits 0.
- `main` may return a `std::result::Result`. An `Err(e)` prints `error: e` to
  stderr, as `println` would show `e`, and exits with status 1. An `Ok` exits
  with its integer, or 0. The error must be printable; `Maybe` is rejected.
- Kinds: `type`, `bounds`, `division by zero`,
  `overflow`, `contract`, `stack`, `deadlock`, `python`, `javascript`, `unsupported`.

## 23. Not implemented yet

- **Lifetimes**: returned views are limited to §5. Explicit lifetime annotations,
  returned aggregates holding references and references in array elements are
  unsupported. References in structs are checked at the scope where they are created.
- **Traits**: no associated types or constants; generic trait objects
  (`dyn Trait<T>`) are not supported; `dyn` values cannot be compared; no
  printing restrictions beyond the C backend's formatting.
- **Types**: no unions, no explicit pointer types in the language (FFI uses
  `Ptr`), no generics on traits or on enums' methods beyond implementations,
  no `impl` for primitive numeric types (only `String`).
- **Memory**: reference counting frees values at scope exit and for dropped
  temporaries, including temporaries on the right-hand side of `&&` / `||`
  (compiled into a helper so they are created and dropped only when that
  operand is evaluated); there are no user-defined destructors: a method `drop` that nothing calls
  is an error. An [`extern type`](#handles-of-c) names the function of C that frees it, and
  `std::task::finally` runs a function after some work, also after an error.
- **Concurrency**: tasks run on one thread. Threads have ports between them, and no locks. A task is cancelled only where it allows that: a `std::task::Scope` stops its
  jobs between two turns, and an async worker when it looks at its `CancelToken` or waits
  for input. `Scope::race` ends with the first job that succeeds. There is no `select`
  over channels and ports, or over tasks that already run.
  The interpreter runs a spawned closure to its end where it is spawned.
- **Python and JavaScript**: no type stubs, no subclasses in Saanru of their classes, and
  no JavaScript in a library or on a second thread.
- **Windows**: `std::ui::run` works on macOS and Linux only. What a function in a
  field of the model does in a `view` is not checked ([UI_DESIGN.md](UI_DESIGN.md)).
- **Packages**: one version of each in a program; no optional packages and none
  only for tests; no signatures ([PACKAGES.md](PACKAGES.md)).
- **Verification**: contracts are proved by interval analysis, a small
  linear-arithmetic prover, and an optional external SMT solver (used when
  `SAANRU_SMT` names a solver or `z3` is on `PATH`). A separate checker confirms
  the proofs of the first two; it has no mechanized soundness proof itself.
- **Targets**: cross-compiling to Linux from macOS needs a Linux toolchain;
  running the non-native macOS architecture needs Rosetta.

## Value-dependent contracts

See [refinements and finite universal checks](REFINEMENTS.md) for parameter and result constraints on concrete free functions.
