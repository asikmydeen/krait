// Embedded after the generated kr_scalar, options and worker pool.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <limits.h>
#include <inttypes.h>

_Static_assert(sizeof(unsigned int) == 4 && sizeof(size_t) >= 8, "requires a 64-bit host");
#if KR_RESIDENT
#include "compute_resident.h"
// Submit repeated applications of this library's checked map as one batch.
int kr_compute_resident(kr_metal_handle handle, uint32_t repeats, char *err, size_t cap) {
    const char *stages[256];
    if (!repeats || repeats > 256) {
        if (err && cap) snprintf(err, cap, "expected 1 to 256 resident stages");
        return 1;
    }
    for (uint32_t i = 0; i < repeats; ++i) stages[i] = kr_source;
    return kr_metal_maps(handle, stages, repeats, err, cap);
}
#endif
#if KR_CUDA
extern int kr_cuda(const void *, void *, uint32_t, char *, size_t);
#endif

typedef struct {
    const uint32_t *in;
    uint32_t *out;
} kr_job;

static void kr_chunk(void *ctx, uint32_t start, uint32_t end) {
    kr_job *j = ctx;
    for (size_t i = start; i < end; ++i) {
#if KR_STRIDE == 2
        j->out[i] = kr_scalar(j->in[2*i], j->in[2*i+1]);
#else
        j->out[i] = kr_scalar(j->in[i]);
#endif
    }
}

#if KR_MIXED
// One pool lane submits the GPU suffix. The remaining lanes process a
// disjoint prefix. The caller joins all lanes before exposing any results.
typedef struct {
    kr_job job;
    uint32_t split, count;
    char *error;
    size_t capacity;
    int status;
} kr_mixed_job;

static void kr_mixed(void *ctx, uint32_t start, uint32_t end) {
    kr_mixed_job *m = ctx;
    for (uint32_t lane = start; lane < end; ++lane) {
        if (!lane) {
            m->status = kr_metal(kr_source, m->job.in + (size_t)m->split * KR_STRIDE, m->job.out + m->split,
                                 m->count - m->split, m->error, m->capacity);
        } else {
            size_t n = m->split;
            kr_chunk(&m->job, (lane - 1) * n / (KR_WORKERS - 1), lane * n / (KR_WORKERS - 1));
        }
    }
}
#endif

// Any inclusive prefix of at most UINT32_MAX unsigned 32-bit terms fits u64.
// Compute local sums, then distribute offsets in logical block order.
enum { KR_BLOCK = 16384 };
typedef struct {
    const uint32_t *map;
    uint64_t *dest, *totals;
    uint32_t count;
} kr_reduce_job;

static void kr_reduce(void *ctx, uint32_t begin, uint32_t end) {
    kr_reduce_job *j = ctx;
    for (uint32_t k = begin; k < end; ++k) {
        size_t start = (size_t)k * KR_BLOCK, stop = start + KR_BLOCK;
        if (stop > j->count) stop = j->count;
        uint64_t t = 0;
        for (size_t i = start; i < stop; ++i) {
            t += j->map[i];
            if (KR_SCAN) j->dest[i] = t;
        }
        j->totals[k] = t;
    }
}

static void kr_offset(void *ctx, uint32_t begin, uint32_t end) {
    kr_reduce_job *j = ctx;
    for (uint32_t k = begin; k < end; ++k) {
        size_t start = (size_t)k * KR_BLOCK, stop = start + KR_BLOCK;
        if (stop > j->count) stop = j->count;
        for (size_t i = start; i < stop; ++i) j->dest[i] += j->totals[k];
    }
}

size_t kr_output_bytes(uint32_t n) {
    return KR_SUM ? 8 : (size_t)n * (KR_SCAN ? 8 : 4);
}

#if KR_FORK_JOIN
typedef struct {
    void (*fn)(void *, uint32_t, uint32_t);
    void *ctx;
    uint32_t begin, end, grain;
} kr_span;

static void kr_split(kr_scope *scope, void *arg) {
    kr_span *span = arg;
    uint32_t n = span->end - span->begin;
    if (n <= span->grain) {
        span->fn(span->ctx, span->begin, span->end);
        return;
    }
    kr_span a = *span, b = *span;
    a.end = b.begin = span->begin + n / 2;
    kr_fork(scope, kr_split, &a, kr_split, &b);
}
#endif

