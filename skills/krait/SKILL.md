---
name: krait
description: Write, check, test and speed up Krait programs (.kr files), and call them from C or Python. Use for Krait compile errors, contracts (requires, ensures, invariant), audits of errors and effects, and `krait build --lib`.
---

# Writing Krait

Krait looks like Rust with fewer annotations, but it is its own language. Run
`krait guide` first: one page with the syntax, the builtins and the standard
library. Don't fill gaps from Rust. If a name is not on that page or in
`docs/STDLIB.md`, `krait check` will say so in milliseconds.

## The loop

1. Write the signatures with their contracts, then the bodies, then `fn test_*()`
   functions that `assert`.
2. `krait check f.kr --json` prints one JSON object per problem: `file`, `line`,
   `col`, `code`, `message` and often a `hint`. Fix the first and check again:
   later ones may follow from it. [references/errors.md](references/errors.md)
   goes by `code`.
3. `krait test f.kr --json` runs the tests, `krait run f.kr --json` the program.
   Exit status 0 is fine, 1 did not compile, 2 is a run-time error.
4. `krait audit f.kr --json` lists each place that may still stop with a run-time
   error, and the effects the program has.
5. `krait fmt f.kr --write`.

"It compiles" says nothing about the result. Compare it with something written
separately: known values, a slower obvious version, or the same job in Python.
The interpreter (`krait run --interp`) and the native build share the checker, so
both agreeing proves little about your logic.

## What was asked for, as a command

| Asked for | Command |
|---|---|
| contracts hold for certain | `krait check f.kr --require-proved` |
| every function says what it does | `krait check f.kr --require-contracts` |
| cannot stop with a run-time error | `krait check f.kr --no-traps` |
| no files, network or processes | `krait check f.kr --allow-effects print` (or `none`) |

These fail with exit status 1, and combine. `--require-proved` alone passes a
program that has no contracts. Don't get a pass by weakening an `ensures`,
adding a `requires` that callers cannot meet, or deleting a contract. Say which
one is open and why. [references/contracts.md](references/contracts.md) shows
what the prover can and cannot do.

## Habits to drop

| From Rust | In Krait |
|---|---|
| `*x` to read through a reference | just `x` |
| `pub`, lifetimes, `macro!()` | none of these exist |
| `where T: Show` | `<T: Show>`. `where { n > 0 }` after a type is something else: a condition on that parameter or result, which has to be proved |
| `Option`, `Some`, `None` | `std::result::Maybe`, `Yes`, `No` |
| `"text"` as a `String` | `str_from("text")`; `a.len()` of text is `str_len(a)` |
| `s[i]` on text | `str_byte(s, i)`, `str_slice(s, from, to)` |
| wrapping or panicking only in debug | overflow, bounds and division are always checked |
| `Vec::new()` | `std::vec::empty()`, or `std::vec::new(capacity, sample)` |
| `HashMap<K, V>` | `std::map::new()`: `String` to `i64` only |

## Fast code

Build with `krait build`; it is optimized and keeps the checks. Then:

- `Buffer<u8>` and `Vec<u8>` take one byte an element, `Vec<i64>` eight.
- Pass `&Vec<T>` and `&Buffer<T>`. Passing by value moves, and reading a `String`
  out of a `Vec` copies it.
- Make a `Vec` with the capacity it will need.
- `--no-check` drops the run-time checks. Use it to measure what they cost, not to ship.
- `--memoize` and `--parallel` change how the program computes. Name them when you
  report a time.

Measure the whole process, several times, and check the output of each run.

## Called from C or Python

`krait build f.kr --lib --strict-exports` writes a shared library, a C header and a
Python module, and fails if a function of the file cannot cross. Numbers, `bool`,
strings and buffers of numbers can. Put helpers in a module to keep them inside.

```krait
/// Counts the bytes equal to `wanted`.
fn count(data: &Buffer<u8>, wanted: u8) -> i64 {
    let mut n = 0;
    for i in 0..buffer_len(data) {
        if buffer_get(data, i) == wanted {
            n += 1;
        }
    }
    n
}

fn main() {}
```

From Python that is `f.count(b"a,b,c", 44)`, with no copy; a run-time error is
raised as `f.KraitError`. `docs/INTEROP.md` has the C side, who owns what, and
calling C, Python and Node from Krait. `examples/csv` is a whole library.
