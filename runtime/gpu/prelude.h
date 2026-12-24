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
#define KG_DEV device
#define KG_THR thread
#define KG_TABLE constant
#define KG_FN static inline
#define KG_MK(T, ...) T{__VA_ARGS__}
typedef uint kg_u;
typedef int kg_i;
typedef long kg_l;
typedef ulong kg_ul;
typedef atomic_uint kg_atomic;
#define kg_load(p) atomic_load_explicit(p, memory_order_relaxed)
#define kg_store(p, v) atomic_store_explicit(p, v, memory_order_relaxed)
#define kg_add(p, v) atomic_fetch_add_explicit(p, v, memory_order_relaxed)
#define kg_sub(p, v) atomic_fetch_sub_explicit(p, v, memory_order_relaxed)
KG_FN kg_u kg_mulhi(kg_u a, kg_u b) { return mulhi(a, b); }
KG_FN kg_ul kg_mulhi_ul(kg_ul a, kg_ul b) { return mulhi(a, b); }
#else
#include <stdatomic.h>
#define KG_DEV
#define KG_THR
#define KG_TABLE static const
#define KG_FN __attribute__((unused)) static inline
#define KG_MK(T, ...) ((T){__VA_ARGS__})
typedef uint32_t kg_u;
typedef int32_t kg_i;
typedef int64_t kg_l;
typedef uint64_t kg_ul;
typedef _Atomic uint32_t kg_atomic;
#define kg_load(p) atomic_load_explicit(p, memory_order_relaxed)
#define kg_store(p, v) atomic_store_explicit(p, v, memory_order_relaxed)
#define kg_add(p, v) atomic_fetch_add_explicit(p, v, memory_order_relaxed)
#define kg_sub(p, v) atomic_fetch_sub_explicit(p, v, memory_order_relaxed)
KG_FN kg_u kg_mulhi(kg_u a, kg_u b) { return (kg_u)(((kg_ul)a * b) >> 32); }
__extension__ typedef unsigned __int128 kg_wide;
KG_FN kg_ul kg_mulhi_ul(kg_ul a, kg_ul b) { return (kg_ul)(((kg_wide)a * b) >> 64); }
#endif

// Counters. The queue and the list of free records are rings; what is added in
// an epoch lies behind the limit and can be taken from the next epoch on.
enum {
    KG_QHEAD, KG_QLIMIT, KG_QTAIL,  // tasks that are ready
    KG_AHEAD, KG_ALIMIT, KG_FTAIL,  // records that are free
    KG_IDLE_LANES, KG_STOP, KG_DONE, KG_ASLEEP, KG_STUCK, KG_STILL_STUCK, KG_ACROSS, KG_HEAP, KG_PATIENCE, KG_BEFORE, KG_EPOCHS, KG_COUNTERS
};
// Why a run stopped: the program would fail, or no space is left.
enum { KG_TRAP = 1, KG_RECORDS = 2, KG_MEMORY = 3 };
#define KG_ROOT 0xffffffffu
#define KG_CHUNK 256u
#define KG_SPARE 8u

typedef struct {
    kg_u lanes, budget, hungry, mask, heap_words, stack_words, sleeps;
} kg_sizes;

typedef struct {
    KG_DEV kg_atomic *ctl;
    KG_DEV kg_u *queue, *ring, *rec;
    KG_DEV kg_atomic *pend;
    KG_DEV kg_u *stack, *heap, *spare, *out;
    kg_sizes z;
    kg_u lane, bad, hp, hend;
} kg_cx;

#define KG_S(i) c->stack[(i) * c->z.lanes + c->lane]

KG_FN void kg_fail(KG_THR kg_cx *c, kg_u why) { if (!c->bad) c->bad = why; }

