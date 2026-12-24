// The host's side: starts a call, and hands it to the GPU if it is not done soon.
#include <pthread.h>
#include <time.h>
#include <sys/mman.h>
#ifdef __APPLE__
int kg_metal(const char *source, void *const *memory, const size_t *bytes, const void *sizes, size_t size, uint32_t lanes, char *error, size_t room);
#endif

enum { KG_MEMORIES = 9, KG_HOST_STACK = 1 << 14, KG_HEAP_FIRST = 1 << 24 };
static pthread_mutex_t kg_lock = PTHREAD_MUTEX_INITIALIZER;
static void *kg_memory[KG_MEMORIES];
static size_t kg_bytes[KG_MEMORIES];
static kg_sizes kg_size;
static kg_u kg_host_stack[KG_HOST_STACK + 2 * KG_FRAME];
// What KRAIT_GPU says: 0 the default, 1 never, 2 only here, 3 only the GPU.
static int kg_mode = -1, kg_report;

static kg_u kg_setting(const char *name, kg_u normal, kg_u least, kg_u most) {
    const char *text = getenv(name);
    unsigned long n = text ? strtoul(text, NULL, 10) : 0;
    return !text || !n ? normal : n < least ? least : n > most ? most : (kg_u)n;
}

static int kg_setup(void) {
    const char *mode = getenv("KRAIT_GPU");
    kg_report = getenv("KRAIT_GPU_REPORT") != NULL;
    kg_mode = !mode ? 0 : !strcmp(mode, "off") ? 1 : !strcmp(mode, "host") ? 2 : !strcmp(mode, "metal") ? 3 : 0;
    if (kg_mode == 1) return 0;
    kg_u lanes = kg_setting("KRAIT_GPU_LANES", kg_mode == 2 ? 64 : 16384, 1, 1u << 20);
    // A lane that finds no free record keeps its work and goes on.
    kg_u records = kg_setting("KRAIT_GPU_RECORDS", 1u << 19, 16, 1u << 24);
    while (records & (records - 1)) records &= records - 1;
    kg_u stack = kg_setting("KRAIT_GPU_STACK", 16 * KG_FRAME > 1024 ? 16 * KG_FRAME : 1024, 1, 1u << 16);
    if (stack < 4 * KG_FRAME) stack = 4 * KG_FRAME;
    size_t heap = KG_USES_HEAP ? (size_t)kg_setting("KRAIT_GPU_HEAP_MB", 512, 1, 8192) << 18 : 1024;
    kg_size = (kg_sizes){lanes, kg_setting("KRAIT_GPU_BUDGET", 1u << 15, 2, 1u << 30), lanes / 4, records - 1, (kg_u)heap, stack, 1};
    size_t words[KG_MEMORIES] = {KG_COUNTERS, records, records, (size_t)records * (KG_FRAME + 4), records,
                                 (size_t)lanes * (stack + 2 * KG_FRAME), heap, (size_t)lanes * KG_SPARE, 256};
    for (int i = 0; i < KG_MEMORIES; ++i) {
        kg_bytes[i] = (words[i] * 4 + 16383) / 16384 * 16384;
        // Pages that nothing touches cost nothing.
        kg_memory[i] = mmap(NULL, kg_bytes[i], PROT_READ | PROT_WRITE, MAP_PRIVATE | MAP_ANON, -1, 0);
        if (kg_memory[i] == MAP_FAILED) return kg_mode = 1, 0;
    }
    kg_atomic *ctl = kg_memory[0];
    kg_store(&ctl[KG_ALIMIT], records);
    kg_store(&ctl[KG_FTAIL], records);
    return 1;
}

static kg_cx kg_context(void) {
    void *const *m = kg_memory;
    return (kg_cx){m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8], kg_size, 0, 0, 0, 0};
}

static double kg_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec * 1e3 + (double)t.tv_nsec / 1e6;
}

// Whether every lane with work waits for free records, which nobody will free:
// no task is left, or no lane to take it.
static int kg_stuck(const kg_atomic *ctl) {
    kg_u asleep = kg_load(&ctl[KG_ASLEEP]);
    return asleep && kg_load(&ctl[KG_STILL_STUCK]) == asleep &&
           (asleep == kg_size.lanes || kg_load(&ctl[KG_QHEAD]) == kg_load(&ctl[KG_QLIMIT])) && !kg_load(&ctl[KG_DONE]);
}

typedef struct { const uint32_t *data; int64_t len; size_t arg; } kg_import;

