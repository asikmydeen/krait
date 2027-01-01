#include <assert.h>
#include <stdio.h>
#include <unistd.h>
#include <pthread.h>
#include <errno.h>

static unsigned created, limit;
static int create_worker(pthread_t *thread, const pthread_attr_t *attr,
                         void *(*start)(void *), void *arg) {
    if (created == limit) return EAGAIN;
    ++created;
    return pthread_create(thread, attr, start, arg);
}

#define pthread_create create_worker
#include "../../runtime/cpu/pool.c"
#undef pthread_create

typedef struct {
    uint32_t count, parts;
    atomic_uint seen[512];
} check;

static void record(void *ptr, uint32_t begin, uint32_t end) {
    check *c = ptr;
    assert(begin < end && end <= c->count);
    uint64_t i = ((uint64_t)begin * c->parts + c->count - 1) / c->count;
    assert(i < c->parts && begin == i * c->count / c->parts);
    assert(end == (i + 1) * c->count / c->parts);
    assert(atomic_fetch_add(&c->seen[i], 1) == 0);
}

static void verify(uint32_t count, uint32_t workers, uint32_t grain,
                   int adaptive, uint32_t parts) {
    check c = {.count = count, .parts = parts};
    assert(saanru_cpu_parallel(count, workers, grain, adaptive, record, &c) == 0);
    for (unsigned i = 0; i < parts; ++i) assert(atomic_load(&c.seen[i]) == 1);
}

static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t gate = PTHREAD_COND_INITIALIZER;
static unsigned arrived;

static void nested(void *unused, uint32_t begin, uint32_t end) {
    (void)unused;
    assert(end == begin + 1);
    pthread_mutex_lock(&lock);
    if (++arrived == 64) pthread_cond_broadcast(&gate);
    while (arrived < 64) pthread_cond_wait(&gate, &lock);
    pthread_mutex_unlock(&lock);
    verify(1001, 64, 1, 1, 512);
    verify(101, 4, 7, 0, 4);
}

static void *stress(void *unused) {
    (void)unused;
    for (int i = 0; i < 25; ++i) {
        verify(111, 7, 5, i % 2, i % 2 ? 23 : 7);
        verify(19, 1, 1, 1, 1);
    }
    return NULL;
}

int main(void) {
    alarm(60);
    // Simulate a delayed owner. Lane zero must drain the peer from
    // the opposite end, and the late lane must never repeat work.
    check stolen = {.count = 15, .parts = 15};
    saanru_cpu_pool_job job = {.run = record, .ctx = &stolen, .count = 15,
                       .parts = 15, .lanes = 2, .adaptive = 1};
    atomic_init(&job.bounds[0], 7u << 8);
    atomic_init(&job.bounds[1], 8u << 8);
    saanru_cpu_pool_execute(&job, 0);
    assert(atomic_load(&job.bounds[1]) == 0);
    saanru_cpu_pool_execute(&job, 1);
    for (unsigned i = 0; i < 15; ++i) assert(atomic_load(&stolen.seen[i]) == 1);
    saanru_cpu_shutdown();
    assert(saanru_cpu_parallel(1, 0, 1, 0, record, NULL) == EINVAL);
    assert(saanru_cpu_parallel(1, 65, 1, 0, record, NULL) == EINVAL);
    assert(saanru_cpu_parallel(1, 1, 0, 0, record, NULL) == EINVAL);
    assert(saanru_cpu_parallel(1, 1, 1, 0, NULL, NULL) == EINVAL);
    verify(0, 4, 1, 0, 0);
    verify(7, 64, 7, 1, 1);
    verify(99, 4, 1, 0, 4);
    assert(!created);
    limit = 2;
    verify(100, 8, 1, 1, 64);
    assert(created == 2);
    limit = 128;
    verify(8, 64, 7, 0, 2);
    verify(UINT32_MAX, 64, UINT32_MAX, 0, 1);
    verify(UINT32_MAX, 64, 1, 1, 512);
    verify(UINT32_MAX, 64, 1, 0, 64);
    assert(saanru_cpu_parallel(64, 64, 1, 0, nested, NULL) == 0);
    pthread_t callers[96];
    for (unsigned i = 0; i < 96; ++i)
        assert(!pthread_create(&callers[i], NULL, stress, NULL));
    for (unsigned i = 0; i < 96; ++i) assert(!pthread_join(callers[i], NULL));
    assert(created == 64 && saanru_cpu_pool_state.live == 64);
    saanru_cpu_shutdown();
    assert(!saanru_cpu_pool_state.live);
    verify(37, 3, 1, 1, 24);
    assert(created == 67);
    saanru_cpu_shutdown();
    saanru_cpu_shutdown();
    puts("cpu_pool passed");
}
