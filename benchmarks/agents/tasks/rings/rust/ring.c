#include "ring.h"
#include <stdlib.h>
typedef struct { int64_t cap, n, at; int64_t *x; } R;
static R *rings[4096];
static int64_t made, live;
static R *get(int64_t h) { return h > 0 && h <= made ? rings[h - 1] : 0; }
int64_t ring_new(int64_t capacity) {
    if (capacity < 1 || made == 4096) return 0;
    R *r = calloc(1, sizeof *r);
    r->cap = capacity;
    r->x = calloc((size_t)capacity, sizeof *r->x);
    rings[made++] = r;
    live++;
    return made;
}
int32_t ring_push(int64_t ring, int64_t x) {
    R *r = get(ring);
    if (!r) return -1;
    int full = r->n == r->cap;
    r->x[r->at] = x;
    r->at = (r->at + 1) % r->cap;
    if (!full) r->n++;
    return full;
}
int32_t ring_sum(int64_t ring, int64_t *out) {
    R *r = get(ring);
    if (!r) return -1;
    int64_t t = 0;
    for (int64_t i = 0; i < r->n; i++) t += r->x[i];
    *out = t;
    return 0;
}
void ring_free(int64_t ring) {
    R *r = get(ring);
    if (!r) return;
    free(r->x);
    free(r);
    rings[ring - 1] = 0;
    live--;
}
int64_t ring_live(void) { return live; }
uint32_t ring_tag(const char *name) {
    uint32_t h = 2166136261u;
    while (*name) h = (h ^ (unsigned char)*name++) * 16777619u;
    return h;
}
