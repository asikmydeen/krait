# Saanru compute

Compile a checked, independent operation over native-endian u32 values into a standalone executable or a host library. The ordinary Saanru build and run commands keep their existing behavior. This backend is experimental and opt-in. Use a 64-bit macOS or Linux host with a C11 compiler and pthreads.

## Try it

From the repository root, build the release compiler. The [example](../examples/compute/pixels.snru) contains ordinary Saanru functions. No new language syntax is required.

```sh
cargo build --release --locked
k=target/release/saanru
f=examples/compute/pixels.snru
"$k" compute "$f" --map intensity --eval 305419896
"$k" compute "$f" --map intensity --explain | python3 tools/check_compute.py --expect 305419896=7396
"$k" compute "$f" --map intensity --backend metal -o /tmp/saanru-intensity
python3 -c 'import sys,struct; sys.stdout.buffer.write(struct.pack("=I", 305419896))' |
  /tmp/saanru-intensity | python3 -c 'import sys,struct; print(struct.unpack("=I", sys.stdin.buffer.read())[0])'
```

Use `--backend cpu` to run the same example without Metal. Each computation above returns 7396. Output from an executable is binary. Send diagnostics to stderr with SAANRU_COMPUTE_REPORT=1 and SAANRU_METAL_DIAGNOSTICS=1.

## WebAssembly scalar modules

`--emit-wasm` compiles the same checked map or zip through freestanding C to an import-free
`wasm32-unknown-unknown` module. It requires Clang with wasm32 support and LLVM's `wasm-ld`.
Set `SAANRU_WASM_CC` or `SAANRU_WASM_LD` to select the tools. Each variable names one executable.
A WASI SDK, sysroot and C runtime are unnecessary. With the standalone toolchain on macOS,
`brew install llvm lld` provides both tools. When using Rust's bundled `wasm-ld`, set
`SAANRU_WASM_LD` to its executable and make the LLVM shared library in the Rust sysroot's
`lib` directory available to the linker.

```sh
target/release/saanru compute examples/compute/pixels.snru --map intensity --emit-wasm -o intensity.wasm
node -e 'const fs = require("node:fs"); const module = new WebAssembly.Module(fs.readFileSync("intensity.wasm")); const { saanru_scalar } = new WebAssembly.Instance(module).exports; console.log(saanru_scalar(0x12345678) >>> 0)'
```

This prints `7396`. In a browser, `WebAssembly.instantiateStreaming(fetch("intensity.wasm"))`
returns the same export when the server sends the `application/wasm` media type. A unary map exports
`saanru_scalar(i32) -> i32`. With `--op zip` the signature is `saanru_scalar(i32, i32) -> i32`.
Both use the unsigned bit pattern, so JavaScript reads results as `fn(...args) >>> 0`. Supply
integral arguments within the u32 range. Fusion, local scalarized storage, and eligible split
recursion follow the usual compute rules. The host can invoke the scalar export once per lane. Native host dispatch flags, reductions, WASI programs and general Saanru
`main` functions are outside this interface.

### Batch maps with WebAssembly memory

Add `--wasm-buffer` to a scalar export command for an in-place batch over instance memory.
The host owns the bytes at and above `saanru_buffer_base() -> i32`, an aligned byte offset after
the module's data and stack. The instance exports `memory` and `saanru_batch(count: i32) -> i32`.
Interpret the base and count as unsigned 32-bit integers. Words are little-endian u32s.
A unary map consumes `count` input words. A zip consumes pairs `x0,y0,x1,y1,...`.
Both write `count` result words starting at the base. A call returns 1 on success, including
a zero-length batch, or 0 if the inputs do not fit. An oversized batch leaves all words
untouched. The function never grows or frees memory. A host can grow the instance by whole
64 KiB pages and must recreate its views after growth. Host writes below the base can damage
the module's own storage.

For a module built with `--map intensity --emit-wasm --wasm-buffer`, a JavaScript caller can
process an array of pixels in a single call.

