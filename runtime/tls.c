/* TLS for `std::tls`, with the OpenSSL or LibreSSL that is on the machine when the program
   runs: nothing has to be installed to build one, and a program goes on to work after an
   update. The headers are not needed either, so what is used of them is written here. */
#include <dlfcn.h>

#define KRAIT_TLS_CALLS(X) \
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

#define KRAIT_TLS_FIELD(ret, name, args) ret (*name) args;
static struct {
    bool ready;
    void* bio;                          /* how it reads and writes through a `krait_net` */
    void* asks[2];                      /* what clients without wishes use; the second for HTTP */
    char missing[1024];                 /* why there is none */
    unsigned long (*SSL_CTX_set_options)(void* c, unsigned long flags);     /* or NULL: a macro */
    KRAIT_TLS_CALLS(KRAIT_TLS_FIELD)
} krait_ssl;

/* Values of the headers. */
enum {
    KRAIT_SSL_MODE = 33, KRAIT_SSL_SESSION_CACHE = 44, KRAIT_SSL_SNI = 55, KRAIT_SSL_LEAST = 123, KRAIT_SSL_OPTIONS = 32,
    KRAIT_SSL_TLS12 = 0x0303, KRAIT_SSL_WANT_READ = 2, KRAIT_SSL_WANT_WRITE = 3, KRAIT_SSL_SYSCALL = 5, KRAIT_SSL_ENDED = 6,
    KRAIT_BIO_READ = 1, KRAIT_BIO_WRITE = 2, KRAIT_BIO_RETRY = 8
};

/* ---- The library. */
static bool krait_tls_take(void* lib) {
#define KRAIT_TLS_LOAD(ret, name, args) *(void**)(void*)&krait_ssl.name = dlsym(lib, #name); if (!krait_ssl.name) return false;
    KRAIT_TLS_CALLS(KRAIT_TLS_LOAD)
    *(void**)(void*)&krait_ssl.SSL_CTX_set_options = dlsym(lib, "SSL_CTX_set_options");
    return true;
}

static int krait_tls_bio_read(void* bio, char* to, int most);
static int krait_tls_bio_write(void* bio, const char* from, int n);
static long krait_tls_bio_ctrl(void* bio, int what, long n, void* p);

static bool krait_tls_open(const char* path) {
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
    if (!krait_tls_take(lib)) return false;
    void* m = krait_ssl.BIO_meth_new(127 | 0x0400, "krait");
    if (!m) return false;
    krait_ssl.BIO_meth_set_read(m, krait_tls_bio_read);
    krait_ssl.BIO_meth_set_write(m, krait_tls_bio_write);
    krait_ssl.BIO_meth_set_ctrl(m, krait_tls_bio_ctrl);
    krait_ssl.bio = m;
    return krait_ssl.ready = true;
}

/* Whether there is a library, which is looked for once. */
static bool krait_tls_ready(void) {
    if (krait_ssl.ready) return true;
    if (krait_ssl.missing[0]) return false;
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
    const char* folder = getenv("KRAIT_OPENSSL");
    if (folder && *folder) {
        char path[PATH_MAX];
        for (size_t i = 0; i < sizeof names / sizeof *names; i++)
            for (int j = 0; j < 2; j++) {
                snprintf(path, sizeof path, "%s/%s%s", folder, j ? "lib/" : "", names[i]);
                /* Those of macOS are no files. The last name has no number, see above. */
                bool numbered = i + 1 < sizeof names / sizeof *names;
                if ((access(path, R_OK) == 0 || numbered) && krait_tls_open(path)) return true;
            }
        snprintf(krait_ssl.missing, sizeof krait_ssl.missing, "KRAIT_OPENSSL names the folder `%.400s`, but there is no OpenSSL 1.1 or newer in it", folder);
        return false;
    }
    for (size_t i = 0; i < sizeof places / sizeof *places; i++) if (krait_tls_open(places[i])) return true;
    snprintf(krait_ssl.missing, sizeof krait_ssl.missing, "there is no OpenSSL here; %s, or name its folder in KRAIT_OPENSSL", how);
    return false;
}

/* ---- What a client or a server offers and asks for. */
typedef struct { int64_t owners; void* c; bool serves, trusts_all; char protocol[32]; } krait_tls_context;

