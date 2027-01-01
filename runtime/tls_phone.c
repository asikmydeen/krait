/* TLS for `std::tls` on an iPhone or iPad, in place of `tls.c`: there is no OpenSSL. The system itself makes the connection, encrypted from its beginning. It knows whom its user trusts, goes
   through a VPN and wakes the radio. It has queues of its own, so what comes and goes travels over a pair of sockets. The program has one end of it, which is a `saanru_net` like all others, and
   `tls_phone.m` the other one. */
extern void* saanru_wire_open(int fd, const char* host, const char* port, const char* protocol, bool trusts_all, void* certificates);
extern int saanru_wire_lost(void* wire);
extern void saanru_wire_leave(void* wire, bool gives_up);
extern void* saanru_wire_certificates(const char* path, void* before, char* why, size_t room);
extern void saanru_wire_forget(void* certificates);

typedef struct { int64_t owners; bool trusts_all; void* more; char protocol[32]; } saanru_tls_context;
/* What comes first: as `tls_phone.m` has it. */
enum { SAANRU_WIRE_OPEN, SAANRU_WIRE_NOT_CONNECTED, SAANRU_WIRE_REFUSED };
typedef struct { uint8_t what, version; union { struct sockaddr_in6 other; char why[300]; } is; } saanru_wire_said;

static void saanru_tls_context_share(void* context) { ((saanru_tls_context*)context)->owners++; }
static void saanru_tls_context_free(void* context) {
    saanru_tls_context* x = (saanru_tls_context*)context;
    if (--x->owners) return;
    saanru_wire_forget(x->more);
    free(x);
}
static void* saanru_tls_client(void) {
    saanru_tls_context* x = (saanru_tls_context*)calloc(1, sizeof *x);
    if (!x) saanru_no_memory();
    x->owners = 1;
    return x;
}
static void saanru_tls_protocol(void* context, saanru_str name) {
    saanru_tls_context* x = (saanru_tls_context*)context;
    if (name.len < 1 || name.len > 31) return;
    memcpy(x->protocol, name.ptr, (size_t)name.len);
    x->protocol[name.len] = 0;
}
static void* saanru_tls_usual(bool http) {
    void* c = saanru_tls_client();
    if (http) saanru_tls_protocol(c, (saanru_str){ "http/1.1", 8 });
    return c;
}
static bool saanru_tls_missing(void* context) { return context == NULL; }
static void* saanru_tls_server(saanru_str chain, saanru_str key) {
    (void)chain; (void)key;
    snprintf(saanru_net_said, sizeof saanru_net_said, "cannot use TLS: a phone is no server; put that into a program of its own");
    return NULL;
}
static bool saanru_tls_trust(void* context, saanru_str path) {
    saanru_tls_context* x = (saanru_tls_context*)context;
    char why[200], *p = saanru_cstr(path);
    x->more = saanru_wire_certificates(p, x->more, why, sizeof why);
    if (why[0]) saanru_net_say("read the certificates in", p, why);
    saanru_free(p);
    return !why[0];
}
static void saanru_tls_trust_all(void* context) { ((saanru_tls_context*)context)->trusts_all = true; }
static bool saanru_tls_start(void* socket, void* context, saanru_str host) {
    char name[80];
    (void)context; (void)host;
    saanru_net_name(&((saanru_net*)socket)->other.any, name, sizeof name);
    saanru_net_say("start TLS with", name, "a phone encrypts a connection only from its beginning; use `std::tls::connect`");
    return false;
}

