#ifndef KRAIT_COMPUTE_H
#define KRAIT_COMPUTE_H
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#ifdef __cplusplus
extern "C" {
#endif
size_t kr_output_bytes(uint32_t n);
int kr_compute(const uint32_t *input, uint32_t n, void *output,
               size_t output_bytes, char *error, size_t error_capacity);
void kr_shutdown(void);
#ifdef __cplusplus
}
#endif

/* Lengths here are element counts. Both buffers must span the stated lengths.
   Error storage must be separate. Shutdown requires all callers to be idle. */
static inline int kr_map_into(const uint32_t *input, size_t n,
                              uint32_t *output, size_t capacity,
                              char *error, size_t error_capacity) {
    if (n > UINT32_MAX || kr_output_bytes(1) != sizeof(uint32_t) ||
        capacity < n || kr_output_bytes((uint32_t)n) != n * sizeof(uint32_t)) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "invalid map length, capacity or operation");
        return 1;
    }
    return kr_compute(input, (uint32_t)n, output, n * sizeof(uint32_t),
                      error, error_capacity);
}
#endif
