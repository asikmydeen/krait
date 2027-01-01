/* TLS for `std::tls`, with the OpenSSL or LibreSSL that is on the machine when the program
   runs: nothing has to be installed to build one, and a program goes on to work after an
   update. The headers are not needed either, so what is used of them is written here. */
#include <dlfcn.h>

#define SAANRU_TLS_CALLS(X) \
    X(const void*, TLS_client_method, (void)) \
    X(const void*, TLS_server_method, (void)) \
    X(void*, SSL_CTX_new, (const void* method)) \
    X(void, SSL_CTX_free, (void* c)) \
    X(long, SSL_CTX_ctrl, (void* c, int what, long n, void* p)) \
    X(int, SSL_CTX_set_cipher_list, (void* c, const char* list)) \
    X(int, SSL_CTX_set_default_verify_paths, (void* c)) \
    X(int, SSL_CTX_load_verify_locations, (void* c, const char* file, const char* folder)) \
    X(void, SSL_CTX_set_verify, (void* c, int mode, void* f)) \
    X(void, SSL_CTX_set_default_passwd_cb, (void* c, int (*f)(char*, int, int, void*))) \
    X(int, SSL_CTX_use_certificate_chain_file, (void* c, const char* file)) \
    X(int, SSL_CTX_use_PrivateKey_file, (void* c, const char* file, int type)) \
    X(int, SSL_CTX_check_private_key, (const void* c)) \
    X(int, SSL_CTX_set_alpn_protos, (void* c, const unsigned char* names, unsigned int n)) \
    X(void, SSL_CTX_set_alpn_select_cb, (void* c, int (*f)(void*, const unsigned char**, unsigned char*, const unsigned char*, unsigned int, void*), void* arg)) \
    X(int, SSL_CTX_set_session_id_context, (void* c, const unsigned char* id, unsigned int n)) \
    X(void*, SSL_new, (void* c)) \
    X(void, SSL_free, (void* s)) \
    X(void, SSL_set_bio, (void* s, void* in, void* out)) \
    X(void, SSL_set_connect_state, (void* s)) \
    X(void, SSL_set_accept_state, (void* s)) \
    X(int, SSL_do_handshake, (void* s)) \
    X(int, SSL_read, (void* s, void* to, int most)) \
    X(int, SSL_write, (void* s, const void* from, int n)) \
    X(int, SSL_pending, (const void* s)) \
    X(int, SSL_shutdown, (void* s)) \
    X(int, SSL_get_error, (const void* s, int result)) \
    X(long, SSL_ctrl, (void* s, int what, long n, void* p)) \
    X(long, SSL_get_verify_result, (const void* s)) \
    X(void*, SSL_get0_param, (void* s)) \
    X(const char*, SSL_get_version, (const void* s)) \
    X(int, X509_VERIFY_PARAM_set1_host, (void* p, const char* name, size_t n)) \
    X(int, X509_VERIFY_PARAM_set1_ip_asc, (void* p, const char* name)) \
    X(void, X509_VERIFY_PARAM_set_hostflags, (void* p, unsigned int flags)) \
    X(const char*, X509_verify_cert_error_string, (long n)) \
    X(const char*, X509_get_default_cert_file, (void)) \
    X(void*, BIO_meth_new, (int type, const char* name)) \
    X(int, BIO_meth_set_read, (void* m, int (*f)(void*, char*, int))) \
    X(int, BIO_meth_set_write, (void* m, int (*f)(void*, const char*, int))) \
    X(int, BIO_meth_set_ctrl, (void* m, long (*f)(void*, int, long, void*))) \
    X(void*, BIO_new, (const void* m)) \
    X(void, BIO_set_data, (void* b, void* data)) \
    X(void*, BIO_get_data, (void* b)) \
    X(void, BIO_set_init, (void* b, int init)) \
    X(void, BIO_set_flags, (void* b, int flags)) \
    X(void, BIO_clear_flags, (void* b, int flags)) \
    X(unsigned long, ERR_get_error, (void)) \
    X(unsigned long, ERR_peek_error, (void)) \
    X(void, ERR_clear_error, (void)) \
    X(const char*, ERR_reason_error_string, (unsigned long e))

