/* The memory of values, for programs whose values stay on one thread. Most blocks are small
   and soon free again, and `malloc` has to be ready for threads. So small ones come from
   pages of 64 KB, each with blocks of one size; a page without any goes back.

   The blocks in a page begin 8 bytes after a multiple of 16, where `malloc` never puts one:
   that tells `saanru_free` whose a block is. What comes after the counter in front of a value
   is then at a multiple of 16.

   Most programs have only a few blocks at once, but of many sizes. So up to 64, 128, 256 and
   512 bytes, all sizes begin with one page together, whose blocks are large enough for each. */
#if defined(SAANRU_CHECK_MEMORY) || UINTPTR_MAX < UINT64_MAX
#define saanru_malloc(n) malloc(n)
#define saanru_calloc(n) calloc(1, n)
#define saanru_free(p) free(p)
#define saanru_grown(p, old, n) realloc(p, n)
#else
enum { SAANRU_PAGE = 65536, SAANRU_SIZES = 32 };
typedef struct saanru_page {
    void* spare;                    /* free blocks, each with the address of the next one */
    char *fresh, *end;              /* what was never a block yet */
    struct saanru_page *prev, *next; /* the pages of this size that may have room, in a ring */
    uint32_t used;
    uint16_t size; /* of a block, in units of 16 bytes */
    bool full;     /* and so not in the ring */
} saanru_page;
/* Stands for no page: it has no block to give. */
static saanru_page saanru_no_page;
#define SAANRU_4(x) x, x, x, x
static saanru_page* saanru_pages[SAANRU_SIZES + 1] = { &saanru_no_page, SAANRU_4(SAANRU_4(&saanru_no_page)), SAANRU_4(SAANRU_4(&saanru_no_page)) };
#undef SAANRU_4

static saanru_page* saanru_page_new(size_t k) {
    static bool begun[SAANRU_SIZES + 1];
    void* at = NULL;
    if (posix_memalign(&at, SAANRU_PAGE, SAANRU_PAGE)) return NULL;
    saanru_page* g = (saanru_page*)at;
    size_t first = ((sizeof *g + 15) & ~(size_t)15) + 8, most = k <= 4 ? 4 : k <= 8 ? 8 : k <= 16 ? 16 : 32;
    *g = (saanru_page){ .fresh = (char*)at + first, .end = (char*)at + SAANRU_PAGE, .prev = g, .next = g, .size = (uint16_t)(begun[most] ? k : most) };
    if (!begun[most]) for (size_t i = most == 4 ? 1 : most / 2 + 1; i <= most; i++) saanru_pages[i] = g;
    begun[most] = true;
    return saanru_pages[k] = g;
}

/* A block of `k` times 16 bytes when the page in use has none to spare. */
__attribute__((noinline)) static void* saanru_block_new(size_t k) {
    for (;;) {
        saanru_page* g = saanru_pages[k];
        if (g == &saanru_no_page && !(g = saanru_page_new(k))) return NULL;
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
            if (saanru_pages[i] == g) saanru_pages[i] = i == g->size && g->next != g ? g->next : &saanru_no_page;
    }
}

/* After a block of `g` came back, when the page was full or is empty now. */
__attribute__((noinline)) static void saanru_page_change(saanru_page* g) {
    saanru_page** in_use = &saanru_pages[g->size];
    if (g->full) {
        g->full = false;
        g->prev = g->next = g;
        if (*in_use == &saanru_no_page) *in_use = g;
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

static inline void* saanru_malloc(size_t n) {
    size_t k = (n + 15) / 16;
    if (k - 1 >= SAANRU_SIZES) return malloc(n);
    saanru_page* g = saanru_pages[k];
    void* p = g->spare;
    if (__builtin_expect(!p, 0)) return saanru_block_new(k);
    g->spare = *(void**)p;
    g->used++;
    return p;
}
static inline void* saanru_calloc(size_t n) {
    if (n > SAANRU_SIZES * 16) return calloc(1, n);
    void* p = saanru_malloc(n);
    return p ? memset(p, 0, n) : NULL;
}
static inline void saanru_free(void* p) {
    if (!((uintptr_t)p & 8)) { free(p); return; }
    saanru_page* g = (saanru_page*)((uintptr_t)p & ~(uintptr_t)(SAANRU_PAGE - 1));
    *(void**)p = g->spare;
    g->spare = p;
    if (__builtin_expect((--g->used == 0) | g->full, 0)) saanru_page_change(g);
}
/* The block `p` with room for `n` bytes instead of `old`, or NULL. */
static void* saanru_grown(void* p, size_t old, size_t n) {
    if (!((uintptr_t)p & 8) && n > SAANRU_SIZES * 16) return realloc(p, n);
    void* to = saanru_malloc(n);
    if (to) { memcpy(to, p, old < n ? old : n); saanru_free(p); }
    return to;
}
#endif
