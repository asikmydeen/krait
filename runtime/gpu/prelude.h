// Tasks on a GPU. This text is compiled twice: as Metal, for the lanes of the
// GPU, and as C, for the host, which runs a call for a moment before it asks
// the GPU for help. See docs/GPU.md.
//
// Work goes on in epochs. No lane ever waits for another one, and none reads
// what another one wrote in the same epoch: a record is read one epoch after
// it was written at the earliest. So relaxed atomics are all it takes.
#ifdef __METAL_VERSION__
#include <metal_stdlib>
using namespace metal;
#define SAANRU_GPU_DEV device
#define SAANRU_GPU_THR thread
#define SAANRU_GPU_TABLE constant
#define SAANRU_GPU_FN static inline
#define SAANRU_GPU_MK(T, ...) T{__VA_ARGS__}
typedef uint saanru_gpu_u;
typedef int saanru_gpu_i;
typedef long saanru_gpu_l;
typedef ulong saanru_gpu_ul;
typedef atomic_uint saanru_gpu_atomic;
#define saanru_gpu_load(p) atomic_load_explicit(p, memory_order_relaxed)
#define saanru_gpu_store(p, v) atomic_store_explicit(p, v, memory_order_relaxed)
#define saanru_gpu_add(p, v) atomic_fetch_add_explicit(p, v, memory_order_relaxed)
#define saanru_gpu_sub(p, v) atomic_fetch_sub_explicit(p, v, memory_order_relaxed)
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_mulhi(saanru_gpu_u a, saanru_gpu_u b) { return mulhi(a, b); }
SAANRU_GPU_FN saanru_gpu_ul saanru_gpu_mulhi_ul(saanru_gpu_ul a, saanru_gpu_ul b) { return mulhi(a, b); }
#else
#include <stdatomic.h>
#define SAANRU_GPU_DEV
#define SAANRU_GPU_THR
#define SAANRU_GPU_TABLE static const
#define SAANRU_GPU_FN __attribute__((unused)) static inline
#define SAANRU_GPU_MK(T, ...) ((T){__VA_ARGS__})
typedef uint32_t saanru_gpu_u;
typedef int32_t saanru_gpu_i;
typedef int64_t saanru_gpu_l;
typedef uint64_t saanru_gpu_ul;
typedef _Atomic uint32_t saanru_gpu_atomic;
#define saanru_gpu_load(p) atomic_load_explicit(p, memory_order_relaxed)
#define saanru_gpu_store(p, v) atomic_store_explicit(p, v, memory_order_relaxed)
#define saanru_gpu_add(p, v) atomic_fetch_add_explicit(p, v, memory_order_relaxed)
#define saanru_gpu_sub(p, v) atomic_fetch_sub_explicit(p, v, memory_order_relaxed)
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_mulhi(saanru_gpu_u a, saanru_gpu_u b) { return (saanru_gpu_u)(((saanru_gpu_ul)a * b) >> 32); }
__extension__ typedef unsigned __int128 saanru_gpu_wide;
SAANRU_GPU_FN saanru_gpu_ul saanru_gpu_mulhi_ul(saanru_gpu_ul a, saanru_gpu_ul b) { return (saanru_gpu_ul)(((saanru_gpu_wide)a * b) >> 64); }
#endif

// Counters. The queue and the list of free records are rings; what is added in
// an epoch lies behind the limit and can be taken from the next epoch on.
enum {
    SAANRU_GPU_QHEAD, SAANRU_GPU_QLIMIT, SAANRU_GPU_QTAIL,  // tasks that are ready
    SAANRU_GPU_AHEAD, SAANRU_GPU_ALIMIT, SAANRU_GPU_FTAIL,  // records that are free
    SAANRU_GPU_IDLE_LANES, SAANRU_GPU_STOP, SAANRU_GPU_DONE, SAANRU_GPU_ASLEEP, SAANRU_GPU_STUCK, SAANRU_GPU_STILL_STUCK, SAANRU_GPU_ACROSS, SAANRU_GPU_HEAP, SAANRU_GPU_PATIENCE, SAANRU_GPU_BEFORE, SAANRU_GPU_EPOCHS, SAANRU_GPU_COUNTERS
};
// Why a run stopped: the program would fail, or no space is left.
enum { SAANRU_GPU_TRAP = 1, SAANRU_GPU_CONTEXT_RECORDS = 2, SAANRU_GPU_MEMORY = 3, SAANRU_GPU_FLOAT = 4 };
#define SAANRU_GPU_ROOT 0xffffffffu
#define SAANRU_GPU_CHUNK 256u
#define SAANRU_GPU_SPARE 8u

