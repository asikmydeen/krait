/* Connections over TCP and Unix sockets, and what else `std::net` and `std::http` need from
   the system: files to send, signals and processes. A descriptor here never blocks: what
   would have to wait goes through its `saanru_watch`, so that other tasks go on. In a page only what is
   about bytes is from here, and the rest from `web_net.c`. */
#ifndef __wasi__
#include <arpa/inet.h>
#include <limits.h>
#include <netdb.h>
#include <netinet/in.h>
#include <netinet/tcp.h>
#include <sys/mman.h>
#include <sys/socket.h>
#include <sys/uio.h>
#include <sys/un.h>
#ifdef __APPLE__
/* A phone has no header for the other one. */
#define getentropy(to, n) (arc4random_buf(to, n), 0)
#elif !defined(__linux__)
#include <sys/random.h>
#else
#include <sys/sendfile.h>
/* Only declared with _GNU_SOURCE. */
extern int accept4(int fd, struct sockaddr* from, socklen_t* size, int flags);
extern int getentropy(void* to, size_t n);
#endif
#ifdef MSG_NOSIGNAL
#define SAANRU_NET_QUIET MSG_NOSIGNAL
#else
#define SAANRU_NET_QUIET 0
#endif

/* What a read or a wait gives instead of a count. */
enum { SAANRU_NET_FAILED = -1, SAANRU_NET_LATE = -2, SAANRU_NET_BLOCKS = -3 };

typedef struct saanru_net saanru_net;
/* What stands between a descriptor and who uses it, such as TLS. */
typedef struct {
    int64_t (*read)(saanru_net* s, void* to, int64_t most);
    int64_t (*write)(saanru_net* s, const char* from, int64_t n);
    bool (*holds)(saanru_net* s);        /* whether it has something to read already */
    void (*finish)(saanru_net* s);       /* says that nothing more is written */
    void (*free)(saanru_net* s);
} saanru_net_layer;

/* The connections of a server. */
typedef struct saanru_crowd {
    int64_t owners, open, most;
    bool stopping;
    saanru_net* idle;                    /* those that wait for a request */
    saanru_net* door;                    /* where new ones come from */
    saanru_queue room, empty;            /* tasks that wait for either */
    int32_t* counts;                    /* how many each worker has, in memory that all share */
    int64_t me, workers;
} saanru_crowd;

struct saanru_net {
    saanru_watch watch;                  /* its `fd` is -1 once it is closed */
    int64_t owners;
    int64_t patience[2];                /* how long one wait may take to read, and to write, in ms, or -1 */
    int64_t until;                      /* when everything has to be over, in ns, or 0 */
    const saanru_net_layer* layer;
    void* inner;
    saanru_queue writers;                /* tasks whose text comes after what is being written */
    bool writing;
    bool broken;                        /* a part of some text has gone out, but not the rest */
    pid_t maker;                        /* of a Unix socket that listens, and its name */
    char* path;
    saanru_crowd* crowd;
    saanru_net *next, *prev;             /* among the idle ones */
    union { struct sockaddr any; struct sockaddr_in v4; struct sockaddr_in6 v6; } other;
};

#endif

/* ---- A function of Saanru, kept where its type does not show. */
typedef struct { int64_t owners; void (*f)(void); void* env; void (*drop)(void*); } saanru_net_function;
static void* saanru_net_function_new(void (*f)(void), void* env, void (*drop)(void*)) {
    saanru_net_function* k = (saanru_net_function*)malloc(sizeof *k);
    if (!k) saanru_no_memory();
    k->owners = 1;
    k->f = f;
    k->env = env;
    k->drop = drop;
    return k;
}
static void saanru_net_function_share(void* function) { ((saanru_net_function*)function)->owners++; }
static void saanru_net_function_free(void* function) {
    saanru_net_function* k = (saanru_net_function*)function;
    if (--k->owners) return;
    if (k->env && SAANRU_RC_DEC((saanru_hdr*)k->env)) k->drop(k->env);
    free(k);
}
/* For a copy of the function, which counts as an owner of what it uses. */
static saanru_net_function* saanru_net_function_get(void* function) {
    saanru_net_function* k = (saanru_net_function*)function;
    if (k->env) SAANRU_RC_INC((saanru_hdr*)k->env);
    return k;
}

/* ---- What went wrong last. Read right after a call that failed. */
static SAANRU_PER_THREAD char saanru_net_said[1024];
static void saanru_net_say(const char* doing, const char* what, const char* why) {
    snprintf(saanru_net_said, sizeof saanru_net_said, "cannot %s %.600s: %s", doing, what, why);
}
static saanru_string saanru_net_why(void) { return saanru_string_from(saanru_net_said, (int64_t)strlen(saanru_net_said)); }

#ifndef __wasi__
/* An address as text, such as `127.0.0.1:80` or `[::1]:80`. */
static void saanru_net_name(const struct sockaddr* a, char* out, size_t room) {
    char host[INET6_ADDRSTRLEN] = "";
    if (a->sa_family == AF_INET) {
        const struct sockaddr_in* v4 = (const struct sockaddr_in*)(const void*)a;
        inet_ntop(AF_INET, &v4->sin_addr, host, sizeof host);
        snprintf(out, room, "%s:%d", host, ntohs(v4->sin_port));
    } else if (a->sa_family == AF_INET6) {
        const struct sockaddr_in6* v6 = (const struct sockaddr_in6*)(const void*)a;
        inet_ntop(AF_INET6, &v6->sin6_addr, host, sizeof host);
        snprintf(out, room, "[%s]:%d", host, ntohs(v6->sin6_port));
    } else {
        snprintf(out, room, "a unix socket");
    }
}
/* The last thing that a function does which waited in vain: the task may have to stop here. */
static void saanru_net_mind(void) { if (saanru_here) saanru_task_mind(saanru_here); }
static void saanru_net_fail(saanru_net* s, const char* doing, int64_t code) {
    char name[80], late[80];
    int64_t patience = s->patience[strncmp(doing, "read", 4) != 0];
    saanru_net_name(&s->other.any, name, sizeof name);
    int error = errno;
    if (code == SAANRU_NET_LATE) {
        if (s->until && saanru_task_now() >= s->until) snprintf(late, sizeof late, "it took too long");
        else if (patience >= 0) snprintf(late, sizeof late, "nothing happened for %lld ms", (long long)patience);
        else snprintf(late, sizeof late, "it took too long");
    }
    saanru_net_say(doing, name, code == SAANRU_NET_LATE ? late : s->watch.fd < 0 ? "the connection is closed" : strerror(error));
    saanru_net_mind();
}

/* ---- Descriptors. */
static saanru_net* saanru_net_new(int fd) {
    saanru_net* s = (saanru_net*)calloc(1, sizeof *s);
    if (!s) saanru_no_memory();
    saanru_watch_open(&s->watch, fd);
    s->owners = 1;
    s->patience[0] = s->patience[1] = -1;
    return s;
}

static void saanru_net_prepare(int fd, bool tcp) {
    int on = 1;
    fcntl(fd, F_SETFL, fcntl(fd, F_GETFL) | O_NONBLOCK);
    fcntl(fd, F_SETFD, FD_CLOEXEC);
#ifdef SO_NOSIGPIPE
    setsockopt(fd, SOL_SOCKET, SO_NOSIGPIPE, &on, sizeof on);
#endif
    if (tcp) setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof on);
}

static void saanru_crowd_free(void* crowd) {
    saanru_crowd* c = (saanru_crowd*)crowd;
    if (--c->owners == 0) free(c);
}
static void saanru_net_leave(saanru_net* s) {
    saanru_crowd* c = s->crowd;
    if (!c) return;
    s->crowd = NULL;
    c->open--;
    if (c->counts) __atomic_store_n(&c->counts[c->me], (int32_t)c->open, __ATOMIC_RELAXED);
    if (c->room.first) saanru_task_wake(saanru_here, c->room.first);
    if (!c->open) saanru_task_wake_all(saanru_here, &c->empty);
    saanru_crowd_free(c);
}

