/* What a library does that has a thread of its own, for port.kr. */
#include "krait_port.h"
#include <pthread.h>
#include <time.h>

int64_t c_now(void) { struct timespec t; clock_gettime(CLOCK_MONOTONIC, &t); return t.tv_sec * 1000000 + t.tv_nsec / 1000; }
/* How long the program has computed so far, all threads together. */
int64_t c_used(void) { return (int64_t)clock() * 1000000 / CLOCKS_PER_SEC; }

static void *run(void *port) {
    struct timespec nap = { 0, 40000000 };
    for (int i = 0; i < 10; i++) { nanosleep(&nap, NULL); krait_port_send_i64(port, c_now()); }
    krait_port_close(port);
    krait_port_drop(port);
    return NULL;
}
void c_start(krait_port *port) {
    pthread_t t;
    pthread_create(&t, NULL, run, krait_port_keep(port));
    pthread_detach(t);
}
