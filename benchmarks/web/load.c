/* Asks an HTTP server for as much as it can answer, and measures it.
 *
 *     load PORT THREADS CONNECTIONS SECONDS PATH [PIPELINED [tls]]
 *
 * Each connection sends PIPELINED requests (1) at once and waits for all answers before it
 * asks again. The first answer is read in full; the others have to have its length and its
 * status. Prints one line of JSON. `load_cpu` is how much of a core each thread needed: near
 * 1, this program was the limit and not the server.
 *
 * With -DWITH_TLS and -lssl -lcrypto it can ask over TLS, without checking who answers. */
#define _GNU_SOURCE
#include <arpa/inet.h>
#include <errno.h>
#include <fcntl.h>
#include <netinet/tcp.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/resource.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>
#ifdef __linux__
#include <sys/epoll.h>
#else
#include <sys/event.h>
#endif
#ifdef WITH_TLS
#include <openssl/ssl.h>
static SSL_CTX* context;
#endif

enum { SLOTS = 1000000, ROOM = 65536 };     /* latencies in steps of a microsecond */

typedef struct {
    int fd;
    int64_t start, got;                     /* bytes of these answers so far */
#ifdef WITH_TLS
    SSL* tls;
#endif
} Connection;
typedef struct { int n; int64_t done; uint32_t* took; } Work;

static int port, pipelined = 1, with_tls, request_size;
static double seconds;
static int64_t answer_size, start_at;
static char request[8192], one[8192];

static int64_t now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * INT64_C(1000000000) + t.tv_nsec;
}
static void stop(const char* why) {
    fprintf(stderr, "error: %s\n", why);
    exit(1);
}

static ssize_t take(Connection* c, char* to, size_t most) {
#ifdef WITH_TLS
    if (c->tls) {
        int n = SSL_read(c->tls, to, (int)most);
        if (n > 0) return n;
        int why = SSL_get_error(c->tls, n);
        errno = EAGAIN;
        return why == SSL_ERROR_WANT_READ || why == SSL_ERROR_WANT_WRITE ? -1 : 0;
    }
#endif
    return recv(c->fd, to, most, 0);
}
static void give(Connection* c, const char* from, int n) {
#ifdef WITH_TLS
    if (c->tls) {
        if (SSL_write(c->tls, from, n) != n) stop("cannot send");
        return;
    }
#endif
    if (send(c->fd, from, n, 0) != n) stop("cannot send");
}
static void ask(Connection* c) {
    c->got = 0;
    c->start = now();
    give(c, request, request_size * pipelined);
}

