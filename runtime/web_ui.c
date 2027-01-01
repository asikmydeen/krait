/* What `std/ui/web.snru` calls. The page gives what is imported here: `web_ui.js`. A program sends its commands as
   numbers of 32 bits in one buffer, and a text as where it is in memory and how long it is. */
#define SAANRU_PAGE(name) __attribute__((import_module("saanru_web"), import_name(name)))
SAANRU_PAGE("ui_open") void saanru_page_js_open(const char* title, int32_t n);
SAANRU_PAGE("ui_is_mac") int32_t saanru_page_js_is_mac(void);
SAANRU_PAGE("ui_next") int32_t saanru_page_js_next(void);
SAANRU_PAGE("ui_number") int32_t saanru_page_js_number(int32_t i);
SAANRU_PAGE("ui_real") double saanru_page_js_real(int32_t i);
SAANRU_PAGE("ui_grab") void saanru_page_js_grab(int32_t n);
/* How long the text of the event is in bytes, and puts it into memory. */
SAANRU_PAGE("ui_text_size") int32_t saanru_page_js_text_size(void);
SAANRU_PAGE("ui_text") void saanru_page_js_text(char* to);
SAANRU_PAGE("ui_taken") void saanru_page_js_taken(void);
SAANRU_PAGE("ui_step") void saanru_page_js_step(const int32_t* commands, int32_t n);
SAANRU_PAGE("ui_notify") bool saanru_page_js_notify(const char* title, int32_t n, const char* text, int32_t text_n);
SAANRU_PAGE("ui_badge") bool saanru_page_js_badge(double n);
SAANRU_PAGE("ui_letters") void saanru_page_js_letters(int32_t percent);
SAANRU_PAGE("ui_ask") void saanru_page_js_ask(int32_t number, int32_t kind, const char* title, int32_t n, const char* text, int32_t text_n, const char* yes, int32_t yes_n, const char* no, int32_t no_n);

static int32_t* saanru_page_words;
static size_t saanru_page_count, saanru_page_room, saanru_page_start;
static saanru_loop* saanru_page_loop;
static saanru_task* saanru_page_task;

static void saanru_page_open(saanru_str title) { saanru_page_js_open(title.ptr, (int32_t)title.len); }
static bool saanru_page_is_mac(void) { return saanru_page_js_is_mac() != 0; }
static int64_t saanru_page_next(void) { return saanru_page_js_next(); }
static int64_t saanru_page_number(int64_t i) { return saanru_page_js_number((int32_t)i); }
static double saanru_page_real(int64_t i) { return saanru_page_js_real((int32_t)i); }
static void saanru_page_taken(void) { saanru_page_js_taken(); }
static void saanru_page_grab(int64_t n) { saanru_page_js_grab((int32_t)n); }
static saanru_string saanru_page_text(void) {
    int32_t n = saanru_page_js_text_size();
    char* text = (char*)malloc((size_t)n + 1);
    if (!text) saanru_no_memory();
    saanru_page_js_text(text);
    saanru_string s = saanru_string_from(text, n);
    free(text);
    return s;
}
__attribute__((noinline)) static void saanru_page_grow(void) {
    saanru_page_room = saanru_page_room ? saanru_page_room * 2 : 1024;
    saanru_page_words = (int32_t*)realloc(saanru_page_words, saanru_page_room * sizeof(int32_t));
    if (!saanru_page_words) saanru_no_memory();
}
static inline void saanru_page_put(int64_t x) {
    if (saanru_page_count == saanru_page_room) saanru_page_grow();
    saanru_page_words[saanru_page_count++] = (int32_t)x;
}
/* As the two halves of its bits. */
static void saanru_page_put_real(double x) {
    int32_t halves[2];
    memcpy(halves, &x, sizeof x);
    saanru_page_put(halves[0]);
    saanru_page_put(halves[1]);
}
static void saanru_page_put_text(saanru_str t) {
    saanru_page_put((int64_t)(uintptr_t)t.ptr);
    saanru_page_put(t.len);
}
/* A drawing: where its numbers are, how many, and how many texts follow. */
static void saanru_page_put_drawing(void* calls, int64_t n, int64_t texts) {
    saanru_page_put((int64_t)(uintptr_t)calls);
    saanru_page_put(n);
    saanru_page_put(texts);
}
/* How many numbers follow is known at their end. */
static void saanru_page_begin(void) { saanru_page_start = saanru_page_count; saanru_page_put(0); }
static void saanru_page_end(void) { saanru_page_words[saanru_page_start] = (int32_t)(saanru_page_count - saanru_page_start - 1); }
static void saanru_page_step(void) {
    saanru_page_js_step(saanru_page_words, (int32_t)saanru_page_count);
    saanru_page_count = 0;
}
static bool saanru_page_notify(saanru_str title, saanru_str text) { return saanru_page_js_notify(title.ptr, (int32_t)title.len, text.ptr, (int32_t)text.len); }
static bool saanru_page_badge(int64_t n) { return saanru_page_js_badge((double)n); }
static void saanru_page_letters(int64_t percent) { saanru_page_js_letters((int32_t)percent); }
static void saanru_page_ask(int64_t number, int64_t kind, saanru_str title, saanru_str text, saanru_str yes, saanru_str no) {
    saanru_page_js_ask((int32_t)number, (int32_t)kind, title.ptr, (int32_t)title.len, text.ptr, (int32_t)text.len, yes.ptr, (int32_t)yes.len, no.ptr, (int32_t)no.len);
}
/* Waits until the page has an event or a task sent something, while other tasks go on. A call that comes before that
   is not lost. */
static bool saanru_page_called;
static void saanru_page_wait(void) {
    fflush(stdout);
    if (saanru_page_called) { saanru_page_called = false; return; }
    saanru_loop* l = saanru_page_loop = saanru_loop_get();
    saanru_poll_open(l);
    saanru_page_task = l->now;
    saanru_task_answer(l);
    saanru_page_called = false;
}
static void saanru_page_call(void) {
    saanru_page_called = true;
    saanru_task* t = saanru_page_task;
    saanru_page_task = NULL;
    if (!t) return;
    saanru_page_loop->calling--;
    saanru_task_wake(saanru_page_loop, t);
}
/* The page calls this, and then `ring`. */
__attribute__((export_name("saanru_web_event"))) void saanru_web_event(void) { saanru_page_call(); }
/* A picture as another file: `remade` waits until the browser has it, and `made` is its bytes, or why there is none. */
SAANRU_PAGE("ui_remake") int32_t saanru_page_js_remake(const char* p, int32_t n, int32_t w, int32_t h, int32_t quality);
SAANRU_PAGE("ui_made_size") int32_t saanru_page_js_made_size(void);
SAANRU_PAGE("ui_made") void saanru_page_js_made(char* to);
static bool saanru_page_remade(saanru_str p, int64_t w, int64_t h, int64_t quality) {
    /* More than any browser can have, and it says so. */
    if (w > 1 << 30) w = 1 << 30;
    if (h > 1 << 30) h = 1 << 30;
    return saanru_page_js_remake(p.ptr, (int32_t)p.len, (int32_t)w, (int32_t)h, (int32_t)quality) != 0;
}
static saanru_string saanru_page_made(void) {
    saanru_string s = saanru_string_alloc(saanru_page_js_made_size());
    s.len = saanru_page_js_made_size();
    saanru_page_js_made(s.ptr);
    return s;
}
