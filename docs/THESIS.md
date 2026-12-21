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
benchmark            krait        python             c   krait/C    py/C
fib                0.0796s       0.0357s       0.0021s     37.9x   17.0x
loop_sum           0.1110s       0.1260s       0.0018s     61.7x   70.0x
mandelbrot         0.0788s       0.0588s       0.0022s     35.8x   26.7x
sieve              0.0055s       0.0144s       0.0016s      3.4x    9.0x

compile latency (krait check benchmarks/sieve.kr): 2.0 ms
```

The interpreter (no native backend yet) already beats CPython on `sieve` and
`loop_sum`, and is within 3-62x of C everywhere. For scale: `krait check` on a
real program is 2 ms end to end, against Rattle's 4-6 hour bootstrap.

Two measured optimisations got here:

1. Flat slot-stack environments with AST-borrowed names: no allocation per
   call. `fib` went 0.11s -> 0.07s.
2. Borrowing on index and field reads instead of copying the container.
   `sieve` went 0.97s -> 0.0055s (167x), because every `flags[i]` read used to
   clone the whole 20,000-element array.

## Anti-goals

- No proof-assistant dependency in the user-facing language.
- No build system required: one binary compiles one file.
- No feature that cannot be benchmarked or tested.
