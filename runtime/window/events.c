/* The queue between the system, whose thread has the window, and the program, which has one of its
   own. Also the time, what the program said about its window, and how long frames take. */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static pthread_mutex_t kw_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t kw_drawn = PTHREAD_COND_INITIALIZER;
static double kw_scale = 2;
static kw_options_of kw_how = { 200, 120, 0, true };
/* With the lock: */
static kw_event* kw_queue;
static size_t kw_count, kw_room;
static void (*kw_waits)(void);                  /* what to call for a program that waits for an event */
static bool kw_is_held;
static double kw_stopped_at;
/* Only for the program: */
static kw_event kw_e;
static char* kw_shot;                           /* where the next frame goes, if not to the screen */

static void* kw_grown(void* all, size_t count, size_t* room, size_t each) {
    if (count < *room) return all;
    size_t old = *room;
    *room = old ? old * 2 : 16;
    all = realloc(all, *room * each);
    if (!all) abort();
    memset((char*)all + old * each, 0, (*room - old) * each);
    return all;
}

/* Whoever waits goes on. With the lock, which this gives back. */
static void kw_go_on(void) {
    void (*call)(void) = kw_waits;
    kw_waits = NULL;
    pthread_mutex_unlock(&kw_lock);
    if (call) call();
}

static void kw_push(kw_event e) {
    pthread_mutex_lock(&kw_lock);
    /* Of many moves in a row only the last one counts. */
    if (kw_count && e.kind == EV_MOVE && kw_queue[kw_count - 1].kind == EV_MOVE) kw_count--;
    if (kw_count && e.kind == EV_SCROLL && kw_queue[kw_count - 1].kind == EV_SCROLL) {
        e.key += kw_queue[kw_count - 1].key;
        e.mods += kw_queue[kw_count - 1].mods;
        kw_count--;
    }
    kw_queue = kw_grown(kw_queue, kw_count, &kw_room, sizeof *kw_queue);
    kw_queue[kw_count++] = e;
    if (kw_is_held) pthread_mutex_unlock(&kw_lock); else kw_go_on();
}
static void kw_hold(bool on) {
    pthread_mutex_lock(&kw_lock);
    kw_is_held = on;
    if (!on && kw_count) kw_go_on(); else pthread_mutex_unlock(&kw_lock);
}

static bool kw_has_event(int kind) {
    bool has_one = false;
    pthread_mutex_lock(&kw_lock);
    for (size_t i = 0; i < kw_count; i++) has_one |= kw_queue[i].kind == kind;
    pthread_mutex_unlock(&kw_lock);
    return has_one;
}

/* ---- The time. A test can stop it, and let it go on by itself. */
#ifdef __APPLE__
#define KW_CLOCK CLOCK_UPTIME_RAW               /* the other one has only microseconds there */
#else
#define KW_CLOCK CLOCK_MONOTONIC
#endif
static double kw_real_clock(void) {
    struct timespec t;
    clock_gettime(KW_CLOCK, &t);
    return (double)t.tv_sec + (double)t.tv_nsec / 1e9;
}
static double kw_clock(void) {
    pthread_mutex_lock(&kw_lock);
    double t = kw_stopped_at;
    pthread_mutex_unlock(&kw_lock);
    return t > 0 ? t : kw_real_clock();
}
static void kw_stop_clock(double at) {
    pthread_mutex_lock(&kw_lock);
    kw_stopped_at = at;
    pthread_mutex_unlock(&kw_lock);
}
static struct timespec kw_until(double seconds) {
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    int64_t n = t.tv_nsec + (int64_t)(seconds * 1e9);
    t.tv_sec += (time_t)(n / 1000000000);
    t.tv_nsec = (long)(n % 1000000000);
    return t;
}

