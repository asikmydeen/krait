# External validation of Krait 0.2.3

Subsequent fixes, measurements and the current status of the Blood-inspired
features are recorded in [Adopting Blood features in Krait](BLOOD_ADOPTION.md).

A release build of Krait 0.2.3 passed published Unicode fixtures through Python, Node and Rust, matched the reference outputs on two cross-language CPU workloads, and passed 179 native sanitizer configurations. One API read favored Python, while the checked Krait loop and Rust batch were fastest among the seven implementations of the integer workload.

The tests ran on 26 December 2026 on a shared Apple M5 Pro, 18 cores, 48 GiB, macOS 27.3 arm64. Current Krait was `cf101a7c7728c897df436581ae5634a72eee7a2b`. The separate Blood-inspired Krait checkout was `daa2fa7ef584a7b4ab0384cc4293fe4926e0db70` and identified itself as 0.2.2. Blood was release 0.0.24. Krait used locked Cargo release builds. Each driver below records its own tool and fixture requirements. [Krait revision](https://github.com/asikmydeen/krait/commit/cf101a7c7728c897df436581ae5634a72eee7a2b) · [Blood release](https://github.com/anomalyco/blood/releases/tag/v0.0.24)

## Native execution and memory

Two ports of *Are We Fast Yet?* ran alongside the pinned upstream C++, JavaScript and Python implementations. Each executable verified the upstream result. The table gives median wall time over eight fresh processes per cell. Sieve counts primes to 5,000 one hundred times. Mandelbrot computes and checks a 220 × 220 image.

| Workload | Krait native | Clang C++ | Node 24.22.2 | CPython 3.12.14 |
|---|---:|---:|---:|---:|
| Sieve | 6.33 ms | 6.87 ms | 31.67 ms | 50.81 ms |
| Mandelbrot | 8.49 ms | 8.39 ms | 33.29 ms | 93.63 ms |
| Sieve peak RSS | 1.58 MiB | 1.56 MiB | 51.25 MiB | 13.45 MiB |
| Mandelbrot peak RSS | 1.58 MiB | 1.55 MiB | 50.36 MiB | 13.62 MiB |

Krait and C++ were within a millisecond on both. Process startup and module loading are included, which matters for Node and Python. Applications with persistent workers amortize startup. Different collection-heavy workloads can change the relative costs. Build time is excluded. The ports use i64 in Krait and the upstream integer type in each peer. [Workloads and commands](../benchmarks/validation/awfy/README.md) · [Raw time and RSS](../benchmarks/validation/awfy/results.json)

## Python, Node and Rust in one process

The Unicode Consortium supplies an expected result for each input. Krait called CPython's `unicodedata`, Node's string normalizer and the Rust crate `unicode-normalization` before comparing each returned string in Krait. All 19,074 rows, five inputs and four forms matched in each runtime, **381,480 comparisons per runtime and 1,144,440 in total**. Changing an expected column in a temporary copy made the program report five mismatches and exit 1. This covers the listed vectors in Unicode 15 normalization rule 1. It does not cover every possible Unicode string or every data type that can cross these interfaces. [Unicode driver and pins](../benchmarks/validation/interop/README.md) · [Results](../benchmarks/validation/interop/results.json)

A separate test compiled Node's actual C addon fixture, installed the local addon using `krait install npm`, and exercised three operations. It covered byte-vector multiplication, floating-point multiplication preserving negative zero, and a C-created external Int8Array returned to Krait. The Unicode test used a Rust crate and Python's standard library. Krait's own package tests separately exercise installing and restoring a Python wheel, an npm package and a Rust crate. [Node fixture](https://github.com/nodejs/node/tree/v24.22.2/test/js-native-api/test_typedarray) · [Krait integration fixtures](../tests/pypi_packages.py)

Package installation also exposed a reproducible discrepancy in 0.2.3. With Python 3.12 and 3.15 installed, creating a new PyPI environment always used the Python on PATH, even when the documented `KRAIT_PYTHON` selected the other version. After installation, overriding the build interpreter with a standalone Python correctly selects that interpreter's own packages. A wheel installed only in the project's environment is then unavailable. With the override unset, both versions ran the installed fixture and returned 42. These are distinct installer and build behaviors. [Six-case matrix](../benchmarks/validation/interop/python-selection.json)

For a timing control, the same native program prepared one vector of 1,048,576 i32 values. Each path computed the sum of `x + 1` and checked 134,742,016. Five fresh processes each ran all seven paths. These are median in-process times. Allocation of the input, interpreter startup and warm-up are excluded.

| Implementation of the work | One foreign call per element | One foreign call per buffer | Scalar / batch |
|---|---:|---:|---:|
| CPython 3.12.14 | 123.626 ms | 3.706 ms | 33.4× |
| Node 24.22.2 | 94.311 ms | 6.271 ms | 15.0× |
| Rust 1.98.1 | 0.797 ms | 0.100 ms | 7.9× |

The Krait-only loop took 0.325 ms. The ratios include each language's implementation of the inner loop, conversions and bridge work. The separate repository call fixtures provided a concrete profiling target. A JavaScript function which reads only the length of a lent Float64Array took 420 ns per call for 1,000 doubles and 45,564 ns for one million. The mutable-loan path shares this vector's storage. A separate checked control on one million doubles measured 66.6 µs per call with a fresh view and 0.155 µs with a reused JS view. Three fresh views of the same vector each added about 8 MB to Node's external-memory accounting. Fresh-view loops triggered over 500 collections per traced process, while reuse triggered zero. These are accounting and GC observations on Node 24.22.2. [Checked workload and method](../benchmarks/validation/foreign/README.md) · [Batch samples](../benchmarks/validation/foreign/batch_checked_results.json) · [Call and loan samples](../benchmarks/validation/foreign/foreign_calls_results.json)

## Dependency advisories

OSV-Scanner 2.8.1 checked Dispatch's 199 public package versions against pinned December 2026 advisory database snapshots. The inventory covered 149 npm versions, 42 crates.io versions and eight Python distributions in the installed Dispatch environment. A second offline scan reproduced the results.

| Affected version | Advisory groups | What the inventory establishes |
|---|---:|---|
| Lodash 4.17.21 | 2 | The backend lock selects this version. Upstream lists fixes at 4.17.23 and 4.18.0 respectively. |
| Chrono 0.4.42 | 1 | A RustSec maintenance notice marks the crate unmaintained and lists no fixed release. |
| pip 21.2.4 | 7 | This is a package-management tool in the example's Python environment. |
| setuptools 58.0.4 | 5 | This is a packaging tool in that same environment. |

The highest first-fixed versions listed for pip and setuptools require Python 3.10 or newer. Dispatch used 3.9.6. Usage of a matched API, reachability in the running application, and system-library coverage are separate questions. Krait's compiler Cargo.lock has **zero third-party crates**. Foreign packages installed by an application carry their own dependencies. [Advisory IDs and versions](../benchmarks/validation/advisories/findings.json) · [Scope, fixes and replay](../benchmarks/validation/advisories/README.md)

## Native safety and proof checks

| Check | Observed outcome | Scope |
|---|---|---|
| LLVM AddressSanitizer + UndefinedBehaviorSanitizer | 174 configurations passed | Native executables and three C host fixtures |
| LLVM ThreadSanitizer | 5 configurations passed | Three executables and two C host fixtures |
| Apple leaks | 165/165 eligible programs passed, including the Python C host | macOS leaks at exit with Krait allocations visible to malloc |
| SDK headers and downstream C | All 321 declarations checked, strict C11 client matched output | The SDK on this Mac and one real library client |
| LLVM source coverage | Client reached 178/1,088 lines, 31/171 functions and 46/158 branches in the generated geo.c | One C client and its generated translation unit |
| Z3 and Rust unit tests | Twelve linear-rule conditions were unsatisfiable, the guard test passed, and 32 Rust unit tests passed | The modeled rules and current tests |
| Krait audit checked against execution | All 65 observed runtime errors appeared in the audit, and all 16 effect fixtures matched | Project test programs on this host |

One C-host test could previously accept a successful marker alongside an unexpected diagnostic or incorrect secondary output. The validation branch now requires the host's successful exit, its full expected stdout and empty stderr. Memory-retention tests use the sanitizer's live allocation counter when instrumented. Both Debian GCC sanitizer runtimes also passed a separate 4,096-byte allocate/free check. The full macOS sanitizer run passed again with the stricter checks. [Commands, logs and scope](../benchmarks/validation/native/README.md) · [Test runner](../tests/sanitize_check.sh)

The macOS sanitizer runner skips Node-native fixtures, and the bundled CPython, V8 and Rust dependency binaries have their own instrumentation boundaries. The Linux allocation check covers the counter interface only. Krait's contracts apply to the Krait code the checker analyzes. An arbitrary imported package still has its host runtime's behavior and permissions. [Trust model](TRUST.md) · [LLVM sanitizers](https://clang.llvm.org/docs/AddressSanitizer.html) · [Rust compiler sanitizer guidance](https://rustc-dev-guide.rust-lang.org/sanitizers.html) · [CPython sanitizer build](https://docs.python.org/3.13/using/configure.html#cmdoption-with-address-sanitizer)

Rust Clippy's correctness group reported zero errors. The performance group reported `iter_overeager_cloned` at `src/codegen_c.rs` in the parallel-loop emitter. It clones all names in the write set before filtering locally declared names. Filtering first would avoid the discarded clones. We have no measured CPU cost for this warning. Reproduce it with the following command.

```sh
cargo clippy --release --locked -- -A clippy::all -D clippy::correctness -W clippy::perf
```

## Blood features and independent compute oracles

| Exercised capability | Krait 0.2.3 main | Krait ports branch | Blood 0.0.24 |
|---|---|---|---|
| Selected scalar Wasm exports | Flag rejected. Native serial backend matched 273/273 results | 12 valid modules, 273 results in each engine | 12 valid modules, 273 results in each engine |
| Test listing and selection | Tested flags rejected | Both CLI probes passed | Listing and single-test selection passed |
| Finite property and model fixtures | Imports unresolved | Both fixtures passed natively and interpreted | Seeded property shrank 535 to 1. Replaying the token reproduced the failure |
| Editor capabilities | No document symbols or folding advertised | Both advertised | Both advertised, plus workspace symbols |
| Test-result reuse | Both verdicts reported every time | Both verdicts reported every time | Executed 2 tests fresh, 0 unchanged, 1 after a dependency edit, 0 after restoration |

The Wasm checks used **127 upstream WebAssembly integer assertions** covering ten operations, plus **146 project pixel cases**. Wasm-tools validated all 24 binaries. Wasmtime and Node independently executed those same modules, giving **1,092 successful invocations** across the two exporters. Krait main's 273 native checks used the same input and expected bits. No whole-program Wasm, WASI, or general browser compatibility claim follows. The complete stock i32.wast file also exposed a Wasmtime diagnostic-wording mismatch at line 979 in a separate control that exercised only that engine. [Reproduction and upstream pins](../benchmarks/validation/wasm/README.md) · [Per-operation results](../benchmarks/validation/wasm/wasm_results.json)

Blood's isolated project also executed a fixed clock, in-memory filesystem and repeatable virtual-time task race. Its cache invalidated exactly the affected test and retained the unaffected verdict. Current Krait would benefit from separate test-result reuse and deterministic scheduling with injected time and I/O. Any verdict cache would have to track reachable Krait and foreign dependencies and explicitly handle externally observable state. [Feature probes](../benchmarks/validation/wasm/blood_features.py) · [Observed verdicts](../benchmarks/validation/wasm/blood_features.json)

## Compiler latency on an identical edit sequence

The generated project contains 2,082 functions. Each cell is a seven-round median wall time for a new CLI process in milliseconds. Each round starts with clean project caches. The next four commands reuse the files and database from that round. Both compilers correctly rejected the incompatible signature, then accepted the repair.

| Operation | Krait main | Blood paired with main | Krait ports | Blood paired with ports |
|---|---:|---:|---:|---:|
| Fresh check | 137.2 | 287.6 | 47.4 | 293.2 |
| Unchanged check | 133.9 | 15.9 | 38.9 | 17.5 |
| Edit an independent body | 135.9 | 35.8 | 39.6 | 37.6 |
| Break a called signature | 249.7 | 43.9 | 58.7 | 45.1 |
| Restore the signature | 138.3 | 15.1 | 40.4 | 15.1 |

Krait main had the faster fresh check. Blood was **8.4× faster** on an unchanged check in their paired run. The ports branch substantially reduced Krait's front-end cost, but still took 38.9 ms unchanged versus Blood's 17.5 ms. The main and ports series were collected separately, with Blood as the common control. The fixture has many small functions and no large generic or foreign dependency graph. [Generator and invocation](../benchmarks/validation/compiler/README.md) · [Main samples](../benchmarks/validation/compiler/main.json) · [Port samples](../benchmarks/validation/compiler/ports.json)

## Dispatch as a complete application

The sibling Dispatch project serves the same built React assets and implements the same order API in Krait, Node and Python. All three passed 40 API cases and served matching HTML, JavaScript and CSS. For one order-detail route, Grafana k6 validated all fields and all three history entries in **39,136 timed responses**. Each backend ran three rotated three-second trials with eight persistent HTTP/1.1 connections, a fresh copy of the 1,000-order database and 24 untimed warm-up requests.

| Backend | Median requests/s | Trial range | Median trial p95 |
|---|---:|---:|---:|
| Python | 2,241 | 2,124–2,457 | 5.13 ms |
| Krait | 1,332 | 1,260–1,366 | 9.28 ms |
| Node | 808 | 589–847 | 17.64 ms |

The Krait route calls Python's SQLite bridge. CPython was 3.9.6 for this application. Python used SQLite 3.54.0 and Node used 3.53.4. Rust date handling and npm price calculations were exercised by untimed functional requests. The timed comparison covers a warm database-backed read on a busy shared laptop, with the load generator on the same machine. Browser rendering, writes and sustained production traffic require separate measurements. All 17 temporary server groups and listeners closed. The sibling example lacks a Git revision, so the replay verifies 44 source, dependency and asset hashes and requires a prepared copy. [Replay instructions](../benchmarks/validation/web/README.md) · [API and asset parity](../benchmarks/validation/web/check.json) · [All timed trials](../benchmarks/validation/web/measure.json)

## Which established suites fit the next claim?

| Claim to test | Existing practice to reuse | Krait-specific acceptance condition |
|---|---|---|
| Release-to-release compiler latency | rustc-perf runs a corpus over compiler changes | Add pinned real Krait projects with generics, proofs and foreign dependencies to the edit sequence. Compare fresh and warm samples per project on the same dedicated host. [rustc-perf](https://github.com/rust-lang/rustc-perf) |
| Native runtime performance across applications | Are We Fast Yet? provides shared programs and verifiers. LLVM test-suite collects test programs and measurements | Port allocation-, dispatch- and collection-heavy workloads. Validate every result. Collect fresh process cost and warmed in-process throughput separately on arm64 and x86-64. Compiling LLVM's C and C++ corpus directly tests the downstream toolchain. [AWFY](https://github.com/smarr/are-we-fast-yet) · [LLVM test-suite](https://llvm.org/docs/TestSuiteGuide.html) |
| Foreign package compatibility | CPython and Node test their language implementations. Test262 specifies ECMAScript. pyperformance uses real Python applications | Exercise package installation, callbacks, exceptions, lifetimes and async completion through Krait entry points using upstream fixtures and independent expected values. Running an entire host's suite inside that host addresses a different claim. [CPython tests](https://github.com/python/cpython/tree/3.12/Lib/test) · [Node-API fixtures](https://github.com/nodejs/node/tree/v24.22.2/test/js-native-api) · [Test262](https://github.com/tc39/test262) · [pyperformance](https://github.com/python/pyperformance) |
| Service throughput, latency and saturation | TechEmpower supplies standard database, JSON and plaintext workloads. k6 supports explicit correctness and latency thresholds | Implement comparable database queries and connection policies. Validate returned bodies at several concurrency levels on separate client and server hosts. Record p95/p99, errors, CPU and memory alongside throughput. [TechEmpower](https://github.com/TechEmpower/FrameworkBenchmarks) · [k6 thresholds](https://grafana.com/docs/k6/latest/using-k6/thresholds/) |
| Checked semantics and proof-report accuracy | Hypothesis and QuickCheck generate ordinary typed inputs and shrink counterexamples | Run a bounded reference model over proof-relevant integers, loops and collections, then compare interpreter results, native results and reported proof status. Preserve each discrepancy as an ordinary deterministic regression. Krait's existing model and proof tests provide starting points. [Hypothesis](https://github.com/HypothesisWorks/hypothesis) · [QuickCheck](https://hackage.haskell.org/package/QuickCheck) · [Krait proof checks](../tests/proof_fuzz.py) |
| Safety of generated native programs | LLVM uses regression tests and sanitizers. Rust and CPython support sanitizer builds | Run the conditional Node sanitizer lane on Linux, expand independent host clients, and retain backend parity, failures, skips and scope with each release. Rust's Miri consumes Rust MIR. Krait's generated C and its reference interpreter need their own checks. [LLVM testing](https://llvm.org/docs/TestingGuide.html) · [Miri](https://github.com/rust-lang/miri) · [Krait's trust boundary](TRUST.md) |

The strongest release claims today are the exact interop outputs, the correctness of the specific compute exports and the timings on the named workloads. The highest-value follow-ups are profiling the size-dependent Node buffer loan, testing dependency-aware invalidation on real edits, and repeating the application benchmark with pinned server resources and longer trials.

## Repeat the release checks

With the 0.2.3 compiler and project virtual environments, the main suite completed **1,776/1,776 checks** with no reported skips. The independent compute suite passed including its Metal device and resident-library tests. The audit fixtures reported 65/65 runtime errors and matched 16/16 effect sets. The separate installer fix passed 509/509 registry checks, the PyPI, npm and Cargo package suites, 32/32 Rust unit tests, 110 guide snippets and a Windows cross-compile check. Windows execution and a full Linux release run were outside this measurement. [Language result](../benchmarks/validation/native/language.log) · [Audit result](../benchmarks/validation/native/audit.log)

Run from the repository root with a shared-library CPython, Node, Rust and a C compiler. Place the desired base Python on PATH before the other interpreters. For tests that install wheels, leave `KRAIT_PYTHON` unset so built programs use the project virtual environment.

```sh
cargo build --release --locked
cargo test --release --locked
env -u KRAIT_PYTHON tests/run.sh
sh tests/compute/suite.sh target/release/krait --metal
CC=clang UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1 tests/sanitize_check.sh
tests/leak_check.sh
python3 -B tests/audit_check.py
python3 -B formal/check.py
python3 -B formal/test_guards.py
```

The Metal and Apple leaks checks require macOS. Omit `--metal` for the portable compute suite. The formal scripts use the Z3 Python dependency recorded under `formal/`. Each external runner above documents the fixture revision and other tools it requires. Preserve raw samples and report the exact source revision, compared implementations, numerator, denominator and skipped cases when publishing a result.
