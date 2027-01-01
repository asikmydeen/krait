#include <assert.h>
#include "../../runtime/compute_resident.h"
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#ifdef SAANRU_COMPUTE_METAL_TEST
#import "../../runtime/metal/saanru_metal.m"
#else
#include "../../runtime/compute.h"
#endif

#define PRELUDE "#include <metal_stdlib>\nusing namespace metal;\n"
#define MAP PRELUDE "kernel void saanru_compute_map(device const uint *x [[buffer(0)]]," \
    "device uint *y [[buffer(1)]], constant uint &n [[buffer(2)]]," \
    "uint i [[thread_position_in_grid]]) { y[i] = x[i]*2u + n + "

static void check(uint32_t n, unsigned add) {
    char source[512], error[512];
    snprintf(source, sizeof source, MAP "%uu; }", add);
    uint32_t *data = malloc((n + 2) * sizeof *data);
    assert(data);
    for (uint32_t i = 0; i <= n+1; ++i) data[i] = i * 2654435761u;
    if (saanru_compute_metal(source, data+1, data+1, n, error, sizeof error)) {
        fprintf(stderr, "%s\n", error);
        abort();
    }
    assert(!*error && !data[0] && data[n+1] == (n+1)*2654435761u);
    for (uint32_t i = 1; i <= n; ++i)
        assert(data[i] == i*2654435761u*2u + n + add);
    free(data);
}

static void *worker(void *arg) {
    unsigned id = (unsigned)(uintptr_t)arg;
    for (unsigned j = 0; j < 8; ++j)
        check(257 + id, (id + j*3) % 20);
    return NULL;
}

static void checkResident(void) {
    enum { N = 257 };
    uint32_t input[N], result[N];
    for (unsigned i = 0; i < N; ++i) input[i] = i * 2654435761u;
    const char *chain[] = {MAP "1u; }", MAP "3u; }"};
    const char *broken[] = {chain[0], chain[1], "bad source"};
    char error[256];
    saanru_compute_metal_handle h = 0;
    assert(saanru_compute_metal_create(0, &h, error, sizeof error) && !h);
#ifdef SAANRU_COMPUTE_METAL_TEST
#ifdef SAANRU_COMPUTE_RESIDENT_LIMIT
    assert(SAANRU_COMPUTE_RESIDENT_LIMIT == N);
    assert(saanru_compute_metal_create(N+1, &h, error, sizeof error) && !h);
    assert(strstr(error, "SAANRU_COMPUTE_RESIDENT_LIMIT"));
#endif
    for (failBuffer = 1; failBuffer <= 2; ++failBuffer)
        assert(saanru_compute_metal_create(N, &h, error, sizeof error) && !h && !resident.count);
    failBuffer = 0;
#endif
    assert(!saanru_compute_metal_create(N, &h, error, sizeof error) && h && !*error);
    saanru_compute_metal_handle stale = h;
    assert(saanru_compute_metal_create(N, &h, NULL, 0) && h == stale);
    assert(saanru_compute_metal_download(h, result, N, NULL, 0));
    assert(saanru_compute_metal_maps(h, chain, 2, NULL, 0));
    assert(saanru_compute_metal_upload(h, input, N-1, NULL, 0));
    assert(!saanru_compute_metal_upload(h, input, N, NULL, 0));
#ifdef SAANRU_COMPUTE_METAL_TEST
    id<MTLBuffer> original = resident[@(h)][@"current"];
    id<MTLBuffer> other = resident[@(h)][@"scratch"];
    failBuffer = 1;
#endif
    assert(saanru_compute_metal_maps(h, NULL, 1, NULL, 0));
    assert(saanru_compute_metal_maps(h, chain, 0, NULL, 0));
    assert(saanru_compute_metal_maps(h, broken, 3, error, sizeof error) && *error);
    assert(!saanru_compute_metal_maps(h, chain, 2, error, sizeof error) && !*error);
    assert(!saanru_compute_metal_maps(h, chain, 1, NULL, 0));
    assert(saanru_compute_metal_download(h, result, N-1, NULL, 0));
    assert(!saanru_compute_metal_download(h, result, N, NULL, 0));
    for (unsigned i = 0; i < N; ++i)
        assert(result[i] == ((input[i]*2u + N + 1)*2u + N + 3)*2u + N + 1);
#ifdef SAANRU_COMPUTE_METAL_TEST
    assert(resident[@(h)][@"current"] == other && resident[@(h)][@"scratch"] == original);
    failBuffer = 0;
#endif
    assert(!saanru_compute_metal_upload(h, input, N, NULL, 0));
    assert(!saanru_compute_metal_download(h, result, N, NULL, 0));
    assert(!memcmp(input, result, sizeof input));
    assert(!saanru_compute_metal_release(h, NULL, 0));
    h = 0;
    assert(!saanru_compute_metal_create(N, &h, NULL, 0) && h != stale);
    assert(saanru_compute_metal_release(stale, NULL, 0));
    assert(saanru_compute_metal_upload(stale, input, N, NULL, 0));
    assert(saanru_compute_metal_maps(stale, chain, 1, NULL, 0));
    assert(saanru_compute_metal_download(stale, result, N, NULL, 0));
    assert(!saanru_compute_metal_release(h, NULL, 0));
#ifdef SAANRU_COMPUTE_METAL_TEST
    assert(!resident.count);
#endif
}

