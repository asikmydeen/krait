/* Bytes this process has from malloc and has not given back. */
#include <stdint.h>
#ifdef __APPLE__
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
