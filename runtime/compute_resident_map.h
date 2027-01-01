#ifndef SAANRU_RESIDENT_MAP_H
#define SAANRU_RESIDENT_MAP_H
#include "compute_resident.h"
#ifdef __cplusplus
extern "C" {
#endif
// Generated for single-input scalar --backend metal --lib maps.
// Applies the library's checked map 1..256 times in one submission.
int saanru_compute_resident(saanru_compute_metal_handle handle, uint32_t repeats, char *err, size_t cap);
#ifdef __cplusplus
}
#endif
#endif
