/* What windows on Linux have in common, whatever shows them: the loop of the main thread, the play script,
   what the desktop is set to, menus, the title bar and questions as data and how they look, and what the
   program calls for all that. What shows a window is a `ds_system`: `wayland.c`, `x11.c`, or nothing in a test.

   The main thread has the events. All that is drawn is drawn by the thread of the program, also menus and
   the title bar: the main thread says what is new (`ds_draw_soon`), and the other one draws it between two
   frames, into memory that the system shows as a surface of its own, or in the next frame of the program where
   the system has no surfaces that let one see through. `ds_lock` is for all that both see.
   Whoever has it may take `kw_lock`, but not the other way round.

   All of it is about the window `kw_on` of the thread that calls. The main thread changes that for each event, and what is
   to be done later remembers it. */
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <semaphore.h>
#include <signal.h>
#include <spawn.h>
#include <sys/eventfd.h>
#include <sys/wait.h>
#include <unistd.h>

extern char** environ;

/* ---- Libraries of the system. */
static void ds_miss(const char* what, const char* package) {
    fprintf(stderr, "error: the window needs %s, which is not here: apt install %s\n", what, package);
    exit(2);
}
static void* ds_library(const char* file, const char* package) {
    void* lib = dlopen(file, RTLD_NOW);
    if (!lib) ds_miss(file, package);
    return lib;
}
static void* ds_symbol(void* lib, const char* name, const char* file, const char* package) {
    void* f = dlsym(lib, name);
    if (!f) {
        fprintf(stderr, "error: the window needs a newer %s, without `%s` it cannot be shown: apt install %s\n", file, name, package);
        exit(2);
    }
    return f;
}
#define DS_FIELD(ret, name, args) ret (*name) args;
#define DS_LOAD(ret, name, args) *(void**)(void*)&DS_INTO.name = ds_symbol(lib, #name, DS_FILE, DS_PACKAGE);

/* ---- What shows the window. All but `frame`, `shows`, `shown`, `open_gpu`, `pixels`, `put` and `is_in_frame` is
   called by the main thread, but for `layout`, which both can call. All from `layout` on is with `ds_lock`. What is
   NULL is not there. */
enum { DO_MOVE = 1, DO_RESIZE, DO_MAXIMIZE, DO_MINIMIZE, DO_WINDOW_MENU };
typedef struct {
    void (*open)(double w, double h);           /* makes the window, and waits until it has a size */
    void (*close)(void);                        /* nothing of it is left after that. Not for the main one */
    void (*title)(void);                        /* there is another one */
    void (*open_gpu)(void);
    int (*file)(void);
    short (*before_poll)(void);                 /* says what to wait for */
    void (*after_poll)(short got);
    void (*frame)(int64_t size_number), (*shows)(int64_t size_number), (*shown)(void);     /* see sys_frame and the like */
    void (*layout)(void);                       /* panels came, went or moved */
    bool (*is_in_frame)(int panel);             /* it is drawn with the program, and not with the next two */
    void (*resize)(double w, double h);
    uint8_t* (*pixels)(int panel, int w, int h, size_t* bytes_per_row);     /* NULL if there is no room now */
    void (*put)(int panel);                     /* what was drawn there is to be seen */
    bool (*pop)(int level, double x, double y, double w, double h, bool is_beside);    /* a menu at this box of what it belongs to */
    void (*unpop)(int level);
    void (*act)(int what, int edges);
    void (*cursor)(int c);                      /* one of `in_cursors` */
    void (*copy)(const char* p, size_t n, bool is_primary);
    char* (*paste)(bool is_primary);            /* from malloc, or NULL; from any thread and without `ds_lock` */
    bool (*has_text)(void);
    void (*takes)(void);                        /* `kw_takes` was called, so whoever has files over the window hears it; on the main thread */
    void (*front)(const char* token);           /* the window comes to the front, for the reason that the desktop knows by this, or NULL */
    bool (*place)(double* x, double* y);        /* where what the program draws begins on the screen, in its pixels; NULL if no window can know that */
} ds_system;
static const ds_system ds_nothing;
static const ds_system* ds = &ds_nothing;

static pthread_mutex_t ds_lock = PTHREAD_MUTEX_INITIALIZER;
static bool ds_is_play;
/* With `ds_lock`: */
static bool ds_is_open;                         /* the main window was shown */

/* For screen readers (atspi.c): from any thread, also with `ds_lock`. */
static void at_items_are_new(void), at_panels_are_new(void);
static const char* ds_app_id(void);             /* session.c, as the next two */
static void se_claim(void);
static bool se_wants_name(void);
static void at_watch(void);                     /* on the thread for D-Bus, once there is a bus */
static void ds_play_files(const char* what, double x, double y, const char* paths);     /* carry.c */
static void at_play(const char* step);          /* `read` in a test, on the main thread; calls `ds_play` when it is done */

/* What the desktop is set to. */
static struct {
    char left[8], right[8];                     /* the buttons of a title bar, a letter for each: x close, m minimize, + maximize */
    double double_click;
    char cursor_theme[128];
    int cursor_size;
    bool has_buttons, has_double_click;         /* the system said the first ones itself, which counts */
    int scheme;                                 /* 1 dark, 2 light, 0 for none that the user wants */
    bool is_calm, has_dark_theme, has_calm_theme;       /* the last two: what other programs look like */
    double letters;                             /* how large the user wants them, where 1 is usual */
    bool has_dense;                             /* the scale of the screen has that in it already, as on X11 */
} ds_set = { .right = "m+x", .double_click = 0.4, .cursor_size = 24, .letters = 1 };

/* ---- What there is of each window. */
/* What the program draws for the desktop: pieces of the window that are not the program's. Their places are
   seen from what is the program's, in points. */
enum { PN_BACK, PN_TOP, PN_VEIL, PN_ASK, PN_SHADOW, PN_MENU, MOST_LEVELS = 8, PANELS = PN_MENU + MOST_LEVELS };
typedef struct {
    double x, y, w, h;
    bool is_shown, is_new;                      /* `is_new`: it has to be drawn */
    int64_t color;                              /* if it is nothing but that */
} ds_panel;
/* A question that we ask ourselves, one after the other. */
enum { ASK_OPEN = 1, ASK_FOLDER, ASK_SAVE, ASK_CONFIRM };
typedef struct ds_ask {
    struct ds_ask* next;
    int64_t number, kind;
    char* parts[4];                             /* title, text, yes, no */
    double title_high, text_high;
    bool is_yes;                                /* which button has the keys */
    int hover, pressed;                         /* 1 for no, 2 for yes */
    int64_t window;                             /* in which it is */
    char* path;                                 /* what the desktop calls it, and `signal` waits for its answer */
    unsigned int signal;
} ds_ask;
/* What a screen reader knows of something in the window. */
typedef struct {
    int64_t node, ident, around, kind;          /* `around` is the place in the list, or -1; `kind` is IT_... */
    bool checked, disabled, focused, has_menu;
    double x, y, w, h;
    char* texts[4];                             /* name, value, placeholder, and the `tip`, or NULL */
    bool has_range, is_upright;                 /* `now` is a number between two others */
    double now, least, most, step;
    bool has_words, can_select;                 /* its name is a text as it is shown, and that can be selected */
    int64_t anchor, caret;                      /* what is selected of that, in bytes: from where, and to where it went */
    int64_t row, rows;                          /* of the list around it, from 1 on, or 0 */
} ds_item;
typedef struct { ds_item* all; size_t count, room; int64_t anchor, caret; } ds_items;   /* and what is selected in the input with the focus, in bytes */
enum { DO_PRESS = 1, DO_FOCUS, DO_LEAVE, DO_SHOW, DO_WRITE, DO_SELECT, DO_MENU, DO_MORE, DO_LESS };
typedef struct way_window way_window;           /* wayland.c */
typedef struct x_window x_window;               /* x11.c */
struct sys_window {
    kw_win* of;
    /* With `ds_lock`: */
    char* title;
    struct {                                    /* the frames of the program that the screen does not have yet */
        int ahead;
        double shown_at;                        /* when the last of them was given to the system */
        bool is_hidden;                         /* nobody can see the window */
        double hidden_at;                       /* since when */
    } screen;
    bool waits_for_screen;                      /* the system says when the frame that it has is on the screen */
    char parent[128];                           /* the name of the window for other programs, such as "wayland:..." */
    ds_panel panels[PANELS];
    struct {                                    /* what is above what the program draws */
        bool is_ours;                           /* the title and the edges are for us to draw */
        bool is_large, is_full, is_active;      /* as large as the screen or a part of it, without anything around, with the keys */
        double wide;                            /* of the window */
        double above;                           /* how high it is, in the size that was asked for last */
        double grip;                            /* where nothing is around the window, so much of itself is its edge */
        int hover, pressed;                     /* a button, by its letter */
    } top;
    bool is_solid, has_no_shadow;               /* one cannot see through anything; the system has no place for a shadow */
    bool is_front;                              /* it has the focus in a test */
    char left[8], right[8];                     /* those of the buttons in `ds_set` that this one has */
    ds_ask* asked;
    /* With `kw_lock`: */
    struct { double x, y, w, h; } caret;        /* where it is, for input methods */
    ds_items items;
    bool has_fresh_items;                       /* nobody took them yet */
    bool is_asked_to_read;
    int64_t items_frame;                        /* how many frames there were then */
    /* Only for the main thread: */
    int64_t cursor;
    bool ticks;
    double next_tick;
    way_window* way;
    x_window* x;
    /* Only for the program: what it said last. */
    int64_t cursor_said;
    bool ticks_said;
};
static sys_window* ds_own(void) { return kw_on->sys; }
/* In the order in which they were opened, the main one first. Only the main thread changes it, with both locks, so one of them is enough to
   read it. A thread that is not the main one or that of the program keeps no window, but its number, and asks for it each time. */
static sys_window** ds_all;
static size_t ds_all_count, ds_all_room;
static sys_window* ds_of(int64_t number) {
    for (size_t i = 0; i < ds_all_count; i++) if (ds_all[i]->of->number == number) return ds_all[i];
    return NULL;
}
static void ds_push(kw_event e) { e.window = kw_on->number; kw_push(e); }

static pthread_cond_t ds_screen_has = PTHREAD_COND_INITIALIZER;
static void ds_again(void);
/* Whether nobody can see the window. Then nothing says when a frame is on the screen, so nothing waits for that, and
   pictures in it do not move. In a test they do. With `ds_lock`. */
static void ds_hide(bool on) {
    if (on == ds_own()->screen.is_hidden) return;
    ds_own()->screen.is_hidden = on;
    if (on) { ds_own()->screen.hidden_at = kw_real_clock(); pthread_cond_broadcast(&ds_screen_has); }
    if (!ds_is_play) {
        pthread_mutex_lock(&kw_lock);
        kw_on->is_hidden = on;
        kw_on->was_hidden |= on;
        pthread_mutex_unlock(&kw_lock);
    }
    /* What the program wanted to draw meanwhile it draws now. */
    kw_hold(kw_on->number, false);
    if (ds_is_play) return;
    /* What stood still goes on. After a frame that was only slow nothing did. */
    if (!on && kw_real_clock() - ds_own()->screen.hidden_at > 0.3) ds_again();
}
/* Events wait until the last frame is on the screen, so that the next one knows of all that came until then, while the tasks
   of the program go on. Where nobody sees the window that would never end. Returns until when the first of them waits, or 0. */
static double ds_hold_until(void) {
    kw_win* was = kw_on;
    double first = 0;
    pthread_mutex_lock(&ds_lock);
    for (size_t i = 0; i < ds_all_count; i++) {
        double until = ds_all[i]->screen.ahead && !ds_all[i]->screen.is_hidden ? ds_all[i]->screen.shown_at + 0.1 : 0;
        if (until <= 0) continue;
        if (kw_real_clock() >= until) { kw_on = ds_all[i]->of; ds_hide(true); }
        else if (first <= 0 || until < first) first = until;
    }
    pthread_mutex_unlock(&ds_lock);
    kw_on = was;
    return first;
}
/* A message of a task can bring a second frame before the first one is seen, but no third one. With several windows none
   is drawn before the screen has its last frame, and the others go on. */
static void ds_wait_for_frames(void) { while (ds_all_count == 1 && ds_own()->screen.ahead >= 2 && !ds_own()->screen.is_hidden) pthread_cond_wait(&ds_screen_has, &ds_lock); }
/* Before and after a frame is given to the system, which will call `ds_frame_is_seen`. */
static void ds_frame_goes(void) {
    ds_own()->screen.ahead++;
    ds_own()->screen.shown_at = kw_real_clock();
    ds_own()->waits_for_screen = true;
}
static void ds_ring(void);
static void ds_frame_went(void) {
    /* It may be there already. */
    if (ds_own()->screen.is_hidden || !ds_own()->screen.ahead) return;
    kw_hold(kw_on->number, true);
    ds_ring();
}
static void ds_refreshed(void* of);
/* The screen has the last frame. On the main thread, without `ds_lock`. */
static void ds_frame_is_seen(void) {
    pthread_mutex_lock(&ds_lock);
    ds_own()->screen.ahead = 0;
    ds_own()->waits_for_screen = false;
    pthread_cond_broadcast(&ds_screen_has);
    ds_hide(false);
    pthread_mutex_unlock(&ds_lock);
    ds_refreshed(NULL);
    kw_hold(kw_on->number, false);
}

/* ---- The loop of the main thread: what others want it to do, what is to be done later, and the events of the system. */
typedef void (*ds_call)(void* of);
typedef struct { ds_call call; void* of; int64_t window; } ds_job;
static pthread_mutex_t ds_job_lock = PTHREAD_MUTEX_INITIALIZER;
static ds_job* ds_jobs;
static size_t ds_job_count, ds_job_room;
static int ds_bell = -1;
/* From any thread: the main one makes another turn. */
static void ds_ring(void) {
    uint64_t one = 1;
    if (write(ds_bell, &one, sizeof one) < 0) return;    /* it rings already */
}
/* From any thread: the main one calls it, about the same window, unless that is gone. */
static void ds_do(ds_call call, void* of) {
    pthread_mutex_lock(&ds_job_lock);
    ds_jobs = kw_grown(ds_jobs, ds_job_count, &ds_job_room, sizeof *ds_jobs);
    ds_jobs[ds_job_count++] = (ds_job){ call, of, kw_on->number };
    pthread_mutex_unlock(&ds_job_lock);
    ds_ring();
}
static bool ds_take_job(ds_job* out) {
    pthread_mutex_lock(&ds_job_lock);
    bool has_one = ds_job_count > 0;
    if (has_one) {
        *out = ds_jobs[0];
        memmove(ds_jobs, ds_jobs + 1, --ds_job_count * sizeof *ds_jobs);
    }
    pthread_mutex_unlock(&ds_job_lock);
    return has_one;
}

/* Only for the main thread. A timer is known by what it calls and for which window. */
typedef struct { double at; ds_call call; void* of; kw_win* window; } ds_timer;
static ds_timer* ds_timers;
static size_t ds_timer_count, ds_timer_room;
static void ds_stop(ds_call call) {
    for (size_t i = 0; i < ds_timer_count; i++) if (ds_timers[i].call == call && ds_timers[i].window == kw_on) { ds_timers[i] = ds_timers[--ds_timer_count]; return; }
}
/* For all windows. */
static void ds_stop_all(ds_call call) {
    size_t kept = 0;
    for (size_t i = 0; i < ds_timer_count; i++) if (ds_timers[i].call != call) ds_timers[kept++] = ds_timers[i];
    ds_timer_count = kept;
}
static void ds_at(double at, ds_call call, void* of) {
    ds_stop(call);
    ds_timers = kw_grown(ds_timers, ds_timer_count, &ds_timer_room, sizeof *ds_timers);
    ds_timers[ds_timer_count++] = (ds_timer){ at, call, of, kw_on };
}
static void ds_after(double seconds, ds_call call, void* of) { ds_at(kw_real_clock() + seconds, call, of); }

static void ds_turn(void) {
    ds_job j;
    while (ds_take_job(&j)) {
        sys_window* o = ds_of(j.window);
        if (o) { kw_on = o->of; j.call(j.of); }
    }
    double now = kw_real_clock(), next = 1e18;
    for (;;) {
        size_t due = ds_timer_count;
        for (size_t i = 0; i < ds_timer_count; i++) if (ds_timers[i].at <= now && (due == ds_timer_count || ds_timers[i].at < ds_timers[due].at)) due = i;
        if (due == ds_timer_count) break;
        ds_timer t = ds_timers[due];
        ds_timers[due] = ds_timers[--ds_timer_count];
        kw_on = t.window;
        t.call(t.of);
    }
    kw_on = &kw_first;
    double hold = ds_hold_until();
    if (hold > 0) next = hold;
    struct pollfd f[2] = { { .fd = ds_bell, .events = POLLIN }, { .fd = ds->file ? ds->file() : -1 } };
    /* From here to `after_poll` nothing may wait for the other thread, which may wait for this one to read. */
    if (ds->before_poll) f[1].events = ds->before_poll();
    for (size_t i = 0; i < ds_timer_count; i++) next = fmin(next, ds_timers[i].at);
    double wait = ceil((next - kw_real_clock()) * 1000);
    int got = poll(f, 2, wait > 60000 ? 60000 : wait < 0 ? 0 : (int)wait);
    if (ds->after_poll) ds->after_poll(got > 0 ? f[1].revents : 0);
    uint64_t rung;
    if (got > 0 && f[0].revents && read(ds_bell, &rung, sizeof rung) < 0) return;
}

