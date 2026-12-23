#ifndef KRAIT_COMPUTE_INTERNAL_H
#define KRAIT_COMPUTE_INTERNAL_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
int kr_metal(const char *source, const void *input, void *output, uint32_t count,
             char *error, size_t capacity);
int kr_parallel(uint32_t count, uint32_t workers, uint32_t grain, int adaptive,
                void (*run)(void *, uint32_t, uint32_t), void *ctx);
void kr_shutdown(void);
#ifdef __cplusplus
}
#endif
#endif