static int kr_launch(uint32_t n, uint32_t grain, void (*fn)(void *,uint32_t,uint32_t), void *ctx) {
    if (KR_SERIAL || n <= grain || KR_WORKERS == 1) {
        fn(ctx, 0, n);
        return 0;
    }
#if KR_FORK_JOIN
    kr_span span = {fn, ctx, 0, n, grain};
    uint32_t lanes = 1 + (n - 1) / grain;
    return kr_fork_join(lanes < KR_WORKERS ? lanes : KR_WORKERS, kr_split, &span);
#else
    return kr_parallel(n, KR_WORKERS, grain, KR_ADAPTIVE, fn, ctx);
#endif
}

#if KR_STRIDE == 2
#define kr_compute kr_compute_zip
#endif

int kr_compute(const uint32_t *in, uint32_t n, void *out, size_t out_bytes, char *err, size_t cap) {
    if (err && cap) err[0] = 0;
    size_t bytes = kr_output_bytes(n);
    const size_t size = (size_t)n * 4;
    if ((n && (!in || (uintptr_t)in % 4)) || (bytes && (!out || (uintptr_t)out % (KR_SUM || KR_SCAN ? 8 : 4))) ||
        out_bytes < bytes || n > KR_LIMIT) {
        if (err && cap) snprintf(err, cap, "invalid buffers or element limit exceeded");
        return 1;
    }
    if (!n) { if (KR_SUM) *(uint64_t *)out = 0; return 0; }
    if (((uintptr_t)out >= (uintptr_t)in && (uintptr_t)out - (uintptr_t)in < size * KR_STRIDE) ||
        ((uintptr_t)in > (uintptr_t)out && (uintptr_t)in - (uintptr_t)out < bytes)) {
        if (err && cap) snprintf(err, cap, "input and output overlap");
        return 1;
    }
    const char *backend = "cpu";
#if KR_METAL && !KR_MIXED
    if (!KR_AUTO || n >= KR_METAL_MIN) {
        if (!kr_metal(kr_source, in, out, n, err, cap)) {
            if (getenv("KRAIT_COMPUTE_REPORT"))
                fprintf(stderr, "{\"map\":\"metal\",\"elements\":%u,\"worker_limit\":%u,\"output_bytes\":%zu,\"cpu_reduction\":false}\n",
                        n, KR_WORKERS, bytes);
            return 0;
        }
        if (!KR_AUTO) return 1;
        backend = "cpu-fallback";
        if (err && cap) err[0] = 0;
    }
#endif
    uint32_t blocks = 1 + (n - 1) / KR_BLOCK;
    uint32_t *map = KR_SUM || KR_SCAN || KR_MIXED ? malloc(size) : out;
    uint64_t *totals = KR_SUM || KR_SCAN ? calloc(blocks, sizeof(uint64_t)) : NULL;
    int rc = 1;
    if (!map || ((KR_SUM || KR_SCAN) && !totals)) {
        if (err && cap) snprintf(err, cap, "allocation failed");
        goto finish;
    }
    kr_job job = {in, map};
    int done = 0;
#if KR_MIXED
    uint32_t prefix = (size_t)n * (100 - KR_GPU_PERCENT) / 100;
    kr_mixed_job m = {job, prefix, n, err, cap, 1};
    if (kr_parallel(KR_WORKERS, KR_WORKERS, 1, 0, kr_mixed, &m) || m.status) goto finish;
    backend = "mixed";
    done = 1;
    if (!KR_SUM && !KR_SCAN) memcpy(out, map, size);
#elif KR_CUDA
    if (kr_cuda(in, map, n, err, cap)) goto finish;
    backend = "cuda";
    done = 1;
#endif
    if (!done) {
        if (KR_SERIAL || n <= KR_GRAIN || KR_WORKERS == 1 || (KR_AUTO && n < KR_CPU_MIN)) {
            backend = "serial";
            kr_chunk(&job, 0, n);
        } else if (kr_launch(n, KR_GRAIN, kr_chunk, &job)) goto finish;
    }
    if (KR_SUM || KR_SCAN) {
        kr_reduce_job j = {map, out, totals, n};
        if (kr_launch(blocks, 1, kr_reduce, &j)) goto finish;
        uint64_t offset = 0;
        for (uint32_t i = 0; i < blocks; ++i) {
            uint64_t v = totals[i];
            totals[i] = offset;
            offset += v;
        }
        if (KR_SUM) *(uint64_t *)out = offset;
        if (KR_SCAN && kr_launch(blocks, 1, kr_offset, &j)) goto finish;
    }
    if (getenv("KRAIT_COMPUTE_REPORT"))
        fprintf(stderr, "{\"map\":\"%s\",\"elements\":%u,\"worker_limit\":%u,\"output_bytes\":%zu,\"cpu_reduction\":%s}\n",
                backend, n, KR_WORKERS, bytes, KR_SCAN || KR_SUM ? "true" : "false");
    rc = 0;
finish:
    if (KR_SUM || KR_SCAN || KR_MIXED) free(map);
    free(totals);
    return rc;
}