static void open_one(Connection* c) {
    struct sockaddr_in to = {.sin_family = AF_INET, .sin_port = htons(port), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
    int on = 1;
    memset(c, 0, sizeof *c);
    c->fd = socket(AF_INET, SOCK_STREAM, 0);
    setsockopt(c->fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof on);
    if (connect(c->fd, (struct sockaddr*)&to, sizeof to)) stop("cannot connect");
#ifdef WITH_TLS
    if (with_tls) {
        c->tls = SSL_new(context);
        SSL_set_fd(c->tls, c->fd);
        SSL_set_tlsext_host_name(c->tls, "localhost");
        if (SSL_connect(c->tls) != 1) stop("no TLS");
    }
#endif
}

/* One request and its answer, while the connection may still block. */
static void learn(void) {
    static char text[1 << 20];
    Connection c;
    open_one(&c);
    give(&c, request, request_size);
    int64_t have = 0;
    for (;;) {
        ssize_t n = take(&c, text + have, sizeof text - 1 - have);
        if (n <= 0) stop("the first answer is not complete");
        have += n;
        text[have] = 0;
        char* end = strstr(text, "\r\n\r\n");
        char* length = strcasestr(text, "\r\ncontent-length:");
        if (!end || !length || length > end) continue;
        answer_size = end + 4 - text + atoll(length + 17);
        if (have >= answer_size) break;
    }
    if (strncmp(text, "HTTP/1.1 200", 12) || have != answer_size) stop("the first answer is not good");
    close(c.fd);
}

static void* run(void* p) {
    Work* w = p;
    Connection* all = calloc(w->n, sizeof *all);
    char* text = malloc(ROOM);
#ifdef __linux__
    int queue = epoll_create1(0);
#else
    int queue = kqueue();
#endif
    for (int i = 0; i < w->n; i++) {
        open_one(&all[i]);
        fcntl(all[i].fd, F_SETFL, O_NONBLOCK);
#ifdef __linux__
        struct epoll_event e = {.events = EPOLLIN, .data.ptr = &all[i]};
        epoll_ctl(queue, EPOLL_CTL_ADD, all[i].fd, &e);
#else
        struct kevent e;
        EV_SET(&e, all[i].fd, EVFILT_READ, EV_ADD, 0, 0, &all[i]);
        kevent(queue, &e, 1, NULL, 0, NULL);
#endif
    }
    while (now() < start_at) usleep(100);
    int64_t deadline = start_at + (int64_t)(seconds * 1e9), size = answer_size * pipelined;
    for (int i = 0; i < w->n; i++) ask(&all[i]);
    while (now() < deadline) {
#ifdef __linux__
        struct epoll_event ready[64];
        int n = epoll_wait(queue, ready, 64, 100);
#else
        struct kevent ready[64];
        struct timespec most = {0, 100000000};
        int n = kevent(queue, NULL, 0, ready, 64, &most);
#endif
        for (int i = 0; i < n; i++) {
#ifdef __linux__
            Connection* c = ready[i].data.ptr;
#else
            Connection* c = ready[i].udata;
#endif
            ssize_t got = take(c, text, ROOM);
            if (got == 0) stop("the server closed a connection");
            if (got < 0) continue;
            if (c->got == 0 && got > 12 && strncmp(text, "HTTP/1.1 200", 12)) stop("an answer is not good");
            c->got += got;
            if (c->got > size) stop("an answer has another length than the first one");
            if (c->got < size) continue;
            int64_t us = (now() - c->start) / 1000;
            w->took[us < SLOTS ? us : SLOTS - 1]++;
            w->done += pipelined;
            ask(c);
        }
    }
    return NULL;
}

int main(int argc, char** argv) {
    if (argc < 6) return fprintf(stderr, "usage: load PORT THREADS CONNECTIONS SECONDS PATH [PIPELINED [tls]]\n"), 1;
    port = atoi(argv[1]);
    int threads = atoi(argv[2]), connections = atoi(argv[3]);
    seconds = atof(argv[4]);
    if (argc > 6) pipelined = atoi(argv[6]);
    with_tls = argc > 7;
    request_size = snprintf(one, sizeof one, "GET %s HTTP/1.1\r\nHost: localhost:%d\r\nUser-Agent: load\r\nAccept: */*\r\n\r\n", argv[5], port);
    if (request_size * pipelined > (int)sizeof request) stop("too much at once");
    for (int i = 0; i < pipelined; i++) memcpy(request + i * request_size, one, request_size);
#ifdef WITH_TLS
    if (with_tls) context = SSL_CTX_new(TLS_client_method());
#else
    if (with_tls) stop("this was built without -DWITH_TLS");
#endif
    learn();
    pthread_t ids[256];
    Work work[256];
    start_at = now() + 200000000 + connections * INT64_C(1000000);
    for (int i = 0; i < threads; i++) {
        work[i] = (Work){connections / threads + (i < connections % threads), 0, calloc(SLOTS, sizeof(uint32_t))};
        pthread_create(&ids[i], NULL, run, &work[i]);
    }
    struct rusage before, after;
    while (now() < start_at) usleep(100);
    getrusage(RUSAGE_SELF, &before);
    int64_t done = 0;
    for (int i = 0; i < threads; i++) {
        pthread_join(ids[i], NULL);
        done += work[i].done;
    }
    double took = (now() - start_at) / 1e9;
    getrusage(RUSAGE_SELF, &after);
    double cpu = (after.ru_utime.tv_sec - before.ru_utime.tv_sec + after.ru_stime.tv_sec - before.ru_stime.tv_sec)
        + (after.ru_utime.tv_usec - before.ru_utime.tv_usec + after.ru_stime.tv_usec - before.ru_stime.tv_usec) / 1e6;
    int64_t seen = 0, half = -1, high = -1, answers = done / pipelined;
    for (int us = 0; us < SLOTS; us++) {
        for (int i = 0; i < threads; i++) seen += work[i].took[us];
        if (half < 0 && seen * 2 >= answers) half = us;
        if (high < 0 && seen * 100 >= answers * 99) high = us;
    }
    printf("{\"per_second\":%.0f,\"p50_us\":%lld,\"p99_us\":%lld,\"load_cpu\":%.2f}\n", done / took, (long long)half, (long long)high, cpu / took / threads);
    return 0;
}
