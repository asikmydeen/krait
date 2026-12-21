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
./target/release/krait run tests/pass/features.kr
./target/release/krait contracts tests/pass/features.kr   # what is proved vs checked
./target/release/krait check tests/pass/features.kr
```

## Status

Working today: functions, `struct`s, fixed-size arrays, integer/float/bool/str
values, `if`/`while`/`break`/`continue`, casts, ownership (move) checking,
contracts checked at run time, bounds-checked indexing, and a
`proved`/`runtime-checked` contract report.

Next: an ahead-of-time C backend for native performance, string library,
compile-time contract proving, generics, modules.

## Layout

| Path | Contents |
|---|---|
| `src/` | The compiler: lexer, parser, checker, interpreter, CLI |
| `docs/` | [THESIS.md](docs/THESIS.md) and [SPEC.md](docs/SPEC.md) |
| `tests/` | `run.sh` plus pass / fail / runtime-fail programs |
| `benchmarks/` | Equal-algorithm programs in Krait, Python and C, plus `bench.py` |

## Testing and benchmarks

```sh
tests/run.sh
python3 benchmarks/bench.py
```
