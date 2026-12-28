/* A clock for `tests/task_fuzz.py`, before everything else in a program. It does the same as
   `Clock` in src/interp.rs with `KRAIT_TEST_CLOCK`: time passes only while all tasks wait, in
   steps of a ms, so no timer ends in the middle of something, however slow the machine is. */
#if !defined(__APPLE__)
#define _DEFAULT_SOURCE 1
#define _POSIX_C_SOURCE 200809L
#endif
#include <stdint.h>
#include <time.h>

static int64_t krait_test_ms, krait_test_asked; /* and how often somebody has asked */
static int krait_test_rested;
static int krait_test_gettime(clockid_t clock, struct timespec* t) {
    (void)clock;
    /* So timers that end in the same ms do so in the order in which they were set, and after a
       rest all of them have ended. */
    int64_t ns = krait_test_ms * 1000000 + (krait_test_rested ? 999999 : ++krait_test_asked);
    krait_test_rested = 0;
    t->tv_sec = (time_t)(ns / 1000000000);
    t->tv_nsec = (long)(ns % 1000000000);
    return 0;
}
static int krait_test_sleep(const struct timespec* t, struct timespec* rest) {
    (void)rest;
    krait_test_ms += ((int64_t)t->tv_sec * 1000000000 + t->tv_nsec + krait_test_asked) / 1000000;
    krait_test_rested = 1;
    return 0;
}
#define clock_gettime krait_test_gettime
#define nanosleep krait_test_sleep
