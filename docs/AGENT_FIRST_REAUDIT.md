# Krait follow-up audit, 23 December 2026

**Decision — keep the critical and high priorities open.** Interoperability has advanced substantially. The original vector and diagnostic bugs are fixed. The original byte-buffer memory goal is met. The largest immediate risks for an agent workflow are inconsistent verification across commands and memory retained by failed library calls.

Compared [the original audit](AGENT_FIRST_AUDIT.md) at e0e6882 with an isolated Git archive of ede2011dddf9891bc65fd8443a3fe9da90e061ce on macOS arm64. Additional uncommitted work was tested separately. This is a local assessment. Remote CI, Linux, Windows, a fresh Rattle comparison and agent productivity trials were outside the measured results.

## Final checkpoint at 0e42f56

The concurrency work landed during this review. I built a fresh archive of 0e42f56 and repeated the checks below. Subsequent draft proof files are outside this checkpoint. The detailed baseline sections below refer to ede2011.

- The compiler now separates writable storage between threads. The pinned build passed 100 randomized concurrency comparisons with the interpreter, 102/102 sanitizer programs and 5/5 Rust unit tests. The strict suite passed 893/893 with Z3 enabled and no skips.
- The C++ and Rust byte round trips and 5,000-file Python CSV trial passed again. Imported contract locations remain correct. The watch discrepancy reproduced again, as did the 31.64 MiB rise in peak host memory during 32 failed calls.
- [225 additional samples](../benchmarks/audit/arm64-0e42f56.json) gave the same parity verdict. All five memory comparisons met the target. Three of five workloads met both timing targets. The following medians list Krait / C / Rust. Desktop load varies between runs, so compare within a run.

| Workload | Wall ms | CPU ms | Peak MiB |
|---|---:|---:|---:|
| Fibonacci | 25.33 / 17.13 / 17.06 | 24.32 / 15.99 / 15.77 | 1.61 / 1.59 / 1.80 |
| Recurrence | 71.26 / 71.60 / 71.71 | 70.12 / 70.47 / 70.27 | 1.62 / 1.59 / 1.80 |
| Sieve | 9.50 / 10.16 / 10.24 | 8.40 / 9.04 / 9.27 | 5.41 / 5.42 / 5.64 |
| Mandelbrot | 7.42 / 7.33 / 9.23 | 6.40 / 6.34 / 8.14 | 1.61 / 1.58 / 1.78 |
| Four million bytes | 4.09 / 3.06 / 4.37 | 3.03 / 2.04 / 3.17 | 5.45 / 5.44 / 5.64 |

## Original roadmap

| Priority | Area | Status and remaining acceptance criteria |
|---|---|---|
| Critical | Correctness and diagnostics | Partial. Empty get, index and pop trap in both backends, and imported contracts report math.kr line 4 correctly. JSON summaries show coverage. Watch mode fails to apply the requested checks. |
| Critical | Memory and numeric widths | Partial. Packed Buffer and Vec storage fixed the benchmark. Full u64, true f32 and cleanup of failed library allocations remain open. Vec clear still resets only length. |
| Critical | Agent authoring | Partial. Agent guide, skill, versioned summaries, effects and trap reports exist. No typed patch protocol with revision checks, constrained holes and measured agent outcomes was found. |
| High | Formal intermediate representation | Open. src/audit.rs inspects generated C. There is no independent proof of translation from source to executable. |
| High | Automatic verification and repair | Partial. Contract, trap and effect policies, SMT and model tests are useful. No general counterexample-driven repair loop or independently replayable proof receipts were found. |
| High | Interop and packages | Partial. Numeric buffers, strict exports and streaming CSV work. Failed calls can retain memory. src/manifest.rs still models path dependencies and link names. Native packages require compatible adapters and installed runtimes. |
| High | Native optimization | Partial. Narrow storage, hash lookup for larger string-to-i64 maps and improved reasoning across assignments landed. Two CPU and wall-time comparisons miss the prior target. |
| High | Concurrency and resource limits | Partial. Storage separation landed at 0e42f56 and passed the sampled tests. No general termination, CPU or memory bounds were demonstrated. |

## Verification evidence

- Locked release build succeeded. Rust tests passed 5/5. KRAIT_REQUIRE_ALL=1 initially reported 878/879 because Z3 was missing. With Z3 5.5.0 installed only in the temporary directory and selected via KRAIT_SMT, 878/878 passed. A PR workflow now exists in .github/workflows/check.yml.
- tests/sanitize_check.sh passed 100/100 under ASan and UBSan. It skips heap_free and disables leak detection. This does not establish that failed foreign calls release memory.
- Empty Vec with capacity 4 and seed 99 returned E_RUNTIME_BOUNDS and exit 2 for each of get(0), [0] and pop() separately in the interpreter and native build.
- A separate snapshot of the uncommitted sharing changes passed tests/race_fuzz.py --runs 100 --seed 1001 under ThreadSanitizer, with 50 parallel-loop and 50 thread programs matching the interpreter. The crew C host reported zero wrong results on four threads and the expected final division error. The full suite above applies only to the commit.