#define SAANRU_TLS_FIELD(ret, name, args) ret (*name) args;
static struct {
    bool ready;
    void* bio;                          /* how it reads and writes through a `saanru_net` */
    void* asks[2];                      /* what clients without wishes use; the second for HTTP */
    char missing[1024];                 /* why there is none */
    unsigned long (*SSL_CTX_set_options)(void* c, unsigned long flags);     /* or NULL: a macro */
    SAANRU_TLS_CALLS(SAANRU_TLS_FIELD)
} saanru_ssl;

/* Values of the headers. */
enum {
    SAANRU_SSL_MODE = 33, SAANRU_SSL_SESSION_CACHE = 44, SAANRU_SSL_SNI = 55, SAANRU_SSL_LEAST = 123, SAANRU_SSL_OPTIONS = 32,
    SAANRU_SSL_TLS12 = 0x0303, SAANRU_SSL_WANT_READ = 2, SAANRU_SSL_WANT_WRITE = 3, SAANRU_SSL_SYSCALL = 5, SAANRU_SSL_ENDED = 6,
    SAANRU_BIO_READ = 1, SAANRU_BIO_WRITE = 2, SAANRU_BIO_RETRY = 8
};

/* ---- The library. */
static bool saanru_tls_take(void* lib) {
#define SAANRU_TLS_LOAD(ret, name, args) *(void**)(void*)&saanru_ssl.name = dlsym(lib, #name); if (!saanru_ssl.name) return false;
    SAANRU_TLS_CALLS(SAANRU_TLS_LOAD)
    *(void**)(void*)&saanru_ssl.SSL_CTX_set_options = dlsym(lib, "SSL_CTX_set_options");
    return true;
}

static int saanru_tls_bio_read(void* bio, char* to, int most);
static int saanru_tls_bio_write(void* bio, const char* from, int n);
static long saanru_tls_bio_ctrl(void* bio, int what, long n, void* p);

static bool saanru_tls_open(const char* path) {
    int how = RTLD_NOW | RTLD_LOCAL;
#ifdef __GLIBC__
    /* Node.js has an OpenSSL in it, and shows it to all that is loaded after it. The library
       would use half of that one and half of its own without RTLD_DEEPBIND, which is 8. */
    void* host = dlopen(NULL, RTLD_NOW);
    if (host && dlsym(host, "OPENSSL_init_crypto")) how |= 8;
#endif
    void* lib = dlopen(path, how);
    if (!lib) return false;
    /* One that lacks something, such as OpenSSL 1.0, stays loaded but is not used. */
    if (!saanru_tls_take(lib)) return false;
    void* m = saanru_ssl.BIO_meth_new(127 | 0x0400, "saanru");
    if (!m) return false;
    saanru_ssl.BIO_meth_set_read(m, saanru_tls_bio_read);
    saanru_ssl.BIO_meth_set_write(m, saanru_tls_bio_write);
    saanru_ssl.BIO_meth_set_ctrl(m, saanru_tls_bio_ctrl);
    saanru_ssl.bio = m;
    return saanru_ssl.ready = true;
}