/* ---- GLib, for D-Bus. */
typedef struct { unsigned int domain; int code; char* message; } ds_gerror;
#define DS_GLIB(X) \
    X(void*, g_main_context_new, (void)) \
    X(void, g_main_context_push_thread_default, (void* c)) \
    X(void, g_main_context_invoke, (void* c, int (*f)(void*), void* of)) \
    X(void*, g_main_loop_new, (void* c, int is_running)) \
    X(void, g_main_loop_run, (void* l)) \
    X(void, g_error_free, (ds_gerror* e)) \
    X(void, g_free, (void* p)) \
    X(char*, g_filename_from_uri, (const char* uri, char** host, ds_gerror** e)) \
    X(void*, g_variant_new_parsed, (const char* format, ...)) \
    X(void*, g_variant_get_child_value, (void* v, size_t i)) \
    X(size_t, g_variant_n_children, (void* v)) \
    X(const char*, g_variant_get_string, (void* v, size_t* n)) \
    X(const char*, g_variant_get_type_string, (void* v)) \
    X(uint32_t, g_variant_get_uint32, (void* v)) \
    X(int32_t, g_variant_get_int32, (void* v)) \
    X(int, g_variant_get_boolean, (void* v)) \
    X(double, g_variant_get_double, (void* v)) \
    X(void*, g_variant_get_variant, (void* v)) \
    X(void*, g_variant_lookup_value, (void* v, const char* key, const char* type)) \
    X(void, g_variant_unref, (void* v))
#define DS_GIO(X) \
    X(void*, g_bus_get_sync, (int which, void* cancel, ds_gerror** e)) \
    X(const char*, g_dbus_connection_get_unique_name, (void* c)) \
    X(void*, g_dbus_connection_call_sync, (void* c, const char* who, const char* path, const char* interface, const char* what, void* with, const char* type, int flags, int most, void* cancel, ds_gerror** e)) \
    X(void, g_dbus_connection_set_exit_on_close, (void* c, int on)) \
    X(unsigned int, g_dbus_connection_signal_subscribe, (void* c, const char* who, const char* interface, const char* what, const char* path, const char* arg, int flags, void (*f)(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of), void* of, void (*gone)(void*))) \
    X(void, g_dbus_connection_signal_unsubscribe, (void* c, unsigned int number)) \
    X(void*, g_settings_schema_source_get_default, (void)) \
    X(void*, g_settings_schema_source_lookup, (void* s, const char* group, int recursive)) \
    X(int, g_settings_schema_has_key, (void* s, const char* key)) \
    X(void, g_settings_schema_unref, (void* s)) \
    X(void*, g_settings_new, (const char* group)) \
    X(void*, g_settings_get_value, (void* s, const char* key))
#define DS_GOBJECT(X) X(unsigned long, g_signal_connect_data, (void* o, const char* what, void (*f)(void), void* of, void (*gone)(void*, void*), int flags))
static struct { DS_GLIB(DS_FIELD) DS_GIO(DS_FIELD) DS_GOBJECT(DS_FIELD) } ds_g;
static void ds_open_glib(void) {
#define DS_INTO ds_g
#define DS_FILE "libglib-2.0.so.0"
#define DS_PACKAGE "libglib2.0-0"
    void* lib = ds_library(DS_FILE, DS_PACKAGE);
    DS_GLIB(DS_LOAD)
#undef DS_FILE
#define DS_FILE "libgio-2.0.so.0"
    lib = ds_library(DS_FILE, DS_PACKAGE);
    DS_GIO(DS_LOAD)
#undef DS_FILE
#define DS_FILE "libgobject-2.0.so.0"
    lib = ds_library(DS_FILE, DS_PACKAGE);
    DS_GOBJECT(DS_LOAD)
#undef DS_FILE
#undef DS_PACKAGE
#undef DS_INTO
}

#define PORTAL "org.freedesktop.portal.Desktop"
#define PORTAL_PATH "/org/freedesktop/portal/desktop"
/* Of the thread for D-Bus, once `ds_is_asked` is posted. */
static void* ds_bus, *ds_bus_context;
static sem_t ds_is_asked;

static void ds_new_look(void* of);
static void ds_changed(void);
/* The buttons of `appmenu:minimize,maximize,close`. */
static void ds_read_buttons(const char* s) {
    char* to = ds_set.left;
    size_t n = 0;
    ds_set.left[0] = ds_set.right[0] = 0;
    while (*s) {
        size_t len = strcspn(s, ",:");
        char c = len == 5 && !memcmp(s, "close", 5) ? 'x' : len == 8 && !memcmp(s, "minimize", 8) ? 'm' : len == 8 && !memcmp(s, "maximize", 8) ? '+' : 0;
        if (c && n < 6 && !strchr(ds_set.left, c) && !strchr(ds_set.right, c)) { to[n++] = c; to[n] = 0; }
        s += len;
        if (*s == ':') { to = ds_set.right; n = 0; }
        if (*s) s++;
    }
}
/* With `ds_lock` and `kw_lock`. */
static void ds_set_look(void) {
    kw_is_dark = ds_set.scheme ? ds_set.scheme == 1 : ds_set.has_dark_theme;
    /* A play is the same on every machine: there only `calm` says so. */
    if (getenv("SAANRU_UI_PLAY")) return;
    kw_less_motion = ds_set.is_calm || ds_set.has_calm_theme;
    kw_letters = ds_set.has_dense ? 100 : ds_set.letters * 100;
}
/* One setting. Returns whether it is one that counts. */
static bool ds_read_setting(const char* group, const char* key, void* v) {
    const char* type = ds_g.g_variant_get_type_string(v);
    bool is_number = *type == 'u' || *type == 'i', is_text = *type == 's';
    int64_t n = *type == 'u' ? (int64_t)ds_g.g_variant_get_uint32(v) : *type == 'i' ? ds_g.g_variant_get_int32(v) : 0;
    const char* s = is_text ? ds_g.g_variant_get_string(v, NULL) : "";
    static bool has_scheme, has_motion;
    bool is_new = false;
    pthread_mutex_lock(&ds_lock);
    pthread_mutex_lock(&kw_lock);
    if (!strcmp(group, "org.freedesktop.appearance")) {
        if (is_number && !strcmp(key, "color-scheme")) { has_scheme = is_new = true; ds_set.scheme = n == 1 || n == 2 ? (int)n : 0; }
        if (is_number && !strcmp(key, "reduced-motion")) { has_motion = is_new = true; ds_set.is_calm = n == 1; }
    } else if (!strcmp(group, "org.gnome.desktop.interface")) {
        if (is_text && !strcmp(key, "color-scheme") && !has_scheme) { is_new = true; ds_set.scheme = !strcmp(s, "prefer-dark") ? 1 : !strcmp(s, "prefer-light") ? 2 : 0; }
        if (*type == 'b' && !strcmp(key, "enable-animations") && !has_motion) { is_new = true; ds_set.is_calm = !ds_g.g_variant_get_boolean(v); }
        if (*type == 'd' && !strcmp(key, "text-scaling-factor")) { double by = ds_g.g_variant_get_double(v); if (by >= 0.5 && by <= 4) { is_new = true; ds_set.letters = by; } }
        if (is_text && !strcmp(key, "cursor-theme")) snprintf(ds_set.cursor_theme, sizeof ds_set.cursor_theme, "%s", s);
        if (is_number && !strcmp(key, "cursor-size") && n > 0 && n < 512) ds_set.cursor_size = (int)n;
    } else if (!strcmp(group, "org.gnome.desktop.wm.preferences")) {
        if (is_text && !strcmp(key, "button-layout") && !ds_set.has_buttons) { is_new = true; ds_read_buttons(s); }
    } else if (!strcmp(group, "org.gnome.desktop.peripherals.mouse")) {
        if (is_number && !strcmp(key, "double-click") && n >= 100 && n <= 2000 && !ds_set.has_double_click) ds_set.double_click = (double)n / 1000;
    }
    ds_set_look();
    pthread_mutex_unlock(&kw_lock);
    pthread_mutex_unlock(&ds_lock);
    return is_new;
}
static void ds_setting_changed(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)what; (void)of;
    void* group = ds_g.g_variant_get_child_value(with, 0), *key = ds_g.g_variant_get_child_value(with, 1), *box = ds_g.g_variant_get_child_value(with, 2), *v = ds_g.g_variant_get_variant(box);
    if (ds_read_setting(ds_g.g_variant_get_string(group, NULL), ds_g.g_variant_get_string(key, NULL), v)) ds_do(ds_new_look, NULL);
    ds_g.g_variant_unref(v);
    ds_g.g_variant_unref(box);
    ds_g.g_variant_unref(key);
    ds_g.g_variant_unref(group);
}
/* Not every desktop has a portal that knows them. Those of GNOME can be asked for without one. */
static const struct { const char* group; const char* keys[6]; } ds_known[] = {
    { "org.gnome.desktop.interface", { "color-scheme", "enable-animations", "text-scaling-factor", "cursor-theme", "cursor-size" } },
    { "org.gnome.desktop.wm.preferences", { "button-layout" } },
    { "org.gnome.desktop.peripherals.mouse", { "double-click" } },
};
static void ds_own_setting_changed(void* s, const char* key, void* of) {
    void* v = ds_g.g_settings_get_value(s, key);
    if (ds_read_setting(of, key, v)) ds_do(ds_new_look, NULL);
    ds_g.g_variant_unref(v);
}
static void ds_read_own_settings(void) {
    void* source = ds_g.g_settings_schema_source_get_default();
    for (size_t i = 0; source && i < sizeof ds_known / sizeof *ds_known; i++) {
        void* schema = ds_g.g_settings_schema_source_lookup(source, ds_known[i].group, 1);
        if (!schema) continue;
        void* s = ds_g.g_settings_new(ds_known[i].group);
        ds_g.g_signal_connect_data(s, "changed", (void (*)(void))ds_own_setting_changed, (void*)(uintptr_t)ds_known[i].group, NULL, 0);
        for (const char* const* key = ds_known[i].keys; *key; key++) {
            if (!ds_g.g_settings_schema_has_key(schema, *key)) continue;
            void* v = ds_g.g_settings_get_value(s, *key);
            ds_read_setting(ds_known[i].group, *key, v);
            ds_g.g_variant_unref(v);
        }
        ds_g.g_settings_schema_unref(schema);
    }
}
static bool ds_read_settings(void) {
    void* all = ds_g.g_dbus_connection_call_sync(ds_bus, PORTAL, PORTAL_PATH, "org.freedesktop.portal.Settings", "ReadAll",
        ds_g.g_variant_new_parsed("(['org.freedesktop.appearance', 'org.gnome.desktop.interface', 'org.gnome.desktop.wm.preferences', 'org.gnome.desktop.peripherals.mouse'],)"), "(a{sa{sv}})", 0, 10000, NULL, NULL);
    if (!all) return false;
    void* groups = ds_g.g_variant_get_child_value(all, 0);
    for (size_t i = 0; i < ds_g.g_variant_n_children(groups); i++) {
        void* one = ds_g.g_variant_get_child_value(groups, i), *name = ds_g.g_variant_get_child_value(one, 0), *keys = ds_g.g_variant_get_child_value(one, 1);
        for (size_t k = 0; k < ds_g.g_variant_n_children(keys); k++) {
            void* pair = ds_g.g_variant_get_child_value(keys, k), *key = ds_g.g_variant_get_child_value(pair, 0), *box = ds_g.g_variant_get_child_value(pair, 1), *v = ds_g.g_variant_get_variant(box);
            ds_read_setting(ds_g.g_variant_get_string(name, NULL), ds_g.g_variant_get_string(key, NULL), v);
            ds_g.g_variant_unref(v);
            ds_g.g_variant_unref(box);
            ds_g.g_variant_unref(key);
            ds_g.g_variant_unref(pair);
        }
        ds_g.g_variant_unref(keys);
        ds_g.g_variant_unref(name);
        ds_g.g_variant_unref(one);
    }
    ds_g.g_variant_unref(groups);
    ds_g.g_variant_unref(all);
    return true;
}
static void* ds_talk(void* of) {
    (void)of;
    ds_bus_context = ds_g.g_main_context_new();
    ds_g.g_main_context_push_thread_default(ds_bus_context);
    ds_bus = ds_g.g_bus_get_sync(2, NULL, NULL);
    if (ds_bus) {
        /* It would end the program with the session. */
        ds_g.g_dbus_connection_set_exit_on_close(ds_bus, 0);
        se_claim();
        ds_g.g_dbus_connection_signal_subscribe(ds_bus, PORTAL, "org.freedesktop.portal.Settings", "SettingChanged", PORTAL_PATH, NULL, 0, ds_setting_changed, NULL, NULL);
    }
    if (!ds_bus || !ds_read_settings()) ds_read_own_settings();
    sem_post(&ds_is_asked);
    /* The window may have been opened without them. */
    ds_do(ds_new_look, NULL);
    if (ds_bus) at_watch();
    ds_g.g_main_loop_run(ds_g.g_main_loop_new(ds_bus_context, 0));
    return NULL;
}
static void ds_ask_desktop(void) {
    pthread_t t;
    sem_init(&ds_is_asked, 0, 0);
    if (pthread_create(&t, NULL, ds_talk, NULL)) return;
    pthread_detach(t);
}
/* The window waits for what it looks like, but not for long, unless there may be no window: see `se_claim`. */
static void ds_wait_for_desktop(void) {
    struct timespec until = kw_until(se_wants_name() ? 12 : 0.25);
    while (sem_timedwait(&ds_is_asked, &until) && errno == EINTR) {}
}

/* ---- Drawing them. */
enum { OWN_DRAW = EV_OWN };
static bool ds_is_in_frame(int panel) { return ds->is_in_frame && ds->is_in_frame(panel); }
/* From any thread: the program draws once more what it has. */
static void ds_again(void) { if (!kw_has_event(EV_AGAIN, kw_on->number)) ds_push((kw_event){ .kind = EV_AGAIN }); }

/* From any thread, with `ds_lock`. */
static void ds_draw_soon(int panel) {
    ds_own()->panels[panel].is_new = true;
    if (ds_is_in_frame(panel)) ds_again();
    else if (!kw_has_event(OWN_DRAW, kw_on->number)) ds_push((kw_event){ .kind = OWN_DRAW });
    at_panels_are_new();
}

#define IN64(x) ((int64_t)llround((x) * 64))
static void ds_round(double r) { kw_radius(IN64(r), IN64(r), IN64(r), IN64(r)); }
static void ds_box(double x, double y, double w, double h, double r, int64_t color) { ds_round(r); kw_fill(IN64(x), IN64(y), IN64(w), IN64(h), color, 0); }
static void ds_line(double x0, double y0, double x1, double y1, double width, int64_t color) { kw_line_to(IN64(x0), IN64(y0), IN64(x1), IN64(y1), IN64(width), color); }
static void ds_drop(double x, double y, double w, double h, double r, double down, double blur, double spread, int64_t color) {
    ds_round(r);
    kw_shadow(IN64(x), IN64(y), IN64(w), IN64(h), 0, IN64(down), IN64(blur), IN64(spread), color, false);
}
static const double DS_FONT = 44.0 / 3;         /* 11 points of paper, as desktops have it */
static void ds_font(double size, int weight) { kw_with_font(IN64(size), weight, 0, 0, 0, 1); }
static double ds_wide(const char* s) { kw_measure(s, (int64_t)strlen(s), -1); return (double)kw_wide() / 64; }
/* One line in the middle of a height. `align` is that of `kw_text`. */
static void ds_say(const char* s, double x, double y, double w, double h, int64_t color, int align) {
    kw_text(s, (int64_t)strlen(s), IN64(x), IN64(y), IN64(w), IN64(h), color, align, 0, 1, true);
}
static int64_t ds_faded(int64_t color, double by) { return (color & ~(int64_t)255) | (int64_t)llround((double)(color & 255) * by); }

/* As libadwaita has them. */
typedef struct { int64_t text, bar, bar_line, menu, dialog, window, veil, accent; } ds_colors;
static ds_colors ds_palette(void) {
    return kw_dark() ? (ds_colors){ 0xffffffff, 0x2e2e32ff, 0x0000005c, 0x36363aff, 0x36363aff, 0x222226ff, 0x00000680, 0x3584e4ff }
                     : (ds_colors){ 0x000006cc, 0xffffffff, 0x0000061f, 0xffffffff, 0xfafafbff, 0xfafafbff, 0x00000652, 0x3584e4ff };
}