/* If something has come that nobody has read, Linux tells the other side that the connection broke, which loses what that has not read yet. With TLS 1.3 a server always says
   something that is not for the program, so a client that only writes would lose the end of it. */
static void saanru_net_discard(int fd) {
    char rest[4096];
    for (int i = 0; i < 256 && recv(fd, rest, sizeof rest, MSG_DONTWAIT) > 0; i++) {}
}
static void saanru_net_close(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    int fd = s->watch.fd;
    if (fd < 0) return;
    if (s->layer) {
        s->layer->free(s);
        saanru_net_discard(fd);
    }
    s->layer = NULL;
    saanru_watch_close(&s->watch);
    s->watch.fd = -1;
    close(fd);
    /* A process that was forked later does not take the name away from the others. */
    if (s->path && s->maker == getpid()) unlink(s->path);
    free(s->path);
    s->path = NULL;
    saanru_net_leave(s);
}
/* Ends a connection so that the other side sees that it is not as it should be. */
static void saanru_net_break(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    struct linger now = { 1, 0 };
    if (s->watch.fd >= 0) setsockopt(s->watch.fd, SOL_SOCKET, SO_LINGER, &now, sizeof now);
    s->broken = true;
    saanru_net_close(s);
}
static void saanru_net_share(void* socket) { ((saanru_net*)socket)->owners++; }
static void saanru_net_free(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    if (--s->owners) return;
    saanru_net_close(s);
    free(s);
}
static bool saanru_net_failed(void* socket) { return socket == NULL; }
static bool saanru_net_is_open(void* socket) { return socket && ((saanru_net*)socket)->watch.fd >= 0; }
static void saanru_net_patience(void* socket, int64_t read_ms, int64_t write_ms) {
    saanru_net* s = (saanru_net*)socket;
    s->patience[0] = read_ms < 0 ? -1 : saanru_min_i(read_ms, INT64_C(1000000000000));
    s->patience[1] = write_ms < 0 ? -1 : saanru_min_i(write_ms, INT64_C(1000000000000));
}
/* Everything has to be done within `ms` from now, unless that is negative. */
static void saanru_net_deadline(void* socket, int64_t ms) {
    ((saanru_net*)socket)->until = ms < 0 ? 0 : saanru_task_now() + saanru_min_i(ms, INT64_C(1000000000000)) * 1000000;
}
static saanru_string saanru_net_peer(void* socket) {
    char name[80];
    saanru_net_name(&((saanru_net*)socket)->other.any, name, sizeof name);
    return saanru_string_from(name, (int64_t)strlen(name));
}

/* Waits until `s` can be read or written: 0, or why not. */
static int64_t saanru_net_wait(saanru_net* s, bool write) {
    int64_t until = s->until, patience = s->patience[write];
    if (until || patience >= 0) {
        int64_t now = saanru_task_now();
        if (until && now >= until) return SAANRU_NET_LATE;
        int64_t end = now + patience * 1000000;
        if (patience >= 0 && (!until || end < until)) until = end;
    }
    if (!saanru_watch_wait(&s->watch, write, until)) return SAANRU_NET_LATE;
    if (s->watch.fd < 0) { errno = EBADF; return SAANRU_NET_FAILED; }
    return 0;
}

/* One system call at most. When the last one took all there was, not even that. */
static int64_t saanru_net_try_read(saanru_net* s, void* to, int64_t most) {
    saanru_watch* w = &s->watch;
    if ((w->known & 1) && !(w->ready & 1)) return SAANRU_NET_BLOCKS;
    for (;;) {
        ssize_t n = recv(w->fd, to, (size_t)most, 0);
        if (n >= 0) {
            if (n > 0 && n < most && !w->ended) w->ready &= ~1;
            return n;
        }
        if (errno == EINTR) continue;
        if (errno != EAGAIN && errno != EWOULDBLOCK) return SAANRU_NET_FAILED;
        w->ready &= ~1;
        return SAANRU_NET_BLOCKS;
    }
}

/* Up to `most` bytes: how many, 0 at the end, or below 0 for what went wrong. */
static int64_t saanru_net_read(void* socket, void* to, int64_t most) {
    saanru_net* s = (saanru_net*)socket;
    int64_t n;
    if (s->layer) {
        n = s->layer->read(s, to, most);
    } else {
        while ((n = saanru_net_try_read(s, to, most)) == SAANRU_NET_BLOCKS)
            if ((n = saanru_net_wait(s, false)) < 0) break;
    }
    if (n < 0) saanru_net_fail(s, "read from", n);
    return n;
}

/* The same as text of its own. No task keeps this memory while it waits. */
static saanru_string saanru_net_take(void* socket, int64_t most) {
    static SAANRU_PER_THREAD char part[65536];
    if (most > (int64_t)sizeof part) most = sizeof part;
    int64_t n = saanru_net_read(socket, part, most);
    if (n >= 0) saanru_net_said[0] = 0;
    return n > 0 ? saanru_string_from(part, n) : saanru_string_new();
}
static bool saanru_net_went_well(void) { return saanru_net_said[0] == 0; }

static int64_t saanru_net_try_write(saanru_net* s, struct iovec* parts, int count) {
    struct msghdr m;
    memset(&m, 0, sizeof m);
    m.msg_iov = parts;
    m.msg_iovlen = count;
    for (;;) {
        ssize_t n = sendmsg(s->watch.fd, &m, SAANRU_NET_QUIET);
        if (n >= 0) return n;
        if (errno == EINTR) continue;
        if (errno != EAGAIN && errno != EWOULDBLOCK) return SAANRU_NET_FAILED;
        s->watch.ready &= ~2;
        return SAANRU_NET_BLOCKS;
    }
}

/* Text of several tasks goes out one after the other. */
static void saanru_net_begin(saanru_net* s) {
    while (s->writing) {
        saanru_loop* l = saanru_loop_get();
        saanru_queue_put(&s->writers, l->now);
        saanru_task_park(l);
        /* A task that has to stop lets the next one have its turn. */
        if (!s->writing && l->now->doomed && s->writers.first) saanru_task_wake(l, s->writers.first);
        saanru_task_mind(l);
    }
    s->writing = true;
}
static void saanru_net_end(saanru_net* s) {
    s->writing = false;
    if (s->writers.first) saanru_task_wake(saanru_here, s->writers.first);
}

/* All of `a`, and then all of `b`: 0, or what went wrong. */
static int64_t saanru_net_write_turn(saanru_net* s, saanru_str a, saanru_str b) {
    if (s->broken) { errno = EPIPE; return SAANRU_NET_FAILED; }
    if (s->watch.fd < 0) return SAANRU_NET_FAILED;
    if (s->layer) {
        int64_t n = a.len ? s->layer->write(s, a.ptr, a.len) : 0;
        if (n < 0 || !b.len) return n;
        if (!s->layer) { errno = EPIPE; return SAANRU_NET_FAILED; }
        return s->layer->write(s, b.ptr, b.len);
    }
    struct iovec parts[2] = { { (void*)(uintptr_t)a.ptr, (size_t)a.len }, { (void*)(uintptr_t)b.ptr, (size_t)b.len } };
    int64_t left = a.len + b.len;
    while (left > 0) {
        int first = parts[0].iov_len ? 0 : 1;
        int64_t n = saanru_net_try_write(s, parts + first, first || !parts[1].iov_len ? 1 : 2);
        if (n == SAANRU_NET_BLOCKS && (n = saanru_net_wait(s, true)) == 0) continue;
        if (n < 0) return n;
        left -= n;
        for (int i = 0; i < 2; i++) {
            size_t part = (size_t)n < parts[i].iov_len ? (size_t)n : parts[i].iov_len;
            if (part) parts[i].iov_base = (char*)parts[i].iov_base + part;
            parts[i].iov_len -= part;
            n -= (int64_t)part;
        }
    }
    return 0;
}
static bool saanru_net_write(void* socket, saanru_str a, saanru_str b) {
    saanru_net* s = (saanru_net*)socket;
    saanru_net_begin(s);
    int64_t n = saanru_net_write_turn(s, a, b);
    if (n < 0) s->broken = true;
    saanru_net_end(s);
    if (n < 0) saanru_net_fail(s, "write to", n);
    return n == 0;
}

