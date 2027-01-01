/* Bytes this process has from malloc and has not given back. */
#include <stdint.h>
#if defined(SAANRU_SANITIZER_ALLOCATOR)
#include <stddef.h>
/* The host uses ASan or TSan, so ask its allocator for live user bytes. */
extern size_t __sanitizer_get_current_allocated_bytes(void);
static int64_t in_use(void) { return (int64_t)__sanitizer_get_current_allocated_bytes(); }
#elif defined(__APPLE__)
#include <malloc/malloc.h>
static int64_t in_use(void) {
    malloc_statistics_t s;
    malloc_zone_statistics(NULL, &s);
    return (int64_t)s.size_in_use;
}
#else
#include <malloc.h>
static int64_t in_use(void) {
    struct mallinfo2 m = mallinfo2();
    return (int64_t)(m.uordblks + m.hblkhd);
}
#endif