/* ---- Menus as data. */
enum { IT_GROUP = 2, IT_TEXT = 4, IT_BUTTON, IT_INPUT, IT_CHECKBOX, IT_SCROLL = 10, IT_LIST, IT_IMAGE = 13, IT_AREA, IT_SELECT, IT_MENU = 17, IT_ITEM, IT_SEPARATOR, IT_SLIDER = 24, IT_PROGRESS, IT_TABS, IT_TAB };
typedef struct {
    int64_t node, ident, around, kind, key, held, icon;     /* `icon` is -1 for none */
    bool checked, disabled;
    int own;                                    /* or which of the items below that everybody has, from 1 on */
    char* title;
    double wide, keys_wide;                     /* of its title and its shortcut, in points */
} ds_entry;
typedef struct { ds_entry* all; size_t count, room; } ds_entries;
/* Only for the program: the lines of the next menu. */
static ds_entries ds_next_entries;

static void ds_forget(ds_entries* m) {
    for (size_t i = 0; i < m->count; i++) free(m->all[i].title);
    free(m->all);
    *m = (ds_entries){ 0 };
}
static ds_entry* ds_add_entry(ds_entries* m, ds_entry e, const char* p, size_t n) {
    m->all = kw_grown(m->all, m->count, &m->room, sizeof *m->all);
    e.title = strndup(p, n);
    if (!e.title) abort();
    m->all[m->count] = e;
    return &m->all[m->count++];
}
void kw_entry(int64_t node, int64_t ident, int64_t around, int64_t kind, int64_t state, int64_t key, int64_t held, const char* p, int64_t n) {
    ds_add_entry(&ds_next_entries, (ds_entry){ .node = node, .ident = ident, .around = around, .kind = kind, .key = key, .held = held, .icon = -1, .checked = state & 1, .disabled = state & 2 }, p, (size_t)n);
}
/* The icon of the line that was said last. */
void kw_entry_icon(int64_t icon) { if (ds_next_entries.count) ds_next_entries.all[ds_next_entries.count - 1].icon = icon; }
/* Which keys the system has: those of a PC. */
int64_t kw_kind(void) { return 1; }

/* The Edit menu, whose items do what their keys do. */
static const struct { const char* title; const char* key; int64_t held; } ds_edit[] = {
    { 0 }, { "Undo", "z", 8 }, { "Redo", "z", 9 }, { "Cut", "x", 8 }, { "Copy", "c", 8 }, { "Paste", "v", 8 }, { "Select All", "a", 8 },
};
enum { OWN_UNDO = 1, OWN_REDO, OWN_CUT, OWN_COPY, OWN_PASTE, OWN_ALL };

/* With `ds_lock`: what is in the menu bar, with Edit, and whether the program has something there. */
static ds_entries ds_bar;
static bool ds_bar_has_some;
/* It is in the main window. */
static bool ds_has_bar(void) { return ds_bar_has_some && kw_on == &kw_first; }
/* The menu that is open, and in a test the one that would be. There is one for all windows, since a menu goes when another one opens. */
static ds_entries ds_menu;
static kw_win* ds_menu_of = &kw_first;          /* in which it is */
static bool ds_has_menu;

static char* ds_board[2];                       /* the clipboard of a test, and what is selected with the mouse there */
static bool ds_can_paste(void) { return ds_is_play || !ds->has_text ? ds_board[0] != NULL : ds->has_text(); }
/* Whether it cannot be chosen now. */
static bool ds_is_off(const ds_entry* e) {
    if (!e->own) return e->disabled;
    pthread_mutex_lock(&kw_lock);
    int64_t can = kw_on->can_do;
    pthread_mutex_unlock(&kw_lock);
    switch (e->own) {
    case OWN_UNDO: return !(can & 1);
    case OWN_REDO: return !(can & 2);
    case OWN_CUT: return !(can & 4);
    case OWN_COPY: return !(can & (4 | 16));
    case OWN_PASTE: return !(can & 8) || !ds_can_paste();
    default: return !(can & (8 | 32));
    }
}
/* What is in the menu bar is about the program, and the program knows it by the main window. */
static void ds_choose(const ds_entry* e, bool is_in_bar) {
    if (e->own) ds_push((kw_event){ .kind = EV_KEY, .mods = ds_edit[e->own].held, .text = strdup(ds_edit[e->own].key) });
    else kw_push((kw_event){ .kind = EV_MENU, .window = is_in_bar ? 0 : kw_on->number, .key = e->node, .mods = e->ident });
}

/* What is in entry `i` of `from`, and that itself, goes behind what is in `to`. */
static void ds_take_over(ds_entries* to, const ds_entries* from, int64_t i, int64_t around, bool is_only_inside) {
    int64_t in = around;
    if (!is_only_inside) {
        ds_entry e = from->all[i];
        e.around = around;
        in = (int64_t)to->count;
        ds_add_entry(to, e, e.title, strlen(e.title));
    }
    for (size_t k = 0; k < from->count; k++) if (from->all[k].around == i) ds_take_over(to, from, (int64_t)k, in, false);
}
/* The outermost menus in their order: File, Edit, others, Help. */
static ds_entries ds_whole_bar(const ds_entries* of) {
    ds_entries bar = { 0 };
    for (int part = 0; part < 4; part++) {
        int64_t edit = -1;
        if (part == 1) {
            edit = (int64_t)bar.count;
            ds_add_entry(&bar, (ds_entry){ .node = -1, .around = -1, .kind = IT_MENU, .icon = -1 }, "Edit", 4);
            for (int i = OWN_UNDO; i <= OWN_ALL; i++) {
                if (i == OWN_CUT) ds_add_entry(&bar, (ds_entry){ .node = -1, .around = edit, .kind = IT_SEPARATOR, .icon = -1 }, "", 0);
                ds_add_entry(&bar, (ds_entry){ .node = -1, .around = edit, .kind = IT_ITEM, .key = 1000 + ds_edit[i].key[0], .held = ds_edit[i].held, .own = i, .icon = -1 }, ds_edit[i].title, strlen(ds_edit[i].title));
            }
        }
        for (size_t k = 0; k < of->count; k++) {
            const ds_entry* e = &of->all[k];
            int its = !strcmp(e->title, "File") ? 0 : !strcmp(e->title, "Edit") ? 1 : !strcmp(e->title, "Help") ? 3 : 2;
            if (e->around != -1 || its != part || e->kind != IT_MENU) continue;
            if (part == 1) ds_add_entry(&bar, (ds_entry){ .node = -1, .around = edit, .kind = IT_SEPARATOR, .icon = -1 }, "", 0);
            ds_take_over(&bar, of, (int64_t)k, edit, part == 1);
        }
    }
    /* No two lines say the same keys. In a text those of Edit count. */
    for (size_t i = 0; i < bar.count; i++) for (int k = OWN_UNDO; k <= OWN_ALL; k++) {
        ds_entry* e = &bar.all[i];
        if (!e->own && e->key == 1000 + ds_edit[k].key[0] && e->held == ds_edit[k].held) e->key = e->held = 0;
    }
    return bar;
}

/* `Ctrl+Shift+W` */
static void ds_keys_of(const ds_entry* e, char out[64]) {
    static const char* const names[] = { "", "Enter", "Esc", "Tab", "Backspace", "Delete", "Up", "Down", "Left", "Right", "Home", "End", "Page Up", "Page Down", "Insert" };
    out[0] = 0;
    if (!e->key) return;
    int n = snprintf(out, 64, "%s%s%s%s", e->held & 8 ? "Ctrl+" : "", e->held & 4 ? "Alt+" : "", e->held & 1 ? "Shift+" : "", e->held & 2 ? "Super+" : "");
    if (e->key < 100) { snprintf(out + n, (size_t)(64 - n), "%s", e->key < 15 ? names[e->key] : ""); return; }
    if (e->key < 1000) { snprintf(out + n, (size_t)(64 - n), "F%d", (int)(e->key - 100)); return; }
    uint32_t c = (uint32_t)(e->key - 1000);
    if (c >= 'a' && c <= 'z') c -= 32;
    char* to = out + n;
    if (c < 0x80) *to++ = (char)c;
    else if (c < 0x800) { *to++ = (char)(0xC0 | c >> 6); *to++ = (char)(0x80 | (c & 63)); }
    else if (c < 0x10000) { *to++ = (char)(0xE0 | c >> 12); *to++ = (char)(0x80 | (c >> 6 & 63)); *to++ = (char)(0x80 | (c & 63)); }
    else { *to++ = (char)(0xF0 | (c >> 18 & 7)); *to++ = (char)(0x80 | (c >> 12 & 63)); *to++ = (char)(0x80 | (c >> 6 & 63)); *to++ = (char)(0x80 | (c & 63)); }
    *to = 0;
}
/* How wide its texts are. Only for the program, as all that has to do with letters. */
static void ds_measure(ds_entries* m, double size) {
    char keys[64];
    ds_font(size, 400);
    for (size_t i = 0; i < m->count; i++) {
        ds_entry* e = &m->all[i];
        ds_keys_of(e, keys);
        e->wide = ceil(ds_wide(e->title));
        e->keys_wide = keys[0] ? ceil(ds_wide(keys)) : 0;
    }
}

/* ---- The menu that is open: a level for each menu in it, on top of each other. With `ds_lock`. */
typedef struct {
    int64_t around;
    int* rows;                                  /* which entries are its lines */
    int count, hover;                           /* the line that is lit, or -1 */
    double w, h, from, seen;                    /* its size, and which part of its height can be seen */
    double x, y;                                /* where it is, seen from what the program draws */
    bool has_marks;                             /* room for a mark or an icon in front */
} ds_level;
static ds_level ds_levels[MOST_LEVELS];
static int ds_level_count;
static double ds_menu_size;                     /* of its letters */
static double ds_menu_x, ds_menu_y;             /* where it was to open */
static bool ds_menu_is_select;
static int64_t ds_bar_open = -1, ds_bar_hover = -1;     /* which menu of the bar is open, or lit */
static double ds_opened_at;
static int ds_next_level;                       /* the line whose menu opens or closes in a moment */
enum { MENU_PAD = 6, MENU_IN = 12, MENU_EDGE = 24, MENU_MARK = 24 };

static double ds_row_height(const ds_entry* e) { return e->kind == IT_SEPARATOR ? 13 : ceil(ds_menu_size * 1.36) + 12; }
static double ds_row_top(const ds_level* l, int row) {
    double y = MENU_PAD;
    for (int i = 0; i < row; i++) y += ds_row_height(&ds_menu.all[l->rows[i]]);
    return y;
}
/* The line at a height, or -1. */
static int ds_row_at(const ds_level* l, double x, double y) {
    if (x < 0 || y < 0 || x >= l->w || y >= l->seen) return -1;
    double top = MENU_PAD - l->from;
    for (int i = 0; i < l->count; i++) {
        double h = ds_row_height(&ds_menu.all[l->rows[i]]);
        if (y >= top && y < top + h) return i;
        top += h;
    }
    return -1;
}
static ds_entry* ds_lit(const ds_level* l) { return l->hover < 0 ? NULL : &ds_menu.all[l->rows[l->hover]]; }
static bool ds_can_light(const ds_entry* e) { return e->kind != IT_SEPARATOR && !ds_is_off(e); }

static void ds_close_levels(int from) {
    while (ds_level_count > from) {
        int i = --ds_level_count;
        if (ds->unpop) ds->unpop(i);
        ds_own()->panels[PN_MENU + i].is_shown = false;
        free(ds_levels[i].rows);
        ds_levels[i] = (ds_level){ 0 };
        at_panels_are_new();
    }
}
/* Where a level is, seen from the one before it or from the window with all that is above the program. The system says it when it knows. */
static void ds_place_level(int i, double x, double y);
static void ds_close_menu(void) {
    kw_win* was = kw_on;
    kw_on = ds_menu_of;
    ds_close_levels(0);
    ds_forget(&ds_menu);
    ds_has_menu = false;
    if (ds_bar_open >= 0) { ds_bar_open = ds_bar_hover = -1; ds_draw_soon(PN_TOP); }
    kw_on = was;
}
/* Shows what is in entry `around` beside this box of the level above, or of the window. */
static bool ds_open_level(int64_t around, double x, double y, double w, double h, bool is_beside) {
    if (ds_level_count == MOST_LEVELS) return false;
    ds_level l = { .around = around, .hover = -1 };
    double wide = 0, keys = 0;
    bool has_arrows = false;
    l.rows = calloc(ds_menu.count + 1, sizeof *l.rows);
    if (!l.rows) abort();
    for (size_t i = 0; i < ds_menu.count; i++) {
        const ds_entry* e = &ds_menu.all[i];
        if (e->around != around) continue;
        l.rows[l.count++] = (int)i;
        wide = fmax(wide, e->wide);
        keys = fmax(keys, e->keys_wide);
        has_arrows |= e->kind == IT_MENU;
        l.has_marks |= (e->checked && !ds_menu_is_select) || e->icon >= 0;
    }
    l.h = l.seen = ds_row_top(&l, l.count) + MENU_PAD;
    l.w = ceil(2 * (MENU_PAD + MENU_IN) + wide + (keys > 0 ? keys + 36 : 0) + (l.has_marks || ds_menu_is_select ? MENU_MARK : 0) + (has_arrows && !(keys > 0) ? 24 : 0));
    if (ds_menu_is_select && !ds_level_count) l.w = fmax(l.w, w);
    l.w = fmax(l.w, 120);
    if (!l.count) { free(l.rows); return false; }
    int i = ds_level_count++;
    ds_levels[i] = l;
    ds_own()->panels[PN_MENU + i] = (ds_panel){ .w = l.w + 2 * MENU_EDGE, .h = l.h + 2 * MENU_EDGE };
    ds_place_level(i, is_beside ? x + w : x, is_beside ? y : y + h);
    if (!ds->pop || !ds->pop(i, x, y, w, h, is_beside)) { ds_close_levels(i); return false; }
    return true;
}
/* The system gives less room than was wanted. */
static void ds_fit_level(int i, double h) {
    ds_levels[i].seen = fmin(h, ds_levels[i].h);
    ds_own()->panels[PN_MENU + i].h = ds_levels[i].seen + 2 * MENU_EDGE;
}
static void ds_open_inner(int level) {
    ds_level* l = &ds_levels[level];
    ds_entry* e = ds_lit(l);
    if (ds_level_count > level + 1 && ds_levels[level + 1].around == l->rows[l->hover < 0 ? 0 : l->hover] && e) return;
    ds_close_levels(level + 1);
    if (!e || e->kind != IT_MENU || e->disabled) return;
    ds_open_level(l->rows[l->hover], 0, ds_row_top(l, l->hover) - l->from - MENU_PAD, l->w, ds_row_height(e), true);
}
static void ds_open_inner_now(void* of) {
    (void)of;
    pthread_mutex_lock(&ds_lock);
    if (kw_on == ds_menu_of && ds_next_level < ds_level_count) ds_open_inner(ds_next_level);
    pthread_mutex_unlock(&ds_lock);
}
static void ds_light(int level, int row) {
    ds_level* l = &ds_levels[level];
    if (row >= 0 && !ds_can_light(&ds_menu.all[l->rows[row]])) row = -1;
    if (row == l->hover) return;
    l->hover = row;
    if (row >= 0) {
        double top = ds_row_top(l, row), h = ds_row_height(ds_lit(l));
        l->from = fmin(l->from, top - MENU_PAD);
        l->from = fmax(l->from, top + h + MENU_PAD - l->seen);
    }
    ds_draw_soon(PN_MENU + level);
}
/* The next line that can be chosen, from the one that is lit on. */
static void ds_light_next(int level, int by) {
    ds_level* l = &ds_levels[level];
    int at = l->hover < 0 && by < 0 ? l->count : l->hover;
    for (int i = 0; i < l->count; i++) {
        at = (at + by + l->count) % l->count;
        if (ds_can_light(&ds_menu.all[l->rows[at]])) { ds_light(level, at); return; }
    }
}
/* Does what the line says. */
static void ds_choose_row(int level) {
    ds_entry* e = ds_lit(&ds_levels[level]);
    if (!e) return;
    if (e->kind == IT_MENU) { ds_open_inner(level); if (ds_level_count > level + 1) ds_light_next(level + 1, 1); return; }
    ds_choose(e, ds_bar_open >= 0);
    ds_close_menu();
}

/* ---- What is above what the program draws: a title bar where the desktop has none, and the menu bar. */
enum { TITLE_HIGH = 46, BAR_HIGH = 32, BUTTON = 34, BUTTONS_IN = 6 };

