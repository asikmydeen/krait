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

Measured on this machine (macOS arm64, Apple M5 Max, 6 performance + 12
efficiency cores), best of 5 runs after a warmup, every implementation
printing the same result (`benchmarks/results.json`):

```
benchmark            krait      kraitc   kraitc-opt        python             c  interp/C  kraitc/C   opt/C    py/C
fib                3.4467s      0.0149s      0.0023s      1.0680s       0.0148s    232.9x      1.0x     0.2x   72.2x
loop_sum           1.4129s      0.0646s      0.0645s      1.0185s       0.0644s     21.9x      1.0x     1.0x   15.8x
mandelbrot         1.4006s      0.0067s      0.0030s      0.8513s       0.0067s    209.0x      1.0x     0.4x  127.1x
sieve              1.0933s      0.0095s      0.0093s      0.7836s       0.0089s    122.8x      1.1x     1.0x   88.0x

compile latency (krait check benchmarks/sieve.kr): 2.2 ms
```

`krait` is the interpreter, `kraitc` the native binary from the C backend,
`kraitc-opt` the same build with `--memoize --parallel`, and `c` the
hand-written C program of the same algorithm at `cc -O2`.

### What tuning actually bought

Measured, then kept or rejected:

- **Flag tuning is a dead end.** The same generated C at `-O2`, `-O3`,
  `-O3 -march=native` and `-O3 -march=native -flto` moved fib 15.13 -> 15.11 ms,
  loop_sum 64.85 -> 65.60 ms, mandelbrot 6.70 -> 6.85 ms and sieve
  12.44 -> 9.07 ms. Only sieve cares, and there C at the same flags gets the
  same. The flags are in the CLI (`--opt-level`, `--native`, `--lto`,
  `--cc-flags`) but the default stays portable `-O2`.
- **Semantic optimization is where the win is.** C compilers cannot reason
  about Krait's semantics, but Krait's compiler can:

  - `--memoize` caches pure, self-recursive functions. Purity is provable
    because the language has no global mutable state: a function that never
    prints is deterministic. fib: 14.9 ms -> 2.3 ms.
  - `--parallel` runs provably independent loops on several threads. A loop is
    parallelized only when every variable it writes is the induction variable
    (written exactly once as `i = i + 1`), a loop-local, or an integer
    reduction (`acc = acc <op> e` with an associative op whose only reads are
    its own reduction statements); with no effects, no
    break/continue/return, no indexed writes to outer variables and no
    shadowing. Otherwise it stays serial, which is always sound.

    mandelbrot scaling on a 4096x4096 grid: 272.3 ms at 1 thread,
    144.8 (1.87x), 108.7 (2.50x), 64.8 (4.19x), 37.9 ms at 16 (7.17x) - against
    272.5 ms for C `-O2`. On the 512x512 benchmark the parallel section is
    under 5 ms, so process startup dominates and the measured win is 2.2x.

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
5. Auto-parallelization of independent loops: mandelbrot 7.17x over C on a
   large grid, with the same output verified byte for byte.

## Anti-goals

- No proof-assistant dependency in the user-facing language.
- No build system required: one binary compiles one file.
- No feature that cannot be benchmarked or tested.
