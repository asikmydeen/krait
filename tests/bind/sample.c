/* What `use.snru` calls through the declarations that `saanru bind` writes. */
#include "sample.h"
#include <math.h>
#include <stdlib.h>
#include <string.h>

struct sample_ctx { char path[32]; sample_mode mode; };

double sample_length(const sample_point *a, const sample_point *b) { return hypot(a->lat - b->lat, a->lon - b->lon); }
void sample_move(sample_point *in, double match) { in->lat += match; in->lon -= match; }
sample_point sample_middle(const sample_point *a, const sample_point *b) {
    return (sample_point){ (a->lat + b->lat) / 2, (a->lon + b->lon) / 2 };
}
double sample_sum(const double values[], size_t n) {
    double sum = 0;
    for (size_t i = 0; i < n; i++) sum += values[i];
    return sum;
}
struct sample_ctx *sample_open(const char *path, sample_mode mode) {
    struct sample_ctx *c = calloc(1, sizeof *c);
    strncpy(c->path, path, sizeof c->path - 1);
    c->mode = mode;
    return c;
}
int sample_open_into(const char *path, struct sample_ctx **ctx) { return *ctx = sample_open(path, SAMPLE_ON), 0; }
int sample_walk(struct sample_ctx *ctx, sample_visit visit, void *data) {
    int sum = 0;
    for (const char *p = ctx->path; *p; p++) sum += visit(data, *p);
    return sum;
}
int sample_each(int n, bool (*f)(int32_t, double)) {
    int i = 0;
    while (i < n && f(i, i / 4.0)) i++;
    return i;
}
int sample_size(const struct sample_big *big, sample_port port) { return big ? big->n : port; }
const char *(sample_mode_name)(sample_mode mode) { return mode == SAMPLE_ON ? "on" : "off"; }
void sample_close(struct sample_ctx *ctx) { free(ctx); }