/* ---- A connection. Its end of the pair is read and written like any socket, but at the end one has to ask how it came. */
typedef struct { void* wire; int version; bool has_ended; } saanru_tls;
static int64_t saanru_tls_read(saanru_net* s, void* to, int64_t most) {
    int64_t n;
    while ((n = saanru_net_try_read(s, to, most)) == SAANRU_NET_BLOCKS)
        if ((n = saanru_net_wait(s, false)) < 0) return n;
    return n == 0 && (errno = saanru_wire_lost(((saanru_tls*)s->inner)->wire)) ? SAANRU_NET_FAILED : n;
}
static int64_t saanru_tls_write(saanru_net* s, const char* from, int64_t n) {
    while (n > 0) {
        struct iovec part = { (void*)(uintptr_t)from, (size_t)n };
        int64_t sent = saanru_net_try_write(s, &part, 1);
        if (sent == SAANRU_NET_BLOCKS && (sent = saanru_net_wait(s, true)) == 0) continue;
        if (sent < 0) return sent;
        from += sent;
        n -= sent;
    }
    return 0;
}
static bool saanru_tls_holds(saanru_net* s) { (void)s; return false; }
static void saanru_tls_finish(saanru_net* s) { ((saanru_tls*)s->inner)->has_ended = true; }
static void saanru_tls_free(saanru_net* s) {
    saanru_tls* t = (saanru_tls*)s->inner;
    /* One that has said all it had to say gives nothing up, though nothing more can be written. */
    saanru_wire_leave(t->wire, s->broken && !t->has_ended);
    free(t);
    s->inner = NULL;
}
static const saanru_net_layer saanru_tls_layer = { saanru_tls_read, saanru_tls_write, saanru_tls_holds, saanru_tls_finish, saanru_tls_free };

/* Whether a connection is made and encrypted in one. */
static bool saanru_tls_dials(void) { return true; }
static void* saanru_tls_dial(void* context, saanru_str address, int64_t ms) {
    saanru_tls_context* x = (saanru_tls_context*)context;
    saanru_net_place p;
    if (!saanru_net_split(address, &p, "connect to")) return NULL;
    if (p.path) { saanru_net_say("start TLS with", p.text, "it needs the name of a host"); return NULL; }
    int pair[2];
    if (socketpair(AF_UNIX, SOCK_STREAM, 0, pair)) { saanru_net_say("connect to", p.text, strerror(errno)); return NULL; }
    for (int i = 0, room = 131072; i < 2; i++) {
        saanru_net_prepare(pair[i], false);
        setsockopt(pair[i], SOL_SOCKET, SO_SNDBUF, &room, sizeof room);
        setsockopt(pair[i], SOL_SOCKET, SO_RCVBUF, &room, sizeof room);
    }
    saanru_tls* t = (saanru_tls*)calloc(1, sizeof *t);
    if (!t) saanru_no_memory();
    saanru_net* s = saanru_net_new(pair[0]);
    t->wire = saanru_wire_open(pair[1], p.host, p.port, x->protocol, x->trusts_all, x->more);
    if (ms >= 0) s->until = saanru_task_now() + saanru_min_i(ms, INT64_C(1000000000000)) * 1000000;
    saanru_wire_said said;
    size_t have = 0;
    int64_t n = 0;
    while (have < sizeof said) {
        n = saanru_net_try_read(s, (char*)&said + have, (int64_t)(sizeof said - have));
        if (n == SAANRU_NET_BLOCKS) n = saanru_net_wait(s, false);
        else if (n > 0) have += (size_t)n;
        else n = SAANRU_NET_FAILED;
        if (n < 0) break;
    }
    s->until = 0;
    if (n >= 0 && said.what == SAANRU_WIRE_OPEN) {
        memcpy(&s->other.v6, &said.is.other, sizeof said.is.other);
        t->version = said.version;
        s->inner = t;
        s->layer = &saanru_tls_layer;
        return s;
    }
    saanru_wire_leave(t->wire, true);
    free(t);
    if (n < 0) saanru_net_say("connect to", p.text, n == SAANRU_NET_LATE ? "it took too long" : "the connection was given up");
    else saanru_net_say(said.what == SAANRU_WIRE_REFUSED ? "start TLS with" : "connect to", p.text, said.is.why);
    saanru_net_free(s);
    saanru_net_mind();
    return NULL;
}
static saanru_string saanru_tls_version(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    const char* v = !s->layer ? "" : ((saanru_tls*)s->inner)->version == 3 ? "TLSv1.3" : "TLSv1.2";
    return saanru_string_from(v, (int64_t)strlen(v));
}
