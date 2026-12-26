/* The memory of values, for programs whose values stay on one thread. Most blocks are small
   and soon free again, and `malloc` has to be ready for threads. So small ones come from
   pages of 64 KB, each with blocks of one size; a page without any goes back.

   The blocks in a page begin 8 bytes after a multiple of 16, where `malloc` never puts one:
   that tells `krait_free` whose a block is. What comes after the counter in front of a value
   is then at a multiple of 16.

   Most programs have only a few blocks at once, but of many sizes. So up to 64, 128, 256 and
   512 bytes, all sizes begin with one page together, whose blocks are large enough for each. */
#if defined(KRAIT_CHECK_MEMORY) || UINTPTR_MAX < UINT64_MAX
#define krait_malloc(n) malloc(n)
#define krait_calloc(n) calloc(1, n)
#define krait_free(p) free(p)
#define krait_grown(p, old, n) realloc(p, n)
#else
enum { KRAIT_PAGE = 65536, KRAIT_SIZES = 32 };
typedef struct krait_page {
    void* spare;                    /* free blocks, each with the address of the next one */
    char *fresh, *end;              /* what was never a block yet */
    struct krait_page *prev, *next; /* the pages of this size that may have room, in a ring */
    uint32_t used;
    uint16_t size; /* of a block, in units of 16 bytes */
    bool full;     /* and so not in the ring */
} krait_page;
/* Stands for no page: it has no block to give. */
static krait_page krait_no_page;
#define KRAIT_4(x) x, x, x, x
static krait_page* krait_pages[KRAIT_SIZES + 1] = { &krait_no_page, KRAIT_4(KRAIT_4(&krait_no_page)), KRAIT_4(KRAIT_4(&krait_no_page)) };
#undef KRAIT_4

static krait_page* krait_page_new(size_t k) {
    static bool begun[KRAIT_SIZES + 1];
    void* at = NULL;
    if (posix_memalign(&at, KRAIT_PAGE, KRAIT_PAGE)) return NULL;
    krait_page* g = (krait_page*)at;
    size_t first = ((sizeof *g + 15) & ~(size_t)15) + 8, most = k <= 4 ? 4 : k <= 8 ? 8 : k <= 16 ? 16 : 32;
    *g = (krait_page){ .fresh = (char*)at + first, .end = (char*)at + KRAIT_PAGE, .prev = g, .next = g, .size = (uint16_t)(begun[most] ? k : most) };
    if (!begun[most]) for (size_t i = most == 4 ? 1 : most / 2 + 1; i <= most; i++) krait_pages[i] = g;
    begun[most] = true;
    return krait_pages[k] = g;
}

/* A block of `k` times 16 bytes when the page in use has none to spare. */
__attribute__((noinline)) static void* krait_block_new(size_t k) {
    for (;;) {
        krait_page* g = krait_pages[k];
        if (g == &krait_no_page && !(g = krait_page_new(k))) return NULL;
        if (!g->spare) {
            /* A few more at a time, so that memory which nobody needs is not touched. */
            size_t size = (size_t)g->size * 16, count = 2048 / size, room = (size_t)(g->end - g->fresh) / size;
            if (count > room) count = room;
            for (size_t i = count; i-- > 0;) {
                void** p = (void**)(g->fresh + i * size);
                *p = g->spare;
                g->spare = p;
            }
            g->fresh += count * size;
        }
        if (g->spare) {
            void* p = g->spare;
            g->spare = *(void**)p;
            g->used++;
            return p;
        }
        /* It comes back when one of its blocks does, and then only for its own size. */
        g->full = true;
        g->prev->next = g->next;
        g->next->prev = g->prev;
        for (size_t i = 1; i <= g->size; i++)
            if (krait_pages[i] == g) krait_pages[i] = i == g->size && g->next != g ? g->next : &krait_no_page;
    }
}

/* After a block of `g` came back, when the page was full or is empty now. */
__attribute__((noinline)) static void krait_page_change(krait_page* g) {
    krait_page** in_use = &krait_pages[g->size];
    if (g->full) {
        g->full = false;
        g->prev = g->next = g;
        if (*in_use == &krait_no_page) *in_use = g;
        else {
            g->prev = *in_use;
            g->next = g->prev->next;
            g->prev->next = g->next->prev = g;
        }
    }
    /* The page in use stays, or it would come and go with one block. */
    if (g->used == 0 && *in_use != g) {
        g->prev->next = g->next;
        g->next->prev = g->prev;
        free(g);
    }
}

static inline void* krait_malloc(size_t n) {
    size_t k = (n + 15) / 16;
    if (k - 1 >= KRAIT_SIZES) return malloc(n);
    krait_page* g = krait_pages[k];
    void* p = g->spare;
    if (__builtin_expect(!p, 0)) return krait_block_new(k);
    g->spare = *(void**)p;
    g->used++;
    return p;
}
static inline void* krait_calloc(size_t n) {
    if (n > KRAIT_SIZES * 16) return calloc(1, n);
    void* p = krait_malloc(n);
    return p ? memset(p, 0, n) : NULL;
}
static inline void krait_free(void* p) {
    if (!((uintptr_t)p & 8)) { free(p); return; }
    krait_page* g = (krait_page*)((uintptr_t)p & ~(uintptr_t)(KRAIT_PAGE - 1));
    *(void**)p = g->spare;
    g->spare = p;
    if (__builtin_expect((--g->used == 0) | g->full, 0)) krait_page_change(g);
}
/* The block `p` with room for `n` bytes instead of `old`, or NULL. */
static void* krait_grown(void* p, size_t old, size_t n) {
    if (!((uintptr_t)p & 8) && n > KRAIT_SIZES * 16) return realloc(p, n);
    void* to = krait_malloc(n);
    if (to) { memcpy(to, p, old < n ? old : n); krait_free(p); }
    return to;
}
#endif
