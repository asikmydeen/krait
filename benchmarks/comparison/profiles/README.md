# Where Krait spends time on CommonMark and warm checks

These profiles use Krait 0.4.0 at `bc12cfdf59476ae846dc699416b0a573aa28c15e` on a shared Apple M5 Pro, macOS 27.3 arm64. The end-to-end comparisons timed ordinary executables on the same inputs. The measurements here identify which parts of Krait ran and how much work they did. [CommonMark comparison](../../commonmark/2026-12-30-macos-arm64.json) · [Check comparison](../blood_check_2026-12-30.json)

## Rendering the repeated spec

Five fresh processes rendered the 3,280,430-byte repeated CommonMark spec. Each wrote 3,655,136 HTML bytes identical to cmark 0.31.2. The two columns below give separate medians across five runs. CPU uses the process clock. RSS is the high-water mark up to the end of that stage. The probes start in the generated Krait main function and finish after the output call. Startup and final process teardown fall outside the probes. [Raw samples](mark-2026-12-30.jsonl)

| Stage | CPU ms | Peak RSS so far, MiB |
|---|---:|---:|
| Read file and parse arguments | 0.43 | 4.84 |
| Validate UTF-8 | 0.07 | 4.84 |
| Normalize input | 1.78 | 8.00 |
| Parse blocks and close the open blocks | 5.24 | 15.48 |
| Determine which lists are tight | 0.12 | 15.48 |
| Render inlines and block HTML | 11.17 | 21.44 |
| Release document tree | 0.33 | 22.16 |
| Write HTML | 0.27 | 22.16 |

A sixth run counted operations. Normalization appended the entire input once. The parser consumed 156,126 lines and created 26,785 nodes, reserving 32,768 slots of 128 bytes each (4 MiB). The nodes held 2,433,904 bytes of content and 78,336 bytes of fence info. The document had zero reference definitions. During HTML traversal, 13,024 calls to the inline renderer created 104,448 pieces. Traversal issued 747,456 nonempty string appends totaling 10,467,376 bytes across intermediate and final strings. The final HTML string reserved 6,291,464 bytes. [Block traversal](../../../examples/commonmark/blocks.kr) · [Inline rendering](../../../examples/commonmark/inlines.kr) · [Normalization](../../../examples/commonmark/text.kr)

Start with direct appends of text, escapes and tags into their destination, and measure the change in pieces, append bytes and CPU. Check a normalization fast path on clean input separately. For peak memory, measure incremental output and the lifetime of node text while resolving deferred references and list tightness. Exercise forward references defined at EOF, loose lists, code blocks, split UTF-8, BOM, CRLF and NUL, on stdin and files. Require the full 652-case oracle, byte equality on the timed documents, and the small-README latency baseline. Blood's bmd reads 64 KiB chunks, flushes output, and can index and replay a deferred suffix. The Krait stage counters give no measurement of how much of Blood’s lead any individual change would recover. [Conformance driver](../../../examples/commonmark/check.py) · [Blood bmd](https://github.com/anomalyco/blood/blob/635fdfc3b31d20361847ba01d5da6d3fd8193937/apps/bmd/main.blood#L233) · [Blood renderer](https://github.com/anomalyco/blood/blob/635fdfc3b31d20361847ba01d5da6d3fd8193937/pkg/md/stream.blood#L718)

For the revised renderer, the driver measures batched writing with HTML traversal as
`render_and_write`. It counts bytes sent to the output helper. The original revision
has independent stages for traversal and writing. RSS remains the process high-water
mark at each boundary. [Renderer implementation](../../../examples/commonmark/blocks.kr)

The JSONL header identifies the toolchain and input/output hashes. Each `clock` stage contains `[process CPU ns, process peak RSS bytes]`. Each `work` stage contains `[nonempty append calls, bytes passed to those appends, string growth helper calls, string allocation helper calls]`. Runtime helpers may reuse a block or its capacity. These counts measure operations at the generated string API. Allocator traffic, physical bytes copied by reallocation and current live heap size require different instrumentation. Reading the node arena for counters occurs only in the work run. [Driver](mark.py) · [Clock and counter probes](mark_probe.h)

