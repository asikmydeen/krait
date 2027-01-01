#ifndef SAANRU_COMPUTE_H
#define SAANRU_COMPUTE_H
#include <stddef.h>
#include <stdint.h>
#include <stdio.h>

#ifdef __cplusplus
extern "C" {
#endif
size_t saanru_compute_output_bytes(uint32_t n);
int saanru_compute_run(const uint32_t *input, uint32_t n, void *output,
               size_t output_bytes, char *error, size_t error_capacity);
void saanru_compute_shutdown(void);
#ifdef __cplusplus
}
#endif

/* Lengths here are element counts. Both buffers must span the stated lengths.
   Error storage must be separate. Shutdown requires all callers to be idle. */
static inline int saanru_compute_map_into(const uint32_t *input, size_t n,
                              uint32_t *output, size_t capacity,
                              char *error, size_t error_capacity) {
    if (n > UINT32_MAX || saanru_compute_output_bytes(1) != sizeof(uint32_t) ||
        capacity < n || saanru_compute_output_bytes((uint32_t)n) != n * sizeof(uint32_t)) {
        if (error && error_capacity)
            snprintf(error, error_capacity, "invalid map length, capacity or operation");
        return 1;
    }
    return saanru_compute_run(input, (uint32_t)n, output, n * sizeof(uint32_t),
                      error, error_capacity);
}
#endif