static bool ds_has_title(void) { return ds_own()->top.is_ours && kw_on->how.has_bar && !ds_own()->top.is_full; }
static bool ds_has_buttons(void) { return ds_own()->top.is_ours && !ds_own()->top.is_full; }
/* How much of the window is above what the program has. */
static double ds_above(void) { return (ds_has_title() ? TITLE_HIGH : 0) + (ds_has_bar() ? (ds_has_buttons() && !ds_has_title() ? BUTTON + 6 : BAR_HIGH) : 0); }
static double ds_buttons_wide(const char* s) { return *s ? (double)strlen(s) * BUTTON + BUTTONS_IN : 0; }
/* Where a button is, seen from the panel. */
static double ds_button_at(char c) {
    const char* l = strchr(ds_own()->left, c), *r = strchr(ds_own()->right, c);
    if (l && c) return BUTTONS_IN + (double)(l - ds_own()->left) * BUTTON;
    if (r && c) return ds_own()->panels[PN_TOP].w - ds_buttons_wide(ds_own()->right) + (double)(r - ds_own()->right) * BUTTON;
    return -1;
}
static void ds_place_level(int i, double x, double y) {
    ds_levels[i].x = i ? ds_levels[i - 1].x + x : x;
    ds_levels[i].y = i ? ds_levels[i - 1].y + y : y - ds_above();
}
static double ds_button_top(void) { return ds_has_title() ? (TITLE_HIGH - BUTTON) / 2.0 : 3; }
static void ds_press_button(int c) {
    if (c == 'x') ds_push((kw_event){ .kind = EV_CLOSE });
    else if (ds->act) ds->act(c == 'm' ? DO_MINIMIZE : DO_MAXIMIZE, 0);
}
static double ds_bar_top(void) { return ds_has_title() ? TITLE_HIGH : 0; }
static double ds_bar_left(void) { return 6 + (ds_has_buttons() && !ds_has_title() ? ds_buttons_wide(ds_own()->left) : 0); }
/* The menu of the bar at a place in the panel, or the box of one. */
static int64_t ds_bar_at(double x, double y) {
    if (!ds_has_bar() || y < ds_bar_top()) return -1;
    double at = ds_bar_left();
    for (size_t i = 0; i < ds_bar.count; i++) {
        if (ds_bar.all[i].around != -1) continue;
        if (x >= at && x < at + ds_bar.all[i].wide + 20) return (int64_t)i;
        at += ds_bar.all[i].wide + 20;
    }
    return -1;
}
static double ds_bar_x(int64_t menu) {
    double at = ds_bar_left();
    for (int64_t i = 0; i < menu; i++) if (ds_bar.all[i].around == -1) at += ds_bar.all[i].wide + 20;
    return at;
}

/* ---- A question that we ask ourselves. */
static const double ASK_WIDE = 340, ASK_PAD = 24, ASK_EDGE = 32;
static double ds_ask_high(const ds_ask* a) { return ASK_PAD + a->title_high + (a->text_high > 0 ? 10 + a->text_high : 0) + 24 + 40 + 18; }
/* The box of a button in its panel. */
static void ds_ask_button(const ds_ask* a, int which, double box[4]) {
    double wide = ASK_WIDE - 36;
    box[1] = ASK_EDGE + ds_ask_high(a) - 18 - 40;
    box[3] = 40;
    box[0] = ASK_EDGE + 18;
    box[2] = wide;
    if (!a->parts[3][0]) return;
    box[2] = (wide - 12) / 2;
    if (which == 2) box[0] += box[2] + 12;
}

/* ---- Where all of that is. */
static bool ds_has_blur;
static void ds_take_buttons(char* to, const char* from) {
    for (; *from; from++) if ((*from != 'x' || kw_on->how.can_close) && (*from != '+' || kw_on->how.can_resize)) *to++ = *from;
    *to = 0;
}
static void ds_arrange(void) {
    pthread_mutex_lock(&kw_lock);
    double w = kw_on->w, h = kw_on->h;
    pthread_mutex_unlock(&kw_lock);
    ds_panel was[PN_MENU];
    memcpy(was, ds_own()->panels, sizeof was);
    ds_colors c = ds_palette();
    ds_take_buttons(ds_own()->left, ds_set.left);
    ds_take_buttons(ds_own()->right, ds_set.right);
    ds_own()->top.wide = w;
    double above = ds_above();
    ds_panel* top = &ds_own()->panels[PN_TOP];
    top->is_shown = above > 0 || ds_has_buttons();
    top->w = w;
    top->x = 0;
    top->y = -above;
    top->h = above;
    if (!(above > 0) && ds_has_buttons()) {
        /* Nothing but the buttons, over what the program draws. If they are on both sides, all is one piece. */
        top->y = 0;
        top->h = BUTTON + 6;
        if (!ds_own()->left[0]) { top->w = ds_buttons_wide(ds_own()->right); top->x = w - top->w; }
        else if (!ds_own()->right[0]) top->w = ds_buttons_wide(ds_own()->left) + BUTTONS_IN;
    }
    if (top->w != was[PN_TOP].w || top->h != was[PN_TOP].h || !was[PN_TOP].is_shown) top->is_new = top->is_shown;
    /* Without a blur one sees no more through a window than what does not disturb the text on it. */
    ds_own()->panels[PN_BACK].is_shown = kw_on->how.glass != 0;
    ds_own()->panels[PN_BACK].color = (c.window & ~(int64_t)255) | (ds_own()->is_solid ? 0xff : ds_has_blur ? (kw_on->how.glass == 2 ? 0x59 : 0xa6) : kw_on->how.glass == 2 ? 0xd9 : 0xf2);
    ds_own()->panels[PN_SHADOW].is_shown = ds_own()->top.is_ours && !ds_own()->top.is_full && !ds_own()->top.is_large && !ds_own()->has_no_shadow;
    ds_own()->panels[PN_VEIL].is_shown = ds_own()->panels[PN_ASK].is_shown = ds_own()->asked != NULL;
    ds_own()->panels[PN_VEIL].color = c.veil;
    for (int i = 0; i < 2; i++) { ds_panel* p = &ds_own()->panels[i ? PN_VEIL : PN_BACK]; p->x = p->y = 0; p->w = w; p->h = h; }
    if (ds_own()->asked) {
        ds_panel* p = &ds_own()->panels[PN_ASK];
        p->w = ASK_WIDE + 2 * ASK_EDGE;
        p->h = ds_ask_high(ds_own()->asked) + 2 * ASK_EDGE;
        p->x = floor((w - p->w) / 2);
        p->y = floor((h - p->h) / 2);
    }
    for (int i = 0; i < PN_MENU; i++) if (ds_own()->panels[i].color != was[i].color || (ds_own()->panels[i].is_shown && !was[i].is_shown)) ds_own()->panels[i].is_new = true;
    if (ds->layout) ds->layout();
}
/* Something of the above is another one now. The size of what the program has stays, unless the system says so. */
static void ds_changed(void) {
    ds_arrange();
    at_panels_are_new();
    for (int i = 0; i < PN_MENU; i++) if (ds_own()->panels[i].is_shown && ds_own()->panels[i].is_new) ds_draw_soon(i);
    /* What went is still in the last frame. */
    if (ds->is_in_frame) ds_again();
}
/* The desktop has other colors or buttons. */
static void ds_new_look(void* of) {
    (void)of;
    pthread_mutex_lock(&ds_lock);
    if (ds_is_open) {
        kw_win* was = kw_on;
        for (size_t k = 0; k < ds_all_count; k++) {
            kw_on = ds_all[k]->of;
            for (int i = 0; i < PANELS; i++) if (ds_own()->panels[i].is_shown) ds_own()->panels[i].is_new = true;
            ds_changed();
        }
        kw_on = was;
        /* One is enough for all. */
        kw_push((kw_event){ .kind = EV_LOOK });
    }
    pthread_mutex_unlock(&ds_lock);
}

/* ---- How it looks. Only for the program, with `ds_lock`. */
static void ds_draw_button(char c, double x, double y, const ds_colors* p) {
    double mx = x + BUTTON / 2.0, my = y + BUTTON / 2.0;
    double lit = ds_own()->top.pressed == c && ds_own()->top.hover == c ? 0.3 : ds_own()->top.hover == c ? 0.15 : 0.1;
    int64_t color = ds_faded(p->text, ds_own()->top.is_active ? 1 : 0.5);
    ds_box(mx - 12, my - 12, 24, 24, 12, ds_faded(p->text, lit));
    if (c == 'x') { ds_line(mx - 4, my - 4, mx + 4, my + 4, 1.6, color); ds_line(mx + 4, my - 4, mx - 4, my + 4, 1.6, color); }
    if (c == 'm') ds_line(mx - 4, my + 4, mx + 4, my + 4, 1.6, color);
    if (c == '+') {
        double r = ds_own()->top.is_large ? 3 : 4;
        ds_round(1);
        for (int i = 0; i < 4; i++) kw_border(i, IN64(1.5), color);
        kw_fill(IN64(mx - r - 0.5), IN64(my - r - 0.5), IN64(2 * r + 1), IN64(2 * r + 1), 0, 0);
    }
}
static void ds_draw_top(void) {
    ds_colors c = ds_palette();
    double w = ds_own()->panels[PN_TOP].w, h = ds_own()->panels[PN_TOP].h;
    bool has_title = ds_has_title(), is_strip = ds_above() > 0;
    int64_t text = ds_faded(c.text, ds_own()->top.is_active ? 1 : 0.5);
    if (is_strip) {
        double r = ds_own()->top.is_ours && !ds_own()->top.is_large && !ds_own()->top.is_full ? 12 : 0;
        kw_radius(IN64(r), IN64(r), 0, 0);
        kw_fill(0, 0, IN64(w), IN64(h), ds_own()->top.is_active ? c.bar : c.window, 0);
        ds_box(0, h - 1, w, 1, 0, c.bar_line);
    }
    if (has_title) {
        /* In the middle of the window, unless the buttons are in the way. */
        double left = ds_buttons_wide(ds_own()->left) + 12, right = ds_buttons_wide(ds_own()->right) + 12, side = fmax(left, right);
        ds_font(DS_FONT, 700);
        if (w - 2 * side >= ds_wide(ds_own()->title)) left = right = side;
        if (w > left + right) ds_say(ds_own()->title, left, 0, w - left - right, TITLE_HIGH, text, 2);
    }
    if (ds_has_buttons()) {
        double y = ds_button_top();
        for (const char* s = ds_own()->left; *s; s++) ds_draw_button(*s, ds_button_at(*s), y, &c);
        for (const char* s = ds_own()->right; *s; s++) ds_draw_button(*s, ds_button_at(*s), y, &c);
    }
    if (!ds_has_bar()) return;
    double top = ds_bar_top(), high = h - top, x = ds_bar_left();
    ds_font(DS_FONT, 400);
    for (size_t i = 0; i < ds_bar.count; i++) {
        const ds_entry* e = &ds_bar.all[i];
        if (e->around != -1) continue;
        double wide = e->wide + 20;
        bool is_open = ds_bar_open == (int64_t)i;
        if (is_open || ds_bar_hover == (int64_t)i) ds_box(x, top + (high - 26) / 2, wide, 26, 6, ds_faded(c.text, is_open ? 0.16 : 0.08));
        ds_say(e->title, x + 10, top, e->wide + 1, high, text, 1);
        x += wide;
    }
}
static void ds_draw_mark(double x, double y, int64_t color) { ds_line(x - 5, y, x - 1.5, y + 3.5, 1.8, color); ds_line(x - 1.5, y + 3.5, x + 5, y - 4, 1.8, color); }
static void ds_draw_menu(int level) {
    ds_colors c = ds_palette();
    const ds_level* l = &ds_levels[level];
    double x = MENU_EDGE, w = l->w, h = l->seen;
    ds_drop(x, x, w, h, 12, 1, 5, 1, 0x00000617);
    ds_drop(x, x, w, h, 12, 2, 14, 3, 0x0000060d);
    ds_round(12);
    kw_ring(IN64(x), IN64(x), IN64(w), IN64(h), 64, 0, 0x0000061a);
    ds_box(x, x, w, h, 12, c.menu);
    ds_round(12);
    kw_clip_to(IN64(x), IN64(x), IN64(w), IN64(h));
    double y = x + MENU_PAD - l->from, in = x + MENU_PAD;
    char keys[64];
    for (int i = 0; i < l->count; i++) {
        const ds_entry* e = &ds_menu.all[l->rows[i]];
        double high = ds_row_height(e), left = in + MENU_IN, right = x + w - MENU_PAD - MENU_IN;
        if (e->kind == IT_SEPARATOR) { ds_box(in, y + 6, w - 2 * MENU_PAD, 1, 0, ds_faded(c.text, 0.15)); y += high; continue; }
        int64_t color = ds_faded(c.text, ds_is_off(e) ? 0.45 : 1);
        bool is_open = level + 1 < ds_level_count && ds_levels[level + 1].around == l->rows[i];
        if (i == l->hover || is_open) ds_box(in, y, w - 2 * MENU_PAD, high, 6, ds_faded(c.text, 0.1));
        if (e->checked) ds_draw_mark(ds_menu_is_select ? right - 6 : left + 6, y + high / 2, color);
        else if (e->icon >= 0) kw_icon(e->icon, IN64(left - 2), IN64(y + high / 2 - 8), IN64(16), IN64(16), color);
        if (l->has_marks) left += MENU_MARK;
        ds_font(ds_menu_size, 400);
        ds_say(e->title, left, y, e->wide + 1, high, color, 1);
        ds_keys_of(e, keys);
        if (keys[0]) ds_say(keys, right - e->keys_wide - 1, y, e->keys_wide + 1, high, ds_faded(color, 0.55), 3);
        if (e->kind == IT_MENU) { double m = y + high / 2; ds_line(right - 4, m - 4, right, m, 1.6, color); ds_line(right, m, right - 4, m + 4, 1.6, color); }
        y += high;
    }
    kw_unclip();
}
static void ds_draw_ask(void) {
    ds_colors c = ds_palette();
    const ds_ask* a = ds_own()->asked;
    double x = ASK_EDGE, w = ASK_WIDE, h = ds_ask_high(a), y = x + ASK_PAD;
    ds_drop(x, x, w, h, 15, 4, 24, 2, 0x00000638);
    ds_box(x, x, w, h, 15, c.dialog);
    kw_with_font(IN64(18), 700, 0, 0, 0, 2);
    kw_text(a->parts[0], (int64_t)strlen(a->parts[0]), IN64(x + ASK_PAD), IN64(y), IN64(w - 2 * ASK_PAD), IN64(25), c.text, 2, 0, 0, false);
    y += a->title_high + 10;
    kw_with_font(IN64(DS_FONT), 400, 0, 0, 0, 2);
    if (a->text_high > 0) kw_text(a->parts[1], (int64_t)strlen(a->parts[1]), IN64(x + ASK_PAD), IN64(y), IN64(w - 2 * ASK_PAD), IN64(21), c.text, 2, 0, 0, false);
    ds_font(DS_FONT, 700);
    for (int i = 1; i <= 2; i++) {
        double b[4];
        const char* s = a->parts[i == 2 ? 2 : 3];
        if (!*s && i == 1) continue;
        ds_ask_button(a, i, b);
        double lit = a->hover == i ? (a->pressed == i ? 0.3 : 0.15) : 0;
        ds_box(b[0], b[1], b[2], b[3], 9, i == 2 ? c.accent : ds_faded(c.text, 0.1));
        if (lit > 0) ds_box(b[0], b[1], b[2], b[3], 9, ds_faded(i == 2 ? 0xffffffff : c.text, lit * 0.7));
        if (a->is_yes == (i == 2)) { ds_round(9); kw_ring(IN64(b[0]), IN64(b[1]), IN64(b[2]), IN64(b[3]), 128, 64, ds_faded(c.accent, 0.5)); }
        ds_say(s, b[0] + 8, b[1], b[2] - 16, b[3], i == 2 ? 0xffffffff : c.text, 2);
    }
}
/* The shadow of the window as nine pieces have it: corners of SHADOW_CORNER, of which SHADOW_EDGE is outside, and
   what is the same all along an edge between them. */
enum { SHADOW_EDGE = 40, SHADOW_CORNER = 80, SHADOW_BETWEEN = 16, SHADOW_ALL = 2 * SHADOW_CORNER + SHADOW_BETWEEN };
static void ds_draw_shadow(void) {
    double x = SHADOW_EDGE, w = SHADOW_ALL - 2 * x;
    double r = ds_above() > 0 ? 12 : 0;
    bool is_active = ds_own()->top.is_active;
    const double how[2][3] = { { 2, is_active ? 8 : 6, 2 }, { 4, 22, is_active ? 4 : 1 } };
    for (int i = 0; i < 2; i++) {
        kw_radius(IN64(r), IN64(r), 0, 0);
        kw_shadow(IN64(x), IN64(x), IN64(w), IN64(w), 0, IN64(how[i][0]), IN64(how[i][1]), IN64(how[i][2]), is_active ? 0x00000624 : 0x00000614, false);
    }
    kw_radius(IN64(r), IN64(r), 0, 0);
    kw_ring(IN64(x), IN64(x), IN64(w), IN64(w), 64, 0, 0x0000061f);
}
static void ds_draw_one(void* of) {
    int i = *(int*)of;
    if (ds_own()->panels[i].color) kw_fill(0, 0, 64 * 4096, 64 * 4096, ds_own()->panels[i].color, 0);
    else if (i == PN_TOP) ds_draw_top();
    else if (i == PN_ASK) ds_draw_ask();
    else if (i == PN_SHADOW) ds_draw_shadow();
    else ds_draw_menu(i - PN_MENU);
}
/* Draws what is new, for this many pixels in a point. */
static void ds_draw(double scale) {
    for (int i = 0; i < PANELS; i++) {
        ds_panel* p = &ds_own()->panels[i];
        if (ds_is_in_frame(i)) p->is_new = false;
        if (!p->is_new || !p->is_shown || !ds->pixels) continue;
        int w = p->color ? 1 : (int)llround((i == PN_SHADOW ? SHADOW_ALL : p->w) * scale), h = p->color ? 1 : (int)llround((i == PN_SHADOW ? SHADOW_ALL : p->h) * scale);
        if (w < 1 || h < 1) continue;
        size_t each;
        uint8_t* to = ds->pixels(i, w, h, &each);
        if (!to) continue;
        kw_draw_into(w, h, scale, ds_draw_one, &i, to, each);
        p->is_new = false;
        ds->put(i);
    }
}

