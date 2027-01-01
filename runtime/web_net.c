/* Requests and WebSockets of a page, for `std/link_page.snru`. The browser sends them: `web_net.js` is the other half, and
   knows each by its place in memory. What `net.c` has for sockets has the same names here, so `std::http` need
   not know which of the two it is. */
#define SAANRU_NET_JS(name) __attribute__((import_module("saanru_web"), import_name(name)))
typedef struct {
    saanru_watch watch;                  /* its `fd` is -1 once it is closed */
    int64_t owners;
    int64_t until;                      /* when everything has to be over, in ns, or 0 */
} saanru_net;
/* What `saanru_net_js_text` can be asked for. */
enum { SAANRU_NET_WHY, SAANRU_NET_URL, SAANRU_NET_FIELDS, SAANRU_NET_REASON };

SAANRU_NET_JS("net_new") void saanru_net_js_new(saanru_net* s, const char* method, int32_t method_n, const char* url, int32_t url_n, const char* fields, int32_t fields_n, int32_t follows);
SAANRU_NET_JS("net_put") void saanru_net_js_put(saanru_net* s, const char* from, int32_t n);
SAANRU_NET_JS("net_ask") void saanru_net_js_ask(saanru_net* s, const char* body, int32_t n);
SAANRU_NET_JS("net_talk") void saanru_net_js_talk(saanru_net* s, const char* url, int32_t url_n, const char* fields, int32_t fields_n);
/* 0 before the answer is there, then its status, and -1 if there is none or it is over. */
SAANRU_NET_JS("net_status") int32_t saanru_net_js_status(saanru_net* s);
/* How long a text is, which `net_copy` puts into memory then. */
SAANRU_NET_JS("net_text") int32_t saanru_net_js_text(saanru_net* s, int32_t which);
SAANRU_NET_JS("net_copy") void saanru_net_js_copy(saanru_net* s, char* to);
/* How many bytes of the body wait, -1 after the last one, and -2 when it broke off. */
SAANRU_NET_JS("net_waits") int32_t saanru_net_js_waits(saanru_net* s);
SAANRU_NET_JS("net_take") void saanru_net_js_take(saanru_net* s, char* to);
/* The first message that waits: 1 for a text, 2 for bytes, 0 for none so far, and -1 for none any more. */
SAANRU_NET_JS("net_kind") int32_t saanru_net_js_kind(saanru_net* s);
/* Whether it went out: 0 if the WebSocket has ended, and -1 if too much waits already. */
SAANRU_NET_JS("net_say") int32_t saanru_net_js_say(saanru_net* s, const char* text, int32_t n, int32_t is_text);
SAANRU_NET_JS("net_end") void saanru_net_js_end(saanru_net* s, int32_t code, const char* why, int32_t n);
SAANRU_NET_JS("net_code") int32_t saanru_net_js_code(saanru_net* s);
SAANRU_NET_JS("net_close") void saanru_net_js_close(saanru_net* s);

/* The page calls this when there is something new about `s`, and then `ring`. */
__attribute__((export_name("saanru_web_net"))) void saanru_web_net(saanru_net* s) { saanru_watch_event(saanru_here, &s->watch, 1, false); }

static saanru_net* saanru_net_page(void) {
    saanru_net* s = (saanru_net*)calloc(1, sizeof *s);
    if (!s) saanru_no_memory();
    /* The page says by itself what is ready. */
    s->watch.known = 3;
    s->owners = 1;
    saanru_loop_get();
    return s;
}
static void saanru_net_close(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    if (s->watch.fd < 0) return;
    s->watch.fd = -1;
    saanru_watch_close(&s->watch);
    saanru_net_js_close(s);
}
static void saanru_net_share(void* socket) { ((saanru_net*)socket)->owners++; }
static void saanru_net_free(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    if (--s->owners) return;
    saanru_net_close(s);
    free(s);
}
static void saanru_net_deadline(void* socket, int64_t ms) {
    ((saanru_net*)socket)->until = ms < 0 ? 0 : saanru_task_now() + saanru_min_i(ms, INT64_C(1000000000000)) * 1000000;
}

/* Whether something is new before it took too long. If not, nothing may be left half done: the task may have to
   stop here. */
static bool saanru_net_wait(saanru_net* s) {
    s->watch.ready = 0;
    bool is_late = s->until && saanru_task_now() >= s->until;
    if (!is_late && saanru_watch_wait(&s->watch, false, s->until) && s->watch.fd >= 0) return true;
    snprintf(saanru_net_said, sizeof saanru_net_said, "%s", s->watch.fd < 0 ? "the connection is closed" : "it took too long");
    saanru_task_mind(saanru_here);
    return false;
}
static saanru_string saanru_net_page_text(void* socket, int64_t which) {
    saanru_net* s = (saanru_net*)socket;
    int32_t n = saanru_net_js_text(s, (int32_t)which);
    saanru_string out = saanru_string_alloc(n);
    saanru_net_js_copy(s, out.ptr);
    out.len = n;
    return out;
}
static void saanru_net_blame(saanru_net* s) {
    saanru_string why = saanru_net_page_text(s, SAANRU_NET_WHY);
    snprintf(saanru_net_said, sizeof saanru_net_said, "%.*s", (int)why.len, why.ptr);
    saanru_drop_string(&why);
}

