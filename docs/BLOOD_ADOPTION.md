# Adopting Blood features in Krait

This work integrates the research ports with Krait 0.2.3 and addresses findings
from the external validation. The comparison used Blood 0.0.24, store vintage
`e480e909`. The published compiler, upstream implementation and paired probes
are identified in the original study. The table below covers all twelve areas
of that review. [Blood implementation study](BLOOD_COMPARISON.md) ·
[Release baseline and external suites](EXTERNAL_VALIDATION.md)

## What works and what comes next

| Area | Available in this tree | Next implementation and acceptance test |
|---|---|---|
| Incremental checks and affected tests | Desugaring shares declared names. Watch reuses parsed modules and qualified names across compatible edits. Each changed program goes through the type and proof checker. `test --reuse` tracks passing scalar tests and their transitive calls, constants and contracts. | Give declarations stable identities across processes and record their interface reads. Compare every reused result and diagnostic with a fresh check through changes to imports, defaults, contracts and generic bodies. A cache miss runs the checker. |
| Services and grants | `std::services` has system and fixed clocks, plus disk and in-memory text stores. Consumer code accepts a typed provider. `--allow-effects` audits a program's reachable native effects. | Introduce explicit service requirements and transitive package grants. Diagnose an undeclared file access through a dependency and exercise substitutions without touching the disk. |
| Structured concurrency | Applications can inject time and I/O for business logic. Existing Krait tasks still run on the ordinary scheduler. | Specify ownership and cleanup on cancellation, then implement task scopes, an injectable timer queue and a reference scheduler. Replay the same competing wakeups, first failure and sibling cleanup on both backends. |
| Property and model testing | `std::testing` supports seeded scalar draws, bounded multi-draw shrinking and versioned replay tokens. `std::model` explores finite integer-state graphs breadth first and distinguishes a violation, exhausted exploration and a reached limit. | Extend model traces with named actions, state encodings, fairness and liveness where a complete finite search can support the claim. Test a known counterexample and a bounded inconclusive result for each new mode. |
| Ownership and lowering | The interpreter and generated C have differential, sanitizer and ownership-model checks. Explicit JavaScript views have identity and lifetime tests. | Add checked origins for returned borrows and stable guard identities through lowering. Exercise nested reborrows, early exits and codegen guard elision against the interpreter and a verifier independent of the optimization. |
| Derivation and application APIs | Native Rust, Python and Node interop works in one application. API snapshots describe resolved Krait source declarations. | Start with one opt-in application schema for existing JSON libraries, then derive host bindings. Require round trips, field diagnostics and compatibility checks before extending this to database rows and HTTP routes. |
| Performance engineering | `check --timings` reports front-end stages. The compiler benchmark has an opt-in regression gate for raw timings or same-round Blood controls. It rejects incompatible or incomplete measurements. | Collect generic-, FFI- and proof-heavy applications on dedicated machines. Establish per-workload budgets from a stable distribution, then evaluate profile-guided code generation against those workloads. |
| Packages and workspaces | `krait why NAME` follows a shortest path through the resolved local Krait package graph, including dependency aliases. The native ecosystem installers delegate to npm, pip and Cargo. | Add explicit workspace members, project toolchain selection and package-level grant review. Test multi-root lock restoration, offline builds, differently named aliases and incompatible requirements. |
| Portable exports | `compute --emit-wasm` exports checked scalar u32 maps. `--wasm-buffer` also exports a guarded in-place unary or zip batch. Node and Wasmtime execute the exports. | Add explicit host imports and an application ABI, then exercise a standalone WASI program with controlled I/O. Whole-program browser and WASI execution each need their own integration test. |
| Editors and migrations | LSP serves document and workspace symbols, including unsaved buffers, and brace folding. `agent api-diff --deny-breaking` compares current source or saved snapshots. | Build reference-aware rename and previewable migrations. Require identical diagnostics after applying a migration and across multi-file editor overlays. |
| Language and library boundaries | API snapshots cover named source declarations, generic signatures, fields, variants, traits and methods. Breaking declaration changes can fail CI. | Add explicit export lists, compatibility for contracts and refinement expressions, and resource cleanup rules. Gate each rule on downstream callers that must continue to compile and run. |
| Native UI, mobile and libraries | The Dispatch web example uses a React frontend and a Krait backend with native ecosystem adapters. Compute kernels can also run in a browser engine. | Exercise a shared Krait core from an Objective-C or JNI host in a simulator. Verify input, text, accessibility and disposal before promising a supported mobile target or an independent widget library. |