## Rechecking the same 2,082 declarations

Each CLI invocation starts a fresh process. The project has 32 modules with 64 leaves and a caller each, a main function and an unrelated function. A fresh project cache, unchanged sources, unrelated body edit, invalid called signature and repair run in sequence. `fresh` counts a fresh Krait cache and does not control the OS file cache. The driver runs the sequence in a fresh directory for each of plain checking, optional read-set caching and a separate debug counter run. It compares the full JSON diagnostics, contract counts and exit status across modes for all five states. [Graph generator](../blood_check.py) · [Driver](check.py) · [Raw samples](check-2026-12-30.jsonl)

| Unchanged input, one diagnostic run | Load and resolve, ms | Desugar and mono, ms | Draft check, ms | Final check and prove, ms | Internal total, ms |
|---|---:|---:|---:|---:|---:|
| Default | 12.32 | 2.03 | 4.46 | 11.52 | 30.77 |
| With `--incremental` | 27.83 | 2.08 | 4.06 | 11.43 | 45.89 |

Both modes still run draft and final checking on unchanged input. The debug run reused 0, 2,082, 2,081, 2,080 and 2,080 read sets across the five states. The 225,662-byte index kept its inode on unchanged input. The unrelated body edit, invalid signature and repair each replaced the whole index via a new temporary file. File size and inode identity measure index replacement at the filesystem level. They do not measure physical disk I/O. The checked JSON summary counts 2,081 functions because it excludes the entry point. [Read-set indexing and save](../../../src/incremental.rs) · [Reachability pass](../../../src/loader.rs) · [Check stages and summary](../../../src/main.rs)

The invalid call produced the same `E_TYPE_MISMATCH` at `part0.kr:66:23` in each mode. On a failed pruned check, Krait retries with the full library. Default draft and final check took 8.70 and 22.40 ms in aggregate on the invalid call. The corresponding unchanged figures were 4.46 and 11.52 ms. Each internal stage figure is one observation on this host. Use the seven-round CLI comparison to quantify user-visible cold and warm times. [Stage definitions](../../../src/timings.rs) · [End-to-end samples](../blood_check_2026-12-30.json)

Test reuse of a fully validated unchanged result first. For edited sources, measure reused checks and index bytes replaced independently. Keys must cover resolved source bytes and module choices, the compiler and std, configuration and solver inputs, and requested policies/reporting flags. Recheck dependencies and keep proof replay on fresh trees. Add nonzero proved and unproved contract fixtures, shadowing, a changed import, line shifts, and invalid signature/repair against fresh-process diagnostics and evidence. This generated graph has zero explicit contracts and cannot validate proof reuse by itself.

## Building a native CommonMark executable

Three fresh processes per mode built ordinary checked Krait or replayed the generated C driver command. Execution and HTML comparison occurred outside the timers. All nine measured executables and the initial capture build produced the 3,655,136 expected HTML bytes on the repeated spec. Three rounds rotated the order of stock, combined-driver and split-driver modes. Each stock invocation had a new Krait cache directory. OS file caches stayed warm. [Native build driver](native_build.py) · [Command, source hash and raw samples](native-build-2026-12-30.jsonl)

| Timed command | Median wall time, ms |
|---|---:|
| Full stock `krait build examples/commonmark/main.kr` | 957.20 |
| Actual generated C through the combined compile and link driver | 746.07 |
| Generated C to native object, separate invocation | 713.27 |
| Native object to executable, separate invocation | 51.74 |

Clang consumed a 492,042-byte C translation unit with C11 and `-O2`. The combined compile and link replay took about 78% of the median full build. Separate compilation and linking together took 765.01 ms at the median of the three per-round sums. Splitting the work starts another compiler driver and writes and reopens an explicit object file. The combined and split figures also reflect shared-host variability. The stock and combined executables each had 238,024 bytes. The split executable had 238,072 bytes. All emitted identical HTML.

