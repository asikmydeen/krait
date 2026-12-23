#include <pthread.h>
#include <stdio.h>
#include <string.h>
#include "spans.h"

static void* work(void* arg) {
    uint8_t in[256], out[256];
    long bad = 0;
    int seed = *(int*)arg;
    for (int i = 0; i < 256; i++) in[i] = (uint8_t)(i * seed);
    for (int r = 0; r < 20000; r++) {
        /* Every third call fails; the errors belong to the thread. */
        int64_t n = spans_copy(in, 256, out, r % 3 ? 256 : 100);
        if (r % 3 ? n != 256 || spans_error() || memcmp(in, out, 256) : !spans_error()) bad++;
        int64_t len;
        uint8_t* e = spans_echo(in, 256, &len);
        if (len != 256 || memcmp(e, in, 256)) bad++;
        spans_free(e);
        if (spans_keeps(in, 256) != 9 || in[0] != 0) bad++;
    }
    return (void*)bad;
}

static void show(const char* what) { printf("%s: %s\n", what, spans_error() ? spans_error() : "ok"); }

int main(void) {
    uint8_t text[] = "a\0b";
    double xs[] = {1.5, -2};
    int32_t is[] = {1, 2, 3};
    int8_t ends[] = {-128, 5, 127};
    int64_t n;
    printf("%lld %lld %lld\n", (long long)spans_total(text, 3), (long long)spans_total(NULL, 0), (long long)spans_ends(ends, 3, 3));
    spans_scale(xs, 2, 4);
    printf("%g %g\n", xs[0], xs[1]);
    int64_t* sq = spans_squares(5, &n);
    printf("%lld %lld\n", (long long)n, (long long)sq[4]);
    spans_free(sq);
    spans_replaces(is, 3, 3);
    printf("%d %d\n", is[0], is[2]);
    spans_replaces(is, 3, 4), show("replaced");
    spans_total(NULL, 3), show("null");
    spans_total(text, -1), show("negative");
    spans_scale((double*)(void*)((char*)xs + 1), 1, 1), show("unaligned");
    spans_total(text, 3), show("after");
    pthread_t t[4];
    int seeds[] = {1, 2, 3, 4};
    long bad = 0;
    for (int i = 0; i < 4; i++) pthread_create(&t[i], NULL, work, &seeds[i]);
    for (int i = 0; i < 4; i++) { void* r; pthread_join(t[i], &r); bad += (long)r; }
    printf("wrong results in threads: %ld\n", bad);
    return 0;
}
