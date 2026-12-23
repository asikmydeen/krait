# Krait as an agent-first systems language

**Decision for e0e6882f11fd4897ac29a285c54315489d14e61a, 22 December 2026**

Keep the existing syntax, C backend and interpreter. Make the primary interface for agents a typed edit and verification protocol. Start with deterministic library functions that process bounded data, callable from Python and C. This puts correctness, interop and performance under the same test. A good first deliverable is a streaming CSV filter with quoted fields, UTF-8, malformed input, explicit size limits and a caller-owned output buffer. Compare the complete host call and the standalone kernel.

Krait can already produce competitive native code for some workloads. The biggest measured opportunity is data layout. The biggest assurance gap is that two implementations can agree on a wrong answer. The biggest unknown is whether agents actually solve more tasks in Krait. No model trial, Rattle build or cross-platform performance run was conducted here.

## What was tested

The checkout began clean on agent-first-hardening. Rust unit tests passed 5/5. The sandboxed tests/run.sh passed 804/809, with five failures from ps being blocked in heap_free.kr. The rerun with process access passed 809/809. This is a checkout suite result. Other edits appeared during the review, so the probes below and all reported performance numbers use a separate release build from a Git archive of e0e6882. Concurrent edits are outside this assessment. The suite conditionally skips some native dependencies (tests/run.sh:180–210). No Z3 on PATH. No independent sanitizer, leak, Docker or remote CI run. The release workflow builds tags. Add a pull request gate with required platform and optional dependency coverage reported separately.

## Three reproducible gaps

1. **A vector exposes capacity as data.** Both backends printed 0, 99, 99 for this program. The logical collection is empty. The backing memory is initialized, so sanitizer success would miss this.

       mod std;
       fn main() {
           let v = std::vec::new<i64>(4, 99);
           println(v.len());
           println(v.get(0));
           println(v[0]);
       }

   At this revision std/vec.kr uses raw buffer access, pop on empty returns slot zero and clear only resets length. Define one logical bounds rule for reads, writes, nested fields and borrows. Provide optional access and pop for expected absence. Make invalid indexing trap consistently. Test after clear, pop, growth and mutation with spare capacity against an independent list model. Track destruction of removed owned elements separately. Recheck concurrent Vec changes before opening a fix.

2. **Proof coverage is easy to misread.** Save the following as trap.kr.

       fn main() { let x = 0; println(1 / x); }

   krait check trap.kr --require-proved --json exited 0 and printed plain text success. Native run --json exited 2 with E_RUNTIME_DIV_ZERO. This follows src/main.rs:272–289. The flag filters reported obligations, excluding declaration requires. Zero contracts satisfy the gate. It does not establish absence of traps, termination or the user's intent. Retain the existing flag's contract and add separate policies for required specifications, no unproved traps and allowed effects. Report zero coverage explicitly. Distinguish an assumption at an exported boundary from a precondition discharged at an internal call.

3. **An agent can edit the wrong file.** Put `mod math; fn main() { println(math::one()); }` on line one of main.kr and `fn one() -> i64 ensures { result == 1 } { 1 }` on line four of math.kr. Running krait contracts main.kr --json reported main.kr line four for math::one. src/main.rs:393 uses the entry file. Resolve the report span as the verification path does. Test imported, nested and generic declarations through CLI and editor. Use explicit empty results instead of the current empty object when no contracts exist.

## Performance evidence

[Runner](../benchmarks/audit/compare.py) · [225 measured samples](../benchmarks/audit/arm64-e0e6882.json)

Apple arm64 Darwin, Apple Clang 21.0.0 -O2, rustc 1.100.1 opt-level=2, default checked Krait release compiler. Run cargo build --release --locked then python3 benchmarks/audit/compare.py on macOS with these sources. Fresh executables, one warmup per implementation, 15 shuffled rounds per kernel. Every measured stdout matched C and every exit was successful. This establishes agreement on these fixed inputs only. Each cell gives the median **Krait / C / Rust**. Wall includes process launch. CPU is user plus system time. RSS is per-process peak resident memory from wait4.

