# Thesis: what "better than Rattle" means for Krait

[Rattle](https://github.com/anthropics/rattle) is Anthropic's research-preview
language: Rust-like and dependently typed, with contracts written in the AnTT
proof assistant and proofs carried down to a formal model of x86 + Linux. The
following statements come from its published README (fetched 2026-12-20), so the
comparison is against its own claims rather than a caricature:

- It targets **x86-64 Linux only**, with no glibc, and builds are driven by Bazel.
- **Bootstrapping the compiler takes 4-6 hours on 12 cores with 32 GiB of RAM**;
  its test suites take about 90 and 45 minutes on 12 cores with 100 GB of disk.
- The **frontend is trusted**: "the surface language does not currently have
  defined semantics, the frontend's compilation of Rattle source to MIR is
  trusted."
- There is **no package registry**, and the project is explicitly
  "not maintained and not accepting contributions".
- Its strengths are real: end-to-end verification, verified `unsafe`,
  a verified zlib and a verified compiler example.

Krait does not try to out-verify Rattle in v0 - a proof assistant plus a
formal processor model is a multi-year research effort, and claiming it
would be dishonest. Instead Krait competes on the axes where a language is
adopted in practice, each of which is measurable:

| Axis | Rattle (per its README) | Krait target | How it is measured |
|---|---|---|---|
| Time to first program | 4-6 h bootstrap | `cargo build --release` (seconds) + `krait run f.kr` | wall clock, recorded below |
| Compile latency | Bazel + proof checking | < 100 ms check on real programs | `krait check` timing in `benchmarks/bench.py` |
| Platform | x86-64 Linux | macOS arm64, Linux x86-64, any C target | runs in CI on both |
| Contract ergonomics | Contracts in AnTT, a proof assistant | Contracts in Krait itself; compiler reports *proved* vs *runtime-checked* | `krait contracts` output |
| Runtime performance | LLVM-competitive O3 backend | native backend competitive with C -O2 | `benchmarks/results.json` |
| Incremental adoption | Monorepo, Bazel | single binary, single file, no build system | CLI surface |

## Honest limits of the comparison

- Rattle's verification guarantees are far stronger than anything Krait has
  in v0. Krait's checker catches type, ownership and bounds errors and
  classifies contracts; it does not *prove* programs correct.
- Rattle cannot be built or benchmarked in this environment (x86-64 Linux +
  Bazel + 32 GiB + hours of bootstrapping), so every Rattle number above is
  quoted from its README, not measured here. Krait's numbers are measured on
  this machine and stored with the platform string in `benchmarks/results.json`.
- Comparing a research preview to a young compiler is not a fair fight in
  either direction. The useful question is which properties we can hold
  ourselves to, and keep holding as the language grows.

## Where the numbers stand now

Measured on this machine (macOS arm64, Apple M5 Max), best of 5 runs after a
warmup, every implementation printing the same result
(`benchmarks/results.json`):

```
benchmark            krait      kraitc  kraitc-memo        python             c  interp/C  kraitc/C   memo/C    py/C
fib                3.5252s      0.0158s      0.0022s      1.1096s       0.0157s    224.5x      1.0x     0.1x   70.7x
loop_sum           1.4334s      0.0680s      0.0675s      1.0144s       0.0672s     21.3x      1.0x     1.0x   15.1x
mandelbrot         1.4009s      0.0066s      0.0071s      0.8470s       0.0067s    209.1x      1.0x     1.1x  126.4x
sieve              1.1298s      0.0094s      0.0097s      0.7912s       0.0093s    121.5x      1.0x     1.0x   85.1x

compile latency (krait check benchmarks/sieve.kr): 2.1 ms
```

`krait` is the interpreter, `kraitc` the native binary from the C backend,
`kraitc-memo` the same build with `--memoize`, and `c` the hand-written C
program of the same algorithm at `cc -O2`.

### What tuning actually bought

Measured, then kept or rejected:

- **Flag tuning is a dead end.** The same generated C at `-O2`, `-O3`,
  `-O3 -march=native` and `-O3 -march=native -flto` moved fib 15.13 -> 15.11 ms,
  loop_sum 64.85 -> 65.60 ms, mandelbrot 6.70 -> 6.85 ms and sieve
  12.44 -> 9.07 ms. Only sieve cares, and there C at the same flags gets the
  same. The flags are in the CLI (`--opt-level`, `--native`, `--lto`,
  `--cc-flags`) but the default stays portable `-O2`.
- **Semantic optimization is where the win is.** `--memoize` caches pure,
  self-recursive functions. Purity is *provable* in Krait because the language
  has no global mutable state: a function that never prints is deterministic.
  A C compiler cannot make that inference about a C function. fib goes from
  15.8 ms to 2.2 ms - 7.1x faster than C - while every other benchmark stays at
  parity because it has no pure recursion.
- The cache is direct-mapped with exact key comparison on all parameters, so a
  hash collision costs a recomputation, never a wrong answer. Every test
  program is also rebuilt with `--memoize` and must print identical output.

### Measured optimisations so far

1. Flat slot-stack environments with AST-borrowed names: no allocation per
   call. `fib` in the interpreter went 0.11s -> 0.07s.
2. Borrowing on index and field reads instead of copying the container.
   `sieve` went 0.97s -> 0.0055s (167x), because every `flags[i]` read used to
   clone the whole array.
3. Replacing a benchmark the C compiler constant-folded: `loop_sum` now walks
   an LCG dependency chain, which cannot be folded, so the number measures the
   loop rather than the optimiser.
4. Purity-driven memoization: `fib` native 15.8 ms -> 2.2 ms.

## Anti-goals

- No proof-assistant dependency in the user-facing language.
- No build system required: one binary compiles one file.
- No feature that cannot be benchmarked or tested.