```js
const {memory, saanru_buffer_base, saanru_batch} = instance.exports;
const pixels = [0x12345678, 0x0000ff00];
const base = saanru_buffer_base() >>> 0;
const extra = base + pixels.length * 4 - memory.buffer.byteLength;
if (extra > 0) memory.grow(Math.ceil(extra / 65536));
const view = new DataView(memory.buffer, base);
pixels.forEach((x, i) => view.setUint32(i * 4, x, true));
if (!saanru_batch(pixels.length)) throw Error("batch exceeds instance memory");
const result = pixels.map((_, i) => view.getUint32(i * 4, true)); // [7396, 65025]
```

## Operations and eligibility

| Command options | Input per lane | Output |
|---|---|---|
| --map green,invert_byte | One u32 | One u32 after applying both functions in order |
| --map blend --op zip | Interleaved u32 pair | One u32 per pair |
| --map intensity --op sum | One u32 | One u64, zero for empty input |
| --map intensity --op scan | One u32 | Inclusive u64 prefixes |

Use --eval with --right for zip. Only the first function in a zip chain accepts two parameters. Subsequent functions consume the prior scalar result. --eval, --emit-metal and --explain describe the scalar map, including its fusion, before any reduction. The host library interface is documented in [compute hosts](COMPUTE_HOSTS.md).

