/* Requests and WebSockets of a page, for `std/link_page.kr`. The browser sends them: `web_net.js` is the other half, and
   knows each by its place in memory. What `net.c` has for sockets has the same names here, so `std::http` need
   not know which of the two it is. */
#define KRAIT_NET_JS(name) __attribute__((import_module("krait_web"), import_name(name)))
typedef struct {
    krait_watch watch;                  /* its `fd` is -1 once it is closed */
    int64_t owners;
    int64_t until;                      /* when everything has to be over, in ns, or 0 */
} krait_net;
/* What `krait_net_js_text` can be asked for. */
enum { KRAIT_NET_WHY, KRAIT_NET_URL, KRAIT_NET_FIELDS, KRAIT_NET_REASON };

KRAIT_NET_JS("net_new") void krait_net_js_new(krait_net* s, const char* method, int32_t method_n, const char* url, int32_t url_n, const char* fields, int32_t fields_n, int32_t follows);
KRAIT_NET_JS("net_put") void krait_net_js_put(krait_net* s, const char* from, int32_t n);
KRAIT_NET_JS("net_ask") void krait_net_js_ask(krait_net* s, const char* body, int32_t n);
KRAIT_NET_JS("net_talk") void krait_net_js_talk(krait_net* s, const char* url, int32_t url_n, const char* fields, int32_t fields_n);
/* 0 before the answer is there, then its status, and -1 if there is none or it is over. */
KRAIT_NET_JS("net_status") int32_t krait_net_js_status(krait_net* s);
/* How long a text is, which `net_copy` puts into memory then. */
KRAIT_NET_JS("net_text") int32_t krait_net_js_text(krait_net* s, int32_t which);
KRAIT_NET_JS("net_copy") void krait_net_js_copy(krait_net* s, char* to);
/* How many bytes of the body wait, -1 after the last one, and -2 when it broke off. */
KRAIT_NET_JS("net_waits") int32_t krait_net_js_waits(krait_net* s);
KRAIT_NET_JS("net_take") void krait_net_js_take(krait_net* s, char* to);
/* The first message that waits: 1 for a text, 2 for bytes, 0 for none so far, and -1 for none any more. */
KRAIT_NET_JS("net_kind") int32_t krait_net_js_kind(krait_net* s);
/* Whether it went out: 0 if the WebSocket has ended, and -1 if too much waits already. */
KRAIT_NET_JS("net_say") int32_t krait_net_js_say(krait_net* s, const char* text, int32_t n, int32_t is_text);
KRAIT_NET_JS("net_end") void krait_net_js_end(krait_net* s, int32_t code, const char* why, int32_t n);
KRAIT_NET_JS("net_code") int32_t krait_net_js_code(krait_net* s);
KRAIT_NET_JS("net_close") void krait_net_js_close(krait_net* s);

/* The page calls this when there is something new about `s`, and then `ring`. */
__attribute__((export_name("krait_web_net"))) void krait_web_net(krait_net* s) { krait_watch_event(krait_here, &s->watch, 1, false); }

static krait_net* krait_net_page(void) {
    krait_net* s = (krait_net*)calloc(1, sizeof *s);
    if (!s) krait_no_memory();
    /* The page says by itself what is ready. */
    s->watch.known = 3;
    s->owners = 1;
    krait_loop_get();
    return s;
}
static void krait_net_close(void* socket) {
    krait_net* s = (krait_net*)socket;
    if (s->watch.fd < 0) return;
    s->watch.fd = -1;
    krait_watch_close(&s->watch);
    krait_net_js_close(s);
}
static void krait_net_share(void* socket) { ((krait_net*)socket)->owners++; }
static void krait_net_free(void* socket) {
    krait_net* s = (krait_net*)socket;
    if (--s->owners) return;
    krait_net_close(s);
    free(s);
}
static void krait_net_deadline(void* socket, int64_t ms) {
    ((krait_net*)socket)->until = ms < 0 ? 0 : krait_task_now() + krait_min_i(ms, INT64_C(1000000000000)) * 1000000;
}

/* Whether something is new before it took too long. If not, nothing may be left half done: the task may have to
   stop here. */
static bool krait_net_wait(krait_net* s) {
    s->watch.ready = 0;
    bool is_late = s->until && krait_task_now() >= s->until;
    if (!is_late && krait_watch_wait(&s->watch, false, s->until) && s->watch.fd >= 0) return true;
    snprintf(krait_net_said, sizeof krait_net_said, "%s", s->watch.fd < 0 ? "the connection is closed" : "it took too long");
    krait_task_mind(krait_here);
    return false;
}
static krait_string krait_net_page_text(void* socket, int64_t which) {
    krait_net* s = (krait_net*)socket;
    int32_t n = krait_net_js_text(s, (int32_t)which);
    krait_string out = krait_string_alloc(n);
    krait_net_js_copy(s, out.ptr);
    out.len = n;
    return out;
}
static void krait_net_blame(krait_net* s) {
    krait_string why = krait_net_page_text(s, KRAIT_NET_WHY);
    snprintf(krait_net_said, sizeof krait_net_said, "%.*s", (int)why.len, why.ptr);
    krait_drop_string(&why);
}

