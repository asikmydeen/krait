# Metal map host

The standalone Objective-C host targets Apple Silicon macOS. Link it only for Metal builds. Use the declaration in `runtime/compute.h` and compile with ARC, Foundation and Metal. The host uses the default device and never retries a failed map on the CPU.

## Call contract

`kr_metal` returns zero on success. Zero elements succeed without reading the source, accessing data or initializing Metal. For nonempty calls provide trusted, NUL-terminated UTF-8 Metal source and two accessible ranges of `4 * count` bytes. Keep all arguments alive through return. Input and output may overlap within one call. Across calls, give each writer exclusive access. An optional separate error buffer receives a bounded NUL-terminated diagnostic on failure and an empty string on success when capacity permits.

The emitter must provide a kernel with this layout and write every result. The host checks the kernel name and type but does not validate shader memory accesses or reflect argument types.

```metal
#include <metal_stdlib>
using namespace metal;
kernel void kr_map(device const uint *input [[buffer(0)]],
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

Set `KRAIT_METAL_DIAGNOSTICS=1` before the first nonempty call for device identity, limits, dispatch sizing, copied bytes per successful map and live/peak requested buffer bytes on stderr. Requested bytes include both buffers for admitted calls, even during compilation and failed requests. They exclude compiler, cache and driver overhead and do not measure physical residency.

## Standalone verification

From the repository root on a Mac with a current Xcode SDK run

```sh
MTL_DEBUG_LAYER=1 KRAIT_METAL_DIAGNOSTICS=1 sh tests/metal_runtime/run.sh
```

The first executable links a C caller against the production host. The second includes the host in a test translation unit to inject each buffer allocation failure and inspect cache and accounting state. Exit 77 means no default device was available. Tests cover zero and irregular sizes, in-place maps, canaries, unsigned wraparound, float rounding, malformed source, missing entry point, diagnostic truncation and 12 callers cycling through 20 kernels. Injected failures do not simulate physical memory pressure or GPU faults.