/* Nothing more is written; the other side can still answer. */
static void saanru_net_shutdown(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    if (s->watch.fd < 0) return;
    saanru_net_begin(s);
    if (s->layer && !s->broken) s->layer->finish(s);
    if (s->watch.fd >= 0) shutdown(s->watch.fd, SHUT_WR);
    s->broken = true;
    saanru_net_end(s);
}

/* ---- Addresses. */
typedef struct {
    char host[256], port[8];
    const char* path;                   /* of a Unix socket */
    char text[300];
    bool passive;
    int error;
    struct addrinfo* all;
} saanru_net_place;

static bool saanru_net_split(saanru_str address, saanru_net_place* p, const char* doing) {
    memset(p, 0, sizeof *p);
    if (address.len >= (int64_t)sizeof p->text || memchr(address.ptr, 0, (size_t)address.len)) {
        saanru_net_say(doing, "an address of that length", "it is too long, or has a zero in it");
        return false;
    }
    saanru_copy(p->text, address.ptr, (size_t)address.len);
    if (strncmp(p->text, "unix:", 5) == 0 && p->text[5]) { p->path = p->text + 5; return true; }
    const char* colon = strrchr(p->text, ':');
    const char* from = p->text;
    const char* to = colon;
    if (colon && p->text[0] == '[') { from++; to = colon > from && colon[-1] == ']' ? colon - 1 : NULL; }
    else if (colon && memchr(from, ':', (size_t)(colon - from))) to = NULL;
    char* end = NULL;
    long port = colon && colon[1] >= '0' && colon[1] <= '9' ? strtol(colon + 1, &end, 10) : -1;
    if (!to || to == from || to - from >= (long)sizeof p->host || port < 0 || port > 65535 || *end) {
        saanru_net_say(doing, p->text[0] ? p->text : "an empty address", colon == p->text
            ? "the host is missing; write `127.0.0.1` before the `:` for this machine alone, or `0.0.0.0` for every network it is in"
            : "that is no address; write `127.0.0.1:8080`, `[::1]:8080`, `example.com:80` or `unix:/path`");
        return false;
    }
    memcpy(p->host, from, (size_t)(to - from));
    snprintf(p->port, sizeof p->port, "%ld", port);
    return true;
}

static void saanru_net_look_up(void* place) {
    saanru_net_place* p = (saanru_net_place*)place;
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_socktype = SOCK_STREAM;
    p->error = getaddrinfo(p->host, p->port, &hints, &p->all);
}
/* All addresses of a name. Asking for one takes a while, so a thread does that. */
static bool saanru_net_find(saanru_net_place* p, const char* doing) {
    struct addrinfo hints;
    memset(&hints, 0, sizeof hints);
    hints.ai_socktype = SOCK_STREAM;
    hints.ai_flags = AI_NUMERICHOST | AI_NUMERICSERV;
    if (getaddrinfo(p->host, p->port, &hints, &p->all) == 0) return true;
    saanru_task_errand(saanru_net_look_up, p);
    if (p->error == 0) return true;
    saanru_net_say(doing, p->text, p->error == EAI_NONAME ? "no address is known for this name" : gai_strerror(p->error));
    return false;
}

static bool saanru_net_unix(const char* path, struct sockaddr_un* to, const char* doing, const char* text) {
    memset(to, 0, sizeof *to);
    to->sun_family = AF_UNIX;
    if (strlen(path) >= sizeof to->sun_path) {
        saanru_net_say(doing, text, "the path of a unix socket has at most 100 bytes");
        return false;
    }
    strcpy(to->sun_path, path);
    return true;
}

/* ---- Listening. With `apart`, others can listen on the same port, and the system deals
   connections out between them. */
static saanru_net* saanru_net_bind(const struct sockaddr* at, socklen_t size, bool apart, const char* text) {
    int on = 1, off = 0;
    bool tcp = at->sa_family != AF_UNIX;
    int fd = socket(at->sa_family, SOCK_STREAM, 0);
    if (fd >= 0) {
        saanru_net_prepare(fd, tcp);
        if (tcp) setsockopt(fd, SOL_SOCKET, SO_REUSEADDR, &on, sizeof on);
        if (at->sa_family == AF_INET6) setsockopt(fd, IPPROTO_IPV6, IPV6_V6ONLY, &off, sizeof off);
#ifdef SO_REUSEPORT
        if (tcp && apart) setsockopt(fd, SOL_SOCKET, SO_REUSEPORT, &on, sizeof on);
#endif
        if (bind(fd, at, size) == 0 && listen(fd, 4096) == 0) {
            saanru_net* s = saanru_net_new(fd);
            socklen_t room = sizeof s->other;
            if (tcp) getsockname(fd, &s->other.any, &room);
            return s;
        }
    }
    (void)apart;
    saanru_net_say("listen on", text, strerror(errno));
    if (fd >= 0) close(fd);
    return NULL;
}

static void* saanru_net_listen(saanru_str address, bool apart) {
    saanru_net_place p;
    if (!saanru_net_split(address, &p, "listen on")) return NULL;
    if (p.path) {
        struct sockaddr_un at;
        if (!saanru_net_unix(p.path, &at, "listen on", p.text)) return NULL;
        /* A name that nobody listens on any more is left over from a program that crashed. The
           question is of another kind than the socket, so whoever does listen hears nothing. */
        struct stat st;
        if (lstat(p.path, &st) == 0 && S_ISSOCK(st.st_mode)) {
            int fd = socket(AF_UNIX, SOCK_DGRAM, 0);
            if (fd >= 0 && connect(fd, (struct sockaddr*)&at, sizeof at) != 0 && errno == ECONNREFUSED) unlink(p.path);
            if (fd >= 0) close(fd);
        }
        saanru_net* s = saanru_net_bind((struct sockaddr*)&at, sizeof at, apart, p.text);
        if (s) {
            s->path = strdup(p.path);
            s->maker = getpid();
        }
        return s;
    }
    if (!saanru_net_find(&p, "listen on")) return NULL;
    saanru_net* s = NULL;
    /* A name such as `localhost` stands for both kinds. The older one works for everybody. */
    for (int family = 0; family < 2 && !s; family++)
        for (struct addrinfo* a = p.all; a && !s; a = a->ai_next)
            if ((a->ai_family == AF_INET) == !family) s = saanru_net_bind(a->ai_addr, a->ai_addrlen, apart, p.text);
    freeaddrinfo(p.all);
    return s;
}

static int64_t saanru_net_port(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    return s->other.any.sa_family == AF_INET ? ntohs(s->other.v4.sin_port) : s->other.any.sa_family == AF_INET6 ? ntohs(s->other.v6.sin6_port) : 0;
}

/* A connection that is there already, or NULL and in `code` why there is none. A client that
   is gone before it is let in is no error. */
static saanru_net* saanru_net_try_accept(saanru_net* s, int64_t* code) {
    struct sockaddr_storage from;
    for (;;) {
        socklen_t size = sizeof from;
        memset(&from, 0, sizeof from);
#ifdef __linux__
        int fd = accept4(s->watch.fd, (struct sockaddr*)&from, &size, SOCK_NONBLOCK | SOCK_CLOEXEC);
#else
        int fd = accept(s->watch.fd, (struct sockaddr*)&from, &size);
#endif
        if (fd >= 0) {
            bool tcp = from.ss_family == AF_INET || from.ss_family == AF_INET6;
#ifdef __linux__
            int on = 1;
            if (tcp) setsockopt(fd, IPPROTO_TCP, TCP_NODELAY, &on, sizeof on);
#else
            saanru_net_prepare(fd, tcp);
#endif
            saanru_net* c = saanru_net_new(fd);
            if (tcp) memcpy(&c->other, &from, sizeof c->other);
            return c;
        }
        switch (errno) {
        case EAGAIN:
#if EAGAIN != EWOULDBLOCK
        case EWOULDBLOCK:
#endif
            s->watch.ready &= ~1;
            *code = SAANRU_NET_BLOCKS;
            return NULL;
        case EMFILE: case ENFILE: case ENOBUFS: case ENOMEM: case EBADF: case EINVAL: case ENOTSOCK: case EOPNOTSUPP:
            *code = SAANRU_NET_FAILED;
            return NULL;
        default:
            break;
        }
    }
}