typedef struct {
    saanru_gpu_u lanes, budget, hungry, mask, heap_words, stack_words, sleeps;
} saanru_gpu_sizes;

typedef struct {
    SAANRU_GPU_DEV saanru_gpu_atomic *ctl;
    SAANRU_GPU_DEV saanru_gpu_u *queue, *ring, *rec;
    SAANRU_GPU_DEV saanru_gpu_atomic *pend;
    SAANRU_GPU_DEV saanru_gpu_u *stack, *heap, *spare, *out;
    saanru_gpu_sizes z;
    saanru_gpu_u lane, bad, hp, hend;
} saanru_gpu_cx;

#define SAANRU_GPU_S(i) c->stack[(i) * c->z.lanes + c->lane]

SAANRU_GPU_FN void saanru_gpu_fail(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u why) { if (!c->bad) c->bad = why; }

// One word per f32, including across a host-to-device handoff.
#ifdef __METAL_VERSION__
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_bits(float x) { return as_type<uint>(x); }
SAANRU_GPU_FN float saanru_gpu_float(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u bits) {
    saanru_gpu_u mag = bits & 0x7fffffffu;
    if ((mag && mag < 0x00800000u) || mag >= 0x7f800000u) saanru_gpu_fail(c, SAANRU_GPU_FLOAT);
    return as_type<float>(bits);
}
// Metal may flush a tiny result to zero. Accept zero only when exact.
// Reading the rounded bits between operations also prevents contraction.
SAANRU_GPU_FN float saanru_gpu_add_f(SAANRU_GPU_THR saanru_gpu_cx *c, float a, float b) {
    saanru_gpu_u r = saanru_gpu_bits(a + b);
    if (!(r & 0x7fffffffu) && a != -b) saanru_gpu_fail(c, SAANRU_GPU_FLOAT);
    return saanru_gpu_float(c, r);
}
SAANRU_GPU_FN float saanru_gpu_sub_f(SAANRU_GPU_THR saanru_gpu_cx *c, float a, float b) { return saanru_gpu_add_f(c, a, -b); }
SAANRU_GPU_FN float saanru_gpu_mul_f(SAANRU_GPU_THR saanru_gpu_cx *c, float a, float b) {
    saanru_gpu_u r = saanru_gpu_bits(a * b);
    if (!(r & 0x7fffffffu) && a != 0 && b != 0) saanru_gpu_fail(c, SAANRU_GPU_FLOAT);
    return saanru_gpu_float(c, r);
}
// Division by a normal power of two is an exact exponent adjustment.
// Other divisors and remainder need the normal backend's precision.
SAANRU_GPU_FN float saanru_gpu_div_f(SAANRU_GPU_THR saanru_gpu_cx *c, float a, float b) {
    saanru_gpu_u x = saanru_gpu_bits(a), y = saanru_gpu_bits(b);
    saanru_gpu_u exp = ((x >> 23) & 255u) + 127u - ((y >> 23) & 255u);
    if ((y & 0x007fffffu) || b == 0 || (a != 0 && (!exp || exp >= 255u))) saanru_gpu_fail(c, SAANRU_GPU_FLOAT);
    return as_type<float>(((x ^ y) & 0x80000000u) | (a == 0 ? 0u : (exp << 23) | (x & 0x007fffffu)));
}
SAANRU_GPU_FN float saanru_gpu_rem_f(SAANRU_GPU_THR saanru_gpu_cx *c, float a, float b) { (void)a; (void)b; saanru_gpu_fail(c, SAANRU_GPU_FLOAT); return 0; }
#else
#include <string.h>
#include <math.h>
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_bits(float x) { saanru_gpu_u bits; memcpy(&bits, &x, sizeof bits); return bits; }
SAANRU_GPU_FN float saanru_gpu_from_bits(saanru_gpu_u bits) { float x; memcpy(&x, &bits, sizeof x); return x; }
SAANRU_GPU_FN float saanru_gpu_float(saanru_gpu_cx *c, saanru_gpu_u bits) { (void)c; return saanru_gpu_from_bits(bits); }
SAANRU_GPU_FN float saanru_gpu_add_f(saanru_gpu_cx *c, float a, float b) { (void)c; return (float)((double)a + b); }
SAANRU_GPU_FN float saanru_gpu_sub_f(saanru_gpu_cx *c, float a, float b) { (void)c; return (float)((double)a - b); }
SAANRU_GPU_FN float saanru_gpu_mul_f(saanru_gpu_cx *c, float a, float b) { (void)c; return (float)((double)a * b); }
SAANRU_GPU_FN float saanru_gpu_div_f(saanru_gpu_cx *c, float a, float b) { (void)c; return (float)((double)a / b); }
SAANRU_GPU_FN float saanru_gpu_rem_f(saanru_gpu_cx *c, float a, float b) { (void)c; return (float)fmod(a, b); }
#endif

