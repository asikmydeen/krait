// The host's side: starts a call, and hands it to the GPU if it is not done soon.
#include <pthread.h>
#include <time.h>
#include <sys/mman.h>
#ifdef __APPLE__
int saanru_gpu_metal(const char *source, void *const *memory, const size_t *bytes, const void *sizes, size_t size, uint32_t lanes, char *error, size_t room);
#endif

enum { SAANRU_GPU_MEMORIES = 9, SAANRU_GPU_HOST_STACK = 1 << 14, SAANRU_GPU_HEAP_FIRST = 1 << 24 };
static pthread_mutex_t saanru_gpu_lock = PTHREAD_MUTEX_INITIALIZER;
static void *saanru_gpu_memory[SAANRU_GPU_MEMORIES];
static size_t saanru_gpu_bytes[SAANRU_GPU_MEMORIES];
static saanru_gpu_sizes saanru_gpu_size;
static saanru_gpu_u saanru_gpu_host_stack[SAANRU_GPU_HOST_STACK + 2 * SAANRU_GPU_FRAME];
// What SAANRU_GPU says: 0 the default, 1 never, 2 only here, 3 only the GPU.
static int saanru_gpu_mode = -1, saanru_gpu_report;

static saanru_gpu_u saanru_gpu_setting(const char *name, saanru_gpu_u normal, saanru_gpu_u least, saanru_gpu_u most) {
    const char *text = getenv(name);
    unsigned long n = text ? strtoul(text, NULL, 10) : 0;
    return !text || !n ? normal : n < least ? least : n > most ? most : (saanru_gpu_u)n;
}

static int saanru_gpu_setup(void) {
    const char *mode = getenv("SAANRU_GPU");
    saanru_gpu_report = getenv("SAANRU_GPU_REPORT") != NULL;
    saanru_gpu_mode = !mode ? 0 : !strcmp(mode, "off") ? 1 : !strcmp(mode, "host") ? 2 : !strcmp(mode, "metal") ? 3 : 0;
    if (saanru_gpu_mode == 1) return 0;
    saanru_gpu_u lanes = saanru_gpu_setting("SAANRU_GPU_LANES", saanru_gpu_mode == 2 ? 64 : 16384, 1, 1u << 20);
    // A lane that finds no free record keeps its work and goes on.
    saanru_gpu_u records = saanru_gpu_setting("SAANRU_GPU_RECORDS", 1u << 19, 16, 1u << 24);
    while (records & (records - 1)) records &= records - 1;
    saanru_gpu_u stack = saanru_gpu_setting("SAANRU_GPU_STACK", 16 * SAANRU_GPU_FRAME > 1024 ? 16 * SAANRU_GPU_FRAME : 1024, 1, 1u << 16);
    if (stack < 4 * SAANRU_GPU_FRAME) stack = 4 * SAANRU_GPU_FRAME;
    size_t heap = SAANRU_GPU_USES_HEAP ? (size_t)saanru_gpu_setting("SAANRU_GPU_HEAP_MB", 512, 1, 8192) << 18 : 1024;
    saanru_gpu_size = (saanru_gpu_sizes){lanes, saanru_gpu_setting("SAANRU_GPU_BUDGET", 1u << 15, 2, 1u << 30), lanes / 4, records - 1, (saanru_gpu_u)heap, stack, 1};
    size_t words[SAANRU_GPU_MEMORIES] = {SAANRU_GPU_COUNTERS, records, records, (size_t)records * (SAANRU_GPU_FRAME + 4), records,
                                 (size_t)lanes * (stack + 2 * SAANRU_GPU_FRAME), heap, (size_t)lanes * SAANRU_GPU_SPARE, 256};
    for (int i = 0; i < SAANRU_GPU_MEMORIES; ++i) {
        saanru_gpu_bytes[i] = (words[i] * 4 + 16383) / 16384 * 16384;
        // Pages that nothing touches cost nothing.
        saanru_gpu_memory[i] = mmap(NULL, saanru_gpu_bytes[i], PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
        if (saanru_gpu_memory[i] == MAP_FAILED) return saanru_gpu_mode = 1, 0;
    }
    saanru_gpu_atomic *ctl = saanru_gpu_memory[0];
    saanru_gpu_store(&ctl[SAANRU_GPU_ALIMIT], records);
    saanru_gpu_store(&ctl[SAANRU_GPU_FTAIL], records);
    return 1;
}

static saanru_gpu_cx saanru_gpu_context(void) {
    void *const *m = saanru_gpu_memory;
    return (saanru_gpu_cx){m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], saanru_gpu_size, 0, 0, 0, 0};
}

