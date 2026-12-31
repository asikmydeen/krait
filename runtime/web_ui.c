/* What `std/ui/web.kr` calls. The page gives what is imported here: `web_ui.js`. A program sends its commands as
   numbers of 32 bits in one buffer, and a text as where it is in memory and how long it is. */
#define KRAIT_PAGE(name) __attribute__((import_module("krait_web"), import_name(name)))
KRAIT_PAGE("ui_open") void krait_page_js_open(const char* title, int32_t n);
KRAIT_PAGE("ui_is_mac") int32_t krait_page_js_is_mac(void);
KRAIT_PAGE("ui_next") int32_t krait_page_js_next(void);
KRAIT_PAGE("ui_number") int32_t krait_page_js_number(int32_t i);
KRAIT_PAGE("ui_real") double krait_page_js_real(int32_t i);
KRAIT_PAGE("ui_grab") void krait_page_js_grab(int32_t n);
/* How long the text of the event is in bytes, and puts it into memory. */
KRAIT_PAGE("ui_text_size") int32_t krait_page_js_text_size(void);
KRAIT_PAGE("ui_text") void krait_page_js_text(char* to);
KRAIT_PAGE("ui_taken") void krait_page_js_taken(void);
KRAIT_PAGE("ui_step") void krait_page_js_step(const int32_t* commands, int32_t n);
KRAIT_PAGE("ui_notify") bool krait_page_js_notify(const char* title, int32_t n, const char* text, int32_t text_n);
KRAIT_PAGE("ui_badge") bool krait_page_js_badge(double n);
KRAIT_PAGE("ui_ask") void krait_page_js_ask(int32_t number, int32_t kind, const char* title, int32_t n, const char* text, int32_t text_n, const char* yes, int32_t yes_n, const char* no, int32_t no_n);

static int32_t* krait_page_words;
static size_t krait_page_count, krait_page_room, krait_page_start;
static krait_loop* krait_page_loop;
static krait_task* krait_page_task;

static void krait_page_open(krait_str title) { krait_page_js_open(title.ptr, (int32_t)title.len); }
static bool krait_page_is_mac(void) { return krait_page_js_is_mac() != 0; }
static int64_t krait_page_next(void) { return krait_page_js_next(); }
static int64_t krait_page_number(int64_t i) { return krait_page_js_number((int32_t)i); }
static double krait_page_real(int64_t i) { return krait_page_js_real((int32_t)i); }
static void krait_page_taken(void) { krait_page_js_taken(); }
static void krait_page_grab(int64_t n) { krait_page_js_grab((int32_t)n); }
static krait_string krait_page_text(void) {
    int32_t n = krait_page_js_text_size();
    char* text = (char*)malloc((size_t)n + 1);
    if (!text) krait_no_memory();
    krait_page_js_text(text);
    krait_string s = krait_string_from(text, n);
    free(text);
    return s;
}
__attribute__((noinline)) static void krait_page_grow(void) {
    krait_page_room = krait_page_room ? krait_page_room * 2 : 1024;
    krait_page_words = (int32_t*)realloc(krait_page_words, krait_page_room * sizeof(int32_t));
    if (!krait_page_words) krait_no_memory();
}
static inline void krait_page_put(int64_t x) {
    if (krait_page_count == krait_page_room) krait_page_grow();
    krait_page_words[krait_page_count++] = (int32_t)x;
}
/* As the two halves of its bits. */
static void krait_page_put_real(double x) {
    int32_t halves[2];
    memcpy(halves, &x, sizeof x);
    krait_page_put(halves[0]);
    krait_page_put(halves[1]);
}
static void krait_page_put_text(krait_str t) {
    krait_page_put((int64_t)(uintptr_t)t.ptr);
    krait_page_put(t.len);
}
/* A drawing: where its numbers are, how many, and how many texts follow. */
static void krait_page_put_drawing(void* calls, int64_t n, int64_t texts) {
    krait_page_put((int64_t)(uintptr_t)calls);
    krait_page_put(n);
    krait_page_put(texts);
}
/* How many numbers follow is known at their end. */
static void krait_page_begin(void) { krait_page_start = krait_page_count; krait_page_put(0); }
static void krait_page_end(void) { krait_page_words[krait_page_start] = (int32_t)(krait_page_count - krait_page_start - 1); }
static void krait_page_step(void) {
    krait_page_js_step(krait_page_words, (int32_t)krait_page_count);
    krait_page_count = 0;
}
static bool krait_page_notify(krait_str title, krait_str text) { return krait_page_js_notify(title.ptr, (int32_t)title.len, text.ptr, (int32_t)text.len); }
static bool krait_page_badge(int64_t n) { return krait_page_js_badge((double)n); }
static void krait_page_ask(int64_t number, int64_t kind, krait_str title, krait_str text, krait_str yes, krait_str no) {
    krait_page_js_ask((int32_t)number, (int32_t)kind, title.ptr, (int32_t)title.len, text.ptr, (int32_t)text.len, yes.ptr, (int32_t)yes.len, no.ptr, (int32_t)no.len);
}
/* Waits until the page has an event or a task sent something, while other tasks go on. A call that comes before that
   is not lost. */
static bool krait_page_called;
static void krait_page_wait(void) {
    fflush(stdout);
    if (krait_page_called) { krait_page_called = false; return; }
    krait_loop* l = krait_page_loop = krait_loop_get();
    krait_poll_open(l);
    krait_page_task = l->now;
    krait_task_answer(l);
    krait_page_called = false;
}
static void krait_page_call(void) {
    krait_page_called = true;
    krait_task* t = krait_page_task;
    krait_page_task = NULL;
    if (!t) return;
    krait_page_loop->calling--;
    krait_task_wake(krait_page_loop, t);
}
/* The page calls this, and then `ring`. */
__attribute__((export_name("krait_web_event"))) void krait_web_event(void) { krait_page_call(); }
/* A picture as another file: `remade` waits until the browser has it, and `made` is its bytes, or why there is none. */
KRAIT_PAGE("ui_remake") int32_t krait_page_js_remake(const char* p, int32_t n, int32_t w, int32_t h, int32_t quality);
KRAIT_PAGE("ui_made_size") int32_t krait_page_js_made_size(void);
KRAIT_PAGE("ui_made") void krait_page_js_made(char* to);
static bool krait_page_remade(krait_str p, int64_t w, int64_t h, int64_t quality) {
    /* More than any browser can have, and it says so. */
    if (w > 1 << 30) w = 1 << 30;
    if (h > 1 << 30) h = 1 << 30;
    return krait_page_js_remake(p.ptr, (int32_t)p.len, (int32_t)w, (int32_t)h, (int32_t)quality) != 0;
}
static krait_string krait_page_made(void) {
    krait_string s = krait_string_alloc(krait_page_js_made_size());
    s.len = krait_page_js_made_size();
    krait_page_js_made(s.ptr);
    return s;
}
