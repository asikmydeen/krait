// Embedded in programs built with --parallel, after pool.c and fork.c.
// A group of independent tasks starts on the calling thread. The pool is only
// asked for help once a finished task shows that the ones after it are worth
// it, so a small call costs little more than a serial one.
enum { KRAIT_SERIAL = 1 << 20 };
typedef void (*krait_job)(kr_scope *, int, void *);
typedef struct {
    int depth, n;
    const krait_job *run;
    void *const *arg;
} krait_group;

// About 50 microseconds, what it takes to bring in another thread.
#if defined(__aarch64__)
static inline uint64_t krait_ticks(void) {
    uint64_t t;
    __asm__ volatile("mrs %0, cntvct_el0" : "=r"(t));
    return t;
}
static uint64_t krait_ticks_unit(void) {
    uint64_t hz;
    __asm__ volatile("mrs %0, cntfrq_el0" : "=r"(hz));
    return hz / 20000 + 1;
}
#else
#include <time.h>
static inline uint64_t krait_ticks(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (uint64_t)t.tv_sec * 1000000000u + (uint64_t)t.tv_nsec;
}
static uint64_t krait_ticks_unit(void) { return 50000; }
#endif

static void krait_group_run(kr_scope *, void *);

static void krait_group_first(kr_scope *s, void *arg) {
    krait_group *g = arg;
    g->run[0](s, g->depth, g->arg[0]);
}

static void krait_group_run(kr_scope *s, void *arg) {
    krait_group *g = arg;
    if (g->n == 1) {
        krait_group_first(s, g);
        return;
    }
    krait_group rest = {g->depth, g->n - 1, g->run + 1, g->arg + 1};
    kr_fork(s, krait_group_first, g, krait_group_run, &rest);
}

// When the first call that is still on its way down began, on this thread.
// 0 once one has returned: what comes next has not run for any time yet.
static _Thread_local uint64_t krait_began;

static void krait_fork(kr_scope *s, int depth, int n, const krait_job *run, void *const *arg) {
    if (s) {
        krait_group g = {depth, n, run, arg};
        krait_group_run(s, &g);
        return;
    }
    if (!krait_began) krait_began = krait_ticks();
    uint64_t began = krait_began;
    for (int i = 0; i < n; ++i) {
        run[i](NULL, depth, arg[i]);
        krait_began = 0;
        if (i + 1 == n) return;
        uint64_t now = krait_ticks();
        uint64_t size = (now - began) / krait_ticks_unit();
        if (size > 2) {
            // Expect the next task to be as large as this one was. Ask for one
            // more thread per 0.4 ms of it, since they compete for the queue,
            // and split into some 16 pieces for each.
            int64_t lanes = krait_thread_count();
            if ((uint64_t)lanes > size / 8 + 1) lanes = (int64_t)(size / 8) + 1;
            int levels = 4;
            while (((int64_t)1 << (levels - 4)) < lanes) ++levels;
            krait_group g = {KRAIT_SPLIT - levels, n - i - 1, run + i + 1, arg + i + 1};
            if (lanes > 1 && kr_fork_join((uint32_t)lanes, krait_group_run, &g) == 0) return;
        }
        // The first task was small. Near the root the others may still be
        // large, so watch them too; elsewhere they are serial.
        krait_began = began = now;
        if (depth > 2) depth = KRAIT_SERIAL;
    }
}
