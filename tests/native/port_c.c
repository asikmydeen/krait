/* Sends to ports of the program, for port_c.snru, port_many.snru and tests/native_fail/port_*.snru. */
#include "saanru_port.h"
#include <pthread.h>
#include <stdlib.h>
#include <time.h>

static void nap(long us) { struct timespec t = { us / 1000000, us % 1000000 * 1000 }; nanosleep(&t, NULL); }
static pthread_t last;
void c_join(void) { pthread_join(last, NULL); }

/* During the call, on the thread of the program. */
int64_t c_send_now(saanru_port *port, int64_t from, int64_t to) {
    int64_t sent = 0;
    for (int64_t i = from; i < to; i++) sent += saanru_port_send_i64(port, i);
    return sent;
}

/* On a thread, some time after the call. */
typedef struct { saanru_port *port; int64_t n; bool closes; } job;
static void *numbers(void *p) {
    job *j = p;
    nap(20000);
    for (int64_t i = 0; i < j->n; i++) { saanru_port_send_i64(j->port, i * i); nap(1000); }
    if (j->closes) saanru_port_close(j->port);
    saanru_port_drop(j->port);
    free(j);
    return NULL;
}
void c_send_later(saanru_port *port, int64_t n, bool closes) {
    job *j = malloc(sizeof *j);
    *j = (job){ saanru_port_keep(port), n, closes };
    pthread_create(&last, NULL, numbers, j);
}

static void *halves(void *p) {
    for (int i = 1; i <= 3; i++) saanru_port_send_f64(p, i / 2.0);
    saanru_port_drop(p);
    return NULL;
}
void c_send_halves(saanru_port *port) { pthread_create(&last, NULL, halves, saanru_port_keep(port)); }

static void *words(void *p) {
    saanru_port_send_text(p, "first", -1);
    saanru_port_send_text(p, "a\0b", 3);
    saanru_port_send_text(p, "", 0);
    char text[] = "changed after it was sent";
    saanru_port_send_text(p, text, 7);
    text[0] = 'X';
    saanru_port_close(p);
    saanru_port_drop(p);
    return NULL;
}
void c_send_words(saanru_port *port) { pthread_create(&last, NULL, words, saanru_port_keep(port)); }

/* C has a port that the program does not have any more. */
static saanru_port *kept;
void c_keep(saanru_port *port) { kept = saanru_port_keep(port); }
void c_keep_numbers(saanru_port *port) { c_keep(port); }
int64_t c_sends(void) { return saanru_port_send_text(kept, "for nobody", -1) + saanru_port_send_text(kept, "for nobody", -1); }
void c_drop(void) { saanru_port_drop(kept); }

/* `count` threads at once. What a full port refuses is sent again, until the port is closed. */
typedef struct { saanru_port *port; int64_t from, to, sent; } part;
static void *many(void *p) {
    part *a = p;
    for (int64_t i = a->from; i < a->to && !saanru_port_is_closed(a->port); i++) {
        bool sent;
        while (!(sent = saanru_port_send_i64(a->port, i)) && !saanru_port_is_closed(a->port)) nap(50);
        a->sent += sent;
    }
    saanru_port_drop(a->port);
    return NULL;
}
enum { MOST = 16 };
static part parts[MOST];
static pthread_t threads[MOST];
void c_many(saanru_port *port, int64_t count, int64_t each) {
    for (int64_t i = 0; i < count; i++) {
        parts[i] = (part){ saanru_port_keep(port), i * each, (i + 1) * each, 0 };
        pthread_create(&threads[i], NULL, many, &parts[i]);
    }
}
int64_t c_many_end(int64_t count) {
    int64_t sent = 0;
    for (int64_t i = 0; i < count; i++) { pthread_join(threads[i], NULL); sent += parts[i].sent; }
    return sent;
}
