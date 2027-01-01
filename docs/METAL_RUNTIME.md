# Metal map host

The standalone Objective-C host targets Apple Silicon macOS. Link it only for Metal builds. Use the declaration in `runtime/compute.h` and compile with ARC, Foundation and Metal. The host uses the default device and never retries a failed map on the CPU.

## Call contract

`saanru_compute_metal` returns zero on success. Zero elements succeed without reading the source, accessing data or initializing Metal. For nonempty calls provide trusted, NUL-terminated UTF-8 Metal source and two accessible ranges of `4 * count` bytes. Keep all arguments alive through return. Input and output may overlap within one call. Across calls, give each writer exclusive access. An optional separate error buffer receives a bounded NUL-terminated diagnostic on failure and an empty string on success when capacity permits.

The emitter must provide a kernel with this layout and write every result. The host checks the kernel name and type but does not validate shader memory accesses or reflect argument types.

```metal
#include <metal_stdlib>
using namespace metal;
kernel void saanru_compute_map(device const uint *input [[buffer(0)]],
                   device uint *output [[buffer(1)]],
                   constant uint &count [[buffer(2)]],
                   uint tid [[thread_position_in_grid]]) {
    if (tid < count) output[tid] = input[tid] * 2u;
}
```

The grid has exactly `count` threads, including any partial final group. The group width is capped at 256 and respects device and pipeline limits and execution width. Compilation selects safe math and precise functions on macOS 15 or newer, and disables fast math on older systems. Validate each floating-point operation separately before admitting it to the emitter.

## Resources and diagnostics

Four calls can enter the host at once. A shared command queue retains encoded resources until completion. Each call checks the device length limit before multiplying, allocates two hazard-tracked shared buffers, snapshots input and publishes output only after successful command completion. ARC and a per-call autorelease pool release temporary objects before the slot is returned.

Compilation is serialized. A process-local FIFO holds 16 successful pipelines on one device with fixed compiler options. Exact UTF-8 bytes identify entries. Sources over 256 KiB bypass insertion. Eviction leaves active callers' strong references intact. There is no persistent binary archive. The device, queue and cache live until process exit.

Set `SAANRU_METAL_DIAGNOSTICS=1` before the first nonempty call for device identity, limits, dispatch sizing, copied bytes per successful map and live/peak requested buffer bytes on stderr. Requested bytes include both buffers for admitted calls, even during compilation and failed requests. They exclude compiler, cache and driver overhead and do not measure physical residency.

## Standalone verification

From the repository root on a Mac with a current Xcode SDK run

```sh
MTL_DEBUG_LAYER=1 SAANRU_METAL_DIAGNOSTICS=1 sh tests/metal_runtime/run.sh
```

The first executable links a C caller against the production host. The second includes the host in a test translation unit to inject each buffer allocation failure and inspect cache and accounting state. Exit 77 means no default device was available. Tests cover zero and irregular sizes, in-place maps, canaries, unsigned wraparound, float rounding, malformed source, missing entry point, diagnostic truncation and 12 callers cycling through 20 kernels. Injected failures do not simulate physical memory pressure or GPU faults.

## Reusable map buffers

Include `runtime/compute_resident.h` and link the same host. Generated builds must stage
`compute_resident.h` beside `compute.h` and call the new functions explicitly.
Only ordinary single-input maps with four-byte elements support this API
(`SAANRU_COMPUTE_STRIDE=1`, no `SAANRU_COMPUTE_PREFIX` or `SAANRU_COMPUTE_TREE_GROUP`). Existing `saanru_compute_metal` calls
retain their one-shot behavior.

```c
int transform(const void *input, void *output, uint32_t n,
              const char *first, const char *second, char *err, size_t cap) {
    saanru_compute_metal_handle h = 0;
    const char *chain[] = {first, second};
    if (saanru_compute_metal_create(n, &h, err, cap)) return 1;
    int failed = saanru_compute_metal_upload(h, input, n, err, cap) ||
                 saanru_compute_metal_maps(h, chain, 2, err, cap) ||
                 saanru_compute_metal_maps(h, chain, 1, err, cap) ||
                 saanru_compute_metal_download(h, output, n, err, cap);
    int release_failed = saanru_compute_metal_release(h, NULL, 0);
    return failed || release_failed;
}
```

Create requires a zeroed handle and a positive element count.
When defined, `SAANRU_COMPUTE_RESIDENT_LIMIT` caps that count inclusively. Each handle owns
two tracked shared Metal buffers totaling `8 * count` bytes until release.
The one-shot requested-byte counters exclude these allocations. Upload and
download require exactly the original count. Upload again to replace the data.
Each nonempty maps call runs its sources in order, alternating buffers in
separate encoders with one commit and one completion wait. No host copy occurs
between stages or consecutive maps calls. The example computes first, second,
then first again. Each source must obey the kernel contract above.

All calls are synchronous. Resident operations serialize across handles,
including release. Coordinate multi-call sequences in the caller. Each loaded library has its own registry and monitor.
Use handles only with the library that created them and release before unloading.
IDs are never reused within a loaded instance but can coincide across libraries. Release once on every exit path, then
zero the caller's variable before creating again. Stale IDs and duplicate
releases return errors. Encoding or compilation failure leaves the previous
data intact. After GPU execution failure, upload fresh data before mapping or
downloading. A failed download leaves the destination untouched.

The standalone suite checks chained results, buffer identity across calls,
re-upload, rejected transfers, failed compilation before commit, allocation
failures, and stale handles in addition to the one-shot tests.

## Reusing data with a compiled map

Build a single-input scalar map with `compute --backend metal --lib`.
Include [compute_resident_map.h](../runtime/compute_resident_map.h) with
the runtime directory on your include path. Create and upload once, then
call `saanru_compute_resident(handle, repeats, err, cap)` for each batch.
Each batch applies the compiled map 1 to 256 times in one submission.
Download the result when needed and release the handle. Check each return
code and keep all handle operations in the library that created the handle.
The underlying shader-source interface expects trusted code.

Zip, reductions and cooperative recursive kernels do not expose this entry
point. [The integration test](../tests/compute/resident.py) exercises the
generated library from Python.
