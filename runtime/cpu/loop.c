/* Loops whose parts run on several threads (`build --parallel`), with the results and the errors of one
   that runs on one thread. */
#include <setjmp.h>

/* An error in a part. It counts if none comes up in the parts before. */
typedef struct {
    jmp_buf at;
    const char* kind;
    const char* fn;
    char* message;
    int line;
    bool failed;
} saanru_loop_error;
static _Thread_local saanru_loop_error* saanru_loop_part;

__attribute__((noreturn, noinline, cold)) static void saanru_loop_leave(const char* kind, const char* fn, const char* message, int line) {
    saanru_loop_error* e = saanru_loop_part;
    size_t n = strlen(message) + 1;
    e->message = (char*)malloc(n);
    if (e->message) memcpy(e->message, message, n);
    e->kind = kind;
    e->fn = fn;
    e->line = line;
    e->failed = true;
    _longjmp(e->at, 1);
}
/* Runs one part. What it calls starts no tasks of its own: an error there would not come back to here. */
static void saanru_loop_run(void (*part)(void*), void* arg, saanru_loop_error* e) {
    saanru_loop_error* outer = saanru_loop_part;
#ifdef SAANRU_LOOP_POOL
    int inside = SAANRU_LOOP_POOL;
    SAANRU_LOOP_POOL = 1;
#endif
    e->failed = false;
    saanru_loop_part = e;
    if (_setjmp(e->at) == 0) part(arg);
    saanru_loop_part = outer;
#ifdef SAANRU_LOOP_POOL
    SAANRU_LOOP_POOL = inside;
#endif
}
/* How far a sum or a product has been from 0 in a part, at most. `seen` has all bits of `saanru_loop_far` for each value. */
static inline uint64_t saanru_loop_far(int64_t x) { return (uint64_t)(x ^ (x >> 63)); }
static int64_t saanru_loop_most(uint64_t seen) { return seen ? (int64_t)(UINT64_MAX >> __builtin_clzll(seen)) : 0; }
/* Adds what a part has come to. False if one thread might have had an overflow on the way: then it has to
   run all of it again, and finds out. */
static bool saanru_loop_add(int64_t* at, int64_t part, uint64_t seen) {
    int64_t most = saanru_loop_most(seen), end;
    if (__builtin_add_overflow(*at, most, &end) || __builtin_sub_overflow(*at, most, &end) || end == INT64_MIN) return false;
    *at += part;
    return true;
}
static bool saanru_loop_mul(int64_t* at, int64_t part, uint64_t seen) {
    int64_t most = saanru_loop_most(seen), end;
    if (*at == INT64_MIN || most == INT64_MAX || __builtin_mul_overflow(*at < 0 ? -*at : *at, most + 1, &end)) return false;
    *at *= part;
    return true;
}