static int kg_try(kg_u fn, const char *name, uint32_t *in, uint32_t *out, int n,
                  const kg_import *inputs, size_t count) {
    // Reserve the prefix before any task starts. Rebuild it on heap growth.
    kg_u used = 0;
    for (size_t i = 0; i < count; ++i) {
        kg_import b = inputs[i];
        if (b.len < 0 || (b.len && !b.data)) return 0;
        if ((uint64_t)b.len > kg_size.heap_words - used) return -1;
        in[b.arg] = used;
        in[b.arg + 1] = (kg_u)b.len;
        if (b.len) memcpy((kg_u *)kg_memory[6] + used, b.data, (size_t)b.len * 4);
        used += (kg_u)b.len;
    }
    double began = kg_report ? kg_now() : 0;
    kg_atomic *ctl = kg_memory[0];
    kg_cx context = kg_context(), *c = &context;
    char error[512] = "";
    const char *where = "host";
    // The first task, as if a lane had left it.
    kg_store(&ctl[KG_QHEAD], kg_load(&ctl[KG_QTAIL]));
    kg_store(&ctl[KG_STOP], 0);
    kg_store(&ctl[KG_DONE], 0);
    kg_store(&ctl[KG_HEAP], used);
    kg_store(&ctl[KG_BEFORE], 0);
    kg_store(&ctl[KG_EPOCHS], 0);
    kg_u place = 0, root = kg_reserve(c, 1, &place) ? kg_record(c, place) : 0;
    kg_u *r = KG_REC(root);
    r[0] = KG_FNS + fn;
    r[1] = KG_ROOT;
    r[2] = r[3] = 0;
    for (kg_u i = 0; i < kg_args[fn]; ++i) r[4 + i] = in[i];
    kg_ready(c, root);
    kg_turn(ctl, 1);
    int host = 1;
    if (kg_mode != 3) {
        // One lane with a stack of its own, for about a third of a millisecond.
        c->stack = kg_host_stack;
        c->z.lanes = 1;
        c->z.stack_words = KG_HOST_STACK;
        c->z.hungry = 1;
        c->z.sleeps = 0;
        if (kg_mode == 0) c->z.budget = kg_setting("KRAIT_GPU_FIRST", 1u << 15, 2, 1u << 30);
        kg_store(&ctl[KG_PATIENCE], 0xffffffffu);
        kg_lane(c);
        kg_store(&ctl[KG_PATIENCE], 16);
        kg_turn(ctl, 1);
        // Its space for values now belongs to the first lane.
        kg_u *keep = kg_memory[7], end = keep[1];
        keep[1] = 0;
        keep[kg_size.lanes] = end;
    }
    if (kg_mode == 2) {
        *c = kg_context();
        while (!kg_load(&ctl[KG_DONE]) && !kg_load(&ctl[KG_STOP]) &&
               (kg_load(&ctl[KG_QHEAD]) != kg_load(&ctl[KG_QLIMIT]) || kg_load(&ctl[KG_ASLEEP]))) {
            for (c->lane = 0; c->lane < kg_size.lanes; ++c->lane) kg_lane(c);
            kg_turn(ctl, kg_size.lanes);
            if (kg_stuck(ctl)) kg_store(&ctl[KG_STOP], KG_RECORDS);
        }
    }
#ifdef __APPLE__
    if (kg_mode != 2 && !kg_load(&ctl[KG_DONE]) && !kg_load(&ctl[KG_STOP])) {
        where = "GPU";
        host = 0;
        kg_metal(kg_metal_source, kg_memory, kg_bytes, &kg_size, sizeof kg_size, kg_size.lanes, error, sizeof error);
    }
#endif
    kg_u stop = kg_load(&ctl[KG_STOP]);
    int done = kg_load(&ctl[KG_DONE]) == 1 && !stop && !error[0];
    if (done) memcpy(out, kg_memory[8], (size_t)n * 4);
    if (kg_report)
        fprintf(stderr, "gpu: %s: %s%s, %.2f ms, %u epochs, %u MB of values\n", name, done ? "done by the " : "left to the normal version: ",
                done ? where : error[0] ? error : stop == KG_FLOAT ? "needs CPU floating point" : stop == KG_TRAP ? "it stops with an error" : stop == KG_RECORDS ? "too many tasks at once" : stop == KG_MEMORY ? "out of memory for values" : "not finished",
                kg_now() - began, kg_load(&ctl[KG_EPOCHS]), kg_load(&ctl[KG_HEAP]) >> 18);
    if (!done) {
        // Records are lost: start over with all of them.
        memset(kg_memory[2], 0, kg_bytes[2]);
        for (int i = 0; i < KG_COUNTERS; ++i) kg_store(&ctl[i], 0);
        kg_store(&ctl[KG_ALIMIT], kg_size.mask + 1);
        kg_store(&ctl[KG_FTAIL], kg_size.mask + 1);
    }
    // Lanes keep their space for values, and after an error also their tasks.
    if (KG_USES_HEAP || !done) {
        kg_u *keep = kg_memory[7];
        if (host && done && kg_mode != 2) keep[0] = keep[1] = keep[kg_size.lanes] = 0;
        else memset(keep, 0, kg_bytes[7]);
    }
    return done ? 1 : stop == KG_MEMORY ? -1 : 0;
}

// 1 when `out` has the result. Otherwise the caller computes it itself.
static int kg_call(kg_u fn, const char *name, uint32_t *in, uint32_t *out, int n,
                   const kg_import *inputs, size_t count) {
    if (pthread_mutex_trylock(&kg_lock)) return 0;
    int done = 0;
    if (kg_mode != 1 && (kg_mode >= 0 || kg_setup())) {
        // The device wires all memory it may use, which takes time. So the
        // space for values starts small.
        static size_t most;
        if (!most) {
            most = kg_bytes[6];
            if (most > KG_HEAP_FIRST * 4) kg_bytes[6] = KG_HEAP_FIRST * 4;
        }
        for (;;) {
            kg_size.heap_words = (kg_u)(kg_bytes[6] / 4);
            done = kg_try(fn, name, in, out, n, inputs, count);
            if (done >= 0 || kg_bytes[6] == most) break;
            kg_bytes[6] = kg_bytes[6] * 4 < most ? kg_bytes[6] * 4 : most;
        }
    }
    pthread_mutex_unlock(&kg_lock);
    return done > 0;
}