/* The next connection, or NULL. */
static void* saanru_net_accept(void* listener) {
    saanru_net* s = (saanru_net*)listener;
    int64_t code = s->watch.fd < 0 ? SAANRU_NET_FAILED : 0;
    while (code == 0) {
        saanru_net* c = saanru_net_try_accept(s, &code);
        if (c) return c;
        if (code != SAANRU_NET_BLOCKS) break;
        /* What was printed until here, such as the port, somebody may wait for. */
        fflush(stdout);
        code = saanru_net_wait(s, false);
    }
    saanru_net_fail(s, "accept on", code);
    return NULL;
}

/* ---- Connecting. */
/* Opens a non-blocking candidate. A pending one has to become writable before SO_ERROR
   says what happened. Until a winner is chosen these sockets belong only to this task. */
static saanru_net* saanru_net_start(const struct sockaddr* to, socklen_t size, int* error) {
    int fd = socket(to->sa_family, SOCK_STREAM, 0);
    if (fd < 0) { *error = errno; return NULL; }
    bool tcp = to->sa_family != AF_UNIX;
    saanru_net_prepare(fd, tcp);
    *error = connect(fd, to, size) == 0 ? 0 : errno;
    if (*error && *error != EINPROGRESS && *error != EINTR) { close(fd); return NULL; }
    saanru_net* s = saanru_net_new(fd);
    if (tcp && size <= sizeof s->other) memcpy(&s->other, to, size);
    return s;
}

static int saanru_net_connected(saanru_net* s) {
    if (s->watch.registration_error) return s->watch.registration_error;
    int error = 0;
    socklen_t room = sizeof error;
    return getsockopt(s->watch.fd, SOL_SOCKET, SO_ERROR, &error, &room) < 0 ? errno : error;
}

/* Tries the addresses in their order, at most four at the same time. The next one begins when one was refused, or after
   250 ms, and sooner if there are many addresses or there is little time. When all four are in use, the oldest one but
   the first gives way: only the first has all of the time. Who gave way is behind all others in the line, and is
   tried again, as the answer may only be slow. It has to get more time than before, or that would be
   for nothing: twice as much, or what there is for each when no other round fits before `end`.
   An address that refuses is out for good. This needs no other task and no thread. */
typedef struct { struct addrinfo* to; int64_t had; } saanru_net_turn; /* and for how long it was tried */
typedef struct { saanru_net* s; saanru_net_turn turn; int64_t since, until; } saanru_net_try;

/* So long one that was tried before can be tried again, if `waiting` others wait as well. */
static int64_t saanru_net_turn_time(int64_t had, int64_t waiting, int64_t left) {
    int64_t twice = had < INT64_MAX / 4 ? 2 * had : had, rounds = (waiting + 2) / 3 + 1;
    return left && twice > left / rounds / 3 ? left / rounds : twice;
}

static saanru_net* saanru_net_race(struct addrinfo* all, int64_t end, int* error) {
    enum { MOST = 4, FEW = 16 };
    saanru_net_try pending[MOST];
    saanru_net_turn few[FEW], *line = few;
    int64_t room = 0, first = 0, waiting = 0, fresh, launch = 0;
    int count = 0;
    for (struct addrinfo* a = all; a; a = a->ai_next) room++;
    if (room > FEW && !(line = (saanru_net_turn*)malloc((size_t)room * sizeof *line))) saanru_no_memory();
    for (struct addrinfo* a = all; a; a = a->ai_next) line[waiting++] = (saanru_net_turn){ a, 0 };
    fresh = waiting;
    saanru_loop* l = saanru_loop_get();
    saanru_task* me = l->now;
    saanru_net* winner = NULL;
    while (waiting || count) {
        if (me->doomed && !me->ending) { *error = ECANCELED; break; }
        int64_t now = saanru_task_now();
        if (fresh < room && end && now >= end) { *error = ETIMEDOUT; break; }
        for (int i = 0; i < count;) {
            saanru_net* s = pending[i].s;
            if (!(s->watch.ready & 2)) { i++; continue; }
            if (!(*error = saanru_net_connected(s))) { winner = s; break; }
            saanru_net_free(s);
            memmove(pending + i, pending + i + 1, (size_t)(--count - i) * sizeof *pending);
            launch = 0;
        }
        if (winner) break;
        /* When to go on with the line: 0 is when something else happens. */
        int64_t next = 0, share = INT64_C(1000000000);
        if (waiting && fresh) next = count ? launch : now;
        else if (waiting) {
            share = saanru_net_turn_time(line[first].had, waiting - (count < MOST), end ? end - now : 0);
            if (count < MOST) next = now;
            else if (share > line[first].had) next = pending[1].until;
        }
        if (waiting && (next || fresh) && now >= next) {
            saanru_net_turn turn = line[first];
            first = (first + 1) % room;
            waiting--;
            if (count == MOST) {
                saanru_net_free(pending[1].s);
                pending[1].turn.had = saanru_max_i(now - pending[1].since, 1);
                line[(first + waiting++) % room] = pending[1].turn;
                memmove(pending + 1, pending + 2, (MOST - 2) * sizeof *pending);
                count--;
            }
            saanru_net* s = saanru_net_start(turn.to->ai_addr, turn.to->ai_addrlen, error);
            if (fresh) fresh--;
            if (!s) { launch = 0; continue; }
            if (!*error) { winner = s; break; }
            saanru_watch_register(l, &s->watch, true);
            pending[count++] = (saanru_net_try){ s, turn, now, now + share };
            int64_t delay = INT64_C(250000000);
            if (end) delay = saanru_min_i(delay, (end - now) / (fresh + 1));
            launch = now + delay;
            continue;
        }
        if (!count) break;
        /* Register the common wake target only while parked. The scheduler can poll while
           registering other descriptors, when a wake would incorrectly queue a running task. */
        for (int i = 0; i < count; i++) pending[i].s->watch.connecting = me;
        int64_t until = next && (!end || next < end) ? next : end;
        me->late = false;
        if (until) saanru_timer_add(l, me, until);
        l->watching++;
        saanru_task_park(l);
        l->watching--;
        for (int i = 0; i < count; i++) pending[i].s->watch.connecting = NULL;
    }
    for (int i = 0; i < count; i++) if (pending[i].s != winner) saanru_net_free(pending[i].s);
    if (line != few) free(line);
    return winner;
}

static void* saanru_net_connect(saanru_str address, int64_t ms) {
    saanru_net_place p;
    if (!saanru_net_split(address, &p, "connect to")) return NULL;
    /* The public timeout begins after DNS. Unix sockets use the same one-candidate path. */
    struct sockaddr_un to;
    struct addrinfo local = { 0 };
    if (p.path) {
        if (!saanru_net_unix(p.path, &to, "connect to", p.text)) return NULL;
        local.ai_addr = (struct sockaddr*)&to;
        local.ai_addrlen = sizeof to;
    } else if (!saanru_net_find(&p, "connect to")) return NULL;
    int64_t end = ms < 0 ? 0 : saanru_task_now() + saanru_min_i(ms, INT64_C(1000000000000)) * 1000000;
    int error = EHOSTUNREACH;
    saanru_net* s = saanru_net_race(p.path ? &local : p.all, end, &error);
    if (!p.path) freeaddrinfo(p.all);
    if (!s) { saanru_net_say("connect to", p.text, strerror(error)); saanru_net_mind(); }
    return s;
}

/* Whether a connection that nobody used for a while still works: the other side has neither
   ended it nor said something that nobody asked for. */
static bool saanru_net_is_quiet(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    char c;
    if (s->watch.fd < 0 || s->broken || (s->layer && s->layer->holds(s))) return false;
    return recv(s->watch.fd, &c, 1, MSG_PEEK | MSG_DONTWAIT) < 0 && (errno == EAGAIN || errno == EWOULDBLOCK);
}

#endif