/* Whether there is a library, which is looked for once. */
static bool saanru_tls_ready(void) {
    if (saanru_ssl.ready) return true;
    if (saanru_ssl.missing[0]) return false;
#ifdef __APPLE__
    static const char* const names[] = { "libssl.3.dylib", "libssl.4.dylib", "libssl.48.dylib", "libssl.46.dylib", "libssl.dylib" };
    /* Never `/usr/lib/libssl.dylib`: it ends the program. The numbered ones do not. */
    static const char* const places[] = {
        "/opt/homebrew/opt/openssl@3/lib/libssl.3.dylib", "/usr/local/opt/openssl@3/lib/libssl.3.dylib",
        "/opt/homebrew/opt/openssl@4/lib/libssl.4.dylib", "/usr/local/opt/openssl@4/lib/libssl.4.dylib",
        "/opt/homebrew/lib/libssl.3.dylib", "/usr/local/lib/libssl.3.dylib", "/opt/homebrew/lib/libssl.4.dylib", "/usr/local/lib/libssl.4.dylib",
        "/usr/lib/libssl.48.dylib", "/usr/lib/libssl.46.dylib",
    };
    static const char how[] = "install one with `brew install openssl@3`";
#else
    static const char* const names[] = { "libssl.so.3", "libssl.so.1.1", "libssl.so.4", "libssl.so" };
    static const char* const places[] = { "libssl.so.3", "libssl.so.1.1", "libssl.so.4" };
    static const char how[] = "install one with `apt install libssl3`, `dnf install openssl-libs` or `apk add libssl3`";
#endif
    const char* folder = getenv("SAANRU_OPENSSL");
    if (folder && *folder) {
        char path[PATH_MAX];
        for (size_t i = 0; i < sizeof names / sizeof *names; i++)
            for (int j = 0; j < 2; j++) {
                snprintf(path, sizeof path, "%s/%s%s", folder, j ? "lib/" : "", names[i]);
                /* Those of macOS are no files. The last name has no number, see above. */
                bool numbered = i + 1 < sizeof names / sizeof *names;
                if ((access(path, R_OK) == 0 || numbered) && saanru_tls_open(path)) return true;
            }
        snprintf(saanru_ssl.missing, sizeof saanru_ssl.missing, "SAANRU_OPENSSL names the folder `%.400s`, but there is no OpenSSL 1.1 or newer in it", folder);
        return false;
    }
    for (size_t i = 0; i < sizeof places / sizeof *places; i++) if (saanru_tls_open(places[i])) return true;
    snprintf(saanru_ssl.missing, sizeof saanru_ssl.missing, "there is no OpenSSL here; %s, or name its folder in SAANRU_OPENSSL", how);
    return false;
}

/* ---- What a client or a server offers and asks for. */
typedef struct { int64_t owners; void* c; bool serves, trusts_all; char protocol[32]; } saanru_tls_context;

static void saanru_tls_context_share(void* context) { ((saanru_tls_context*)context)->owners++; }
static void saanru_tls_context_free(void* context) {
    saanru_tls_context* x = (saanru_tls_context*)context;
    if (--x->owners) return;
    saanru_ssl.SSL_CTX_free(x->c);
    free(x);
}

/* What went wrong before must not count for the next call. To clear a list that is empty
   takes longer than to encrypt a short answer. */
static void saanru_tls_forget(void) { if (saanru_ssl.ERR_peek_error()) saanru_ssl.ERR_clear_error(); }
static int saanru_tls_no_password(char* to, int room, int writes, void* arg) { (void)to; (void)room; (void)writes; (void)arg; return -1; }
static const char* saanru_tls_reason(void) {
    unsigned long e = saanru_ssl.ERR_get_error();
    const char* why = e ? saanru_ssl.ERR_reason_error_string(e) : NULL;
    return why ? why : "it was refused";
}

static saanru_tls_context* saanru_tls_context_new(bool serves) {
    if (!saanru_tls_ready()) { snprintf(saanru_net_said, sizeof saanru_net_said, "cannot use TLS: %.900s", saanru_ssl.missing); return NULL; }
    saanru_tls_forget();
    void* c = saanru_ssl.SSL_CTX_new(serves ? saanru_ssl.TLS_server_method() : saanru_ssl.TLS_client_method());
    if (!c) { saanru_net_say("use", "TLS", saanru_tls_reason()); return NULL; }
    /* Neither compression nor a second handshake, which both have led to attacks. */
    unsigned long options = 1ul << 17 | 1ul << 30;
    if (saanru_ssl.SSL_CTX_set_options) saanru_ssl.SSL_CTX_set_options(c, options);
    else saanru_ssl.SSL_CTX_ctrl(c, SAANRU_SSL_OPTIONS, (long)options, NULL);
    saanru_ssl.SSL_CTX_ctrl(c, SAANRU_SSL_LEAST, SAANRU_SSL_TLS12, NULL);
    /* Writes in parts, from another address the second time, and no buffers while idle. */
    saanru_ssl.SSL_CTX_ctrl(c, SAANRU_SSL_MODE, 1 | 2 | 0x10, NULL);
    saanru_ssl.SSL_CTX_set_default_passwd_cb(c, saanru_tls_no_password);
    saanru_tls_context* x = (saanru_tls_context*)calloc(1, sizeof *x);
    if (!x) saanru_no_memory();
    x->owners = 1;
    x->c = c;
    x->serves = serves;
    return x;
}