The native build command has no internal `--timings` flag. In a separate `krait check --json --timings` run each round, median internal time was 178.25 ms. The individual stage medians were 47.66 ms for load/resolve, 3.70 ms for desugaring/monomorphization, 27.56 ms for the draft check and 95.93 ms for checking/proving. The roughly 211 ms difference between the independent stock and combined build medians includes Krait frontend and lowering work, driver setup, file handling and timing variability. Isolating C emission itself would need timing inside `build`. The raw JSONL stores wall durations in nanoseconds and the separate check's internal stages in milliseconds. [Build pipeline](../../../src/main.rs) · [Stage clock](../../../src/timings.rs)

The SQLite and cJSON posts start with LLVM IR and time backend code generation. This baseline identifies where a Krait application build spends time, with a fresh native executable as its endpoint. The first follow-up is to profile the external C compiler on multiple Krait translation units and compare code generation settings with executable behavior, output size and runtime checked. Any cross-language compile-time comparison needs identical inputs and output boundaries. [Posted measurements and scopes](../../../docs/BLOOD_ISSUE_PLAN.md#what-the-three-posts-measure)

## Reproduce

Run these commands from the Krait root at the profiled revision with Python 3, Cargo, a C compiler, Git and CMake.

```sh
cargo build --release --locked
work=$(mktemp -d)
git clone --quiet --depth 1 --branch 0.31.2 https://github.com/commonmark/cmark.git "$work/cmark"
git -C "$work/cmark" rev-parse HEAD
cmake -S "$work/cmark" -B "$work/cmark-build" -DCMAKE_BUILD_TYPE=Release -DBUILD_SHARED_LIBS=OFF
cmake --build "$work/cmark-build" --target cmark_exe
python3 -B benchmarks/comparison/profiles/mark.py --krait target/release/krait \
    --spec-text "$work/cmark/test/spec.txt" --cmark "$work/cmark-build/src/cmark" > "$work/mark.jsonl"
python3 -B benchmarks/comparison/profiles/check.py --krait target/release/krait > "$work/check.jsonl"
python3 -B benchmarks/comparison/profiles/native_build.py --krait target/release/krait \
    --spec-text "$work/cmark/test/spec.txt" --cmark "$work/cmark-build/src/cmark" > "$work/native-build.jsonl"
```

The cmark tag resolves to `eec0eeba6d31189fd828314576494566d539b1e3`. The renderer driver joins sixteen spec copies with two newline bytes, verifies the pinned input and cmark output hashes, and byte-compares the ordinary and each instrumented renderer against that reference. It emits C in a temporary directory, inserts probes at exact anchors for this revision and rebuilds with the same C11 and `-O2` settings. The C compiler defaults to `cc` and honors `CC`. Emitted-C anchors are checked for uniqueness so changes to the source or lowering that move a probe must be reviewed. The compiler profile also uses temporary projects and private cache directories. The native build driver uses an untimed wrapper once to capture the ordinary C and exact compiler argument list. An explicit `--emit-c` would add proof annotations. All timed stock builds invoke the real C compiler directly. The three drivers print JSONL to standard output.

## Rendering after the changes

All executables in this comparison used the same Krait 0.4.0 release compiler at
`bc12cfdf` and Apple Clang 21 at `-O2`. The original source was the whole-input
cowsay and the pre-change CommonMark renderer. Thirty paired rounds ran on a shared
M5 Pro, macOS 27.3. Each Markdown run wrote to a temporary file and matched pinned
cmark byte for byte. Every six Markdown rounds included all six permutations of the
original, revised and additional buffer-reuse experiment, shuffled using seed 447.
Cowsay alternated the two program orders with stdout sent to `/dev/null`. On the
pipe runs the parent fed the same bytes through an anonymous pipe. Child CPU and
RSS exclude the writer, and elapsed time includes feeding the pipe. Each version and corpus had three warmups. These are exploratory,
within-session results. [Raw samples, work counters and executable hashes](renderers-2026-12-30.jsonl)

| Workload | Original ms | Revised ms | Original peak MiB | Revised peak MiB |
|---|---:|---:|---:|---:|
| 10,516-byte README | 6.22 | 6.11 | 2.05 | 2.03 |
| 205,025-byte spec | 7.49 | 7.43 | 3.45 | 3.02 |
| 3,280,430-byte repeated spec | 24.82 | 21.40 | 22.08 | 13.55 |
| 10 MB cowsay prose, regular file | 19.16 | 19.18 | 11.55 | 2.57 |
| 10 MB cowsay with only narrow rows, regular file | 24.52 | 26.75 | 11.59 | 2.83 |
| 10 MB cowsay prose, pipe | 24.63 | 22.24 | 12.55 | 2.97 |
| 10 MB cowsay with only narrow rows, pipe | 31.04 | 34.47 | 12.55 | 3.04 |

Markdown normalization appended zero bytes on clean input. Rendering appended
5,595,984 bytes across intermediate and final strings, down from 10,467,376.
Retaining the unique batch buffer in the generated C after each Markdown flush
gave 21.40 ms with 16.46 ms of child CPU versus 21.40 ms and 16.41 ms with an
ordinary fresh batch. That experiment supplied no additional elapsed-time or CPU
benefit to justify a general string reset API.

Cowsay kept its original ASCII width and output batching. It can start emitting
after the first full row and can replay earlier bytes from a seekable descriptor
or prefix spool. The narrow-file case traded ~9% elapsed time for lower RSS.
Both Krait versions matched Perl on each of 44 fixtures through file and pipe
stdin (176 comparisons). Separate tests covered nonzero file offsets, early
switch to live pipe input under a spool quota and temporary-storage failure.

## Early return cleanup

The compiler shares a cleanup block when two or more returns release the same
ordered set of at least two parameters or function-body owners. Each return
evaluates its result, checks its postconditions, runs finalizers and drops its
temporaries and nested locals at the original site. A moved result produces a
different set of owners. Unwinding programs, closures, parallel code and shadowed
bindings keep their original cleanup paths.

The probe builds ten programs, varying both the number of owners and the number
of early exits. It runs every exit and the success path as native code and WASI,
checking the result against an independent integer oracle. Each build uses
`--opt-level 2`. On the M5 Pro with Apple Clang 21 and WASI SDK 35 the four-owner,
four-early-exit example gave these sizes. The native column is the executable's
`__text` section. Wasm code is section 10 of the WASI executable. Its complete
file includes the WASI runtime, data and debug information.

| Four owners and four early exits | Before | After |
|---|---:|---:|
| Drop call sites in generated C, explicit or propagated | 20 | 4 |
| C bytes in the measured function, explicit | 4,009 | 3,663 |
| C bytes in the measured function, propagated | 6,577 | 6,231 |
| Native text bytes, explicit or propagated | 6,344 | 5,900 |
| Wasm code bytes, explicit | 32,944 | 32,306 |
| Wasm code bytes, propagated | 32,944 | 32,265 |
| Whole Wasm file bytes, explicit | 186,232 | 185,594 |
| Whole Wasm file bytes, propagated | 186,232 | 185,553 |

Two owners and one early exit still reduce native and Wasm code on this toolchain,
but the labels and shared result add 123 bytes to the generated C function.
For eight owners and 12 early exits, C has eight drop sites across 13 paths,
down from 104. The benefit depends on the live ownership states and optimizer.

To reproduce, build each Krait compiler in a separate checkout and set
`WASI_SDK_PATH` to a WASI SDK. Use Node 24 and invoke the driver for each
compiler. [Driver](cleanup.py) · [Sizes for all shapes](cleanup-2026-12-30.jsonl)

```sh
python3 -B benchmarks/comparison/profiles/cleanup.py --compiler /path/to/krait
```

## Checks after whole-input summary reuse

On the shared 18-core Apple M5 Pro, macOS 27.3 arm64, 21 paired rounds ran ordinary
`krait check main.kr --json` on the same 2,082 declarations. Every round used a new
project and cache, alternated compiler order, and compared the complete JSON output at
every step. The compiler binaries and all 210 timings are recorded in the results.
Concurrent validation was running on this host. Individual wall measurements varied
considerably. Child CPU time includes user and system time. [Driver](compiler_changes.py) · [Samples](compiler-changes-2026-12-30.json)

| Project state | Original wall, ms | Candidate wall, ms | Original CPU, ms | Candidate CPU, ms |
|---|---:|---:|---:|---:|
| Fresh | 82.87 | 77.77 | 57.22 | 55.72 |
| Unchanged | 69.93 | 20.54 | 54.53 | 9.83 |
| Unrelated body edit | 68.55 | 74.30 | 55.05 | 58.67 |
| Invalid called signature | 100.12 | 100.93 | 84.36 | 82.12 |
| Repair to a previously checked state | 67.53 | 20.11 | 55.33 | 9.64 |

The unchanged check ran 3.40× as fast. After a body edit the CLI validates
the prior snapshot, then runs a fresh check and records its inputs. That case took 8.4%
more elapsed time and 6.6% more CPU. The repair restored the complete inputs of the last
successful check, so its prior summary was reusable. In this first implementation, an unrelated body edit checked
the whole changed program. The benchmark also compared evidence and locations across
a proved and a runtime-checked postcondition, a line shift, and a repair yielding two
proved postconditions. Verification and contract reporting used the checker each time.

With the separate `--incremental` read-set index, both compilers reused 2,081 of 2,082
declaration read sets after the unrelated edit. The old index replaced 225,662 bytes.
The new one replaced 2,505 bytes after the body edit and 39,361 bytes after the signature
edit or its repair. An unchanged index replaced zero bytes for both. These are file sizes
from successful replacements. [Incremental profile](check.py)

Matches with 64, 128, 256, 512 and 1,024 variants exercised direct returns and
per-arm local bindings. At 1,024 variants, looking up the payloads in declaration
order previously compared 524,800 variant names per checker pass. The new table needs
1,024 entries and 1,024 hash lookups. These are structural counts for this input.
At that size the observed fresh stage totals fell from 26.73 to 21.10 ms for direct
returns and from 30.82 to 23.22 ms with locals. The result file includes individual
stages and peak RSS for a type error and its repair at each size. RSS for the direct
return case was 21.05 and 21.55 MiB, and with locals it was 25.98 and 24.95 MiB.
These growth measurements use one process per size, form and state.

For repeated `let x = (previous, previous);` the final expanded type has
2^(depth+1) − 1 nodes. The paired runs exercised depths 4, 8, 10 and 12. At depth 18
the candidate diagnosed the 16,384-node limit, took 17.21 ms across compiler stages
and used 9.91 MiB peak RSS. Only the candidate ran at depth 18. The bound applies
to inferred tuple literals.

To repeat with two release binaries, run
`python3 -B benchmarks/comparison/profiles/compiler_changes.py --rounds 21 --before /path/to/old/krait --after /path/to/new/krait`.

## Selective checking of an edited scalar leaf

A second 21-round comparison on the shared M5 Pro used the same driver, baseline,
declaration graph and byte-for-byte checks. The final compiler admits a leaf edit
when every other input and the leaf's canonical path and signature match, its single
function returns an expression of scalar parameters and literals, and the project
contains only straight-line scalar free functions and module declarations. Programs
under 64 declarations use the ordinary check after edits. A changed signature,
new module, contract, call in the edited expression or failed local check goes
through the original project for verification and diagnostics.
[Raw samples, binary hashes, counts and evidence](compiler-selective-2026-12-30.json) · [Driver](compiler_changes.py)

| Project state | Original wall, ms | Final wall, ms | Original CPU, ms | Final CPU, ms |
|---|---:|---:|---:|---:|
| Fresh | 87.73 | 83.48 | 57.39 | 56.79 |
| Unchanged | 74.27 | 23.86 | 56.27 | 10.23 |
| Unrelated body edit | 74.51 | 26.00 | 56.81 | 11.54 |
| Invalid called signature | 102.09 | 103.22 | 84.86 | 82.81 |
| Repair to previously checked state | 88.80 | 27.41 | 56.17 | 10.33 |

The eligible body edit ran **2.87× as fast** and used **79.7% less child CPU**.
Signature-error wall time increased by 1.1% in these shared-host samples. All 210
ordinary checks matched on stdout and status. The independent contract fixture again
matched on counts and evidence bytes before and after a line shift and its repair.
