#include <assert.h>
#include <stdio.h>
#include <unistd.h>
#include <pthread.h>
#include <errno.h>
#include "../../runtime/cpu/fork.h"

static unsigned available;
static int create_worker(pthread_t *thread, const pthread_attr_t *attr,
                         void *(*start)(void *), void *arg) {
    if (!available) return EAGAIN;
    --available;
    return pthread_create(thread, attr, start, arg);
}
#define pthread_create create_worker
#include "../../runtime/cpu/pool.c"
#undef pthread_create
#include "../../runtime/cpu/fork.c"

typedef struct { unsigned n, result; } node;

static void fib(saanru_cpu_scope *s, void *ctx) {
    node *t = ctx;
    if (t->n < 2) {
        t->result = t->n;
        return;
    }
    node a = {t->n - 1, 0}, b = {t->n - 2, 0};
    saanru_cpu_fork(s, fib, &a, fib, &b);
    t->result = a.result + b.result;
}

static void check(unsigned workers) {
    node t = {14, 0};
    assert(!saanru_cpu_fork_join(workers, fib, &t));
    assert(t.result == 377);
}

static void *stress(void *ignored) {
    (void)ignored;
    for (int i = 0; i < 3; ++i) check(8);
    return NULL;
}

static void nested(saanru_cpu_scope *s, void *unused) {
    (void)s;
    (void)unused;
    check(64);
}

// Test-only rendezvous after two workers have already been created.
static pthread_mutex_t lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t ready = PTHREAD_COND_INITIALIZER;
static unsigned arrivals;
static void meet(saanru_cpu_scope *s, void *arg) {
    (void)s;
    *(pthread_t *)arg = pthread_self();
    pthread_mutex_lock(&lock);
    if (++arrivals == 2) pthread_cond_signal(&ready);
    while (arrivals < 2) pthread_cond_wait(&ready, &lock);
    pthread_mutex_unlock(&lock);
}
static void pair(saanru_cpu_scope *s, void *unused) {
    (void)unused;
    pthread_t a, b;
    saanru_cpu_fork(s, meet, &a, meet, &b);
    assert(!pthread_equal(a, b));
}

int main(void) {
    alarm(60);
    assert(saanru_cpu_fork_join(0, fib, NULL) == EINVAL);
    assert(saanru_cpu_fork_join(65, fib, NULL) == EINVAL);
    assert(saanru_cpu_fork_join(1, NULL, NULL) == EINVAL);
    check(1);
    check(8);
    assert(!saanru_cpu_pool_state.live);
    available = 2;
    check(8);
    assert(saanru_cpu_pool_state.live == 2);
    assert(!saanru_cpu_fork_join(2, pair, NULL));
    assert(!saanru_cpu_fork_join(2, nested, NULL));
    available = 64;
    pthread_t callers[16];
    for (int i = 0; i < 16; ++i) assert(!pthread_create(&callers[i], NULL, stress, NULL));
    for (int i = 0; i < 16; ++i) assert(!pthread_join(callers[i], NULL));
    saanru_cpu_shutdown();
    check(4);
    saanru_cpu_shutdown();
    puts("recursive fork/join passed");
}