// 32 bits, unsigned; `top` is the largest value of the type.
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_top(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u r, saanru_gpu_u top) { if (r > top) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return r; }
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_add_u(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u a, saanru_gpu_u b, saanru_gpu_u top) { saanru_gpu_u r = a + b; if (r < a || r > top) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return r; }
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_sub_u(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u a, saanru_gpu_u b, saanru_gpu_u top) { (void)top; if (a < b) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return a - b; }
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_mul_u(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u a, saanru_gpu_u b, saanru_gpu_u top) { saanru_gpu_u r = a * b; if (saanru_gpu_mulhi(a, b) || r > top) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return r; }
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_div_u(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u a, saanru_gpu_u b, saanru_gpu_u top) { (void)top; if (!b) { saanru_gpu_fail(c, SAANRU_GPU_TRAP); return 0; } return a / b; }
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_rem_u(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u a, saanru_gpu_u b, saanru_gpu_u top) { (void)top; if (!b) { saanru_gpu_fail(c, SAANRU_GPU_TRAP); return 0; } return a % b; }
// 64 bits.
SAANRU_GPU_FN saanru_gpu_l saanru_gpu_fit(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_l r, saanru_gpu_l lo, saanru_gpu_l hi) { if (r < lo || r > hi) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return r; }
SAANRU_GPU_FN saanru_gpu_l saanru_gpu_add_l(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_l a, saanru_gpu_l b) { saanru_gpu_l r = (saanru_gpu_l)((saanru_gpu_ul)a + (saanru_gpu_ul)b); if (((a ^ r) & (b ^ r)) < 0) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return r; }
SAANRU_GPU_FN saanru_gpu_l saanru_gpu_sub_l(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_l a, saanru_gpu_l b) { saanru_gpu_l r = (saanru_gpu_l)((saanru_gpu_ul)a - (saanru_gpu_ul)b); if (((a ^ b) & (a ^ r)) < 0) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return r; }
SAANRU_GPU_FN saanru_gpu_l saanru_gpu_mul_l(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_l a, saanru_gpu_l b) {
    saanru_gpu_ul x = a < 0 ? 0 - (saanru_gpu_ul)a : (saanru_gpu_ul)a, y = b < 0 ? 0 - (saanru_gpu_ul)b : (saanru_gpu_ul)b, r = x * y;
    saanru_gpu_ul most = ((saanru_gpu_ul)1 << 63) - ((a < 0) == (b < 0) ? 1 : 0);
    if (((x | y) >> 32) != 0 && saanru_gpu_mulhi_ul(x, y) != 0) saanru_gpu_fail(c, SAANRU_GPU_TRAP);
    if (r > most) saanru_gpu_fail(c, SAANRU_GPU_TRAP);
    return (saanru_gpu_l)((a < 0) == (b < 0) ? r : 0 - r);
}
SAANRU_GPU_FN saanru_gpu_l saanru_gpu_div_l(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_l a, saanru_gpu_l b) { if (!b || (b == -1 && a == (saanru_gpu_l)((saanru_gpu_ul)1 << 63))) { saanru_gpu_fail(c, SAANRU_GPU_TRAP); return 0; } return a / b; }
SAANRU_GPU_FN saanru_gpu_l saanru_gpu_rem_l(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_l a, saanru_gpu_l b) { if (!b || (b == -1 && a == (saanru_gpu_l)((saanru_gpu_ul)1 << 63))) { saanru_gpu_fail(c, SAANRU_GPU_TRAP); return 0; } return a % b; }
SAANRU_GPU_FN saanru_gpu_ul saanru_gpu_add_ul(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_ul a, saanru_gpu_ul b) { saanru_gpu_ul r = a + b; if (r < a) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return r; }
SAANRU_GPU_FN saanru_gpu_ul saanru_gpu_sub_ul(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_ul a, saanru_gpu_ul b) { if (a < b) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return a - b; }
SAANRU_GPU_FN saanru_gpu_ul saanru_gpu_mul_ul(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_ul a, saanru_gpu_ul b) { if (((a | b) >> 32) != 0 && saanru_gpu_mulhi_ul(a, b) != 0) saanru_gpu_fail(c, SAANRU_GPU_TRAP); return a * b; }
SAANRU_GPU_FN saanru_gpu_ul saanru_gpu_div_ul(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_ul a, saanru_gpu_ul b) { if (!b) { saanru_gpu_fail(c, SAANRU_GPU_TRAP); return 0; } return a / b; }
SAANRU_GPU_FN saanru_gpu_ul saanru_gpu_rem_ul(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_ul a, saanru_gpu_ul b) { if (!b) { saanru_gpu_fail(c, SAANRU_GPU_TRAP); return 0; } return a % b; }
SAANRU_GPU_FN saanru_gpu_i saanru_gpu_order(saanru_gpu_ul a, saanru_gpu_l b) { return b < 0 || a > (saanru_gpu_ul)b ? 1 : a < (saanru_gpu_ul)b ? -1 : 0; }
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_shift(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_ul n) { if (n > 63) { saanru_gpu_fail(c, SAANRU_GPU_TRAP); return 0; } return (saanru_gpu_u)n; }
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_index(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_ul i, saanru_gpu_u n) { if (i >= n) { saanru_gpu_fail(c, SAANRU_GPU_TRAP); return 0; } return (saanru_gpu_u)i; }

