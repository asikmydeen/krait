/* The queue between the system, whose thread has the window, and the program, which has one of its
   own. Also the time, what the program said about its window, and how long frames take. */
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

static pthread_mutex_t kw_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t kw_drawn = PTHREAD_COND_INITIALIZER;
static kw_win kw_first = { .how = { 200, 120, 0, true, true, true }, .scale = 2, .change_at = INFINITY };
static kw_win* kw_only[1] = { &kw_first };
static kw_win** kw_all = kw_only;
static size_t kw_all_count = 1;
/* With the lock: */
static kw_event* kw_queue;
static size_t kw_head, kw_count, kw_room;
static kw_event* kw_queued(size_t i) { return &kw_queue[(kw_head + i) & (kw_room - 1)]; }
static void (*kw_waits)(void);                  /* what to call for a program that waits for an event */
static double kw_stopped_at;
/* Only for the program: */
static kw_event kw_e;
static int64_t kw_last_edit;                    /* which change by the keyboard of a phone was the last that the program has heard of */
static kw_options_of kw_next_how;               /* of the window that opens next */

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

/* With the lock: events wait for the screen, but only if there is no other window that could go on. */
static bool kw_all_waits(void) { return kw_all_count == 1 && kw_all[0]->is_held; }

static void kw_push(kw_event e) {
    pthread_mutex_lock(&kw_lock);
    /* Of many moves in a row only the last one counts. */
    kw_event* last = kw_count ? kw_queued(kw_count - 1) : NULL;
    if (last && last->kind == e.kind && last->window == e.window && (e.kind == EV_MOVE || e.kind == EV_SCROLL || e.kind == EV_CARRY || (e.kind == EV_GLIDE && last->key == e.key && last->mods == e.mods && last->clicks == e.clicks))) {
        if (e.kind == EV_SCROLL) { e.key += last->key; e.mods += last->mods; }
        free(last->text);
        *last = e;
    } else {
        if (kw_count == kw_room) {
            size_t old = kw_room;
            kw_queue = kw_grown(kw_queue, kw_count, &kw_room, sizeof *kw_queue);
            if (kw_head) memcpy(kw_queue + old, kw_queue, kw_head * sizeof *kw_queue);
        }
        *kw_queued(kw_count++) = e;
    }
    if (kw_all_waits()) pthread_mutex_unlock(&kw_lock); else kw_go_on();
}
static void kw_hold(int64_t window, bool on) {
    pthread_mutex_lock(&kw_lock);
    kw_win* w = kw_win_of(window);
    if (!w) { pthread_mutex_unlock(&kw_lock); return; }
    w->is_held = on;
    bool is_wanted = !on && w->is_wanted;
    if (is_wanted) w->is_wanted = false;
    if (is_wanted && kw_all_count > 1) {
        pthread_mutex_unlock(&kw_lock);
        kw_push((kw_event){ .kind = EV_AGAIN, .window = w->number });
        return;
    }
    if (!on && kw_count) kw_go_on(); else pthread_mutex_unlock(&kw_lock);
}