static void krait_tls_context_share(void* context) { ((krait_tls_context*)context)->owners++; }
static void krait_tls_context_free(void* context) {
    krait_tls_context* x = (krait_tls_context*)context;
    if (--x->owners) return;
    krait_ssl.SSL_CTX_free(x->c);
    free(x);
}

/* What went wrong before must not count for the next call. To clear a list that is empty
   takes longer than to encrypt a short answer. */
static void krait_tls_forget(void) { if (krait_ssl.ERR_peek_error()) krait_ssl.ERR_clear_error(); }
static int krait_tls_no_password(char* to, int room, int writes, void* arg) { (void)to; (void)room; (void)writes; (void)arg; return -1; }
static const char* krait_tls_reason(void) {
    unsigned long e = krait_ssl.ERR_get_error();
    const char* why = e ? krait_ssl.ERR_reason_error_string(e) : NULL;
    return why ? why : "it was refused";
}

static krait_tls_context* krait_tls_context_new(bool serves) {
    if (!krait_tls_ready()) { snprintf(krait_net_said, sizeof krait_net_said, "cannot use TLS: %.900s", krait_ssl.missing); return NULL; }
    krait_tls_forget();
    void* c = krait_ssl.SSL_CTX_new(serves ? krait_ssl.TLS_server_method() : krait_ssl.TLS_client_method());
    if (!c) { krait_net_say("use", "TLS", krait_tls_reason()); return NULL; }
    /* Neither compression nor a second handshake, which both have led to attacks. */
    unsigned long options = 1ul << 17 | 1ul << 30;
    if (krait_ssl.SSL_CTX_set_options) krait_ssl.SSL_CTX_set_options(c, options);
    else krait_ssl.SSL_CTX_ctrl(c, KRAIT_SSL_OPTIONS, (long)options, NULL);
    krait_ssl.SSL_CTX_ctrl(c, KRAIT_SSL_LEAST, KRAIT_SSL_TLS12, NULL);
    /* Writes in parts, from another address the second time, and no buffers while idle. */
    krait_ssl.SSL_CTX_ctrl(c, KRAIT_SSL_MODE, 1 | 2 | 0x10, NULL);
    krait_ssl.SSL_CTX_set_default_passwd_cb(c, krait_tls_no_password);
    krait_tls_context* x = (krait_tls_context*)calloc(1, sizeof *x);
    if (!x) krait_no_memory();
    x->owners = 1;
    x->c = c;
    x->serves = serves;
    return x;
}

static bool krait_tls_can_read(const char* path) {
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    if (fd >= 0) close(fd);
    return fd >= 0;
}

/* A client that trusts whom the system trusts. */
static void* krait_tls_client(void) {
    krait_tls_context* x = krait_tls_context_new(false);
    if (!x) return NULL;
    krait_ssl.SSL_CTX_set_verify(x->c, 1, NULL);
    krait_ssl.SSL_CTX_set_default_verify_paths(x->c);
    /* An OpenSSL of one's own may look in a folder that nobody has filled. */
    if (!getenv("SSL_CERT_FILE") && !krait_tls_can_read(krait_ssl.X509_get_default_cert_file())) {
        static const char* const files[] = {
            "/etc/ssl/certs/ca-certificates.crt", "/etc/pki/tls/certs/ca-bundle.crt", "/etc/ssl/ca-bundle.pem", "/etc/ssl/cert.pem",
        };
        for (size_t i = 0; i < sizeof files / sizeof *files; i++)
            if (krait_tls_can_read(files[i])) { krait_ssl.SSL_CTX_load_verify_locations(x->c, files[i], NULL); break; }
    }
    krait_tls_forget();
    return x;
}
static bool krait_tls_missing(void* context) { return context == NULL; }

static bool krait_tls_trust(void* context, krait_str path) {
    char* p = krait_cstr(path);
    krait_tls_forget();
    bool ok = krait_tls_can_read(p);
    if (!ok) krait_net_say("read the certificates in", p, strerror(errno));
    else if (!(ok = krait_ssl.SSL_CTX_load_verify_locations(((krait_tls_context*)context)->c, p, NULL) == 1)) krait_net_say("read the certificates in", p, krait_tls_reason());
    krait_free(p);
    return ok;
}
static void krait_tls_trust_all(void* context) {
    krait_tls_context* x = (krait_tls_context*)context;
    x->trusts_all = true;
    krait_ssl.SSL_CTX_set_verify(x->c, 0, NULL);
}

