// Embed after pool.c and fork.h. A scope owns a bounded queue of right
// branches. Only the parent can retract a branch, and it joins before
// releasing the stack frame containing the branch and its arguments.
typedef struct {
    kr_task run;
    void *arg;
    int done;
} kr_branch;

struct kr_scope {
    pthread_mutex_t lock;
    pthread_cond_t ready, joined;
    kr_task root;
    void *ctx;
    unsigned limit, pending;
    int started, finished;
    kr_branch *queue[KR_POOL_LIMIT];
};

void kr_fork(kr_scope *s, kr_task left, void *a, kr_task right, void *b) {
    if (!s->limit) {
        left(s, a);
        right(s, b);
        return;
    }
    kr_branch child = {right, b, 0};
    pthread_mutex_lock(&s->lock);
    if (s->pending == s->limit) {
        pthread_mutex_unlock(&s->lock);
        left(s, a);
        right(s, b);
        return;
    }
    s->queue[s->pending++] = &child;
    pthread_cond_signal(&s->ready);
    pthread_mutex_unlock(&s->lock);
    left(s, a);

    pthread_mutex_lock(&s->lock);
    for (unsigned i = 0; i < s->pending; ++i) {
        if (s->queue[i] == &child) {
            s->queue[i] = s->queue[--s->pending];
            pthread_mutex_unlock(&s->lock);
            right(s, b);
            return;
        }
    }
    // A helper already started this branch. Waiting edges only point to
    // running descendants, never to unassigned lanes on the same pool.
    while (!child.done) pthread_cond_wait(&s->joined, &s->lock);
    pthread_mutex_unlock(&s->lock);
}

static void kr_help(void *ctx, uint32_t begin, uint32_t end) {
    (void)begin;
    (void)end;
    kr_scope *s = ctx;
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
        if (!s->pending) {
            pthread_cond_wait(&s->ready, &s->lock);
            continue;
        }
        kr_branch *task = s->queue[0];
        s->queue[0] = s->queue[--s->pending];
        pthread_mutex_unlock(&s->lock);
        task->run(s, task->arg);
        pthread_mutex_lock(&s->lock);
        task->done = 1;
        pthread_cond_broadcast(&s->joined);
    }
    pthread_mutex_unlock(&s->lock);
}

int kr_fork_join(uint32_t workers, kr_task root, void *ctx) {
    if (!root || !workers || workers > KR_POOL_LIMIT) return EINVAL;
    if (kr_pool_inside) workers = 1;
    kr_scope scope = {.root = root, .ctx = ctx, .limit = workers - 1};
    int err = pthread_mutex_init(&scope.lock, NULL);
    if (err) return err;
    err = pthread_cond_init(&scope.ready, NULL);
    if (err) {
        pthread_mutex_destroy(&scope.lock);
        return err;
    }
    err = pthread_cond_init(&scope.joined, NULL);
    if (!err) {
        err = kr_parallel(workers, workers, 1, 0, kr_help, &scope);
        pthread_cond_destroy(&scope.joined);
    }
    pthread_cond_destroy(&scope.ready);
    pthread_mutex_destroy(&scope.lock);
    return err;
}
