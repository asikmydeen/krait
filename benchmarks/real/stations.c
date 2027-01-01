/* The program of stations.snru in C: the same steps, table and threads. */
#include <fcntl.h>
#include <pthread.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>

enum { SLOTS = 65536, CHUNK = 1048576 };

typedef struct { char* name; int64_t length, hash, low, high, total, count; } Station;
typedef struct { Station* stations; int64_t length, room; int32_t* slots; } Table;

static void stop(const char* why) {
    fprintf(stderr, "error: %s\n", why);
    exit(1);
}

static void* get(void* p) {
    if (!p) stop("out of memory");
    return p;
}

static Table new_table(void) { return (Table){NULL, 0, 0, get(calloc(SLOTS, sizeof(int32_t)))}; }

static bool is_name(const Station* s, const uint8_t* b, int64_t n) {
    if (s->length != n) return false;
    for (int64_t i = 0; i < n; i++)
        if ((uint8_t)s->name[i] != b[i]) return false;
    return true;
}

static int64_t find(Table* t, int64_t hash, const uint8_t* b, int64_t n) {
    for (int64_t slot = hash & (SLOTS - 1);; slot = (slot + 1) & (SLOTS - 1)) {
        int64_t i = t->slots[slot] - 1;
        if (i < 0) {
            if (t->length >= SLOTS / 2) stop("too many names");
            if (t->length == t->room) {
                t->room = t->room ? t->room * 2 : 16;
                t->stations = get(realloc(t->stations, t->room * sizeof(Station)));
            }
            char* name = get(malloc(n + 1));
            memcpy(name, b, n);
            name[n] = 0;
            t->stations[t->length++] = (Station){name, n, hash, 999, -999, 0, 0};
            t->slots[slot] = t->length;
            return t->length - 1;
        }
        if (t->stations[i].hash == hash && is_name(&t->stations[i], b, n)) return i;
    }
}

static void add(Table* t, int64_t i, int64_t low, int64_t high, int64_t total, int64_t count) {
    Station* s = &t->stations[i];
    if (low < s->low) s->low = low;
    if (high > s->high) s->high = high;
    s->total += total;
    s->count += count;
}

static void read_lines(Table* t, const uint8_t* b, int64_t from, int64_t to, int64_t end) {
    int64_t at = from;
    while (at < to && at < end) {
        int64_t start = at, hash = 2166136261;
        uint8_t c = b[at];
        while (c != ';') {
            hash = (hash ^ c) * 16777619 & 0xFFFFFFFF;
            c = b[++at];
        }
        int64_t n = at - start;
        at++;
        bool minus = b[at] == '-';
        if (minus) at++;
        int64_t value = 0;
        for (c = b[at]; c != '\n'; c = b[++at])
            if (c != '.') value = value * 10 + (c - '0');
        at++;
        if (minus) value = -value;
        add(t, find(t, hash, b + start, n), value, value, value, 1);
    }
}

static Table scan(int fd, int64_t from, int64_t to) {
    Table table = new_table();
    uint8_t* chunk = get(malloc(CHUNK));
    int64_t at = from > 0 ? from - 1 : 0;
    bool skip = from > 0;
    while (at < to) {
        int64_t end = pread(fd, chunk, CHUNK, at), start = 0;
        while (end > 0 && chunk[end - 1] != '\n') end--;
        if (end <= 0) stop("a line has no end, or is too long");
        if (skip) {
            while (chunk[start] != '\n') start++;
            start++;
            skip = false;
        }
        read_lines(&table, chunk, start, to - at, end);
        at += end;
    }
    free(chunk);
    return table;
}

typedef struct { int fd; int64_t from, to, threads; Table table; } Part;

static void* scan_part(void* p);

static Table scan_all(int fd, int64_t from, int64_t to, int64_t threads) {
    if (threads < 2) return scan(fd, from, to);
    int64_t middle = from + (to - from) / threads * (threads / 2);
    Part first = {fd, from, middle, threads / 2, {0}};
    pthread_t t;
    if (pthread_create(&t, NULL, scan_part, &first)) stop("cannot start a thread");
    Table rest = scan_all(fd, middle, to, threads - threads / 2);
    pthread_join(t, NULL);
    for (int64_t k = 0; k < rest.length; k++) {
        Station* s = &rest.stations[k];
        add(&first.table, find(&first.table, s->hash, (uint8_t*)s->name, s->length), s->low, s->high, s->total, s->count);
        free(s->name);
    }
    free(rest.stations);
    free(rest.slots);
    return first.table;
}

static void* scan_part(void* p) {
    Part* part = p;
    part->table = scan_all(part->fd, part->from, part->to, part->threads);
    return NULL;
}

static int by_name(const void* a, const void* b) { return strcmp(((const Station*)a)->name, ((const Station*)b)->name); }

static void show(int64_t tenths) { printf("%s%lld.%lld", tenths < 0 ? "-" : "", llabs(tenths) / 10, llabs(tenths) % 10); }

int main(int argc, char** argv) {
    if (argc < 2) stop("usage: stations FILE [THREADS]");
    int fd = open(argv[1], O_RDONLY);
    int64_t size = lseek(fd, 0, SEEK_END);
    if (fd < 0 || size < 0) stop("cannot read the file");
    Table table = scan_all(fd, 0, size, argc > 2 ? atoll(argv[2]) : 1);
    qsort(table.stations, table.length, sizeof(Station), by_name);
    for (int64_t i = 0; i < table.length; i++) {
        Station* s = &table.stations[i];
        printf("%s=", s->name);
        show(s->low);
        printf("/");
        show((s->total * 2 + s->count + 2000 * s->count) / (s->count * 2) - 1000);
        printf("/");
        show(s->high);
        printf("\n");
    }
    return 0;
}