### Critical — watch mode reports success for rejected code

Save this as trap.kr and run the two commands below with the release compiler.

```krait
fn main() { let x = 0; println(1 / x); }
```

```sh
krait check trap.kr --json --no-traps --allow-effects none
krait check trap.kr --json --no-traps --allow-effects none --watch --max-checks 1
```

The first rejects division and printing, exit 1. The second reports ok, exit 0. The same watch result occurred in the separate snapshot. src/main.rs:264–277 dispatches watch before reading policies. watch_check at line 1222 invokes analyze only and observes only the entry file. Share the one-shot enforcement path and monitor imported dependencies. Until then use one-shot checks for acceptance.

The original --require-proved still accepts zero obligations by design. --require-contracts exempts main and tests. Running the example gives E_RUNTIME_DIV_ZERO. Use --no-traps for this specific requirement. An audit with status ok means the analysis ran successfully. Consumers must inspect its counts or enforce policies.

### High — host memory growth on failed calls

Build the following as retention.kr using krait build retention.kr --lib and import the generated Python module.

```krait
fn read_at(i: i64) -> i64 {
    let b = buffer_filled(131072, 42);
    buffer_get(b, i)
}
```

In a single Python process, call read_at(0) 32 times, catch KraitError from read_at(131072) 32 times, then repeat the first block. Peak RSS rose from 10.27 to 11.20, 42.86 and 43.88 MiB respectively. The failure block added 31.64 MiB for 32 one-MiB allocations. Peak RSS alone cannot establish live allocation counts. The pattern agrees with the documented cleanup limitation in [INTEROP.md](INTEROP.md). Add deterministic cleanup on exported error paths and repeat under allocation tracking. Require bounded growth across repeated failures, including nested allocations and mutable copy-back.

## Interoperability actually exercised

- The strict suite exercised SQLite and callbacks, Rust static library imports, Python and Node process and embedded fixtures, generated C and Python hosts, and strict export rejection.
- Built spans.kr and independently matched the C and Python fixtures for binary data including NUL, mutation, numeric arrays, errors and returned ownership. The unsupported Buffer<String> parameter made strict export exit 1 as intended.
- Additional C++17 and Rust hosts called spans_echo with bytes [0,255,42], verified the returned length and bytes, released the result through spans_free and checked spans_total returned 297. Both passed through the C ABI. These were focused smoke tests, not automatic arbitrary package imports.
- The C CSV host selected one of two rows and preserved escaped quotes. Python check.py --runs 5000 agreed with the reference for 5,000 files cut three ways. The strict CSV library passed --allow-effects none. Its audit reported 8 functions, 0 with ensures, 90 potential trap sites and no listed effects. These are unresolved checks, not 90 observed failures.
- Numeric spans support signed 8–64, unsigned 8–32 and f64. Borrowing is conditional. Some calls copy. Text still uses NUL termination. Host-side ownership, lengths, non-overlap and runtime compatibility remain caller responsibilities.

## Performance

[225 fresh samples](../benchmarks/audit/arm64-ede2011.json) from the [same runner](../benchmarks/audit/compare.py). Each cell lists Krait / C / Rust medians from 15 measured runs after warmup. Default checked Krait, C -O2 and Rust opt-level 2. All outputs agreed. The benchmark ran before enabling Z3.

| Workload | Wall ms | CPU ms | Peak MiB |
|---|---:|---:|---:|
| Fibonacci | 20.70 / 14.95 / 14.93 | 19.78 / 14.04 / 13.92 | 1.61 / 1.59 / 1.80 |
| Recurrence | 63.32 / 63.25 / 63.40 | 62.31 / 62.21 / 62.35 | 1.61 / 1.59 / 1.80 |
| Sieve | 8.89 / 9.21 / 9.37 | 7.74 / 8.28 / 8.32 | 5.42 / 5.42 / 5.64 |
| Mandelbrot | 6.35 / 6.21 / 7.94 | 5.44 / 5.32 / 7.01 | 1.61 / 1.58 / 1.78 |
| Four million bytes | 3.54 / 2.63 / 3.55 | 2.59 / 1.69 / 2.58 | 5.45 / 5.44 / 5.64 |

Byte RSS fell about 83% from 32.17 MiB. All five process peaks were within the prior 10% upper limit against both baselines. Three workloads met the 5% wall and CPU upper limit on these medians. Fibonacci and bytes still took about 38% and 35% longer than C. The byte workload used about 53% more CPU time than C. These short desktop trials include startup and do not establish sustained or cross-platform parity.

## Next decisions

1. Require identical policy outcomes from watch and one-shot checks, including when an imported file changes.
2. Verify allocation balance across failed foreign calls before relying on long-lived hosts.
3. Extend concurrency validation to Linux. Add resource-limit tests and real host-level performance measurements.
4. Measure agent task success and repair cost before replacing syntax. Track formal semantics and proof validation independently from test coverage.
