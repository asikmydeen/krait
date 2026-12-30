/* Sends to ports of the program, for port_c.kr, port_many.kr and tests/native_fail/port_*.kr. */
#include "krait_port.h"
#include <pthread.h>
#include <stdlib.h>
#include <time.h>

static void nap(long us) { struct timespec t = { us / 1000000, us % 1000000 * 1000 }; nanosleep(&t, NULL); }
static pthread_t last;
void c_join(void) { pthread_join(last, NULL); }

/* During the call, on the thread of the program. */
int64_t c_send_now(krait_port *port, int64_t from, int64_t to) {
    int64_t sent = 0;
    for (int64_t i = from; i < to; i++) sent += krait_port_send_i64(port, i);
    return sent;
}

/* On a thread, some time after the call. */
typedef struct { krait_port *port; int64_t n; bool closes; } job;
static void *numbers(void *p) {
    job *j = p;
    nap(20000);
    for (int64_t i = 0; i < j->n; i++) { krait_port_send_i64(j->port, i * i); nap(1000); }
    if (j->closes) krait_port_close(j->port);
    krait_port_drop(j->port);
    free(j);
    return NULL;
}
void c_send_later(krait_port *port, int64_t n, bool closes) {
    job *j = malloc(sizeof *j);
    *j = (job){ krait_port_keep(port), n, closes };
    pthread_create(&last, NULL, numbers, j);
}

static void *halves(void *p) {
    for (int i = 1; i <= 3; i++) krait_port_send_f64(p, i / 2.0);
    krait_port_drop(p);
    return NULL;
}
void c_send_halves(krait_port *port) { pthread_create(&last, NULL, halves, krait_port_keep(port)); }

static void *words(void *p) {
    krait_port_send_text(p, "first", -1);
    krait_port_send_text(p, "a\0b", 3);
    krait_port_send_text(p, "", 0);
    char text[] = "changed after it was sent";
    krait_port_send_text(p, text, 7);
    text[0] = 'X';
    krait_port_close(p);
    krait_port_drop(p);
    return NULL;
}
void c_send_words(krait_port *port) { pthread_create(&last, NULL, words, krait_port_keep(port)); }

/* C has a port that the program does not have any more. */
static krait_port *kept;
void c_keep(krait_port *port) { kept = krait_port_keep(port); }
void c_keep_numbers(krait_port *port) { c_keep(port); }
int64_t c_sends(void) { return krait_port_send_text(kept, "for nobody", -1) + krait_port_send_text(kept, "for nobody", -1); }
void c_drop(void) { krait_port_drop(kept); }

/* `count` threads at once. What a full port refuses is sent again, until the port is closed. */
typedef struct { krait_port *port; int64_t from, to, sent; } part;
static void *many(void *p) {
    part *a = p;
    for (int64_t i = a->from; i < a->to && !krait_port_is_closed(a->port); i++) {
        bool sent;
        while (!(sent = krait_port_send_i64(a->port, i)) && !krait_port_is_closed(a->port)) nap(50);
        a->sent += sent;
    }
    krait_port_drop(a->port);
    return NULL;
}
enum { MOST = 16 };
static part parts[MOST];
static pthread_t threads[MOST];
void c_many(krait_port *port, int64_t count, int64_t each) {
    for (int64_t i = 0; i < count; i++) {
        parts[i] = (part){ krait_port_keep(port), i * each, (i + 1) * each, 0 };
        pthread_create(&threads[i], NULL, many, &parts[i]);
    }
}
int64_t c_many_end(int64_t count) {
    int64_t sent = 0;
    for (int64_t i = 0; i < count; i++) { pthread_join(threads[i], NULL); sent += parts[i].sent; }
    return sent;
}
