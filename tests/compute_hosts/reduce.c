#include "krait_compute.h"
#include <assert.h>
#include <string.h>

int main(int argc, char **argv) {
    assert(argc == 2);
    int sum = !strcmp(argv[1], "sum");
    uint32_t src[] = {0x12345678, UINT32_MAX}, wrong[2];
    uint64_t dst[] = {42, 42};
    char err[128];
    assert(kr_map_into(src, 2, wrong, 2, err, sizeof err) && *err);
    size_t bytes = kr_output_bytes(2);
    assert(bytes == (sum ? 8 : 16));
    assert(kr_compute(src, 2, dst, bytes - 1, err, sizeof err) && *err);
    assert(!kr_compute(src, 2, dst, bytes, err, sizeof err));
    assert(dst[0] == (sum ? 72421 : 7396));
    assert(dst[1] == (sum ? 42 : 72421));
    assert(kr_output_bytes(0) == (sum ? 8 : 0));
    assert(!kr_compute(NULL, 0, dst, sizeof dst, err, sizeof err));
    assert(dst[0] == (sum ? 0 : 7396));
    kr_shutdown();
}