The compiler checks the entire source first, then lowers the selected functions into single-assignment operations in src/compute/core.rs. Every argument and return type must be u32. Use explicitly typed immutable u32 bindings and a final return. Nonnegative literals, addition, subtraction, multiplication, division, remainder, shifts, bitwise AND, OR and XOR, `min` and `max` are supported. Each operation must have a valid interval for every input to the fused computation. For example, x + 1 fails for unrestricted u32 but (x & 255) + 1 passes. Shift counts must be below 32. Supported calls and [branches](#branches-min-and-max) are lowered into the scalar core. [An example](../examples/compute/local.snru) combines a captured scalar closure with a local u32 buffer and vector. Literal slots and bounded storage (up to 256 elements) let the compiler replace local writes with scalar assignments. General mutation, foreign effects and function contracts are rejected at this boundary. Contracts are never silently omitted. The regular compiler still supports them.

The map core can read only its input lane. Each invocation owns one output lane. The public library rejects overlapping input and output. The serial single-input map executable owns its storage and reuses each lane after reading it. This establishes independence for this subset without a whole-program alias analysis. [Independent replay](COMPUTE_EVIDENCE.md) checks the reported scalar bounds. It does not certify translation to machine code. No sum can exceed (2^32 − 1)^2, which fits u64.

### Branches, min and max

A map can choose between values. [Another example](../examples/compute/order.snru) sorts the four
bytes of a number.

```saanru
fn soften(x: u32) -> u32 {
    let low: u32 = min(x & 255, 200);
    let high: u32 = max((x >> 8) & 255, 16);
    let step: u32 = if low > high { 3 } else if low == high { 2 } else { 1 };
    return if step >= 2 { (low + high) * step } else { high - 16 };
}
```

- `if` works as a value: in a `let`, as an operand or argument, nested, with `else if`, and in
  `return if ... { ... } else { ... };`. A block `{ let t: u32 = ...; t + 1 }` is a value too. An
  `if` whose arms both return may end a function.
- A condition is one comparison of two u32 values with `<`, `<=`, `>`, `>=`, `==` or `!=`. Write
  `&&` as two nested `if`s and `||` as `else if`.
- **Both arms are always evaluated**, so each has to be valid for every input.
  `if x > 0 { x - 1 } else { 0 }` is refused. Write `max(x, 1) - 1`.
- `min` and `max` have the bounds of their operands: `min(x, 255) + 1` passes for any x. So does
  `(if x < 255 { x } else { 255 }) + 1`, because an `if` that picks one of the two values it
  compares is a `min` or `max`. The arms have to be the same variables or literals as in the
  condition. Otherwise the bounds of an `if` cover both arms.
- A function or closure of the program that is named `min` or `max` is called instead of the builtin.
- An `if` or block used as a value cannot `return` from the function, and cannot write to a
  collection declared outside it. It can read one, and it can create and write its own. The arms of
  an `if` that returns from the function may write: nothing runs after them.

A refusal gives the line, the reason, and after `; ` the fix:

```text
compute: f: line 2: `+` may leave `u32`, with operands in 0..=4294967295 and 1..=1; bound the operands, such as `x & 255` or `min(x, N)`
```

Refused in a map, although `saanru run` accepts them: a `let` without a type, assignments to
variables, loops, `match`, `if` without `else`, an early `return` without `else`, and every type
other than u32.

When Metal runs the entire map, it also runs sum and inclusive scan. The
[reduction kernels](../runtime/metal/reduce.metal) combine 256 values per
threadgroup with zero padding. Each successive level processes the previous
level’s u64 block totals. Scan applies the preceding block’s inclusive total
on the way back down. One command buffer retains the intermediate results.
Only the final answer is copied back after success. Each level allocates
eight bytes per block plus eight bytes per element for scan. The host paths,
including mixed placement and CUDA, reduce in blocks of 16,384 mapped values.
Set `SAANRU_COMPUTE_REPORT=1` to check the selected map and `cpu_reduction` fields.

## Execution and limits

| Backend | Behavior |
|---|---|
| serial | A native loop on the caller |
| cpu | Default. [Reusable pthread pool](CPU_POOL.md) with static ranges, --adaptive or --fork-join |
| metal | Required Apple GPU. [Metal host](METAL_RUNTIME.md) compiles and caches the generated shader. A failed GPU request returns an error |
| mixed | Requires Metal. One worker dispatches a suffix while the remaining workers compute the prefix. --gpu-percent 1–99, default 50. Static only, minimum two workers |
| auto | CPU until --metal-min N is supplied on macOS. --cpu-min N controls when to use host workers. A failed Metal map can safely retry on CPU because the accepted map is pure |
| cuda | Experimental. Compiled and linked with nvcc 12.8.93 on Linux arm64. GPU execution pending |

Set --workers from 1 through 64. The default uses available host parallelism capped at 64. --grain controls the host map partition size and defaults to 16,384. --max-elements defaults to 16,777,216 lanes. All options are fixed at compilation. Short inputs and tiny partitions may execute serially. The choice of worker limit does not change the GPU's execution width.

The CLI buffers the whole input up to its element cap and publishes output only after success. An incomplete element fails. The library needs separate input and output memory. Host scan and sum allocate 4 bytes per mapped element plus 8 bytes per block. Mixed placement also stages its map. Metal stages input and output in tracked shared buffers. The element cap does not impose a process-wide memory or time limit. Foreign callers must reserve sufficient storage and stop all calls before shutdown. Use long-lived libraries for repeated batches.

## Calibrate using the actual workload

```sh
python3 -B tools/tune_compute.py target/release/saanru examples/compute/pixels.snru \
  --map intensity --workers 18 --metal
python3 -B benchmarks/compute/compare.py target/release/saanru \
  --backends serial cpu metal mixed --workers 18
```

The tuner checks output against serial execution, then recommends explicit flags for the tested range. It uses a 10% median improvement rule and requires a contiguous winning suffix of the sampled sizes. Recalibrate after changes to source, compiler, machine or workload. This is a heuristic for repeated library calls. Cold CLI startup, reductions and concurrent hosts can have different break-even points. The compiler never silently installs a profile. The M5 Max [intensity profile](../benchmarks/compute/m5-max-intensity-profile.json) chose serial throughout its tested range. The [64-stage profile](../benchmarks/compute/m5-max-tone-profile.json) chose serial below 65,536 elements, host workers from 65,536 and Metal at 1,048,576. These measurements came from a separate calibration session. Avoid extrapolation beyond the tested maximum.

[Recorded M5 Max measurements](../benchmarks/compute/m5-max.json) used 18 workers, one warmup and 30 shuffled timed calls per size, including host copies and synchronization. Every result was checked against Python. Times are median milliseconds for 1,048,576 elements.

| Map | Serial | CPU | Metal | Mixed 50% |
|---|---:|---:|---:|---:|
| Extract and square one byte | 0.0638 | 0.0976 | 0.8448 | 0.7056 |
| Fused 64-stage modular transform | 24.8896 | 2.4921 | 1.7000 | 2.3049 |

The heavy map ran about 1.47 times as fast on Metal as on the worker pool in this sample. The simple map favored serial CPU. These are single-session results for two kernels, with no general claim about M4 Max, CUDA or performance relative to other languages. The [Bend baseline](BEND_BASELINE.md) measures separate CPU processes with file I/O.

## Validation

```sh
sh tests/compute/suite.sh target/release/saanru
sh tests/compute/suite.sh target/release/saanru --metal
```

The suite includes 80 random maps with a fixed seed. For other ones, run
`python3 -B tests/compute/fuzz.py target/release/saanru --runs 1000 --seed 7`.

Use --cuda only on a host with nvcc and an accessible CUDA device. The CPU suite includes project laws, revision-bound edits, repair, offline locks, interval replay, CPU scheduling, interpreter comparison and host bindings. Device requests fail if unavailable. Hosted CPU CI uses the first command. Device checks must run on a physical host with the corresponding hardware.

## Repeat measurements on M5 Max

Three fresh processes each timed 30 warm library calls per configuration on one machine with 18 CPU workers. The table shows the median of the three session medians in milliseconds at 1,048,576 elements.

| Kernel | Serial | CPU pool | Metal | Mixed |
|---|---:|---:|---:|---:|
| intensity | 0.0637 | 0.0974 | 0.7926 | 0.6270 |
| tone (64 stages) | 25.0115 | 2.9465 | 1.7140 | 1.9592 |

The paired report estimates a 1.70× Metal speedup over the faster CPU mode for the large tone workload (95% bootstrap interval 1.39–1.80×). That is the only size whose timing gate passed. At 65,536 elements the estimate is 0.94× (0.63–1.48×), so these recordings do not show a gain there; an earlier set, replaced by this one, did (1.65×, 1.15–1.82×). Serial won every intensity size. Calibrate separately for each kernel and device. These measurements exclude cold startup and give no estimate for M4 Max.

Reproduce the report from the [recordings](../benchmarks/compute/) at the repository root.

```sh
python3 benchmarks/compute/report.py benchmarks/compute/repeat-*.json
```

## CUDA verification

On Linux arm64 with CUDA 12.8.93 and no NVIDIA driver, run
`python3 tests/compute/cuda_no_device.py target/release/saanru`.
All four operations compiled as executables and shared libraries. Empty executable inputs succeeded.
Nonempty calls reported a CUDA driver error, emitted no executable output and left the library output sentinel unchanged.
The compiler warned that its default GPU target predates SM 75 and future releases may drop that target.

On an NVIDIA host with a working driver and toolkit, run
`python3 tests/compute/check.py target/release/saanru --cuda`
to compare nonempty results with independent reference values. Sum and scan use the GPU for mapping and the host for reduction.


## Recursive CPU scheduling

```sh
target/release/saanru compute examples/compute/pixels.snru --map tone --backend cpu --fork-join --workers 8 --grain 16384 -o /tmp/saanru-tone
```

With CPU or auto placement, `--fork-join` splits CPU ranges in half until
each map or zip leaf fits the requested grain. Host reductions split on
whole blocks and join before the offset pass. Auto placement still honors
its thresholds. This mode cannot be combined with `--adaptive`. See the
[CPU scheduler measurements](CPU_POOL.md#scheduler-comparison) before
choosing a grain. Ordinary recursive Saanru functions are built with
`saanru build --parallel` for the CPU and [`--gpu`](GPU.md) for the GPU.
