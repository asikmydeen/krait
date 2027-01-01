/* A sample C header for `saanru bind`. */
#ifndef SAMPLE_H
#define SAMPLE_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

#define SAMPLE_VERSION 3
#define SAMPLE_API extern __attribute__((visibility("default")))

// Numbers and text.
int sample_add(int a, int b);
double sample_scale(double x, float factor);
unsigned long sample_hash(const char *text, size_t len);
void sample_reset(void);
int64_t sample_now(uint32_t flags);
bool sample_ready(const int *values, int n);
const char *sample_name(int id);
int sample_fill(char *out, size_t size);

// A struct whose fields Saanru can have, one with an array, and one that nobody sees.
typedef struct { double lat, lon; } sample_point;
struct sample_big { char name[16]; int n; };
struct sample_ctx;
typedef enum { SAMPLE_OFF, SAMPLE_ON = 7 } sample_mode;
typedef int (*sample_visit)(void *data, int n);
typedef uint16_t sample_port;

SAMPLE_API double sample_length(const sample_point *from, const sample_point *to);
SAMPLE_API void sample_move(sample_point *in, double match), sample_nothing(void);
sample_point sample_middle(const sample_point *a, const sample_point *b);
double sample_sum(const double values[], size_t n);
struct sample_ctx *sample_open(const char *path, sample_mode mode);
int sample_open_into(const char *path, struct sample_ctx **ctx);
int sample_walk(struct sample_ctx *ctx, sample_visit visit, void *data);
int sample_each(int n, bool (*f)(int32_t i, double x));
int sample_size(const struct sample_big *big, sample_port port);
const char *(sample_mode_name)(sample_mode mode);
void sample_close(struct sample_ctx *ctx);

// What has no counterpart.
int sample_log(const char *fmt, ...);
double sample_by_value(sample_point p);
long double sample_long(void);
static inline int sample_inline(int x) { return x + 1; }
#if SAMPLE_VERSION > 3
int sample_new(void);
#endif

#endif