/* A request that has not gone out. */
static void* krait_net_page_new(krait_str method, krait_str url, krait_str fields, bool follows) {
    krait_net* s = krait_net_page();
    krait_net_js_new(s, method.ptr, (int32_t)method.len, url.ptr, (int32_t)url.len, fields.ptr, (int32_t)fields.len, follows);
    return s;
}
/* A part of its body. No browser sends that before all of it is there, but over HTTP/2. */
static bool krait_net_write(void* socket, krait_str a, krait_str b) {
    krait_net* s = (krait_net*)socket;
    if (s->until && krait_task_now() >= s->until) { snprintf(krait_net_said, sizeof krait_net_said, "it took too long"); return false; }
    if (a.len) krait_net_js_put(s, a.ptr, (int32_t)a.len);
    if (b.len) krait_net_js_put(s, b.ptr, (int32_t)b.len);
    return true;
}
/* Waits for the status. */
static bool krait_net_page_there(krait_net* s) {
    int32_t status;
    while ((status = krait_net_js_status(s)) == 0) if (!krait_net_wait(s)) return false;
    if (status > 0) return true;
    krait_net_blame(s);
    return false;
}
/* Sends it, with `body` or what was written, and waits for the head of the answer. */
static bool krait_net_page_ask(void* socket, krait_str body) {
    krait_net* s = (krait_net*)socket;
    krait_net_js_ask(s, body.ptr, (int32_t)body.len);
    return krait_net_page_there(s);
}
static int64_t krait_net_page_status(void* socket) { return krait_net_js_status((krait_net*)socket); }

/* Puts `n` bytes that wait behind a text. */
static void krait_net_page_take(krait_net* s, krait_string* to, int64_t n) {
    if (to->len + n > krait_string_own(to->ptr)) to->ptr = to->ptr ? krait_string_room(to->ptr, to->len, n) : krait_string_alloc(n).ptr;
    krait_net_js_take(s, to->ptr + to->len);
    to->len += n;
}
/* What has come of the body goes behind `to`: how much, 0 at the end, and -1 when it broke off. */
static int64_t krait_net_page_read(void* socket, krait_string* to) {
    krait_net* s = (krait_net*)socket;
    int32_t n;
    while ((n = krait_net_js_waits(s)) == 0) if (!krait_net_wait(s)) return -1;
    if (n > 0) krait_net_page_take(s, to, n);
    else if (n == -2) krait_net_blame(s);
    return n > 0 ? n : n == -1 ? 0 : -1;
}

/* ---- WebSockets. */
static void* krait_net_page_talk(krait_str url, krait_str fields) {
    krait_net* s = krait_net_page();
    krait_net_js_talk(s, url.ptr, (int32_t)url.len, fields.ptr, (int32_t)fields.len);
    return s;
}
static bool krait_net_page_open(void* socket) { return krait_net_page_there((krait_net*)socket); }
/* The next message: 1 for a text, 2 for bytes, 0 when there is none any more, and -1 for one of more than `most` bytes. */
static int64_t krait_net_page_message(void* socket, krait_string* to, int64_t most) {
    krait_net* s = (krait_net*)socket;
    int32_t kind;
    if (s->watch.fd < 0) return 0;
    while ((kind = krait_net_js_kind(s)) == 0) if (!krait_net_wait(s)) return 0;
    if (kind < 0) return 0;
    int64_t n = krait_net_js_waits(s);
    if (n > most) return -1;
    krait_net_page_take(s, to, n);
    return kind;
}
static bool krait_net_page_say(void* socket, krait_str text, bool is_text) {
    krait_net* s = (krait_net*)socket;
    int32_t done = 0;
    /* Nothing tells when a browser has sent what waits. */
    while (s->watch.fd >= 0 && (done = krait_net_js_say(s, text.ptr, (int32_t)text.len, is_text)) < 0) krait_task_sleep(2);
    return s->watch.fd >= 0 && done > 0;
}
static void krait_net_page_end(void* socket, int64_t code, krait_str why) {
    krait_net* s = (krait_net*)socket;
    if (s->watch.fd >= 0) krait_net_js_end(s, (int32_t)code, why.ptr, (int32_t)why.len);
}
/* Waits a moment until the other side agrees that it is over. */
static void krait_net_page_rest(void* socket) {
    krait_net* s = (krait_net*)socket;
    krait_net_deadline(s, 2000);
    while (s->watch.fd >= 0 && krait_net_js_status(s) > 0) if (!krait_net_wait(s)) return;
}
static int64_t krait_net_page_code(void* socket) { return krait_net_js_code((krait_net*)socket); }