/* ---- Bytes and text. */
static saanru_string saanru_net_text(void* bytes, int64_t from, int64_t to) { return saanru_string_from((const char*)bytes + from, to - from); }
/* Without a copy: for as long as the buffer stays as it is. */
static saanru_str saanru_net_view(void* bytes, int64_t from, int64_t to) { return (saanru_str){ (const char*)bytes + from, to - from }; }
static void saanru_net_put(void* bytes, int64_t at, saanru_str text) { saanru_copy((char*)bytes + at, text.ptr, (size_t)text.len); }
static void saanru_net_move(void* bytes, int64_t to, int64_t from, int64_t n) { if (n > 0) memmove((char*)bytes + to, (char*)bytes + from, (size_t)n); }
static void saanru_net_copy(void* to, int64_t at, void* from, int64_t start, int64_t n) { if (n > 0) memcpy((char*)to + at, (char*)from + start, (size_t)n); }
/* An empty text with room for `n` bytes. */
static saanru_string saanru_net_room(int64_t n) { return saanru_string_alloc(n); }
/* Takes everything out of a text, and keeps the room unless it is large. */
static void saanru_net_clear(saanru_string* s) {
    int64_t room = saanru_string_own(s->ptr);
    if (room > 0 && room <= 16384) { s->len = 0; return; }
    saanru_drop_string(s);
}
static void saanru_net_append(saanru_string* s, void* bytes, int64_t from, int64_t to) { *s = saanru_string_push(*s, (const char*)bytes + from, to - from); }
/* Puts a number at the end, which is not negative. */
static void saanru_net_count(saanru_string* s, int64_t n, int64_t base) {
    char text[24];
    int at = sizeof text;
    do { text[--at] = "0123456789abcdef"[n % base]; n /= base; } while (n > 0);
    *s = saanru_string_push(*s, text + at, (int64_t)sizeof text - at);
}

static int saanru_net_hex(char c) { return c >= '0' && c <= '9' ? c - '0' : (c | 32) >= 'a' && (c | 32) <= 'f' ? (c | 32) - 'a' + 10 : -1; }
/* What `%20` and, with `plus`, `+` stand for. */
static saanru_string saanru_net_decoded(void* bytes, int64_t from, int64_t to, bool plus) {
    const char* b = (const char*)bytes;
    saanru_string out = saanru_string_alloc(to - from);
    for (int64_t i = from; i < to; i++) {
        char c = b[i];
        if (c == '%' && i + 2 < to && saanru_net_hex(b[i + 1]) >= 0 && saanru_net_hex(b[i + 2]) >= 0) {
            c = (char)(saanru_net_hex(b[i + 1]) * 16 + saanru_net_hex(b[i + 2]));
            i += 2;
        } else if (c == '+' && plus) {
            c = ' ';
        }
        out.ptr[out.len++] = c;
    }
    return out;
}
static saanru_string saanru_net_decoded_text(saanru_str s, bool plus) { return saanru_net_decoded((void*)(uintptr_t)s.ptr, 0, s.len, plus); }
/* `s` as a part of a URL: all but letters, digits and `-._~` as `%20` and so on. */
static saanru_string saanru_net_encoded(saanru_str s) {
    saanru_string out = saanru_string_alloc(3 * s.len);
    for (int64_t i = 0; i < s.len; i++) {
        unsigned char c = (unsigned char)s.ptr[i];
        if ((c >= '0' && c <= '9') || ((c | 32) >= 'a' && (c | 32) <= 'z') || c == '-' || c == '.' || c == '_' || c == '~') {
            out.ptr[out.len++] = (char)c;
        } else {
            out.ptr[out.len++] = '%';
            out.ptr[out.len++] = "0123456789ABCDEF"[c >> 4];
            out.ptr[out.len++] = "0123456789ABCDEF"[c & 15];
        }
    }
    return out;
}

/* Whether bytes are UTF-8. */
static bool saanru_net_is_utf8(void* bytes, int64_t from, int64_t to) {
    if (from >= to) return true;
    const unsigned char* p = (const unsigned char*)bytes + from;
    const unsigned char* end = (const unsigned char*)bytes + to;
    while (p < end) {
        uint64_t word;
        if (end - p >= 8 && (memcpy(&word, p, 8), !(word & UINT64_C(0x8080808080808080)))) { p += 8; continue; }
        if (*p < 0x80) { p++; continue; }
        int more = *p >= 0xC2 && *p < 0xE0 ? 1 : *p >= 0xE0 && *p < 0xF0 ? 2 : *p >= 0xF0 && *p < 0xF5 ? 3 : 0;
        if (!more || end - p <= more) return false;
        /* Not longer than needed, no half of a pair, and none above the last character. */
        if ((*p == 0xE0 && p[1] < 0xA0) || (*p == 0xED && p[1] > 0x9F) || (*p == 0xF0 && p[1] < 0x90) || (*p == 0xF4 && p[1] > 0x8F)) return false;
        for (int i = 1; i <= more; i++) if ((p[i] & 0xC0) != 0x80) return false;
        p += more + 1;
    }
    return true;
}

static bool saanru_net_is_utf8_text(saanru_str s) { return saanru_net_is_utf8((void*)(uintptr_t)s.ptr, 0, s.len); }

/* `n` bytes from `from` on, each changed by the next of the four at `key`. */
static void saanru_net_unmask(void* bytes, int64_t from, int64_t n, int64_t key) {
    unsigned char* p = (unsigned char*)bytes + from;
    unsigned char k[8];
    memcpy(k, (unsigned char*)bytes + key, 4);
    memcpy(k + 4, k, 4);
    uint64_t mask, word;
    memcpy(&mask, k, 8);
    int64_t i = 0;
    for (; i + 8 <= n; i += 8) { memcpy(&word, p + i, 8); word ^= mask; memcpy(p + i, &word, 8); }
    for (; i < n; i++) p[i] ^= k[i & 7];
}

#ifndef __wasi__
/* What comes before `n` bytes of a WebSocket: `op` with the bit for the last part. */
static saanru_string saanru_net_ws_head(int64_t op, int64_t n) {
    char head[10] = { (char)op };
    int more = n < 126 ? 0 : n < 65536 ? 2 : 8;
    head[1] = (char)(more == 0 ? n : more == 2 ? 126 : 127);
    for (int i = 0; i < more; i++) head[2 + i] = (char)((uint64_t)n >> (8 * (more - 1 - i)));
    return saanru_string_from(head, 2 + more);
}

static saanru_string saanru_net_ws_code(int64_t code) {
    char two[2] = { (char)(code >> 8), (char)code };
    return saanru_string_from(two, 2);
}

/* `n` bytes, of which each three make four signs. */
static void saanru_net_base64(const unsigned char* bytes, int n, char* out) {
    for (int i = 0; i < n; i += 3) {
        uint32_t x = (uint32_t)bytes[i] << 16 | (uint32_t)bytes[i + 1] << 8 | bytes[i + 2];
        for (int j = 0; j < 4; j++) *out++ = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/"[x >> (18 - 6 * j) & 63];
    }
}