static bool saanru_tls_can_read(const char* path) {
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd >= 0) close(fd);
    return fd >= 0;
}

/* A client that trusts whom the system trusts. */
static void* saanru_tls_client(void) {
    saanru_tls_context* x = saanru_tls_context_new(false);
    if (!x) return NULL;
    saanru_ssl.SSL_CTX_set_verify(x->c, 1, NULL);
    saanru_ssl.SSL_CTX_set_default_verify_paths(x->c);
    /* An OpenSSL of one's own may look in a folder that nobody has filled. */
    if (!getenv("SSL_CERT_FILE") && !saanru_tls_can_read(saanru_ssl.X509_get_default_cert_file())) {
        static const char* const files[] = {
            "/etc/ssl/certs/ca-certificates.crt", "/etc/pki/tls/certs/ca-bundle.crt", "/etc/ssl/ca-bundle.pem", "/etc/ssl/cert.pem",
        };
        for (size_t i = 0; i < sizeof files / sizeof *files; i++)
            if (saanru_tls_can_read(files[i])) { saanru_ssl.SSL_CTX_load_verify_locations(x->c, files[i], NULL); break; }
    }
    saanru_tls_forget();
    return x;
}
static bool saanru_tls_missing(void* context) { return context == NULL; }

static bool saanru_tls_trust(void* context, saanru_str path) {
    char* p = saanru_cstr(path);
    saanru_tls_forget();
    bool ok = saanru_tls_can_read(p);
    if (!ok) saanru_net_say("read the certificates in", p, strerror(errno));
    else if (!(ok = saanru_ssl.SSL_CTX_load_verify_locations(((saanru_tls_context*)context)->c, p, NULL) == 1)) saanru_net_say("read the certificates in", p, saanru_tls_reason());
    saanru_free(p);
    return ok;
}
static void saanru_tls_trust_all(void* context) {
    saanru_tls_context* x = (saanru_tls_context*)context;
    x->trusts_all = true;
    saanru_ssl.SSL_CTX_set_verify(x->c, 0, NULL);
}

/* The one protocol there is, if the other side has it too. */
static int saanru_tls_choose(void* s, const unsigned char** out, unsigned char* size, const unsigned char* in, unsigned int n, void* context) {
    saanru_tls_context* x = (saanru_tls_context*)context;
    size_t want = strlen(x->protocol);
    (void)s;
    for (unsigned int i = 0; i < n && i + in[i] < n; i += in[i] + 1u)
        if (in[i] == want && memcmp(in + i + 1, x->protocol, want) == 0) {
            *out = in + i + 1;
            *size = (unsigned char)want;
            return 0;
        }
    return 2;
}
static void saanru_tls_protocol(void* context, saanru_str name) {
    saanru_tls_context* x = (saanru_tls_context*)context;
    unsigned char list[33];
    if (name.len < 1 || name.len > 31) return;
    memcpy(x->protocol, name.ptr, (size_t)name.len);
    x->protocol[name.len] = 0;
    list[0] = (unsigned char)name.len;
    memcpy(list + 1, name.ptr, (size_t)name.len);
    if (x->serves) saanru_ssl.SSL_CTX_set_alpn_select_cb(x->c, saanru_tls_choose, x);
    else saanru_ssl.SSL_CTX_set_alpn_protos(x->c, list, (unsigned int)name.len + 1);
}

/* One for all that ask for nothing special: reading the list of authorities takes a while. */
static void* saanru_tls_usual(bool http) {
    void** c = &saanru_ssl.asks[http];
    if (!*c) {
        *c = saanru_tls_client();
        if (*c && http) saanru_tls_protocol(*c, (saanru_str){ "http/1.1", 8 });
    }
    if (*c) saanru_tls_context_share(*c);
    return *c;
}