/* ---- Places in texts for screen readers. Nothing of this is known before somebody asks, and then only for what is asked. */
static int64_t kw_where_asked, kw_where_told;   /* how many questions there were, and answers: with the lock, as the next one */
static struct { bool is_known; int64_t is[4]; } kw_where_is;
static bool kw_ask_where(int64_t node, int64_t ident, int what, int64_t a, int64_t b, int64_t out[4]) {
    pthread_mutex_lock(&kw_lock);
    /* Who did not answer the last question in time is not waited for again. */
    bool is_slow = kw_where_told < kw_where_asked;
    int64_t mine = is_slow ? 0 : ++kw_where_asked;
    pthread_mutex_unlock(&kw_lock);
    if (is_slow) return false;
    kw_push((kw_event){ .kind = EV_WHERE, .key = node, .mods = ident, .clicks = what, .x = (double)a / 64, .y = (double)b / 64 });
    struct timespec until = kw_until(0.2);
    pthread_mutex_lock(&kw_lock);
    while (kw_where_told < mine) if (pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
    bool is_known = kw_where_told >= mine && kw_where_is.is_known;
    if (is_known) memcpy(out, kw_where_is.is, sizeof kw_where_is.is);
    pthread_mutex_unlock(&kw_lock);
    return is_known;
}
void kw_where(bool is_known, int64_t a, int64_t b, int64_t c, int64_t d) {
    pthread_mutex_lock(&kw_lock);
    kw_where_is.is_known = is_known;
    memcpy(kw_where_is.is, (int64_t[4]){ a, b, c, d }, sizeof kw_where_is.is);
    kw_where_told++;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
}
/* Only for the program: what `kw_select_text` would fill, all of it together. */
static int64_t kw_noted_is[4];
static void kw_note_box(int64_t x, int64_t y, int64_t w, int64_t h) {
    if (w <= 0 || h <= 0) return;
    int64_t *e = kw_noted_is, all[4] = { x, y, x + w, y + h };
    bool is_first = e[2] <= e[0];
    for (int i = 0; i < 4; i++) if (is_first || (i < 2 ? all[i] < e[i] : all[i] > e[i])) e[i] = all[i];
}
void kw_note(bool on) {
    static double px;
    static kw_v4 clip;
    kw_notes = on;
    if (!on) { kw_px = px; kw_clip = clip; return; }
    px = kw_px;
    clip = kw_clip;
    /* Also what cannot be seen. */
    kw_px = 1;
    kw_clip = (kw_v4){ -1e9f, -1e9f, 1e9f, 1e9f };
    memset(kw_noted_is, 0, sizeof kw_noted_is);
}
int64_t kw_noted(int64_t i) { return kw_noted_is[i & 3]; }

/* In microseconds, for what moves. */
int64_t kw_now_is(void) { return (int64_t)(kw_clock() * 1e6); }

/* ---- With KRAIT_UI_TIMES=1: how long frames took, said at the end. */
enum { MOST_TIMES = 100000 };
static double kw_since, *kw_cpu, *kw_gpu;       /* the times of the GPU with the lock */
static size_t kw_frames, kw_gpu_frames;
static void kw_time_frames(void) {
    if (!getenv("KRAIT_UI_TIMES")) return;
    kw_cpu = calloc(MOST_TIMES, sizeof *kw_cpu);
    kw_gpu = calloc(MOST_TIMES, sizeof *kw_gpu);
    if (!kw_cpu || !kw_gpu) abort();
}
/* A frame is ready for the GPU. */
static void kw_time_frame(void) {
    if (!kw_cpu || kw_shot || kw_frames == MOST_TIMES) return;
    if (kw_since > 0) kw_cpu[kw_frames++] = kw_real_clock() - kw_since;
    kw_since = 0;
}
static void kw_gpu_took(double seconds) {
    if (!kw_gpu) return;
    pthread_mutex_lock(&kw_lock);
    if (kw_gpu_frames < MOST_TIMES) kw_gpu[kw_gpu_frames++] = seconds;
    pthread_mutex_unlock(&kw_lock);
}
static int kw_by_size(const void* a, const void* b) { double x = *(const double*)a, y = *(const double*)b; return x < y ? -1 : x > y; }
static void kw_say_pictures(void);              /* draw.c */
static void kw_say_times(void) {
    if (!kw_cpu || !kw_frames) return;
    pthread_mutex_lock(&kw_lock);
    size_t n = kw_frames, g = kw_gpu_frames;
    qsort(kw_cpu, n, sizeof *kw_cpu, kw_by_size);
    qsort(kw_gpu, g, sizeof *kw_gpu, kw_by_size);
    fprintf(stderr, "%zu frames, from event to drawn: median %.2f ms, 99%% %.2f ms, most %.2f ms; GPU: median %.2f ms, most %.2f ms\n", n, kw_cpu[n / 2] * 1e3, kw_cpu[n * 99 / 100] * 1e3, kw_cpu[n - 1] * 1e3, g ? kw_gpu[g / 2] * 1e3 : 0, g ? kw_gpu[g - 1] * 1e3 : 0);
    kw_say_pictures();
    pthread_mutex_unlock(&kw_lock);
}

/* ---- What the program calls for events. */
/* `call` is called once, from any thread, when there is an event to take or `kw_call` is; false if
   there is one already. */
bool kw_await(void (*call)(void)) {
    pthread_mutex_lock(&kw_lock);
    bool waits = !kw_count || kw_is_held;
    if (waits) kw_waits = call;
    pthread_mutex_unlock(&kw_lock);
    return waits;
}
void kw_call(void) { pthread_mutex_lock(&kw_lock); kw_go_on(); }
/* Takes the next event and says what it is, or 0. */
int64_t kw_next(void) {
    do {
        free(kw_e.text);
        kw_e = (kw_event){ 0 };
        pthread_mutex_lock(&kw_lock);
        if (kw_count && !kw_is_held) {
            kw_e = kw_queue[0];
            memmove(kw_queue, kw_queue + 1, --kw_count * sizeof *kw_queue);
        }
        pthread_mutex_unlock(&kw_lock);
        if (kw_e.kind >= EV_OWN) sys_own(&kw_e);
    } while (kw_e.kind >= EV_OWN);
    if (kw_cpu && kw_e.kind && kw_since == 0) kw_since = kw_real_clock();
    if (kw_e.kind == EV_SHOT) { free(kw_shot); kw_shot = strdup(kw_e.text); }
    return kw_e.kind;
}
int64_t kw_event_x(void) { return (int64_t)llround(kw_e.x * 64); }
int64_t kw_event_y(void) { return (int64_t)llround(kw_e.y * 64); }
int64_t kw_event_key(void) { return kw_e.key; }
int64_t kw_event_mods(void) { return kw_e.mods; }
int64_t kw_event_clicks(void) { return kw_e.clicks; }
const char* kw_event_text(void) { return kw_e.text ? kw_e.text : ""; }

int64_t kw_width(void) { pthread_mutex_lock(&kw_lock); int64_t w = (int64_t)kw_w; pthread_mutex_unlock(&kw_lock); return w; }
int64_t kw_height(void) { pthread_mutex_lock(&kw_lock); int64_t h = (int64_t)kw_h; pthread_mutex_unlock(&kw_lock); return h; }
static double kw_scale_now(void) { pthread_mutex_lock(&kw_lock); double s = kw_scale; pthread_mutex_unlock(&kw_lock); return s; }
bool kw_dark(void) { pthread_mutex_lock(&kw_lock); bool d = kw_is_dark; pthread_mutex_unlock(&kw_lock); return d; }
bool kw_calm(void) { pthread_mutex_lock(&kw_lock); bool d = kw_less_motion; pthread_mutex_unlock(&kw_lock); return d; }

/* What the Edit menu can offer. */
void kw_can(int64_t what) { pthread_mutex_lock(&kw_lock); kw_can_do = what; pthread_mutex_unlock(&kw_lock); }

/* Before the window opens: its smallest size, what one sees through it (1 frosted, 2 clear glass), and whether it has a bar with
   its title. */
void kw_options(int64_t least_w, int64_t least_h, int64_t glass, bool has_bar) {
    kw_how = (kw_options_of){ (double)(least_w > 1 ? least_w : 1), (double)(least_h > 1 ? least_h : 1), (int)glass, has_bar };
}