/* What a server answers to the key of a WebSocket: SHA-1 in Base64. */
static saanru_string saanru_net_ws_accept(saanru_str key) {
    static const char mark[] = "258EAFA5-E914-47DA-95CA-C5AB0DC85B11";
    unsigned char text[128] = { 0 };
    if (key.len > 24) key.len = 24;
    saanru_copy(text, key.ptr, (size_t)key.len);
    memcpy(text + key.len, mark, 36);
    int n = (int)key.len + 36, blocks = n + 9 > 64 ? 2 : 1;
    text[n] = 0x80;
    text[blocks * 64 - 1] = (unsigned char)(n * 8);
    text[blocks * 64 - 2] = (unsigned char)(n * 8 >> 8);
    uint32_t h[5] = { 0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0 };
    for (int b = 0; b < blocks; b++) {
        uint32_t w[80], v[5];
        for (int i = 0; i < 16; i++) {
            const unsigned char* p = text + b * 64 + i * 4;
            w[i] = (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3];
        }
        for (int i = 16; i < 80; i++) { uint32_t x = w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]; w[i] = x << 1 | x >> 31; }
        memcpy(v, h, sizeof v);
        for (int i = 0; i < 80; i++) {
            uint32_t f = i < 20 ? (v[1] & v[2]) | (~v[1] & v[3]) : i < 40 ? v[1] ^ v[2] ^ v[3] : i < 60 ? (v[1] & v[2]) | (v[1] & v[3]) | (v[2] & v[3]) : v[1] ^ v[2] ^ v[3];
            uint32_t k = i < 20 ? 0x5A827999 : i < 40 ? 0x6ED9EBA1 : i < 60 ? 0x8F1BBCDC : 0xCA62C1D6;
            uint32_t x = (v[0] << 5 | v[0] >> 27) + f + v[4] + k + w[i];
            v[4] = v[3];
            v[3] = v[2];
            v[2] = v[1] << 30 | v[1] >> 2;
            v[1] = v[0];
            v[0] = x;
        }
        for (int i = 0; i < 5; i++) h[i] += v[i];
    }
    unsigned char sum[21] = { 0 };
    for (int i = 0; i < 20; i++) sum[i] = (unsigned char)(h[i / 4] >> (24 - i % 4 * 8));
    char out[28];
    saanru_net_base64(sum, 21, out);
    out[27] = '=';
    return saanru_string_from(out, 28);
}

/* Numbers that nobody can guess. */
static void saanru_net_random(void* to, size_t n) {
    if (getentropy(to, n) != 0) saanru_fail("unsupported", "std::http", "the system gives no random numbers", 0);
}
/* What a client asks for a WebSocket with. */
static saanru_string saanru_net_ws_key(void) {
    unsigned char bytes[18] = { 0 };
    char out[24];
    saanru_net_random(bytes, 16);
    saanru_net_base64(bytes, 18, out);
    out[22] = out[23] = '=';
    return saanru_string_from(out, 24);
}
/* A whole frame of a client, which has to change what it sends by four bytes that are new each time. */
static saanru_string saanru_net_ws_masked(int64_t op, saanru_str text) {
    static SAANRU_PER_THREAD unsigned char keys[256];
    static SAANRU_PER_THREAD size_t left;
    if (!left) saanru_net_random(keys, left = sizeof keys);
    left -= 4;
    saanru_string head = saanru_net_ws_head(op, text.len);
    saanru_string out = saanru_string_alloc(head.len + 4 + text.len);
    saanru_copy(out.ptr, head.ptr, (size_t)head.len);
    out.ptr[1] = (char)(out.ptr[1] | 0x80);
    memcpy(out.ptr + head.len, keys + left, 4);
    out.len = head.len + 4 + text.len;
    saanru_copy(out.ptr + head.len + 4, text.ptr, (size_t)text.len);
    saanru_net_unmask(out.ptr, head.len + 4, text.len, head.len);
    saanru_drop_string(&head);
    return out;
}

/* ---- Dates, as HTTP has them. */
static const char saanru_net_days[] = "SunMonTueWedThuFriSat", saanru_net_months[] = "JanFebMarAprMayJunJulAugSepOctNovDec";
static int saanru_net_date_text(char* out, size_t room, int64_t seconds) {
    time_t t = (time_t)seconds;
    struct tm d;
    memset(&d, 0, sizeof d);
    gmtime_r(&t, &d);
    return snprintf(out, room, "%.3s, %02d %.3s %04d %02d:%02d:%02d GMT", saanru_net_days + 3 * (d.tm_wday % 7), d.tm_mday % 100,
        saanru_net_months + 3 * (d.tm_mon % 12), (d.tm_year + 1900) % 10000, d.tm_hour % 100, d.tm_min % 100, d.tm_sec % 100);
}
static saanru_string saanru_net_date(int64_t seconds) {
    char text[64];
    return saanru_string_from(text, saanru_net_date_text(text, sizeof text, seconds));
}
/* The header line for now, which is made once a second. */
static saanru_str saanru_net_date_line(void) {
    static SAANRU_PER_THREAD char line[80];
    static SAANRU_PER_THREAD time_t made;
    static SAANRU_PER_THREAD int length;
    time_t now = time(NULL);
    if (now != made) {
        memcpy(line, "Date: ", 6);
        length = 6 + saanru_net_date_text(line + 6, sizeof line - 8, now);
        memcpy(line + length, "\r\n", 2);
        length += 2;
        made = now;
    }
    return (saanru_str){ line, length };
}
/* The seconds that such a date stands for, or -1. */
static int64_t saanru_net_date_read(saanru_str text) {
    char copy[32], day[4], month[4];
    struct tm d;
    memset(&d, 0, sizeof d);
    if (text.len != 29) return -1;
    memcpy(copy, text.ptr, 29);
    copy[29] = 0;
    if (sscanf(copy, "%3[A-Za-z], %2d %3[A-Za-z] %4d %2d:%2d:%2d GMT", day, &d.tm_mday, month, &d.tm_year, &d.tm_hour, &d.tm_min, &d.tm_sec) != 7) return -1;
    const char* at = strlen(month) == 3 ? strstr(saanru_net_months, month) : NULL;
    if (!at || (at - saanru_net_months) % 3) return -1;
    d.tm_mon = (int)(at - saanru_net_months) / 3;
    d.tm_year -= 1900;
    return (int64_t)timegm(&d);
}

/* ---- Files to send. */
/* `mark` is when anything about the file changed last, which nobody can set back. */
typedef struct { int64_t owners; int fd; int64_t size, changed, mark; } saanru_net_file;
static void saanru_net_file_share(void* file) { ((saanru_net_file*)file)->owners++; }
static void saanru_net_file_free(void* file) {
    saanru_net_file* f = (saanru_net_file*)file;
    if (--f->owners) return;
    close(f->fd);
    free(f);
}

/* Where an open file or folder really is. */
static bool saanru_net_real_path(int fd, char* out) {
#ifdef __linux__
    char link[40];
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    ssize_t n = readlink(link, out, PATH_MAX - 1);
    if (n <= 0) return false;
    out[n] = 0;
    return true;
#else
    return fcntl(fd, F_GETPATH, out) != -1;
#endif
}
/* The folder `path` as `saanru_net_file_open` wants it, or nothing. */
static saanru_string saanru_net_folder(saanru_str path) {
    char out[PATH_MAX];
    char* p = saanru_cstr(path);
    int fd = open(p, O_RDONLY | O_CLOEXEC | O_DIRECTORY);
    bool ok = fd >= 0 && saanru_net_real_path(fd, out);
    if (!ok) saanru_net_say("serve the folder", p, strerror(errno));
    saanru_free(p);
    if (fd >= 0) close(fd);
    return ok ? saanru_string_from(out, (int64_t)strlen(out)) : saanru_string_new();
}
/* An ordinary file. With a folder it has to be in there, wherever links lead: this looks at
   the file that is open, so that nobody can swap it in between. */
static void* saanru_net_file_open(saanru_str path, saanru_str folder) {
    if (path.len && memchr(path.ptr, 0, (size_t)path.len)) return NULL;
    char real[PATH_MAX];
    char* p = saanru_cstr(path);
    int fd = open(p, O_RDONLY | O_CLOEXEC | O_NONBLOCK);
    saanru_free(p);
    if (fd < 0) return NULL;
    struct stat st;
    struct timespec now;
    clock_gettime(CLOCK_REALTIME, &now);
    bool ok = fstat(fd, &st) == 0 && S_ISREG(st.st_mode);
    if (ok && folder.len) {
        bool root = folder.len == 1;
        ok = saanru_net_real_path(fd, real) && strncmp(real, folder.ptr, (size_t)folder.len) == 0 && (root || real[folder.len] == '/');
    }
    saanru_net_file* f = ok ? (saanru_net_file*)calloc(1, sizeof *f) : NULL;
    if (!f) { close(fd); return NULL; }
    f->owners = 1;
    f->fd = fd;
    f->size = (int64_t)st.st_size;
#ifdef __APPLE__
    f->changed = (int64_t)st.st_mtimespec.tv_sec * 1000000000 + (int64_t)st.st_mtimespec.tv_nsec;
    f->mark = (int64_t)st.st_ctimespec.tv_sec * 1000000000 + (int64_t)st.st_ctimespec.tv_nsec;
#else
    f->changed = (int64_t)st.st_mtim.tv_sec * 1000000000 + (int64_t)st.st_mtim.tv_nsec;
    f->mark = (int64_t)st.st_ctim.tv_sec * 1000000000 + (int64_t)st.st_ctim.tv_nsec;
#endif
    /* The clock of a file system goes in steps, of up to 10 ms on Linux. A file that changed just now can
       change again in the same step, so its mark is one that no other answer has. */
    int64_t asked = (int64_t)now.tv_sec * 1000000000 + (int64_t)now.tv_nsec;
    if (asked - f->mark < 20000000) f->mark = asked | (int64_t)1 << 62;
    return f;
}
static bool saanru_net_file_missing(void* file) { return file == NULL; }
static int64_t saanru_net_file_size(void* file) { return ((saanru_net_file*)file)->size; }
static int64_t saanru_net_file_changed(void* file) { return ((saanru_net_file*)file)->changed; }
static int64_t saanru_net_file_mark(void* file) { return saanru_max_i(((saanru_net_file*)file)->mark, 0); }

