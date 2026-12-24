/* A sample C header for `krait bind`. */
#ifndef SAMPLE_H
#define SAMPLE_H

#include <stddef.h>
#include <stdint.h>

#define SAMPLE_VERSION 3

// Plain scalar signatures: these are bindable.
int sample_add(int a, int b);
double sample_scale(double x, float factor);
unsigned long sample_hash(const char *text, size_t len);
void sample_reset(void);
int64_t sample_now(uint32_t flags);
bool sample_ready(const int *values, int n);
const char *sample_name(int id);
int sample_fill(char *out, size_t size);

// Not bindable by Krait's current FFI (structs, function pointers, varargs).
struct sample_ctx;
struct sample_ctx *sample_open(const char *path);
int sample_walk(struct sample_ctx *ctx, int (*visit)(void *data, int n));
int sample_log(const char *fmt, ...);
int sample_use_ctx(struct sample_ctx *ctx);

#endif
