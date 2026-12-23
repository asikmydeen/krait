# Bend adoption status and evidence

This work is additive to [Krait 5a6e7b8](AGENT_FIRST_AUDIT_5a6e7b8.md). See the [architecture plan](BEND_ADOPTION_PLAN.md) for the broader targets. The implementation here is opt-in. Existing programs use the original compiler and runtime unless the new commands are selected.

## What to try

- [Compile and calibrate a map](COMPUTE.md) for native CPU workers, Apple Metal, or both.
- [Replay the map's scalar bounds](COMPUTE_EVIDENCE.md) in an independent Python implementation.
- [Verify named project laws](LAWS.md) and [apply revision-aware edits](AGENT_EDITS.md) after checking the candidate in memory.
- [Call kernels from five host languages](COMPUTE_HOSTS.md) and [inventory dependencies offline](LOCK.md).
- [Compare a pinned Bend build with Krait](BEND_BASELINE.md) on a CPU file-processing task.

## Milestone coverage

| Plan | Delivered | Remaining before general release |
|---|---|---|
| 01 | Pinned Bend compiler comparison, original fixture, oracle and samples | Broader aligned workloads and reproducible multi-machine build inventory |
| 02 | Typed u32 core, evaluator, source lines, interpreter and C comparisons | Full Krait control flow, ownership, exceptions, general lowering validation |
| 03 | Conservative pure functions, disjoint ranges and separate host buffers | General source-level alias, region and transitive effect summaries across arbitrary calls |
| 04 | Required project laws, non-vacuity witnesses, replay, finite blocks, counted loops, and recursion and loops with a [lexicographic `decreases`](SPEC.md) | Recursion over data in laws (storage can be cyclic, so size does not follow from shape), formal semantics and checked native translation |
| 05 | Fused maps, paired input, checked eligibility, inclusive scan and sum | General task and cancellation API, associative user-defined reductions |
| 06 | Bounded pthread pool with static partitioning, adaptive work stealing, [recursive fork/join](CPU_POOL.md#recursive-fork-and-join) runtime, opt-in range splitting, and [automatic lowering of recursive functions](SPEC.md) with `--parallel` | Per-thread queues instead of one lock, recursion through `&mut` parameters or several mutually recursive functions |
| 07 | Apple Metal pipeline cache, tracked buffers, device diagnostics and allocation tests | Persistent archives, resident data across user calls, M4 testing |
| 08 | Metal map, hierarchical u64 sum and inclusive scan, mixed execution and optional CPU retry | CUDA and mixed device reductions, float parity and general control flow |
| 09 | Reproducible CPU Bend baseline and native Krait scheduling comparisons | Direct adapted Bend scheduler experiment and hand-tuned shader comparison |
| 10 | Offline calibration, explicit thresholds, worker and element limits, reporting | Cross-device placement profiles, held-out shape evaluation, hard CPU and allocator budgets |
| 11 | Symbol queries, body edits, law gate and bounded repair | Arbitrary typed holes, editor integration, measured model trials |
| 12 | Offline inputs, explicit native and adapter artifacts, CPU host conformance | Cross-ecosystem dependency resolution, generic binding generator and device-resident ownership |
| 13 | Local CPU and GPU evidence plus Linux and macOS host CI workflow | Actual hosted results, formal validation, independent sessions, energy and portability reporting |
| 14 | CUDA 12.8 Linux arm64 executable and shared library builds, missing-driver checks | Execution on NVIDIA hardware, conformance and performance testing |

No upstream compiler or runtime sources were vendored. The new code targets ordinary typed buffers. Bend's general task allocation and scheduling remain a separate research comparison. The CPU file benchmark cannot rank the GPU runtimes.

## Validation boundaries

The compiler was built with the concurrent integer changes and separately in an isolated archive of the baseline plus the new modules and integration. The existing suite passed 928/928 in the isolated archive with Z3 5.5.0 and strict dependencies. The shared build passed 9/9 Rust unit tests and the u64 model sample matched 91 values and 12 expected traps. The combined working tree passed the new host suite and the physical M5 Max checks. The Metal host also passed the standalone production and instrumented test runs. The [sample data](../benchmarks/compute/m5-max.json) measures warm end-to-end map calls with the committed build. The tests exercise the paired-input extension separately.

Use the following commands on a 64-bit Apple Silicon Mac with the Xcode tools, Node headers, Rust and Python installed. The full suite also needs the native prerequisites described in CI. Drop --metal to run the new host checks without a GPU.

```sh
cargo build --release --locked
cargo test --locked
sh tests/compute/suite.sh target/release/krait --metal
KRAIT_REQUIRE_ALL=1 bash tests/run.sh
```

A successful range replay establishes interval consistency for the listed operations. A successful law check covers the required project claims under their stated assumptions. Neither certifies that every desired behavior was specified or that every compiler translation is correct.