static void ds_draw_in_frame(int i) {
    const ds_panel* p = &ds_own()->panels[i];
    if (!p->is_shown || !ds_is_in_frame(i)) return;
    if (p->color) { ds_box(p->x, p->y, p->w, p->h, 0, p->color); return; }
    /* A layer is drawn only when something in it is new. Its pixels are those of the screen. */
    kw_matrix(3, round(p->x * kw_px) / kw_px);
    kw_matrix(7, round(p->y * kw_px) / kw_px);
    kw_layer_begin(1, 1);
    ds_draw_one(&i);
    kw_layer_end();
}

/* ---- What events.c and draw.c call. */
static void sys_under(void) {
    if (!ds->is_in_frame) return;
    pthread_mutex_lock(&ds_lock);
    ds_draw_in_frame(PN_BACK);
    pthread_mutex_unlock(&ds_lock);
}
static void sys_over(void) {
    if (!ds->is_in_frame) return;
    kw_fade(1);
    pthread_mutex_lock(&ds_lock);
    ds_draw_in_frame(PN_TOP);
    ds_draw_in_frame(PN_VEIL);
    ds_draw_in_frame(PN_ASK);
    pthread_mutex_unlock(&ds_lock);
}
static void sys_own(kw_event* e) {
    if (e->kind != OWN_DRAW) return;
    pthread_mutex_lock(&kw_lock);
    kw_win* was = kw_on, *w = kw_win_of(e->window);
    pthread_mutex_unlock(&kw_lock);
    if (!w) return;
    kw_on = w;
    pthread_mutex_lock(&ds_lock);
    ds_draw(kw_scale_now());
    pthread_mutex_unlock(&ds_lock);
    kw_on = was;
}
static void sys_frame(double w, double h, double scale, int64_t size_number) {
    (void)w; (void)h;
    if (!ds->frame) return;
    ds->frame(size_number);
    pthread_mutex_lock(&ds_lock);
    ds_draw(scale);
    pthread_mutex_unlock(&ds_lock);
}
/* What is said between these two goes to the screen at once, so nobody else may say something: `ds_lock` is held. */
static void sys_shows(int64_t size_number) { if (ds->shows) { pthread_mutex_lock(&ds_lock); ds->shows(size_number); } }
static void sys_shown(void) { if (ds->shown) { ds->shown(); pthread_mutex_unlock(&ds_lock); } }

/* ---- Menus: what the program calls. */
typedef struct { ds_entries all; bool has_some; sem_t is_done; } ds_new_bar;
static void ds_take_bar(void* of) {
    ds_new_bar* n = of;
    pthread_mutex_lock(&ds_lock);
    /* What is open has a copy, but its place in the bar may be another one now. */
    ds_entries old = ds_bar;
    ds_bar = n->all;
    if (ds_bar_open >= (int64_t)ds_bar.count || (ds_bar_open >= 0 && strcmp(old.all[ds_bar_open].title, ds_bar.all[ds_bar_open].title))) ds_close_menu();
    ds_bar_has_some = n->has_some;
    ds_forget(&old);
    ds_own()->panels[PN_TOP].is_new = true;
    if (ds->resize) ds->resize(0, 0);
    ds_changed();
    pthread_mutex_unlock(&ds_lock);
    sem_post(&n->is_done);
}
/* It waits, so that the frame that comes next, which can be the first one, knows of the bar. */
void kw_bar(void) {
    ds_new_bar n = { .all = ds_whole_bar(&ds_next_entries), .has_some = ds_next_entries.count > 0 };
    ds_measure(&n.all, DS_FONT);
    ds_forget(&ds_next_entries);
    sem_init(&n.is_done, 0, 0);
    ds_do(ds_take_bar, &n);
    while (sem_wait(&n.is_done)) {}
    sem_destroy(&n.is_done);
}

typedef struct { ds_entries all; int64_t checked; double x, y, w, size; bool is_select; } ds_popped;
static void ds_say_entry(const ds_entry* e) {
    printf("%s%s%s", e->title, e->checked ? " (checked)" : "", e->disabled ? " (disabled)" : "");
    if (e->icon >= 0) printf(" (icon %d)", (int)e->icon);
}
static void ds_say_entries(const ds_entries* m) {
    for (size_t i = 0; i < m->count; i++) {
        const ds_entry* e = &m->all[i];
        for (int64_t a = e->around; a >= -1; a = a < 0 ? -2 : m->all[a].around) printf("  ");
        if (e->kind == IT_SEPARATOR) printf("---\n");
        else { ds_say_entry(e); printf("\n"); }
    }
}
static void ds_pop_now(void* of) {
    ds_popped* p = of;
    pthread_mutex_lock(&ds_lock);
    ds_close_menu();
    ds_menu = p->all;
    ds_menu_of = kw_on;
    ds_has_menu = true;
    ds_menu_size = p->size;
    ds_menu_is_select = p->is_select;
    ds_menu_x = p->x;
    ds_menu_y = p->y;
    ds_opened_at = kw_real_clock();
    if (ds_is_play || !ds->pop) {
        if (ds_is_play) { printf("opens\n"); ds_say_entries(&ds_menu); }
    } else {
        double x = p->x, y = p->y;
        ds_level l = { .rows = NULL };
        if (p->is_select) {
            /* The line that is checked lies over the text that shows it. All of them are lines of the only level. */
            int row = p->checked >= 0 ? (int)p->checked : 0;
            int* rows = calloc(ds_menu.count + 1, sizeof *rows);
            if (!rows) abort();
            for (size_t i = 0; i < ds_menu.count; i++) if (ds_menu.all[i].around == -1) { if ((int)i == row) row = l.count; rows[l.count++] = (int)i; }
            l.rows = rows;
            if (l.count) y -= ds_row_top(&l, row) + ds_row_height(&ds_menu.all[l.rows[row]]) / 2;
            x -= MENU_PAD + MENU_IN;
            for (int i = 0; i < l.count; i++) if (ds_menu.all[l.rows[i]].icon >= 0) { x -= MENU_MARK; break; }
            free(rows);
            if (ds_open_level(-1, x, y, p->w, 0, false) && p->checked >= 0) ds_light(0, row);
        } else ds_open_level(-1, x, y, 0, 0, false);
        if (!ds_level_count) ds_close_menu();
    }
    pthread_mutex_unlock(&ds_lock);
    free(p);
}
/* Opens a menu with these lines at `x` and `y`. Of a dropdown that is the text that shows the line `checked`, in letters of
   `size`, and the middle of its height. */
void kw_pop(int64_t checked, int64_t x, int64_t y, int64_t w, int64_t size, bool is_select) {
    ds_popped* p = calloc(1, sizeof *p);
    if (!p) abort();
    *p = (ds_popped){ ds_next_entries, checked, (double)x / 64, (double)y / 64, (double)w / 64, is_select ? fmin(fmax((double)size / 64, 11), 24) : DS_FONT, is_select };
    ds_next_entries = (ds_entries){ 0 };
    ds_measure(&p->all, p->size);
    ds_do(ds_pop_now, p);
}

/* Opens a menu of the bar, below its title. */
static void ds_open_bar(int64_t menu, bool lights_first) {
    ds_close_menu();
    ds_menu_of = kw_on;
    ds_menu.count = 0;
    for (size_t i = 0; i < ds_bar.count; i++) ds_add_entry(&ds_menu, ds_bar.all[i], ds_bar.all[i].title, strlen(ds_bar.all[i].title));
    ds_has_menu = true;
    ds_menu_size = DS_FONT;
    ds_menu_is_select = false;
    ds_opened_at = kw_real_clock();
    ds_bar_open = menu;
    ds_draw_soon(PN_TOP);
    const ds_panel* p = &ds_own()->panels[PN_TOP];
    if (!ds_open_level(menu, p->x + ds_bar_x(menu), p->y + ds_bar_top() + 2, ds_bar.all[menu].wide + 20, p->h - ds_bar_top() - 2, false)) { ds_close_menu(); return; }
    if (lights_first) ds_light_next(0, 1);
}
/* The menu beside this one. */
static void ds_open_beside(int by, bool lights_first) {
    int64_t n = (int64_t)ds_bar.count, at = ds_bar_open;
    do at = (at + by + n) % n; while (ds_bar.all[at].around != -1);
    ds_open_bar(at, lights_first);
}

/* ---- Keys. */
/* The first sign of a text in small letters, which is enough to find a line. */
static bool ds_begins_with(const char* title, const char* sign) {
    size_t n = strlen(sign);
    if (n == 1) return (title[0] | 32) == (sign[0] | 32);
    return n && !strncmp(title, sign, n);
}
static void ds_menu_key(int64_t code, int64_t mods, const char* text) {
    int level = ds_level_count - 1;
    if (level < 0) return;
    ds_level* l = &ds_levels[level];
    ds_entry* e = ds_lit(l);
    if (code == 2 || code == 110) { if (level > 0 && code == 2) { ds_close_levels(level); ds_draw_soon(PN_MENU + level - 1); } else ds_close_menu(); return; }
    if (code == 6 || (code == 3 && mods & 1)) { ds_light_next(level, -1); return; }
    if (code == 7 || code == 3) { ds_light_next(level, 1); return; }
    if (code == 10 || code == 11) { l->hover = -1; ds_light_next(level, code == 10 ? 1 : -1); return; }
    if (code == 9 && e && e->kind == IT_MENU) { ds_choose_row(level); return; }
    if (code == 8 && level > 0) { ds_close_levels(level); ds_draw_soon(PN_MENU + level - 1); return; }
    if ((code == 8 || code == 9) && ds_bar_open >= 0) { ds_open_beside(code == 8 ? -1 : 1, true); return; }
    if (code == 1 || (!code && !strcmp(text, " "))) { ds_choose_row(level); return; }
    if (code || !text[0] || mods & ~(int64_t)1) return;
    for (int i = 1; i <= l->count; i++) {
        int row = (l->hover + i + l->count) % l->count;
        const ds_entry* o = &ds_menu.all[l->rows[row]];
        if (ds_can_light(o) && ds_begins_with(o->title, text)) { ds_light(level, row); return; }
    }
}
/* The questions that wait for an answer. Each has one, also when its window goes. */
typedef struct { int64_t number, window; pid_t child; } ds_question;       /* `child` is a program that asks it, or 0 */
static pthread_mutex_t ds_question_lock = PTHREAD_MUTEX_INITIALIZER;
static ds_question* ds_questions;
static size_t ds_question_count, ds_question_room;
/* With `ds_question_lock`. */
static ds_question* ds_question_of(int64_t number) {
    for (size_t i = 0; i < ds_question_count; i++) if (ds_questions[i].number == number) return &ds_questions[i];
    return NULL;
}
/* From any thread. */
static void ds_answer(int64_t number, bool is_yes, const char* text) {
    pthread_mutex_lock(&ds_question_lock);
    ds_question* q = ds_question_of(number);
    int64_t window = q ? q->window : 0;
    if (q) *q = ds_questions[--ds_question_count];
    pthread_mutex_unlock(&ds_question_lock);
    if (q) kw_push((kw_event){ .kind = EV_ANSWER, .window = window, .key = number, .mods = is_yes, .text = strdup(text) });
}
static void ds_free_ask(ds_ask* a) { for (int i = 0; i < 4; i++) free(a->parts[i]); free(a->path); free(a); }
static void ds_answer_ask(bool is_yes) {
    ds_ask* a = ds_own()->asked;
    ds_own()->asked = a->next;
    ds_answer(a->number, is_yes, "");
    ds_free_ask(a);
    if (ds_own()->asked) ds_own()->panels[PN_ASK].is_new = true;
    ds_changed();
}
static void ds_ask_key(int64_t code, const char* text) {
    ds_ask* a = ds_own()->asked;
    if (code == 2) { ds_answer_ask(false); return; }
    if (code == 1 || (!code && !strcmp(text, " "))) { ds_answer_ask(a->is_yes); return; }
    if ((code == 3 || code == 8 || code == 9) && a->parts[3][0]) { a->is_yes = !a->is_yes; ds_draw_soon(PN_ASK); }
}
/* A key that went down: `code` as `KeyCode` in std/ui.snru has it, or 0 and the sign that it writes. */
static void ds_key(int64_t code, int64_t mods, const char* text) {
    pthread_mutex_lock(&kw_lock);
    bool is_typing = kw_on->can_do & 8;
    pthread_mutex_unlock(&kw_lock);
    pthread_mutex_lock(&ds_lock);
    bool is_taken = true;
    if (ds_level_count) { kw_win* was = kw_on; kw_on = ds_menu_of; ds_menu_key(code, mods, text); kw_on = was; }
    else if (ds_own()->asked) ds_ask_key(code, text);
    else {
        is_taken = false;
        /* Those with Control or Alt and those that are no sign find their item in std/ui/menu.snru. A sign alone is a text there. */
        int64_t key = !code && text[0] && !text[1] ? 1000 + (text[0] >= 'A' && text[0] <= 'Z' ? text[0] + 32 : text[0]) : 0;
        for (size_t i = 0; !is_typing && key && !(mods & ~(int64_t)1) && i < ds_bar.count && !is_taken; i++) {
            const ds_entry* e = &ds_bar.all[i];
            if (e->key == key && (e->held == mods || !e->held) && !e->own && !e->disabled) { ds_choose(e, true); is_taken = true; }
        }
        if (code == 110 && !mods && ds_has_bar() && ds->pop && !ds_is_play) {
            for (size_t i = 0; i < ds_bar.count; i++) is_taken |= ds_bar.all[i].key == 110 && !ds_bar.all[i].held;
            if (is_taken) is_taken = false; else { ds_open_bar(0, true); is_taken = true; }
        }
    }
    pthread_mutex_unlock(&ds_lock);
    if (is_taken) return;
    if (!code && !(mods & (2 | 4 | 8))) { if (text[0]) ds_push((kw_event){ .kind = EV_TEXT, .text = strdup(text) }); return; }
    ds_push((kw_event){ .kind = EV_KEY, .key = code, .mods = mods, .text = strdup(code ? "" : text) });
}
/* Alt went down and up again with nothing in between. */
static void ds_alt(void) {
    pthread_mutex_lock(&ds_lock);
    if (ds_level_count && ds_bar_open >= 0) ds_close_menu();
    else if (ds_has_bar() && !ds_level_count && !ds_own()->asked) ds_open_bar(0, true);
    pthread_mutex_unlock(&ds_lock);
}