| Kernel | Wall ms | CPU ms | Peak MiB |
|---|---:|---:|---:|
| Recursive fib(35) | 23.63 / 16.01 / 16.13 | 22.67 / 14.97 / 15.23 | 1.61 / 1.59 / 1.80 |
| Integer recurrence | 67.97 / 68.07 / 68.30 | 66.85 / 66.91 / 67.05 | 1.61 / 1.59 / 1.80 |
| Boolean sieve | 8.78 / 9.50 / 9.70 | 7.75 / 8.44 / 8.63 | 5.41 / 5.42 / 5.64 |
| Mandelbrot | 6.80 / 6.82 / 8.68 | 5.94 / 5.86 / 7.63 | 1.62 / 1.58 / 1.78 |
| Fill and reverse-sum 4M bytes | 5.78 / 2.88 / 3.96 | 4.52 / 1.97 / 2.96 | 32.17 / 5.44 / 5.64 |

The byte workload takes 2.01× C wall time and 5.91× C peak RSS. src/codegen_c.rs:111–120 maps u8 to int64_t and buffer_helpers allocates sizeof(element) times length. That gives 32 MB of payload versus 4 MB. Booleans already have compact storage. Krait executables here occupy roughly 34 KiB against 33 KiB C and 461 KiB Rust. Linking and runtime defaults differ, so file size cannot predict steady-state memory.

These are short, single-machine observations under normal desktop load. Rust release arithmetic, C overflow semantics and checked Krait differ, though the benchmark calculations fit. The sieve uses static storage in C and a vector in Rust. No claim of statistical superiority, ideal compiler flags or best possible implementations follows. The measurements exclude compilation, energy, allocator counts and sustained throughput.

The original benchmarks/bench.py:25–47,73–89 reuses binaries by source mtime, takes minima and checks the last output. Its optimized mode combines disabled checks with memoization and parallelism. Publish three independent tracks for equivalent algorithms, equivalent safety guarantees and best solutions under identical resource budgets. Give every competitor the same caching and thread opportunities. Never use unchecked speedups as evidence of checked performance.

**Next measurements.** Use generated inputs at multiple sizes, independent expected outputs, long in-process batches and cold start separately. Include hashing and joins, string construction, JSON, CSV, SQLite, network backpressure, parallel reductions and Python round trips. Record compiler flags, host, thread count, compile and incremental latency, p50/p95, CPU per item, peak and retained bytes, allocations, throughput, binary size and energy where available. Repeat on arm64 and x86-64 with isolated runs and confidence intervals. Proposed parity gate per workload is within 5% of both tuned baselines on wall and CPU, within 10% on working memory with an explicit fixed startup allowance. Mark inconclusive results separately. Report failures individually.

## Compiler and runtime design

| Layer | Current evidence | Recommended change and acceptance test |
|---|---|---|
| Source and modules | Lexer, parser, loader, path dependencies in src/manifest.rs, monomorphization | Expose resolved symbols, signatures, effects and dependency hashes. A single function edit invalidates only dependent summaries. Test clean versus incremental builds. |
| Types and ownership | Moves, lexical and last-use borrowing, reference-counted heap handles | Specify aliasing, destruction, field moves and callback lifetimes. Reject cross-thread captures without transfer or synchronization evidence. Test cancellation, early returns and shared handles. |
| Semantics | Interpreter and C emission implement behavior separately. Interpreter spawn runs immediately per docs/TRUST.md | Define typed intermediate operations with explicit evaluation order, checked arithmetic, places, drops, effects and traps. Start with scalar and slice functions. Preserve an independent oracle. Test outputs, effects, exit codes and first failure location. |
| Proofs | src/check.rs:3233–3333 and src/range.rs record contracts, interval and linear facts and optional SMT | Give every obligation a stable ID, assumptions, rule, source and status. Keep runtime checks on unknown or timeout. Replay elimination evidence with a small independent checker before removing checks in high-assurance mode. |
| Data layout | Narrow integers widened, f32 computed as double, u64 limited to signed maximum | Separate storage from arithmetic. Pack buffers first, widen loads and validate stores. Specify conversions, overflow and rounding before full-width u64 and true f32. Test min/max, one beyond range, NaN, signed zero, alignment and FFI round trips. |
| Collections | std/map.kr scans string keys linearly, set wraps map, Vec growth initializes capacity and copies live elements | Benchmark small linear maps against a hash table. Specify iteration order. Add reserve, initialized-length tracking and bulk moves with exact drop counts. Measure repeated growth and retained strings. |
| Native code | C lowering, cached runs and optional optimizations | Keep C until profiling identifies a backend limitation. Inspect generated assembly for fib before changing recursion. Instrument retained checks and allocations. Compare parallel and serial effects, determinism, CPU and peak memory. |
| Packaging | src/cache.rs hashes emitted source and bypasses reuse for extra libraries or flags | Record compiler, target, SDK, native libraries, solver and dependency identities in a reproducible manifest. Change one dependency at a time and verify invalidation. |

