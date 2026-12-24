# Bend adoption status and evidence

This work is additive to [Krait 5a6e7b8](AGENT_FIRST_AUDIT_5a6e7b8.md). See the [architecture plan](BEND_ADOPTION_PLAN.md) for the broader targets. The implementation here is opt-in. Existing programs use the original compiler and runtime unless the new commands are selected.

## What to try

- [Compile and calibrate a map](COMPUTE.md) for native CPU workers, Apple Metal, or both.
- [Replay the map's scalar bounds](COMPUTE_EVIDENCE.md) in an independent Python implementation.
- [Verify named project laws](LAWS.md) and [apply revision-aware edits](AGENT_EDITS.md) after checking the candidate in memory.
- [Call kernels from five host languages](COMPUTE_HOSTS.md) and [inventory dependencies offline](LOCK.md).
- [Compare a pinned Bend build with Krait](BEND_BASELINE.md) on a CPU file-processing task.

- [Check value-dependent contracts](REFINEMENTS.md) and [linear proof rules](FORMAL.md).
- [Run recursive GPU functions](GPU.md) with borrowed inputs, scalar captures and selected f32 operations.
- [Compare four CPU implementations](COMPARISON.md) on three maps.

## Milestone coverage

| Plan | Delivered | Remaining before general release |
|---|---|---|
| 01 | Pinned Bend compiler comparison, original fixture, oracle and samples | Broader aligned workloads and reproducible multi-machine build inventory |
| 02 | Typed u32 core with bounded local collections and scalar closures, evaluator, source lines, interpreter and C comparisons | Full Krait control flow, ownership, exceptions, general lowering validation |
| 03 | Conservative pure functions, disjoint ranges and separate host buffers | General source-level alias, region and transitive effect summaries across arbitrary calls |
| 04 | Required project laws, non-vacuity witnesses, replay, finite blocks, counted loops, recursion and loops with a [lexicographic `decreases`](SPEC.md), and [induction on enums](LAWS.md) | Unrestricted quantification, mutual recursion on data, formal semantics and checked native translation |
| 05 | Fused maps, paired input, checked eligibility, inclusive scan and sum | General task and cancellation API, associative user-defined reductions |
| 06 | Bounded pthread pool with static partitioning, adaptive work stealing, [recursive fork/join](CPU_POOL.md#recursive-fork-and-join) runtime, opt-in range splitting, and [automatic lowering of recursive functions](SPEC.md) with `--parallel` | Per-thread queues instead of one lock, recursion through `&mut` parameters or several mutually recursive functions |
| 07 | Apple Metal pipeline cache, [resident map batches](METAL_RUNTIME.md), tracked buffers, device diagnostics and allocation tests | Persistent archives, M4 testing |
| 08 | Metal map, hierarchical u64 sum and inclusive scan, mixed execution and optional CPU retry | NVIDIA execution and mixed device reductions, float parity and general control flow |
| 09 | Reproducible CPU Bend baseline and native Krait scheduling comparisons | Direct adapted Bend scheduler experiment and hand-tuned shader comparison |
| 10 | Offline calibration, explicit thresholds, worker and element limits, reporting | Cross-device placement profiles, held-out shape evaluation, hard CPU and allocator budgets |
| 11 | Symbol queries, body edits, law gate and bounded repair | Arbitrary typed holes, editor integration |
| 12 | Offline inputs, explicit native and adapter artifacts, CPU host conformance | Cross-ecosystem dependency resolution, generic binding generator and cross-device ownership |
| 13 | Local CPU and GPU evidence plus Linux and macOS host CI workflow | Actual hosted results, whole-compiler formal validation, independent sessions, energy and portability reporting |
| 14 | CUDA 12.8 Linux arm64 executable and shared library builds, missing-driver checks | Execution on NVIDIA hardware, conformance and performance testing |

No upstream compiler or runtime sources were vendored. The new code targets ordinary typed buffers. Bend's general task allocation and scheduling remain a separate research comparison. The CPU file benchmark cannot rank the GPU runtimes.

## Validation boundaries

An isolated snapshot based on 3cd5567 with the new compiler changes passed 1,182 of 1,182 strict checks. After the GPU initialization lock and serial CLI memory changes, the release build passed 10 Rust tests and the compute suite on an M5 Max with Metal. Linux arm64 passed host comparisons, CUDA compilation and missing-driver checks. NVIDIA execution remains open. See [the CPU comparison](COMPARISON.md) for fresh process measurements and [formal checks](FORMAL.md) for proof scope.

Use the following commands on a 64-bit Apple Silicon Mac with the Xcode tools, Node headers, Rust and Python installed. The full suite also needs the native prerequisites described in CI. Drop --metal to run the new host checks without a GPU.

```sh
cargo build --release --locked
cargo test --locked
sh tests/compute/suite.sh target/release/krait --metal
KRAIT_REQUIRE_ALL=1 bash tests/run.sh
```

A successful range replay establishes interval consistency for the listed operations. A successful law check covers the required project claims under their stated assumptions. Neither certifies that every desired behavior was specified or that every compiler translation is correct.
