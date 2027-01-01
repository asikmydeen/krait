# Saanru standard library and builtins

The standard library is ordinary Saanru code in `std/`, imported with `mod std;`.
Builtins are functions the compiler knows natively. Both backends (interpreter
and C) implement the same set, and `tests/run.sh` requires identical output.

Throughout this page: `String` is an owned heap string, `str` is a borrowed
view. A `String` may be passed wherever a `str` is expected, and a `str`
literal may be passed to most builtins that take a string. Risky indices and
string operations fail at run time (exit status 2), not by returning sentinel
values, unless noted.

## Using the standard library

```saanru
mod std;

fn main() {
    let mut v = std::vec::new<i64>(4, 0);
    v.push(10);
    v.push(20);
    println(v[0] + v[1]);
}
```

## `std::vec`

```saanru
// fragment
struct Vec<T> {
    buf: Buffer<T>,   // heap storage
    len: i64,         // logical length
    cap: i64,         // capacity
}
```

`Vec` supports indexing (`v[i]` reads, `v[i] = x` writes), `len(v)` (the logical
length), and `for x in v` (iterates and moves the vector; `for x in &v` keeps it). An index must be below
the length, whatever the capacity; otherwise the program stops with a run-time
error.

Free functions:

| Function | Meaning |
|---|---|
| `std::vec::empty<T>() -> Vec<T>`, `Vec::new()` | new, empty vector that allocates on the first `push`; `T` comes from the context, or from the first use that needs one type |
| `std::vec::new<T>(cap: i64, seed: T) -> Vec<T>` | new vector with capacity `cap` (at least 1), empty; `seed` gives the element type and fills unused storage |

Methods on `Vec<T>` (generic):

| Method | Meaning |
|---|---|
| `len() -> i64` | number of elements |
| `capacity() -> i64` | allocated capacity |
| `is_empty() -> bool` | `len() == 0` |
| `get(i) -> T` | element at `i`; run-time error when out of bounds |
| `set(i, x)` | replace element at `i`; run-time error when out of bounds |
| `push(x)` | append, growing by doubling |
| `pop() -> T` | remove and return the last element; error when empty |
| `remove(i) -> T` | remove and return the element at `i`, moving those behind it up by one; run-time error when out of bounds |
| `v.try_get(i) -> std::result::Maybe<T>` | the element, or `Maybe::No` when there is none |
| `v.try_pop() -> std::result::Maybe<T>` | `pop`, or `Maybe::No` when empty |
| `first() -> T` / `last() -> T` | element 0 / element `len-1`; error when empty |
| `clear()` | set length to 0 (capacity kept) |
| `extend(other: &Vec<T>)` | append every element of `other` |
| `slice(start: i64, end: i64) -> Vec<T>` | new vector with elements `start` up to (not including) `end` |
| `grow()` | double the capacity and copy the elements |
| `insert(i, x)` | put `x` at `i`, which may be `len()`; those from there on move back by one; run-time error when out of bounds |
| `remove_at(i)` | like `remove`, but gives nothing, and leaves the vector alone when `i` is out of bounds |
| `truncate(end)` | leave out the elements from `end` on |
| `swap(i, j)` | exchange two elements; run-time error when one is out of bounds |
| `reverse()` | reverse in place |
| `contains(x: Lent<T>) -> bool` | whether an element is equal to `x` |
| `index_of(x: Lent<T>) -> i64` | first index of `x`, or -1. The contract `result >= -1` is proved |
| `dedup()` | of equal elements next to each other, keep the first |
| `sort()` | ascending, for numbers and text, which goes by its bytes; stable |
| `sort_by(before: fn(&T, &T) -> bool)` | sort by a function that says whether the first has to come before the second; stable |
| `sort_by_key(key: fn(&T) -> i64)` | ascending by a number; stable |
| `position(is: fn(&T) -> bool) -> Maybe<i64>` | index of the first element for which `is` holds |
| `find(is: fn(&T) -> bool) -> Maybe<T>` | that element |
| `any(is: fn(&T) -> bool) -> bool` / `all(is: fn(&T) -> bool) -> bool` | whether `is` holds for one element / for each |
| `retain(keep: fn(&T) -> bool)` | leave out the elements for which `keep` does not hold |
| `filter(keep: fn(&T) -> bool) -> Vec<T>` | a new vector of those for which it holds |
| `each(f: fn(&T))` | call `f` for every element |
| `map<U>(f: fn(&T) -> U) -> Vec<U>` | new vector of `f(x)` |
| `fold<A>(start: A, f: fn(A, &T) -> A) -> A` | `acc = f(acc, x)` over all elements |

`Lent<T>` is how an element is passed to be looked at: a number as it is, text as a `str`, and a struct or
an enum as `&x`. `contains`, `index_of` and `dedup` need a type with `==`, and `sort` one with `<`. Calling them
for another type is an error. For a type with a `Vec` in it, write `position` with the comparison that you
mean.

```saanru
mod std;
use std::result::Maybe;
use std::vec::Vec;

struct Song { title: String, plays: i64 }

fn main() {
    let mut songs = Vec::new();
    songs.push(Song { title: str_from("Blue"), plays: 3 });
    songs.push(Song { title: str_from("Alba"), plays: 9 });
    songs.push(Song { title: str_from("Coda"), plays: 3 });
    songs.sort_by(|a: &Song, b: &Song| -> bool { a.plays > b.plays || a.plays == b.plays && a.title < b.title });
    println(songs.map(|s: &Song| -> String { s.title }).join(" "));
    match songs.find(|s: &Song| -> bool { s.plays < 5 }) {
        Maybe::Yes(s) => println(s.title),
        Maybe::No => println("none"),
    }
    songs.retain(|s: &Song| -> bool { s.plays != 3 });
    println(songs.len(), songs.contains(&Song { title: str_from("Alba"), plays: 9 }));
}
```