#ifndef KR_LIBRARY
#if defined(__unix__) || defined(__APPLE__)
#include <sys/stat.h>
#include <unistd.h>
#endif
int main(void) {
    size_t used = 0, limit = (size_t)KR_LIMIT * 4 * KR_STRIDE, capacity = limit < 65536 ? limit : 65536;
#if defined(__unix__) || defined(__APPLE__)
    // Treat the regular file size as a bounded allocation hint only. The
    // stream may be positioned partway through it or change while we read.
    struct stat info;
    if (fstat(STDIN_FILENO, &info) == 0 && S_ISREG(info.st_mode) &&
        info.st_size > 0 && (uintmax_t)info.st_size <= limit &&
        info.st_size <= 64 * 1024 * 1024)
        capacity = (size_t)info.st_size;
#endif
    unsigned char *input = malloc(capacity);
    void *out = NULL;
    int status = 2;
    if (!input) return 2;
    for (;;) {
        if (used == capacity) {
            // Avoid doubling the allocation when the last read exactly filled it.
            int next = fgetc(stdin);
            if (next == EOF) break;
            if (capacity == limit) { fprintf(stderr, "element limit exceeded\n"); goto finish; }
            capacity = capacity > limit / 2 ? limit : capacity * 2;
            void *p = realloc(input, capacity);
            if (!p) goto finish;
            input = p;
            input[used++] = (unsigned char)next;
            continue;
        }
        size_t got = fread(input + used, 1, capacity - used, stdin);
        if (!got) break;
        used += got;
    }
    if (ferror(stdin) || used % (4 * KR_STRIDE)) { fprintf(stderr, "expected whole native u32 values\n"); goto finish; }
    uint32_t n = (uint32_t)(used / (4 * KR_STRIDE));
    size_t bytes = kr_output_bytes(n);
#if KR_SERIAL && KR_STRIDE == 1 && !KR_SUM && !KR_SCAN
    // Only the CLI owns both sides. Each scalar reads its own lane before
    // writing it. Keep the public library's disjoint-buffer contract intact.
    kr_job job = {(uint32_t *)input, (uint32_t *)input};
    kr_chunk(&job, 0, n);
    out = input;
    input = NULL;
    if (n && getenv("KRAIT_COMPUTE_REPORT"))
        fprintf(stderr, "{\"map\":\"serial\",\"elements\":%u,\"worker_limit\":%u,\"output_bytes\":%zu,\"cpu_reduction\":false}\n",
                n, KR_WORKERS, bytes);
#else
    out = malloc(bytes ? bytes : 1);
    if (!out) goto finish;
    char error[1024] = {0};
    if (kr_compute((uint32_t *)input, n, out, bytes, error, sizeof error)) {
        fprintf(stderr, "%s\n", *error ? error : "compute failed");
        goto finish;
    }
#endif
    if (fwrite(out, 1, bytes, stdout) == bytes && !fflush(stdout)) status = 0;
finish:
    kr_shutdown();
    free(input);
    free(out);
    return status;
}
#endif
