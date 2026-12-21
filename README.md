# Krait

A fast-compiling systems language with checkable contracts.

Krait is a Rust-flavoured language whose functions can state `requires` and
`ensures` contracts. The compiler reports, for every contract, whether it was
discharged statically or will be checked at run time, and the interpreter
enforces the rest at every call boundary.

```krait
fn abs(x: i64) -> i64
    requires { true }
    ensures { result >= 0 }
{
    if x < 0 {
        return -x;
    }
    return x;
}
```

## Quick start

```sh
cargo build --release
./target/release/krait run tests/pass/features.kr          # interpreter (reference semantics)
./target/release/krait build tests/pass/features.kr -o /tmp/features   # native via C
./target/release/krait contracts tests/pass/features.kr    # what is proved vs checked
./target/release/krait check tests/pass/features.kr
```

## Status

Working today: functions, `struct`s, enums, generics, traits, closures, tuples,
fixed-size arrays, heap buffers and vectors, reference parameters with lexical
borrow checking, contracts, refcounted heap memory freed at scope exit,
`if`/`while`/`for`/`match`, casts, ownership (move) checking,
contracts checked at run time, bounds-checked indexing, a
`proved`/`runtime-checked` contract report, and two backends: a tree-walking
interpreter (the reference semantics) and a C code generator that produces
native binaries running at 1.0-1.1x of hand-written C `-O2` on the benchmark
suite.

The C backend also does two optimisations a C compiler cannot: `--memoize`
caches pure recursive functions (purity is provable because there is no
global mutable state) and `--parallel` runs provably independent loops on
several threads.

Next: string library, compile-time contract proving (interval analysis),
generics, modules, and aggregate printing in the C backend.

## Layout

| Path | Contents |
|---|---|
| `src/` | The compiler: lexer, parser, checker, interpreter, CLI |
| `docs/` | [GUIDE.md](docs/GUIDE.md) (tutorial), [SPEC.md](docs/SPEC.md) (reference), [SEMANTICS.md](docs/SEMANTICS.md), [THESIS.md](docs/THESIS.md), [ROADMAP.md](docs/ROADMAP.md) and [TRUST.md](docs/TRUST.md) |
| `tests/` | `run.sh` plus pass / fail / runtime-fail programs |
| `examples/` | Small programs, e.g. `wordfreq.kr` (word frequency over a file) |
| `benchmarks/` | Equal-algorithm programs in Krait, Python and C, plus `bench.py` |

## Testing and benchmarks

```sh
tests/run.sh                     # the whole suite (both backends, LSP, fmt, ...)
python3 benchmarks/bench.py     # benchmark table
tests/linux_check.sh            # compile and run the emitted C on Linux (docker)
```