When a function that you give stops with an error and [`attempt`](#stdtask) catches it, the vector is as it
was before: `sort_by`, `sort_by_key` and `retain` work on a copy, which takes room for the elements once more.

`Vec<i64>` also has these. Its `each`, `map`, `filter` and `fold` take functions of an `i64`, not of a `&i64`:

| Method | Meaning |
|---|---|
| `min() -> i64` / `max() -> i64` | smallest / largest element |
| `sum() -> i64` | sum of elements |

`Vec<String>` also has `join(sep: str) -> String`, which concatenates the elements with `sep` between them.

## `std::str` (`String` methods)

| Method | Meaning |
|---|---|
| `len() -> i64` | length in bytes |
| `char_at(i) -> String` | one-byte slice at `i` |
| `index_of(needle: str) -> i64` | first byte offset, or -1 |
| `contains(needle: str) -> bool` | substring test |
| `trim_start() -> String` / `trim_end() -> String` | drop leading / trailing spaces, tabs, newlines, carriage returns |
| `to_upper() -> String` / `to_lower() -> String` | ASCII case conversion |
| `to_int() -> i64` | the number, with spaces around it or not; run-time error when it is not one or does not fit an `i64` |
| `looks_like_int() -> bool` | optional `-` followed by digits |
| `try_to_int() -> std::result::Maybe<i64>` | `Maybe::Yes(n)`, or `Maybe::No` for anything else than an optional `-` and digits, and for a number that does not fit |
| `to_float() -> f64` | the closest `f64` to the number, with spaces around it or not; run-time error when it is not one |
| `looks_like_float() -> bool` | optional `-`, digits with a point before, in or after them or not, and then maybe an exponent such as `e-3` |
| `try_to_float() -> std::result::Maybe<f64>` | `Maybe::Yes(x)`, or `Maybe::No` when it does not look like that |
| `split(sep: str) -> Vec<String>` | split on every occurrence of `sep`; an empty separator yields one part (the whole string) |
| `replace(from: str, to: str) -> String` | replace every occurrence |
| `starts_with(prefix: str) -> bool` / `ends_with(suffix: str) -> bool` | prefix/suffix test |
| `repeat(n: i64) -> String` | concatenate `n` copies |
| `pad_left(width: i64, fill: str) -> String` | left-pad with `fill` to `width` bytes (no-op if already wider) |
| `lines() -> Vec<String>` | the lines, without their `\n`; one at the end starts no further line. A `\r` before it stays, unlike with a [`Reader`](#stdio). `for line in s.lines()` takes one after the other and makes no list |
| `positions(bytes: str, from: i64, to: i64) -> Vec<i64>` | where from `from` up to `to` one of these bytes is, in order. In a long text this finds commas and line breaks much faster than a loop with `byte` |
| `bytes() -> Vec<u8>` | a copy of its bytes |
| `valid_up_to() -> i64` | how many bytes come before the first that is not UTF-8, so `len()` if all of it is. Only a text from outside, such as a file, can have others |

`std::str::from_bytes(bytes: &Vec<u8>) -> Maybe<String>` is the way back: `Maybe::No` when the bytes are not UTF-8.

Text from outside can have bytes that are not UTF-8, such as a `£` in a file in Latin-1. No method stops at
them: `split`, `replace`, `lines` and the others keep them as they are, and a `slice` can begin or end at each.
Only inside a character do `slice` and `char_at` stop.

## `std::map`

`Map<K, V>`, from keys to values. `Map` alone is a `Map<String, i64>`. Keys keep insertion
order. Finding a key takes about the same time however many there are, except in
`remove`, which goes through the whole map. The hash is not meant for keys an attacker
chooses.

A key is made of whole numbers, `bool` and text, also in tuples, arrays, structs and
enums. There is no float in it: two that look alike can differ. A value can be anything.

A key is passed as `Lent<K>`: text as a `str`, so that a literal or a `String`, which stays
yours, will do; numbers and other values that are copied as they are; a struct or an enum
as `&key`. To count words, write `m.insert(word, m.get(word) + 1);`.

| Function / method | Meaning |
|---|---|
| `std::map::new<K, V>() -> Map<K, V>`, `Map::new()` | empty map; the types come from the context or from the first uses |
| `len() -> i64` | number of entries |
| `contains(key: Lent<K>) -> bool` | key present |
| `get(key: Lent<K>) -> V` | value for `key`; when absent, 0 if values are numbers, otherwise a run-time error |
| `get_or(key: Lent<K>, other: V) -> V` | value for `key`, or `other` when absent |
| `try_get(key: Lent<K>) -> std::result::Maybe<V>` | value for `key`, or `Maybe::No` when absent |
| `insert(key: Lent<K>, value: V)` | insert or update; a new key is copied |
| `get_or_insert(key: Lent<K>, value: V) -> V` | value for `key`; when absent, `value` becomes that |
| `remove(key: Lent<K>) -> bool` | remove; returns whether it was present |
| `retain(keep: fn(&K, &V) -> bool)` | leave out the entries for which `keep` does not hold; goes through the map once |
| `each(f: fn(&K, &V))` | call `f` with every key and its value, in insertion order |
| `find(key: Lent<K>) -> i64` | position of `key`, or -1 |
| `key_at(i: i64) -> K` | key at position `i` (insertion order) |
| `value_at(i: i64) -> V` | value at position `i` |
| `keys() -> Vec<K>` | copy of all keys, in insertion order |
| `values() -> Vec<V>` | copy of all values, in insertion order |

What `get` gives is a copy. A `Vec` or another map that is a value shares its elements with
the copy, so put it back after a change, or change it in its place:

```saanru
mod std;
use std::map::Map;
use std::vec::Vec;

fn main() {
    let mut groups = Map::new();
    for word in "one two three".split(" ") {
        let n = word.len();
        let mut group = groups.get_or(n, Vec::new());
        group.push(word);
        groups.insert(n, group);
    }
    let at = groups.find(5);
    groups.values[at].push(str_from("seven"));
    println(groups.get(3).join(","), groups.get(5).join(","));
}
```

## `std::set`

`Set<T>`, backed by the map. `Set` alone is a `Set<String>`. An element is made of what a
key is made of, and passed the same way.

| Function / method | Meaning |
|---|---|
| `std::set::new<T>() -> Set<T>`, `Set::new()` | empty set |
| `insert(key: Lent<T>)` | add; a new element is copied |
| `contains(key: Lent<T>) -> bool` | membership |
| `remove(key: Lent<T>) -> bool` | remove; returns whether it was present |
| `len() -> i64` | size |
| `key_at(i: i64) -> T` | element at insertion position `i` |
| `each(f: fn(&T))` | call `f` for every element, in insertion order |

## `std::result`

```saanru
// fragment
enum Maybe<T> { Yes(T), No }
enum Result<T, E> { Ok(T), Err(E) }

```

| Method of `Maybe<T>` | Meaning |
|---|---|
| `is_yes() -> bool` / `is_no() -> bool` | whether there is a value |
| `unwrap() -> T` | the value; without one the program stops at the call |
| `unwrap_or(other: T) -> T` | the value, or `other` |
| `ok_or(error: E) -> Result<T, E>` | the value, or `error` where there is none |
| `map(f: fn(T) -> U) -> Maybe<U>` | what `f` makes of the value |

| Method of `Result<T, E>` | Meaning |
|---|---|
| `is_ok() -> bool` / `is_err() -> bool` | whether it went well |
| `unwrap() -> T` | the value; with an error the program stops at the call, and says what the error is |
| `unwrap_or(other: T) -> T` | the value, or `other` |
| `ok() -> Maybe<T>` | the value without what went wrong |
| `map(f: fn(T) -> U) -> Result<U, E>` | what `f` makes of the value |
| `map_err(f: fn(E) -> F) -> Result<T, F>` | the same with another error |

`std::result::is_yes(&m)`, `is_ok(&r)`, `ok_or(m, error)` and `map_err(r, f)` are the same as functions.

`Result` and `Maybe` take their type arguments from the context
(`return Maybe::No;`) or explicitly (`Result::Ok<i64, String>(5)`), and are
matched by base name:

```saanru
mod std;
use std::result::Result;

fn main() {
    let r = Result::Ok<i64, String>(5);
    match r {
        Result::Ok(v) => {
            println(v);
        }
        Result::Err(msg) => {
            println(msg);
        }
    }
}
```

`?` passes a failure on to the caller:

```saanru
mod std;
use std::result::{Maybe, Result};

fn parse(s: str) -> Result<i64, String> {
    match s.try_to_int() {
        Maybe::Yes(n) => Result::Ok(n),
        Maybe::No => Result::Err(str_from("not a number")),
    }
}

fn sum(a: str, b: str) -> Result<i64, String> {
    Result::Ok(parse(a)? + parse(b)?)
}

fn main() {
    match sum("1", "x") {
        Result::Ok(n) => println(n),
        Result::Err(e) => println(e),
    }
}
```

`ok_or` and `map_err` make a failure fit the function it is passed on from. A
function that only succeeds or fails returns `Result<(), E>`:

```saanru
mod std;
use std::result::{Maybe, Result};

fn half(n: i64) -> Maybe<i64> {
    if n % 2 == 0 { Maybe::Yes(n / 2) } else { Maybe::No }
}

fn small(n: i64) -> Result<(), i64> {
    if n > 9 { Result::Err(n) } else { Result::Ok(()) }
}

fn too_big(n: i64) -> String { format("{} is too big", [int_to_str(n)]) }

fn check(n: i64) -> Result<(), String> {
    let h = half(n).ok_or("odd")?;
    small(h).map_err(too_big)?;
    Result::Ok(())
}

fn main() {
    println(check(4), check(5), check(50));
}
```

A variant is a function here too: `read(path).map_err(Error::Io)?`, where `Io(String)` is a variant of `Error`.

The error given to `ok_or` is built even when there is a value. A `str` as the error becomes the `String`
that the function returns.

## `std::hash`

| Function | Meaning |
|---|---|
| `sha256(text: str) -> String` | SHA-256 of the bytes of a text, as 64 hexadecimal digits |
| `sha256_bytes(bytes: &Vec<u8>) -> String` | the same of bytes |

`std::hash::sha256(file_read(path))` is what `shasum -a 256` prints for the file, whatever is in it. The file has to
fit into memory. 10 MB take 0.09 s in native code on an M5 Pro (one run); the interpreter is much slower. It is written in
Saanru and does not hide by its time what it hashes. To store passwords, use a function made for that. The builtin
[`hash`](#builtin-functions) is quick and has 64 bits: it is for tables, and anybody can find two texts with the same.

## `std::model`

`explore_i64(initial, max_states, max_transitions, successors, invariant)` walks
the graph supplied by two callbacks. `successors(state) -> Vec<i64>` gives the
outgoing edges in order. `invariant(state) -> bool` checks each newly admitted
state, including the initial state. Supply deterministic callbacks and a complete
list of successors for the model of interest.

| `Outcome` variant | Meaning |
|---|---|
| `Exhausted(counts)` | Every reachable state passed and every outgoing edge was inspected. |
| `Bounded(limit, counts)` | Another distinct state or another edge exceeded the budget. `Limit::States` and `Limit::Transitions` name the budget reached. |
| `Violated(path, counts)` | The invariant returned false. The path lists states from the initial state to the violation, using the fewest edges. Successor order breaks ties. |

`Counts.states` counts distinct admitted states. `Counts.transitions` counts
inspected edges, including duplicates, self-loops and the edge that reveals a
state beyond the state budget. The initial state requires one slot. Zero
transitions suffice for a terminal initial state. Reaching a limit exactly
still allows `Exhausted` if no more work remains. A callback trap propagates.
The budgets cover the walk. A callback still constructs its entire successor
vector when a state is expanded.

```saanru
mod std;
use std::model::{explore_i64, Outcome};
use std::vec::Vec;

fn next(s: i64) -> Vec<i64> {
    let mut out = Vec::new();
    if s < 3 { out.push(s + 1); }
    out
}

fn main() {
    match explore_i64(0, 4, 3, next, |s: i64| -> bool { s <= 3 }) {
        Outcome::Exhausted(counts) => assert(counts.states == 4, "expected four states"),
        _ => assert(false, "walk did not finish"),
    }
}
```

### Named actions and eventual progress

`check_actions(initial, max_states, max_transitions, successors, predicate, property)`
accepts integer state keys. Each key must encode the entire modeled state. The
deterministic successor callback returns a `Vec<Step>`. Use
`std::model::step("deliver", next_state)` to label a transition. The predicate
is a `fn(i64) -> bool`.

- `Property::Always` checks the predicate throughout the reachable graph. A
  violation returns `Witness::Unsafe(path)` with a shortest path.
- `Property::Eventually(names)` checks whether every maximal execution reaches a
  state satisfying the predicate. Exploration stops expanding a path when it
  reaches such a state. A terminal state reached earlier gives
  `Witness::Deadlock(path)`. An infinite counterexample gives
  `Witness::Cycle(path, loop_start)`.
- Supply an empty `Vec<String>` for unrestricted scheduling. Each supplied name
  requires **weak action fairness** on infinite executions. If an action with
  that name is continuously enabled from some point on, a same-named action
  must recur infinitely often. A state enables a name if it has any outgoing
  edge with that name, including edges leading to the goal. Fairness does not
  prescribe which of several edges with the same name to take.

`Verdict::Complete(counts)` establishes the selected property for the supplied
graph and fairness assumptions. `Verdict::Bounded(limit, counts)` is
inconclusive. Budgets count admitted states and inspected transitions. Once
exploration fits, the checker examines strongly connected components in the
goal-avoiding graph. It builds a closed walk that witnesses every requested
fairness condition. Callback execution, graph storage and witness construction
also take resources.

For `Verdict::Violated(witness, counts)`, start replay at `path.initial` and
follow each named `path.steps[i]` to its `state`. In a cycle, repeat the suffix
starting at the edge index `loop_start`. The suffix has at least one edge and
returns to its starting state. This models all paths in the supplied transition
system. The native task scheduler is a separate implementation.

## `std::testing`

`check_i64(seed, trials, low, high, property)` runs a deterministic `fn(i64) -> bool`
on `trials` inputs in the inclusive interval. All four parameters are `i64`.
It requires `trials > 0` and `low <= high`. `Result::Ok(())` means every sample passed.

```saanru
mod std;
use std::result::Result;
use std::testing::check_i64;

fn main() {
    let checked = check_i64(23, 100, 0, 1000, |rows: i64| -> bool {
        let pages = (rows + 24) / 25;
        pages * 25 >= rows
    });
    if let Result::Err(e) = checked { assert(false, e.describe()); }
}
```

A false return or a Saanru run-time error gives `Result::Err(Counterexample)`.
Its fields are `seed`, `trial` (zero-based), `original`, `value` and `message`.
`sample_i64(seed, trial, low, high)` reproduces the original input directly.
Call the property on `value` to replay the smaller example. `failure_i64(value, property)`
returns `Maybe::Yes(message)` on failure, including the original diagnostic for a trap.

The shrinker tries the in-range value nearest zero, then bisects toward that value
while the failure stays the same: the message may only have other numbers in it, as in
`index 534 out of bounds`, and the place has to be the same. `message` is that of the smaller
value. It finds a local boundary for nonmonotonic
properties. Use a property whose outcome depends only on its input. Time, I/O and
mutable external state can change the result on replay. Each trial runs as a task and joins
before the next trial.

Use `check_tape(seed, trials, budget, property)` when one trial needs several
integers or a later input depends on an earlier one. The callback receives
`&mut Tape`. Each `pick(low, high)` draws an integer from the inclusive range.
It must request at most 256 values per trial. A false return or a trap yields a
`TapeFailure` with the seed, zero-based trial, original token, smaller token
(`token`), message and number of shrink probes (`probes`). A budget of zero keeps
the original witness. Accepted shrinks consume the full tape within each requested
range and reproduce the same failure.

`replay(token, property)` consumes the recorded integers directly. It returns
`Ok(No)` for a pass, `Ok(Yes(message))` for a failure and `Err(reason)` for a
malformed token or changed draw shape. The token starts with `kt1`, followed by
one comma and a signed decimal integer per draw.

```saanru
mod std;
use std::testing::{Tape, check_tape, replay};
use std::result::Result;

fn fits(t: &mut Tape) -> bool {
    let size = t.pick(1, 100);
    let index = t.pick(0, size);
    index < size
}

fn main() {
    assert(replay("kt1,5,5", fits).unwrap().is_yes(), "expected the index boundary to fail");
    if let Result::Err(failure) = check_tape(42, 100, 64, fits) {
        println(failure.token, failure.message);
    }
}
```

## `std::services`

Accept `&dyn Clock` to read Unix milliseconds. `SystemClock {}` uses `clock_ms()`.
`FixedClock { time_ms: 1015 }` returns the supplied value on every call.

Accept `&mut dyn TextFiles` to write or remove text by name. `read(name: String)`
also works through `&dyn TextFiles` and returns `ReadText::Text(String)` or
`ReadText::Error(String)`. `write(name: String, value: String)` replaces the
contents, and `remove(name: String)` removes the file. Both return success as
a boolean. `HostFiles {}` reads regular files on the host and uses the task runtime
to catch read errors. Each `memory_files()` call makes an
independent store with exact string keys and no directory semantics. The
checkout example in `examples/service-injection/` passes a clock to the same
handler in the CLI and tests.

## `std::ui`

`Ui<M>` is what a function with a [`ui { }`](SPEC.md#elements-of-a-window) returns. `std::ui::run` shows it, on macOS and Linux,
and `std::ui::test` opens such a window without a screen.

```saanru
mod std;
use std::ui::Ui;

struct Model { name: String, saved: i64 }
enum Msg { Name(String), Save }

fn update(m: &mut Model, msg: Msg) {
    match msg {
        Msg::Name(s) => { m.name = s; }
        Msg::Save => { m.saved += 1; }
    }
}

fn view(m: &Model) -> Ui<Msg> {
    ui {
        input(label = "Name", value = m.name, on_input = Msg::Name)
        button(on_click = Msg::Save, disabled = m.name == "") { text("Save") }
        if m.saved > 0 { text(format("saved {} times", [int_to_str(m.saved)])) }
    }
}

fn main() {
    let mut w = std::ui::test::open(Model { name: str_from(""), saved: 0 }, update, view);
    w.type_into("Name", "Ada");
    w.click("Save");
    print(w.show());
}
```

```text
input label="Name" value="Ada"
button
  text "Save"
text "saved 1 times"
```

| Element | Without a name | Properties |
|---|---|---|
| `column`, `row` | | `gap`, `padding`, in pixels |
| `grid` | | `columns`, all of the same width, `gap`, `padding` |
| `stack` | | `padding`; what is in it lies one over the other |
| `scroll` | | `horizontal`, `gap`, `padding`, `show`; may be smaller than what is in it, which keeps its size. With `horizontal = true` things are next to each other, as in a `row` |
| `list` | | `row_height`, `header`, `row_index`, `padding`, `show`; one `for` with rows of that height in pixels, which can be a million, see below |
| `dialog` | | `gap`, `padding`, `on_close`; needs a `label`. It lies over the whole window, wherever the view has it, with what is in it in the middle, and nothing else can be used until it goes. See below |
| `window` | the title | `width`, `height`, `min_width`, `min_height`, `glass`, `has_title_bar`, `resizable`, `gap`, `padding`, `on_close`. Another window, [see below](#more-windows) |
| `text` | the text | |
| `button` | | `disabled`, `on_click`; needs a `text` in it or a `label` |
| `input` | | `value`, `placeholder`, `disabled`, `on_input`, `on_submit`; needs a `label` |
| `textarea` | | the same for several lines, and `rows`, how many of them it is high. `on_submit` is for Command and Enter |
| `checkbox` | | `checked`, `disabled`, `on_change`; needs a `label` |
| `icon` | its name | as large as the letters around it, and in their color, [see below](#icons-and-images) |
| `image` | a path or a `&Picture` | needs a `label`, which is `""` for one that only decorates |
| `select` | | `disabled`; needs a `label`. A dropdown with `item`s in it, which shows the text of the one that is `checked` |
| `menu` | the title | `item`, `separator` and more `menu`s in it; see below |
| `item` | the text | `icon`, `checked`, `disabled`, `shortcut`, `on_click` |
| `separator` | | a line between items |
| `canvas` | | `draw`, what is drawn in it, [see below](#drawing). Needs a height; without a `label` a screen reader does not know of it |
| `slider` | | `value`, `min`, `max`, `step`, `disabled`, `on_input`, `on_change`; needs a `label`. [See below](#sliders-tabs-and-tips) |
| `progress` | | `value`, `max`; needs a `label`. Without a `value` it moves and says "busy" |
| `tabs` | | `gap`, `padding`; the `tab`s in it are next to each other, or below each other with `flex_direction = "column"` |
| `tab` | | `selected`, `disabled`, `on_click`; needs a `text` in it or a `label` |
| `tray` | the name | `icon`, `on_click`, and what a `menu` has in it: the icon of the program beside the clock, [see below](#what-the-system-and-the-program-say-to-each-other) |

All that are in the window have [`class`, `style` and the properties of CSS](SPEC.md#classes-and-properties-of-css), such as `width` and `background`. All have `label`, which is what a screen reader says and what tests find them by, `hidden`, and `tip`, a few words that are shown when the pointer rests there. All but `text` are also
useful with `on_key = |k: Key| -> Maybe<Msg> { .. }`, which gives `Maybe::No` for keys that it does not take. A `Key` has a
`code` and the flags `shift`, `control`, `alt` and `command`. The `KeyCode` is `Text(String)`, `Enter`, `Escape`, `Tab`,
`Backspace`, `Delete`, `Up`, `Down`, `Left`, `Right`, `Home`, `End`, `PageUp`, `PageDown` or `Function(n)`.
`std::ui::key(code)` is that key alone. On Linux `command` is the Control key, and `control` the Super key.
[More of these](#the-pointer-the-screen-and-time) are about the pointer, the focus, scrolling and the frames of the screen.

All but what is in a menu take files as well: `on_drop = |paths: Vec<String>| -> Msg { .. }`, or `on_drop = Msg::Added` for a variant with a `Vec<String>`.

```saanru
mod std;
use std::ui::Ui;
use std::vec::Vec;

struct Model { songs: Vec<String> }
enum Msg { Added(Vec<String>) }

fn update(m: &mut Model, msg: Msg) { match msg { Msg::Added(paths) => m.songs.extend(&paths) } }

fn view(m: &Model) -> Ui<Msg> {
    ui { column(label = "Songs", width = 300, height = 200, on_drop = Msg::Added) { for s in m.songs key s { text(s) } } }
}

fn main() {
    let mut w = std::ui::test::open(Model { songs: Vec::new() }, update, view);
    w.drop_on("Songs", &"/music/a.flac|/music/b.flac".split("|"));
    assert(w.has_text("/music/b.flac"), "both are there");
}
```

- The innermost element with an `on_drop` around the pointer gets them, all in one message. A folder is one path. Only files count, not a text or a picture out of a page.
- While the user has files over it, that element has the state `:drop-target` of [CSS](SPEC.md#classes-and-properties-of-css): `.songs:drop-target { background: #dbeafe }`. For the
  same with Tailwind write `@custom-variant drop-target (&:drop-target);` into its file, and then `drop-target:bg-blue-100`.
- The files stay where they are: to have them, copy them with [`std::fs::copy`](#stdfs).
- A page never knows where a file is. It gives paths such as `/files/drop1.0/a.flac`, with the name at the end, under which `file_read` finds what was in the file
  when it was dropped. All of it is in memory then, and folders are left out.

Every element with `overflow: auto`, or `overflow-x` or `overflow-y`, can be scrolled too. As in a browser, what is in it
gets smaller first, unless it has `flex_shrink = 0.0`.

A `menu` that is one of the outermost elements is in the menu bar of the program. One called File is the first, what is in an Edit, Window or Help
comes to that of the system, and the others are between Edit and Window. A `menu` in any other element is its context menu: it opens with the right button, or
with Control and a click, on that element or on something in it. The system shows all menus and dropdowns.

```saanru
mod std;
use std::ui::Ui;
use std::vec::Vec;

struct Model { files: Vec<String>, sizes: Vec<String>, size: i64 }
enum Msg { New, Close, Delete(i64), Size(i64) }

fn view(m: &Model) -> Ui<Msg> {
    ui {
        menu("File") {
            item("New", shortcut = "cmd+n", on_click = Msg::New)
            separator()
            item("Close", shortcut = "cmd+shift+w", disabled = m.files.is_empty(), on_click = Msg::Close)
        }
        select(label = "Size") {
            for i in 0..m.sizes.len() { item(m.sizes[i], checked = i == m.size, on_click = Msg::Size(i)) }
        }
        for i in 0..m.files.len() {
            row {
                text(m.files[i])
                menu("File") { item("Delete", on_click = Msg::Delete(i)) }
            }
        }
    }
}

fn main() {}
```

A `shortcut` is a text in the program: a letter, a digit or a sign with `cmd`, `ctrl` or `alt`, or one of `enter`, `escape`, `tab`, `backspace`, `delete`, `up`,
`down`, `left`, `right`, `home`, `end`, `pageup`, `pagedown` and `f1` to `f20`, also with `shift`. It works while the menu is closed: one in the menu bar always, and one in
a context menu while something in that element has the focus. While one types, a text keeps the keys that it needs itself, such as `cmd+c`,
`cmd+z`, `backspace` and the arrows.

On Linux `cmd` and `ctrl` in a `shortcut` are both the Control key, and are shown so. With both in one, `ctrl` is the Super key.

An `item` can have an `icon`, one of [those that `icon` has](#icons-and-images): `item("Delete", icon = "trash", on_click = ..)`. That is a text in the program, or an `if`
or `match` that gives such texts, where `""` is none. Without colors of its own it has the color of the item.

A `select` is as wide as its widest item, so it does not jump. It opens with a click, Space, Enter, Up or Down. It also shows the icon of the item that is `checked`.

In an `input` and a `textarea` the keys, the Edit menu, the mouse and input methods work as the system does it. What was typed can be undone, also after
another one had the focus, until the program itself changes the text. The right button opens a menu with Undo, Redo, Cut, Copy, Paste and Select All. When something around it has a `menu`,
that comes first, and these below it after a line. On Linux the keys are those of Linux: Control and an arrow goes by words, Control and Home to the
start, Shift and Insert pastes, and the middle button pastes what was selected last.

When another pane edits the same value, selections follow the unchanged text on either side of the edit.
The [split editor](../examples/ui/split_editor) binds both textareas to one revisioned document with shared undo and redo.

#### Selecting texts

The words of a `text` can be selected with the mouse, also from one `text` to another: with a double click by words, with three by paragraphs, and with Shift from where the
selection began. When the pointer leaves something that scrolls, that scrolls on. `cmd+c` copies, as does the menu of the right button on what is selected, and `cmd+a` selects all texts while
no input has the focus. A click elsewhere ends it, but one on a button, a checkbox or a `select` does not.

- **What can be selected** says `user_select`, as in CSS: `"auto"`, `"text"`, `"all"` for something that is only selected as a whole, such as a key to copy, and `"none"`. What is in an
  element has it too, unless it says something else. `"auto"`, which everything has at first, is what a browser does: a `text` can be selected.
  Programs of the system do that for content only, and not for the names of things. So a `text` directly beside a checkbox, a `select` or an input that has it as its `label` cannot,
  unless it says `"text"`. What is in a button never can. For toolbars and sidebars write `user_select = "none"` on what is around them.
- **The order** is that of the program, also where the window shows it in another one. A dialog that is open is on its own.
- **What is copied** is the text as it is shown: spaces next to each other are one, but what `line_clamp` or an ellipsis hides is in it. A tab is between texts that are side by side, and else a new
  line, so rows can be pasted into a table. Rows of a `list` that are out of sight are copied too.
- **The model does not know** what is selected, and no message says it. When the view runs again, the ends stay in their texts, as far as these are the same. When a text goes that has an end in it, the
  next one that is selected has that end. An end in a row of a `list` that is out of sight stays in the row with this number.

A `dialog` is there as long as the view has it: `if m.is_asking { dialog(label = "Rename", on_close = Msg::Close) { .. } }`. The Escape key and a click beside
its content send `on_close`. It takes the focus, and gives it back when it goes. Without classes the window behind it is darker; with
`class` that is up to them, as in `"bg-black/30 backdrop-blur-sm"`.

#### More windows

A `window` is an element of `view` as others are, at the outermost level. The model says which there are:

```saanru
mod std;
use std::ui::Ui;
use std::vec::Vec;

struct Model { notes: Vec<String>, open: Vec<i64>, has_help: bool }
enum Msg { Open(i64), Close(i64), Write(i64, String), Help(bool) }

fn update(m: &mut Model, msg: Msg) {
    match msg {
        Msg::Open(i) => { if !m.open.contains(i) { m.open.push(i); } }
        Msg::Close(i) => { m.open.remove(m.open.index_of(i)); }
        Msg::Write(i, text) => { m.notes[i] = text; }
        Msg::Help(on) => { m.has_help = on; }
    }
}

fn view(m: &Model) -> Ui<Msg> {
    ui {
        for i in 0..m.notes.len() { button(on_click = Msg::Open(i)) { text(m.notes[i]) } }
        for i in m.open key i {
            window(m.notes[i], width = 320, height = 240, on_close = Msg::Close(i)) {
                textarea(label = "Note", value = m.notes[i], on_input = |s: String| -> Msg { Msg::Write(i, s) })
            }
        }
        if m.has_help { window("Help", resizable = false, on_close = Msg::Help(false)) { text("Click on a note.") } }
    }
}

fn main() {
    let mut notes: Vec<String> = Vec::new();
    notes.push(str_from("Tea"));
    let mut w = std::ui::test::open(Model { notes: notes, open: Vec::new(), has_help: false }, update, view);
    w.click("Tea");
    w.type_into("Note", "Green tea");
    println(w.windows().join(", "));
    w.close_window("Green tea");
    println(w.windows().len());
}
```

```text
Green tea
0
```

- **It is there as long as the view has it**, as a `dialog` is. Its button and `cmd+w` send `on_close`, and if the model does not react, it stays. Without `on_close` it
  has no such button. Closing the main window or quitting the application sends `on_close` to each closable child in view order.
  A child that stays open vetoes the request. Children already closed by their handlers stay closed.
- For one decision about all documents, use `std::ui::run_guarded(options, model, inbox, update, view, before_quit)`.
  Its last argument is a function `fn(&mut Model) -> bool`. It can save every draft and return true, or return false to keep working.
  This callback takes the place of the child close handlers for an application-wide request. Closing an individual child still sends its own message.
  On a web page the browser controls tab closure and does not call this function.
- **There is one model**, one `update` and one `view`. A message from any window brings all of them up to date, and only those with something new are drawn. In a `for` a
  `key` says which window is which, so give it one: else another window goes than the one that was closed.
- **How it opens**: with `width` and `height`, by default 900 x 640, and never smaller than `min_width` and `min_height`, 200 x 120. `glass` and `has_title_bar` are what
  `std::ui::Options` has for the main window. With `resizable = false` it keeps its size. What the program says of these later changes nothing, since the user has the window. The title
  can change at any time. The system decides where a window opens, and it gets the focus.
- **What belongs to one window**: the focus, what the pointer is on, the caret, what is selected, how far things are scrolled, a `dialog`, which stops only that window, and the width that
  `sm:` and `@media` ask for. The Tab key stays in it. A question of the `Inbox` belongs to the window with the focus. When that goes before there is an answer, the answer is no.
- **Keys**: `on_key` of a `window` gets keys while nothing in it has the focus. Those of the outermost elements are for the main window.
- **Menus**: a `menu` directly in a `window` is its context menu. The menu bar is that of the main window, and its shortcuts work in every one. On a Mac it is there for all, on
  Linux it is shown in the main window only.
- It takes `class`, `style` and properties of CSS for how what is in it is laid out and what is behind it, such as `padding` and `background`.

Of a `list` only the rows exist that can be seen, and up to seven more on each side. It has to be limited in height, by its own
`height` or by `flex_grow = 1.0` in something with a height, or be in a `scroll`. What is in a row fills it, unless it says
how large it is: it lies there as in a cell of a grid. The width of a `list` does not come from its rows. A row that is scrolled away is gone, with
the focus in it; what is in the model stays.

```saanru
mod std;
use std::ui::Ui;
use std::vec::Vec;

fn view(names: &Vec<String>) -> Ui<i64> {
    ui {
        list(label = "Names", row_height = 32, height = 400) {
            for n in names { row(align_items = "center") { text(n) } }
        }
    }
}

fn main() {}
```

- **Several heights**: `row_height` also takes a function that gives the pixels for the place of a row.
- **Headers**: `header` takes a function that says which rows are one. Such a row stays at the top while the rows up to the next header scroll, and that one pushes it out.
- **A header above all rows**, for a table: elements before the `for`. They stay at the top, and are as high as they want. `show` brings a row to where no header covers it.

```saanru
mod std;
use std::ui::Ui;
use std::vec::Vec;

struct Song { title: String, album: String, length: String }

fn view(songs: &Vec<Song>) -> Ui<i64> {
    let is_first = |i: i64| -> bool { i == 0 || songs[i].album != songs[i - 1].album };
    ui {
        list(label = "Songs", height = 400, header = is_first, row_height = |i: i64| -> i64 { if is_first(i) { 60 } else { 28 } }) {
            row(padding = 4, background = "#e2e8f0") { text("Title", flex_grow = 1.0) text("Length") }
            for i in 0..songs.len() {
                row(padding = 4, background = "white") { text(songs[i].title, flex_grow = 1.0) text(songs[i].length) }
            }
        }
    }
}

fn main() {}
```

The view calls both functions for every row after a model update. Scrolling reuses the results. Give headers a `background` to cover the rows beneath them.

For a large list whose edits name the affected row, keep a `std::ui::rows::Index` in the model.
Use `list(row_index = m.rows, height = 400) { for i in 0..m.rows.len() { ... } }`.
The index supplies the height and header flag of each row. Its length must match the number of iterations.

- `Index::new(count, height)` creates equal-height rows with no headers. `Index::from_rows(&heights, &headers)` reads a `Vec<i64>` and a `Vec<bool>` of equal length. Heights are positive whole pixels.
- In an update, `m.rows.set(i, pixels, is_header)` changes one row. It returns the number of prefix entries written, logarithmic in the number of rows and zero for a repeated value. The view calls no height or header functions.
- `push(pixels, is_header)`, `insert(i, pixels, is_header)`, `remove(i)` and `move_row(from, to)` change the row order. Positions start at zero. An interior insertion, removal or move rebuilds the sums in linear time. Copies share every edit. Build another index for an independent snapshot.
- `len()`, `height(i)` and `is_header(i)` read a row count or attribute. `top(i)` is the pixel offset of row `i`, and `top(len())` is the total height. `row_at(pixel)` returns the row containing that pixel or `len()` at or beyond the end. `header_before(i)` returns the last header at or before `i`, or `-1`. `next_header(i)` returns the next header strictly after `i`, or `len()`.

### Icons and images

```saanru
mod std;
use std::ui::{Picture, Ui};

struct Model { photo: Picture, is_open: bool }

fn view(m: &Model) -> Ui<i64> {
    ui {
        row(gap = 8, font_size = 20) {
            icon("folder")
            icon(if m.is_open { "chevron-up" } else { "chevron-down" }, label = "State", width = 16, height = 16, color = "gray")
            button(label = "Delete", on_click = 1) { icon("trash") }
        }
        image("photos/tea.png", label = "A cup of tea", width = 160, border_radius = 8)
        image(&m.photo, label = "", width = 64, height = 64, object_fit = "cover")
    }
}

fn main() {
    let bytes = str_from("...");            // or `file_read(path)`, or what a server sent
    let m = Model { photo: std::ui::picture(bytes), is_open: false };
    let w = std::ui::test::open(m, |m: &mut Model, message: i64| {}, view);
}
```

- **An icon** without a `label` is not there for a screen reader, so a button with nothing else in it needs one. It is as wide and high as the font is, unless
  something says another size, and does not get smaller for want of room.
- These are in the compiler: `alert-circle`, `alert-triangle`, `arrow-down`, `arrow-left`, `arrow-right`, `arrow-up`, `bell`, `calendar`, `check`,
  `check-circle`, `chevron-down`, `chevron-left`, `chevron-right`, `chevron-up`, `clock`, `copy`, `download`, `edit`, `external-link`, `eye`, `eye-off`,
  `file`, `filter`, `folder`, `heart`, `home`, `image`, `info`, `lock`, `mail`, `menu`, `minus`, `moon`, `more-horizontal`, `more-vertical`, `pause`,
  `pencil`, `play`, `plus`, `refresh`, `search`, `settings`, `star`, `sun`, `trash`, `unlock`, `upload`, `user`, `users`, `x` and `x-circle`.
- Others come from [a folder with SVG files](PACKAGES.md#what-saanrutoml-can-say). A shape has the color of the text when it says `currentColor` or nothing. Other
  colors stay. Paths and all basic shapes work, with groups, `transform`, lines and `opacity`. Gradients, texts, `use`, masks, filters, dashes and CSS are errors.
- **An image** is as large as its picture has pixels. With one of `width` and `height`, or limits such as `max_width = "100%"`, it keeps its shape. `object_fit` and
  `object_position` say what becomes of a picture that has another shape than its element. A photo is turned as its camera was.
- **A picture behind what is in an element** is `background_image = "url(img/leaves.png)"`, with `background_size = "cover"`, `background_position` and `background_repeat` as in CSS. That is a
  constant: the file goes into the program, from the folder with `saanru.toml`, and has to be there when it is compiled. In a file of CSS the path is from where that file is.
- In a window a file is read in the background, and until then the image has the size that its properties give it, or none. One that cannot be read shows nothing, and is
  named once on stderr. When the file changes while it is shown, the new one is shown. All formats of the system work. A GIF, APNG or WebP that moves does so from when it is
  shown for the first time, as often as the file says; if the user wants less motion, only its first picture is shown.
- `std::ui::picture(bytes: String) -> Picture` is for one that is no file. Make it once and keep it in the model, since it goes through all the bytes.
- Tests know the size of a PNG, JPEG, GIF or WebP. For others, and for a file that is not there, it is 0.

A `Picture` can become another one, such as a small cover from a large photo, and the bytes of a file:

| Function | Meaning |
|---|---|
| `p.size() -> (i64, i64)` | width and height in pixels, as it is shown. `(0, 0)` when the bytes do not begin as a PNG, JPEG, GIF or WebP |
| `p.resized(width: i64, height: i64) -> Result<Picture, String>` | the same with this size in pixels, up to 16,384. If one of the two is 0, it goes by the other one, and the picture keeps its shape |
| `p.to_jpeg(quality: i64) -> Result<String, String>` | the bytes of a JPEG. `quality` is from 1, the smallest file, to 100. What one sees through is white |
| `p.to_png() -> Result<String, String>` | the bytes of a PNG |

- They read all that a window can show. An error says that it is no picture, or that it is too large. Of one that moves it is the first picture.
- A photo is turned as its camera was. What else the file says about it, such as the place where it was taken, is gone.
- What `resized` gives is a PNG, so nothing is lost before `to_jpeg`.
- They need no window, but the code for windows, so the [interpreter](CLI.md) refuses them, and `saanru audit` calls the effect `window`. A large photo takes some time: in a program with a
  window do it in a `spawn`, and `t.await` it.
- In a page the browser makes them, and all tasks wait meanwhile.

`std::ui::run(title, model, update, view)` shows the window until the user closes it, and then returns. It works in native code on
macOS and [Linux](INSTALL.md#windows-of-a-program-on-linux). Screen readers such as VoiceOver, and Orca on Linux, find and use what is in it. What is missing [on macOS](UI_DESIGN.md#the-window-on-macos) and [on Linux](UI_DESIGN.md#the-window-on-linux) is in the design. Examples are in [examples/ui/tasks](../examples/ui/tasks/src/main.snru), with several windows in [examples/ui/notes](../examples/ui/notes/src/main.snru) and, with glass, icons and covers in 3D, in
[examples/ui/covers](../examples/ui/covers/src/main.snru).

`std::ui::run_as(options, model, inbox, update, view)` shows a window with a size and a look of its own:

```saanru
mod std;
use std::ui::{Glass, Inbox, Ui};

fn view(m: &i64) -> Ui<i64> { ui { text("See-through") } }

fn main() {
    let mut o = std::ui::options("Notes");
    o.width = 480;                  // and `height`, `least_width`, `least_height`
    o.glass = Glass::Frosted;       // or `Clear`: one sees what is behind the window, blurred by the system
    o.has_title_bar = false;        // the view goes up to the edge
    std::ui::run_as(o, 0, Inbox::new<i64>(), |m: &mut i64, x: i64, inbox: &Inbox<i64>| { m = x; }, view);
}
```

The `Inbox`, which the next part is about, also asks the user in the words of the system. The answer is a message:
`inbox.open_file(title, "png, jpg", |p: Maybe<String>| -> Msg { Msg::Opened(p) })`, `inbox.open_folder(title, ..)`,
`inbox.save_file(title, name, ..)` and `inbox.confirm(title, text, "Delete", "Cancel", |yes: bool| -> Msg { .. })`.

A font of the program is a file next to its CSS, which `@font-face` names, and goes into the program:

```css
@font-face { font-family: "Inter"; src: url("fonts/Inter.ttf"); font-weight: 100 900 }
@font-face { font-family: "Inter"; src: url("fonts/Inter-Italic.ttf"); font-weight: 100 900; font-style: italic }
.title { font-family: "Inter", sans-serif; font-weight: 650 }
```

It is a TTF or OTF file, also one that can have many weights. Each file says which weights it has, and whether it is italic. What no file has is made of the nearest one: bolder from weight 600 on, or slanted, as browsers do it.
With Tailwind, `@theme { --font-sans: "Inter", sans-serif }` makes it the font of all, and `font-[Inter,sans-serif]` that of one element. For signs that no font of the program has the system finds one. WOFF and WOFF2 are for
browsers only, and an error that says how to make a TTF of them. Look at the license of a font before you give it away in a program. `std::ui::test` measures texts with the font of the tests, so its places stay the same.

#### Every size

A window can be a phone, half a screen or a wide monitor, and some people want letters three times as large as others. A view does not ask which device that is. Its CSS says how it uses the room that there is:

| In CSS | What it does |
|---|---|
| `flex-wrap: wrap` on a row, `flex: 1 1 10rem` on what is in it | what has no room beside something goes below it |
| `rem` for what has text in it, `px` for gaps and borders | a length in `rem` grows with the letters. Nothing with text in it gets a height in `px` |
| `@media (width >= 40rem)` | another arrangement for wide windows. In `rem`, so that one with large letters counts as narrow |
| `container-type: inline-size` on an element, and `@container (width >= 30rem)` | the same by the room that this element has, for what is in it |
| `font-size: min(40px, 12vw)` | a title whose longest word fits into a narrow window |
| `@media (pointer: coarse)` | there is a screen to touch and no mouse: a control needs 44 px there |

Put a `scroll` around what can have no room in a low window. The app that `saanru new --ui` makes, [the starter](../examples/ui/starter/src/app.css), does all it needs with the first two and a `scroll`.

- **`saanru sizes`** lays a program out at every width from 320 to 2,200 px, high and low, with letters of 100, 130, 200 and 300 %, and says what is cut off, sticks out or has no room, with its place in the program ([CLI](CLI.md#saanru-sizes-filesnru---from-px---to-px---height-pxpx---text-percentpercent---touch---json)).
  A test asks the same of the model that it has made: `assert(w.misfits_at_any_size() == "", w.misfits_at_any_size())`.
- **`saanru preview`** opens the program beside a small window, in which one chooses its size, what covers it, and how large letters are.
- **Letters are as large as the user wants them**: what the browser says for a page, and GNOME for a window. macOS says nothing about that to a program. Up to 16 px they get as many times larger, and larger ones by as many pixels, so a title of 30 px
  has 62 and not 90 with 300 %. `rem`, checkboxes and the rows of a `list` grow as the small ones do: `row_height` is that for letters of the usual size. `std::ui::text_size()` says in a view how large they are, in percent,
  and `std::ui::app::set_text_size(inbox, 120)` in `update` makes them larger than the system says.
- **`std::ui::has_mouse()`** says in a view whether there is a mouse, for what CSS does not do, such as the `row_height` of a `list`.
- **What covers a window**, such as the camera of a phone, the bar at its lower edge or a keyboard, leaves the program the part between them, and what ends at the edge of that part is drawn up to the edge of the window. A program that wants all of it writes
  `env(safe-area-inset-top)` in its CSS, `-right`, `-bottom`, `-left`, or `env(keyboard-inset-height)`: then it gets out of the way itself, as with `padding-top: max(1rem, env(safe-area-inset-top))`. That happens on phones, in pages and in a preview.

#### On an iPhone or iPad

A program with a window runs there as it is: `saanru run --target ios-simulator` shows it on a Mac with Xcode ([CLI](CLI.md#on-an-iphone-or-ipad)). It draws its window by itself, as on a desktop, and its text, keyboard, menus and questions are those of the system.

| | On a phone |
|---|---|
| The main window | is the whole screen, or the part of it that an iPad gives the program. `width`, `height` and the title do nothing. It follows when the phone is turned, and when its user wants dark colors or larger letters |
| The clock and the camera | the view stays clear of them, as of everything that covers a window. Its background goes on behind them, and the clock is dark or light, as it can be read there |
| A tap | is a click. A finger that moves scrolls what is under it, which goes on by itself and springs back at its ends. What takes the `Down` of `on_pointer` has the finger for itself |
| Holding | opens the `menu` of what is there. On a `text` without one it selects the word, as two taps do, with the handles and the menu of the system, if [it can be selected](#selecting-texts) |
| Another `window` | comes up as a sheet. Pulling it down sends `on_close` |
| `select`, `menu`, `inbox.confirm`, `open_file`, `save_file` | are those of the system. The path of a file is good until the program ends |
| A menu in the bar | is above the window on an iPad. Its shortcuts work with every keyboard |
| `input`, `textarea` | have the keyboard with all its languages, corrections and dictation. Two taps select a word, and then come the handles and the menu of the system. The field stays in sight above the keyboard. Return is `on_submit`, or a new line in a `textarea` |
| `notify`, `badge` | ask the user the first time, and give `true` whatever the answer is |
| `tray`, `to_front` | do nothing |
| VoiceOver | finds what a screen reader finds on a desktop, and reads the text of a field letter by letter |
| `std::dirs`, `std::settings` | have their folders in the program. Nobody else sees them, and they go with it |
| `https://`, `std::tls` | are done by the system, [only for clients](WEB.md#tls-without-http) |

- **While another program is in front** the system stops this one, and can end it without a word. So save in `update` what has to stay, and not at the end. Timers and tasks go on when it is back, and connections may be gone.
- **What is selected** of texts is within one `text` there, and the program does not hear of it. For more than that give the element around them a `menu` with an `item` that calls `inbox.copy`.
- **Something to press** needs 44 px. `saanru sizes --touch` finds what is too small ([CLI](CLI.md)).
- **A program does not end itself** on a phone, as its users expect none that does: so show nothing that calls `quit` there.
- **Not there**: `exec`, Python, JavaScript and servers with TLS. A program with one of the first three is refused when it is built.

#### The pointer, the screen and time

Every element but those of a menu can hear of these:

| Event | Gives | Meaning |
|---|---|---|
| `on_pointer = \|p: Pointer\| -> Maybe<Msg> { .. }` | `phase`, `x`, `y`, `width`, `height`, `button`, `clicks`, `shift`, `control`, `alt`, `command` | `Phase::Down`, then `Move` and `Up` for the element that took the `Down`, also when the pointer has left it or the window. `Cancel` in place of `Up` when something took the pointer away. With `Maybe::No` a `Down` goes on to the element around it. There is no `Move` while no button is down |
| `on_hover = \|is_in: bool\| -> Msg { .. }` | | whether the pointer is over it, or over something in it |
| `on_focus = \|has: bool\| -> Msg { .. }` | | whether it has the focus, or something in it. That another program is in front changes nothing |
| `on_scroll = \|s: Scroll\| -> Msg { .. }` | `top`, `left`, `width`, `height`, `content_width`, `content_height` | how far it is scrolled, how much one can see at once, and how large all of it is; at most once for each frame. Near the end is `s.top + s.height > s.content_height - 200.0` |
| `on_frame = \|ms: i64\| -> Msg { .. }` | | with each frame of the screen, how many milliseconds passed since the last one, as long as some of it can be seen. It ends when the element goes. While there is one, the window is drawn all the time |

Places and sizes are an `f64` of pixels, from the upper left corner of the element, before `transform`. The `button` is `Button::Left`, `Right` or `Middle`; who takes the right one
gets no context menu there. On a Mac the left one with Control is the right one.

```saanru
mod std;
use std::result::Maybe;
use std::ui::{Phase, Pointer, Ui};

struct Model { at: f64, is_dragged: bool }
enum Msg { Seek(f64), Done }

fn update(m: &mut Model, msg: Msg) {
    match msg {
        Msg::Seek(at) => { m.at = min(max(at, 0.0), 1.0); m.is_dragged = true; }
        Msg::Done => { m.is_dragged = false; }
    }
}

fn view(m: &Model) -> Ui<Msg> {
    ui {
        row(label = "Position", width = 200, height = 12, background = if std::ui::is_dark() { "#334155" } else { "#e2e8f0" }, on_pointer = |p: Pointer| -> Maybe<Msg> {
            match p.phase { Phase::Down | Phase::Move => Maybe::Yes(Msg::Seek(p.x / p.width)), _ => Maybe::Yes(Msg::Done) }
        }) {
            row(width = percent((m.at * 100.0) as i64), height = 12, background = "#2563eb") {}
        }
    }
}

fn main() {
    let mut w = std::ui::test::open(Model { at: 0.0, is_dragged: false }, update, view);
    w.drag("Position", (20, 6), (150, -40));
    println(w.model.at, w.model.is_dragged);        // 0.750000 false
}
```

- **`show`** brings something into sight when its value changes: `list(row_height = 24, show = m.current)` a row, by its place from 0 on, and `scroll(show = m.section)` the element in it with this `label`.
  To show the same once more after the user has scrolled away, set it to -1 or `""` in between.
- **`inbox.every(ms, || -> Msg { Msg::Tick })`** gives a `std::ui::Timer`, and `update` this message each time so many milliseconds have passed, until `timer.stop()`. After `stop` none comes any more.
  Keep it in the model, as a `Maybe<Timer>`. A program that is busy gets one message, not all that it missed. What moves on the screen takes `on_frame`.
- **`inbox.copy(text)`** puts a text into the clipboard, and `inbox.paste(|t: String| -> Msg { Msg::Pasted(t) })` gives `update` the one that is there, or `""`. In a page the browser may ask the user
  first. It allows both only for a while after a click or a key.
- **`std::ui::is_dark()`** and **`std::ui::less_motion()`** say in a view what the user has chosen in the system. CSS has `prefers-color-scheme` and `prefers-reduced-motion` for the same.
- A finger is the pointer for an element that takes its `Down`, on Linux and in a page. Where nobody takes it, and it is on no `slider`, moving it scrolls.

#### Sliders, tabs and tips

```saanru
mod std;
use std::ui::Ui;

struct Model { volume: f64, page: i64 }
enum Msg { Volume(f64), Save(f64), Page(i64) }

fn update(m: &mut Model, msg: Msg) {
    match msg {
        Msg::Volume(x) => { m.volume = x; }
        Msg::Save(x) => println("saved", x),
        Msg::Page(i) => { m.page = i; }
    }
}

fn view(m: &Model) -> Ui<Msg> {
    ui {
        slider(label = "Volume", value = m.volume, max = 1, step = 0.05, on_input = Msg::Volume, on_change = Msg::Save, tip = "How loud it is")
        tabs(label = "Pages", gap = 4) {
            for i in 0..3 { tab(selected = m.page == i, on_click = Msg::Page(i)) { text(["Songs", "Albums", "Artists"][i]) } }
        }
    }
}

fn main() {
    let mut w = std::ui::test::open(Model { volume: 0.3, page: 0 }, update, view);
    w.slide("Volume", 0.52);                                          // saved 0.500000
    w.press("Songs", std::ui::key(std::ui::KeyCode::Right));
    println(w.value("Volume"), w.model.page, w.tip("Volume"));        // 0.5 1 How loud it is
}
```

- **`slider`**: `on_input` gets each number while it moves, and `on_change` the last one at the end: what is slow, such as saving, belongs there. The numbers are an `i64` or an `f64`. Without `min`, `max` and `step`
  it goes from 0 to 100 by 1; `step = 0` allows every number between them. The keys are those of `<input type="range">`: arrows go a step, Page Up and Page Down a tenth of the way, Home and End to the ends.
  When it is higher than wide, up is more.
- Its parts have styles of their own in the CSS: `.volume::slider-track`, `::slider-fill`, which a `progress` has too, and `::slider-thumb`. They take `width`, `height`, `background`, `border`, `border-radius`, `box-shadow`, `outline`,
  `opacity`, `display` and `color`. A state stands before the part: `.volume:hover::slider-thumb { background: white }`.
- **`tabs`**: the Tab key stops at one `tab`, the selected one, and the arrows, Home and End go to the others and choose them. Which page is shown is up to the `view`: `if m.page == 0 { songs(m) }`. In CSS the selected
  one is `:checked`.
- **`tip`** is shown after 0.6 s, below the element or where there is room, and goes with the next click or key. It is for what helps but is not needed: with a finger nobody sees it.

#### Drawing

A `canvas` is for what has no element: a chart, a level, a waveform. Its `draw` gets a `Canvas`, and what it draws are no elements, so 512 bars cost no more than 512 calls.

```saanru
mod std;
use std::ui::{Canvas, Ui};
use std::vec::Vec;

fn view(m: &Vec<f64>) -> Ui<i64> {
    ui {
        canvas(label = "Level", width = 300, height = 80, draw = |c: &mut Canvas| {
            let sky = c.linear(0, 0, 0, c.height(), "#38bdf8", "#1d4ed8");
            let wide = c.width() / m.len() as f64;
            for i in 0..m.len() { c.rect(i as f64 * wide, c.height() - m[i], wide - 1.0, m[i], sky); }
            c.line(0, 40, c.width(), 40, 1, if std::ui::is_dark() { "white" } else { "rgb(0 0 0 / 0.3)" });
        })
    }
}

fn main() {
    let mut m: Vec<f64> = Vec::new();
    m.push(20.0);
    m.push(60.5);
    let mut w = std::ui::test::open(m, |m: &mut Vec<f64>, x: i64| {}, view);
    print(w.show());        // each call in a line: `rect 0 60 149 20 gradient 1`
}
```

Places and lengths are an `f64` of pixels, from the upper left corner within the padding. The screen can have more pixels than that, and all of them are used.

| Call | Draws |
|---|---|
| `rect(x, y, width, height, color)`, `round(x, y, width, height, radius, color)`, `circle(x, y, radius, color)` | a box, one with round corners, a circle around `x`, `y` |
| `line(x0, y0, x1, y1, width, color)` | a line |
| `move_to(x, y)`, `line_to(x, y)`, `curve_to(x1, y1, x2, y2, x, y)`, `close()` | nothing yet: they make a path. A curve goes to `x`, `y`, and the other two points pull at it |
| `fill(color)`, `stroke(width, color)` | the path; the next `move_to` begins another one. In a path with several parts, one that goes around the other way makes a hole |
| `text(text, x, y, color)` | one line in the font of the element, standing on `y`. `font(size, weight)` and `align(Align::Center)` count for those after it; `Align` is `Left`, `Center` or `Right`, and says what is at `x` |
| `linear(x0, y0, x1, y1, from, to)`, `radial(x, y, radius, from, to)` | nothing: they give a color that is a gradient, for this drawing. `stop(&gradient, at, color)` puts one more color into it, at a place from 0 to 1. A text takes none |
| `translate(x, y)`, `rotate(degrees)`, `scale(x, y)` | what follows somewhere else |
| `clip(x, y, width, height)`, `clip_round(x, y, width, height, radius)` | of what follows only what is in this box |
| `save()`, `restore()` | `restore` takes back what `translate`, `rotate`, `scale`, `clip`, `font`, `align` and `round_ends` did since the `save` |
| `round_ends(true)` | from here on lines end round, and bend round |
| `width()`, `height()` | what there is to draw in. Both are 0 at first, and `draw` runs again when they are known |

- **A color** is a text as CSS has it, which the compiler reads: `"#3b82f6"`, `"rgb(0 0 0 / 0.5)"`, `"oklch(63.7% 0.237 25)"`. One that a model keeps or a program computes is a `std::ui::Color`: `std::ui::color("tomato")`,
  `std::ui::rgb(0x3b82f6)`, `std::ui::rgba(0x3b82f680)`, `std::ui::hsl(217.0, 91.0, 60.0)`, and `color.with_alpha(0.5)`.
- **It is drawn again** when the view runs and `draw` does something else than before. For something that moves, `on_frame` changes the model with each frame.
- `draw` can be a function of the program, and it can hand its `&mut Canvas` on to others.
- Elements over a drawing are in a `stack` with it. The `canvas` hears of the pointer as all do, with places in it, so the program knows what is there.

Work that takes time, such as asking a server, belongs into a [task](#stdtask). `std::ui::run_with(title, model, inbox, update, view)` gives
`update` a third parameter, an `Inbox` for messages that no element sends. The window can be used while a task runs:

```saanru
mod std;
use std::result::Result;
use std::ui::{Inbox, Ui};

struct Model { url: String, page: String, is_loading: bool }
enum Msg { Url(String), Load, Loaded(Result<String, String>) }

async fn load(url: String) -> Result<String, String> {
    sleep_ms(100);                          // or `Result::Ok(std::http::get(url)?.body())`
    Result::Ok(format("what is at {}", [url]))
}

fn update(m: &mut Model, msg: Msg, inbox: &Inbox<Msg>) {
    match msg {
        Msg::Url(url) => { m.url = url; }
        Msg::Load => {
            m.is_loading = true;
            let page = load(m.url.clone());
            inbox.send_later(async { Msg::Loaded(page.await) });
        }
        Msg::Loaded(page) => {
            m.is_loading = false;
            m.page = match page { Result::Ok(text) => text, Result::Err(why) => why };
        }
    }
}

fn view(m: &Model) -> Ui<Msg> {
    ui {
        input(label = "Address", value = m.url, on_input = Msg::Url, on_submit = Msg::Load)
        if m.is_loading { text("Loading") } else { text(m.page) }
    }
}

fn main() {
    let m = Model { url: str_from("a.org"), page: str_from(""), is_loading: false };
    let mut w = std::ui::test::open_with(m, Inbox::new(), update, view);
    w.submit("Address");
    assert(w.has_text("Loading"), "it has begun");
    w.wait();
    assert(w.has_text("what is at a.org"), "and is there");
}
```

`inbox.send_later(task)` sends the value of a task once it is there, and `inbox.send(message)` a message at once: a task that has a
`clone()` of the inbox can send several, such as how far it is. They are handled in this order, before the next frame. A task that is
started before `run_with` can send some, too. When the window is closed, `run_with` returns, and the tasks go on as those of any program: until `main`
returns. An error in a task ends the program, unless in an [`attempt`](#stdtask). Computing that takes long stops the window, also in a
task: put it on a thread, as in `inbox.send_later({ let task = on_thread(|| -> i64 { count(path) }); async { Msg::Counted(task.await) } })`, or
let it `std::task::pause()` now and then. `inbox.send_later_all(port, |x: i64| -> Msg { Msg::Came(x) })` sends each value that comes to a
[`Port`](#ports), from a thread or from C, until that is closed. An answer may come when nobody wants it any more. For that keep a number in the
model, give it to the task, and compare it with that in the message.

| Function of `std::ui::test` | Meaning |
|---|---|
| `open(model, update, view) -> Window` | a window for this model |
| `open_with(model, inbox, update, view) -> Window`, `w.wait()` | the same for an `update` with an `Inbox`; waits until a task has sent a message, and gives it to `update`. If no task can send one, that is an error (`E_RUNTIME_DEADLOCK`) |
| `w.click(name)`, `w.click_nth(name, i)` | clicks the button, tab or checkbox with this name, or that at place `i` of several |
| `w.choose(name, item)` | chooses an item of the `select` with this name |
| `w.choose_menu(path)`, `w.open_menu(name, path)` | chooses an item in the menu bar, such as `"File/Recent/a.txt"`, or in the context menu of the element or text with this name |
| `w.choose_tray(path)`, `w.press_tray()` | the same in the menu of the `tray`; presses its icon |
| `w.open_files(&what)`, `w.reopen()` | the user opens these paths and links with the program, or starts it again |
| `w.notifications()`, `w.badge()`, `w.wants_to_quit()` | what the program has told the system: a `Vec<(String, String)>` with the title and the text of each notification, the number on its icon, and whether it wants to end |
| `w.type_into(name, text)`, `w.submit(name)` | puts a text into an input; presses Enter in it |
| `w.slide(name, to)` | moves the `slider` with this name to the number that is nearest to `to`, and lets go of it |
| `w.tip(name) -> String` | the `tip` that is shown when the pointer rests on the element or text with this name, which can be that of one around it, or `""` |
| `w.press(name, key)` | presses a key while this element has the focus, or none for `""`; an item with this `shortcut` gets it, or else `on_key` |
| `w.select(from, to)`, `w.select_all()`, `w.selected() -> String` | selects from the start of one `text` to the end of another one, or of the same; `from` and `to` are the whole text, or a part that only one has. Or all of them; and what `cmd+c` would copy |
| `w.has_text(text) -> bool`, `w.value(name) -> String` | whether a `text` is exactly this; what is in an input, what a `select` shows, or the number of a `slider` |
| `w.show() -> String` | a line for each element, with what it is and its properties |
| `w.spoken() -> String` | what a screen reader finds: a line for each element that says something, with its name and state |
| `w.places() -> String` | a line for each element that is not hidden, with its `x y width height` in the window, in pixels |
| `w.place(name) -> Place` | the same for the one element or text with this name, in `x`, `y`, `width` and `height` |
| `w.resize(width, height)` | another size for the window. The main one has 800 x 600 at first, a `window` what it says |
| `w.misfits() -> String` | a line for each text and control that is cut off, sticks out of what it is in or has no room, with its place in the program, or `""`. Up to 500 rows of a `list` are looked at, also those out of sight |
| `w.misfits_at_any_size() -> String` | the same for main windows from 320 to 2,200 px wide, 700 and 360 px high, with letters of 100, 130, 200 and 300 %, and for which of them it is so |
| `w.set_text_size(percent)` | how large the system says that letters should be, 100 at first |
| `w.set_covered(left, top, right, bottom)`, `w.set_keyboard(height)` | so many pixels of the window are covered, as by the camera of a phone, or by a keyboard |
| `w.set_touch(is_touched)` | there is a screen that one touches, and no mouse. Then `misfits` also says what is too small for a finger: less than 44 px, with another control right beside it |
| `w.look(name) -> String` | how the one element or text with this name looks in the end, in the words of CSS: `background-color: #2b7fff; color: #ffffff` |
| `w.looks() -> String` | a line for each element that is not hidden, with its look |
| `w.hover(name)`, `w.hold(name)`, `w.focus(name)` | moves the pointer over a button, tab, checkbox, slider or input, or for `hover` over any element or text, presses it without letting go, or gives it the focus; `""` ends that. `view` does not run, unless one there has `on_hover` or `on_focus` |
| `w.drag(name, from, to)` | the left button goes down at `from`, moves to `to` and goes up: `w.drag("Position", (0, 6), (150, 6))`, in pixels from the corner of this element. Some `on_pointer` there has to take it, or it is on a `slider` |
| `w.point(name, pointer) -> bool` | one of these alone, such as `std::ui::pointer(Phase::Down, 10.0, 6.0)`, whose fields say the rest. Returns whether there was a message: none where a `clip-path` cuts the element off |
| `w.copied()`, `w.set_clipboard(text)` | what is in the clipboard, of which each test has its own |
| `w.drop_on(name, &paths)`, `w.carry_over(name)` | drops files on the element or text with this name, which the innermost `on_drop` gets; has files over it without letting go, and `""` ends that |
| `w.set_system(is_dark, has_less_motion)` | what the system says that its user wants, both `false` at first |
| `w.advance(ms)` | so many milliseconds pass: first come the messages of `inbox.every`, each at its time, and then one frame for each `on_frame` that can be seen. Nothing else makes them come in a test |
| `w.start_clock()`, `w.look_now(name)` | from then on `transition` and `animation` take their time, which passes only with `advance`; and how something looks on its way. Without a clock everything is at once as it is in the end |
| `w.close(label)` | closes a `dialog` as the Escape key does |
| `w.windows() -> Vec<String>` | the titles of the windows besides the main one |
| `w.close_window(title)` | closes the `window` with this title as its button does |
| `w.in_window(title)`, `w.in_main_window()` | from then on elements are looked for only in this window, and `w.press("", key)`, `w.focus("")`, `w.resize`, `w.select` and `w.select_all` are about it. After `w.in_window("")`, as at first, elements are found in all windows, and these are about the main one |
| `w.question()`, `w.answer(yes)`, `w.answer_with(path)` | what the system would ask now, or `""`, and what the user says |
| `w.seen(name)` | where one sees it, after `transform` and `perspective`; `w.place(name)` is where layout put it |
| `w.scroll(label, y)`, `w.scroll_aside(label, x)` | scrolls a `scroll`, a `list` or another element that can be scrolled to `y` pixels from its start, or as far as it goes. Rows of a `list` that cannot be seen are not found by the other functions |
| `w.changes() -> i64` | how many elements the last event made or changed |
| `w.model`, `w.refresh()` | the model; brings the window up to date after a change of it from outside |

A name that no element has, or a disabled one, is a run-time error that lists the names there are. After
each event the window is compared with a new one for the same model, also all places and looks.
Texts are measured with a font for tests, in which each letter is half as wide as the font is high: 8 pixels at first, in lines of 24. An error that starts with `wrong ui:` is
a bug in Saanru. Two rows of a `for` with the same `key` are an error too, unless `w.allow_equal_keys` is `true`.

### The program as users have it

`saanru bundle` makes an app of a program, from what `[app]` in saanru.toml says ([CLI](CLI.md)). `std::ui::app` has what the program
itself needs of that. It works without a window, too.

| Function | Gives |
|---|---|
| `std::ui::app::id() -> str` | the `id`, or `""` without `[app]` |
| `std::ui::app::resource(path: str) -> String` | the path of a file or folder that comes with the program: `resource("covers/a.png")` for `resources = ["assets/covers"]`. In a bundle that is the copy in it, with `saanru run`, `build` and `test` the one in the project, and in a page the one beside it. A path that no resource begins with stops the program, and so does one with `..` in it. Whether the file is there is for whoever reads it |

#### What the system and the program say to each other

`std::ui::app` also has what happens outside of the windows. All of it goes through the [`Inbox`](#work-that-takes-time) of the window, so a test sees it too.

```saanru
mod std;
use std::ui::app;
use std::ui::{Inbox, Ui};
use std::vec::Vec;

struct Player { songs: Vec<String>, is_playing: bool }
enum Msg { Opened(Vec<String>), Again, Play, Show, Quit }

fn update(p: &mut Player, msg: Msg, inbox: &Inbox<Msg>) {
    match msg {
        Msg::Opened(what) => {
            p.songs.extend(&what);
            app::badge(inbox, p.songs.len());
            app::notify(inbox, "Ready to play", what.join(", "));
        }
        Msg::Again => {}
        Msg::Play => { p.is_playing = !p.is_playing; }
        Msg::Show => { app::to_front(inbox); }
        Msg::Quit => { app::quit(inbox); }
    }
}

fn view(p: &Player) -> Ui<Msg> {
    ui {
        for s in &p.songs { text(s) }
        tray("Player", icon = if p.is_playing { "pause" } else { "play" }) {
            item(if p.is_playing { "Pause" } else { "Play" }, on_click = Msg::Play)
            item("Show", on_click = Msg::Show)
            separator()
            item("Quit", on_click = Msg::Quit)
        }
    }
}

fn main() {
    let inbox = Inbox::new<Msg>();
    app::on_open(&inbox, |what: Vec<String>| -> Msg { Msg::Opened(what) });
    app::on_reopen(&inbox, || -> Msg { Msg::Again });
    std::ui::run_with("Player", Player { songs: Vec::new(), is_playing: false }, inbox, update, view);
}
```

| Function of `std::ui::app` | Meaning |
|---|---|
| `on_open(&inbox, what: fn(Vec<String>) -> M)` | `update` gets this message when the user opens files with the program, or a link with one of its `schemes`: whole paths, and links as they are. Also for those that it was started with |
| `on_reopen(&inbox, message: fn() -> M)` | when the user starts the program again while it runs, with its icon in the Dock or in the menu of the desktop, or presses one of its notifications |
| `notify(&inbox, title: str, text: str) -> bool` | shows a notification. `false` where there is none, and before the window is open |
| `badge(&inbox, n: i64) -> bool` | puts a number on the icon of the program, or takes it away for 0. `false` where there is none |
| `to_front(&inbox)` | brings the main window to the front, also out of the Dock |
| `set_text_size(&inbox, percent: i64)` | makes all letters so much larger or smaller than the system says, from 50 to 400, and with them what is measured in `rem` and the rows of a `list` |
| `quit(&inbox)` | ends the program as Quit in its menu does. `run_guarded` can still say no |
| `is_bundled() -> bool` | whether it runs from where `saanru bundle` puts it |

- **`on_open` and `on_reopen`** come before `run_with`. What the program is started with counts on both systems: links, and the paths of what is there. Other arguments,
  such as `--loud` or a file that is missing, are only in [`arg`](#os-files-process).
- **"Open with", links and notifications need a bundle on macOS**: there the system knows a program by it. Without one `notify` gives `false`. The first
  notification asks the user, and after a no `notify` still gives `true`: what is shown is up to the system.
- **`tray`** is an element of `view`, so its menu always says what the model does. It has a menu for each press, or with `on_click` only for the right button. One program has one.
  On Linux it is a `StatusNotifierItem`, which KDE, XFCE, Cinnamon and Ubuntu show, and GNOME with an extension. Where nobody shows it, nothing happens.
- **On Linux** `badge` is always `false`: no desktop says whether it shows one. `to_front` is a wish, too, and most desktops grant it only right after the user did something.
  The windows have the `id` as their Wayland `app_id` and as `WM_CLASS`, so the desktop finds the icon.
- **A second start on Linux**: a program from a bundle that has `on_open` or `on_reopen` runs once for each user, as on macOS. The second one gives the first one what it was started
  with, over D-Bus (`org.freedesktop.Application`), and ends with status 0 before it opens a window. What stands before `run_with` has run then, so do nothing there
  that a second program must not do. If the first one does not answer within 5 seconds, or there is no D-Bus, the second one opens its own window. A
  program that is not in a bundle, as with `saanru run`, always opens its own.
- **In a page** `notify` asks the user the first time and gives `false` after a no, without `https`, and where the browser has none. `badge` works where the browser has it, for pages
  that the user has installed. The others are an error of the compiler there.

## `std::path`

Paths are a `str`:

| Function | Meaning |
|---|---|
| `join(a, b) -> String` | `a` + `/` + `b`, avoiding a double slash |
| `basename(p) -> String` | last component |
| `dirname(p) -> String` | everything before the last `/` (`.` when none) |
| `extension(p) -> String` | text after the last `.` after the last `/`, or empty |

## `std::io`

A `Reader` goes through a file or stdin from its start to its end. The program has the line or the chunk
that it works on in memory, and a buffer of 64 KB, however much there is to read.

```saanru
mod std;
use std::io::Reader;
use std::result::{Maybe, Result};

// The lines with a word in them and their numbers, from a file or from stdin.
fn main() -> Result<(), String> {
    let input = if arg_count() > 2 { Reader::open(arg(2))? } else { Reader::stdin() };
    let mut n = 0;
    while let Maybe::Yes(line) = input.line()? {
        n += 1;
        if line.contains(arg(1)) { println(n, line); }
    }
    Result::Ok(())
}
```

| Function | Meaning |
|---|---|
| `Reader::open(path: str) -> Result<Reader, String>` | a file, from its start. What cannot be opened is an `Err`, and so is a folder |
| `Reader::stdin() -> Reader` | what the program gets on stdin |
| `Reader::text(text: str) -> Reader` | a text, to test a function that takes a `&Reader` |
| `r.line() -> Result<Maybe<String>, String>` | the next line without its end, which is `\n` or `\r\n`. The last line needs none |
| `r.chunk(most: i64) -> Result<Maybe<String>, String>` | the next `most` bytes as they are, with the ends of lines. It is less at the end, and up to 3 bytes less where a character would be cut, but never an empty text |
| `r.clone() -> Reader` | the same reader: what one of them reads, the other does not get |

- Each call gives one of three. `Ok(Maybe::Yes(text))` is a line or a chunk, `Ok(Maybe::No)` the end, and
  `Err(why)` says what went wrong, as in `cannot read access.log: Input/output error (os error 5)`. So a
  blank line is not the end, and what an error cuts off is no line. `input.line()?` hands on the error.
- An error is a value here and never stops the program, so [`--no-traps`](CLI.md) accepts these calls.
  `read_line`, `stdin_read_all` and `file_read` do stop it.
- A line has to fit into memory. Where it may not, such as in a file of 5 GB with one line, use `chunk`.
- There is one stdin. All readers of it, `read_line` and `stdin_read_all` go on where the last one stopped,
  in every task and thread. Whoever is in the middle of a line gets the rest of it before others read.
- While stdin or a pipe has nothing yet, other [tasks](#stdtask) go on. What the program has printed is
  shown before, such as a question. A run-time error that stops a task there loses nothing: the next one
  that reads gets what the task had of its line.
- A `Reader` stays on the thread that made it (`E_THREAD`). A thread makes its own.
- The file is closed with its last `Reader`, also when a task was in the middle of a line and had to stop:
  whoever writes to a FIFO finds out with the next write. It stays open longer in two places. A variable of a
  closure or a task keeps a `Reader` that it has given away until its block ends. And a `Vec` or a `Map` can
  keep its first one after another has taken its place, until it goes itself.
- While the file is open it stays the same one, also when it is renamed or removed. A FIFO only opens when
  somebody writes to it, and until then all tasks wait.
- What is not UTF-8 comes as it is, as with `file_read`. `valid_up_to()` finds it. A run-time error shows such
  a text as it is, too, but with `--json` a `U+FFFD` stands for each part that is not UTF-8.
- C functions that read stdin by themselves, such as `getchar`, miss what a `Reader` or `read_line` has
  read ahead.

`file_read` and `stdin_read_all` have all of it in memory. That is right for a document that the program
needs as a whole. `file_read(path, from, size)` goes back and forth in a file.

`benchmarks/packages/dates_log.snru` reads times, and writes each of them in another form. This is how long it
takes, and the most memory that it has, with a log of each size
(`python3 tests/stream_test.py target/release/saanru --large 100`, best of 3 runs, Apple M5 Pro):

| | 1 MB | 100 MB |
|---|---:|---:|
| `file_read(path).lines()` | 14 ms, 2.8 MB | 622 ms, 106.7 MB |
| `Reader::open(path)` | 14 ms, 1.9 MB | 628 ms, 1.9 MB |
| `Reader::stdin()`, a file | 13 ms, 1.9 MB | 651 ms, 1.9 MB |
| `Reader::stdin()`, a pipe | 13 ms, 1.9 MB | 617 ms, 1.9 MB |

## `std::fs`

| Function | Meaning |
|---|---|
| `read_lines(path: str) -> Vec<String>` | all lines of a file at once, as `lines()` gives them |
| `write_lines(path: str, lines: &Vec<String>) -> bool` | write the lines, each with `\n` after it |
| `read(path: str) -> Result<String, String>` | all of a file that may be missing or not for everybody, where `file_read` would stop the program |
| `replace(path: str, bytes: str) -> Result<(), String>` | write a file so that it has either all of `bytes` or what was in it before |
| `replace_private(path: str, bytes: str) -> Result<(), String>` | the same for a file that only the user can read |
| `copy(from: str, to: str) -> Result<(), String>` | copy a file of any size |
| `rename(from: str, to: str) -> Result<(), String>` | give a file or a folder another name on the same disk. A file with that name is gone then |
| `create_dirs(path: str) -> Result<(), String>` | make the folder and all around it that are not there. One that is there is fine |
| `create_private_dirs(path: str) -> Result<(), String>` | the same, and nobody else can look into those that it makes |
| `modified(path: str) -> i64` | when it was changed last, in milliseconds as `clock_ms` counts them, or -1 when it is not there |

`read_dir` is with the [builtins for files](#os-files-process). An error has the name and the reason of the system:
`cannot write /etc/x: Permission denied (os error 13)`.

- `replace` and `copy` write a new file in the same folder and move it into place. So nobody ever reads half of it, and
  a program that is killed meanwhile leaves the old file, and perhaps a file `.saanru-PID-N` next to it. `replace` waits until all of it is on
  the disk, which can take some milliseconds. `copy` does not.
- A file that was there keeps its rights, and a link still leads to it. A copy of a file has the rights of that file, as with `cp`. Who has
  the old file open goes on reading it. What is no file on a disk, such as `/dev/null`, is refused.
- In a page, files are in memory until it closes. All folders are there, and `modified` is 0.

### What changes in a folder

`std::fs::watch(path: str) -> Result<Watcher, String>` has the system tell what changes in a folder and in all folders inside, from
now on: FSEvents on macOS, inotify on Linux. Nothing asks again and again, and it costs nothing while nothing changes.

```saanru
mod std;
use std::fs::Change;
use std::result::Result;

fn main() -> Result<(), String> {
    let w = std::fs::watch("covers")?;
    loop {
        match w.next().await {
            Change::Created(path) => println("new:", path),
            Change::Modified(path) => println("written:", path),
            Change::Removed(path) => println("gone:", path),
            Change::Reread(folder) => println("read all of it again:", folder),
            Change::Ended(why) => { println("no more:", why); break; }
        }
    }
    Result::Ok(())
}
```

| Change | Meaning |
|---|---|
| `Created(path)` | there is something new by this name: it was made, or got this name, or took the place of what had it, as with `replace` |
| `Modified(path)` | whoever wrote the file has closed it. It need not be another text than before |
| `Removed(path)` | nothing has this name any more, because it is gone or has another one. What was in a folder went with it |
| `Reread(folder)` | more happened than could be told, somewhere in this folder. Read it again; what comes after this is newer |
| `Ended(why)` | nothing more comes: the folder itself is gone or has another name, or the system watches no more folders |

- `next() -> Task<Change>`. A path begins as `watch` was given it. A file that gets another name is a `Removed` and a `Created`, and a
  folder that comes from elsewhere is a `Created` for it and for each thing in it.
- **The same change can come twice, and what was there a moment before `watch` can come as new.** So take a change as "look at this path".
  On macOS what happens to a path within 50 ms comes together: a file that was made and removed is only a `Removed`.
- Up to 16,384 changes wait for a program that is busy. After that it gets one `Reread` in place of all of them.
- Rights and dates are not told, nor what is behind a link. In Linux each folder counts for `fs.inotify.max_user_watches`; if there are too many,
  `watch` says so, and a folder around the one that is watched can get another name without a word.
- For a single file, watch its folder. Editors, and `replace`, put a new file in its place.
- The watching ends with the `Watcher`: no thread and no open file is left. A task that still waits in `next` gets `Ended`.
- A window gets the changes as messages from a task: `async { loop { match w.next().await { .. => inbox.send(..) } } }`.
- The interpreter refuses `watch`, and so does the compiler for a page.

## `std::dirs`

Where a program keeps what is its own, and where the user keeps things. `app` is the name of the program.

| Function | macOS | Linux |
|---|---|---|
| `data(app: str) -> Result<String, String>` | `~/Library/Application Support/APP` | `$XDG_DATA_HOME/APP`, or `~/.local/share/APP` |
| `cache(app: str) -> Result<String, String>` | `~/Library/Caches/APP` | `$XDG_CACHE_HOME/APP`, or `~/.cache/APP` |
| `config(app: str) -> Result<String, String>` | the same as `data` | `$XDG_CONFIG_HOME/APP`, or `~/.config/APP` |
| `music() -> Result<String, String>` | `~/Music` | what `user-dirs.dirs` says, or `~/Music` |
| `downloads() -> Result<String, String>` | `~/Downloads` | what `user-dirs.dirs` says, or `~/Downloads` |

The first three make the folder, with the rights `0700`. One that is there keeps its rights. The other two need not be there. An error is that
`HOME` is not set, that the folder cannot be made, or a name with a `/` in it. A page has no such folders, so it is an error of the
compiler there: it has `std::settings`.

## `std::settings`

What a program remembers from one start to the next: `settings.json` in `std::dirs::config(app)`, with the rights `0600`.

```saanru
mod std;

fn main() -> std::result::Result<(), String> {
    let mut s = std::settings::open("Afterglow");
    let volume = s.get_int("volume").unwrap_or(80);
    s.set_int("volume", volume - 5);
    s.set("theme", "dark");
    s.save()
}
```

| Function | Meaning |
|---|---|
| `open(app: str) -> Settings` | reads them. Without a file there are no values |
| `get(name: str) -> Maybe<String>` | a text, or a number, `true` or `false` as it is written |
| `get_int`, `get_float`, `get_bool`, `get_list` | the value if it is of that kind: `Maybe<i64>`, `Maybe<f64>`, `Maybe<bool>`, and `Maybe<Vec<String>>` for a list of texts |
| `set(name: str, value: str)` | a text |
| `set_int`, `set_float`, `set_bool`, `set_list(name: str, values: &Vec<String>)` | the same for the others. An infinite number or a NaN is not there when it is read |
| `remove(name: str)` | the value is gone |
| `save() -> Result<(), String>` | writes all of them with `std::fs::replace_private` |

- Nothing is written before `save`. If the program ends in the middle of it, the settings from before are still there.
- A program starts whatever is in the file. If that cannot be read, there are no values, and `s.problem` says why. What is no object of
  JSON goes to `settings.json.broken` when `save` writes a new one.
- Values that the program does not know stay as they are, also lists and objects.
- Two programs that write the same settings do not see each other: the last one counts.
- In a page they are in the `localStorage` of the browser, which all pages of a server share. The user can clear it, and `save` is an error
  where the browser keeps nothing.

## `std::json`

A flat-object JSON subset: strings and bare scalars (numbers, `true`, `false`,
`null`).
No nested objects/arrays: for these and for large files there is the package `json`, `saanru install json`.

| Function | Meaning |
|---|---|
| `escape(s: str) -> String` | what stands in a JSON string for this text: `"`, `\` and control characters are escaped |
| `quote(s: str) -> String` | `"` + escaped text + `"` |
| `object(keys: &Vec<String>, values: &Vec<String>) -> String` | render `{"k":"v",...}` with both sides quoted |
| `parse(text: str) -> JsonObject` | returns members read before the first error. Lookup returns the first duplicate. Iteration keeps all members in order |
| `parse_strict(text: str) -> Result<JsonObject, String>` | require one complete UTF-8 flat object with unique names and JSON scalar values |

Both parsers read all escapes of JSON, also `\u00e9` and pairs such as `\ud83d\ude00`. For `parse_strict`
half of a pair is an error, and so are escapes that JSON does not have, nested values, invalid scalar
spellings and trailing input. For `parse` half of a pair is a `U+FFFD`.
The registry package supports nested objects. Its default
parser keeps the last value for a repeated key. Use `json::parse_strict` in
package 0.2.3 to reject repeated decoded names at any depth.

`JsonObject` methods: `len()`, `contains(key: str)`, `get(key: str)`
(empty string when absent), `key_at(i)`, `value_at(i)`.

```saanru
mod std;

fn main() {
    let o = std::json::parse("{\"name\": \"saanru\", \"n\": 3}");
    println(o.len(), o.get("name"), o.get("n"));
}
```

## `std::http`, `std::tls` and `std::net`

A web server and client, encrypted connections, and sockets. They need native code on macOS or
Linux. [WEB.md](WEB.md) has examples, every method and the limits of a server. The client also works in
[a page of a browser](WEB.md#in-a-page-of-a-browser).

| Item | Meaning |
|---|---|
| `std::http::serve(address: str, handler: fn(&Request) -> Response) -> Result<(), String>` | answers requests until the program is told to stop |
| `std::http::Server`, `Router`, `Request`, `Response`, `Writer` | a server with options, routes and files, and what handlers work with |
| `std::http::websocket(r: &Request, talk: fn(&WebSocket)) -> Response` | goes on as a WebSocket |
| `std::http::get(url) -> Result<Reply, String>`, `post(url, body)`, `request(method, url) -> Call` | ask another server, with `http://` or `https://` |
| `std::http::connect(url) -> Result<WebSocket, String>` | a WebSocket of another server, with `ws://` or `wss://` |
| `std::http::Client` | the same, and keeps connections to use them again |
| `std::http::encode(text: str) -> String`, `decode(text)` | text as a part of a URL, and back |
| `std::tls::connect(address: str) -> Result<Stream, String>`, `Client`, `Server` | encrypted connections; a client checks the certificate |
| `std::net::connect(address: str) -> Result<Stream, String>`, `listen(address) -> Result<Listener, String>` | connections over TCP and Unix sockets |

`std::wire` is the part that reads HTTP. Programs do not need it. The compiler proves that no input
makes it stop with an error, and `tests/run.sh` checks that this stays so.

## `std::task`

`async { .. }` starts a task, and `.await` waits for its value. Tasks take turns on one thread, so
they are for work that waits. For work that computes there are [threads](#concurrency).

```saanru
mod std;
use std::result::{Maybe, Result};
use std::task::Channel;
use std::task::attempt;

fn main() {
    // Three workers take jobs from one queue, and put what they find in another.
    let jobs: Channel<i64> = Channel::new(10);
    let found: Channel<i64> = Channel::new(10);
    for w in 0..3 {
        let jobs = jobs.clone();
        let found = found.clone();
        async {
            while let Maybe::Yes(n) = jobs.receive() {
                sleep_ms(1);
                found.send(n * n);
            }
        };
    }
    for n in 1..7 { jobs.send(n); }
    jobs.close();
    let mut sum = 0;
    for i in 0..6 {
        if let Maybe::Yes(x) = found.receive() { sum += x; }
    }
    println(sum);

    let slow = async { sleep_ms(1000); "done" };
    match slow.await_for(5) { Maybe::Yes(x) => println(x), Maybe::No => println("not yet") }

    let limits = [1, 2];
    match attempt(|| -> i64 { limits[jobs.len() + 2] }) {
        Result::Ok(n) => println(n),
        Result::Err(e) => println(e),
    }
}
```

```text
91
not yet
bounds in `main`: index 2 out of bounds for array of length 2 (tasks.snru:33)
```

| Item | Meaning |
|---|---|
| `Task<T>` | what `async` gives |
| `t.await -> T` | waits for the value, and consumes the task. A run-time error of the task goes on here |
| `t.await_for(ms: i64) -> Maybe<T>` | the value, or `Maybe::No` if it takes longer. The task goes on then |
| `t.is_done() -> bool` | whether it has ended |
| `attempt(work: fn() -> T) -> Result<T, String>` | runs `work`, and gives a run-time error in it as `Result::Err`. The text has the kind, the function, the message and the place |
| `finally(work: fn() -> T, cleanup: fn()) -> T` | runs `work` and then `cleanup`, also after a run-time error that an `attempt` further out catches. The error goes on then |
| `pause()` | lets the other tasks go on first, for long computations |
| `Shared::new(value: T) -> Shared<T>` | one value that tasks and closures share. `clone` gives the same one |
| `s.get() -> T`, `s.set(value: T)` | reads and replaces it |
| `Channel::new(room: i64) -> Channel<T>` | a queue with room for some values, at least one. `clone` gives the same one |
| `c.send(value: T) -> bool` | puts a value at the end, and waits while the queue is full. False if it is closed |
| `c.receive() -> Maybe<T>` | takes the first value, and waits while there is none. `Maybe::No` once it is closed and empty |
| `c.try_receive() -> Maybe<T>` | takes a queued value immediately. An empty channel gives `Maybe::No` |
| `c.close()`, `c.is_closed() -> bool`, `c.len() -> i64` | nothing more can be sent; whether that is so; how many values are in it |
| `on_thread(work: fn() -> T) -> Task<T>` | runs `work` on another [thread](#concurrency), and gives a task for its value |
| `Port::new(room: i64) -> Port<T>` | a queue between [threads](#ports), for 1 to 16,777,216 values. `clone` gives another handle, which can go to a thread or to C |
| `p.send(value: T) -> bool` | puts a value at the end, from any thread. It never waits: false if the queue is full or closed |
| `p.send_waiting(value: T) -> bool` | the same, but waits while the queue is full |
| `p.receive() -> Maybe<T>`, `p.try_receive() -> Maybe<T>` | as those of a `Channel` |
| `p.close()`, `p.is_closed() -> bool`, `p.len() -> i64` | as those of a `Channel`, from any thread |

- `sleep_ms`, the connections of `std::net`, `std::tls` and `std::http`, input that is not there yet
  ([`Reader`](#stdio), `read_line`, `stdin_read_all`), and `.await` on a [thread](#concurrency) and on
  [Python and JavaScript](INTEROP.md#waiting) let other tasks go on. `join`, `exec`, reading
  files and calls of C do not: they stop the whole thread. Give such a call to `on_thread`, or put it into
  `spawn(|| { .. })` and `.await` that ([SPEC.md](SPEC.md#concurrency)).
- A task has a stack of 1 MB, of which only what it uses takes memory. Recursion that is deeper ends the
  program, also in an `attempt`.
- An error in `work` gives back what it had in use, such as memory and connections, and stops the tasks
  that use its variables ([SEMANTICS.md](SEMANTICS.md#3-traps)).
- An `attempt` that goes well costs about 75 ns, and an error microseconds: on an Apple M5 Pro 14, and 81
  through ten functions with a text each; in a Linux virtual machine on it 1.5 and 6.4. For errors that are
  expected, use a `Result`.
- Values give back memory, connections and handles by themselves. What they do not know of needs a `finally`: a
  value that goes back to a pool, or a transaction on a connection that others use as well. Its cleanup can
  wait. After an error in both, the first one counts. An error that ends the program runs no cleanup, and
  neither does one in a [C library](INTEROP.md).
- When every task waits for another one, the `attempt` that began last has the error.
- Tasks, `Shared` and `Channel` stay on their thread. Only a [`Port`](#ports) goes from one to another.
- An ordinary `Task<T>` runs until it ends. Use a channel to combine results from several tasks.
- Tasks are the same in the interpreter, also on Windows. It has no sockets, and no Python or JavaScript to
  wait for.

The rules of the language are in [SPEC.md](SPEC.md#tasks).

### Ports

A `Port<T>` is a queue between threads. While a task waits at one, the others go on, and the thread uses no
processor when there are none:

```saanru
mod std;
use std::result::Maybe;
use std::task::{on_thread, Port};

fn main() {
    let steps: Port<i64> = Port::new(16);
    let to = steps.clone();
    let t = spawn(|| {
        for i in 1..4 { to.send(i * 100); }     // where it is, while it computes
        to.close();
    });
    while let Maybe::Yes(n) = steps.receive() { println("at", n); }
    join(t);

    let words = str_from("a thread for one value");
    let task = on_thread(|| -> i64 { words.len() });
    println(task.await);
}
```

- What is sent moves to the other thread, or is copied whole if something else has a part of it, as with `spawn`. It can
  be all that a thread can be given: no task, no `Channel` and no handle of C (`E_THREAD`). A port can go through a port.
- C sends from its own threads, with the functions of [`saanru_port.h`](INTEROP.md#messages-from-other-threads).
- A window gets what comes with [`inbox.send_later_all`](#stdui).
- `receive` ends with `close`. A thread that was given a port is done as well when nobody else has it any more: its
  `receive` gives `Maybe::No` then, and `send_waiting` false. On the thread that made the port that is a deadlock, unless
  something else goes on: `E_RUNTIME_DEADLOCK`. As long as another thread or C has it, waiting is no deadlock.
- `on_thread` takes a closure as `spawn` does, and that cannot borrow. An error in it ends the program.
- An error that an `attempt` catches first waits for the threads that borrow from the functions that it leaves. One of those
  that waits at a port never ends then, as nobody serves it: give a thread that waits what it owns, such as a `clone()`.
- After 61 values that were there at once the other tasks have a turn.
- A port has a lock, so within one thread a `Channel` is faster: 10 to 12 ns for a number, against 62 to 74 ns through a port, also from another
  thread (`saanru run benchmarks/ports.snru` twice on an Apple M5 Pro that had much else to do, each the best of five rounds). Waking a
  thread that sleeps takes microseconds, and `on_thread` starts one each time, so it is for work of a millisecond or more.
- The interpreter runs a thread where it starts, so what that sends always has room, and it cannot wait for something that is sent
  later (`E_RUNTIME_UNSUPPORTED`). A program does the same there if it does not depend on how fast its threads are.

### Cooperative task scopes

`Scope::real()` runs children against the monotonic clock. For a deterministic
schedule on both backends, `Scope::virtual_time(start_ms)` takes a nonnegative
initial time and advances to the next deadline without a wall-clock sleep.

`scope.add(poll, cleanup)` registers two owned callbacks and returns a child ID
starting at zero. The poll function receives the current time in milliseconds.
`Poll::Done` finishes the job, `Poll::Yield` makes it ready again, and
`Poll::Sleep(ms)` makes it ready at the poll time plus the nonnegative delay.
`Poll::Fail(message)` ends the scope with that cause. Out-of-range deadlines and
caught callback errors also fail the scope. Jobs with equal deadlines run in
the order they became ready, so yielding moves a child behind its ready peers.

`scope.run(&token)` observes a token from `cancel_token()` between turns.
Holding a clone lets another callback call `token.cancel()`. After the first
failure, no sibling receives another poll. Every registered cleanup runs once
per invocation, even for a child whose first poll never started. Finished jobs
receive `Exit::Succeeded`, a failing poll receives `Exit::Failed`, and pending
jobs receive `Exit::Cancelled` in registration order. A failing cleanup after
an otherwise successful poll becomes the first error. Further cleanup errors
preserve the original outcome. The result is `ScopeOutcome::Completed`,
`Cancelled`, or `Failed(child_id, message)`.

`scope.race(&token)` returns `Won(child_id)` when the first child finishes
successfully, after finalizing pending siblings. An empty race returns
`Completed`. `scope.run_for(&token, limit_ms)` sets a nonnegative timeout
from the start of the run. The scheduler checks the deadline before each poll.
A due timeout wins ties with ready jobs and
returns `TimedOut` after cleanup. Either operation signals the token when
cancelling pending children. A poll waiting for a message can use
`channel.try_receive()` and return `Poll::Sleep(ms)` while the queue is empty.

On a real scope, `scope.add_task(start, wake, cleanup)` registers an existing async
function through a starter of type `fn(CancelToken) -> Task<Result<(), String>>`.
The starter runs under the scope's error handler on its first turn. Its worker
can return `Err` or raise a runtime error. The first observed failure stops
new polls. Each async worker receives a private cancellation token at startup.
On cancellation the scope signals it and wakes a registered worker blocked in
`Reader.line()` or `Reader.chunk()`. Its read returns `Err("input cancelled")`,
also inside of an [`attempt`](#stdtask) of that worker.
Any partial line or chunk goes back to the input and other readers can continue. What comes after
that is for who reads next, also with another reader of the same pipe or terminal.
Further reads by the cancelled worker return the same error. The scope calls every pending child's `wake()`
before joining the first worker. Use a wake hook such as `|| { gate.close(); }`
for a worker blocked on that channel. Then each worker joins before its own
cleanup and before the scope returns. An unstarted worker never calls its
starter. Wake hooks must return promptly and permit their workers to finish.
A worker waiting in an uninterruptible host call can delay the join.

Each poll must return to the scope to allow cancellation or another child to run.
Use the poll time and `Poll::Sleep` for a replayable timer. A poll that uses
ordinary `sleep_ms`, launches detached work, or calls a host library inherits
that operation's normal scheduling and cleanup behavior. The scope owns the
registered callbacks. It cannot interrupt a blocked foreign call or impose a
schedule on arbitrary stackful `async` tasks. A poll or cleanup that traps gives
back what it had in use, as in an [`attempt`](SEMANTICS.md#3-traps).
When an error elsewhere stops the task that a scope runs in, because that task uses
variables of the function that failed, the scope ends as if it had been cancelled:
it signals its workers and runs the cleanups of all jobs that are not done.

```saanru
mod std;
use std::task::{Scope, ScopeOutcome, Poll, Exit, Shared, cancel_token};

fn main() {
    let visits = Shared::new(0);
    let count = visits.clone();
    let mut scope = Scope::virtual_time(100);
    scope.add(|now: i64| -> Poll {
        count.set(count.get() + 1);
        if count.get() == 1 { return Poll::Sleep(5); }
        assert(now == 105, "timer");
        Poll::Done
    }, |reason: &Exit| {});
    match scope.run(&cancel_token()) {
        ScopeOutcome::Completed => assert(visits.get() == 2, "two turns"),
        _ => assert(false, "expected completion"),
    }
}
```

## `std::py` and `std::node`

Modules and packages are used without these, with `use python::numpy as np;` and `use npm::lodash;`
([INTEROP.md](INTEROP.md#python-and-javascript)). These modules also call names supplied at run time,
start other processes, and let several JavaScript calls use one view of a numeric vector.

| Function | Meaning |
|---|---|
| `std::py::call(module: str, function: str, args: str) -> Result<String, String>` | calls a function in the process, with a JSON array of arguments. The result is JSON |
| `std::node::call(package: str, member: str, args: str) -> Result<String, String>` | the same for JavaScript |
| `std::node::view<T>(values: &mut std::vec::Vec<T>) -> Js` | creates a writable JavaScript typed array for a numeric element type. Reuse the result across calls. Its length is fixed when created |
| `std::py::run(code: str) -> String` | runs `python3 -c <code>`, and gives what it printed |
| `std::py::run_with_input(code: str, input: str) -> String` | the same, with `input` on stdin |
| `std::py::run_file(path: str) -> String` | runs `python3 <path>` |
| `std::node::run(code)`, `run_with_input(code, input)`, `run_file(path)` | the same with `node` |
| `std::py::shell_quote(s: str) -> String`, `std::node::shell_quote(s)` | text as one word for `sh` |

`call` needs native code. The others start `python3` or `node` from `PATH`, and work in the interpreter
too.

```saanru
mod std;

fn main() {
    let out = std::py::run("print(6 * 7)");
    println(str_trim(out));
}
```

## Builtin functions

### Output

| Function | Meaning |
|---|---|
| `print(v)` | print a value with no newline |
| `println(v)` / `println()` | print a value followed by a newline, or just a newline |

Printing formats: integers in decimal, floats with six fractional digits
(`%.6f`, or `nan`, `inf` and `-inf`), booleans as `true`/`false`, strings as their bytes, arrays as
`[a, b]`, tuples as `(a, b)`, structs as `Name { field: value }`, enums as
`Enum::Variant(payload)` and `dyn Trait` values as their concrete value.
Integers print as signed or unsigned according to their type.

A native program writes in large pieces to a file or a pipe. All that it has printed is there when it ends,
and while it waits for input.

### Numeric and logic

| Function | Meaning |
|---|---|
| `len(x)` | length of an array, `Vec`, `str` or `String` (`i64`) |
| `sqrt(x)`, `floor(x)`, `sin(x)`, `cos(x)` | `f64` math |
| `pow(a, b)` | `f64` power |
| `abs(x)` | absolute value |
| `min(a, b)`, `max(a, b)` | minimum / maximum |
| `x as T` | numeric cast; integer-to-integer casts truncate to the target width; float-to-integer saturates |
| `hash(x) -> i64` | the same number for equal values, in every run; for what can be a key of a map |

### Strings

| Function | Meaning |
|---|---|
| `str_new() -> String` | empty string |
| `str_from(s: str) -> String` | owned copy of a `str` |
| `str_push(s: String, t: str) -> String` | append, returning the string (consumes `s`); the statement `str_push(s, t);` appends in place |
| `str_concat(a: String, b: String) -> String` | concatenate (consumes both) |
| `str_slice(s, start, end) -> String` | byte range; run-time error when out of range or inside a UTF-8 character |
| `str_upper(s)`, `str_lower(s)`, `str_trim(s)` | ASCII case conversion, trim whitespace |
| `str_len(s) -> i64` | byte length |
| `str_byte(s, i) -> u8` | the byte at `i`; run-time error when out of range |
| `str_find(s, needle, from: i64 = 0) -> i64` | first offset at `from` or after it, or -1; also `s.find(needle, from)` |
| `str_contains(s, needle) -> bool` | substring test |
| `str_eq(a, b) -> bool` | text equality |
| `str_parse_int(s) -> i64`, `str_parse_float(s) -> f64` | the same as `s.to_int()` and `s.to_float()` |
| `int_to_str(n) -> String` | decimal string of an `i64` or `u64` |
| `float_to_str(x, decimals) -> String` | with that many decimals, 0 to 100, or six when they are left out; rounded to the closest, and to the even digit when two are as close |
| `float_shortest(x) -> String` | the fewest digits that read back as `x`: `0.1`, `100`, `1.5e-7`, `1e21`; for files and other programs |
| `format(template: str, args: [String; N]) -> String` | replace `{}` in order with `args`, which are only read, and `{:>5}` with a layout as in an `f"..."` ([SPEC §11](SPEC.md#11-expressions)); `{{` and `}}` are literal braces. Most of the time `f"{a} is {b}"` is shorter |
| `cstr_from(s: str) -> CStr` | NUL-terminated C string |
| `cstr_from_string(s: String) -> CStr` | same from an owned string |

The texts of floats do not depend on the locale. Reading takes a number such as `-12.5`,
`.5` or `2e-3`, not `inf` or `nan`; one that is too large for an `f64` is infinite. An
`f32` is written as the `f64` it is: `float_shortest(x as f64)`.

### Heap buffers (used by `Vec`)

| Function | Meaning |
|---|---|
| `buffer_filled(n, seed) -> Buffer<T>` | heap array of `n` copies of `seed`, at most 2^32, which gives the element type; a literal takes the one that is wanted: `let b: Buffer<u8> = buffer_filled(4, 0);` |
| `buffer_empty() -> Buffer<T>` | one without elements or storage |
| `buffer_grow(b, n, x) -> Buffer<T>` | `b` with `n` elements, if that is more than it has. The new ones are 0, `false`, `""` or made of these; only for a type without such a value, such as a function, they are `x`. It takes `b`, and moves what is in it where nothing else has it |
| `buffer_len(b) -> i64` | element count |
| `buffer_owns(b) -> bool` | whether elements of this type own memory, such as `String`s; known at compile time |
| `buffer_get(b, i) -> T` | read; bounds-checked |
| `buffer_set(b, i, x)` | write; bounds-checked |
| `buffer_ptr(b) -> Ptr` | pointer to the first element (native only); `i8`..`u32` elements have their C layout, `u8` is one byte |

### OS, files, process

| Function | Meaning |
|---|---|
| `arg_count() -> i64` | number of program arguments (`arg(0)` is the program/script name) |
| `arg(i) -> str` | argument `i`; run-time error when out of range |
| `env(name: str) -> String` | environment variable, empty when unset |
| `process_id() -> i64` | process id |
| `exec(cmd: str) -> String` | run `sh -c cmd`, return stdout |
| `exec_status(cmd: str) -> i64` | run `sh -c cmd`, return exit status, or -1 if a signal ended it |
| `read_line() -> String` | one line from stdin without `\n` and any `\r` before it, for an answer to a question. `""` for a blank line and at the end: a [`Reader`](#stdio) says which. Run-time error when stdin cannot be read |
| `stdin_read_all() -> String` | everything left on stdin at once; run-time error when it cannot be read |
| `file_read(path: str) -> String` | file contents at once; run-time error when unreadable. For one line after the other there is [`Reader`](#stdio) |
| `file_read(path: str, from: i64, size: i64) -> String` | a piece of it, for a file of any size: from byte `from` on at least `size` bytes, and then up to the end of the line. `""` at the end of the file, and without `size` all that is left. The next piece begins at `from + piece.len()`, and comes from the same file, even if its name belongs to another one by then |
| `file_read(path: str, from: i64, size: i64, end: str) -> String` | the same up to the next `end`, for example `";"`. With `""` it is `size` bytes, and what the last character needs |
| `file_write(path: str, contents) -> bool` | write (create/truncate) a file |
| `file_append(path: str, contents) -> bool` | append to a file |
| `file_exists(path: str) -> bool` | whether the path exists |
| `file_size(path: str) -> i64` | size in bytes, -1 when missing |
| `is_file(path: str) -> bool` / `is_dir(path: str) -> bool` | type tests |
| `remove_file(path: str) -> bool` | delete a file |
| `create_dir(path: str) -> bool` | create one directory |
| `std::fs::read_dir(path: str) -> Result<Vec<String>, String>` | each entry as a separate name sorted by bytes, including names containing line breaks. Reports an unreadable directory as an error |
| `list_dir(path: str) -> String` | sorted entries, one per line (empty when unreadable) |

### Time and randomness

| Function | Meaning |
|---|---|
| `clock_ms() -> i64` | wall-clock milliseconds since the Unix epoch |
| `monotonic_ms() -> i64` | monotonic milliseconds (process-relative in the interpreter) |
| `sleep_ms(ms: i64)` | sleep. Other [tasks](#stdtask) of the thread go on |
| `rand_i64(lo: i64, hi: i64) -> i64` | pseudo-random integer in `[lo, hi)` |

### Concurrency

| Function | Meaning |
|---|---|
| `spawn(f: fn()) -> Thread` | run a zero-argument closure on another thread (pthreads natively; immediately in the interpreter) |
| `join(t: Thread)` | wait for the thread to finish. The tasks of this thread wait too |
| `t.await` | wait for the thread `t` to finish, while the other tasks go on |

`async` and channels are in [`std::task`](#stdtask).

### Testing

| Function | Meaning |
|---|---|
| `assert(cond: bool, msg: str)` | do nothing when `cond` is true, and then `msg` is not even evaluated; otherwise a run-time error with `msg` |

### FFI

| Function | Meaning |
|---|---|
| `null_ptr() -> Ptr` | null pointer |
| `ptr_is_null(p: Ptr) -> bool` | null test |
| `ptr_offset(p: Ptr, bytes: i64) -> Ptr` | byte offset |
| `ptr_read_i64(p: Ptr) -> i64` | read 8 bytes as a signed integer |
| `ptr_read_ptr(p: Ptr) -> Ptr` | read a pointer-sized word |
| `ptr_read_str(p: Ptr) -> str` | view a NUL-terminated C string |

See `docs/FFI.md` for `extern fn`, `extern struct` and callbacks.
