/* Included in the generated program after its allocator, only for a native window.
   Count allocation requests made by Saanru values on the UI thread, including pooled blocks. */
#ifdef SAANRU_UI_ALLOCATIONS
static _Thread_local uint64_t saanru_ui_alloc_count, saanru_ui_alloc_bytes;
static inline void* saanru_ui_malloc(size_t n) {
    saanru_ui_alloc_count++;
    saanru_ui_alloc_bytes += n;
    return saanru_malloc(n);
}
static inline void* saanru_ui_calloc(size_t n) {
    saanru_ui_alloc_count++;
    saanru_ui_alloc_bytes += n;
    return saanru_calloc(n);
}
static inline void* saanru_ui_grown(void* p, size_t old, size_t n) {
    saanru_ui_alloc_count++;
    saanru_ui_alloc_bytes += n;
    return saanru_grown(p, old, n);
}
#undef saanru_malloc
#undef saanru_calloc
#undef saanru_grown
#define saanru_malloc(n) saanru_ui_malloc(n)
#define saanru_calloc(n) saanru_ui_calloc(n)
#define saanru_grown(p, old, n) saanru_ui_grown(p, old, n)

static void saanru_ui_counted(uint64_t* count, uint64_t* bytes) {
    *count = saanru_ui_alloc_count;
    *bytes = saanru_ui_alloc_bytes;
}
#endif
