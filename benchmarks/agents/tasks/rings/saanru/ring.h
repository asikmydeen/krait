#include <stdint.h>
/* A ring of the last `capacity` numbers. Every ring that was made must be freed. */
int64_t ring_new(int64_t capacity);          /* a handle > 0, or 0 if capacity < 1 */
int32_t ring_push(int64_t ring, int64_t x);  /* 1 if an old number was dropped, 0 if not, -1 for a bad handle */
int32_t ring_sum(int64_t ring, int64_t *out);/* 0 and the sum in *out, or -1 for a bad handle */
void ring_free(int64_t ring);
int64_t ring_live(void);                     /* rings made and not freed */
uint32_t ring_tag(const char *name);         /* a checksum of a NUL-terminated name */