/* `n` bytes of the file, without a way through this process where the system can do that. */
static int64_t saanru_net_send_turn(saanru_net* s, saanru_net_file* f, int64_t from, int64_t n) {
    if (s->broken || s->watch.fd < 0) { errno = EPIPE; return SAANRU_NET_FAILED; }
    char* part = NULL;
    int64_t code = 0;
    while (n > 0 && code == 0) {
        int64_t sent = -1;
#if defined(__linux__) || defined(__APPLE__)
        if (!s->layer && !part) {
#ifdef __linux__
            /* It has no way to leave out the signal for a connection that is gone. */
            sigset_t pipe, before, waiting;
            sigemptyset(&pipe);
            sigaddset(&pipe, SIGPIPE);
            sigpending(&waiting);
            pthread_sigmask(SIG_BLOCK, &pipe, &before);
            off_t at = (off_t)from;
            sent = sendfile(s->watch.fd, f->fd, &at, (size_t)saanru_min_i(n, 1 << 30));
            int error = errno;
            if (sent < 0 && error == EPIPE && !sigismember(&waiting, SIGPIPE)) {
                struct timespec none = { 0, 0 };
                sigtimedwait(&pipe, NULL, &none);
            }
            pthread_sigmask(SIG_SETMASK, &before, NULL);
            errno = error;
            bool blocks = sent < 0 && errno == EAGAIN;
#else
            off_t took = (off_t)n;
            int result = sendfile(f->fd, s->watch.fd, (off_t)from, &took, NULL, 0);
            bool blocks = result != 0 && errno == EAGAIN;
            if (result == 0 || took > 0) sent = (int64_t)took;
            else sent = -1;
#endif
            if (sent < 0 && errno == EINTR) continue;
            if (sent < 0 && blocks) {
                s->watch.ready &= ~2;
                code = saanru_net_wait(s, true);
                continue;
            }
            if (sent < 0 && errno != EINVAL && errno != ENOSYS && errno != ENOTSUP && errno != EOPNOTSUPP) return SAANRU_NET_FAILED;
            /* The file is shorter than it was. */
            if (sent == 0) { errno = EIO; return SAANRU_NET_FAILED; }
        }
#endif
        if (sent < 0) {
            enum { PART = 65536 };
            if (!part && !(part = (char*)malloc(PART))) saanru_no_memory();
            sent = pread(f->fd, part, (size_t)saanru_min_i(n, PART), (off_t)from);
            if (sent <= 0) { if (sent == 0) errno = EIO; code = SAANRU_NET_FAILED; break; }
            code = saanru_net_write_turn(s, (saanru_str){ part, sent }, (saanru_str){ NULL, 0 });
        }
        from += sent;
        n -= sent;
    }
    free(part);
    return code;
}
static bool saanru_net_send_file(void* socket, void* file, int64_t from, int64_t n) {
    saanru_net* s = (saanru_net*)socket;
    saanru_net_begin(s);
    int64_t code = saanru_net_send_turn(s, (saanru_net_file*)file, from, n);
    if (code < 0) s->broken = true;
    saanru_net_end(s);
    if (code < 0) saanru_net_fail(s, "send a file to", code);
    return code == 0;
}

/* ---- The connections of a server. */
static void* saanru_net_crowd_new(int64_t most) {
    saanru_crowd* c = (saanru_crowd*)calloc(1, sizeof *c);
    if (!c) saanru_no_memory();
    c->owners = 1;
    c->most = most;
    return c;
}
static void saanru_net_crowd_share(void* crowd) { ((saanru_crowd*)crowd)->owners++; }
static void saanru_net_crowd_free(void* crowd) { saanru_crowd_free(crowd); }
/* From now on `s` counts, until it is closed. */
static void saanru_net_crowd_enter(void* crowd, void* socket) {
    saanru_crowd* c = (saanru_crowd*)crowd;
    c->owners++;
    c->open++;
    ((saanru_net*)socket)->crowd = c;
    if (c->counts) __atomic_store_n(&c->counts[c->me], (int32_t)c->open, __ATOMIC_RELAXED);
}
static int64_t saanru_net_crowd_open(void* crowd) { return ((saanru_crowd*)crowd)->open; }
static bool saanru_net_crowd_stopping(void* crowd) { return ((saanru_crowd*)crowd)->stopping; }

/* Whether another worker has fewer connections. */
static bool saanru_net_crowd_leads(saanru_crowd* c) {
    int32_t least = INT32_MAX;
    for (int64_t i = 0; i < c->workers; i++) {
        int32_t n = __atomic_load_n(&c->counts[i], __ATOMIC_RELAXED);
        if (n >= 0 && n < least) least = n;
    }
    return c->open > least;
}

/* The next connection for the server, or NULL when it stops or something is wrong. */
static void* saanru_net_crowd_accept(void* crowd, void* listener) {
    saanru_crowd* c = (saanru_crowd*)crowd;
    saanru_net* s = (saanru_net*)listener;
    int64_t code = 0;
    c->door = s;
    while (code == 0) {
        while (c->open >= c->most && !c->stopping) {
            saanru_queue_put(&c->room, saanru_loop_get()->now);
            saanru_task_park(saanru_here);
            saanru_net_mind();
        }
        /* Workers with one listener take turns: who has more connections than another waits a
           moment before it takes the next, so that the other can. */
        for (int i = 0; c->counts && i < 3 && !c->stopping && saanru_net_crowd_leads(c); i++) saanru_task_sleep(1);
        if (c->stopping) return NULL;
        saanru_net* got = saanru_net_try_accept(s, &code);
        if (got) { saanru_net_crowd_enter(c, got); return got; }
        if (code == SAANRU_NET_BLOCKS) code = saanru_net_wait(s, false);
    }
    saanru_net_fail(s, "accept on", code);
    return NULL;
}

/* Waits for the first byte of the next request: 1 when it is there, 0 when the other side
   said nothing for `ms`, and -1 when nothing more comes or the server stops. */
static int64_t saanru_net_crowd_idle(void* socket, int64_t ms) {
    saanru_net* s = (saanru_net*)socket;
    saanru_crowd* c = s->crowd;
    if (s->watch.fd < 0) return -1;
    if (s->layer && s->layer->holds(s)) return 1;
    if (c && c->stopping) return -1;
    if (s->watch.known & s->watch.ready & 1) {
        /* The last read got all that it had room for, so nobody knows whether more is there. */
        char first;
        if (recv(s->watch.fd, &first, 1, MSG_PEEK) >= 0) return 1;
        if (errno != EAGAIN && errno != EWOULDBLOCK) return -1;
        s->watch.ready &= ~1;
    }
    if (c) {
        s->prev = NULL;
        s->next = c->idle;
        if (c->idle) c->idle->prev = s;
        c->idle = s;
    }
    int64_t patience = s->patience[0], until = s->until;
    s->patience[0] = ms;
    s->until = 0;
    int64_t n = saanru_net_wait(s, false);
    s->patience[0] = patience;
    s->until = until;
    if (c) {
        if (s->prev) s->prev->next = s->next; else c->idle = s->next;
        if (s->next) s->next->prev = s->prev;
        if (c->stopping) return -1;
    }
    if (n < 0) saanru_net_mind();
    return n == 0 ? 1 : n == SAANRU_NET_LATE ? 0 : -1;
}