/* A server with a certificate, those between it and its authority, and its key. */
static void* saanru_tls_server(saanru_str chain, saanru_str key) {
    saanru_tls_context* x = saanru_tls_context_new(true);
    if (!x) return NULL;
    char* certificate = saanru_cstr(chain);
    char* secret = saanru_cstr(key);
    bool ok = false;
    if (!saanru_tls_can_read(certificate)) saanru_net_say("read the certificate", certificate, strerror(errno));
    else if (!saanru_tls_can_read(secret)) saanru_net_say("read the key", secret, strerror(errno));
    else if (saanru_ssl.SSL_CTX_use_certificate_chain_file(x->c, certificate) != 1) saanru_net_say("use the certificate", certificate, saanru_tls_reason());
    else if (saanru_ssl.SSL_CTX_use_PrivateKey_file(x->c, secret, 1) != 1) saanru_net_say("use the key", secret, saanru_tls_reason());
    else if (saanru_ssl.SSL_CTX_check_private_key(x->c) != 1) saanru_net_say("use the key", secret, "it belongs to another certificate");
    else ok = true;
    saanru_free(certificate);
    saanru_free(secret);
    if (!ok) { saanru_tls_context_free(x); return NULL; }
    /* With TLS 1.2 only what keeps old traffic secret when the key leaks, and cannot be
       guessed at. A client that comes back shows its ticket, which every worker can read. */
    saanru_ssl.SSL_CTX_set_cipher_list(x->c, "ECDHE+AESGCM:ECDHE+CHACHA20");
    saanru_ssl.SSL_CTX_ctrl(x->c, SAANRU_SSL_SESSION_CACHE, 0, NULL);
    saanru_ssl.SSL_CTX_set_session_id_context(x->c, (const unsigned char*)"saanru", 5);
    return x;
}

/* ---- One connection. */
typedef struct {
    saanru_net* under;
    void* s;
    saanru_tls_context* context;
    char* held;                         /* read already, but not asked for yet */
    int held_at, held_end;
    bool spoken, failed;                /* the handshake is done; nothing more can be said */
} saanru_tls;

/* Reads more than it is asked for: a record comes as a head of five bytes and the rest, which
   would be two system calls. */
static int saanru_tls_bio_read(void* bio, char* to, int most) {
    static SAANRU_PER_THREAD char part[32768];
    saanru_tls* t = (saanru_tls*)saanru_ssl.BIO_get_data(bio);
    saanru_ssl.BIO_clear_flags(bio, SAANRU_BIO_READ | SAANRU_BIO_WRITE | SAANRU_BIO_RETRY);
    if (!t->held) {
        int64_t n = saanru_net_try_read(t->under, part, sizeof part);
        if (n == SAANRU_NET_BLOCKS) saanru_ssl.BIO_set_flags(bio, SAANRU_BIO_READ | SAANRU_BIO_RETRY);
        if (n <= 0) return n == 0 ? 0 : -1;
        if (n <= most) { memcpy(to, part, (size_t)n); return (int)n; }
        memcpy(to, part, (size_t)most);
        t->held = (char*)malloc((size_t)(n - most));
        if (!t->held) saanru_no_memory();
        memcpy(t->held, part + most, (size_t)(n - most));
        t->held_at = 0;
        t->held_end = (int)n - most;
        return most;
    }
    int n = t->held_end - t->held_at < most ? t->held_end - t->held_at : most;
    memcpy(to, t->held + t->held_at, (size_t)n);
    t->held_at += n;
    if (t->held_at == t->held_end) { free(t->held); t->held = NULL; }
    return n;
}
static int saanru_tls_bio_write(void* bio, const char* from, int n) {
    saanru_tls* t = (saanru_tls*)saanru_ssl.BIO_get_data(bio);
    struct iovec part = { (void*)(uintptr_t)from, (size_t)n };
    saanru_ssl.BIO_clear_flags(bio, SAANRU_BIO_READ | SAANRU_BIO_WRITE | SAANRU_BIO_RETRY);
    int64_t sent = saanru_net_try_write(t->under, &part, 1);
    if (sent == SAANRU_NET_BLOCKS) saanru_ssl.BIO_set_flags(bio, SAANRU_BIO_WRITE | SAANRU_BIO_RETRY);
    return sent < 0 ? -1 : (int)sent;
}
static long saanru_tls_bio_ctrl(void* bio, int what, long n, void* p) {
    (void)bio; (void)n; (void)p;
    return what == 11;                  /* to flush, of which there is nothing to do */
}

