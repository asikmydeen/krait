/* Asks a server for as much as it can answer, and measures it.
 *
 *     load PORT THREADS CONNECTIONS SECONDS METHOD PATH [BODY]
 *
 * Each connection waits for its answer before it asks again. A `#` in the path is
 * a random number from 1 to 10000. Prints one line of JSON. */
#include <arpa/inet.h>
#include <netinet/tcp.h>
#include <poll.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/socket.h>
#include <time.h>
#include <unistd.h>

enum { SLOTS = 100000, ANSWER = 65536 };  /* latencies in steps of a microsecond */

typedef struct { int fd; int64_t start; int have; char answer[ANSWER]; } Connection;
typedef struct { int n; uint32_t random; int64_t done, wrong; uint32_t* took; } Work;

static int port;
static int64_t deadline;
static const char *method, *path, *body = "";

static int64_t now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return t.tv_sec * INT64_C(1000000000) + t.tv_nsec;
}

static void ask(Work* w, Connection* c) {
    char target[256], request[4096];
    const char* mark = strchr(path, '#');
    if (mark) {
        w->random ^= w->random << 13, w->random ^= w->random >> 17, w->random ^= w->random << 5;
        snprintf(target, sizeof target, "%.*s%u%s", (int)(mark - path), path, w->random % 10000 + 1, mark + 1);
    } else {
        snprintf(target, sizeof target, "%s", path);
    }
    int n = snprintf(request, sizeof request, "%s %s HTTP/1.1\r\nHost: 127.0.0.1\r\nUser-Agent: load\r\nAccept: */*\r\n", method, target);
    if (*body) n += snprintf(request + n, sizeof request - n, "Content-Type: application/json\r\nContent-Length: %zu\r\n", strlen(body));
    n += snprintf(request + n, sizeof request - n, "\r\n%s", body);
    c->have = 0;
    c->start = now();
    if (send(c->fd, request, n, 0) != n) w->wrong++;
}

/* Whether the answer is complete. */
static int complete(Connection* c) {
    c->answer[c->have] = 0;
    char* end = strstr(c->answer, "\r\n\r\n");
    char* length = strcasestr(c->answer, "\r\ncontent-length:");
    return end && length && length < end && c->have >= end + 4 - c->answer + atoi(length + 17);
}

static void* run(void* p) {
    Work* w = p;
    Connection* all = calloc(w->n, sizeof *all);
    struct pollfd* waits = calloc(w->n, sizeof *waits);
    for (int i = 0; i < w->n; i++) {
        struct sockaddr_in to = {.sin_family = AF_INET, .sin_port = htons(port), .sin_addr.s_addr = htonl(INADDR_LOOPBACK)};
        int on = 1;
        all[i].fd = socket(AF_INET, SOCK_STREAM, 0);
        setsockopt(all[i].fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof on);
        if (connect(all[i].fd, (struct sockaddr*)&to, sizeof to)) perror("connect"), exit(1);
        waits[i] = (struct pollfd){all[i].fd, POLLIN, 0};
        ask(w, &all[i]);
    }
    while (now() < deadline) {
        poll(waits, w->n, 100);
        for (int i = 0; i < w->n; i++) {
            if (!waits[i].revents) continue;
            Connection* c = &all[i];
            ssize_t n = recv(c->fd, c->answer + c->have, ANSWER - 1 - c->have, 0);
            if (n <= 0) fprintf(stderr, "error: the server closed a connection\n"), exit(1);
            c->have += n;
            if (!complete(c)) continue;
            int64_t us = (now() - c->start) / 1000;
            w->took[us < SLOTS ? us : SLOTS - 1]++;
            w->done++;
            if (c->answer[9] != '2') w->wrong++;
            ask(w, c);
        }
    }
    return NULL;
}

int main(int argc, char** argv) {
    if (argc < 7) return fprintf(stderr, "usage: load PORT THREADS CONNECTIONS SECONDS METHOD PATH [BODY]\n"), 1;
    port = atoi(argv[1]);
    int threads = atoi(argv[2]), connections = atoi(argv[3]);
    double seconds = atof(argv[4]);
    method = argv[5];
    path = argv[6];
    if (argc > 7) body = argv[7];
    pthread_t ids[threads];
    Work work[threads];
    int64_t start = now();
    deadline = start + (int64_t)(seconds * 1e9);
    for (int i = 0; i < threads; i++) {
        work[i] = (Work){connections / threads, 2463534242u + i * 7919, 0, 0, calloc(SLOTS, sizeof(uint32_t))};
        pthread_create(&ids[i], NULL, run, &work[i]);
    }
    int64_t done = 0, wrong = 0;
    for (int i = 0; i < threads; i++) {
        pthread_join(ids[i], NULL);
        done += work[i].done;
        wrong += work[i].wrong;
    }
    double took = (now() - start) / 1e9;
    int64_t seen = 0, half = -1, high = -1;
    for (int us = 0; us < SLOTS; us++) {
        for (int i = 0; i < threads; i++) seen += work[i].took[us];
        if (half < 0 && seen * 2 >= done) half = us;
        if (high < 0 && seen * 100 >= done * 99) high = us;
    }
    printf("{\"per_second\":%.0f,\"p50_us\":%lld,\"p99_us\":%lld,\"wrong\":%lld}\n", done / took, (long long)half, (long long)high, (long long)wrong);
    return 0;
}