static bool kw_has_event(int kind, int64_t window) {
    bool has_one = false;
    pthread_mutex_lock(&kw_lock);
    for (size_t i = 0; i < kw_count; i++) has_one |= kw_queued(i)->kind == kind && (window < 0 || kw_queued(i)->window == window);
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
typedef struct { int64_t (*all)[4]; size_t count, room; } kw_boxes_of;
static kw_boxes_of kw_where_boxes;              /* of the last answer to WHERE_BOXES: with the lock */
static bool kw_ask_where(int64_t window, int64_t node, int64_t ident, int what, int64_t a, int64_t b, int64_t out[4]) {
    pthread_mutex_lock(&kw_lock);
    /* Who did not answer the last question in time is not waited for again. */
    bool is_slow = kw_where_told < kw_where_asked;
    int64_t mine = is_slow ? 0 : ++kw_where_asked;
    pthread_mutex_unlock(&kw_lock);
    if (is_slow) return false;
    kw_push((kw_event){ .kind = EV_WHERE, .window = window, .key = node, .mods = ident, .clicks = what, .x = (double)a / 64, .y = (double)b / 64 });
    struct timespec until = kw_until(0.2);
    pthread_mutex_lock(&kw_lock);
    while (kw_where_told < mine) if (pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
    bool is_known = kw_where_told >= mine && kw_where_is.is_known;
    if (is_known) memcpy(out, kw_where_is.is, sizeof kw_where_is.is);
    pthread_mutex_unlock(&kw_lock);
    return is_known;
}
/* Only for the program: what `kw_select_text` would fill, all of it together, and the single ones. */
static int64_t kw_noted_is[4];
static kw_boxes_of kw_boxes;
static void kw_note_box(int64_t x, int64_t y, int64_t w, int64_t h) {
    if (w <= 0 || h <= 0) return;
    kw_boxes_of* l = &kw_boxes;
    if (l->count == l->room) {
        l->room = l->room ? l->room * 2 : 16;
        l->all = realloc(l->all, l->room * sizeof *l->all);
        if (!l->all) abort();
    }
    memcpy(l->all[l->count++], (int64_t[4]){ x, y, w, h }, sizeof *l->all);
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
    kw_boxes.count = 0;
}
int64_t kw_noted(int64_t i) { return kw_noted_is[i & 3]; }

void kw_where(bool is_known, int64_t a, int64_t b, int64_t c, int64_t d) {
    pthread_mutex_lock(&kw_lock);
    kw_where_is.is_known = is_known;
    memcpy(kw_where_is.is, (int64_t[4]){ a, b, c, d }, sizeof kw_where_is.is);
    if (kw_e.clicks == WHERE_BOXES) { kw_boxes_of o = kw_where_boxes; kw_where_boxes = kw_boxes; kw_boxes = o; }
    kw_where_told++;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
}
/* In microseconds, for what moves. */
int64_t kw_now_is(void) { return (int64_t)(kw_clock() * 1e6); }

/* ---- With SAANRU_UI_TIMES=1: how long frames took, said at the end. */
enum { MOST_TIMES = 100000 };
static double kw_since, *kw_cpu, *kw_gpu;       /* the times of the GPU with the lock */
static size_t kw_frames, kw_gpu_frames;
/* What a frame is spent on: what the program does until it draws, drawing, room on the screen, and the commands for the GPU. `slow` is for
   what of all that came before it the program took longest, and how long. */
enum { PART_PROGRAM, PART_PAINT, PART_SCREEN, PART_GPU, PARTS };
typedef struct { double until[PARTS], slow; int slow_kind; } kw_parts;
static kw_parts kw_this_frame, kw_longest;
static double kw_longest_since, kw_taken_at;    /* when the event was taken that the program has now, or 0 */
static int kw_taken;
static bool kw_event_work;
static uint64_t kw_pick_calls, kw_pick_visits, kw_new_shapes, kw_shaped_bytes;
static bool kw_work_started;
static void (*kw_read_allocations)(uint64_t*, uint64_t*);
static uint64_t kw_start_count, kw_start_bytes;
void kw_count_allocations(void (*read_counts)(uint64_t*, uint64_t*)) { kw_read_allocations = read_counts; }

/* The program thread ends an event when it asks for the next or waits. Painting belongs to that event. */
static void kw_work_end(void) {
    if (!kw_work_started) return;
    fprintf(stderr, "ui work event=%d hit_queries=%llu hit_visits=%llu shaped_texts=%llu shaped_bytes=%llu",
            kw_taken, (unsigned long long)kw_pick_calls, (unsigned long long)kw_pick_visits,
            (unsigned long long)kw_new_shapes, (unsigned long long)kw_shaped_bytes);
    if (kw_read_allocations) {
        uint64_t count, bytes;
        kw_read_allocations(&count, &bytes);
        fprintf(stderr, " allocations=%llu allocation_bytes=%llu", (unsigned long long)(count - kw_start_count),
                (unsigned long long)(bytes - kw_start_bytes));
    }
    fputc('\n', stderr);
    kw_work_started = false;
}

void kw_hit(int64_t visits) {
    if (kw_event_work) { kw_pick_calls++; kw_pick_visits += (uint64_t)visits; }
}
static void kw_shaped(size_t bytes) {
    if (kw_event_work) { kw_new_shapes++; kw_shaped_bytes += bytes; }
}

static void kw_time_frames(void) {
    kw_event_work = getenv("SAANRU_UI_WORK") != NULL;
    if (!kw_event_work && !getenv("SAANRU_UI_TIMES")) return;
    kw_cpu = calloc(MOST_TIMES, sizeof *kw_cpu);
    kw_gpu = calloc(MOST_TIMES, sizeof *kw_gpu);
    if (!kw_cpu || !kw_gpu) abort();
}
/* The program is done with the event that it had. */
static void kw_time_event(void) {
    if (kw_taken_at == 0) return;
    double took = kw_real_clock() - kw_taken_at;
    if (took > kw_this_frame.slow) { kw_this_frame.slow = took; kw_this_frame.slow_kind = kw_taken; }
    kw_taken_at = 0;
}
/* It takes this one, or with EV_NONE the messages of its tasks. */
static void kw_time_from(int kind) {
    if (!kw_cpu) return;
    kw_time_event();
    if (kw_event_work) {
        kw_work_end();
        kw_pick_calls = kw_pick_visits = kw_new_shapes = kw_shaped_bytes = 0;
        if (kw_read_allocations) kw_read_allocations(&kw_start_count, &kw_start_bytes);
        kw_work_started = true;
    }
    kw_taken = kind;
    kw_taken_at = kw_real_clock();
    if (kw_since == 0) kw_since = kw_taken_at;
}
/* This part of the frame ends. A frame that is drawn a second time began with the first. */
static void kw_time_part(int part) {
    if (!kw_cpu || (part == PART_PROGRAM && kw_this_frame.until[part] > 0)) return;
    if (part == PART_PROGRAM) kw_time_event();
    kw_this_frame.until[part] = kw_real_clock();
}
/* A frame is ready for the GPU. */
static void kw_time_frame(void) {
    if (!kw_cpu) return;
    kw_time_part(PART_GPU);
    if (!kw_on->shot && kw_since > 0 && kw_frames < MOST_TIMES) {
        double took = kw_cpu[kw_frames++] = kw_this_frame.until[PART_GPU] - kw_since;
        if (took > kw_longest.until[PART_GPU] - kw_longest_since) { kw_longest = kw_this_frame; kw_longest_since = kw_since; }
    }
    kw_since = 0;
    kw_this_frame = (kw_parts){ 0 };
}
/* The program waits, and nothing that it did has to be drawn. With the lock. */
static void kw_time_nothing(void) {
    if (!kw_cpu) return;
    kw_work_end();
    kw_taken_at = 0;
    for (size_t i = 0; i < kw_all_count; i++) if (kw_all[i]->is_wanted) return;
    kw_since = 0;
    kw_this_frame = (kw_parts){ 0 };
}
static void kw_gpu_took(double seconds) {
    if (!kw_gpu) return;
    pthread_mutex_lock(&kw_lock);
    if (kw_gpu_frames < MOST_TIMES) kw_gpu[kw_gpu_frames++] = seconds;
    pthread_mutex_unlock(&kw_lock);
}
static int kw_by_size(const void* a, const void* b) { double x = *(const double*)a, y = *(const double*)b; return x < y ? -1 : x > y; }
static const char* kw_kind_name(int kind) {
    switch (kind) {
        case EV_NONE: return "a message of a task";
        case EV_MOVE: case EV_LEAVE: return "the pointer";
        case EV_CARRY: case EV_DROP: return "files over the window";
        case EV_DOWN: return "a press";
        case EV_UP: return "a click";
        case EV_SCROLL: return "scrolling";
        case EV_KEY: case EV_TEXT: case EV_MARK: return "a key";
        case EV_SIZE: return "a new size";
        case EV_CLOSE: return "closing a window";
        case EV_PICTURE: return "a picture";
        case EV_TICK: return "what moves";
        case EV_MENU: return "a menu item";
        case EV_ANSWER: return "an answer";
        case EV_READ: case EV_DO: case EV_WHERE: return "a screen reader";
        default: return "the system";
    }
}
static void kw_say_pictures(void);              /* draw.c */
static void kw_say_times(void) {
    if (!kw_cpu || !kw_frames) return;
    pthread_mutex_lock(&kw_lock);
    size_t n = kw_frames, g = kw_gpu_frames;
    qsort(kw_cpu, n, sizeof *kw_cpu, kw_by_size);
    qsort(kw_gpu, g, sizeof *kw_gpu, kw_by_size);
    fprintf(stderr, "%zu frames, from event to drawn: median %.2f ms, 99%% %.2f ms, most %.2f ms; GPU: median %.2f ms, most %.2f ms\n", n, kw_cpu[n / 2] * 1e3, kw_cpu[n * 99 / 100] * 1e3, kw_cpu[n - 1] * 1e3, g ? kw_gpu[g / 2] * 1e3 : 0, g ? kw_gpu[g - 1] * 1e3 : 0);
    const double* t = kw_longest.until;
    fprintf(stderr, "the longest frame: %.2f ms in the program, of these %.2f ms for %s; %.2f ms to draw, %.2f ms until the screen had room, %.2f ms for the commands of the GPU\n", (t[PART_PROGRAM] - kw_longest_since) * 1e3, kw_longest.slow * 1e3, kw_kind_name(kw_longest.slow_kind), (t[PART_PAINT] - t[PART_PROGRAM]) * 1e3, (t[PART_SCREEN] - t[PART_PAINT]) * 1e3, (t[PART_GPU] - t[PART_SCREEN]) * 1e3);
    kw_say_pictures();
    pthread_mutex_unlock(&kw_lock);
}

/* ---- What the program calls for events. */
/* `call` is called once, from any thread, when there is an event to take or `kw_call` is; false if
   there is one already. */
bool kw_await(void (*call)(void)) {
    pthread_mutex_lock(&kw_lock);
    bool waits = !kw_count || kw_all_waits();
    if (waits) { kw_waits = call; kw_time_nothing(); }
    pthread_mutex_unlock(&kw_lock);
    return waits;
}
void kw_call(void) { pthread_mutex_lock(&kw_lock); kw_go_on(); }
/* For tests: the program has done all that came before. What moves all the time is not waited for. */
static bool kw_has_done(void) {
    pthread_mutex_lock(&kw_lock);
    bool has = kw_waits || kw_count;
    for (size_t i = 0; i < kw_count; i++) has &= kw_queued(i)->kind == EV_TICK;
    pthread_mutex_unlock(&kw_lock);
    return has;
}
/* Takes the next event and says what it is, or 0. */
int64_t kw_next(void) {
    do {
        free(kw_e.text);
        kw_e = (kw_event){ 0 };
        pthread_mutex_lock(&kw_lock);
        if (kw_count && !kw_all_waits()) {
            kw_e = *kw_queued(0);
            kw_head = (kw_head + 1) & (kw_room - 1);
            kw_count--;
        }
        pthread_mutex_unlock(&kw_lock);
        if (kw_e.kind >= EV_OWN) sys_own(&kw_e);
    } while (kw_e.kind >= EV_OWN);
    kw_time_from(kw_e.kind);
    if (kw_e.edit) kw_last_edit = kw_e.edit;
    if (kw_e.kind == EV_SHOT) {
        pthread_mutex_lock(&kw_lock);
        kw_win* w = kw_win_of(kw_e.window);
        pthread_mutex_unlock(&kw_lock);
        if (w) { free(w->shot); w->shot = strdup(kw_e.text); }
    }
    return kw_e.kind;
}
int64_t kw_edit(void) { return kw_last_edit; }
int64_t kw_event_x(void) { return (int64_t)llround(kw_e.x * 64); }
int64_t kw_event_y(void) { return (int64_t)llround(kw_e.y * 64); }
int64_t kw_event_key(void) { return kw_e.key; }
int64_t kw_event_mods(void) { return kw_e.mods; }
int64_t kw_event_clicks(void) { return kw_e.clicks; }
const char* kw_event_text(void) { return kw_e.text ? kw_e.text : ""; }

int64_t kw_width(void) { pthread_mutex_lock(&kw_lock); int64_t w = (int64_t)kw_on->w; pthread_mutex_unlock(&kw_lock); return w; }
int64_t kw_height(void) { pthread_mutex_lock(&kw_lock); int64_t h = (int64_t)kw_on->h; pthread_mutex_unlock(&kw_lock); return h; }
static double kw_scale_now(void) { pthread_mutex_lock(&kw_lock); double s = kw_on->scale; pthread_mutex_unlock(&kw_lock); return s; }
bool kw_dark(void) { pthread_mutex_lock(&kw_lock); bool d = kw_is_dark; pthread_mutex_unlock(&kw_lock); return d; }
/* Whether nobody could see the window at some time since this was asked the last time. */
bool kw_was_hidden(void) {
    pthread_mutex_lock(&kw_lock);
    bool was = kw_on->was_hidden || kw_on->is_hidden;
    kw_on->was_hidden = kw_on->is_hidden;
    pthread_mutex_unlock(&kw_lock);
    return was;
}
bool kw_calm(void) { pthread_mutex_lock(&kw_lock); bool d = kw_less_motion; pthread_mutex_unlock(&kw_lock); return d; }

int64_t kw_text_size(void) { pthread_mutex_lock(&kw_lock); double p = kw_letters; pthread_mutex_unlock(&kw_lock); return (int64_t)llround(p); }
/* How much of the window is covered: 0 on the left, 1 above, 2 on the right, 3 below, and 4 by a keyboard. */
int64_t kw_covered(int64_t side) { pthread_mutex_lock(&kw_lock); double p = kw_on->covered[side]; pthread_mutex_unlock(&kw_lock); return (int64_t)ceil(p); }
bool kw_touched(void) { pthread_mutex_lock(&kw_lock); bool d = kw_has_fingers; pthread_mutex_unlock(&kw_lock); return d; }
/* The program wants to hear again what the system says. */
void kw_retell(void) { kw_push((kw_event){ .kind = EV_LOOK }); }
/* For plays and for `saanru preview`: `text 200` for larger letters, `covered 0 59 0 34` as on a phone, `keyboard 336`, and `touch 1` for fingers in place of a mouse. */
static bool kw_play_look(const char* step, int64_t window) {
    double x[4] = { 0 };
    bool is_text = !strncmp(step, "text ", 5), is_covered = !strncmp(step, "covered ", 8), is_keyboard = !strncmp(step, "keyboard ", 9), is_touch = !strncmp(step, "touch ", 6);
    if (!is_text && !is_covered && !is_keyboard && !is_touch) return false;
    sscanf(strchr(step, ' '), "%lf %lf %lf %lf", &x[0], &x[1], &x[2], &x[3]);
    pthread_mutex_lock(&kw_lock);
    kw_win* w = kw_win_of(window);
    if (is_text) kw_letters = x[0];
    if (is_touch) kw_has_fingers = x[0] > 0;
    if (is_covered && w) memcpy(w->covered, x, sizeof x);
    if (is_keyboard && w) w->covered[4] = x[0];
    pthread_mutex_unlock(&kw_lock);
    bool is_for_all = is_text || is_touch;
    kw_push((kw_event){ .kind = is_for_all ? EV_LOOK : EV_SIZE, .window = is_for_all ? 0 : window });
    return true;
}
/* `saanru preview` is at the other end of stdin. What comes from there are steps of a play, for the main window, and what the program says goes back there. */
static void sys_play(char* step);               /* from any thread; takes the text */
static void* kw_preview_read(void* of) {
    (void)of;
    char* line = NULL;
    size_t room = 0;
    for (ssize_t n; (n = getline(&line, &room, stdin)) > 0;) {
        if (line[n - 1] == '\n') line[n - 1] = 0;
        char* step = strdup(line);
        if (!step) abort();
        sys_play(step);
    }
    free(line);
    return NULL;
}
static bool kw_is_previewed;
void kw_preview_listen(void) { pthread_t t; kw_is_previewed = true; if (!pthread_create(&t, NULL, kw_preview_read, NULL)) pthread_detach(t); }
void kw_preview_say(const char* p, int64_t n) {
    while (n > 0) {
        ssize_t done = write(0, p, (size_t)n);
        if (done < 0 && errno == EINTR) continue;
        if (done <= 0) return;
        p += done;
        n -= done;
    }
}

/* What the Edit menu can offer. */
void kw_can(int64_t what) { pthread_mutex_lock(&kw_lock); kw_on->can_do = what; pthread_mutex_unlock(&kw_lock); }

/* ---- The windows. */
static kw_win* kw_win_of(int64_t number) {
    for (size_t i = 0; i < kw_all_count; i++) if (kw_all[i]->number == number) return kw_all[i];
    return NULL;
}
/* From now on everything that the program calls is about this one. */
void kw_window(int64_t number) {
    if (kw_on->number == number) return;
    pthread_mutex_lock(&kw_lock);
    kw_win* w = kw_win_of(number);
    pthread_mutex_unlock(&kw_lock);
    if (w) kw_on = w;
}
int64_t kw_event_window(void) { return kw_e.window; }
static void kw_again_at(kw_win* w, double at);  /* draw.c */
/* Whether it can be drawn now, and then the program does that. If not, an event says when it can. Nobody sees what a hidden one shows. */
bool kw_is_free(void) {
    pthread_mutex_lock(&kw_lock);
    bool is_free = !kw_is_asleep && (kw_all_count == 1 || kw_on->shot || (!kw_on->is_held && !kw_on->is_hidden));
    kw_is_drawing = is_free;
    kw_on->is_wanted = !is_free;
    if (kw_on->is_hidden && !is_free) kw_on->frames_drawn++;
    bool asks = is_free && kw_all_count > 1 && !kw_on->shot;
    pthread_mutex_unlock(&kw_lock);
    if (!asks || gpu_is_free(kw_on->screen)) return is_free;
    kw_is_drawing = false;
    /* Nobody says when, so it is asked again soon. */
    kw_again_at(kw_on, kw_real_clock() + 0.002);
    return false;
}

/* Before a window opens: its smallest size, what one sees through it (1 frosted, 2 clear glass), and whether it has a bar with
   its title. */
void kw_options(int64_t least_w, int64_t least_h, int64_t glass, bool has_bar) {
    kw_next_how = (kw_options_of){ (double)(least_w > 1 ? least_w : 1), (double)(least_h > 1 ? least_h : 1), (int)glass, has_bar, true, true };
    /* The main one is the first. */
    static bool was_said;
    if (!was_said) kw_first.how = kw_next_how;
    was_said = true;
}
/* Another one, which is chosen then. */
void kw_window_open(int64_t number, const char* title, int64_t n, int64_t w, int64_t h, bool can_resize, bool can_close) {
    kw_win* it = calloc(1, sizeof *it);
    char* name = strndup(title, (size_t)n);
    kw_win** all = malloc((kw_all_count + 1) * sizeof *all);
    if (!it || !name || !all) abort();
    it->number = number;
    it->how = kw_next_how;
    it->how.can_resize = can_resize;
    it->how.can_close = can_close;
    it->scale = 1;
    it->change_at = INFINITY;
    kw_on = it;
    sys_open(it, name, (double)w, (double)h);
    free(name);
    pthread_mutex_lock(&kw_lock);
    memcpy(all, kw_all, kw_all_count * sizeof *all);
    all[kw_all_count++] = it;
    if (kw_all != kw_only) free(kw_all);
    kw_all = all;
    pthread_mutex_unlock(&kw_lock);
}
static void kw_window_gone(kw_win* w);          /* draw.c */
/* This one goes, and what waits for it: its events, and frames that the GPU has. The main one is chosen then. */
void kw_window_close(int64_t number) {
    pthread_mutex_lock(&kw_lock);
    kw_win* w = number ? kw_win_of(number) : NULL;
    if (!w) { pthread_mutex_unlock(&kw_lock); return; }
    size_t kept = 0;
    for (size_t i = 0; i < kw_all_count; i++) if (kw_all[i] != w) kw_all[kept++] = kw_all[i];
    kw_all_count = kept;
    /* A question about a place in it has somebody who waits, so that is answered. So is that of the system, which the program asked. */
    kept = 0;
    for (size_t i = 0; i < kw_count; i++) {
        if (kw_queued(i)->window == number && kw_queued(i)->kind != EV_WHERE && kw_queued(i)->kind != EV_ANSWER) free(kw_queued(i)->text); else *kw_queued(kept++) = *kw_queued(i);
    }
    kw_count = kept;
    /* The system does not wait for a frame that never comes. */
    w->shown_size = INT64_MAX;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
    kw_on = &kw_first;
    gpu_close(w->screen);
    sys_close(w);
    kw_window_gone(w);
    free(w->shot);
    free(w->seen);
    free(w);
}
void kw_window_title(const char* title, int64_t n) {
    char* name = strndup(title, (size_t)n);
    if (!name) abort();
    sys_title(kw_on, name);
    free(name);
}
