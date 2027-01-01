#ifndef SAANRU_COMPUTE_INTERNAL_H
#define SAANRU_COMPUTE_INTERNAL_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif
int saanru_compute_metal(const char *source, const void *input, void *output, uint32_t count,
             char *error, size_t capacity);
int saanru_cpu_parallel(uint32_t count, uint32_t workers, uint32_t grain, int adaptive,
                void (*run)(void *, uint32_t, uint32_t), void *ctx);
void saanru_compute_shutdown(void);
#ifdef __cplusplus
}
#endif
#endif
