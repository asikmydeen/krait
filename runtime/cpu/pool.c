#include <errno.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdint.h>

enum { KR_POOL_LIMIT = 64 };

typedef struct {
    void (*run)(void *, uint32_t, uint32_t);
    void *ctx;
    uint32_t count, parts, lanes;
    int adaptive;
    // Each packed [front, back) interval shrinks monotonically. At most
    // eight ranges per lane, so both endpoints fit in a byte.
    atomic_uint bounds[KR_POOL_LIMIT];
    uint32_t assigned, remaining;
    pthread_cond_t done;
} kr_pool_job;

static struct {
    pthread_mutex_t lock;
    pthread_cond_t ready, space;
    pthread_t threads[KR_POOL_LIMIT];
    kr_pool_job *queue[KR_POOL_LIMIT];
    unsigned head, size, pending, live, active, stopping;
} kr_pool_state = {
    .lock = PTHREAD_MUTEX_INITIALIZER,
    .ready = PTHREAD_COND_INITIALIZER,
    .space = PTHREAD_COND_INITIALIZER
};

static _Thread_local int kr_pool_inside;

static void kr_pool_range(kr_pool_job *job, uint64_t i) {
    uint32_t begin = (uint32_t)(i * job->count / job->parts);
    uint32_t end = (uint32_t)((i + 1) * job->count / job->parts);
    job->run(job->ctx, begin, end);
}

static void kr_pool_execute(kr_pool_job *job, uint32_t lane) {
    if (!job->adaptive) {
        kr_pool_range(job, lane);
        return;
    }
    // Own the front of our contiguous partition. Steal from the back
    // of peers, including lanes not yet assigned a physical thread.
    for (unsigned step = 0; step < job->lanes; ++step) {
        unsigned peer = (lane + step) % job->lanes;
        unsigned base = peer * job->parts / job->lanes;
        atomic_uint *bounds = &job->bounds[peer];
        unsigned old = atomic_load_explicit(bounds, memory_order_relaxed);
        while ((old & 255u) < (old >> 8)) {
            unsigned index = step ? (old >> 8) - 1 : old & 255u;
            unsigned next = step ? old - 256 : old + 1;
            if (atomic_compare_exchange_weak_explicit(bounds, &old, next,
                    memory_order_relaxed, memory_order_relaxed)) {
                kr_pool_range(job, base + index);
                old = atomic_load_explicit(bounds, memory_order_relaxed);
            }
        }
    }
}

static void *kr_pool_worker(void *unused) {
    (void)unused;
    kr_pool_inside = 1;
#ifdef KR_WORKER_START
    KR_WORKER_START();
#endif
    pthread_mutex_lock(&kr_pool_state.lock);
    for (;;) {
        while (!kr_pool_state.stopping &&
               (!kr_pool_state.size || kr_pool_state.active == KR_POOL_LIMIT))
            pthread_cond_wait(&kr_pool_state.ready, &kr_pool_state.lock);
        if (kr_pool_state.stopping) break;

        // Rotate jobs after each assignment so a wide job cannot monopolize the queue.
        kr_pool_job *job = kr_pool_state.queue[kr_pool_state.head];
        kr_pool_state.queue[kr_pool_state.head] = NULL;
        --kr_pool_state.pending;
        kr_pool_state.head = (kr_pool_state.head + 1) % KR_POOL_LIMIT;
        uint32_t lane = job->assigned++;
        if (job->assigned == job->lanes) {
            --kr_pool_state.size;
            pthread_cond_signal(&kr_pool_state.space);
        } else {
            unsigned tail = (kr_pool_state.head + kr_pool_state.size - 1) % KR_POOL_LIMIT;
            kr_pool_state.queue[tail] = job;
        }
        ++kr_pool_state.active;
        pthread_mutex_unlock(&kr_pool_state.lock);
        kr_pool_execute(job, lane);
        pthread_mutex_lock(&kr_pool_state.lock);
        --kr_pool_state.active;
        // The caller owns job until the last lane releases it under this lock.
        if (--job->remaining == 0) pthread_cond_signal(&job->done);
    }
    pthread_mutex_unlock(&kr_pool_state.lock);
    return NULL;
}

