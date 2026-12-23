#include "krait_compute.h"
#include <assert.h>
#include <string.h>

int main(void) {
    uint32_t in[] = {0, 0x12345678, UINT32_MAX, 0x100, 0};
    uint32_t out[5] = {0, 0, 0, 0, 42};
    char err[128];
    assert(!kr_map_into(NULL, 0, NULL, 0, err, sizeof err));
    assert(kr_map_into(in, (size_t)UINT32_MAX + 1, out, 5, err, sizeof err));
    assert(kr_map_into(in, 4, out, 3, err, sizeof err) && *err);
    assert(kr_compute(in, 4, out, 15, err, sizeof err) && *err);
    assert(kr_compute(in, 4, in + 1, 16, err, sizeof err) && strstr(err, "overlap"));
    assert(kr_map_into(in, 5, out, 5, err, sizeof err) && *err);
    assert(!kr_map_into(in, 4, out, 5, err, sizeof err) && !*err);
    assert(out[0] == 0 && out[1] == 7396 && out[2] == 65025 && out[3] == 1 && out[4] == 42);
    kr_shutdown();
}