/* The one protocol there is, if the other side has it too. */
static int krait_tls_choose(void* s, const unsigned char** out, unsigned char* size, const unsigned char* in, unsigned int n, void* context) {
    krait_tls_context* x = (krait_tls_context*)context;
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
static void krait_tls_protocol(void* context, krait_str name) {
    krait_tls_context* x = (krait_tls_context*)context;
    unsigned char list[33];
    if (name.len < 1 || name.len > 31) return;
    memcpy(x->protocol, name.ptr, (size_t)name.len);
    x->protocol[name.len] = 0;
    list[0] = (unsigned char)name.len;
    memcpy(list + 1, name.ptr, (size_t)name.len);
    if (x->serves) krait_ssl.SSL_CTX_set_alpn_select_cb(x->c, krait_tls_choose, x);
    else krait_ssl.SSL_CTX_set_alpn_protos(x->c, list, (unsigned int)name.len + 1);
}

/* One for all that ask for nothing special: reading the list of authorities takes a while. */
static void* krait_tls_usual(bool http) {
    void** c = &krait_ssl.asks[http];
    if (!*c) {
        *c = krait_tls_client();
        if (*c && http) krait_tls_protocol(*c, (krait_str){ "http/1.1", 8 });
    }
    if (*c) krait_tls_context_share(*c);
    return *c;
}

/* A server with a certificate, those between it and its authority, and its key. */
static void* krait_tls_server(krait_str chain, krait_str key) {
    krait_tls_context* x = krait_tls_context_new(true);
    if (!x) return NULL;
    char* certificate = krait_cstr(chain);
    char* secret = krait_cstr(key);
    bool ok = false;
    if (!krait_tls_can_read(certificate)) krait_net_say("read the certificate", certificate, strerror(errno));
    else if (!krait_tls_can_read(secret)) krait_net_say("read the key", secret, strerror(errno));
    else if (krait_ssl.SSL_CTX_use_certificate_chain_file(x->c, certificate) != 1) krait_net_say("use the certificate", certificate, krait_tls_reason());
    else if (krait_ssl.SSL_CTX_use_PrivateKey_file(x->c, secret, 1) != 1) krait_net_say("use the key", secret, krait_tls_reason());
    else if (krait_ssl.SSL_CTX_check_private_key(x->c) != 1) krait_net_say("use the key", secret, "it belongs to another certificate");
    else ok = true;
    krait_free(certificate);
    krait_free(secret);
    if (!ok) { krait_tls_context_free(x); return NULL; }
    /* With TLS 1.2 only what keeps old traffic secret when the key leaks, and cannot be
       guessed at. A client that comes back shows its ticket, which every worker can read. */
    krait_ssl.SSL_CTX_set_cipher_list(x->c, "ECDHE+AESGCM:ECDHE+CHACHA20");
    krait_ssl.SSL_CTX_ctrl(x->c, KRAIT_SSL_SESSION_CACHE, 0, NULL);
    krait_ssl.SSL_CTX_set_session_id_context(x->c, (const unsigned char*)"krait", 5);
    return x;
}

/* ---- One connection. */
typedef struct {
    krait_net* under;
    void* s;
    krait_tls_context* context;
    char* held;                         /* read already, but not asked for yet */
    int held_at, held_end;
    bool spoken, failed;                /* the handshake is done; nothing more can be said */
} krait_tls;

/* Reads more than it is asked for: a record comes as a head of five bytes and the rest, which
   would be two system calls. */
static int krait_tls_bio_read(void* bio, char* to, int most) {
    static KRAIT_PER_THREAD char part[32768];
    krait_tls* t = (krait_tls*)krait_ssl.BIO_get_data(bio);
    krait_ssl.BIO_clear_flags(bio, KRAIT_BIO_READ | KRAIT_BIO_WRITE | KRAIT_BIO_RETRY);
    if (!t->held) {
        int64_t n = krait_net_try_read(t->under, part, sizeof part);
        if (n == KRAIT_NET_BLOCKS) krait_ssl.BIO_set_flags(bio, KRAIT_BIO_READ | KRAIT_BIO_RETRY);
        if (n <= 0) return n == 0 ? 0 : -1;
        if (n <= most) { memcpy(to, part, (size_t)n); return (int)n; }
        memcpy(to, part, (size_t)most);
        t->held = (char*)malloc((size_t)(n - most));
        if (!t->held) krait_no_memory();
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
static int krait_tls_bio_write(void* bio, const char* from, int n) {
    krait_tls* t = (krait_tls*)krait_ssl.BIO_get_data(bio);
    struct iovec part = { (void*)(uintptr_t)from, (size_t)n };
    krait_ssl.BIO_clear_flags(bio, KRAIT_BIO_READ | KRAIT_BIO_WRITE | KRAIT_BIO_RETRY);
    int64_t sent = krait_net_try_write(t->under, &part, 1);
    if (sent == KRAIT_NET_BLOCKS) krait_ssl.BIO_set_flags(bio, KRAIT_BIO_WRITE | KRAIT_BIO_RETRY);
    return sent < 0 ? -1 : (int)sent;
}
static long krait_tls_bio_ctrl(void* bio, int what, long n, void* p) {
    (void)bio; (void)n; (void)p;
    return what == 11;                  /* to flush, of which there is nothing to do */
}

/* After a call that did not succeed: 0 to try again, or what went wrong. `writes` says for
   whom it is, as another task may do the other thing. */
static int64_t krait_tls_again(krait_tls* t, int result, bool writes) {
    int error = errno, why = krait_ssl.SSL_get_error(t->s, result);
    if (why == KRAIT_SSL_WANT_READ || why == KRAIT_SSL_WANT_WRITE) {
        bool out = why == KRAIT_SSL_WANT_WRITE;
        if (out != writes && t->under->watch.waiting[out].first) { krait_task_nap(1); return krait_here->now->doomed && !krait_here->now->ending ? KRAIT_NET_LATE : 0; }
        return krait_net_wait(t->under, out);
    }
    if (why == KRAIT_SSL_ENDED) return 1;
    t->failed = true;
    errno = error;
    if (why == KRAIT_SSL_SYSCALL && error == 0) errno = ECONNRESET;
    return KRAIT_NET_FAILED;
}

static int64_t krait_tls_read(krait_net* s, void* to, int64_t most) {
    krait_tls* t = (krait_tls*)s->inner;
    for (;;) {
        if (t->failed) { errno = ECONNRESET; return KRAIT_NET_FAILED; }
        krait_tls_forget();
        errno = 0;
        int n = krait_ssl.SSL_read(t->s, to, (int)krait_min_i(most, INT32_MAX));
        if (n > 0) return n;
        int64_t code = krait_tls_again(t, n, false);
        if (code == 1) return 0;
        if (code < 0) return code;
        if (s->layer == NULL) { errno = EBADF; return KRAIT_NET_FAILED; }
    }
}
static int64_t krait_tls_write(krait_net* s, const char* from, int64_t n) {
    krait_tls* t = (krait_tls*)s->inner;
    while (n > 0) {
        if (t->failed) { errno = EPIPE; return KRAIT_NET_FAILED; }
        krait_tls_forget();
        errno = 0;
        int sent = krait_ssl.SSL_write(t->s, from, (int)krait_min_i(n, INT32_MAX));
        if (sent > 0) { from += sent; n -= sent; continue; }
        int64_t code = krait_tls_again(t, sent, true);
        if (code == 1) { errno = EPIPE; return KRAIT_NET_FAILED; }
        if (code < 0) return code;
        if (s->layer == NULL) { errno = EBADF; return KRAIT_NET_FAILED; }
    }
    return 0;
}
static bool krait_tls_holds(krait_net* s) {
    krait_tls* t = (krait_tls*)s->inner;
    return t->held || krait_ssl.SSL_pending(t->s) > 0;
}
static void krait_tls_finish(krait_net* s) {
    krait_tls* t = (krait_tls*)s->inner;
    if (!t->spoken || t->failed) return;
    krait_tls_forget();
    krait_ssl.SSL_shutdown(t->s);
    t->spoken = false;
}
static void krait_tls_free(krait_net* s) {
    krait_tls* t = (krait_tls*)s->inner;
    if (!s->broken) krait_tls_finish(s);
    krait_ssl.SSL_free(t->s);
    krait_tls_context_free(t->context);
    free(t->held);
    free(t);
    s->inner = NULL;
}
static const krait_net_layer krait_tls_layer = { krait_tls_read, krait_tls_write, krait_tls_holds, krait_tls_finish, krait_tls_free };

/* Encrypts a connection from here on. `host` is whom a client wants to talk to. */
static bool krait_tls_start(void* socket, void* context, krait_str host) {
    krait_net* s = (krait_net*)socket;
    krait_tls_context* x = (krait_tls_context*)context;
    char name[80], why[400];
    krait_net_name(&s->other.any, name, sizeof name);
    if (s->watch.fd < 0 || s->layer) { krait_net_say("start TLS with", name, s->layer ? "it is encrypted already" : "the connection is closed"); return false; }
    krait_tls_forget();
    krait_tls* t = (krait_tls*)calloc(1, sizeof *t);
    if (!t) krait_no_memory();
    t->under = s;
    t->context = x;
    t->s = krait_ssl.SSL_new(x->c);
    void* bio = krait_ssl.BIO_new(krait_ssl.bio);
    if (!t->s || !bio) krait_no_memory();
    krait_ssl.BIO_set_data(bio, t);
    krait_ssl.BIO_set_init(bio, 1);
    krait_ssl.SSL_set_bio(t->s, bio, bio);
    krait_tls_context_share(x);
    s->inner = t;
    s->layer = &krait_tls_layer;
    if (x->serves) {
        krait_ssl.SSL_set_accept_state(t->s);
    } else {
        char* h = krait_cstr(host);
        unsigned char ip[16];
        bool is_ip = inet_pton(AF_INET, h, ip) == 1 || inet_pton(AF_INET6, h, ip) == 1;
        void* p = krait_ssl.SSL_get0_param(t->s);
        krait_ssl.X509_VERIFY_PARAM_set_hostflags(p, 4);
        /* Without a name to compare, any certificate of anybody would do. */
        bool named = *h && (is_ip ? krait_ssl.X509_VERIFY_PARAM_set1_ip_asc(p, h) : krait_ssl.X509_VERIFY_PARAM_set1_host(p, h, 0)) == 1;
        if (!is_ip && *h) krait_ssl.SSL_ctrl(t->s, KRAIT_SSL_SNI, 0, h);
        krait_ssl.SSL_set_connect_state(t->s);
        krait_free(h);
        if (!named && !x->trusts_all) { krait_net_say("start TLS with", name, "it needs the name of the host"); return false; }
    }
    for (;;) {
        krait_tls_forget();
        errno = 0;
        int n = krait_ssl.SSL_do_handshake(t->s);
        if (n == 1) { t->spoken = true; return true; }
        int64_t code = krait_tls_again(t, n, false);
        if (s->layer == NULL) { krait_net_say("start TLS with", name, "the connection is closed"); return false; }
        if (code == 0) continue;
        long bad = x->serves ? 0 : krait_ssl.SSL_get_verify_result(t->s);
        unsigned long e = krait_ssl.ERR_get_error();
        const char* reason = e ? krait_ssl.ERR_reason_error_string(e) : NULL;
        if (code == KRAIT_NET_LATE) snprintf(why, sizeof why, "it took too long");
        /* LibreSSL has no words for the first two. */
        else if (bad) snprintf(why, sizeof why, "its certificate was refused: %s", bad == 62 ? "hostname mismatch" : bad == 64 ? "IP address mismatch" : krait_ssl.X509_verify_cert_error_string(bad));
        else snprintf(why, sizeof why, "%s", reason ? reason : code == 1 || errno == ECONNRESET ? "the other side ended the connection" : strerror(errno));
        krait_net_say("start TLS with", name, why);
        t->failed = true;
        krait_net_mind();
        return false;
    }
}
static krait_string krait_tls_version(void* socket) {
    krait_net* s = (krait_net*)socket;
    const char* v = s->layer == &krait_tls_layer ? krait_ssl.SSL_get_version(((krait_tls*)s->inner)->s) : "";
    return krait_string_from(v, (int64_t)strlen(v));
}
