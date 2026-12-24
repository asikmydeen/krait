#ifndef KRAIT_COMPUTE_RESIDENT_H
#define KRAIT_COMPUTE_RESIDENT_H
#include <stddef.h>
#include <stdint.h>
#ifdef __cplusplus
extern "C" {
#endif

// Single-input, 32-bit element maps only. Zero is never a valid handle.
// Create into a zeroed handle. Upload before use. Release once per creation.
// All calls are synchronous. Copies of a released handle become invalid.
typedef uint64_t kr_metal_handle;
int kr_metal_create(uint32_t count, kr_metal_handle *out, char *error, size_t capacity);
int kr_metal_upload(kr_metal_handle handle, const void *input, uint32_t count,
                    char *error, size_t capacity);
int kr_metal_maps(kr_metal_handle handle, const char *const *sources, size_t stages,
                  char *error, size_t capacity);
int kr_metal_download(kr_metal_handle handle, void *output, uint32_t count,
                      char *error, size_t capacity);
int kr_metal_release(kr_metal_handle handle, char *error, size_t capacity);

#ifdef __cplusplus
}
#endif
#endif