// Define KR_WORKER_STACK, in bytes, for callbacks that recurse deeply.
static int kr_pool_start(pthread_t *thread) {
#ifdef KR_WORKER_STACK
    pthread_attr_t attr;
    int err = pthread_attr_init(&attr);
    if (err) return err;
    err = pthread_attr_setstacksize(&attr, KR_WORKER_STACK);
    if (!err) err = pthread_create(thread, &attr, kr_pool_worker, NULL);
    pthread_attr_destroy(&attr);
    return err;
#else
    return pthread_create(thread, NULL, kr_pool_worker, NULL);
#endif
}

int kr_parallel(uint32_t count, uint32_t workers, uint32_t grain, int adaptive,
                void (*run)(void *, uint32_t, uint32_t), void *ctx) {
    if (!workers || workers > KR_POOL_LIMIT || !grain || !run) return EINVAL;
    if (!count) return 0;

    uint32_t chunks = 1 + (count - 1) / grain;
    uint32_t lanes = workers < chunks ? workers : chunks;
    uint32_t parts = lanes;
    if (adaptive && lanes > 1)
        parts = chunks < lanes * 8 ? chunks : lanes * 8;
    kr_pool_job job = {
        .run = run, .ctx = ctx, .count = count, .parts = parts,
        .lanes = lanes, .adaptive = adaptive, .remaining = lanes
    };
    if (adaptive) {
        for (unsigned i = 0; i < lanes; ++i) {
            unsigned width = (i + 1) * parts / lanes - i * parts / lanes;
            atomic_init(&job.bounds[i], width << 8);
        }
    }

    // Never wait for another worker from inside a callback.
    if (kr_pool_inside) {
        for (uint32_t i = 0; i < parts; ++i) kr_pool_range(&job, i);
        return 0;
    }

    pthread_mutex_lock(&kr_pool_state.lock);
    while (kr_pool_state.size == KR_POOL_LIMIT)
        pthread_cond_wait(&kr_pool_state.space, &kr_pool_state.lock);

    int inline_call = lanes == 1 && !kr_pool_state.size &&
                      kr_pool_state.active < KR_POOL_LIMIT;
    if (!inline_call) {
        unsigned target = kr_pool_state.active + kr_pool_state.pending + lanes;
        if (target > KR_POOL_LIMIT) target = KR_POOL_LIMIT;
        while (kr_pool_state.live < target) {
            int err = kr_pool_start(&kr_pool_state.threads[kr_pool_state.live]);
            if (err) {
                if (!kr_pool_state.live && kr_pool_state.active == KR_POOL_LIMIT) {
                    pthread_mutex_unlock(&kr_pool_state.lock);
                    return err;
                }
                break;
            }
            ++kr_pool_state.live;
        }
    }

    if (inline_call || !kr_pool_state.live) {
        ++kr_pool_state.active;
        pthread_mutex_unlock(&kr_pool_state.lock);
        kr_pool_inside = 1;
        for (uint32_t i = 0; i < parts; ++i) kr_pool_range(&job, i);
        kr_pool_inside = 0;
        pthread_mutex_lock(&kr_pool_state.lock);
        --kr_pool_state.active;
        if (kr_pool_state.size) pthread_cond_signal(&kr_pool_state.ready);
        pthread_mutex_unlock(&kr_pool_state.lock);
        return 0;
    }

    int err = pthread_cond_init(&job.done, NULL);
    if (err) {
        pthread_mutex_unlock(&kr_pool_state.lock);
        return err;
    }
    unsigned tail = (kr_pool_state.head + kr_pool_state.size) % KR_POOL_LIMIT;
    kr_pool_state.queue[tail] = &job;
    ++kr_pool_state.size;
    kr_pool_state.pending += lanes;
    pthread_cond_broadcast(&kr_pool_state.ready);
    while (job.remaining) pthread_cond_wait(&job.done, &kr_pool_state.lock);
    pthread_mutex_unlock(&kr_pool_state.lock);
    pthread_cond_destroy(&job.done);
    return 0;
}

// Requires quiescence, including other shutdown calls.
void kr_shutdown(void) {
    pthread_mutex_lock(&kr_pool_state.lock);
    kr_pool_state.stopping = 1;
    pthread_cond_broadcast(&kr_pool_state.ready);
    pthread_mutex_unlock(&kr_pool_state.lock);
    for (unsigned i = 0; i < kr_pool_state.live; ++i)
        pthread_join(kr_pool_state.threads[i], NULL);
    kr_pool_state.live = kr_pool_state.head = kr_pool_state.stopping = 0;
}