/* After a call that did not succeed: 0 to try again, or what went wrong. `writes` says for
   whom it is, as another task may do the other thing. */
static int64_t saanru_tls_again(saanru_tls* t, int result, bool writes) {
    int error = errno, why = saanru_ssl.SSL_get_error(t->s, result);
    if (why == SAANRU_SSL_WANT_READ || why == SAANRU_SSL_WANT_WRITE) {
        bool out = why == SAANRU_SSL_WANT_WRITE;
        if (out != writes && t->under->watch.waiting[out].first) { saanru_task_nap(1); return saanru_here->now->doomed && !saanru_here->now->ending ? SAANRU_NET_LATE : 0; }
        return saanru_net_wait(t->under, out);
    }
    if (why == SAANRU_SSL_ENDED) return 1;
    t->failed = true;
    errno = error;
    if (why == SAANRU_SSL_SYSCALL && error == 0) errno = ECONNRESET;
    return SAANRU_NET_FAILED;
}

static int64_t saanru_tls_read(saanru_net* s, void* to, int64_t most) {
    saanru_tls* t = (saanru_tls*)s->inner;
    for (;;) {
        if (t->failed) { errno = ECONNRESET; return SAANRU_NET_FAILED; }
        saanru_tls_forget();
        errno = 0;
        int n = saanru_ssl.SSL_read(t->s, to, (int)saanru_min_i(most, INT32_MAX));
        if (n > 0) return n;
        int64_t code = saanru_tls_again(t, n, false);
        if (code == 1) return 0;
        if (code < 0) return code;
        if (s->layer == NULL) { errno = EBADF; return SAANRU_NET_FAILED; }
    }
}
static int64_t saanru_tls_write(saanru_net* s, const char* from, int64_t n) {
    saanru_tls* t = (saanru_tls*)s->inner;
    while (n > 0) {
        if (t->failed) { errno = EPIPE; return SAANRU_NET_FAILED; }
        saanru_tls_forget();
        errno = 0;
        int sent = saanru_ssl.SSL_write(t->s, from, (int)saanru_min_i(n, INT32_MAX));
        if (sent > 0) { from += sent; n -= sent; continue; }
        int64_t code = saanru_tls_again(t, sent, true);
        if (code == 1) { errno = EPIPE; return SAANRU_NET_FAILED; }
        if (code < 0) return code;
        if (s->layer == NULL) { errno = EBADF; return SAANRU_NET_FAILED; }
    }
    return 0;
}
static bool saanru_tls_holds(saanru_net* s) {
    saanru_tls* t = (saanru_tls*)s->inner;
    return t->held || saanru_ssl.SSL_pending(t->s) > 0;
}
static void saanru_tls_finish(saanru_net* s) {
    saanru_tls* t = (saanru_tls*)s->inner;
    if (!t->spoken || t->failed) return;
    saanru_tls_forget();
    saanru_ssl.SSL_shutdown(t->s);
    t->spoken = false;
}
static void saanru_tls_free(saanru_net* s) {
    saanru_tls* t = (saanru_tls*)s->inner;
    if (!s->broken) saanru_tls_finish(s);
    saanru_ssl.SSL_free(t->s);
    saanru_tls_context_free(t->context);
    free(t->held);
    free(t);
    s->inner = NULL;
}
static const saanru_net_layer saanru_tls_layer = { saanru_tls_read, saanru_tls_write, saanru_tls_holds, saanru_tls_finish, saanru_tls_free };