int main(void) {
    char error[512] = "old";
    uint32_t x = 7, y = 42;
    assert(!saanru_compute_metal(NULL, NULL, NULL, 0, error, sizeof error) && !*error);
    assert(saanru_compute_metal(NULL, &x, &y, 1, NULL, 0));
    if (saanru_compute_metal(MAP "0u; }", &x, &y, 1, error, sizeof error)) {
        fprintf(stderr, "%s\n", error);
        return strstr(error, "no default Metal device") ? 77 : 1;
    }
    assert(y == 15 && x == 7);
    uint32_t sizes[] = {1, 31, 32, 33, 255, 256, 257, 1048576, 1048579};
    for (unsigned i = 0; i < sizeof sizes / sizeof *sizes; ++i) check(sizes[i], 0);
#ifdef SAANRU_COMPUTE_METAL_TEST
    assert(compilations == 1 && liveBytes == 0 && peakBytes == 1048579ull*8);
    for (failBuffer = 1; failBuffer <= 2; ++failBuffer) {
        assert(saanru_compute_metal(MAP "0u; }", &x, &y, 1, error, sizeof error));
        assert(strstr(error, "allocation failed") && y == 15 && liveBytes == 0);
    }
    failBuffer = 0;
#endif
    checkResident();
    // Safe math must preserve the two rounding points in this expression.
    const char *fp = PRELUDE
        "kernel void saanru_compute_map(device const float *x [[buffer(0)]],"
        "device float *y [[buffer(1)]], constant uint &n [[buffer(2)]],"
        "uint i [[thread_position_in_grid]]) { if (i<n) y[i]=(x[i]+16777216.0f)-16777216.0f; }";
    float one = 1, rounded = -1;
    assert(!saanru_compute_metal(fp, &one, &rounded, 1, error, sizeof error) && rounded == 0);
    assert(saanru_compute_metal("\xff", &x, &y, 1, error, sizeof error) && strstr(error, "UTF-8"));
    assert(saanru_compute_metal(PRELUDE "kernel void other() {}", &x, &y, 1, error, sizeof error));
    assert(strstr(error, "missing kernel"));
    char tiny[3] = {'a', 'b', 'c'};
    assert(saanru_compute_metal("bad source", &x, &y, 1, tiny, 2));
    assert(tiny[0] && !tiny[1] && tiny[2] == 'c' && y == 15);
    pthread_t threads[12];
    for (uintptr_t i = 0; i < 12; ++i)
        assert(!pthread_create(&threads[i], NULL, worker, (void *)i));
    for (unsigned i = 0; i < 12; ++i) assert(!pthread_join(threads[i], NULL));
#ifdef SAANRU_COMPUTE_METAL_TEST
    assert(liveBytes == 0 && compilations > CacheSize);
    for (unsigned i = 0; i < CacheSize; ++i) assert(keys[i] && pipelines[i]);
#endif
    puts("Metal maps passed");
}