/* ---- The pointer on what we draw. `x` and `y` are in the panel. All with `ds_lock`. */
enum { PT_MOVE, PT_DOWN, PT_UP, PT_LEAVE };
static void ds_menu_pointer(int level, int what, double x, double y) {
    ds_level* l = &ds_levels[level];
    if (level >= ds_level_count) return;
    int row = what == PT_LEAVE ? -1 : ds_row_at(l, x - MENU_EDGE, y - MENU_EDGE);
    static bool is_down;
    if (what == PT_LEAVE) {
        /* On the way to the menu beside it, its line stays lit. */
        if (level + 1 == ds_level_count) ds_light(level, -1);
        return;
    }
    if (what == PT_MOVE) {
        int before = l->hover;
        ds_light(level, row);
        if (l->hover != before || (level + 1 < ds_level_count && l->hover >= 0 && ds_levels[level + 1].around != l->rows[l->hover])) { ds_next_level = level; ds_after(0.15, ds_open_inner_now, NULL); }
        return;
    }
    if (what == PT_DOWN) { is_down = true; return; }
    /* The button that opened the menu can choose in it, if it was down for a while. */
    bool counts = is_down || kw_real_clock() - ds_opened_at > 0.3;
    is_down = false;
    ds_light(level, row);
    if (counts && l->hover >= 0) ds_choose_row(level);
}
static void ds_menu_scroll(int level, double by) {
    ds_level* l = &ds_levels[level];
    if (level >= ds_level_count || l->seen >= l->h) return;
    l->from = fmin(fmax(l->from + by, 0), l->h - l->seen);
    ds_draw_soon(PN_MENU + level);
}
static void ds_ask_pointer(int what, double x, double y) {
    ds_ask* a = ds_own()->asked;
    if (!a) return;
    int on = 0;
    for (int i = 1; i <= 2 && what != PT_LEAVE; i++) {
        double b[4];
        ds_ask_button(a, i, b);
        if ((i == 2 || a->parts[3][0]) && x >= b[0] && x < b[0] + b[2] && y >= b[1] && y < b[1] + b[3]) on = i;
    }
    if (what == PT_UP && on && a->pressed == on) { ds_answer_ask(on == 2); return; }
    int pressed = what == PT_DOWN ? on : what == PT_UP ? 0 : a->pressed;
    if (on != a->hover || pressed != a->pressed) { a->hover = on; a->pressed = pressed; ds_draw_soon(PN_ASK); }
}
/* `button` is 0 for the left one and 1 for the right one. */
static void ds_top_pointer(int what, double x, double y, int button, int clicks) {
    int on = 0;
    int64_t menu = -1;
    if (what != PT_LEAVE) {
        double by = ds_button_top();
        for (const char* s = "xm+"; *s && ds_has_buttons(); s++) {
            double bx = ds_button_at(*s);
            if (bx >= 0 && x >= bx && x < bx + BUTTON && y >= by && y < by + BUTTON) on = *s;
        }
        if (!on) menu = ds_bar_at(x, y);
    }
    if (on != ds_own()->top.hover) { ds_own()->top.hover = on; ds_draw_soon(PN_TOP); }
    if (menu != ds_bar_hover && (what == PT_LEAVE || what == PT_MOVE)) {
        ds_bar_hover = menu;
        ds_draw_soon(PN_TOP);
        if (menu >= 0 && ds_bar_open >= 0 && ds_bar_open != menu) { ds_open_bar(menu, false); ds_bar_hover = menu; }
    }
    if (what == PT_DOWN) {
        if (button == 0 && on) { ds_own()->top.pressed = on; ds_draw_soon(PN_TOP); return; }
        if (button == 0 && menu >= 0) { if (ds_bar_open == menu) ds_close_menu(); else ds_open_bar(menu, false); return; }
        if (menu >= 0 || !ds_own()->top.is_ours || on || !ds->act) return;
        if (button == 1) ds->act(DO_WINDOW_MENU, 0);
        else if (button == 0 && clicks == 2) { if (kw_on->how.can_resize) ds->act(DO_MAXIMIZE, 0); }
        else if (button == 0) ds->act(DO_MOVE, 0);
        return;
    }
    if (what == PT_UP && button == 0 && ds_own()->top.pressed) {
        int was = ds_own()->top.pressed;
        ds_own()->top.pressed = 0;
        ds_draw_soon(PN_TOP);
        if (was == on) ds_press_button(on);
    }
}
static void ds_pointer(int panel, int what, double x, double y, int button, int clicks) {
    if (panel >= PN_MENU) { if (button <= 1) ds_menu_pointer(panel - PN_MENU, what, x, y); return; }
    /* What is pressed beside a menu closes it, and does nothing else. The bar opens another one. */
    if (what == PT_DOWN && ds_level_count && !(panel == PN_TOP && ds_bar_at(x, y) >= 0)) { ds_close_menu(); return; }
    if (panel == PN_TOP) ds_top_pointer(what, x, y, button, clicks);
    if (panel == PN_ASK && button == 0) ds_ask_pointer(what, x, y);
}
/* How often the same place was pressed in a row. */
static int ds_clicks(int surface, double x, double y, int button) {
    static struct { double at, x, y; int64_t window; int surface, button, count; } last;
    double now = kw_real_clock();
    bool goes_on = now - last.at < ds_set.double_click && fabs(x - last.x) <= 4 && fabs(y - last.y) <= 4 && last.window == kw_on->number && last.surface == surface && last.button == button;
    last.count = goes_on ? last.count + 1 : 1;
    last.at = now;
    last.x = x;
    last.y = y;
    last.window = kw_on->number;
    last.surface = surface;
    last.button = button;
    return last.count;
}

/* ---- What two fingers scroll goes on for a while when they leave, slower and slower, as in GTK. */
static struct { double vx, vy, x, y, at; } ds_glide;
static struct { double at, dx, dy; } ds_scrolls[16];
static int ds_scroll_count;
static double ds_left_over[2];
/* `dx` and `dy` are points. Less than 1/64 of them waits for the next time. */
static void ds_scroll(double x, double y, double dx, double dy) {
    ds_left_over[0] += dx * 64;
    ds_left_over[1] += dy * 64;
    int64_t h = (int64_t)ds_left_over[0], v = (int64_t)ds_left_over[1];
    ds_left_over[0] -= (double)h;
    ds_left_over[1] -= (double)v;
    if (h || v) ds_push((kw_event){ .kind = EV_SCROLL, .x = x, .y = y, .key = h, .mods = v });
}
static void ds_glide_on(void* of) {
    (void)of;
    double now = kw_real_clock(), t = now - ds_glide.at, less = exp(-4 * t);
    ds_glide.at = now;
    ds_scroll(ds_glide.x, ds_glide.y, ds_glide.vx * (1 - less) / 4, ds_glide.vy * (1 - less) / 4);
    ds_glide.vx *= less;
    ds_glide.vy *= less;
    if (hypot(ds_glide.vx, ds_glide.vy) > 12) ds_after(1.0 / 120, ds_glide_on, NULL);
}
static void ds_glide_stop(void) { ds_stop_all(ds_glide_on); ds_scroll_count = 0; }
static void ds_note_scroll(double dx, double dy) {
    ds_stop_all(ds_glide_on);
    if (ds_scroll_count == 16) memmove(ds_scrolls, ds_scrolls + 1, --ds_scroll_count * sizeof *ds_scrolls);
    ds_scrolls[ds_scroll_count].at = kw_real_clock();
    ds_scrolls[ds_scroll_count].dx = dx;
    ds_scrolls[ds_scroll_count++].dy = dy;
}
static void ds_glide_from(double x, double y) {
    double now = kw_real_clock(), first = now, dx = 0, dy = 0;
    for (int i = ds_scroll_count - 1; i >= 0 && now - ds_scrolls[i].at < 0.15; i--) { first = ds_scrolls[i].at; dx += ds_scrolls[i].dx; dy += ds_scrolls[i].dy; }
    ds_scroll_count = 0;
    double t = fmax(now - first, 0.02);
    ds_glide.vx = dx / t;
    ds_glide.vy = dy / t;
    ds_glide.x = x;
    ds_glide.y = y;
    ds_glide.at = now;
    if (hypot(ds_glide.vx, ds_glide.vy) > 60) ds_after(1.0 / 120, ds_glide_on, NULL);
}

/* ---- Questions for the user. The answer is an event with the same `number`. */
/* Without a portal: a program that can ask. It has a thread, which waits for what it writes. */
static bool ds_has_program(const char* name) {
    const char* p = getenv("PATH");
    char path[4096];
    while (p && *p) {
        size_t n = strcspn(p, ":");
        if (n && snprintf(path, sizeof path, "%.*s/%s", (int)n, p, name) < (int)sizeof path && !access(path, X_OK)) return true;
        p += n + (p[n] == ':');
    }
    return false;
}
/* Calls `each` with every ending of `png, .jpg`, as a pattern for both kinds of letters. */
static void ds_patterns(const char* s, void (*each)(void* of, const char* pattern), void* of) {
    while (*s) {
        size_t n = strcspn(s, ","), at = 0;
        char out[256] = "*.";
        size_t to = 2;
        while (at < n && (s[at] == ' ' || s[at] == '.')) at++;
        size_t end = n;
        while (end > at && s[end - 1] == ' ') end--;
        for (size_t i = at; i < end && to < sizeof out - 8; i++) {
            char c = s[i];
            bool is_letter = (c | 32) >= 'a' && (c | 32) <= 'z';
            if (is_letter) { out[to++] = '['; out[to++] = (char)(c | 32); out[to++] = (char)(c & ~32); out[to++] = ']'; }
            else if ((c >= '0' && c <= '9') || c == '-' || c == '_' || c == '+' || c == '.' || c & 0x80) out[to++] = c;
        }
        out[to] = 0;
        if (to > 2) each(of, out);
        s += n + (s[n] == ',');
    }
}
static void ds_add_pattern(void* of, const char* pattern) {
    char* all = of;
    size_t n = strlen(all);
    snprintf(all + n, 2048 - n, "%s%s", n ? " " : "", pattern);
}
static void* ds_ask_program(void* of) {
    ds_ask* a = of;
    const char* desktop = getenv("XDG_CURRENT_DESKTOP");
    bool has_zenity = ds_has_program("zenity"), has_kdialog = ds_has_program("kdialog");
    bool is_kde = has_kdialog && (!has_zenity || (desktop && strstr(desktop, "KDE")));
    if (!has_zenity && !has_kdialog) {
        fprintf(stderr, "error: this desktop cannot ask for a file: apt install xdg-desktop-portal-gtk, or zenity\n");
        ds_answer(a->number, false, "");
        ds_free_ask(a);
        return NULL;
    }
    char* args[12];
    int n = 0;
    char title[1024], name[4200], filter[2100], patterns[2048] = "";
    ds_patterns(a->parts[2], ds_add_pattern, patterns);
    if (is_kde) {
        snprintf(title, sizeof title, "%s", a->parts[0]);
        args[n++] = "kdialog"; args[n++] = "--title"; args[n++] = title;
        args[n++] = a->kind == ASK_SAVE ? "--getsavefilename" : a->kind == ASK_FOLDER ? "--getexistingdirectory" : "--getopenfilename";
        snprintf(name, sizeof name, "%s", a->kind == ASK_SAVE && a->parts[1][0] ? a->parts[1] : ".");
        args[n++] = name;
        if (patterns[0] && a->kind != ASK_FOLDER) args[n++] = patterns;
    } else {
        snprintf(title, sizeof title, "--title=%s", a->parts[0]);
        args[n++] = "zenity"; args[n++] = "--file-selection"; args[n++] = title;
        if (a->kind == ASK_SAVE) { args[n++] = "--save"; snprintf(name, sizeof name, "--filename=%s", a->parts[1]); args[n++] = name; }
        if (a->kind == ASK_FOLDER) args[n++] = "--directory";
        if (patterns[0] && a->kind != ASK_FOLDER) { snprintf(filter, sizeof filter, "--file-filter=%s | %s", a->parts[2], patterns); args[n++] = filter; }
    }
    args[n] = NULL;
    int ends[2];
    pid_t child = -1;
    char answer[4097];
    size_t got = 0;
    int status = 1;
    pthread_mutex_lock(&ds_question_lock);
    bool is_wanted = ds_question_of(a->number) != NULL;
    pthread_mutex_unlock(&ds_question_lock);
    if (is_wanted && !pipe2(ends, O_CLOEXEC)) {
        posix_spawn_file_actions_t to;
        posix_spawn_file_actions_init(&to);
        posix_spawn_file_actions_adddup2(&to, ends[1], 1);
        if (posix_spawnp(&child, args[0], &to, NULL, args, environ)) child = -1;
        posix_spawn_file_actions_destroy(&to);
        close(ends[1]);
        pthread_mutex_lock(&ds_question_lock);
        ds_question* q = ds_question_of(a->number);
        if (q && child > 0) q->child = child;
        else if (child > 0) kill(child, SIGTERM);
        pthread_mutex_unlock(&ds_question_lock);
        for (;;) {
            ssize_t k = read(ends[0], answer + got, sizeof answer - 1 - got);
            if (k < 0 && errno == EINTR) continue;
            if (k <= 0) break;
            got += (size_t)k;
        }
        close(ends[0]);
        /* It ends now, and then its number can be that of another one. */
        pthread_mutex_lock(&ds_question_lock);
        q = ds_question_of(a->number);
        if (q) q->child = 0;
        pthread_mutex_unlock(&ds_question_lock);
        while (child > 0 && waitpid(child, &status, 0) < 0 && errno == EINTR) {}
    }
    while (got && answer[got - 1] == '\n') got--;
    answer[got] = 0;
    bool is_yes = child > 0 && !status && got;
    ds_answer(a->number, is_yes, is_yes ? answer : "");
    ds_free_ask(a);
    return NULL;
}
static void ds_ask_without(ds_ask* a) {
    pthread_t t;
    if (pthread_create(&t, NULL, ds_ask_program, a)) { ds_answer(a->number, false, ""); ds_free_ask(a); return; }
    pthread_detach(t);
}
/* Only for the thread for D-Bus: what the portal asks now. */
static ds_ask* ds_portal_asks;
static void ds_portal_done(ds_ask* a) {
    ds_ask** at = &ds_portal_asks;
    while (*at && *at != a) at = &(*at)->next;
    if (*at) *at = a->next;
    ds_g.g_dbus_connection_signal_unsubscribe(ds_bus, a->signal);
}
/* The window of the question with this number is gone. */
static int ds_portal_drop(void* of) {
    ds_ask* a = ds_portal_asks;
    while (a && a->number != (int64_t)(intptr_t)of) a = a->next;
    if (!a) return 0;
    void* got = ds_g.g_dbus_connection_call_sync(ds_bus, PORTAL, a->path, "org.freedesktop.portal.Request", "Close", NULL, NULL, 0, 1000, NULL, NULL);
    if (got) ds_g.g_variant_unref(got);
    ds_portal_done(a);
    ds_free_ask(a);
    return 0;
}
/* The portal answers with a signal. */
static void ds_portal_said(void* c, const char* who, const char* path, const char* interface, const char* what, void* with, void* of) {
    (void)c; (void)who; (void)path; (void)interface; (void)what;
    ds_ask* a = of;
    void* code = ds_g.g_variant_get_child_value(with, 0), *all = ds_g.g_variant_get_child_value(with, 1);
    void* uris = ds_g.g_variant_get_uint32(code) ? NULL : ds_g.g_variant_lookup_value(all, "uris", "as");
    char* file = NULL;
    if (uris && ds_g.g_variant_n_children(uris)) {
        void* first = ds_g.g_variant_get_child_value(uris, 0);
        file = ds_g.g_filename_from_uri(ds_g.g_variant_get_string(first, NULL), NULL, NULL);
        ds_g.g_variant_unref(first);
    }
    ds_answer(a->number, file != NULL, file ? file : "");
    ds_g.g_free(file);
    if (uris) ds_g.g_variant_unref(uris);
    ds_g.g_variant_unref(all);
    ds_g.g_variant_unref(code);
    ds_portal_done(a);
    ds_free_ask(a);
}
static void ds_add_filter(void* of, const char* pattern) {
    char* all = of;
    size_t n = strlen(all);
    snprintf(all + n, 4096 - n, "%s(0, '%s')", n ? ", " : "", pattern);
}
/* In the thread for D-Bus. */
static int ds_ask_portal(void* of) {
    static int number;
    ds_ask* a = of;
    char token[64], path[256], sender[128], patterns[4096] = "", filters[4400], parent[128] = "";
    snprintf(token, sizeof token, "saanru%d_%d", (int)getpid(), ++number);
    snprintf(sender, sizeof sender, "%s", ds_g.g_dbus_connection_get_unique_name(ds_bus) + 1);
    for (char* s = sender; *s; s++) if (*s == '.') *s = '_';
    snprintf(path, sizeof path, PORTAL_PATH "/request/%s/%s", sender, token);
    if (a->kind != ASK_FOLDER) ds_patterns(a->parts[2], ds_add_filter, patterns);
    snprintf(filters, sizeof filters, patterns[0] ? "@a(sa(us)) [(%%s, [%s])]" : "@a(sa(us)) []%.0s", patterns);
    pthread_mutex_lock(&ds_lock);
    sys_window* o = ds_of(a->window);
    if (o) snprintf(parent, sizeof parent, "%s", o->parent);
    pthread_mutex_unlock(&ds_lock);
    if (!o) { ds_free_ask(a); return 0; }
    a->path = strdup(path);
    a->next = ds_portal_asks;
    ds_portal_asks = a;
    a->signal = ds_g.g_dbus_connection_signal_subscribe(ds_bus, PORTAL, "org.freedesktop.portal.Request", "Response", path, NULL, 0, ds_portal_said, a, NULL);
    /* The name of the filter is what the program wrote: `png, jpg`. */
    void* kinds = patterns[0] ? ds_g.g_variant_new_parsed(filters, a->parts[2]) : NULL;
    void* with = a->kind == ASK_SAVE ? (kinds ? ds_g.g_variant_new_parsed("(%s, %s, {'handle_token': <%s>, 'modal': <true>, 'current_name': <%s>, 'filters': <%@a(sa(us))>})", parent, a->parts[0], token, a->parts[1], kinds)
                                              : ds_g.g_variant_new_parsed("(%s, %s, {'handle_token': <%s>, 'modal': <true>, 'current_name': <%s>})", parent, a->parts[0], token, a->parts[1]))
               : kinds ? ds_g.g_variant_new_parsed("(%s, %s, {'handle_token': <%s>, 'modal': <true>, 'filters': <%@a(sa(us))>})", parent, a->parts[0], token, kinds)
                       : ds_g.g_variant_new_parsed("(%s, %s, {'handle_token': <%s>, 'modal': <true>, 'directory': <%b>})", parent, a->parts[0], token, a->kind == ASK_FOLDER);
    void* handle = ds_g.g_dbus_connection_call_sync(ds_bus, PORTAL, PORTAL_PATH, "org.freedesktop.portal.FileChooser", a->kind == ASK_SAVE ? "SaveFile" : "OpenFile", with, "(o)", 0, 10000, NULL, NULL);
    if (handle) { ds_g.g_variant_unref(handle); return 0; }
    ds_portal_done(a);
    ds_ask_without(a);
    return 0;
}

