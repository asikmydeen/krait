/* Inserted into the emitted C for this profile only. The stage array records
   a snapshot at each boundary. The work counters run in a separate binary. */
#include <sys/resource.h>

static const char* stages[12];
static int current;
static unsigned long long cpu_ns[12], adds[12], appended[12], growths[12], allocations[12];
static long rss[12];
static long long inlines, inline_bytes, pieces, written;

static void snapshot(const char* stage) {
    struct timespec ts;
    struct rusage usage;
    clock_gettime(CLOCK_PROCESS_CPUTIME_ID, &ts);
    getrusage(RUSAGE_SELF, &usage);
    stages[current] = stage;
    cpu_ns[current] = (unsigned long long)ts.tv_sec * 1000000000u + ts.tv_nsec;
    rss[current] = usage.ru_maxrss;
#if defined(__linux__)
    rss[current] *= 1024;
#endif
    current++;
}

static void report(void) {
    for (int i = 1; i < current; i++) {
#ifdef COUNT_WORK
        fprintf(stderr, "work %s %llu %llu %llu %llu\n", stages[i],
                adds[i], appended[i], growths[i], allocations[i]);
#else
        fprintf(stderr, "stage %s %llu %ld\n", stages[i], cpu_ns[i] - cpu_ns[i-1], rss[i]);
#endif
    }
}
