// Embed after pool.c and fork.h. A scope owns a bounded queue of right
// branches, oldest first. A parent joins a branch before it releases the stack
// frame that contains the branch and its arguments.
typedef struct saanru_cpu_branch {
    saanru_cpu_task run;
    void *arg;
    int done;
    // Whether the left sibling returned, and the branch the fork was in.
    int clear;
    saanru_cpu_scope *scope;
    struct saanru_cpu_branch *up;
} saanru_cpu_branch;

struct saanru_cpu_scope {
    pthread_mutex_t lock;
    pthread_cond_t ready, joined;
    saanru_cpu_task root;
    void *ctx;
    unsigned limit, idle, waiting;
    atomic_uint pending;
    int started, finished;
    saanru_cpu_branch *queue[SAANRU_CPU_POOL_LIMIT];
};

// The branch this thread took from another one, if any.
static _Thread_local saanru_cpu_branch *saanru_cpu_current;

// The rest runs with the lock held.
static unsigned saanru_cpu_pending(saanru_cpu_scope *s) {
    return atomic_load_explicit(&s->pending, memory_order_relaxed);
}

static saanru_cpu_branch *saanru_cpu_take(saanru_cpu_scope *s, unsigned i) {
    saanru_cpu_branch *b = s->queue[i];
    unsigned n = saanru_cpu_pending(s) - 1;
    for (; i < n; ++i) s->queue[i] = s->queue[i + 1];
    atomic_store_explicit(&s->pending, n, memory_order_relaxed);
    return b;
}

static void saanru_cpu_wake(saanru_cpu_scope *s) {
    if (s->waiting) pthread_cond_broadcast(&s->joined);
}

static void saanru_cpu_wait(saanru_cpu_scope *s) {
    ++s->waiting;
    pthread_cond_wait(&s->joined, &s->lock);
    --s->waiting;
}

static void saanru_cpu_execute(saanru_cpu_scope *s, saanru_cpu_branch *task) {
    pthread_mutex_unlock(&s->lock);
    saanru_cpu_branch *outer = saanru_cpu_current;
    saanru_cpu_current = task;
    task->run(s, task->arg);
    saanru_cpu_current = outer;
    pthread_mutex_lock(&s->lock);
    task->done = 1;
    saanru_cpu_wake(s);
}

// Runs a pending branch forked somewhere inside `child`. Others could end up
// waiting for a frame below this one, on the same stack.
static int saanru_cpu_assist(saanru_cpu_scope *s, saanru_cpu_branch *child) {
    for (unsigned i = 0; i < saanru_cpu_pending(s); ++i) {
        for (saanru_cpu_branch *b = s->queue[i]->up; b; b = b->up) {
            if (b != child) continue;
            saanru_cpu_execute(s, saanru_cpu_take(s, i));
            return 1;
        }
    }
    return 0;
}

void saanru_cpu_fork(saanru_cpu_scope *s, saanru_cpu_task left, void *a, saanru_cpu_task right, void *b) {
    if (saanru_cpu_pending(s) >= s->limit) {
        left(s, a);
        right(s, b);
        return;
    }
    saanru_cpu_branch child = {right, b, 0, 0, s, saanru_cpu_current};
    pthread_mutex_lock(&s->lock);
    unsigned n = saanru_cpu_pending(s);
    if (n >= s->limit) {
        pthread_mutex_unlock(&s->lock);
        left(s, a);
        right(s, b);
        return;
    }
    s->queue[n] = &child;
    atomic_store_explicit(&s->pending, n + 1, memory_order_relaxed);
    if (s->idle) pthread_cond_signal(&s->ready);
    // An assisting thread can take it as well.
    saanru_cpu_wake(s);
    pthread_mutex_unlock(&s->lock);
    left(s, a);

    pthread_mutex_lock(&s->lock);
    for (unsigned i = saanru_cpu_pending(s); i-- > 0;) {
        if (s->queue[i] == &child) {
            saanru_cpu_take(s, i);
            pthread_mutex_unlock(&s->lock);
            right(s, b);
            return;
        }
    }
    // A helper already started this branch. Waiting edges only point to
    // running descendants, never to unassigned lanes on the same pool.
    child.clear = 1;
    saanru_cpu_wake(s);
    while (!child.done) {
        if (!saanru_cpu_assist(s, &child)) saanru_cpu_wait(s);
    }
    pthread_mutex_unlock(&s->lock);
}

// Waits until all that comes before this point in serial order has returned.
// A task that is about to end the process calls it, so that of several
// failures the first in serial order is the one that is seen. If an earlier
// task never returns, neither does this, as in serial execution.
void saanru_cpu_settle(void) {
    for (saanru_cpu_branch *b = saanru_cpu_current; b; b = b->up) {
        pthread_mutex_lock(&b->scope->lock);
        while (!b->clear) saanru_cpu_wait(b->scope);
        pthread_mutex_unlock(&b->scope->lock);
    }
}

static void saanru_cpu_help(void *ctx, uint32_t begin, uint32_t end) {
    (void)begin;
    (void)end;
    saanru_cpu_scope *s = ctx;
    pthread_mutex_lock(&s->lock);
    if (!s->started) {
        s->started = 1;
        pthread_mutex_unlock(&s->lock);
        s->root(s, s->ctx);
        pthread_mutex_lock(&s->lock);
        s->finished = 1;
        pthread_cond_broadcast(&s->ready);
    }
    while (!s->finished) {
        if (saanru_cpu_pending(s)) {
            saanru_cpu_execute(s, saanru_cpu_take(s, 0));
            continue;
        }
        ++s->idle;
        pthread_cond_wait(&s->ready, &s->lock);
        --s->idle;
    }
    pthread_mutex_unlock(&s->lock);
}

int saanru_cpu_fork_join(uint32_t workers, saanru_cpu_task root, void *ctx) {
    if (!root || !workers || workers > SAANRU_CPU_POOL_LIMIT) return EINVAL;
    if (saanru_cpu_pool_inside) workers = 1;
    unsigned limit = workers == 1 ? 0 : workers * 2 < SAANRU_CPU_POOL_LIMIT ? workers * 2 : SAANRU_CPU_POOL_LIMIT;
    saanru_cpu_scope scope = {.root = root, .ctx = ctx, .limit = limit};
    int err = pthread_mutex_init(&scope.lock, NULL);
    if (err) return err;
    err = pthread_cond_init(&scope.ready, NULL);
    if (err) {
        pthread_mutex_destroy(&scope.lock);
        return err;
    }
    err = pthread_cond_init(&scope.joined, NULL);
    if (!err) {
        err = saanru_cpu_parallel(workers, workers, 1, 0, saanru_cpu_help, &scope);
        pthread_cond_destroy(&scope.joined);
    }
    pthread_cond_destroy(&scope.ready);
    pthread_mutex_destroy(&scope.lock);
    return err;
}
