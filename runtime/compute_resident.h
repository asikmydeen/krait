#ifndef SAANRU_COMPUTE_RESIDENT_H
#define SAANRU_COMPUTE_RESIDENT_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

// Single-input, 32-bit element maps only. Zero is never a valid handle.
// Create into a zeroed handle. Upload before use. Release once per creation.
// All calls are synchronous. Copies of a released handle become invalid.
typedef uint64_t saanru_compute_metal_handle;
int saanru_compute_metal_create(uint32_t count, saanru_compute_metal_handle *out, char *error, size_t capacity);
int saanru_compute_metal_upload(saanru_compute_metal_handle handle, const void *input, uint32_t count,
                    char *error, size_t capacity);
int saanru_compute_metal_maps(saanru_compute_metal_handle handle, const char *const *sources, size_t stages,
                  char *error, size_t capacity);
int saanru_compute_metal_download(saanru_compute_metal_handle handle, void *output, uint32_t count,
                      char *error, size_t capacity);
int saanru_compute_metal_release(saanru_compute_metal_handle handle, char *error, size_t capacity);

#ifdef __cplusplus
}
#endif
#endif