// Imported words are immutable. Never read a failed or empty range.
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_read(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u base, saanru_gpu_u size, saanru_gpu_l len, saanru_gpu_ul i) {
    if (len < 0 || i >= (saanru_gpu_ul)len || i >= size || base >= c->z.heap_words ||
        size > c->z.heap_words - base) {
        saanru_gpu_fail(c, SAANRU_GPU_TRAP);
        return 0;
    }
    return c->heap[base + (saanru_gpu_u)i];
}

// Space for `n` words of a value that others point to. It is given back when
// the whole run ends.
SAANRU_GPU_FN saanru_gpu_u saanru_gpu_new(SAANRU_GPU_THR saanru_gpu_cx *c, saanru_gpu_u n) {
    if (c->hend - c->hp < n) {
        saanru_gpu_u size = n > SAANRU_GPU_CHUNK ? n : SAANRU_GPU_CHUNK;
        saanru_gpu_u at = saanru_gpu_add(&c->ctl[SAANRU_GPU_HEAP], size);
        if (size > c->z.heap_words || at > c->z.heap_words - size) { saanru_gpu_fail(c, SAANRU_GPU_MEMORY); return 0; }
        c->hp = at;
        c->hend = at + size;
    }
    saanru_gpu_u at = c->hp;
    c->hp += n;
    return at;
}