/* Only a phone makes a connection and encrypts it in one: see `tls_phone.c`. */
static bool saanru_tls_dials(void) { return false; }
static void* saanru_tls_dial(void* context, saanru_str address, int64_t ms) { (void)context; (void)address; (void)ms; return NULL; }

/* Encrypts a connection from here on. `host` is whom a client wants to talk to. */
static bool saanru_tls_start(void* socket, void* context, saanru_str host) {
    saanru_net* s = (saanru_net*)socket;
    saanru_tls_context* x = (saanru_tls_context*)context;
    char name[80], why[400];
    saanru_net_name(&s->other.any, name, sizeof name);
    if (s->watch.fd < 0 || s->layer) { saanru_net_say("start TLS with", name, s->layer ? "it is encrypted already" : "the connection is closed"); return false; }
    saanru_tls_forget();
    saanru_tls* t = (saanru_tls*)calloc(1, sizeof *t);
    if (!t) saanru_no_memory();
    t->under = s;
    t->context = x;
    t->s = saanru_ssl.SSL_new(x->c);
    void* bio = saanru_ssl.BIO_new(saanru_ssl.bio);
    if (!t->s || !bio) saanru_no_memory();
    saanru_ssl.BIO_set_data(bio, t);
    saanru_ssl.BIO_set_init(bio, 1);
    saanru_ssl.SSL_set_bio(t->s, bio, bio);
    saanru_tls_context_share(x);
    s->inner = t;
    s->layer = &saanru_tls_layer;
    if (x->serves) {
        saanru_ssl.SSL_set_accept_state(t->s);
    } else {
        char* h = saanru_cstr(host);
        unsigned char ip[16];
        bool is_ip = inet_pton(AF_INET, h, ip) == 1 || inet_pton(AF_INET6, h, ip) == 1;
        void* p = saanru_ssl.SSL_get0_param(t->s);
        saanru_ssl.X509_VERIFY_PARAM_set_hostflags(p, 4);
        /* Without a name to compare, any certificate of anybody would do. */
        bool named = *h && (is_ip ? saanru_ssl.X509_VERIFY_PARAM_set1_ip_asc(p, h) : saanru_ssl.X509_VERIFY_PARAM_set1_host(p, h, 0)) == 1;
        if (!is_ip && *h) saanru_ssl.SSL_ctrl(t->s, SAANRU_SSL_SNI, 0, h);
        saanru_ssl.SSL_set_connect_state(t->s);
        saanru_free(h);
        if (!named && !x->trusts_all) { saanru_net_say("start TLS with", name, "it needs the name of the host"); return false; }
    }
    for (;;) {
        saanru_tls_forget();
        errno = 0;
        int n = saanru_ssl.SSL_do_handshake(t->s);
        if (n == 1) { t->spoken = true; return true; }
        int64_t code = saanru_tls_again(t, n, false);
        if (s->layer == NULL) { saanru_net_say("start TLS with", name, "the connection is closed"); return false; }
        if (code == 0) continue;
        long bad = x->serves ? 0 : saanru_ssl.SSL_get_verify_result(t->s);
        unsigned long e = saanru_ssl.ERR_get_error();
        const char* reason = e ? saanru_ssl.ERR_reason_error_string(e) : NULL;
        if (code == SAANRU_NET_LATE) snprintf(why, sizeof why, "it took too long");
        /* LibreSSL has no words for the first two. */
        else if (bad) snprintf(why, sizeof why, "its certificate was refused: %s", bad == 62 ? "hostname mismatch" : bad == 64 ? "IP address mismatch" : saanru_ssl.X509_verify_cert_error_string(bad));
        else snprintf(why, sizeof why, "%s", reason ? reason : code == 1 || errno == ECONNRESET ? "the other side ended the connection" : strerror(errno));
        saanru_net_say("start TLS with", name, why);
        t->failed = true;
        saanru_net_mind();
        return false;
    }
}
static saanru_string saanru_tls_version(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    const char* v = s->layer == &saanru_tls_layer ? saanru_ssl.SSL_get_version(((saanru_tls*)s->inner)->s) : "";
    return saanru_string_from(v, (int64_t)strlen(v));
}