### Assurance relative to Rattle

[Anthropic's Rattle overview and trust discussion](https://github.com/anthropics/rattle#readme) describes formal semantics at MIR, proof obligations over MIR and verified lowering to an x86 Linux model. Its source frontend remains trusted, its model has environmental assumptions and unproved builds lack those guarantees. Krait's interpreter, tests and proof-based check elimination do not yet give comparable end-to-end assurance. No head-to-head runtime or agent advantage has been established.

Start with a small total subset for bounded loops over slices. Specify source-to-core translation, prove or validate each optimization, then validate target translation for a single architecture. Until native translation is covered, label the C toolchain trusted. Keep separate records of functional contracts, absence of traps, termination bounds, memory and effect limits, and external assumptions. A proof of the wrong specification can pass. Require independently authored examples, negative tests and mutation tests for specifications. A CSV parser that always returns an empty list must fail even if every returned row is valid.

## Agent authoring and repair

Optimize **cost per independently accepted change**. Human readability can be optional. Compact encoding is an experiment because fewer characters can increase model tokens or repair attempts. Keep one canonical semantic representation, with a text projection for existing tools and a typed patch projection for agents.

1. Request a task slice with allowed effects, immutable acceptance tests, relevant signatures, ownership, constraints and resource limits. Give each symbol a revision and each edit an expected base hash.
2. Generate a constrained edit such as replace-body with typed holes. Offer only in-scope symbols and legal operations for each hole. Reject stale edits atomically. Permit incomplete drafts without publishing them.
3. Return versioned structured events on a dedicated channel. Include byte ranges, related locations, expected and actual types, live loans, failing input when known, proof assumptions, available repairs and the executed backend. src/main.rs:729–800 currently infers several codes and hints from message text. Assign typed diagnostics at their source and test stability after wording changes.
4. Check the affected dependency graph, then run isolated tests with explicit file, process, network and time budgets. Keep program output separate from tool events. Require agent approval policy to cover new effects, dependency changes and weakened contracts. Reject edits that silently disable checks.
5. Persist a receipt containing source and binary digests, assumptions, uncovered obligations, test seeds and performance differences. Reuse evidence only while dependencies and policy match.

**Evaluation proposal.** Freeze 60 held-out tasks, ten each for synthesis, defect repair, cross-file refactoring, ownership, foreign calls and optimization. Use at least two models and three seeds per condition with equal context, tools, time and token budgets. Compare current Krait, typed edits and compact syntax, plus Rust and C. Include Rattle on mutually expressible tasks and separate proof-required trials. Score first-pass success, final hidden-test success, invalid edits, regressions, false acceptance, cost per success, repair turns and latency. Count failures in spend. Blind the hidden tests and report paired uncertainty by task. Adopt a new surface only with higher success or lower cost at equivalent success and no assurance regression.

## Day-one interoperation

| Route | Available now | Boundary to enforce |
|---|---|---|
| Import C | extern declarations, binder, callbacks, SQLite fixtures | Validate header signatures, size, alignment, calling convention, nullability, lifetime and allocator against compiled C probes. |
| Rust and C++ | Rust staticlib fixture, C ABI wrappers, Node C++ shim | Use opaque handles, paired release functions, explicit error status and exception or panic containment. Arbitrary crates and templates need adapters. |
| Python and Node | Process and embedded paths in std/py.kr and std/node.kr | Prefer a supervised persistent worker for broad compatibility. Batch messages, cap payloads, define timeout and cancellation, pin runtime and package versions. Embedding needs explicit runtime, thread and shutdown rules. A subprocess alone provides no isolation guarantee. |
| Export Krait | build --lib produces C header and Python ctypes bindings | src/export.rs:31–47 supports scalars and text. Add byte spans with lengths and explicit ownership. Reject unsupported exports in strict mode. Test embedded NULs, errors, repeated release cycles and concurrent calls. |

Ship a machine-readable adapter manifest for each supported library with supported versions, target triples, effects, borrowed versus owned data, thread rules, errors and examples. Resolve dependencies through their native package managers and capture lockfiles. Run conformance tests from both hosts in clean environments. A missing required SDK must fail its integration job. Only label tested combinations supported. Expose foreign assumptions in proof reports and measure copying separately from computation.

## Delivery order

1. **Correctness gate.** Recheck Vec changes, repair module locations, version diagnostic output, expose coverage and add required PR tests. Exit when the three probes have explicit regression expectations and missing integrations are visible.
2. **Measured memory improvement.** Pack u8 buffers, preserve checked conversions and rerun the five kernels plus allocation and ABI tests. Target 4 MB payload and peak RSS within 10% of C on the byte test. Keep the old representation available for differential testing during migration.
3. **First complete product.** Deliver the CSV library through C and Python with malformed-input tests, bounded memory, reproducible packaging and host-level benchmarks. Run the first paired agent trial before replacing syntax.
4. **Stronger assurance.** Introduce the typed core for that library, validate proof-based transformations and publish the remaining trusted components. Expand to concurrency and additional targets only with explicit semantics and independent evidence.

Universal correctness and leadership on every resource are unsuitable release criteria. A concrete claim can name the workload, specification, supported inputs, target, trust assumptions, competitor versions and measured budgets. That claim can be reproduced and improved.

## What has been done since

| Finding | State |
|---|---|
| Vec bounds, module locations, versioned output, coverage, required tests | done |
| Packed integers in Buffer and Vec | done |
| Byte spans in exports, strict mode, repeated and concurrent calls | done; text still ends at the first NUL |
| CSV library with C and Python hosts, malformed input, bounded memory | done: `examples/csv` |
| Diagnostic codes | they ignore names from the program and a test freezes them; still derived from the message, not typed at the source |
| `std::map` linear scan | done: hashed beyond 8 entries |
| `benchmarks/bench.py` | done: fresh builds, medians, every output checked, separate tracks |
| Agent skill | done: `skills/krait` |
| Paired trial with models | run on 12 small tasks, not the 60 proposed: Krait costs agents 3 to 4 times as much as Rust, with equal success. See [the results](AGENT_TRIAL.md) |
| Proof evidence with stable IDs and an independent checker | done for contracts, invariants, array bounds and integer arithmetic: `src/proof.rs`, `krait proofs`, `tools/check_evidence.py`. Open: a formal semantics, and evidence for answers of an SMT solver |
| Typed core, validated transformations and native translation | open |
| Reproducible build manifest, adapter manifests | open |
| `check --watch` applies the same policies as `check`, and follows imports | done: one code path, `tests/watch_test.py` |
| Memory of failed library calls | done: a call owns its allocations; `tests/library/retain_host.c`. Handles from C are the program's to close |
| `Vec::clear` drops elements; true `f32` | done |
| `u64` above `i64::MAX` | done: `uint64_t` in C, exact in the interpreter and the proof checker; `tests/u64_model.py` |
| Data races on shared handles captured by threads | done: storage is separated when a thread starts; `--parallel` no longer splits loops over storage with a second handle |