/* A request that has not gone out. */
static void* saanru_net_page_new(saanru_str method, saanru_str url, saanru_str fields, bool follows) {
    saanru_net* s = saanru_net_page();
    saanru_net_js_new(s, method.ptr, (int32_t)method.len, url.ptr, (int32_t)url.len, fields.ptr, (int32_t)fields.len, follows);
    return s;
}
/* A part of its body. No browser sends that before all of it is there, but over HTTP/2. */
static bool saanru_net_write(void* socket, saanru_str a, saanru_str b) {
    saanru_net* s = (saanru_net*)socket;
    if (s->until && saanru_task_now() >= s->until) { snprintf(saanru_net_said, sizeof saanru_net_said, "it took too long"); return false; }
    if (a.len) saanru_net_js_put(s, a.ptr, (int32_t)a.len);
    if (b.len) saanru_net_js_put(s, b.ptr, (int32_t)b.len);
    return true;
}
/* Waits for the status. */
static bool saanru_net_page_there(saanru_net* s) {
    int32_t status;
    while ((status = saanru_net_js_status(s)) == 0) if (!saanru_net_wait(s)) return false;
    if (status > 0) return true;
    saanru_net_blame(s);
    return false;
}
/* Sends it, with `body` or what was written, and waits for the head of the answer. */
static bool saanru_net_page_ask(void* socket, saanru_str body) {
    saanru_net* s = (saanru_net*)socket;
    saanru_net_js_ask(s, body.ptr, (int32_t)body.len);
    return saanru_net_page_there(s);
}
static int64_t saanru_net_page_status(void* socket) { return saanru_net_js_status((saanru_net*)socket); }

/* Puts `n` bytes that wait behind a text. */
static void saanru_net_page_take(saanru_net* s, saanru_string* to, int64_t n) {
    if (to->len + n > saanru_string_own(to->ptr)) to->ptr = to->ptr ? saanru_string_room(to->ptr, to->len, n) : saanru_string_alloc(n).ptr;
    saanru_net_js_take(s, to->ptr + to->len);
    to->len += n;
}
/* What has come of the body goes behind `to`: how much, 0 at the end, and -1 when it broke off. */
static int64_t saanru_net_page_read(void* socket, saanru_string* to) {
    saanru_net* s = (saanru_net*)socket;
    int32_t n;
    while ((n = saanru_net_js_waits(s)) == 0) if (!saanru_net_wait(s)) return -1;
    if (n > 0) saanru_net_page_take(s, to, n);
    else if (n == -2) saanru_net_blame(s);
    return n > 0 ? n : n == -1 ? 0 : -1;
}

/* ---- WebSockets. */
static void* saanru_net_page_talk(saanru_str url, saanru_str fields) {
    saanru_net* s = saanru_net_page();
    saanru_net_js_talk(s, url.ptr, (int32_t)url.len, fields.ptr, (int32_t)fields.len);
    return s;
}
static bool saanru_net_page_open(void* socket) { return saanru_net_page_there((saanru_net*)socket); }
/* The next message: 1 for a text, 2 for bytes, 0 when there is none any more, and -1 for one of more than `most` bytes. */
static int64_t saanru_net_page_message(void* socket, saanru_string* to, int64_t most) {
    saanru_net* s = (saanru_net*)socket;
    int32_t kind;
    if (s->watch.fd < 0) return 0;
    while ((kind = saanru_net_js_kind(s)) == 0) if (!saanru_net_wait(s)) return 0;
    if (kind < 0) return 0;
    int64_t n = saanru_net_js_waits(s);
    if (n > most) return -1;
    saanru_net_page_take(s, to, n);
    return kind;
}
static bool saanru_net_page_say(void* socket, saanru_str text, bool is_text) {
    saanru_net* s = (saanru_net*)socket;
    int32_t done = 0;
    /* Nothing tells when a browser has sent what waits. */
    while (s->watch.fd >= 0 && (done = saanru_net_js_say(s, text.ptr, (int32_t)text.len, is_text)) < 0) saanru_task_sleep(2);
    return s->watch.fd >= 0 && done > 0;
}
static void saanru_net_page_end(void* socket, int64_t code, saanru_str why) {
    saanru_net* s = (saanru_net*)socket;
    if (s->watch.fd >= 0) saanru_net_js_end(s, (int32_t)code, why.ptr, (int32_t)why.len);
}
/* Waits a moment until the other side agrees that it is over. */
static void saanru_net_page_rest(void* socket) {
    saanru_net* s = (saanru_net*)socket;
    saanru_net_deadline(s, 2000);
    while (s->watch.fd >= 0 && saanru_net_js_status(s) > 0) if (!saanru_net_wait(s)) return;
}
static int64_t saanru_net_page_code(void* socket) { return saanru_net_js_code((saanru_net*)socket); }