static int64_t ds_open_question = -1;           /* in a test, where nothing is shown */
static void ds_ask_now(void* of) {
    ds_ask* a = of;
    /* What the program says itself comes first. */
    if (ds_is_play && !kw_has_done()) { ds_after(0.001, ds_ask_now, a); return; }
    if (ds_is_play || !ds->act) {
        if (ds_is_play) printf("asks %s\n", a->parts[0]);
        ds_open_question = a->number;
        ds_free_ask(a);
        return;
    }
    if (a->kind != ASK_CONFIRM) {
        /* Who opened the window without waiting for the bus asks it now. */
        if (ds_bus_context && ds_bus) ds_g.g_main_context_invoke(ds_bus_context, ds_ask_portal, a);
        else ds_ask_without(a);
        return;
    }
    pthread_mutex_lock(&ds_lock);
    ds_close_menu();
    ds_ask** last = &ds_own()->asked;
    while (*last) last = &(*last)->next;
    *last = a;
    ds_changed();
    pthread_mutex_unlock(&ds_lock);
}
/* `text` is a name to start with or an explanation, and `yes` and `no` are buttons. For files `yes` has the
   endings that they may have, with commas. */
void kw_ask(int64_t number, int64_t kind, const char* const parts[4], const int64_t lengths[4]) {
    ds_ask* a = calloc(1, sizeof *a);
    if (!a) abort();
    a->number = number;
    a->window = kw_on->number;
    a->kind = kind;
    a->is_yes = true;
    for (int i = 0; i < 4; i++) if (!(a->parts[i] = strndup(parts[i], (size_t)lengths[i]))) abort();
    if (kind == ASK_CONFIRM) {
        int64_t room = IN64(ASK_WIDE - 2 * ASK_PAD);
        kw_with_font(IN64(18), 700, 0, 0, 0, 2);
        a->title_high = 25 * (double)kw_measure(a->parts[0], lengths[0], room);
        kw_with_font(IN64(DS_FONT), 400, 0, 0, 0, 2);
        a->text_high = a->parts[1][0] ? 21 * (double)kw_measure(a->parts[1], lengths[1], room) : 0;
    }
    pthread_mutex_lock(&ds_question_lock);
    ds_questions = kw_grown(ds_questions, ds_question_count, &ds_question_room, sizeof *ds_questions);
    ds_questions[ds_question_count++] = (ds_question){ number, kw_on->number, 0 };
    pthread_mutex_unlock(&ds_question_lock);
    ds_do(ds_ask_now, a);
}
/* The window goes: who asks for it stops, and the answer is no. On the main thread, without `ds_lock`. */
static void ds_answer_all(void) {
    for (;;) {
        pthread_mutex_lock(&ds_question_lock);
        ds_question* q = NULL;
        for (size_t i = 0; !q && i < ds_question_count; i++) if (ds_questions[i].window == kw_on->number) q = &ds_questions[i];
        int64_t number = q ? q->number : 0;
        if (q && q->child) kill(q->child, SIGTERM);
        pthread_mutex_unlock(&ds_question_lock);
        if (!q) return;
        if (ds_bus_context && ds_bus) ds_g.g_main_context_invoke(ds_bus_context, ds_portal_drop, (void*)(intptr_t)number);
        ds_answer(number, false, "");
    }
}

/* ---- Screen readers and others that use the window for its user. What is in the window is here after each
   frame, but only while somebody asks for it: `atspi.c` sets `ds_has_reader` while there is a reader, or calls `ds_look_again` for
   one that asks, takes the `items` of the window, and does things with `ds_want`. */
/* With `kw_lock`: */
static bool ds_has_reader;
static double ds_asked_at;                      /* when somebody asked without being a reader, or 0 */
/* Only for the program: */
static ds_items ds_next_items;

bool kw_is_read(void) {
    pthread_mutex_lock(&kw_lock);
    bool is = ds_has_reader || (ds_asked_at > 0 && kw_real_clock() - ds_asked_at < 60);
    pthread_mutex_unlock(&kw_lock);
    return is;
}
static void ds_forget_items(ds_items* m) {
    for (size_t i = 0; i < m->count; i++) for (int k = 0; k < 4; k++) free(m->all[i].texts[k]);
    m->count = 0;
}
void kw_item_is(int64_t node, int64_t ident, int64_t around, int64_t kind, int64_t state) {
    ds_next_items.all = kw_grown(ds_next_items.all, ds_next_items.count, &ds_next_items.room, sizeof *ds_next_items.all);
    ds_next_items.all[ds_next_items.count++] = (ds_item){ .node = node, .ident = ident, .around = around, .kind = kind, .checked = state & 1, .disabled = state & 2, .focused = state & 4, .has_menu = state & 8, .has_words = state & 16, .can_select = state & 32 };
}
void kw_item_place(int64_t x, int64_t y, int64_t w, int64_t h) {
    ds_item* i = &ds_next_items.all[ds_next_items.count - 1];
    i->x = (double)x / 64; i->y = (double)y / 64; i->w = (double)w / 64; i->h = (double)h / 64;
}
void kw_item_text(int which, const char* p, int64_t n) { ds_next_items.all[ds_next_items.count - 1].texts[which] = strndup(p, (size_t)n); }
void kw_item_row(int64_t row, int64_t rows) { ds_item* i = &ds_next_items.all[ds_next_items.count - 1]; i->row = row; i->rows = rows; }
void kw_item_marks(int64_t anchor, int64_t caret) { ds_item* i = &ds_next_items.all[ds_next_items.count - 1]; i->anchor = anchor; i->caret = caret; }
void kw_item_range(double now, double least, double most, double step, bool is_upright) {
    ds_item* i = &ds_next_items.all[ds_next_items.count - 1];
    i->has_range = true; i->now = now; i->least = least; i->most = most; i->step = step; i->is_upright = is_upright;
}
void kw_items_end(int64_t anchor, int64_t caret) {
    ds_next_items.anchor = anchor;
    ds_next_items.caret = caret;
    pthread_mutex_lock(&kw_lock);
    ds_items old = ds_own()->items;
    ds_own()->items = ds_next_items;
    ds_own()->items_frame = kw_on->frames_drawn;
    ds_own()->has_fresh_items = true;
    /* If the question still waits, there is something before it that these items do not know of. */
    bool is_later = false;
    for (size_t i = 0; i < kw_count; i++) is_later |= kw_queued(i)->kind == EV_READ && kw_queued(i)->window == kw_on->number;
    if (!is_later) ds_own()->is_asked_to_read = false;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
    ds_forget_items(&old);
    ds_next_items = old;
    at_items_are_new();
}
/* Somebody asks. If the last items of a window are older than its last frame, or than what was wanted since, the program says first
   what is there now; one that is too slow is waited for once. */
