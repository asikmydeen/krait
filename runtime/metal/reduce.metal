#include <metal_stdlib>
using namespace metal;

#if SAANRU_COMPUTE_OFFSET
kernel void saanru_compute_map(device ulong *prefix [[buffer(0)]],
                   device const ulong *blocks [[buffer(1)]],
                   constant uint &n [[buffer(2)]], uint i [[thread_position_in_grid]]) {
    if (i < n && i >= 256) prefix[i] += blocks[i / 256 - 1];
}
#else
kernel void saanru_compute_map(device const SAANRU_COMPUTE_INPUT *input [[buffer(0)]],
                   device ulong *blocks [[buffer(1)]],
                   constant uint &n [[buffer(2)]],
#if SAANRU_COMPUTE_PREFIX
                   device ulong *prefix [[buffer(3)]],
#endif
                   uint i [[thread_position_in_grid]], uint lane [[thread_index_in_threadgroup]]) {
    threadgroup ulong scratch[256];
    ulong value = i < n ? ulong(input[i]) : 0ul;
    scratch[lane] = value;
    threadgroup_barrier(mem_flags::mem_threadgroup);
#if SAANRU_COMPUTE_PREFIX
    for (uint stride = 1; stride < 256; stride *= 2) {
        if (lane >= stride) value += scratch[lane - stride];
        threadgroup_barrier(mem_flags::mem_threadgroup);
        scratch[lane] = value;
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }
    if (i < n) prefix[i] = value;
    if (lane == 255) blocks[i / 256] = value;
#else
    for (uint stride = 128; stride; stride /= 2) {
        if (lane < stride) scratch[lane] += scratch[lane + stride];
        threadgroup_barrier(mem_flags::mem_threadgroup);
    }
    if (!lane) blocks[i / 256] = scratch[0];
#endif
}
#endif