static double saanru_gpu_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec * 1e3 + (double)t.tv_nsec / 1e6;
}

// Whether every lane with work waits for free records, which nobody will free:
// no task is left, or no lane to take it.
static int saanru_gpu_stuck(const saanru_gpu_atomic *ctl) {
    saanru_gpu_u asleep = saanru_gpu_load(&ctl[SAANRU_GPU_ASLEEP]);
    return asleep && saanru_gpu_load(&ctl[SAANRU_GPU_STILL_STUCK]) == asleep &&
           (asleep == saanru_gpu_size.lanes || saanru_gpu_load(&ctl[SAANRU_GPU_QHEAD]) == saanru_gpu_load(&ctl[SAANRU_GPU_QLIMIT])) && !saanru_gpu_load(&ctl[SAANRU_GPU_DONE]);
}

typedef struct { const uint32_t *data; int64_t len; size_t arg; } saanru_gpu_import;

static int saanru_gpu_try(saanru_gpu_u fn, const char *name, uint32_t *in, uint32_t *out, int n,
                  const saanru_gpu_import *inputs, size_t count) {
    // Reserve the prefix before any task starts. Rebuild it on heap growth.
    saanru_gpu_u used = 0;
    for (size_t i = 0; i < count; ++i) {
        saanru_gpu_import b = inputs[i];
        if (b.len < 0 || (b.len && !b.data)) return 0;
        if ((uint64_t)b.len > saanru_gpu_size.heap_words - used) return -1;
        in[b.arg] = used;
        in[b.arg + 1] = (saanru_gpu_u)b.len;
        if (b.len) memcpy((saanru_gpu_u *)saanru_gpu_memory[6] + used, b.data, (size_t)b.len * 4);
        used += (saanru_gpu_u)b.len;
    }
    double began = saanru_gpu_report ? saanru_gpu_now() : 0;
    saanru_gpu_atomic *ctl = saanru_gpu_memory[0];
    saanru_gpu_cx context = saanru_gpu_context(), *c = &context;
    char error[512] = "";
    const char *where = "host";
    // The first task, as if a lane had left it.
    saanru_gpu_store(&ctl[SAANRU_GPU_QHEAD], saanru_gpu_load(&ctl[SAANRU_GPU_QTAIL]));
    saanru_gpu_store(&ctl[SAANRU_GPU_STOP], 0);
    saanru_gpu_store(&ctl[SAANRU_GPU_DONE], 0);
    saanru_gpu_store(&ctl[SAANRU_GPU_HEAP], used);
    saanru_gpu_store(&ctl[SAANRU_GPU_BEFORE], 0);
    saanru_gpu_store(&ctl[SAANRU_GPU_EPOCHS], 0);
    saanru_gpu_u place = 0, root = saanru_gpu_reserve(c, 1, &place) ? saanru_gpu_record(c, place) : 0;
    saanru_gpu_u *r = SAANRU_GPU_REC(root);
    r[0] = SAANRU_GPU_FNS + fn;
    r[1] = SAANRU_GPU_ROOT;
    r[2] = r[3] = 0;
    for (saanru_gpu_u i = 0; i < saanru_gpu_args[fn]; ++i) r[4 + i] = in[i];
    saanru_gpu_ready(c, root);
    saanru_gpu_turn(ctl, 1);
    int host = 1;
    if (saanru_gpu_mode != 3) {
        // One lane with a stack of its own, for about a third of a millisecond.
        c->stack = saanru_gpu_host_stack;
        c->z.lanes = 1;
        c->z.stack_words = SAANRU_GPU_HOST_STACK;
        c->z.hungry = 1;
        c->z.sleeps = 0;
        if (saanru_gpu_mode == 0) c->z.budget = saanru_gpu_setting("SAANRU_GPU_FIRST", 1u << 15, 2, 1u << 30);
        saanru_gpu_store(&ctl[SAANRU_GPU_PATIENCE], 0xffffffffu);
        saanru_gpu_lane(c);
        saanru_gpu_store(&ctl[SAANRU_GPU_PATIENCE], 16);
        saanru_gpu_turn(ctl, 1);
        // Its space for values now belongs to the first lane.
        saanru_gpu_u *keep = saanru_gpu_memory[7], end = keep[1];
        keep[1] = 0;
        keep[saanru_gpu_size.lanes] = end;
    }
    if (saanru_gpu_mode == 2) {
        *c = saanru_gpu_context();
        while (!saanru_gpu_load(&ctl[SAANRU_GPU_DONE]) && !saanru_gpu_load(&ctl[SAANRU_GPU_STOP]) &&
               (saanru_gpu_load(&ctl[SAANRU_GPU_QHEAD]) != saanru_gpu_load(&ctl[SAANRU_GPU_QLIMIT]) || saanru_gpu_load(&ctl[SAANRU_GPU_ASLEEP]))) {
            for (c->lane = 0; c->lane < saanru_gpu_size.lanes; ++c->lane) saanru_gpu_lane(c);
            saanru_gpu_turn(ctl, saanru_gpu_size.lanes);
            if (saanru_gpu_stuck(ctl)) saanru_gpu_store(&ctl[SAANRU_GPU_STOP], SAANRU_GPU_CONTEXT_RECORDS);
        }
    }
#ifdef __APPLE__
    if (saanru_gpu_mode != 2 && !saanru_gpu_load(&ctl[SAANRU_GPU_DONE]) && !saanru_gpu_load(&ctl[SAANRU_GPU_STOP])) {
        where = "GPU";
        host = 0;
        saanru_gpu_metal(saanru_gpu_metal_source, saanru_gpu_memory, saanru_gpu_bytes, &saanru_gpu_size, sizeof saanru_gpu_size, saanru_gpu_size.lanes, error, sizeof error);
    }
#endif
    saanru_gpu_u stop = saanru_gpu_load(&ctl[SAANRU_GPU_STOP]);
    int done = saanru_gpu_load(&ctl[SAANRU_GPU_DONE]) == 1 && !stop && !error[0];
    if (done) memcpy(out, saanru_gpu_memory[8], (size_t)n * 4);
    if (saanru_gpu_report)
        fprintf(stderr, "gpu: %s: %s%s, %.2f ms, %u epochs, %u MB of values\n", name, done ? "done by the " : "left to the normal version: ",
                done ? where : error[0] ? error : stop == SAANRU_GPU_FLOAT ? "needs CPU floating point" : stop == SAANRU_GPU_TRAP ? "it stops with an error" : stop == SAANRU_GPU_CONTEXT_RECORDS ? "too many tasks at once" : stop == SAANRU_GPU_MEMORY ? "out of memory for values" : "not finished",
                saanru_gpu_now() - began, saanru_gpu_load(&ctl[SAANRU_GPU_EPOCHS]), saanru_gpu_load(&ctl[SAANRU_GPU_HEAP]) >> 18);
    if (!done) {
        // Records are lost: start over with all of them.
        memset(saanru_gpu_memory[2], 0, saanru_gpu_bytes[2]);
        for (int i = 0; i < SAANRU_GPU_COUNTERS; ++i) saanru_gpu_store(&ctl[i], 0);
        saanru_gpu_store(&ctl[SAANRU_GPU_ALIMIT], saanru_gpu_size.mask + 1);
        saanru_gpu_store(&ctl[SAANRU_GPU_FTAIL], saanru_gpu_size.mask + 1);
    }
    // Lanes keep their space for values, and after an error also their tasks.
    if (SAANRU_GPU_USES_HEAP || !done) {
        saanru_gpu_u *keep = saanru_gpu_memory[7];
        if (host && done && saanru_gpu_mode != 2) keep[0] = keep[1] = keep[saanru_gpu_size.lanes] = 0;
        else memset(keep, 0, saanru_gpu_bytes[7]);
    }
    return done ? 1 : stop == SAANRU_GPU_MEMORY ? -1 : 0;
}

