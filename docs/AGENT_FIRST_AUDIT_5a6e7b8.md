# Krait verification follow-up, 23 December 2026

**Revision 5a6e7b840e4581be1f67e83bf6e34a97baeb7f1c compared with [0e42f56](AGENT_FIRST_REAUDIT.md)**

The two issues that blocked watch-based acceptance and repeated failed host calls no longer reproduce. The checked byte loop meets the original timing target. The project also gained proof replay and single-precision arithmetic. Full unsigned 64-bit support remains open, as do the larger agent-authoring and formal compilation goals.

## Verification on macOS arm64

Tested a fresh Git archive with a locked release build, Apple Clang 21.0.0 and rustc 1.100.1. These are local results. The benchmark used default compiler settings without Z3. The strict suite used an explicit temporary Z3 5.5.0 binary.

- The strict suite passed 928/928 with KRAIT_REQUIRE_ALL=1 and Z3 enabled.
- Rust unit tests passed 8/8. ASan and UBSan checks passed 108/108. ThreadSanitizer runs matched the interpreter for 50 parallel-loop and 50 threaded programs, starting at seed 1001.
- The earlier division-by-zero program now produces identical JSON and exit 1 with and without watch mode under --no-traps --allow-effects none. The dedicated watch test matched all 78 comparisons, including changes to dependencies. Keep using --no-traps for this requirement. --require-proved alone allows a program with no contracts.
- Repeated the [original host memory experiment](AGENT_FIRST_REAUDIT.md) with the same read_at function. The Python process peaked at 11.19 MiB before and after two sets of 32 failed calls, versus about 31.64 MiB of growth in one set before. The next 32 valid calls also worked. The C allocation tracker found less than 160,000 bytes of growth per 10,000 calls in all 12 cases and zero wrong results. External resources such as database handles remain the caller's responsibility.
- Vec.clear now discards backing storage for owning elements and retains capacity for plain values. The new f32 model matched 1,728 reference results bit for bit. Python passed the mutable and returned f32 buffer checks.
- The u64 declaration with literal 9223372036854775808 still fails at parsing. See the integer limit in [SPEC.md](SPEC.md).

## Interoperability

C++17 and Rust callers passed the previous embedded-NUL byte echo, release and sum tests through the C ABI. The generated Python spans fixture matched its reference output. The strict CSV library matched 5,000 reference files split three ways. Its static report fell from 90 to 71 potential trap sites. These are locations with unresolved checks, not observed failures. It passed --allow-effects none but failed --no-traps and --require-contracts. None of its eight functions has an ensures clause.

## Proof replay

The compiler and tools/check_evidence.py both accepted 21 proofs for tests/pass/running_sums.kr and four for benchmarks/audit/bytes.kr. The latter includes a bound on the running sum based on remaining iterations and the largest byte value. Replaying the byte evidence against examples/closures.kr failed as expected.

The generated-program test with 200 seeds starting at 356 exercised 198 accepted programs and 7,047 proved obligations without a reported contradiction. It rejected 591 of 594 edited proof files. A diagnostic rerun showed the other three still satisfied the Python arithmetic checker. The test measures arithmetic validity, not identity with the original file.

The compiler reconstructs obligations from source. The independent Python tool checks arithmetic within the evidence. It cannot establish that the supplied facts model the source correctly. The frontend, generated C and target compiler remain trusted, and there is no verified translation to machine code. See [TRUST.md](TRUST.md).

## Performance

[225 samples](../benchmarks/audit/arm64-5a6e7b8.json) from the unchanged [comparison runner](../benchmarks/audit/compare.py). Each cell gives medians for Krait / C / Rust, 15 rounds after warmup. Outputs agreed. The prior goal allows at most 5% extra wall and CPU time and 10% extra peak process memory against both baselines.

| Workload | Wall ms | CPU ms | Peak MiB |
|---|---:|---:|---:|
| Fibonacci | 22.11 / 15.04 / 15.00 | 21.13 / 14.16 / 14.07 | 1.61 / 1.59 / 1.80 |
| Recurrence | 64.94 / 65.17 / 65.15 | 63.82 / 63.81 / 64.02 | 1.61 / 1.59 / 1.80 |
| Sieve | 9.55 / 9.51 / 9.80 | 8.34 / 8.44 / 8.57 | 5.42 / 5.42 / 5.64 |
| Mandelbrot | 6.70 / 6.68 / 8.35 | 5.68 / 5.65 / 7.33 | 1.62 / 1.58 / 1.78 |
| Four million bytes | 2.83 / 2.88 / 3.76 | 1.84 / 1.85 / 2.74 | 5.47 / 5.44 / 5.64 |

Four workloads met both timing targets, up from three. All five met the memory target. The byte loop went from 1.34 times C wall time to 0.98 times. Fibonacci still took 1.47 times ordinary C wall time.

In a [separate 45-sample comparison](../benchmarks/audit/arm64-5a6e7b8-checked-fib.json), fibK used default Krait, fibC used cc -O2 -ftrapv, and fibR used rustc -C opt-level=2 -C overflow-checks=yes. All produced 9227465. Median wall times were 24.24 / 24.67 / 24.89 ms and CPU times were 23.22 / 23.51 / 23.71 ms. This supports the explanation that overflow checks account for much of the difference. The languages still have different error handling. These short trials include process startup and do not establish cross-platform performance.

## Remaining work

1. Implement the full u64 range through literals, arithmetic, conversions, interpreter, ABI and exported buffers. Add round trips for 2^63 and 2^64 minus one.
2. Specify CSV behavior for invalid inputs and bounded buffers. Add meaningful postconditions and use the 71-site report to prioritize proof work.
3. Add typed, revision-aware agent edits and measure cost per independently accepted task. The new evidence interface helps verification. Agent repair success is still unmeasured.
4. Keep formal core semantics, validated code generation, resource budgets, reproducible dependency manifests and native package adapters as separate open milestones. No Linux, Windows or remote CI result was inferred here.