## What Krait 0.3.0 has

Krait 0.3.0 is the first release with this work. The preceding table records the state
before it and the feature criteria from the study. The following results cover the
implementation in the release.

| Area | Development result and scope |
|---|---|
| Incremental checks | `check --incremental` records stable identities and reuses declaration dependency scans. The checker and proof kernel still run on the final tree. Warm/fresh comparisons cover import retargeting, defaults, contracts, failing and repaired generic bodies, and corrupt cache records. |
| Services and grants | `[capabilities].requires` declares required native services and `allow` limits effects across calls and package aliases. A three-package regression rejects both a missing declared service and an actual undeclared file read. Package checks also account for callbacks supplied by an application. The existing in-memory provider fixture exercises disk-free substitution. |
| Structured concurrency | Cooperative jobs support explicit cancellation, virtual time, first failure, race, timeout and ordered finalizers. An independent scheduler matched 512 schedules on each backend. A real-time scope also accepts existing async workers, signals and wakes all pending children before joining them, and runs each finalizer after its join. In 0.3.x an interpreter task that blocks until a later child starts has no suspension point, up to the [work after 0.3.1](#after-031-tasks-in-the-interpreter). Guarded callbacks release memory-only captures and shared function references with a surviving owner on failure. Other variables of a function that fails stay in memory, up to the [work after 0.3.1](#after-031-an-error-gives-back-what-it-leaves). |
| Model exploration | Named-action safety, deadlock and weakly fair liveness checks report replayable traces. The graph oracle agreed across 16,384 cases; the new fixtures distinguish a witness, complete exploration and a reached budget. |
| Ownership and lowering | Emitted C annotates proved bounds and arithmetic elisions. The lowering test replays evidence in a separate process, validates both native and interpreted output and checks stable identities after line edits. Checked shared scalar returns may refer to one borrowed parameter or its inline record fields, including forwarding and early exits. Mutable or multiple origins and indexed projections remain unsupported. |
| Application schemas | An opt-in JSON record schema generates Krait, Python, JavaScript and Rust bindings. The quote example exercises required fields and a string enum against each host JSON library, including the Krait interpreter and native backend. |
| Performance | Three applications have output-checked ordinary and profile-guided builds with separate training input. They take as many cycles as with 0.2.3, [within 1 %](#against-krait-023). Profile-guided builds stay something to choose: in the smoke run they helped one application and slowed two. No budgets in milliseconds are set, because no machine was reserved for that. |
| Packages and workspaces | Workspace list, install, check, test and grant review operate on explicit member roots. A toolchain pin selects an independently installed binary and checks its reported version. Offline fixtures restore removed installs from member locks and exercise different aliases and incompatible requests. |
| Portable exports | Whole commands build with `--target wasm32-wasip1` and explicit scalar host imports. Wasmtime checked stdin and a directory grant. Chrome ran the same stdin program and invoked a custom host import. |
| Editors and migrations | The language server previews a multi-file rename for ordinary project functions and constants, checks the virtual edit and compares bindings before returning edits. Fixtures cover unsaved modules, alias references and name capture. |
| Library boundaries | Explicit package export lists also hide transitive dependency paths. V2 API snapshots cover contracts and refinements. A downstream executable exercises private implementation changes, tightened refinements and tightened preconditions. Resource cleanup on task failure has its own tests and limits. |
| Mobile hosts | A checked Krait pixel function ran in a UIKit application on an iPhone 18 Pro simulator with iOS 27.2. The fixture dispatched a button action, read the label and accessibility value, and verified disposal with weak references. |

Reproduce the new host and workload checks with the [whole-program WASI fixture](../tests/wasi/commands.py),
[iOS simulator driver](../tests/mobile/simulator.py), [workspace regressions](../tests/workspace_test.py)
and [application performance runner](../benchmarks/validation/applications/README.md).
The [schema guide](SCHEMA.md) describes the generated wire format and compatibility checks.

## After 0.3.1: an error gives back what it leaves

Up to 0.3.1 an error that `std::task::attempt` catches left behind what the functions between them
had. `std::http` has an `attempt` around each request, so a server lost something with every request
that failed, and one index out of bounds in a transaction locked its database for all others.
Now the error leaves one function after the other, and each gives back what it has
([rules](SEMANTICS.md#3-traps)). The probes ran natively on an Apple M5 Pro with macOS 27.3, once each.

| Probe | 0.3.1 | Now |
|---|---|---|
| Memory after 50,000 errors in an `attempt`, with 100 texts each | 363 MB | 1.9 MB |
| Memory of a web server after 6,000 requests that failed, with 100 texts each | 45.4 MB | 2.2 MB |
| Connections to another server that 300 failed requests leave open | 248, as many as the limit allows | none |
| SQLite with a connection for each request, after an error in a transaction | later ones get "database is locked" | works |
| SQLite with one connection for all requests, after an error in a transaction | later ones get "cannot start a transaction within a transaction" | works with `std::task::finally` around it |
| A thread that reads variables of the function that failed | reads what is there now | is joined first |
| Tasks that all wait, inside of an `attempt` | end the program | an error that is caught |
| An error in work that `--parallel` gives to another thread | ends the program | an error that is caught |
| An error in a function that Python or JavaScript calls, while another task uses that language | can come up in the other task | comes up where it belongs |
| The second wait for a Promise that never settles | ends the program with status 0 | an error, as the first |

[`tests/fault_test.py`](../tests/fault_test.py) has the checks, calls and waits of the test programs fail one
at a time, and compares memory, files and objects of other languages with what was there before.
After 33,000 such errors in 214 programs, on macOS and on Linux with GCC and Clang, nothing is left behind.
Of 165 programs without tasks and `attempt` 163 have the same machine code as with 0.3.1. One differs in
one instruction, and one calls function values that it has just made, which were never given back before.
The [API server](REAL_TASKS.md) takes as many instructions for a request as before, within 0.2 %.

`std::task::finally(work, cleanup)` is new. It is for what values do not know of, such as that transaction
or a value from a pool, and also runs its cleanup when an error passes. A `Scope` uses it, so its jobs are
cancelled and cleaned up when an error elsewhere stops the task that it runs in. The package
`sqlite` 0.1.2 does not use it yet, so [the program has to](WEB.md#errors-in-handlers). A version that does can
come out once a release of Krait has `finally`.

What stays as it was:

- A task that nobody can wake any more keeps what it has until the program ends.
- Stack exhaustion and a lack of memory end the program, also in an `attempt`.
- A C library (`--lib`) gives back the memory of a call that failed, but no handles of C and no objects of
  Python.

## After 0.3.1: tasks in the interpreter

Up to 0.3.1 the interpreter ran each task to its end where it started, and stopped where one had to wait for a
later one. So on Windows, where nothing else runs programs, most of `std::task` did not work, and on other
systems no test could compare what tasks do in the two backends. Now a task waits there as in native code, and
whoever is ready the longest goes on. The scheduler is a second one, in
[`src/interp/tasks.rs`](../src/interp/tasks.rs), next to that in [`runtime/task.c`](../runtime/task.c).

[`tests/task_fuzz.py`](../tests/task_fuzz.py) writes random programs in which tasks start tasks, wait for each
other, for channels and for timers, use variables of others, fail and clean up. Both backends have to print the
same and end with the same error. Of the last 8,000 programs one differed, and that is fixed.
Ten cases that only native code could run are for both now.

What came out on the way, in 0.3.1 and before:

| | 0.3.1 | Now |
|---|---|---|
| Interpreter: `v[a()].cells[b()].n` | called `b` first | `a`, as native code |
| Interpreter: `row().cells[i()].n` | called `i` first | `row`, as native code |
| Interpreter: a struct with `r: &mut v[i]`, if `i` changes while it is there | wrote to the element of the new `i` | writes where the reference was made |
| Interpreter: an error in a `spawn` inside of an `attempt` | was caught | ends the program, as natively |
| Interpreter: recursion that is deep and has long expressions around the calls | could crash with a full stack | ends with `E_RUNTIME_STACK` |
| Native code: `t.await_for(ms)` with more than 292 years | gave up at once, or never woke up | waits |
| Native code: `P { size: s.len(), first: { let t = s; .. } }`, where `P` declares `first` before `size` | a length of 0, and a crash with a task instead of a text | the length |

The last one changes the language. Both backends evaluated the fields of a struct literal in the order in which the
struct declares them, but what the fields move and borrow was checked in the order in which they are written. Now
they are [evaluated as they are written](SPEC.md#12-statements), as in Rust. That matters only for a literal in
another order than the declaration, whose fields have effects on each other.

A program without tasks runs as fast in the interpreter as before. To start a task and await it takes 6 µs
there, a switch 1.4 µs and a number through a channel 9 µs, on an Apple M5 Pro
(`benchmarks/tasks.kr` with 50,000 rounds, best of five). In a program with tasks a call of a closure takes about
twice as long as before, because it could wait.

The interpreter still has no sockets, no C, and no other languages, and runs what `spawn` starts at once.

## What is left

- **Cancellation.** The jobs of a `Scope` can be cancelled. An ordinary `Task` runs until it ends.
- **Incremental checks.** `check --incremental` saves little and costs more: 40 ms instead of 31 for a small
  program, and 131 instead of 113 for the API server. The checker and the proofs would have to
  reuse results as well.
- **Performance budgets.** They need a machine that does nothing else. The slowest result so far is
  the order route of Dispatch, with [355 requests/s against 1,645 in Python](#dispatch-http-throughput). It reads
  its database by way of Python.
- **Borrows.** A function can return a shared borrow of one parameter. Mutable ones, several origins and
  elements such as `&v[i]` are refused.
- **Schemas** describe JSON records, and no HTTP routes or database rows.
- **Editors** rename functions and constants, but no types, fields or methods, and there are no migrations.
- **Android** has not been tried. iOS ran in the simulator.

## Results on the measured workloads

### Against Krait 0.2.3

Three applications of 0.2.3 and 0.3.0 took turns, with a second copy of the 0.2.3 program as a
control, in 60 rounds in random order, and all of it twice. The machine was an Apple M5 Pro with 18 cores and
macOS 27.3, which did other work meanwhile, with a load of 8 to 10. That slows all three programs alike, and
the copy shows how far apart equal programs come out. 0.3.0 compiles 352 of their 353 functions to the same
instructions. The other one is `main` of the JSON orders, where an error while a file is read now gives up
its memory. The numbers are ratios to 0.2.3 with an interval of 95 %, of cycles for the applications and of
time for the commands.

| | 0.2.3 | 0.3.0, first | copy, first | 0.3.0, second | copy, second |
|---|---:|---:|---:|---:|---:|
| JSON orders | 72.4 million cycles | 1.008 (0.991 to 1.027) | 0.995 (0.983 to 1.015) | 0.991 (0.979 to 1.010) | 0.996 (0.984 to 1.008) |
| SQLite rows | 68.7 million cycles | 0.994 (0.985 to 1.010) | 0.999 (0.988 to 1.010) | 0.994 (0.978 to 1.014) | 0.999 (0.983 to 1.016) |
| Weather stations | 33.5 million cycles | 0.991 (0.979 to 1.002) | 1.001 (0.993 to 1.018) | 0.996 (0.983 to 1.011) | 1.003 (0.993 to 1.014) |
| `check` of a small program | 27.0 ms | 0.998 (0.964 to 1.043) | 0.979 (0.943 to 1.028) | 1.016 (0.977 to 1.077) | 0.960 (0.923 to 1.020) |
| `run` of a small program | 32.4 ms | 1.029 (0.994 to 1.052) | 0.981 (0.953 to 1.011) | 1.015 (0.996 to 1.039) | 0.982 (0.963 to 1.014) |
| `check` of JSON orders | 78.8 ms | 1.026 (1.007 to 1.043) | 1.024 (1.000 to 1.033) | 1.020 (1.005 to 1.044) | 0.993 (0.979 to 1.014) |
| `check` of 2,082 functions | 142.6 ms | 0.361 (0.350 to 0.368) | 0.999 (0.986 to 1.014) | 0.369 (0.363 to 0.377) | 0.997 (0.983 to 1.019) |

A check of a small program executes 4 % more instructions than with 0.2.3, because `std::task` has grown.
[Command and method](../benchmarks/validation/applications/README.md#comparing-two-releases) ·
[First session](../benchmarks/validation/applications/releases/0.2.3-0.3.0-first.json) ·
[Second session](../benchmarks/validation/applications/releases/0.2.3-0.3.0-second.json)

### Against Blood

Measurements ran on a shared 18-core Apple M5 Pro, 48 GiB, macOS 27.3 arm64,
with concurrent validation. The compiler numbers are seven-round medians in
milliseconds. Each cell starts a new CLI process. Each round starts a new
project and private cache. The large project has 32 modules of 64 leaves and
2,082 functions overall. The runner checks that the invalid edit fails and the
repair succeeds. [Command and samples](../benchmarks/validation/compiler/README.md)

| Edit sequence | Krait before (`6a1a5a6`) | Blood control before | Integrated Krait | Blood control after |
|---|---:|---:|---:|---:|
| Fresh project | 162.2 | 310.8 | 48.8 | 302.6 |
| Unchanged source | 160.6 | 19.8 | 42.5 | 18.4 |
| Edit an independent function body | 153.5 | 40.7 | 47.2 | 39.6 |
| Break a called function's signature | 286.8 | 52.3 | 66.9 | 52.4 |
| Restore the signature | 155.9 | 16.1 | 45.4 | 18.4 |

Fresh collections used the same driver, Blood binary and host. Both raw and
Blood-normalized medians improved for all five steps. The baseline and candidate
collections ran sequentially, so host contention can still affect the size of
the improvement. In a separate, busier collection the same integration took
111.6 ms fresh and 74.5 ms unchanged. [Baseline](../benchmarks/validation/compiler/baseline-budget.json) ·
[Candidate](../benchmarks/validation/compiler/candidate-budget.json) ·
[Busier collection](../benchmarks/validation/compiler/integrated.json)

On the actual Dispatch server with its installed foreign dependencies, a fresh
CLI check took 155.4 ms before and 149.3 ms after across nine interleaved pairs.
The full JSON results matched, including 67 proved, nine unproved and 23 assumed
contract entries. This application saw a smaller gain than the generated
2,082-function graph. [Fixture and application samples](../benchmarks/validation/compiler/README.md#a-project-with-installed-foreign-dependencies)

The isolated optimization comparisons use binaries that differ only at the point
under test. Sharing declared function names reduced desugaring plus
monomorphization from 101.21 to 2.00 ms in the earlier 12-pair experiment.
Reusing name qualification in watch mode reduced median edit time from 40.105
to 39.000 ms over 128 pairs, at a cost of 4.74 MiB of peak RSS on the first
check. [Isolated name-sharing benchmark](../benchmarks/comparison/sugar_names.md) ·
[Watch timings and memory method](../benchmarks/comparison/blood_watch.md)

Four native tests ran the reservoir simulation for 30 million readings each.
Both modes first built and ran the suite. Seven alternating warm rounds then
measured the entire CLI command. Ordinary execution took 324.4 ms and reuse
took 92.5 ms. With zero simulation steps the ordinary run took 56.4 ms and reuse
took 84.3 ms. The runner checks all four values against an independent Python
model and the number of reused verdicts on each call. The default remains
`krait test`, which executes the selected tests every time.
[Driver](../benchmarks/comparison/test_reuse.py) · [30-million-step samples](../benchmarks/comparison/test_reuse_results.json) ·
[Zero-step control](../benchmarks/comparison/test_reuse_control.json)

For a million-element floating-point vector, creating one JavaScript typed
view and passing it to Node repeatedly took 116.9 ns per call. Creating a fresh
loan at each call took 51,220.5 ns. These medians cover three processes of
8,192 calls each to the same small operation. Reuse requires the caller to
choose shared JavaScript object identity. Code that creates a view each time
continues to receive distinct wrappers. [Control, GC observations and samples](../benchmarks/validation/foreign/README.md)

### Dispatch HTTP throughput

Grafana k6 validated each full response from the updated example on the order
detail route. Each backend served the same React assets and passed the 40-case API
check. With the application's current SQLite settings and eight persistent
connections, median rates across three rotated three-second trials were
**355 requests/s for Krait, 536 for Node and 1,645 for Python**. Median p95
latencies were 28.35 ms, 26.52 ms and 7.17 ms respectively. Across the three
backends, 22,994 timed responses passed.

The Python upgrade changed two SQLite connection defaults. A separate run
set the earlier synchronous and checkpoint settings in each backend and
validated a further 21,718 responses. Its medians were 403, 462 and 1,396
requests/s respectively. The Krait route calls Python's SQLite bridge. This
shared-host measurement covers one database read. It gives neither a general
language ranking nor a causal estimate of the dependency updates.
[Application configurations, timed trials and replay](../benchmarks/validation/web/2026-12-27/README.md)

## Running the new interfaces

From a Krait project, these commands select tests, request reuse and compare
the source declarations of two library versions.

```sh
krait check --watch --timings
krait test --list
krait test --filter pricing --reuse
krait why json --json
krait agent api path/to/old-package > old-api.json
krait agent api-diff old-api.json path/to/new-package --deny-breaking
```

The Wasm example builds a pixel kernel and runs the same host checks used by
the compute suite. The new flags need Krait 0.3.0 or newer.

```sh
target/release/krait compute examples/compute/pixels.kr --map green --emit-wasm --wasm-buffer -o /tmp/green.wasm
python3 -B tests/compute/wasm.py target/release/krait
python3 -B benchmarks/comparison/test_reuse.py --krait target/release/krait
```

## Independent checks

The candidate for 0.3.0 (`c3794c6`) had passed every suite when six reviews went through its changes. They
found defects that no case covered, all of which have one now. Two of them stopped programs that 0.2.3 compiles: a
closure inside of another one in a program with tasks, when both have a value of the same type, and a trait of a
package with the name of a new one in `std`. An editor asked an SMT solver again after every key. A size on
WebAssembly lost its upper half, so that a buffer could be smaller than its length. The pin of a compiler
in a dependency was held against its users. One defect was older: a server that uses JavaScript never ended on
macOS when it was told to stop twice.

On macOS arm64, the final required language run at `dadd822` passed **1,820/1,820**
checks with no reported skips, including the threaded library fixture. The integrated
Rust unit suite passed 34/34, CLI checks 381/381, and 186 watch comparisons matched
fresh checks. The native safety lanes passed 185/185 sanitizer configurations and
168/168 eligible macOS leak checks. All six model, property and service fixtures
also passed an individual leak check, including both deliberate-error fixtures.
The compute suite passed with Metal, Node and Wasmtime. Clippy correctness and
performance checks and the Windows cross-compile passed. Windows execution and
a full Linux release run remain unmeasured here.

```sh
cargo build --release --locked
cargo test --release --locked
env -u KRAIT_PYTHON KRAIT_REQUIRE_ALL=1 tests/run.sh
sh tests/compute/suite.sh target/release/krait --metal
CC=clang UBSAN_OPTIONS=halt_on_error=1:print_stacktrace=1 tests/sanitize_check.sh
tests/leak_check.sh
```

- The integrated exporter produced 12 scalar modules checked by wasm-tools. Each engine returned all 273 expected results, including 127 upstream WebAssembly integer assertions. The existing comparison driver labels the baseline native build `main_native` and the integrated exporter `ports`. Batch ABI tests also cover zero length, maximum capacity, memory growth and rejecting an oversized request without partially writing the buffer. [Independent engine results](../benchmarks/validation/wasm/integrated.json) · [Batch host checks](../tests/compute/wasm.py)
- Krait passed all 1,144,440 Unicode comparisons through CPython, Node and Rust and three operations from an upstream Node-API typed-array fixture. The runner fetches pinned inputs and checks their digests before executing them. [Fixtures and command](../benchmarks/validation/interop/README.md)
- The Dispatch example updated its npm, Rust and Python dependencies. Using identical OSV database snapshots, published version matches fell from 15 across 199 versions to zero across 173 versions. Forty API parity cases, eight native tests, five frontend tests and HTTP lifecycle checks passed on the updated project. [Inventory, fixes and exact scope](../benchmarks/validation/advisories/2026-12-27/README.md)
- Exercising file providers uncovered an interpreter mismatch for owned string arguments to `is_file`, `is_dir` and `file_size`. Both backends now accept those paths. The native file reader also closes the stream and releases its allocations before reporting a failed read. [Provider regression](../tests/pass/test_services.kr)
- The library build tests caught an unused disk provider pulling the task runtime into C libraries. The loader now retains standard-library trait implementations when the concrete type is reachable. A regression also covers a type and trait sharing the same name. [Library build checks](../tests/cli_test.py)
- Allocation checks found callback environments retained on abandoned task stacks during property shrinking and rejected replays. The scalar and tape property runners now keep callback ownership with the caller. Ordinary counterexamples, replay-shape failures and deliberate traps have separately exercised fixtures. User callbacks that trap with their own unrelated live allocations still inherit the native task runtime's documented cleanup limits. [Property runner and scope](STDLIB.md) · [Task semantics](SEMANTICS.md)
- The new property callbacks exposed a formatter bug. In Krait, `(object.field)(x)` calls the function stored in a field, while `object.field(x)` looks up a method. The formatter now preserves the parentheses. The follow-up check formatted 399 source files twice and verified 46 canonical source layouts. [Golden fixture](../tests/fmt/members.kr)
- An intermediate macOS sweep observed empty output once from the threaded C library fixture. The original host and rebuilt hosts passed 25 isolated runs. The harness now reports the child's exit status and retains build diagnostics. The earlier failure's cause remains unconfirmed. [Library host and runner](../tests/run.sh)