static void ds_look_again(bool has_wanted) {
    bool has_asked = false;
    pthread_mutex_lock(&kw_lock);
    ds_asked_at = kw_real_clock();
    for (size_t i = 0; i < ds_all_count; i++) {
        sys_window* o = ds_all[i];
        if (o->is_asked_to_read || (!has_wanted && o->items_frame >= o->of->frames_drawn)) continue;
        o->is_asked_to_read = has_asked = true;
        int64_t number = o->of->number;
        pthread_mutex_unlock(&kw_lock);
        kw_push((kw_event){ .kind = EV_READ, .window = number });
        pthread_mutex_lock(&kw_lock);
    }
    struct timespec until = kw_until(0.2);
    while (has_asked) {
        has_asked = false;
        for (size_t i = 0; i < ds_all_count; i++) has_asked |= ds_all[i]->is_asked_to_read;
        if (has_asked && pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
    }
    pthread_mutex_unlock(&kw_lock);
}
/* Does DO_... with an item. For DO_WRITE there is a text, and for DO_SELECT two places in bytes. */
static void ds_want(int64_t window, const ds_item* i, int what, const char* text, int64_t from, int64_t to) {
    kw_push((kw_event){ .kind = EV_DO, .window = window, .key = i->node, .mods = i->ident, .clicks = what, .x = (double)from / 64, .y = (double)to / 64, .text = text ? strdup(text) : NULL });
}

/* ---- The clipboard. A test has one of its own. */
static void ds_copy(const char* p, int64_t n, bool is_primary) {
    if (ds_is_play || !ds->copy) {
        pthread_mutex_lock(&ds_lock);
        free(ds_board[is_primary]);
        ds_board[is_primary] = strndup(p, (size_t)n);
        pthread_mutex_unlock(&ds_lock);
    } else ds->copy(p, (size_t)n, is_primary);
}
static char* ds_pasted(bool is_primary) {
    if (!ds_is_play && ds->paste) return ds->paste(is_primary);
    pthread_mutex_lock(&ds_lock);
    char* text = ds_board[is_primary] ? strdup(ds_board[is_primary]) : NULL;
    pthread_mutex_unlock(&ds_lock);
    return text;
}
static const char* ds_paste(bool is_primary) {
    static char* kept;
    free(kept);
    kept = ds_pasted(is_primary);
    return kept ? kept : "";
}
void kw_copy(const char* p, int64_t n) { ds_copy(p, n, false); }
const char* kw_paste(void) { return ds_paste(false); }
/* What is selected with the mouse, for the middle button. */
void kw_primary(const char* p, int64_t n) { ds_copy(p, n, true); }
const char* kw_primary_text(void) { return ds_paste(true); }

/* ---- Time. */
static bool ds_can_blink = true;
static void ds_tick(void) { if (!kw_has_event(EV_TICK, kw_on->number)) ds_push((kw_event){ .kind = EV_TICK }); }
/* In a test it moves also where nobody can see it. */
static void ds_tick_by_time(void* of) {
    (void)of;
    double now = kw_real_clock(), next = fmax(ds_own()->next_tick, now) + 1.0 / 120;
    ds_own()->next_tick = next;
    ds_tick();
    ds_at(next, ds_tick_by_time, NULL);
}
/* The screen has shown a frame. If the program draws nothing this time, the next one comes by itself. */
static void ds_refreshed(void* of) {
    (void)of;
    if (!ds_own()->ticks) return;
    pthread_mutex_lock(&ds_lock);
    bool will_come = ds_own()->waits_for_screen;
    pthread_mutex_unlock(&ds_lock);
    if (will_come) return;
    ds_tick();
    ds_after(1.0 / 60, ds_refreshed, NULL);
}
static void ds_tick_on(void* of) {
    (void)of;
    if (ds_is_play || !ds->shows) {
        pthread_mutex_lock(&kw_lock);
        bool is_stopped = kw_stopped_at > 0;
        pthread_mutex_unlock(&kw_lock);
        if (!is_stopped) ds_after(1.0 / 120, ds_tick_by_time, NULL);
        return;
    }
    ds_own()->ticks = true;
    ds_after(1.0 / 60, ds_refreshed, NULL);
}
static void ds_tick_off(void* of) { (void)of; ds_own()->ticks = false; ds_stop(ds_tick_by_time); ds_stop(ds_refreshed); }
/* From now on, or no more: an event for each frame that the screen shows. */
void kw_tick(bool on) {
    if (on == ds_own()->ticks_said) return;
    ds_own()->ticks_said = on;
    ds_do(on ? ds_tick_on : ds_tick_off, NULL);
}

static void ds_blink(void* of) { (void)of; ds_push((kw_event){ .kind = EV_BLINK }); ds_after(0.53, ds_blink, NULL); }
static void ds_blink_on(void* of) { (void)of; if (ds_can_blink) ds_after(0.53, ds_blink, NULL); }
static void ds_blink_off(void* of) { (void)of; ds_stop(ds_blink); }
/* The caret goes and comes from now on, or stays away. Not in a test, whose pictures would differ,
   unless it says `blink`. */
void kw_blink(bool on) { ds_do(on ? ds_blink_on : ds_blink_off, NULL); }

/* ---- What is about the window. */
static void ds_drag(void* of) { (void)of; pthread_mutex_lock(&ds_lock); if (ds->act) ds->act(DO_MOVE, 0); pthread_mutex_unlock(&ds_lock); }
/* The window goes with the pointer, which is down on something that does nothing else. */
void kw_drag(void) { ds_do(ds_drag, NULL); }

static void in_set_cursor(void), in_forget_window(void);    /* input.c */
static void ds_cursor(void* of) {
    ds_own()->cursor = (int64_t)(intptr_t)of;
    pthread_mutex_lock(&ds_lock);
    in_set_cursor();
    pthread_mutex_unlock(&ds_lock);
}
void kw_cursor(int64_t c) {
    if (c == ds_own()->cursor_said) return;
    ds_own()->cursor_said = c;
    ds_do(ds_cursor, (void*)(intptr_t)c);
}

void kw_caret_is(int64_t x, int64_t y, int64_t w, int64_t h) {
    pthread_mutex_lock(&kw_lock);
    ds_own()->caret.x = (double)x / 64; ds_own()->caret.y = (double)y / 64; ds_own()->caret.w = (double)w / 64; ds_own()->caret.h = (double)h / 64;
    pthread_mutex_unlock(&kw_lock);
}

/* ---- Events for tests, as if a user had made them: `click 20 40;type tea;key 1;wait 100;shot a.png;quit`.
   `type` alone is a space, and `settle` waits until all pictures are there. `window 1` chooses the first window beside the main one, in the
   order in which they were opened, for the steps after it, and `window 0` that again. `windows` says which there are, and `close` presses the button that
   closes the one that is chosen. */
static kw_win* ds_chosen = &kw_first;
static kw_win* ds_front = &kw_first;            /* the one that has the focus in a test */
static char** ds_steps;
static size_t ds_step, ds_step_count;
static int64_t ds_glides_left;
static void ds_play(void* of);

static const ds_entry* ds_titled(const ds_entries* m, const char* title) {
    for (size_t i = 0; i < m->count; i++) if (m->all[i].kind == IT_ITEM && !strcmp(m->all[i].title, title)) return &m->all[i];
    return NULL;
}
/* What is in the menu bar but for what we put there ourselves. */
static void ds_say_bar(int64_t around, int depth) {
    static const int keys[] = { 0, 13, 27, 9, 8, 0xf728, 0xf700, 0xf701, 0xf702, 0xf703, 0xf729, 0xf72b, 0xf72c, 0xf72d, 0xf727 };
    for (size_t i = 0; i < ds_bar.count; i++) {
        const ds_entry* e = &ds_bar.all[i];
        if (e->around != around || e->own || e->kind == IT_SEPARATOR) continue;
        printf("%*s", depth * 2, "");
        ds_say_entry(e);
        if (e->key) printf(" %x+%x", (unsigned)e->held, (unsigned)(e->key >= 1000 ? e->key - 1000 : e->key > 100 ? 0xf704 + e->key - 101 : keys[e->key]));
        printf("\n");
        ds_say_bar((int64_t)i, depth + 1);
    }
}
/* Splits a step into words. Returns where the rest from word `n` on begins. */
static int ds_words(char* s, char* out[8]) {
    int n = 0;
    while (n < 8) {
        out[n++] = s;
        s = strchr(s, ' ');
        if (!s) break;
        *s++ = 0;
    }
    return n;
}
static void in_finger_down(int32_t id, int on, double x, double y), in_finger_moves(int32_t id, double x, double y), in_finger_up(int32_t id), in_finger_gone(void);     /* input.c */
/* The window that the step is about has the focus now, as it would when a user does something there. */
static void ds_play_focus(kw_win* w) {
    if (w == ds_front) return;
    if (ds_front) kw_push((kw_event){ .kind = EV_FOCUS, .window = ds_front->number });
    pthread_mutex_lock(&ds_lock);
    if (ds_front) ds_front->sys->is_front = false;
    ds_front = w;
    w->sys->is_front = true;
    pthread_mutex_unlock(&ds_lock);
    at_panels_are_new();
    kw_push((kw_event){ .kind = EV_FOCUS, .window = w->number, .key = 1 });
}
/* The next step, which goes on also when the window of this one is gone. */
static void ds_play_after(double seconds) {
    kw_win* was = kw_on;
    kw_on = &kw_first;
    ds_after(seconds, ds_play, NULL);
    kw_on = was;
}
static void ds_say_windows(void) {
    pthread_mutex_lock(&ds_lock);
    pthread_mutex_lock(&kw_lock);
    for (size_t i = 0; i < ds_all_count; i++) printf("window %zu %s, %g x %g%s\n", i, ds_all[i]->title, ds_all[i]->of->w, ds_all[i]->of->h, ds_all[i]->of == ds_front ? ", has the focus" : "");
    pthread_mutex_unlock(&kw_lock);
    pthread_mutex_unlock(&ds_lock);
}
static bool ds_is_idle = true;
static void ds_play(void* of) {
    (void)of;
    static double since;
    static int last_button;
    kw_on = ds_chosen;
    ds_is_idle = ds_step >= ds_step_count;
    if (ds_is_idle) return;
    /* A slow computer does first what came before. */
    if (!kw_has_done() && !ds_glides_left && kw_real_clock() - since < 10) { ds_play_after(0.002); return; }
    const char* step = ds_steps[ds_step];
    char* copy = strdup(step), *w[8];
    if (!copy) abort();
    int n = ds_words(copy, w);
    const char* what = w[0], *rest = strchr(step, ' ');
    rest = rest ? rest + 1 : "";
    double wait = 0.03, x = n > 1 ? atof(w[1]) : 0, y = n > 2 ? atof(w[2]) : 0;
    if (kw_play_app(step) || kw_play_look(step, kw_on->number)) what = "";
#define IS(name) !strcmp(what, name)
    if (IS("click") || IS("clicks") || IS("down") || IS("right") || IS("middle") || IS("type") || IS("mark") || IS("key") || IS("stroke")) ds_play_focus(kw_on);
    if (IS("click") || IS("clicks") || IS("down") || IS("drag") || IS("up") || IS("move")) {
        /* `clicks x y 2` is a double one. */
        bool is_click = IS("click") || IS("clicks");
        kw_event e = { .window = kw_on->number, .x = x, .y = y, .mods = n > 3 && !IS("clicks") };
        if (is_click || IS("move")) ds_push((kw_event){ .kind = EV_MOVE, .x = x, .y = y });
        if (IS("drag")) { e.kind = EV_MOVE; kw_push(e); }
        if (is_click || IS("down")) { e.kind = EV_DOWN; e.clicks = IS("clicks") && n > 3 ? atoll(w[3]) : 1; kw_push(e); }
        /* `up` is for the button that went down last. */
        if (is_click || IS("down")) last_button = 0;
        if (is_click || IS("up")) { e.kind = EV_UP; e.clicks = 0; e.key = last_button; kw_push(e); }
    } else if (IS("carry") || IS("drop")) {
        const char* paths = n > 2 ? strchr(step + strlen(what) + 1 + strlen(w[1]) + 1, ' ') : "";
        ds_play_files(what, x, y, IS("carry") ? (n > 2 ? "yes" : "") : paths ? paths + 1 : "");
    } else if (IS("finger")) {
        /* `finger 20 40`: one goes down there, or is there now, and `finger` alone: it goes up. `finger gone`: the desktop took it. */
        static bool is_there;
        if (n > 2) ds_play_focus(kw_on);
        if (n > 2 && !is_there) in_finger_down(1, -1, x, y);
        else if (n > 2) in_finger_moves(1, x, y);
        else if (n > 1) in_finger_gone();
        else in_finger_up(1);
        is_there = n > 2;
    } else if (IS("scroll")) { ds_push((kw_event){ .kind = EV_SCROLL, .x = x, .y = y, .key = n > 4 ? (int64_t)(atof(w[4]) * 64) : 0, .mods = n > 3 ? (int64_t)(atof(w[3]) * 64) : 0 });
    } else if (IS("glide")) {
        /* `glide x y by times`, 120 in a second. */
        if (!ds_glides_left) ds_glides_left = n > 4 ? atoll(w[4]) : 1;
        ds_push((kw_event){ .kind = EV_SCROLL, .x = x, .y = y, .mods = n > 3 ? (int64_t)(atof(w[3]) * 64) : 0 });
        if (--ds_glides_left > 0) { ds_play_after(1.0 / 120); free(copy); return; }
        ds_glides_left = 0;
    } else if (IS("type")) { ds_push((kw_event){ .kind = EV_TEXT, .text = strdup(n == 1 ? " " : rest) });
    } else if (IS("mark")) { ds_push((kw_event){ .kind = EV_MARK, .text = strdup(n > 1 ? w[1] : "") });
    } else if (IS("cancelmark") && n > 1) {
        ds_push((kw_event){ .kind = EV_MARK, .text = strdup("") });
        ds_push((kw_event){ .kind = EV_KEY, .key = atoll(w[1]) });
    } else if (IS("key")) { ds_push((kw_event){ .kind = EV_KEY, .key = n > 1 ? atoll(w[1]) : 0, .mods = n > 2 ? atoll(w[2]) : 0, .text = strdup(n > 3 ? w[3] : "") });
    } else if (IS("stroke") && n > 2) {
        /* `stroke 8 n`, or `stroke 4 #6` for a key with a number: as the keyboard sends it. */
        int64_t code = w[2][0] == '#' && w[2][1] ? atoll(w[2] + 1) : 0;
        ds_key(code, atoll(w[1]), code ? "" : w[2]);
    } else if (IS("size")) {
        pthread_mutex_lock(&ds_lock);
        if (ds->resize) ds->resize(x, y);
        else {
            pthread_mutex_lock(&kw_lock);
            kw_on->w = x;
            kw_on->h = y;
            kw_on->asked_size++;
            pthread_mutex_unlock(&kw_lock);
            ds_push((kw_event){ .kind = EV_SIZE });
        }
        pthread_mutex_unlock(&ds_lock);
    } else if (IS("calm")) {
        /* Less motion from here on. */
        pthread_mutex_lock(&kw_lock);
        kw_less_motion = true;
        pthread_mutex_unlock(&kw_lock);
        kw_push((kw_event){ .kind = EV_LOOK });
    } else if (IS("dark") || IS("light")) {
        pthread_mutex_lock(&kw_lock);
        kw_is_dark = IS("dark");
        pthread_mutex_unlock(&kw_lock);
        ds_new_look(NULL);
    } else if (IS("read")) {
        at_play(rest);
        free(copy);
        ds_step++;
        return;
    } else if (IS("stop") || IS("pass")) {
        /* `stop`: the time stands still. `pass 100`: so many milliseconds go by at once. */
        kw_stop_clock(kw_clock() + x / 1000);
        for (size_t i = 0; i < ds_all_count; i++) kw_push((kw_event){ .kind = EV_TICK, .window = ds_all[i]->of->number });
    } else if (IS("answer")) {
        /* `answer /a/path` or `answer yes`, and `answer` alone for no. */
        if (ds_open_question >= 0) ds_answer(ds_open_question, n > 1, rest);
        ds_open_question = -1;
    } else if (IS("blink")) { ds_can_blink = true;
    } else if (IS("menu")) {
        /* `menu Undo`: chooses it, or says that it cannot be chosen. `menu` says what is in the menu bar. */
        pthread_mutex_lock(&ds_lock);
        const ds_entry* e = ds_titled(&ds_bar, rest);
        /* Edit has a menu only next to those of the program, but its items are there. */
        ds_entries none = { 0 }, own = ds_bar.count ? none : ds_whole_bar(&none);
        if (own.count) e = ds_titled(&own, rest);
        if (!*rest) ds_say_bar(-1, 0);
        else if (!e) printf("menu: no %s\n", rest);
        else if (ds_is_off(e)) printf("menu: disabled\n");
        else ds_choose(e, true);
        ds_forget(&own);
        pthread_mutex_unlock(&ds_lock);
    } else if (IS("right") || IS("middle")) {
        last_button = IS("right") ? 1 : 2;
        ds_push((kw_event){ .kind = EV_DOWN, .x = x, .y = y, .key = last_button, .clicks = 1 });
    } else if (IS("copied")) {
        pthread_mutex_lock(&ds_lock);
        printf("copied %s\n", ds_board[0] ? ds_board[0] : "");
        pthread_mutex_unlock(&ds_lock);
    } else if (IS("cursor")) { printf("cursor %d\n", (int)ds_own()->cursor);
    } else if (IS("pick")) {
        /* `pick Large`: chooses it in the menu that is open, and `pick` alone closes that. */
        pthread_mutex_lock(&ds_lock);
        const ds_entry* e = ds_titled(&ds_menu, rest);
        if (!ds_has_menu) printf("pick: no menu is open\n");
        else if (e && !e->disabled) { kw_on = ds_menu_of; ds_choose(e, false); }
        else if (*rest) { if (e) printf("pick: disabled\n"); else printf("pick: no %s\n", rest); }
        ds_close_menu();
        pthread_mutex_unlock(&ds_lock);
    } else if (IS("window")) {
        size_t at = n > 1 ? (size_t)atoll(w[1]) : 0;
        if (at < ds_all_count) ds_chosen = ds_all[at]->of; else printf("window: there is no %zu\n", at);
    } else if (IS("windows")) { ds_say_windows();
    } else if (IS("close")) {
        if (kw_on->how.can_close) ds_push((kw_event){ .kind = EV_CLOSE }); else printf("close: it has no button for that\n");
    } else if (IS("wait")) { wait = x / 1000;
    } else if (IS("settle")) {
        if (!kw_is_settled()) { ds_play_after(0.02); free(copy); return; }
    } else if (IS("shot")) { ds_push((kw_event){ .kind = EV_SHOT, .text = strdup(n > 1 ? w[1] : "") }); wait = 0.2;
    } else if (IS("quit")) { kw_push((kw_event){ .kind = EV_QUIT }); }
#undef IS
    free(copy);
    ds_step++;
    since = kw_real_clock() + wait;
    ds_play_after(wait);
}
static void ds_play_more(void* step) {
    static size_t room;
    if (ds_is_idle) ds_step = ds_step_count = 0;
    ds_steps = kw_grown(ds_steps, ds_step_count, &room, sizeof *ds_steps);
    ds_steps[ds_step_count++] = step;
    ds_chosen = &kw_first;
    if (ds_is_idle) ds_play(NULL);
}
static void sys_play(char* step) { ds_do(ds_play_more, step); }
static void ds_start_play(void) {
    char* s = strdup(getenv("SAANRU_UI_PLAY"));
    size_t room = 0;
    if (!s) abort();
    while (s) {
        char* end = strchr(s, ';');
        if (end) *end++ = 0;
        while (*s == ' ') s++;
        size_t n = strlen(s);
        while (n && s[n - 1] == ' ') s[--n] = 0;
        ds_steps = kw_grown(ds_steps, ds_step_count, &room, sizeof *ds_steps);
        ds_steps[ds_step_count++] = s;
        s = end;
    }
    ds_play(NULL);
}

/* ---- Beginning and end. The main thread waits here until the program wants a window or ends. */
static sem_t ds_wanted, ds_ready;
static double ds_first_w, ds_first_h;
static sys_window* ds_new(kw_win* w, const char* title) {
    sys_window* o = calloc(1, sizeof *o);
    if (!o || !(o->title = strdup(title))) abort();
    o->of = w;
    o->top.is_active = true;
    o->is_front = w == &kw_first;
    o->items_frame = o->cursor_said = -1;
    w->sys = o;
    return o;
}
static void ds_add(sys_window* o) {
    pthread_mutex_lock(&ds_lock);
    pthread_mutex_lock(&kw_lock);
    ds_all = kw_grown(ds_all, ds_all_count, &ds_all_room, sizeof *ds_all);
    ds_all[ds_all_count++] = o;
    pthread_mutex_unlock(&kw_lock);
    pthread_mutex_unlock(&ds_lock);
}
static bool ds_is_ended, ds_was_opened;

static void ds_open_gpu(void) { if (ds->open_gpu) ds->open_gpu(); else kw_on->screen = gpu_open(NULL, NULL); }
void kw_open(const char* title, int64_t n, int64_t w, int64_t h) {
    free(ds_own()->title);
    ds_own()->title = strndup(title, (size_t)n);
    if (!ds_own()->title) abort();
    ds_first_w = (double)w;
    ds_first_h = (double)h;
    sem_post(&ds_wanted);
    while (sem_wait(&ds_ready)) {}
    ds_open_gpu();
    pg_open();
    kw_draw_open();
    ds_was_opened = true;
}
static void ds_shown(void* of) {
    (void)of;
    if (!ds_is_play) return;
    if (kw_on->number) { ds_play_focus(kw_on); return; }
    ds_can_blink = false;
    ds_start_play();
}
/* After the first frame. */
void kw_show(void) { ds_do(ds_shown, NULL); }

/* ---- The other windows. The program waits while the main thread makes one or takes one away. */
typedef struct { ds_call call; double w, h; sem_t is_done; } ds_change;
static void ds_change_now(void* of) { ds_change* c = of; c->call(c); sem_post(&c->is_done); }
static void ds_change_window(ds_change* c) {
    sem_init(&c->is_done, 0, 0);
    ds_do(ds_change_now, c);
    while (sem_wait(&c->is_done)) {}
    sem_destroy(&c->is_done);
}
/* The window is not in the list yet, so the loop would not find it by its number. */
static kw_win* ds_opens;
static void ds_open_now(void* of) {
    ds_change* c = of;
    kw_win* was = kw_on;
    kw_on = ds_opens;
    kw_on->w = c->w;
    kw_on->h = c->h;
    if (ds->open) ds->open(c->w, c->h);
    ds_add(ds_own());
    at_panels_are_new();
    kw_on = was;
}
static void sys_open(kw_win* w, const char* title, double wide, double high) {
    ds_change c = { .call = ds_open_now, .w = wide, .h = high };
    ds_new(w, title);
    ds_opens = w;
    kw_on = &kw_first;
    ds_change_window(&c);
    kw_on = w;
    ds_open_gpu();
}
static void ds_close_now(void* of) {
    (void)of;
    sys_window* o = ds_own();
    pthread_mutex_lock(&ds_lock);
    if (ds_menu_of == kw_on) { ds_close_menu(); ds_menu_of = &kw_first; }
    while (o->asked) { ds_ask* a = o->asked; o->asked = a->next; ds_free_ask(a); }
    pthread_mutex_unlock(&ds_lock);
    ds_answer_all();
    in_forget_window();
    if (ds->close) ds->close();
    size_t kept = 0;
    for (size_t i = 0; i < ds_timer_count; i++) if (ds_timers[i].window != kw_on) ds_timers[kept++] = ds_timers[i];
    ds_timer_count = kept;
    pthread_mutex_lock(&ds_lock);
    pthread_mutex_lock(&kw_lock);
    kept = 0;
    for (size_t i = 0; i < ds_all_count; i++) if (ds_all[i] != o) ds_all[kept++] = ds_all[i];
    ds_all_count = kept;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
    pthread_mutex_unlock(&ds_lock);
    at_panels_are_new();
    if (ds_chosen == kw_on) ds_chosen = &kw_first;
    if (ds_front == kw_on) { ds_front = NULL; ds_play_focus(&kw_first); }
    kw_on = &kw_first;
}
static void sys_close(kw_win* w) {
    ds_change c = { .call = ds_close_now };
    kw_win* was = kw_on;
    kw_on = w;
    ds_change_window(&c);
    kw_on = was;
    /* Nobody knows it any more. */
    ds_forget_items(&w->sys->items);
    free(w->sys->items.all);
    free(w->sys->title);
    free(w->sys);
}
static void ds_title_now(void* of) {
    pthread_mutex_lock(&ds_lock);
    free(ds_own()->title);
    ds_own()->title = of;
    if (ds->title) ds->title();
    if (ds_has_title()) ds_draw_soon(PN_TOP);
    pthread_mutex_unlock(&ds_lock);
    at_panels_are_new();
}
static void sys_title(kw_win* w, const char* title) {
    kw_win* was = kw_on;
    char* s = strdup(title);
    if (!s) abort();
    kw_on = w;
    ds_do(ds_title_now, s);
    kw_on = was;
}

/* The program ends, with `exit` right after this. */
void kw_rest(void) { vk_end(); }
void kw_ends(int code) {}

typedef struct { int (*run)(void); } ds_program_of;
static void* ds_program(void* of) {
    int code = ((ds_program_of*)of)->run();
    fflush(NULL);
    if (ds_was_opened) { kw_say_times(); kw_rest(); exit(code); }
    ds_is_ended = true;
    sem_post(&ds_wanted);
    return (void*)(intptr_t)code;
}

static bool ds_choose_system(void);             /* linux.c */
/* What `main` does in a program that can have a window. */
void kw_cancel_quit(void) {}

int kw_main(int (*run)(void), size_t stack) {
    static ds_program_of program;
    program.run = run;
    ds_add(ds_new(&kw_first, ""));
    sem_init(&ds_wanted, 0, 0);
    sem_init(&ds_ready, 0, 0);
    ds_bell = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    pthread_attr_t attr;
    pthread_t t;
    pthread_attr_init(&attr);
    size_t page = (size_t)sysconf(_SC_PAGESIZE);
    pthread_attr_setstacksize(&attr, (stack + page - 1) / page * page);
    if (ds_bell < 0 || pthread_create(&t, &attr, ds_program, &program)) return run();
    pthread_attr_destroy(&attr);
    while (sem_wait(&ds_wanted)) {}
    if (ds_is_ended) {
        void* code;
        pthread_join(t, &code);
        return (int)(intptr_t)code;
    }
    ds_is_play = getenv("SAANRU_UI_PLAY") != NULL;
    kw_on->w = ds_first_w;
    kw_on->h = ds_first_h;
    if (!ds_choose_system()) {
        fprintf(stderr, "error: the window needs a desktop with Wayland or X11, and neither WAYLAND_DISPLAY nor DISPLAY names one that answers\n");
        exit(2);
    }
    if (!ds_is_play) { ds_open_glib(); ds_ask_desktop(); }
    if (ds->open) ds->open(ds_first_w, ds_first_h);
    if (!ds_is_play) ds_wait_for_desktop();
    pthread_mutex_lock(&ds_lock);
    ds_is_open = true;
    pthread_mutex_unlock(&ds_lock);
    sem_post(&ds_ready);
    for (;;) ds_turn();
}
