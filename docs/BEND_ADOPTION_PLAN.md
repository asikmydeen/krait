# Bend 2 ideas for Krait — architecture and delivery plan

**Decision proposal, 23 December 2026.** Krait baseline [5a6e7b8 audit](AGENT_FIRST_AUDIT_5a6e7b8.md). Upstream reference [Bend 2 at 6dda209](https://github.com/bendlang/bend/tree/6dda2093ab084e21529e1906b3d0e55b8b5ebe50). The upstream design was reviewed from source. The initial review has since been extended with a [pinned CPU benchmark](BEND_BASELINE.md).
See the [implementation status](BEND_IMPLEMENTATION.md) for delivered commands, measurements and remaining work. Names and thresholds below describe design targets.

## Architecture decision

Give Krait one typed representation for checked computations and two ways to execute independent work. Dense operations over buffers should compile to specialized native loops or GPU kernels. Recursive and irregular computations should use bounded fork/join tasks, with a GPU task scheduler only where measured benefits justify it. A program may combine both. Keep one sequential meaning for results, visible effects and failures. Require evidence for the transformations that change evaluation order. Keep an explicit way to select a backend for testing and predictable deployments.

This choice preserves Krait's C ABI, packed storage, native scalar code, checked failures and proof replay. It also avoids making every array operation pay for a general-purpose task queue. The design can lose to a simpler implementation. Test that premise directly before committing to a second runtime.

### What can come directly from Bend?

The pinned [Bend LICENSE](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/LICENSE) is Apache-2.0. Krait declares the same license in Cargo.toml. Direct copying and modification are possible under its terms. Before importing files, inventory per-file and bundled third-party terms. Preserve applicable notices, distribute the license, mark modifications prominently and carry applicable NOTICE attributions under [section 4](https://www.apache.org/licenses/LICENSE-2.0#redistribution). Include redistributed runtime fragments embedded in generated C, libraries and binary packages in this review. Record upstream commit, path, original content digest, local changes, owner and upstream update procedure. Keep borrowed code in an identifiable subtree. No upstream code was added by this plan.

| Candidate | Decision | Reason and evaluation |
|---|---|---|
| [Metal pipeline and archive code](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/comp.ts#L4872-L4955) | Strongest direct reuse candidate for the native host | Extract and adapt device selection, compilation, archive miss and error handling. Replace embedded source, global runtime state, fixed heap, buffer lifetimes and dispatch arguments. Compare against a small independent Metal host for startup, diagnostics, concurrency and maintenance. |
| [GPU scheduling](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/comp.ts#L4478-L4520) and [queued execution](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/comp.ts#L4957-L5004) | Preserve as a comparison implementation | Evaluate growing and draining frontiers, indirect dispatch and bounded rounds in flight. Its heap offsets, continuation words and synchronization belong together. Import only a coherent, tested unit. |
| [CPU work distribution](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/comp.ts#L5165-L5214) | Benchmark balanced splitting alongside adaptive scheduling | Balanced arithmetic trees and uneven parsing tasks need different policies. Compare utilization, locality, memory traffic and tail latency. |
| [Benchmarks](https://github.com/bendlang/bend/tree/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bench) and [examples](https://github.com/bendlang/bend/tree/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/demos) | Reuse eligible workloads, inputs and specifications with attribution | Verify expected results independently. Keep machine widths, degree of parallelism, error behavior and measured boundaries explicit. |
| [Compiler](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/comp.ts), heap and allocator | Keep upstream intact as a research baseline | The TypeScript emitter consumes a checked Bend program and generates a shared host/device runtime. Krait's Rust frontend and typed C buffers have a different representation. A direct replacement would require a second object model, ABI conversion and new proof obligations. |
| [BendTT elaborator](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/safe.ts) and [Lean kernel](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/bendtt.lean) | Study the independent checking boundary | A theorem about a translated Bend term does not establish the behavior of a Krait program. Evaluate a formal model of Krait's own core with explicit translation obligations. |
| [Bend CLI and JavaScript loader](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/bend2/main.ts) | Adapt the user experience | Generate Krait package bindings from one ABI description. A JavaScript emitter is optional and needs separate parity evidence. |

**Decision experiment.** Build three implementations for the same map, reduction and recursive workload. Compare a pinned upstream Bend build with equivalent source, a Krait branch adapting eligible Bend runtime sections, and a Krait-native Metal implementation. Include hand-written Metal as a performance reference. Compare outputs before timing. Record code divergence, host dependencies, resource use, generated code size and effort required to update the upstream pin. Prefer direct reuse when correctness, portability and performance gates pass and upkeep is lower. Retain the upstream comparison even if no code is copied.

## Programming model

The [Bend guide](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/guide/GUIDE.md) separates parallel calls, affine values, erased arguments, termination, laws, effects and module identity. Bring those capabilities into Krait incrementally.

1. **Project laws.** Put reviewable claims in LAWS.kr, optional proof steps in PROOFS.kr and implementations in ordinary modules. Resolve laws by symbol identity. A law change requires a separately visible diff. Normal agent repair cannot weaken a premise, edit the oracle or turn off verification. Report missing, assumed, tested, runtime-checked and proved obligations separately. An empty law set cannot satisfy a named required law.
2. **Total functions.** Start with pure scalar functions, structurally decreasing enum recursion and loops with bounded decreasing measures. Prove a lower bound and strict decrease on every back edge, including continue. Reject unproved recursion cycles from proofs. Keep general computation available outside the total subset. Add lexicographic measures later. Prove resource bounds separately from termination.
3. **Ownership and effects.** Infer read, unique write, move, allocation, trap and external effects transitively. Model split slices with range proofs. Eliminate proof-only data after checking it cannot affect output. Retain checked logical indexing instead of Bend's wrapping array indexing. Preserve f64, signed integers, UTF-8 buffers and existing surface syntax.
4. **Explicit parallel composition.** Offer structured fork/join, map, zip, scan and reduce with a portable sequential interpretation. An agent may request a device or leave placement automatic. Distinguish an execution preference from a requirement. Expose why a request was declined. Keep existing spawn/join semantics and make cancellation and lifetime rules explicit.
5. **Agent feedback.** Extend guide with symbol queries and machine-readable types, effects, costs and examples. Offer typed holes and versioned edits with revision checks. Return the exact outstanding law, missing bound, alias conflict, unsupported operation or transfer cost with source spans. A receipt records which backend actually ran and which assumptions remain.
6. **Packages and effects.** Borrow content-pinned transitive dependencies and the idea of a common effect interface with distinct host implementations. See [Bend effects](https://github.com/bendlang/bend/blob/6dda2093ab084e21529e1906b3d0e55b8b5ebe50/guide/EFFECTS.md). Support local dependencies and offline replay before any public registry. Keep host libraries outside pure device code. Generate C, Python and later Node bindings from the same ownership and error schema. Retain language-specific package managers.

## Execution architecture

### Typed core and evidence

Lower resolved, monomorphized functions to typed blocks with explicit branches, source spans, checked conversions, allocation, drops, borrow regions, calls and observable failures. Give each transformed operation a stable origin. Keep src/interp.rs as an independent reference and add a core evaluator. Migrate one operation family at a time. Preserve the existing C path until equivalent behavior is demonstrated.

Move parallel legality out of src/codegen_c.rs plan_parallel and gen_parallel into a target-independent analysis shared with src/share.rs. Derive summaries before emission. Cross-check them against src/audit.rs during migration. A discrepancy blocks optimized execution. Extend src/proof.rs and src/evidence.rs with independently replayable bounds, disjointness, reduction and iteration-count obligations. A heuristic may predict speed but cannot authorize a semantic transformation.

### CPU and memory

Build a bounded worker pool shared across nested calls. Benchmark static contiguous chunks, balanced binary splitting and adaptive work stealing. Support serial cutoffs, bounded scratch space, cooperative joins and per-host thread budgets. Avoid creating one OS thread per logical task. Keep vectorized serial loops competitive. Test simultaneous Python and C callers and nested invocations for oversubscription, ordering and cleanup.

Use packed, contiguous buffers and explicit stride and length descriptors. Track ownership until command completion. Share read-only storage and require exclusive writable regions. Begin with explicit copies for foreign memory without lifetime guarantees. Allow direct views only where alignment, backing allocation, lifetime and synchronization permit. Track bytes copied, scratch allocations, residency and peak working set. Retain an ordinary CPU path for small inputs.

### Metal on Apple Silicon

Target M4 Max and M5 Max separately. Apple lists [32- and 40-core M4 Max configurations](https://support.apple.com/en-us/121553). The audit Mac reported a 40-core M5 Max. A standalone Metal integer kernel doubled 1,048,576 unsigned integers and verified every result, with execution width 32 and a maximum of 1,024 threads per threadgroup for that pipeline. This establishes device access only. It is neither a Krait execution result nor an M4 measurement.

- Emit specialized Metal Shading Language kernels from the typed core. Use an Objective-C host with a narrow C ABI. Build it only on supported targets. Keep CPU-only builds independent of Metal and Bun.
- Query device limits and each pipeline's [threadgroup constraints](https://developer.apple.com/documentation/metal/calculating-threadgroup-and-grid-sizes). Tune groups in multiples of execution width, considering scratch memory and register pressure. GPU core count is not a dispatch size. Test irregular lengths, zero length and partial groups.
- Start with packed u8 storage, u32, i32 and strictly tested f32 operations. Refuse unsupported widths and operations on a required GPU target. Never silently narrow an i64 or substitute f32 for f64. The current byte sum returns i64. Use bounded block partials and a checked CPU final sum, or a separately validated wider implementation.
- Fuse adjacent pure kernels when intermediate values do not escape and error order is preserved. Keep intermediate buffers resident. Cache pipelines by normalized kernel, layout, numeric mode, source version, device family and toolchain. Test clean builds, archive misses and invalidation.
- Use bounded in-flight commands and tracked synchronization. Commit user-visible mutations only after successful completion. For possible failures, record the earliest logical source position and return the same diagnostic as serial execution. When partial writes or effects cannot be reproduced, reject the transformation. Never rerun observable effects after a device error.
- Add a separate task runtime for irregular work only after benchmarking explicit queues, breadth-first expansion and Bend's approach. Bound queue growth and continuation memory. Test imbalanced trees, depth limits and empty frontiers. Preserve deterministic results under scheduling changes.
- Evaluate CPU/GPU overlap on independent chunks with measured shared-memory contention. Ship mixed placement only when it beats the best single device within the same memory and energy budgets. Add CUDA after the device-independent contract passes on Metal and suitable hardware is available.

### Numeric and semantic gates

Checked integer reductions need proof for every regrouped intermediate. A valid final result alone is insufficient. Floating-point reassociation and fused operations require explicit semantics. Default to sequential order or a specified reproducible tree with a distinct API. Test NaNs, signed zeros, subnormals, conversions, overflow boundaries and failure locations. A default checked build must never quietly switch to unchecked arithmetic.

### Placement and measurement

For each legal backend estimate queue delay, compilation amortization, data preparation, dispatch, compute, synchronization and result materialization. Calibrate by device and shape. Keep decisions reproducible through explicit backend selection and recorded profiles. No tuning during correctness tests. Include a structured placement report with eligibility, selected backend, rejected alternatives, thread count, transfer bytes and elapsed times.

Measure cold start and warm end-to-end host time separately from kernel time. Use 1, 2, 4, 8 and maximum available CPU workers, GPU-only and mixed modes. Sweep tiny through memory-bound sizes, nonmultiples and skewed distributions. Run at least 30 shuffled rounds per configuration across three sessions. Record p50, p95, paired uncertainty, throughput, CPU time, peak host plus device allocations without double counting shared pages, energy where measurable and sustained thermal behavior.

| Workload | Independent oracle | Purpose |
|---|---|---|
| Byte sum and histogram | Checked scalar reference with wide accumulator | Transfer cost, packed widths and integer proofs |
| f32 image stencil and matrix operations | Scalar reference with defined rounding, tuned native library for speed | Locality, tiling, fusion and bandwidth |
| Mandelbrot in explicit f32 | Matching f32 reference, keep the existing f64 result separate | Divergence and compute throughput |
| Stable filter and prefix scan | Ordered scalar output | Disjoint writes and deterministic compaction |
| Balanced and skewed tree reductions | Sequential tree traversal | Fork/join overhead and scheduler selection |
| CSV filter | Independent Python oracle plus C and Python hosts | End-to-end integration, caller buffers and chunk boundaries |

Do not use CSV or recursive Fibonacci as a headline GPU speed test. Verify CSV equivalence across quoted newlines, UTF-8 splits and output capacity. A staged CSV implementation must resolve cross-chunk quote state and error offsets before parallelizing independent rows.

## Delivery backlog and dependencies

Each row is a reviewable milestone. Split implementation and validation where needed. All proposed behavior remains opt-in until its gate passes.

| ID | Depends on | Deliverable and principal files | Exit gate |
|---|---|---|---|
| 01 | — | Pin upstream assets, license inventory and benchmark manifest under benchmarks/ and docs/ | Reproducible references, recorded flags and expected outputs for each platform |
| 02 | 01 | Typed scalar and buffer core, evaluator, origin map in src/core/ and src/mono.rs | Interpreter, core and existing C agree on values, traps and effects |
| 03 | 02 | Source-level effect, alias and region summaries in src/check.rs, src/share.rs and src/audit.rs | Unknown calls conservatively block parallelization, imported changes invalidate summaries |
| 04 | 02–03 | Project laws, termination and proof replay in src/loader.rs, src/proof.rs, src/evidence.rs and src/main.rs | A wrong implementation, missing law, stale proof or unproved decrease fails strict acceptance |
| 05 | 03–04 | Portable map, split, scan, reduction and join in std/ and src/interp.rs | Define serial behavior including cancellation, allocation limits and first error |
| 06 | 05 | Native CPU scheduler and vector lowering in src/codegen_c.rs and runtime/cpu/ | Deterministic 1-to-N execution, balanced and skewed tests, no nested deadlocks |
| 07 | 01–03 | Metal host, device inventory, allocation and cache in runtime/metal/ | Concurrent host calls, allocation failure, archive miss and cleanup tested on hardware |
| 08 | 05, 07 | Metal emitter, numeric policies and checked reductions in src/backend/metal/ | Exact integer results, explicit float contract and tested CPU fallback |
| 09 | 06, 08 | Compare Bend scheduler reuse against native batch and queue variants | Document measured winner by workload and maintenance cost, drop losing variants |
| 10 | 06, 08 | Placement, fusion, resource limits and profiling in src/cache.rs and src/main.rs | Predictable overrides, informative rejections and repeatable performance |
| 11 | 03–04 | Agent symbol queries, typed edits and law-preserving repair in src/lsp.rs, src/main.rs and skills/krait/ | Held-out tasks measure cost, retries, acceptance and regressions |
| 12 | 03, 07–08 | Adapter, lockfile and device-buffer contracts in src/manifest.rs, src/export.rs and src/bind.rs | Offline replay and C, C++, Rust, Python, Node conformance including failure cleanup |
| 13 | 04, 10–12 | Cross-platform release evidence, independent semantic validation and dashboard | Publish supported combinations, trusted assumptions and raw measurements |
| 14 | 09, 13 | CUDA and optional portability targets | Hardware-backed parity before any support claim |

**Parallel workstreams.** Start the benchmarks and semantics design together. Once core layouts stabilize, run agent/law, CPU, Metal and host-binding work independently against shared fixtures. Schedule the runtime reuse decision before making its ABI permanent. Keep GPU hardware jobs separate from ordinary CPU CI. A missing required device is an untested target.

**Proposed release criteria.** Require zero unexplained mismatches and no weakened policy. Preserve the current CPU timing and memory gates on existing workloads. For automatic acceleration require a repeatable end-to-end advantage over the best CPU implementation, with the lower confidence bound above 1.10× on eligible sizes. Target at least 2× on two compute-heavy workloads and within 15% of a tuned direct Metal reference. Require automatic placement to stay within 5% of the faster eligible backend on at least 95% of held-out shapes and report every outlier. These are engineering targets, not measured results.

**Agent evaluation.** Reuse the 60-task design in the [original audit](AGENT_FIRST_AUDIT.md). Compare current Krait, laws alone and laws plus typed edits with equal model, context and time budgets. Include deliberately incomplete specifications, wrong-but-plausible implementations and changes across modules. Track hidden-test success, accepted incorrect changes, repair turns, tokens and cost per success. Use independent specifications and retain manual review of changes to laws.

**Defer deliberately.** A full dependent type system, whole-runtime replacement, global changes to indexing, mandatory termination for ordinary programs, a registry service and a new JavaScript execution backend each need independent user value and supporting measurements. Nothing in this plan requires abandoning Krait's existing modules or changing default execution before evidence supports it.