// 1 when `out` has the result. Otherwise the caller computes it itself.
static int saanru_gpu_call(saanru_gpu_u fn, const char *name, uint32_t *in, uint32_t *out, int n,
                   const saanru_gpu_import *inputs, size_t count) {
    if (pthread_mutex_trylock(&saanru_gpu_lock)) return 0;
    int done = 0;
    if (saanru_gpu_mode != 1 && (saanru_gpu_mode >= 0 || saanru_gpu_setup())) {
        // The device wires all memory it may use, which takes time. So the
        // space for values starts small.
        static size_t most;
        if (!most) {
            most = saanru_gpu_bytes[6];
            if (most > SAANRU_GPU_HEAP_FIRST * 4) saanru_gpu_bytes[6] = SAANRU_GPU_HEAP_FIRST * 4;
        }
        for (;;) {
            saanru_gpu_size.heap_words = (saanru_gpu_u)(saanru_gpu_bytes[6] / 4);
            done = saanru_gpu_try(fn, name, in, out, n, inputs, count);
            if (done >= 0 || saanru_gpu_bytes[6] == most) break;
            saanru_gpu_bytes[6] = saanru_gpu_bytes[6] * 4 < most ? saanru_gpu_bytes[6] * 4 : most;
        }
    }
    pthread_mutex_unlock(&saanru_gpu_lock);
    return done > 0;
}