/* No more connections and no more requests; what runs may end. */
static void saanru_net_crowd_stop(void* crowd) {
    saanru_crowd* c = (saanru_crowd*)crowd;
    if (c->stopping) return;
    c->stopping = true;
    saanru_loop* l = saanru_loop_get();
    for (saanru_net* s = c->idle; s; s = s->next) saanru_watch_event(l, &s->watch, 1, false);
    if (c->door) saanru_watch_event(l, &c->door->watch, 1, false);
    saanru_task_wake_all(l, &c->room);
}
/* Waits until the last connection is gone, at most `ms`. */
static bool saanru_net_crowd_rest(void* crowd, int64_t ms) {
    saanru_crowd* c = (saanru_crowd*)crowd;
    if (!c->open) return true;
    saanru_loop* l = saanru_loop_get();
    l->now->late = false;
    saanru_queue_put(&c->empty, l->now);
    saanru_timer_add(l, l->now, saanru_task_now() + ms * 1000000);
    saanru_task_park(l);
    saanru_task_mind(l);
    return !c->open;
}

/* ---- Processes and signals. */

/* Memory that worker processes share, for the number of connections that each has. */
static void saanru_net_crowd_among(void* crowd, int64_t workers) {
    saanru_crowd* c = (saanru_crowd*)crowd;
    void* m = mmap(NULL, (size_t)workers * sizeof(int32_t), PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANON, -1, 0);
    if (m == MAP_FAILED) return;
    c->counts = (int32_t*)m;
    c->workers = workers;
}
static void saanru_net_crowd_be(void* crowd, int64_t me) {
    saanru_crowd* c = (saanru_crowd*)crowd;
    c->me = me;
    if (c->counts) c->counts[me] = 0;
}
/* A worker that is gone does not hold the others back. */
static void saanru_net_crowd_gone(void* crowd, int64_t who) {
    saanru_crowd* c = (saanru_crowd*)crowd;
    if (c->counts) c->counts[who] = -1;
}

static int saanru_net_bell[2] = { -1, -1 };      /* signals ring at 1, and are heard at 0 */
static int saanru_net_life[2] = { -1, -1 };      /* the first process holds 1 for as long as it lives */
static struct sigaction saanru_net_before[3];
static const int saanru_net_signs[3] = { SIGTERM, SIGINT, SIGCHLD };

static void saanru_net_on_signal(int sign) {
    int error = errno;
    char c = (char)sign;
    if (sign != SIGCHLD) saanru_task_told = 1;
    if (send(saanru_net_bell[1], &c, 1, SAANRU_NET_QUIET) < 0) {}
    errno = error;
}
static void* saanru_net_pair_end(int pair[2]) {
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, pair) != 0) return NULL;
    saanru_net_prepare(pair[0], false);
    saanru_net_prepare(pair[1], false);
    return saanru_net_new(pair[0]);
}
/* From now on SIGTERM and SIGINT, and with `children` SIGCHLD, are bytes to read here. */
static void* saanru_net_signals(bool children) {
    fflush(stdout);
    void* s = saanru_net_pair_end(saanru_net_bell);
    if (!s) return NULL;
    struct sigaction on;
    memset(&on, 0, sizeof on);
    on.sa_handler = saanru_net_on_signal;
    on.sa_flags = SA_RESTART;
    sigemptyset(&on.sa_mask);
    for (int i = 0; i < (children ? 3 : 2); i++) {
        sigaction(saanru_net_signs[i], NULL, &saanru_net_before[i]);
#ifdef __APPLE__
        /* The handler of Node.js sends the signal again to end the process, which works because it is
           for one signal only. macOS does not say so here, and put back without that it would do
           nothing else for ever. One that JavaScript gave has SA_RESTART. */
        if (saanru_loop_get()->hosted && !(saanru_net_before[i].sa_flags & SA_RESTART)) saanru_net_before[i].sa_flags |= SA_RESETHAND;
#endif
        /* Who started this in the background wants it to go on. */
        if (saanru_net_before[i].sa_handler != SIG_IGN || i == 2) sigaction(saanru_net_signs[i], &on, NULL);
    }
    return s;
}
static void saanru_net_signals_end(bool children) {
    for (int i = 0; i < (children ? 3 : 2); i++) sigaction(saanru_net_signs[i], &saanru_net_before[i], NULL);
    if (saanru_net_bell[1] >= 0) close(saanru_net_bell[1]);
    saanru_net_bell[1] = -1;
}
/* Reads the end when the first process lets go, or is gone, however that happened. */
static void* saanru_net_lifeline(void) { return saanru_net_pair_end(saanru_net_life); }
/* All workers have to stop. The end stays there to be read, so it reaches one that is not
   ready for signals yet, or that ignores them. */
static void saanru_net_let_go(void) {
    if (saanru_net_life[1] >= 0) close(saanru_net_life[1]);
    saanru_net_life[1] = -1;
}

/* Whether this process can have copies of itself. */
static bool saanru_net_can_fork(void) {
    if (!saanru_loop_get()->hosted) return true;
    saanru_net_say("start", "workers", "a program that uses JavaScript is one process, because Node.js cannot be copied; leave out `workers`");
    return false;
}
/* 0 in the new process, its number in the old one, and -1 when there can be no more. */
static int64_t saanru_net_fork(void) {
    fflush(NULL);
    /* The new process begins with the handlers of this one, and what they hear rings here.
       So signals wait until it has given them up. */
    sigset_t signs, before;
    sigemptyset(&signs);
    for (int i = 0; i < 3; i++) sigaddset(&signs, saanru_net_signs[i]);
    pthread_sigmask(SIG_BLOCK, &signs, &before);
    if (saanru_task_forks) saanru_task_forks(0);
    pid_t pid = fork();
    int error = errno;
    if (saanru_task_forks) saanru_task_forks(pid ? 1 : 2);
    if (pid == 0) {
        saanru_loop_forked();
        saanru_net_signals_end(true);
        saanru_net_let_go();
    }
    pthread_sigmask(SIG_SETMASK, &before, NULL);
    if (pid < 0) saanru_net_say("start", "a worker", strerror(error));
    return pid;
}
/* Whether a process of ours has ended. */
static bool saanru_net_ended(int64_t pid) {
    int status;
    return waitpid((pid_t)pid, &status, WNOHANG) != 0;
}
/* Ends a worker that did not stop. No other number: -1 would mean every process there is. */
static void saanru_net_kill(int64_t pid) { if (pid > 0) kill((pid_t)pid, SIGKILL); }
__attribute__((noreturn)) static void saanru_net_quit(void) {
    fflush(NULL);
    _exit(0);
}
static int64_t saanru_net_cores(void) {
    long n = sysconf(_SC_NPROCESSORS_ONLN);
    return n > 0 ? n : 1;
}
/* Whether the system deals connections out between listeners on one port. */
static bool saanru_net_deals(void) {
#if defined(__linux__) && defined(SO_REUSEPORT)
    return true;
#else
    return false;
#endif
}
/* Room for `n` descriptors, as far as the system lets us. */
static void saanru_net_files(int64_t n) {
    struct rlimit lim;
    if (getrlimit(RLIMIT_NOFILE, &lim) != 0 || lim.rlim_cur == RLIM_INFINITY || (int64_t)lim.rlim_cur >= n) return;
    lim.rlim_cur = lim.rlim_max == RLIM_INFINITY || (int64_t)lim.rlim_max > n ? (rlim_t)n : lim.rlim_max;
    setrlimit(RLIMIT_NOFILE, &lim);
}
static void saanru_net_log(saanru_str text) { fprintf(stderr, "%.*s\n", (int)saanru_min_i(text.len, 100000), text.ptr ? text.ptr : ""); }
#endif