// 32 bits, unsigned; `top` is the largest value of the type.
KG_FN kg_u kg_top(KG_THR kg_cx *c, kg_u r, kg_u top) { if (r > top) kg_fail(c, KG_TRAP); return r; }
KG_FN kg_u kg_add_u(KG_THR kg_cx *c, kg_u a, kg_u b, kg_u top) { kg_u r = a + b; if (r < a || r > top) kg_fail(c, KG_TRAP); return r; }
KG_FN kg_u kg_sub_u(KG_THR kg_cx *c, kg_u a, kg_u b, kg_u top) { (void)top; if (a < b) kg_fail(c, KG_TRAP); return a - b; }
KG_FN kg_u kg_mul_u(KG_THR kg_cx *c, kg_u a, kg_u b, kg_u top) { kg_u r = a * b; if (kg_mulhi(a, b) || r > top) kg_fail(c, KG_TRAP); return r; }
KG_FN kg_u kg_div_u(KG_THR kg_cx *c, kg_u a, kg_u b, kg_u top) { (void)top; if (!b) { kg_fail(c, KG_TRAP); return 0; } return a / b; }
KG_FN kg_u kg_rem_u(KG_THR kg_cx *c, kg_u a, kg_u b, kg_u top) { (void)top; if (!b) { kg_fail(c, KG_TRAP); return 0; } return a % b; }
// 64 bits.
KG_FN kg_l kg_fit(KG_THR kg_cx *c, kg_l r, kg_l lo, kg_l hi) { if (r < lo || r > hi) kg_fail(c, KG_TRAP); return r; }
KG_FN kg_l kg_add_l(KG_THR kg_cx *c, kg_l a, kg_l b) { kg_l r = (kg_l)((kg_ul)a + (kg_ul)b); if (((a ^ r) & (b ^ r)) < 0) kg_fail(c, KG_TRAP); return r; }
KG_FN kg_l kg_sub_l(KG_THR kg_cx *c, kg_l a, kg_l b) { kg_l r = (kg_l)((kg_ul)a - (kg_ul)b); if (((a ^ b) & (a ^ r)) < 0) kg_fail(c, KG_TRAP); return r; }
KG_FN kg_l kg_mul_l(KG_THR kg_cx *c, kg_l a, kg_l b) {
    kg_ul x = a < 0 ? 0 - (kg_ul)a : (kg_ul)a, y = b < 0 ? 0 - (kg_ul)b : (kg_ul)b, r = x * y;
    kg_ul most = ((kg_ul)1 << 63) - ((a < 0) == (b < 0) ? 1 : 0);
    if (((x | y) >> 32) != 0 && kg_mulhi_ul(x, y) != 0) kg_fail(c, KG_TRAP);
    if (r > most) kg_fail(c, KG_TRAP);
    return (kg_l)((a < 0) == (b < 0) ? r : 0 - r);
}
KG_FN kg_l kg_div_l(KG_THR kg_cx *c, kg_l a, kg_l b) { if (!b || (b == -1 && a == (kg_l)((kg_ul)1 << 63))) { kg_fail(c, KG_TRAP); return 0; } return a / b; }
KG_FN kg_l kg_rem_l(KG_THR kg_cx *c, kg_l a, kg_l b) { if (!b || (b == -1 && a == (kg_l)((kg_ul)1 << 63))) { kg_fail(c, KG_TRAP); return 0; } return a % b; }
KG_FN kg_ul kg_add_ul(KG_THR kg_cx *c, kg_ul a, kg_ul b) { kg_ul r = a + b; if (r < a) kg_fail(c, KG_TRAP); return r; }
KG_FN kg_ul kg_sub_ul(KG_THR kg_cx *c, kg_ul a, kg_ul b) { if (a < b) kg_fail(c, KG_TRAP); return a - b; }
KG_FN kg_ul kg_mul_ul(KG_THR kg_cx *c, kg_ul a, kg_ul b) { if (((a | b) >> 32) != 0 && kg_mulhi_ul(a, b) != 0) kg_fail(c, KG_TRAP); return a * b; }
KG_FN kg_ul kg_div_ul(KG_THR kg_cx *c, kg_ul a, kg_ul b) { if (!b) { kg_fail(c, KG_TRAP); return 0; } return a / b; }
KG_FN kg_ul kg_rem_ul(KG_THR kg_cx *c, kg_ul a, kg_ul b) { if (!b) { kg_fail(c, KG_TRAP); return 0; } return a % b; }
KG_FN kg_i kg_order(kg_ul a, kg_l b) { return b < 0 || a > (kg_ul)b ? 1 : a < (kg_ul)b ? -1 : 0; }
KG_FN kg_u kg_shift(KG_THR kg_cx *c, kg_ul n) { if (n > 63) { kg_fail(c, KG_TRAP); return 0; } return (kg_u)n; }
KG_FN kg_u kg_index(KG_THR kg_cx *c, kg_ul i, kg_u n) { if (i >= n) { kg_fail(c, KG_TRAP); return 0; } return (kg_u)i; }

// Space for `n` words of a value that others point to. It is given back when
// the whole run ends.
KG_FN kg_u kg_new(KG_THR kg_cx *c, kg_u n) {
    if (c->hend - c->hp < n) {
        kg_u size = n > KG_CHUNK ? n : KG_CHUNK;
        kg_u at = kg_add(&c->ctl[KG_HEAP], size);
        if (at > c->z.heap_words - size) { kg_fail(c, KG_MEMORY); return 0; }
        c->hp = at;
        c->hend = at + size;
    }
    kg_u at = c->hp;
    c->hp += n;
    return at;
}
