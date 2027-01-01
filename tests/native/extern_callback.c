/* Calls functions of the program back, for extern_callback.snru and tests/native_fail/callback_*.snru. */
#include <pthread.h>
#include <stdint.h>

typedef int64_t (*callback)(int64_t);
static callback kept;

int64_t call_now(callback f, int64_t n) {
    int64_t sum = 0;
    for (int64_t i = 0; i < n; i++) sum += f(i);
    return sum;
}

/* For a later call. */
void call_keep(callback f) { kept = f; }
int64_t call_kept(int64_t x) { return kept(x); }

static void *run(void *x) { return (void *)(intptr_t)kept((int64_t)(intptr_t)x); }
int64_t call_on_thread(callback f, int64_t x) {
    pthread_t t;
    void *result;
    kept = f;
    if (pthread_create(&t, NULL, run, (void *)(intptr_t)x) != 0) return -1;
    pthread_join(t, &result);
    return (int64_t)(intptr_t)result;
}
