/* Included in the generated program after its allocator, only for a native window.
   Count allocation requests made by Krait values on the UI thread, including pooled blocks. */
#ifdef KRAIT_UI_ALLOCATIONS
static _Thread_local uint64_t krait_ui_alloc_count, krait_ui_alloc_bytes;
static inline void* krait_ui_malloc(size_t n) {
    krait_ui_alloc_count++;
    krait_ui_alloc_bytes += n;
    return krait_malloc(n);
}
static inline void* krait_ui_calloc(size_t n) {
    krait_ui_alloc_count++;
    krait_ui_alloc_bytes += n;
    return krait_calloc(n);
}
static inline void* krait_ui_grown(void* p, size_t old, size_t n) {
    krait_ui_alloc_count++;
    krait_ui_alloc_bytes += n;
    return krait_grown(p, old, n);
}
#undef krait_malloc
#undef krait_calloc
#undef krait_grown
#define krait_malloc(n) krait_ui_malloc(n)
#define krait_calloc(n) krait_ui_calloc(n)
#define krait_grown(p, old, n) krait_ui_grown(p, old, n)

static void krait_ui_counted(uint64_t* count, uint64_t* bytes) {
    *count = krait_ui_alloc_count;
    *bytes = krait_ui_alloc_bytes;
}
#endif
