/* A window with Wayland: `desktop.c` says what it is, and this shows it. The surface of the window has only what the
   program draws, which the GPU gives to it. The title bar, the shadow, questions and menus are surfaces of their own
   with memory that both sides see.

   The main thread has all events of the display. The thread of the program makes requests as well, and what belongs
   to one change of the window is said without a gap: with `ds_lock`, from `way_shows` to `way_shown`, between which
   the GPU gives its picture. */
#include "wayland/protocols.h"
#include <sys/mman.h>

/* ---- The libraries. */
#define WAY_CLIENT(X) \
    X(void*, wl_display_connect, (const char* name)) \
    X(int, wl_display_get_fd, (void* d)) \
    X(int, wl_display_dispatch_pending, (void* d)) \
    X(int, wl_display_dispatch, (void* d)) \
    X(int, wl_display_roundtrip, (void* d)) \
    X(int, wl_display_flush, (void* d)) \
    X(int, wl_display_prepare_read, (void* d)) \
    X(void, wl_display_cancel_read, (void* d)) \
    X(int, wl_display_read_events, (void* d)) \
    X(int, wl_display_get_error, (void* d)) \
    X(void, wl_proxy_marshal, (void* p, uint32_t request, ...)) \
    X(void*, wl_proxy_marshal_constructor_versioned, (void* p, uint32_t request, const way_interface* i, uint32_t version, ...)) \
    X(int, wl_proxy_add_listener, (void* p, void (**f)(void), void* of)) \
    X(uint32_t, wl_proxy_get_version, (void* p)) \
    X(void, wl_proxy_destroy, (void* p))
#define WAY_KNOWN(X) \
    X(registry) X(callback) X(compositor) X(surface) X(region) X(subcompositor) X(subsurface) X(shm) X(shm_pool) X(buffer) \
    X(seat) X(pointer) X(keyboard) X(touch) X(output) X(data_device_manager) X(data_device) X(data_source)
#define WAY_NAMED(name) const way_interface* name;
static struct { WAY_CLIENT(DS_FIELD) WAY_KNOWN(WAY_NAMED) } way;

typedef struct { uint32_t width, height, x, y, delay; } way_image;
typedef struct { unsigned int count; way_image** images; char* name; } way_cursor_of;
#define WAY_CURSOR(X) \
    X(void*, wl_cursor_theme_load, (const char* name, int size, void* shm)) \
    X(way_cursor_of*, wl_cursor_theme_get_cursor, (void* t, const char* name)) \
    X(void*, wl_cursor_image_get_buffer, (way_image* i)) \
    X(void, wl_cursor_theme_destroy, (void* t))
static struct { WAY_CURSOR(DS_FIELD) } way_c;

static void way_open_libraries(void) {
#define DS_INTO way
#define DS_FILE "libwayland-client.so.0"
#define DS_PACKAGE "libwayland-client0"
    void* lib = ds_library(DS_FILE, DS_PACKAGE);
    WAY_CLIENT(DS_LOAD)
#define WAY_LOAD(name) way.name = ds_symbol(lib, "wl_" #name "_interface", DS_FILE, DS_PACKAGE);
    WAY_KNOWN(WAY_LOAD)
#undef DS_INTO
#undef DS_FILE
#undef DS_PACKAGE
}
/* Only where the desktop does not know pointers by their name. */
static void way_open_cursors(void) {
#define DS_INTO way_c
#define DS_FILE "libwayland-cursor.so.0"
#define DS_PACKAGE "libwayland-cursor0"
    void* lib = ds_library(DS_FILE, DS_PACKAGE);
    WAY_CURSOR(DS_LOAD)
#undef DS_INTO
#undef DS_FILE
#undef DS_PACKAGE
}

#define SEND(p, ...) way.wl_proxy_marshal(p, __VA_ARGS__)
/* A request whose first argument is what it makes: that is where the NULL is. */
#define MAKE(p, request, type, ...) way.wl_proxy_marshal_constructor_versioned(p, request, type, way.wl_proxy_get_version(p), __VA_ARGS__)
#define NONE ((void*)NULL)
/* An event of the library calls what stands at its number, and those that come from a newer one than we know are never sent. */
typedef void (*way_call)(void);
#define LISTEN(p, calls, of) way.wl_proxy_add_listener(p, (way_call*)(uintptr_t)calls, of)
static void way_end(void* p, uint32_t request) { SEND(p, request); way.wl_proxy_destroy(p); }
static double way_real(int32_t fixed) { return fixed / 256.0; }

/* ---- What there is. */
typedef struct { void* proxy; uint32_t name; int scale; } way_output;
enum { MOST_OUTPUTS = 16 };
static void* way_display;
static struct {
    void* registry, *compositor, *subcompositor, *shm, *shell, *seat, *decorations, *viewporter, *fractions, *inputs, *devices, *primaries, *shapes, *exporter, *activation, *effects, *blurs;
} way_has;
static way_output way_outputs[MOST_OUTPUTS];
static int way_output_count;

/* Each size that the program was asked for, until it is drawn. */
typedef struct { uint32_t serial; double w, h, above; } way_size;
enum { SIZES = 64 };
/* A panel of `desktop.c`, which is a part of the window or a menu. */
enum { PIECES = 8 };                            /* the shadow has so many surfaces, which show parts of the same memory */
typedef struct { kw_win* window; void* parts[PIECES]; uint8_t* pixels; size_t bytes; int w, h, uses; } way_buffer;     /* only the shadow has more than one part */
typedef struct {
    void* surface, *sub, *viewport, *xdg, *popup;
    way_buffer buffers[3];
    int next;                                   /* the buffer that is drawn now */
    bool is_ready, is_seen, is_held;            /* it may have a picture; it has one; it waits for that of the window */
} way_panel;
typedef struct { void* surface, *sub, *viewport; } way_piece;
enum { FRAMES = 8 };

/* A window. With `ds_lock`. */
struct way_window {
    void* surface, *xdg, *top, *viewport, *decoration, *effect, *blur, *fraction, *exported, *token;
    bool is_configured, is_shown;               /* the desktop has said a size; it has a picture */
    bool is_low;                                /* the desktop says that nobody sees it */
    double free_w, free_h;                      /* its size while the desktop does not say one */
    double given_w, given_h;                    /* what that says, or 0 */
    double room_w, room_h;                      /* what it has room for, or 0 */
    /* What it says next, which counts with `configure` of the xdg-surface. */
    struct { double w, h; bool is_max, is_full, is_active, is_tiled, is_hidden; int mode; } next;      /* `mode` is who draws the title: 1 we, 2 the desktop */
    bool has_layout;                            /* places of panels that go with the next picture */
    int64_t arranged;                           /* the size that they were last made for. Only for the program */
    way_size sizes[SIZES];
    way_panel panels[PANELS];
    way_piece pieces[PIECES];
    void* frames[FRAMES];                       /* what says that a frame is on the screen */
    int frame_count;
    uint32_t under[MOST_OUTPUTS];               /* the screens that it is on, by their names */
    int under_count;
};
static way_window* way_own(void) { return ds_own()->way; }
static int way_whole(double x) { return (int)lround(x); }
static void way_out(void) { way.wl_display_flush(way_display); }

/* ---- Memory that the desktop sees. */
static void way_released(void* of, void* p) {
    (void)p;
    way_buffer* b = of;
    kw_on = b->window;
    pthread_mutex_lock(&ds_lock);
    b->uses--;
    int i = 0;
    while (i < PANELS && !(b >= way_own()->panels[i].buffers && b < way_own()->panels[i].buffers + 3)) i++;
    /* It could not be drawn, since all of them were in use. */
    if (i < PANELS && ds_own()->panels[i].is_new && ds_own()->panels[i].is_shown) ds_draw_soon(i);
    pthread_mutex_unlock(&ds_lock);
}
static void (*const way_buffer_calls[])(void*, void*) = { way_released };
static void way_free_buffer(way_buffer* b) {
    for (int i = 0; i < PIECES; i++) if (b->parts[i]) way_end(b->parts[i], BUFFER_DESTROY);
    if (b->pixels) munmap(b->pixels, b->bytes);
    *b = (way_buffer){ 0 };
}
/* Which part of the picture of the shadow, or how large it is on the screen: `all` long, of which `corner` is each end. */
static void way_piece_box(int piece, int wide, int high, int corner, int box[4]) {
    int k = piece < 4 ? piece : piece + 1, x = k % 3, y = k / 3;
    box[0] = x == 0 ? 0 : x == 1 ? corner : wide - corner;
    box[1] = y == 0 ? 0 : y == 1 ? corner : high - corner;
    box[2] = x == 1 ? wide - 2 * corner : corner;
    box[3] = y == 1 ? high - 2 * corner : corner;
}
static uint8_t* way_pixels(int panel, int w, int h, size_t* bytes_per_row) {
    way_panel* p = &way_own()->panels[panel];
    if (panel != PN_SHADOW && (!p->surface || !p->is_ready)) return NULL;
    int i = 0;
    while (i < 3 && p->buffers[i].uses) i++;
    if (i == 3) return NULL;
    way_buffer* b = &p->buffers[i];
    *bytes_per_row = (size_t)w * 4;
    p->next = i;
    if (b->w == w && b->h == h) return b->pixels;
    way_free_buffer(b);
    /* One more row, since for the desktop a part of the last one is as long as a whole one. */
    size_t bytes = (size_t)w * (size_t)(h + 1) * 4;
    int f = memfd_create("saanru-window", MFD_CLOEXEC);
    void* pixels = MAP_FAILED;
    if (f >= 0 && !ftruncate(f, (off_t)bytes)) pixels = mmap(NULL, bytes, PROT_READ | PROT_WRITE, MAP_SHARED, f, 0);
    if (pixels == MAP_FAILED) { if (f >= 0) close(f); return NULL; }
    void* pool = MAKE(way_has.shm, SHM_CREATE_POOL, way.shm_pool, NONE, f, (int32_t)bytes);
    *b = (way_buffer){ .window = kw_on, .pixels = pixels, .bytes = bytes, .w = w, .h = h };
    for (int k = 0; k < (panel == PN_SHADOW ? PIECES : 1); k++) {
        int box[4] = { 0, 0, w, h };
        if (panel == PN_SHADOW) way_piece_box(k, w, h, w * SHADOW_CORNER / SHADOW_ALL, box);
        b->parts[k] = MAKE(pool, POOL_CREATE_BUFFER, way.buffer, NONE, (box[1] * w + box[0]) * 4, box[2], box[3], w * 4, 0);     /* 0 is BGRA times alpha */
        LISTEN(b->parts[k], way_buffer_calls, b);
    }
    way_end(pool, POOL_DESTROY);
    close(f);
    return b->pixels;
}
static void way_give(void* surface, way_buffer* b, int part) {
    SEND(surface, SURFACE_ATTACH, b->parts[part], 0, 0);
    SEND(surface, SURFACE_DAMAGE, 0, 0, INT32_MAX, INT32_MAX);
    b->uses++;
}
static bool way_is_new_size(void) {
    pthread_mutex_lock(&kw_lock);
    bool is = kw_on->shown_size < kw_on->asked_size;
    pthread_mutex_unlock(&kw_lock);
    return is;
}
static void way_put(int panel) {
    way_panel* p = &way_own()->panels[panel];
    way_buffer* b = &p->buffers[p->next];
    const ds_panel* d = &ds_own()->panels[panel];
    if (panel == PN_SHADOW) {
        for (int i = 0; i < PIECES; i++) { way_give(way_own()->pieces[i].surface, b, i); SEND(way_own()->pieces[i].surface, SURFACE_COMMIT); }
        p->is_seen = true;
        way_own()->has_layout = true;
        way_out();
        return;
    }
    /* What changes together with the size of the window waits for it. */
    if (p->sub && way_is_new_size() && !p->is_held) { SEND(p->sub, SUBSURFACE_SET_SYNC); p->is_held = true; }
    way_give(p->surface, b, 0);
    if (p->viewport) SEND(p->viewport, VIEWPORT_SET_DESTINATION, way_whole(d->w), way_whole(d->h));
    SEND(p->surface, SURFACE_COMMIT);
    p->is_seen = true;
    way_out();
}

/* ---- Where the parts of the window are. Their places count with the next picture of the window. */
static void way_place(int panel) {
    way_panel* p = &way_own()->panels[panel];
    const ds_panel* d = &ds_own()->panels[panel];
    if (!p->sub) return;
    if (!d->is_shown) {
        if (p->is_seen) { SEND(p->surface, SURFACE_ATTACH, NONE, 0, 0); SEND(p->surface, SURFACE_COMMIT); p->is_seen = false; }
        return;
    }
    SEND(p->sub, SUBSURFACE_SET_POSITION, way_whole(d->x), way_whole(d->y));
    if (panel == PN_TOP) {
        /* Between buttons that lie on what the program draws, the pointer is for that. */
        int w = way_whole(d->w), h = way_whole(d->h), l = w, r = 0;
        if (!(ds_above() > 0)) { l = way_whole(ds_buttons_wide(ds_own()->left)); r = way_whole(ds_buttons_wide(ds_own()->right)); }
        void* region = MAKE(way_has.compositor, COMPOSITOR_CREATE_REGION, way.region, NONE);
        if (l) SEND(region, REGION_ADD, 0, 0, l, h);
        if (r) SEND(region, REGION_ADD, w - r, 0, r, h);
        SEND(p->surface, SURFACE_SET_INPUT_REGION, region);
        way_end(region, REGION_DESTROY);
        if (p->is_seen) SEND(p->surface, SURFACE_COMMIT);
    }
    /* One color is as large as it has to be without being drawn again. */
    if (d->color && p->is_seen && p->viewport) { SEND(p->viewport, VIEWPORT_SET_DESTINATION, way_whole(d->w), way_whole(d->h)); SEND(p->surface, SURFACE_COMMIT); }
}
static void way_place_shadow(double w, double h, double above) {
    if (!way_own()->pieces[0].surface) return;
    bool is_shown = ds_own()->panels[PN_SHADOW].is_shown;
    if (!is_shown && way_own()->panels[PN_SHADOW].is_seen) {
        for (int i = 0; i < PIECES; i++) { SEND(way_own()->pieces[i].surface, SURFACE_ATTACH, NONE, 0, 0); SEND(way_own()->pieces[i].surface, SURFACE_COMMIT); }
        way_own()->panels[PN_SHADOW].is_seen = false;
        ds_own()->panels[PN_SHADOW].is_new = true;
    }
    if (!is_shown || !way_own()->panels[PN_SHADOW].is_seen) return;
    int wide = way_whole(w) + 2 * SHADOW_EDGE, high = way_whole(h + above) + 2 * SHADOW_EDGE, in = SHADOW_EDGE - 10;
    for (int i = 0; i < PIECES; i++) {
        int b[4];
        way_piece_box(i, wide, high, SHADOW_CORNER, b);
        if (b[2] < 1) b[2] = 1;
        if (b[3] < 1) b[3] = 1;
        SEND(way_own()->pieces[i].sub, SUBSURFACE_SET_POSITION, b[0] - SHADOW_EDGE, b[1] - SHADOW_EDGE - way_whole(above));
        SEND(way_own()->pieces[i].viewport, VIEWPORT_SET_DESTINATION, b[2], b[3]);
        /* The window can be taken at its edges a little outside of them. */
        int l = b[0] ? 0 : in, t = b[1] ? 0 : in, r = b[0] + b[2] == wide ? b[2] - in : b[2], u = b[1] + b[3] == high ? b[3] - in : b[3];
        void* region = MAKE(way_has.compositor, COMPOSITOR_CREATE_REGION, way.region, NONE);
        SEND(region, REGION_ADD, l, t, r - l, u - t);
        SEND(way_own()->pieces[i].surface, SURFACE_SET_INPUT_REGION, region);
        way_end(region, REGION_DESTROY);
        SEND(way_own()->pieces[i].surface, SURFACE_COMMIT);
    }
}
static void way_layout_now(double w, double h, double above) {
    for (int i = 0; i < PN_MENU; i++) if (i != PN_SHADOW) way_place(i);
    way_place_shadow(w, h, above);
    way_own()->has_layout = false;
}
/* Nothing of that is seen before the window has a picture. If one is on its way for another size, all goes with it. */
static void way_layout(void) {
    way_own()->has_layout = true;
    if (!way_own()->is_shown || way_is_new_size()) return;
    pthread_mutex_lock(&kw_lock);
    double w = kw_on->w, h = kw_on->h;
    pthread_mutex_unlock(&kw_lock);
    way_layout_now(w, h, ds_own()->top.above);
    SEND(way_own()->surface, SURFACE_COMMIT);
    way_out();
}

/* ---- The size of the window. */
/* Asks the program for a picture of this size, which is the answer to `serial` if that is not 0. */
static void way_ask_size(double w, double h, double scale, uint32_t serial) {
    w = fmax(w, 1);
    h = fmax(h, 1);
    ds_own()->top.above = ds_above();
    pthread_mutex_lock(&kw_lock);
    int64_t last = kw_on->asked_size;
    kw_on->w = w;
    kw_on->h = h;
    kw_on->scale = scale;
    kw_on->asked_size++;
    way_size* s = &way_own()->sizes[kw_on->asked_size % SIZES];
    /* One that was never drawn takes its answer with it. */
    if (!serial && last > kw_on->shown_size) serial = way_own()->sizes[last % SIZES].serial;
    *s = (way_size){ serial, w, h, ds_own()->top.above };
    pthread_mutex_unlock(&kw_lock);
    if (!kw_has_event(EV_SIZE, kw_on->number)) ds_push((kw_event){ .kind = EV_SIZE });
}
/* What the program gets of the size that the desktop said, or the one that it had before. */
static void way_fit(double* w, double* h) {
    double above = ds_above();
    *w = way_own()->given_w > 0 ? way_own()->given_w : way_own()->free_w;
    *h = way_own()->given_h > 0 ? way_own()->given_h - above : way_own()->free_h;
}
/* `w` is 0 when only what is above the program is new. */
static void way_resize(double w, double h) {
    double was = ds_own()->top.above, scale = kw_scale_now();
    if (w > 0) { way_own()->free_w = w; way_own()->free_h = h; way_own()->given_w = way_own()->given_h = 0; }
    else if (was == ds_above()) return;
    way_fit(&w, &h);
    way_ask_size(w, h, scale, 0);
}
static void way_set_scale(double scale) {
    if (!(scale > 0.1)) return;
    pthread_mutex_lock(&ds_lock);
    pthread_mutex_lock(&kw_lock);
    bool is_new = scale != kw_on->scale;
    double w = kw_on->w, h = kw_on->h;
    pthread_mutex_unlock(&kw_lock);
    if (is_new) {
        for (int i = 0; i < PANELS; i++) ds_own()->panels[i].is_new = true;
        way_ask_size(w, h, scale, 0);
        for (int i = 0; i < ds_level_count; i++) ds_draw_soon(PN_MENU + i);
    }
    pthread_mutex_unlock(&ds_lock);
}

static void way_configured(void* of, void* p, uint32_t serial) {
    kw_on = of; (void)p;
    pthread_mutex_lock(&ds_lock);
    bool was_ours = ds_own()->top.is_ours, was_active = ds_own()->top.is_active, was_large = ds_own()->top.is_large, was_full = ds_own()->top.is_full;
    ds_own()->top.is_ours = way_own()->next.mode != 2;
    ds_own()->top.is_active = way_own()->next.is_active;
    ds_own()->top.is_full = way_own()->next.is_full;
    ds_own()->top.is_large = way_own()->next.is_max || way_own()->next.is_tiled;
    /* Older desktops never say so, and there it is known by the frames that do not come. */
    if (way_own()->next.is_hidden != way_own()->is_low) ds_hide(way_own()->is_low = way_own()->next.is_hidden);
    way_own()->given_w = way_own()->next.w;
    way_own()->given_h = way_own()->next.h;
    /* It does not begin larger than the screen. */
    if (!way_own()->is_configured && !ds_is_play && way_own()->room_w > 0 && way_own()->room_h > 0) {
        way_own()->free_w = fmin(way_own()->free_w, way_own()->room_w);
        way_own()->free_h = fmin(way_own()->free_h, way_own()->room_h - ds_above());
    }
    double w, h;
    way_fit(&w, &h);
    /* A size that the user gave it stays when it was large in between. */
    if (way_own()->given_w > 0 && way_own()->given_h > 0 && !ds_own()->top.is_large && !ds_own()->top.is_full) { way_own()->free_w = w; way_own()->free_h = h; }
    bool is_other = was_ours != ds_own()->top.is_ours || was_large != ds_own()->top.is_large || was_full != ds_own()->top.is_full;
    if (was_active != ds_own()->top.is_active || is_other) ds_own()->panels[PN_TOP].is_new = ds_own()->panels[PN_SHADOW].is_new = true;
    pthread_mutex_lock(&kw_lock);
    bool is_same = way_own()->is_configured && w == kw_on->w && h == kw_on->h && ds_above() == ds_own()->top.above && !is_other, is_drawn = kw_on->shown_size >= kw_on->asked_size;
    if (is_same && !is_drawn) way_own()->sizes[kw_on->asked_size % SIZES].serial = serial;
    pthread_mutex_unlock(&kw_lock);
    way_own()->is_configured = true;
    if (!is_same) way_ask_size(w, h, kw_scale_now(), serial);
    else if (is_drawn) {
        SEND(way_own()->xdg, XDG_ACK, serial);
        SEND(way_own()->surface, SURFACE_COMMIT);
        if (was_active != ds_own()->top.is_active) ds_changed();
    }
    pthread_mutex_unlock(&ds_lock);
    /* A test is played the same whether the window has the keys or not. */
    if (was_active != way_own()->next.is_active && !ds_is_play) ds_push((kw_event){ .kind = EV_FOCUS, .key = way_own()->next.is_active });
}
static void (*const way_xdg_calls[])(void*, void*, uint32_t) = { way_configured };

static void way_top_configure(void* of, void* p, int32_t w, int32_t h, way_array* states) {
    kw_on = of; (void)p;
    way_own()->next.w = w;
    way_own()->next.h = h;
    way_own()->next.is_max = way_own()->next.is_full = way_own()->next.is_active = way_own()->next.is_tiled = way_own()->next.is_hidden = false;
    for (size_t i = 0; i < states->size / 4; i++) {
        uint32_t s = ((uint32_t*)states->data)[i];
        if (s == 1) way_own()->next.is_max = true;
        if (s == 2) way_own()->next.is_full = true;
        if (s == 4) way_own()->next.is_active = true;
        if (s >= 5 && s <= 8) way_own()->next.is_tiled = true;
        if (s == 9) way_own()->next.is_hidden = true;
    }
}
static void way_top_close(void* of, void* p) { kw_on = of; (void)p; if (kw_on->how.can_close) ds_push((kw_event){ .kind = EV_CLOSE }); }
static void way_top_bounds(void* of, void* p, int32_t w, int32_t h) { kw_on = of; (void)p; way_own()->room_w = w; way_own()->room_h = h; }
static void way_top_can(void* of, void* p, way_array* what) { (void)of; (void)p; (void)what; }
static const way_call way_top_calls[] = { (way_call)way_top_configure, (way_call)way_top_close, (way_call)way_top_bounds, (way_call)way_top_can };

static void way_decorated(void* of, void* p, uint32_t mode) { kw_on = of; (void)p; way_own()->next.mode = (int)mode; }
static void (*const way_decoration_calls[])(void*, void*, uint32_t) = { way_decorated };
static void way_ping(void* of, void* p, uint32_t serial) { (void)of; SEND(p, SHELL_PONG, serial); }
static void (*const way_shell_calls[])(void*, void*, uint32_t) = { way_ping };
static void way_exported(void* of, void* p, const char* handle) {
    kw_on = of; (void)p;
    pthread_mutex_lock(&ds_lock);
    snprintf(ds_own()->parent, sizeof ds_own()->parent, "wayland:%s", handle);
    pthread_mutex_unlock(&ds_lock);
}
static void (*const way_exported_calls[])(void*, void*, const char*) = { way_exported };

/* ---- How many pixels a point has: what the desktop says for the window, or that of the screens under it. */
static void way_scaled(void* of, void* p, uint32_t n) { kw_on = of; (void)p; way_set_scale(n / 120.0); }
static void (*const way_fraction_calls[])(void*, void*, uint32_t) = { way_scaled };
static void way_scale_by_outputs(void) {
    if (way_has.fractions) return;
    int most = 0, any = 1;
    for (int i = 0; i < way_output_count; i++) {
        for (int k = 0; k < way_own()->under_count; k++) if (way_own()->under[k] == way_outputs[i].name && way_outputs[i].scale > most) most = way_outputs[i].scale;
        if (way_outputs[i].scale > any) any = way_outputs[i].scale;
    }
    way_set_scale(most ? most : any);
}
/* A screen is another one, for all windows. */
static void way_scale_all(void) {
    for (size_t i = 0; i < ds_all_count; i++) if (ds_all[i]->way) { kw_on = ds_all[i]->of; way_scale_by_outputs(); }
}
static void way_leave_output(uint32_t name) {
    way_window* w = way_own();
    for (int k = 0; k < w->under_count; k++) if (w->under[k] == name) { w->under[k] = w->under[--w->under_count]; return; }
}
static void way_over(void* output, bool is_under) {
    for (int i = 0; i < way_output_count; i++) {
        if (way_outputs[i].proxy != output) continue;
        way_leave_output(way_outputs[i].name);
        if (is_under && way_own()->under_count < MOST_OUTPUTS) way_own()->under[way_own()->under_count++] = way_outputs[i].name;
    }
    way_scale_by_outputs();
}
static void way_surface_enter(void* of, void* p, void* output) { kw_on = of; (void)p; way_over(output, true); }
static void way_surface_leave(void* of, void* p, void* output) { kw_on = of; (void)p; way_over(output, false); }
static void way_surface_scale(void* of, void* p, int32_t n) { kw_on = of; (void)p; if (!way_has.fractions) way_set_scale(n); }
static void way_surface_turn(void* of, void* p, uint32_t n) { (void)of; (void)p; (void)n; }
static const way_call way_surface_calls[] = { (way_call)way_surface_enter, (way_call)way_surface_leave, (way_call)way_surface_scale, (way_call)way_surface_turn };
static void way_output_where(void* of, void* p, int32_t x, int32_t y, int32_t w, int32_t h, int32_t s, const char* a, const char* b, int32_t t) { (void)of; (void)p; (void)x; (void)y; (void)w; (void)h; (void)s; (void)a; (void)b; (void)t; }
static void way_output_mode(void* of, void* p, uint32_t f, int32_t w, int32_t h, int32_t r) { (void)of; (void)p; (void)f; (void)w; (void)h; (void)r; }
static void way_output_done(void* of, void* p) { (void)of; (void)p; way_scale_all(); }
static void way_output_scale(void* of, void* p, int32_t n) { (void)of; for (int i = 0; i < way_output_count; i++) if (way_outputs[i].proxy == p) way_outputs[i].scale = n; }
static void way_output_name(void* of, void* p, const char* s) { (void)of; (void)p; (void)s; }
static const way_call way_output_calls[] = { (way_call)way_output_where, (way_call)way_output_mode, (way_call)way_output_done, (way_call)way_output_scale, (way_call)way_output_name, (way_call)way_output_name };

/* ---- A frame of the program. */
static void way_on_the_screen(void* of, void* p, uint32_t time) {
    kw_on = of; (void)time;
    way_window* w = way_own();
    pthread_mutex_lock(&ds_lock);
    for (int i = 0; i < w->frame_count; i++) if (w->frames[i] == p) { w->frames[i] = w->frames[--w->frame_count]; break; }
    pthread_mutex_unlock(&ds_lock);
    way.wl_proxy_destroy(p);
    ds_frame_is_seen();
}
static void (*const way_frame_calls[])(void*, void*, uint32_t) = { way_on_the_screen };
static void way_frame(int64_t size_number) {
    pthread_mutex_lock(&ds_lock);
    ds_wait_for_frames();
    if (size_number != way_own()->arranged) { way_own()->arranged = size_number; ds_arrange(); }
    pthread_mutex_unlock(&ds_lock);
}
static void way_set_blur(int w, int h) {
    if (!kw_on->how.glass || !(way_own()->effect || way_has.blurs)) return;
    void* region = MAKE(way_has.compositor, COMPOSITOR_CREATE_REGION, way.region, NONE);
    SEND(region, REGION_ADD, 0, 0, w, h);
    if (way_own()->effect) SEND(way_own()->effect, EFFECT_SET_BLUR, region);
    else {
        if (!way_own()->blur) way_own()->blur = MAKE(way_has.blurs, BLURS_CREATE, &org_kde_kwin_blur, NONE, way_own()->surface);
        SEND(way_own()->blur, BLUR_SET_REGION, region);
        SEND(way_own()->blur, BLUR_COMMIT);
    }
    way_end(region, REGION_DESTROY);
}
/* All that belongs to the size of the picture that comes next. */
static void way_shows(int64_t size_number) {
    pthread_mutex_lock(&kw_lock);
    bool is_new = size_number > kw_on->shown_size || !way_own()->is_shown;
    way_size s = way_own()->sizes[size_number % SIZES];
    way_own()->sizes[size_number % SIZES].serial = 0;
    double scale = kw_on->scale;
    pthread_mutex_unlock(&kw_lock);
    if (is_new) {
        int w = way_whole(s.w), h = way_whole(s.h), up = way_whole(s.above);
        if (s.serial) SEND(way_own()->xdg, XDG_ACK, s.serial);
        SEND(way_own()->xdg, XDG_SET_GEOMETRY, 0, -up, w, h + up);
        SEND(way_own()->top, TOP_SET_MIN_SIZE, kw_on->how.can_resize ? way_whole(kw_on->how.least_w) : w, (kw_on->how.can_resize ? way_whole(kw_on->how.least_h) : h) + up);
        if (!kw_on->how.can_resize) SEND(way_own()->top, TOP_SET_MAX_SIZE, w, h + up);
        if (way_own()->viewport) SEND(way_own()->viewport, VIEWPORT_SET_DESTINATION, w, h);
        else SEND(way_own()->surface, SURFACE_SET_BUFFER_SCALE, way_whole(scale));
        if (!kw_on->how.glass) {
            void* region = MAKE(way_has.compositor, COMPOSITOR_CREATE_REGION, way.region, NONE);
            SEND(region, REGION_ADD, 0, 0, w, h);
            SEND(way_own()->surface, SURFACE_SET_OPAQUE_REGION, region);
            way_end(region, REGION_DESTROY);
        }
        way_set_blur(w, h);
        way_layout_now(s.w, s.h, s.above);
    } else if (way_own()->has_layout) way_layout_now(s.w, s.h, s.above);
    /* A window that nobody sees can have many of them. Only the last ones count. */
    if (way_own()->frame_count == FRAMES) {
        way.wl_proxy_destroy(way_own()->frames[0]);
        memmove(way_own()->frames, way_own()->frames + 1, (size_t)(--way_own()->frame_count) * sizeof(void*));
    }
    void* done = MAKE(way_own()->surface, SURFACE_FRAME, way.callback, NONE);
    LISTEN(done, way_frame_calls, kw_on);
    way_own()->frames[way_own()->frame_count++] = done;
    ds_frame_goes();
}
static void way_show_caret(void);
static void way_shown(void) {
    way_own()->is_shown = true;
    for (int i = 0; i < PN_MENU; i++) if (way_own()->panels[i].is_held) { SEND(way_own()->panels[i].sub, SUBSURFACE_SET_DESYNC); way_own()->panels[i].is_held = false; }
    way_show_caret();
    way_out();
    ds_frame_went();
}

/* ---- Menus. */
static void way_popup_configure(void* of, void* p, int32_t x, int32_t y, int32_t w, int32_t h) {
    (void)p; (void)w;
    kw_on = ds_menu_of;
    int level = (int)(intptr_t)of;
    pthread_mutex_lock(&ds_lock);
    if (level < ds_level_count && h > 0) { ds_fit_level(level, h); ds_place_level(level, x, y); }
    pthread_mutex_unlock(&ds_lock);
}
static void way_popup_done(void* of, void* p) {
    (void)of; (void)p;
    pthread_mutex_lock(&ds_lock);
    ds_close_menu();
    way_out();
    pthread_mutex_unlock(&ds_lock);
}
static void way_popup_moved(void* of, void* p, uint32_t token) { (void)of; (void)p; (void)token; }
static const way_call way_popup_calls[] = { (way_call)way_popup_configure, (way_call)way_popup_done, (way_call)way_popup_moved };
static void way_popup_ready(void* of, void* p, uint32_t serial) {
    int level = (int)(intptr_t)of;
    kw_on = ds_menu_of;
    pthread_mutex_lock(&ds_lock);
    SEND(p, XDG_ACK, serial);
    if (level < ds_level_count) {
        way_panel* q = &way_own()->panels[PN_MENU + level];
        SEND(q->xdg, XDG_SET_GEOMETRY, MENU_EDGE, MENU_EDGE, way_whole(ds_levels[level].w), way_whole(ds_levels[level].seen));
        q->is_ready = true;
        ds_own()->panels[PN_MENU + level].is_shown = true;
        ds_draw_soon(PN_MENU + level);
    }
    pthread_mutex_unlock(&ds_lock);
}
static void (*const way_popup_xdg_calls[])(void*, void*, uint32_t) = { way_popup_ready };

/* ---- What the user does: `input.c` knows what it means. Only for the main thread, but for `last_serial`. */
static struct {
    void* pointer, *keyboard, *touch, *shape;
    int piece;                                  /* which piece of the shadow the pointer is over */
    uint32_t enter_serial;
    uint32_t press_serial, last_serial;         /* of a button or key that went down, and of either that did anything */
    /* What came since the last `frame`. */
    double axis[2];
    int steps[2], source;                       /* in 1/120 of a click; 0 wheel, 1 fingers */
    bool has_steps[2], stops, has_axis;
    void* cursor_surface, *theme;
    int theme_size;
} way_in;

/* The window that has this surface is `kw_on` from now on, and this is what it is there. The pointer can also leave one that is gone. */
static int way_what_of(void* surface) {
    if (surface == way_own()->surface) return ON_WINDOW;
    for (int i = 0; i < PANELS; i++) if (way_own()->panels[i].surface == surface) return i;
    for (int i = 0; i < PIECES; i++) if (way_own()->pieces[i].surface == surface) { way_in.piece = i; return ON_EDGE; }
    return ON_NOTHING;
}
static int way_what(void* surface) {
    for (size_t i = 0; surface && i < ds_all_count; i++) {
        kw_on = ds_all[i]->of;
        int what = way_own() ? way_what_of(surface) : ON_NOTHING;
        if (what != ON_NOTHING) return what;
    }
    kw_on = &kw_first;
    return ON_NOTHING;
}
static void way_go_to(double x, double y) {
    if (in_at.on == ON_EDGE) {
        int k = way_in.piece < 4 ? way_in.piece : way_in.piece + 1, a = k % 3, b = k / 3, in = SHADOW_CORNER - SHADOW_EDGE;
        x += a == 0 ? -SHADOW_EDGE : a == 1 ? in : ds_own()->top.wide - in;
        y += b == 0 ? -SHADOW_EDGE : b == 1 ? in : kw_height() + ds_own()->top.above - in;
    }
    in_at.x = x;
    in_at.y = y;
}
static void way_cursor(int c) {
    if (!way_in.pointer) return;
    if (!in_cursors[c].shape) { SEND(way_in.pointer, POINTER_SET_CURSOR, way_in.enter_serial, NONE, 0, 0); return; }
    if (way_in.shape) { SEND(way_in.shape, SHAPE_SET, way_in.enter_serial, (uint32_t)in_cursors[c].shape); return; }
    int scale = (int)ceil(kw_scale_now()), size = ds_set.cursor_size;
    if (getenv("XCURSOR_SIZE") && atoi(getenv("XCURSOR_SIZE")) > 0) size = atoi(getenv("XCURSOR_SIZE"));
    if (!way_in.cursor_surface) {
        way_open_cursors();
        way_in.cursor_surface = MAKE(way_has.compositor, COMPOSITOR_CREATE_SURFACE, way.surface, NONE);
    }
    if (!way_in.theme || way_in.theme_size != size * scale) {
        const char* name = getenv("XCURSOR_THEME");
        void* old = way_in.theme;
        way_in.theme = way_c.wl_cursor_theme_load(name ? name : ds_set.cursor_theme[0] ? ds_set.cursor_theme : NULL, size * scale, way_has.shm);
        way_in.theme_size = size * scale;
        if (old) way_c.wl_cursor_theme_destroy(old);
    }
    way_cursor_of* found = NULL;
    for (int i = 0; i < 3 && way_in.theme && !found && in_cursors[c].names[i]; i++) found = way_c.wl_cursor_theme_get_cursor(way_in.theme, in_cursors[c].names[i]);
    if (!found && way_in.theme) found = way_c.wl_cursor_theme_get_cursor(way_in.theme, "left_ptr");
    if (!found || !found->count) return;
    way_image* i = found->images[0];
    /* A picture whose size is no multiple of the scale is an error. */
    if (i->width % (uint32_t)scale || i->height % (uint32_t)scale) scale = 1;
    SEND(way_in.cursor_surface, SURFACE_SET_BUFFER_SCALE, scale);
    SEND(way_in.cursor_surface, SURFACE_ATTACH, way_c.wl_cursor_image_get_buffer(i), 0, 0);
    SEND(way_in.cursor_surface, SURFACE_DAMAGE, 0, 0, INT32_MAX, INT32_MAX);
    SEND(way_in.cursor_surface, SURFACE_COMMIT);
    SEND(way_in.pointer, POINTER_SET_CURSOR, way_in.enter_serial, way_in.cursor_surface, (int32_t)i->x / scale, (int32_t)i->y / scale);
}

/* With `ds_lock`. */
static void way_act(int what, int edges) {
    if (!way_has.seat) return;
    if (what == DO_MOVE && in_at.down & 1) SEND(way_own()->top, TOP_MOVE, way_has.seat, way_in.press_serial);
    if (what == DO_RESIZE) SEND(way_own()->top, TOP_RESIZE, way_has.seat, way_in.press_serial, (uint32_t)edges);
    if (what == DO_MAXIMIZE) SEND(way_own()->top, way_own()->next.is_max ? TOP_UNSET_MAXIMIZED : TOP_SET_MAXIMIZED);
    if (what == DO_MINIMIZE) SEND(way_own()->top, TOP_SET_MINIMIZED);
    if (what == DO_WINDOW_MENU) SEND(way_own()->top, TOP_SHOW_MENU, way_has.seat, way_in.press_serial, way_whole(in_at.x + (in_at.on >= 0 ? ds_own()->panels[in_at.on].x : 0)), way_whole(in_at.y + (in_at.on >= 0 ? ds_own()->panels[in_at.on].y + ds_own()->top.above : 0)));
}

static void way_pointer_enter(void* of, void* p, uint32_t serial, void* surface, int32_t x, int32_t y) {
    (void)of; (void)p;
    way_in.enter_serial = serial;
    pthread_mutex_lock(&ds_lock);
    in_at.on = way_what(surface);
    in_at.of = kw_on;
    way_go_to(way_real(x), way_real(y));
    in_set_cursor();
    pthread_mutex_unlock(&ds_lock);
    in_pointed();
}
static void way_pointer_leave(void* of, void* p, uint32_t serial, void* surface) {
    (void)of; (void)p; (void)serial;
    pthread_mutex_lock(&ds_lock);
    bool is_it = !surface || (way_what(surface) == in_at.on && in_at.of == kw_on);
    pthread_mutex_unlock(&ds_lock);
    /* With Alt the desktop may have moved the window. */
    in_alt_alone = false;
    if (is_it) { ds_glide_stop(); in_left(); }
}
static void way_pointer_motion(void* of, void* p, uint32_t time, int32_t x, int32_t y) {
    kw_on = in_at.of; (void)of; (void)p; (void)time;
    way_go_to(way_real(x), way_real(y));
    in_pointed();
}
static void way_pointer_button(void* of, void* p, uint32_t serial, uint32_t time, uint32_t button, uint32_t state) {
    kw_on = in_at.of; (void)of; (void)p; (void)time;
    int which = button == 0x110 ? 0 : button == 0x111 ? 1 : button == 0x112 ? 2 : -1;
    pthread_mutex_lock(&ds_lock);
    way_in.last_serial = serial;
    if (state) way_in.press_serial = serial;
    pthread_mutex_unlock(&ds_lock);
    if (which >= 0) in_press(which, state);
}
static void way_scrolled(void) {
    kw_on = in_at.of;
    double by[2];
    bool is_wheel = way_in.source != 1;
    for (int i = 0; i < 2; i++) by[i] = way_in.has_steps[i] ? way_in.steps[i] / 120.0 * 24 : is_wheel && way_in.source == 0 ? way_in.axis[i] / 10 * 24 : way_in.axis[i];
    if (way_in.has_axis) in_scroll(by[1], by[0], is_wheel);
    if (way_in.stops && !is_wheel) in_scroll_ends();
    way_in.has_steps[0] = way_in.has_steps[1] = way_in.stops = way_in.has_axis = false;
    way_in.axis[0] = way_in.axis[1] = 0;
    way_in.steps[0] = way_in.steps[1] = way_in.source = 0;
}
static void way_pointer_axis(void* of, void* p, uint32_t time, uint32_t axis, int32_t value) {
    (void)of; (void)time;
    if (axis > 1) return;
    way_in.axis[axis] += way_real(value);
    way_in.has_axis = true;
    if (way.wl_proxy_get_version(p) < 5) way_scrolled();
}
static void way_pointer_frame(void* of, void* p) { (void)of; (void)p; if (way_in.has_axis || way_in.stops) way_scrolled(); }
/* 0 a wheel, 1 fingers, 2 something else that has no steps, 3 a wheel that is pushed aside. */
static void way_pointer_source(void* of, void* p, uint32_t source) { (void)of; (void)p; way_in.source = source == 3 ? 0 : (int)source; }
static void way_pointer_stop(void* of, void* p, uint32_t time, uint32_t axis) { (void)of; (void)p; (void)time; (void)axis; way_in.stops = true; }
static void way_pointer_step(void* of, void* p, uint32_t axis, int32_t n) { (void)of; (void)p; if (axis < 2) { way_in.steps[axis] += n * 120; way_in.has_steps[axis] = true; } }
static void way_pointer_part(void* of, void* p, uint32_t axis, int32_t n) { (void)of; (void)p; if (axis < 2) { way_in.steps[axis] += n; way_in.has_steps[axis] = true; } }
static void way_pointer_way(void* of, void* p, uint32_t axis, uint32_t n) { (void)of; (void)p; (void)axis; (void)n; }
static const way_call way_pointer_calls[] = { (way_call)way_pointer_enter, (way_call)way_pointer_leave, (way_call)way_pointer_motion, (way_call)way_pointer_button, (way_call)way_pointer_axis, (way_call)way_pointer_frame,
    (way_call)way_pointer_source, (way_call)way_pointer_stop, (way_call)way_pointer_step, (way_call)way_pointer_part, (way_call)way_pointer_way };

static void way_touch_down(void* of, void* p, uint32_t serial, uint32_t time, void* surface, int32_t id, int32_t x, int32_t y) {
    (void)of; (void)p; (void)time;
    if (in_finger.is_down && !in_finger.is_up) return;
    pthread_mutex_lock(&ds_lock);
    way_in.press_serial = way_in.last_serial = serial;
    int on = way_what(surface);
    pthread_mutex_unlock(&ds_lock);
    in_finger_down(id, on, way_real(x), way_real(y));
}
static void way_touch_up(void* of, void* p, uint32_t serial, uint32_t time, int32_t id) { (void)of; (void)p; (void)serial; (void)time; in_finger_up(id); }
static void way_touch_motion(void* of, void* p, uint32_t time, int32_t id, int32_t x, int32_t y) { (void)of; (void)p; (void)time; in_finger_moves(id, way_real(x), way_real(y)); }
static void way_touch_frame(void* of, void* p) { (void)of; (void)p; }
static void way_touch_cancel(void* of, void* p) { (void)of; (void)p; in_finger_gone(); }
static void way_touch_shape(void* of, void* p, int32_t id, int32_t a, int32_t b) { (void)of; (void)p; (void)id; (void)a; (void)b; }
static void way_touch_turn(void* of, void* p, int32_t id, int32_t a) { (void)of; (void)p; (void)id; (void)a; }
static const way_call way_touch_calls[] = { (way_call)way_touch_down, (way_call)way_touch_up, (way_call)way_touch_motion, (way_call)way_touch_frame, (way_call)way_touch_cancel, (way_call)way_touch_shape, (way_call)way_touch_turn };

/* ---- Keys. */
static struct {
    double rate, delay;                         /* how often a key that stays down comes again, and after what time */
    uint32_t held;                              /* the one that does, or 0 */
    kw_win* of;                                 /* the window that has the keys */
} way_keys = { .rate = 25, .delay = 0.6, .of = &kw_first };
static void way_repeat(void* of) {
    (void)of;
    if (!way_keys.held) return;
    ds_after(1 / way_keys.rate, way_repeat, NULL);
    in_key(way_keys.held, true);
}
static void way_keymap(void* of, void* p, uint32_t format, int32_t f, uint32_t size) {
    (void)of; (void)p;
    char* s = format == 1 ? mmap(NULL, size, PROT_READ, MAP_PRIVATE, f, 0) : MAP_FAILED;
    close(f);
    if (s == MAP_FAILED) return;
    in_take_map(in_x.xkb_keymap_new_from_string(in_keys.context, s, 1, 0));
    munmap(s, size);
}
static void way_keyboard_enter(void* of, void* p, uint32_t serial, void* surface, way_array* down) {
    (void)of; (void)p; (void)serial; (void)down;
    pthread_mutex_lock(&ds_lock);
    way_what(surface);
    pthread_mutex_unlock(&ds_lock);
    way_keys.of = kw_on;
}
static void way_keyboard_leave(void* of, void* p, uint32_t serial, void* surface) {
    (void)of; (void)p; (void)serial; (void)surface;
    way_keys.held = 0;
    in_alt_alone = false;
    ds_stop_all(way_repeat);
}
static void way_keyboard_key(void* of, void* p, uint32_t serial, uint32_t time, uint32_t key, uint32_t state) {
    (void)of; (void)p; (void)time;
    key += 8;
    if (!in_keys.state) return;
    kw_on = way_keys.of;
    pthread_mutex_lock(&ds_lock);
    way_in.last_serial = serial;
    if (state) way_in.press_serial = serial;
    pthread_mutex_unlock(&ds_lock);
    if (!state && key == way_keys.held) { way_keys.held = 0; ds_stop_all(way_repeat); }
    if (state && way_keys.rate > 0 && in_x.xkb_keymap_key_repeats(in_keys.map, key)) { way_keys.held = key; ds_after(way_keys.delay, way_repeat, NULL); }
    in_key(key, state);
}
static void way_keyboard_mods(void* of, void* p, uint32_t serial, uint32_t down, uint32_t latched, uint32_t locked, uint32_t group) {
    (void)of; (void)p; (void)serial;
    if (in_keys.state) in_x.xkb_state_update_mask(in_keys.state, down, latched, locked, 0, 0, group);
}
static void way_keyboard_repeat(void* of, void* p, int32_t rate, int32_t delay) { (void)of; (void)p; way_keys.rate = rate; way_keys.delay = delay / 1000.0; }
static const way_call way_keyboard_calls[] = { (way_call)way_keymap, (way_call)way_keyboard_enter, (way_call)way_keyboard_leave, (way_call)way_keyboard_key, (way_call)way_keyboard_mods, (way_call)way_keyboard_repeat };

/* ---- Input methods. */
static struct {
    void* proxy;
    kw_win* of;                                 /* the window that it is about */
    bool is_there, is_on;                       /* the keys are for this window; it is told that there is a text */
    int x, y, w, h;
    char* marked, *typed;                       /* what comes with the next `done` */
} way_text = { .of = &kw_first };
/* Tells where the caret is, if a text has the focus. From any thread, with `ds_lock`. */
static void way_show_caret(void) {
    if (!way_text.proxy || !way_text.is_there || way_text.of != kw_on) return;
    pthread_mutex_lock(&kw_lock);
    bool is_typing = kw_on->can_do & 8;
    int x = way_whole(ds_own()->caret.x), y = way_whole(ds_own()->caret.y), w = way_whole(ds_own()->caret.w), h = way_whole(ds_own()->caret.h);
    pthread_mutex_unlock(&kw_lock);
    is_typing &= !ds_level_count && !ds_own()->asked;
    bool is_new = is_typing && !way_text.is_on, is_moved = x != way_text.x || y != way_text.y || w != way_text.w || h != way_text.h;
    if (!is_typing && way_text.is_on) { SEND(way_text.proxy, INPUT_DISABLE); SEND(way_text.proxy, INPUT_COMMIT); }
    way_text.is_on = is_typing;
    if (!is_new && !(is_typing && is_moved)) return;
    if (is_new) SEND(way_text.proxy, INPUT_ENABLE);
    SEND(way_text.proxy, INPUT_SET_RECTANGLE, x, y, w > 0 ? w : 1, h > 0 ? h : 1);
    SEND(way_text.proxy, INPUT_COMMIT);
    way_text.x = x;
    way_text.y = y;
    way_text.w = w;
    way_text.h = h;
}
static void way_text_enter(void* of, void* p, void* surface) {
    (void)of; (void)p;
    pthread_mutex_lock(&ds_lock);
    way_what(surface);
    way_text.of = kw_on;
    way_text.is_there = true;
    way_text.is_on = false;
    way_show_caret();
    pthread_mutex_unlock(&ds_lock);
}
static void way_text_leave(void* of, void* p, void* surface) {
    (void)of; (void)surface;
    pthread_mutex_lock(&ds_lock);
    if (way_text.is_on) { SEND(p, INPUT_DISABLE); SEND(p, INPUT_COMMIT); }
    way_text.is_there = way_text.is_on = false;
    pthread_mutex_unlock(&ds_lock);
    kw_on = way_text.of;
    in_marks(NULL);
}
static void way_text_marked(void* of, void* p, const char* s, int32_t from, int32_t to) { (void)of; (void)p; (void)from; (void)to; free(way_text.marked); way_text.marked = s ? strdup(s) : NULL; }
static void way_text_typed(void* of, void* p, const char* s) { (void)of; (void)p; free(way_text.typed); way_text.typed = s ? strdup(s) : NULL; }
static void way_text_delete(void* of, void* p, uint32_t before, uint32_t after) { (void)of; (void)p; (void)before; (void)after; }
static void way_text_done(void* of, void* p, uint32_t serial) {
    (void)of; (void)p; (void)serial;
    kw_on = way_text.of;
    char* typed = way_text.typed, *marked = way_text.marked;
    way_text.typed = way_text.marked = NULL;
    in_writes(typed);
    in_marks(marked);
}
static const way_call way_text_calls[] = { (way_call)way_text_enter, (way_call)way_text_leave, (way_call)way_text_marked, (way_call)way_text_typed, (way_call)way_text_delete, (way_call)way_text_done };

/* ---- The clipboard, and what is selected with the mouse: 0 and 1 of what follows. */
typedef struct { int uses; size_t n; char text[]; } way_copied;     /* `uses` with `ds_lock` */
typedef struct { void* proxy; int mime; bool is_primary, has_files; } way_offer;     /* `mime` is the best of those below, or -1 */
static const char* const way_mimes[] = { "text/plain;charset=utf-8", "UTF8_STRING", "text/plain", "TEXT", "STRING" };
enum { MIMES = sizeof way_mimes / sizeof *way_mimes };
static struct { void* device, *source; way_copied* own; way_offer* offer; } way_board[2];
static way_offer* way_offered[8], *way_dragged;       /* those that nobody has said what they are for */

static void way_drop_copied(way_copied* c) { if (c && !--c->uses) free(c); }
typedef struct { int f; way_copied* what; } way_sent;
/* Who reads can be slow, or stop to do so. */
static void* way_send_all(void* of) {
    way_sent* s = of;
    sigset_t set;
    sigemptyset(&set);
    sigaddset(&set, SIGPIPE);
    pthread_sigmask(SIG_BLOCK, &set, NULL);
    fcntl(s->f, F_SETFL, fcntl(s->f, F_GETFL) | O_NONBLOCK);
    for (size_t at = 0; at < s->what->n;) {
        struct pollfd f = { .fd = s->f, .events = POLLOUT };
        int is = poll(&f, 1, 10000);
        if (is < 0 && errno == EINTR) continue;
        ssize_t n = is > 0 ? write(s->f, s->what->text + at, s->what->n - at) : -1;
        if (n < 0 && is > 0 && (errno == EAGAIN || errno == EINTR)) continue;
        if (n <= 0) break;
        at += (size_t)n;
    }
    close(s->f);
    pthread_mutex_lock(&ds_lock);
    way_drop_copied(s->what);
    pthread_mutex_unlock(&ds_lock);
    free(s);
    return NULL;
}
static void way_source_send(void* of, void* p, const char* mime, int32_t f) {
    (void)p; (void)mime;
    int k = (int)(intptr_t)of;
    way_sent* s = malloc(sizeof *s);
    pthread_t t;
    if (!s) abort();
    pthread_mutex_lock(&ds_lock);
    way_copied* c = way_board[k].own;
    if (c) c->uses++;
    pthread_mutex_unlock(&ds_lock);
    *s = (way_sent){ f, c };
    if (c && !pthread_create(&t, NULL, way_send_all, s)) { pthread_detach(t); return; }
    close(f);
    free(s);
    pthread_mutex_lock(&ds_lock);
    way_drop_copied(c);
    pthread_mutex_unlock(&ds_lock);
}
static void way_source_gone(void* of, void* p) {
    int k = (int)(intptr_t)of;
    pthread_mutex_lock(&ds_lock);
    if (way_board[k].source == p) {
        way_board[k].source = NULL;
        way_drop_copied(way_board[k].own);
        way_board[k].own = NULL;
    }
    way_end(p, k ? PRIMARY_SOURCE_DESTROY : SOURCE_DESTROY);
    pthread_mutex_unlock(&ds_lock);
}
static void way_source_target(void* of, void* p, const char* mime) { (void)of; (void)p; (void)mime; }
static void way_source_dropped(void* of, void* p) { (void)of; (void)p; }
static void way_source_action(void* of, void* p, uint32_t n) { (void)of; (void)p; (void)n; }
static const way_call way_source_calls[] = { (way_call)way_source_target, (way_call)way_source_send, (way_call)way_source_gone, (way_call)way_source_dropped, (way_call)way_source_dropped, (way_call)way_source_action };
static const way_call way_primary_source_calls[] = { (way_call)way_source_send, (way_call)way_source_gone };

/* From the thread of the program. */
static void way_copy(const char* p, size_t n, bool is_primary) {
    way_copied* c = malloc(sizeof *c + n);
    if (!c) abort();
    c->uses = 1;
    c->n = n;
    memcpy(c->text, p, n);
    pthread_mutex_lock(&ds_lock);
    void* maker = is_primary ? way_has.primaries : way_has.devices;
    way_drop_copied(way_board[is_primary].own);
    way_board[is_primary].own = c;
    way_board[is_primary].source = NULL;        /* an old one goes when the desktop says that it is over */
    if (maker && way_board[is_primary].device) {
        void* s = MAKE(maker, is_primary ? PRIMARIES_CREATE_SOURCE : DEVICES_CREATE_SOURCE, is_primary ? &zwp_primary_selection_source_v1 : way.data_source, NONE);
        LISTEN(s, (is_primary ? way_primary_source_calls : way_source_calls), (void*)(intptr_t)is_primary);
        for (int i = 0; i < MIMES; i++) SEND(s, is_primary ? PRIMARY_SOURCE_OFFER : SOURCE_OFFER, way_mimes[i]);
        SEND(way_board[is_primary].device, is_primary ? PRIMARY_DEVICE_SET_SELECTION : DEVICE_SET_SELECTION, s, way_in.last_serial);
        way_board[is_primary].source = s;
        way_out();
    }
    pthread_mutex_unlock(&ds_lock);
}
static bool way_has_text(void) { return way_board[0].own || (way_board[0].offer && way_board[0].offer->mime >= 0); }
/* All that comes out of this end of a pipe, from malloc and with a 0 behind it. Who does not say anything for two seconds is not waited for
   any longer. */
static char* way_read(int from, size_t* count) {
    size_t n = 0, room = 4096;
    char* text = malloc(room);
    if (!text) abort();
    for (;;) {
        struct pollfd f = { .fd = from, .events = POLLIN };
        int is = poll(&f, 1, 2000);
        if (is < 0 && errno == EINTR) continue;
        if (is <= 0) break;
        if (n + 1 >= room) { room *= 2; text = realloc(text, room); if (!text) abort(); }
        ssize_t got = read(from, text + n, room - n - 1);
        if (got < 0 && (errno == EAGAIN || errno == EINTR)) continue;
        if (got <= 0) break;
        n += (size_t)got;
    }
    close(from);
    text[n] = 0;
    *count = n;
    return text;
}
static char* way_paste(bool is_primary) {
    pthread_mutex_lock(&ds_lock);
    way_copied* own = way_board[is_primary].own;
    way_offer* o = way_board[is_primary].offer;
    char* text = own ? strndup(own->text, own->n) : NULL;
    int ends[2] = { -1, -1 };
    if (!own && o && o->mime >= 0 && !pipe2(ends, O_CLOEXEC | O_NONBLOCK)) {
        SEND(o->proxy, is_primary ? PRIMARY_OFFER_RECEIVE : OFFER_RECEIVE, way_mimes[o->mime], ends[1]);
        way_out();
        close(ends[1]);
    }
    pthread_mutex_unlock(&ds_lock);
    if (ends[0] < 0) return text;
    size_t n;
    return way_read(ends[0], &n);
}

static void way_offer_mime(void* of, void* p, const char* mime) {
    (void)p;
    way_offer* o = of;
    for (int i = 0; i < MIMES; i++) if (!strcmp(mime, way_mimes[i]) && (o->mime < 0 || i < o->mime)) o->mime = i;
    o->has_files |= !strcmp(mime, "text/uri-list");
}
static void way_offer_actions(void* of, void* p, uint32_t n) { (void)of; (void)p; (void)n; }
static const way_call way_offer_calls[] = { (way_call)way_offer_mime, (way_call)way_offer_actions, (way_call)way_offer_actions };
static void way_drop_offer(way_offer* o) {
    if (!o) return;
    way_end(o->proxy, o->is_primary ? PRIMARY_OFFER_DESTROY : OFFER_DESTROY);
    free(o);
}
static void way_offer_new(void* of, void* p, void* proxy) {
    (void)p;
    way_offer* o = malloc(sizeof *o);
    if (!o) abort();
    *o = (way_offer){ .proxy = proxy, .mime = -1, .is_primary = of != NULL };
    LISTEN(proxy, way_offer_calls, o);
    /* Each of them is told at once what it is for, so there are never many. */
    way_drop_offer(way_offered[7]);
    memmove(way_offered + 1, way_offered, 7 * sizeof *way_offered);
    way_offered[0] = o;
}
static way_offer* way_take_offer(void* proxy) {
    for (int i = 0; i < 8; i++) if (way_offered[i] && way_offered[i]->proxy == proxy) { way_offer* o = way_offered[i]; way_offered[i] = NULL; return o; }
    return NULL;
}
static void way_selection(void* of, void* p, void* proxy) {
    (void)p;
    int k = of != NULL;
    pthread_mutex_lock(&ds_lock);
    way_drop_offer(way_board[k].offer);
    way_board[k].offer = proxy ? way_take_offer(proxy) : NULL;
    pthread_mutex_unlock(&ds_lock);
}
/* Files that are dragged over the window: carry.c. */
static void way_drag_enter(void* of, void* p, uint32_t serial, void* surface, int32_t x, int32_t y, void* proxy), way_drag_leave(void* of, void* p);
static void way_drag_motion(void* of, void* p, uint32_t time, int32_t x, int32_t y), way_drag_drop(void* of, void* p), way_takes(void);
static const way_call way_device_calls[] = { (way_call)way_offer_new, (way_call)way_drag_enter, (way_call)way_drag_leave, (way_call)way_drag_motion, (way_call)way_drag_drop, (way_call)way_selection };
static const way_call way_primary_device_calls[] = { (way_call)way_offer_new, (way_call)way_selection };

/* ---- A menu: a surface that goes when the user presses beside it, which the desktop sees to. */
static bool way_pop(int level, double x, double y, double w, double h, bool is_beside) {
    way_panel* p = &way_own()->panels[PN_MENU + level];
    const ds_level* l = &ds_levels[level];
    double wide, high;
    if (level) { wide = ds_levels[level - 1].w; high = ds_levels[level - 1].seen; }
    else { y += ds_own()->top.above; wide = ds_own()->top.wide; high = kw_height() + ds_own()->top.above; }
    /* The place that it belongs to has to be in what it belongs to. */
    double left = fmin(fmax(x, 0), wide - 1), top = fmin(fmax(y, 0), high - 1);
    int rw = way_whole(fmax(fmin(w, wide - left), 1)), rh = way_whole(fmax(fmin(h, high - top), 1));
    if (!is_beside && !(h > 0)) rw = 1;
    void* place = MAKE(way_has.shell, SHELL_CREATE_POSITIONER, &xdg_positioner, NONE);
    SEND(place, PLACE_SET_SIZE, way_whole(l->w), way_whole(l->h));
    SEND(place, PLACE_SET_ANCHOR_RECT, way_whole(left), way_whole(top), rw, rh);
    SEND(place, PLACE_SET_ANCHOR, is_beside ? 7u : h > 0 ? 6u : 5u);        /* a corner: right above, left below, left above */
    SEND(place, PLACE_SET_GRAVITY, 8u);
    /* If there is no room: to the other side or along the edge, and less high than it wants to be. */
    SEND(place, PLACE_SET_ADJUSTMENT, is_beside ? 4u | 2u | 32u : h > 0 ? 1u | 8u | 2u | 32u : 1u | 2u | 32u);
    SEND(place, PLACE_SET_OFFSET, way_whole(x - left), way_whole(y - top));
    p->surface = MAKE(way_has.compositor, COMPOSITOR_CREATE_SURFACE, way.surface, NONE);
    if (way_has.viewporter) p->viewport = MAKE(way_has.viewporter, VIEWPORTER_GET, &wp_viewport, NONE, p->surface);
    else SEND(p->surface, SURFACE_SET_BUFFER_SCALE, way_whole(kw_scale_now()));
    p->xdg = MAKE(way_has.shell, SHELL_GET_SURFACE, &xdg_surface, NONE, p->surface);
    LISTEN(p->xdg, way_popup_xdg_calls, (void*)(intptr_t)level);
    p->popup = MAKE(p->xdg, XDG_GET_POPUP, &xdg_popup, NONE, level ? way_own()->panels[PN_MENU + level - 1].xdg : way_own()->xdg, place);
    LISTEN(p->popup, way_popup_calls, (void*)(intptr_t)level);
    if (way_has.seat && way_in.press_serial) SEND(p->popup, POPUP_GRAB, way_has.seat, way_in.press_serial);
    void* region = MAKE(way_has.compositor, COMPOSITOR_CREATE_REGION, way.region, NONE);
    SEND(region, REGION_ADD, MENU_EDGE, MENU_EDGE, way_whole(l->w), way_whole(l->h));
    SEND(p->surface, SURFACE_SET_INPUT_REGION, region);
    way_end(region, REGION_DESTROY);
    way_end(place, PLACE_DESTROY);
    SEND(p->surface, SURFACE_COMMIT);
    way_out();
    return true;
}
static void way_unpop(int level) {
    way_panel* p = &way_own()->panels[PN_MENU + level];
    if (!p->surface) return;
    if (in_at.on == PN_MENU + level) { in_at.on = ON_NOTHING; in_at.down = 0; }
    way_end(p->popup, POPUP_DESTROY);
    way_end(p->xdg, XDG_DESTROY);
    if (p->viewport) way_end(p->viewport, VIEWPORT_DESTROY);
    way_end(p->surface, SURFACE_DESTROY);
    for (int i = 0; i < 3; i++) way_free_buffer(&p->buffers[i]);
    *p = (way_panel){ 0 };
    way_out();
}

/* ---- What the desktop has. */
static void way_seat_can(void* of, void* p, uint32_t can) {
    (void)of;
    if (can & 1 && !way_in.pointer) {
        way_in.pointer = MAKE(p, SEAT_GET_POINTER, way.pointer, NONE);
        LISTEN(way_in.pointer, way_pointer_calls, NULL);
        if (way_has.shapes) way_in.shape = MAKE(way_has.shapes, SHAPES_GET_POINTER, &wp_cursor_shape_device_v1, NONE, way_in.pointer);
    } else if (!(can & 1) && way_in.pointer) {
        in_left();
        if (way_in.shape) way_end(way_in.shape, SHAPE_DESTROY);
        if (way.wl_proxy_get_version(way_in.pointer) >= 3) SEND(way_in.pointer, POINTER_RELEASE);
        way.wl_proxy_destroy(way_in.pointer);
        way_in.pointer = way_in.shape = NULL;
    }
    /* For these the request that gives them back has number 0. */
    if (can & 2 && !way_in.keyboard) {
        way_in.keyboard = MAKE(p, SEAT_GET_KEYBOARD, way.keyboard, NONE);
        LISTEN(way_in.keyboard, way_keyboard_calls, NULL);
    } else if (!(can & 2) && way_in.keyboard) {
        way_keyboard_leave(NULL, NULL, 0, NULL);
        if (way.wl_proxy_get_version(way_in.keyboard) >= 3) SEND(way_in.keyboard, 0);
        way.wl_proxy_destroy(way_in.keyboard);
        way_in.keyboard = NULL;
    }
    if (can & 4 && !way_in.touch) {
        way_in.touch = MAKE(p, SEAT_GET_TOUCH, way.touch, NONE);
        LISTEN(way_in.touch, way_touch_calls, NULL);
    } else if (!(can & 4) && way_in.touch) {
        way_touch_cancel(NULL, NULL);
        if (way.wl_proxy_get_version(way_in.touch) >= 3) SEND(way_in.touch, 0);
        way.wl_proxy_destroy(way_in.touch);
        way_in.touch = NULL;
    }
}
static void way_seat_name(void* of, void* p, const char* name) { (void)of; (void)p; (void)name; }
static const way_call way_seat_calls[] = { (way_call)way_seat_can, (way_call)way_seat_name };

static void way_effects_can(void* of, void* p, uint32_t flags) {
    (void)of; (void)p;
    pthread_mutex_lock(&ds_lock);
    ds_has_blur = flags & 1;
    for (size_t i = 0; ds_is_open && i < ds_all_count; i++) { kw_on = ds_all[i]->of; ds_changed(); }
    pthread_mutex_unlock(&ds_lock);
}
static void (*const way_effects_calls[])(void*, void*, uint32_t) = { way_effects_can };

static void* way_bind(const way_interface* i, uint32_t name, uint32_t has, uint32_t most) {
    uint32_t version = has < most ? has : most;
    if (version > (uint32_t)i->version) version = (uint32_t)i->version;
    return way.wl_proxy_marshal_constructor_versioned(way_has.registry, REGISTRY_BIND, i, version, name, i->name, version, NONE);
}
static void way_global(void* of, void* p, uint32_t name, const char* what, uint32_t version) {
    (void)of; (void)p;
#define IS(text) !strcmp(what, text)
    if (IS("wl_compositor")) way_has.compositor = way_bind(way.compositor, name, version, 6);
    else if (IS("wl_subcompositor")) way_has.subcompositor = way_bind(way.subcompositor, name, version, 1);
    else if (IS("wl_shm")) way_has.shm = way_bind(way.shm, name, version, 1);
    else if (IS("xdg_wm_base")) { way_has.shell = way_bind(&xdg_wm_base, name, version, 6); LISTEN(way_has.shell, way_shell_calls, NULL); }
    else if (IS("wl_seat") && !way_has.seat) { way_has.seat = way_bind(way.seat, name, version, 9); LISTEN(way_has.seat, way_seat_calls, NULL); }
    else if (IS("wl_output") && way_output_count < MOST_OUTPUTS) {
        way_output* o = &way_outputs[way_output_count++];
        *o = (way_output){ way_bind(way.output, name, version, 4), name, 1 };
        LISTEN(o->proxy, way_output_calls, NULL);
    } else if (IS("wl_data_device_manager")) way_has.devices = way_bind(way.data_device_manager, name, version, 3);
    else if (IS("zwp_primary_selection_device_manager_v1")) way_has.primaries = way_bind(&zwp_primary_selection_device_manager_v1, name, version, 1);
    else if (IS("zxdg_decoration_manager_v1")) way_has.decorations = way_bind(&zxdg_decoration_manager_v1, name, version, 1);
    else if (IS("wp_viewporter")) way_has.viewporter = way_bind(&wp_viewporter, name, version, 1);
    else if (IS("wp_fractional_scale_manager_v1")) way_has.fractions = way_bind(&wp_fractional_scale_manager_v1, name, version, 1);
    else if (IS("zwp_text_input_manager_v3")) way_has.inputs = way_bind(&zwp_text_input_manager_v3, name, version, 1);
    else if (IS("wp_cursor_shape_manager_v1")) way_has.shapes = way_bind(&wp_cursor_shape_manager_v1, name, version, 1);
    else if (IS("zxdg_exporter_v2")) way_has.exporter = way_bind(&zxdg_exporter_v2, name, version, 1);
    else if (IS("xdg_activation_v1")) way_has.activation = way_bind(&xdg_activation_v1, name, version, 1);
    else if (IS("ext_background_effect_manager_v1")) { way_has.effects = way_bind(&ext_background_effect_manager_v1, name, version, 1); LISTEN(way_has.effects, way_effects_calls, NULL); }
    else if (IS("org_kde_kwin_blur_manager")) { way_has.blurs = way_bind(&org_kde_kwin_blur_manager, name, version, 1); ds_has_blur = true; }
#undef IS
}
static void way_global_gone(void* of, void* p, uint32_t name) {
    (void)of; (void)p;
    for (int i = 0; i < way_output_count; i++) if (way_outputs[i].name == name) {
        way.wl_proxy_destroy(way_outputs[i].proxy);
        way_outputs[i] = way_outputs[--way_output_count];
        for (size_t k = 0; k < ds_all_count; k++) { kw_on = ds_all[k]->of; way_leave_output(name); }
        way_scale_all();
        return;
    }
}
static const way_call way_registry_calls[] = { (way_call)way_global, (way_call)way_global_gone };

/* ---- Beginning. */
static void way_lost(void) {
    int why = way.wl_display_get_error(way_display);
    fprintf(stderr, "error: the desktop has closed the window: %s\n", strerror(why ? why : errno));
    fflush(NULL);
    _exit(2);
}
static bool way_connect(void) {
    way_open_libraries();
    way_display = way.wl_display_connect(NULL);
    return way_display != NULL;
}
static void* way_part(int panel) {
    way_panel* p = &way_own()->panels[panel];
    p->surface = MAKE(way_has.compositor, COMPOSITOR_CREATE_SURFACE, way.surface, NONE);
    p->sub = MAKE(way_has.subcompositor, SUBCOMPOSITOR_GET_SUBSURFACE, way.subsurface, NONE, p->surface, way_own()->surface);
    if (way_has.viewporter) p->viewport = MAKE(way_has.viewporter, VIEWPORTER_GET, &wp_viewport, NONE, p->surface);
    SEND(p->sub, SUBSURFACE_SET_DESYNC);
    p->is_ready = true;
    return p->sub;
}
static void way_open_all(void) {
    way_has.registry = way.wl_proxy_marshal_constructor_versioned(way_display, DISPLAY_GET_REGISTRY, way.registry, 1, NONE);
    LISTEN(way_has.registry, way_registry_calls, NULL);
    /* The second time it has said what it is that it has. */
    if (way.wl_display_roundtrip(way_display) < 0 || way.wl_display_roundtrip(way_display) < 0) way_lost();
    const char* missing = !way_has.compositor ? "wl_compositor" : !way_has.subcompositor ? "wl_subcompositor" : !way_has.shm ? "wl_shm" : !way_has.shell ? "xdg_wm_base" : !way_has.viewporter ? "wp_viewporter" : NULL;
    if (missing) { fprintf(stderr, "error: the window needs %s, which this desktop does not have\n", missing); exit(2); }

    in_open_keys();
    if (way_has.seat && way_has.devices) {
        way_board[0].device = MAKE(way_has.devices, DEVICES_GET_DEVICE, way.data_device, NONE, way_has.seat);
        LISTEN(way_board[0].device, way_device_calls, NULL);
    }
    if (way_has.seat && way_has.primaries) {
        way_board[1].device = MAKE(way_has.primaries, PRIMARIES_GET_DEVICE, &zwp_primary_selection_device_v1, NONE, way_has.seat);
        LISTEN(way_board[1].device, way_primary_device_calls, &way_board[1]);
    }
    if (way_has.seat && way_has.inputs) {
        way_text.proxy = MAKE(way_has.inputs, INPUTS_GET, &zwp_text_input_v3, NONE, way_has.seat);
        LISTEN(way_text.proxy, way_text_calls, NULL);
    }
}
/* What a window asks for so that it gets the focus: a name that the desktop gives for the last thing that the user did. */
static void way_token_is(void* of, void* p, const char* token) {
    kw_on = of;
    SEND(way_has.activation, ACTIVATION_ACTIVATE, token, way_own()->surface);
    way_own()->token = NULL;
    way_end(p, TOKEN_DESTROY);
    way_out();
}
static void (*const way_token_calls[])(void*, void*, const char*) = { way_token_is };
static void way_ask_focus(void) {
    if (!way_has.activation || !way_has.seat || !way_in.last_serial) return;
    void* t = way_own()->token = MAKE(way_has.activation, ACTIVATION_GET_TOKEN, &xdg_activation_token_v1, NONE);
    LISTEN(t, way_token_calls, kw_on);
    SEND(t, TOKEN_SET_SERIAL, way_in.last_serial, way_has.seat);
    SEND(t, TOKEN_SET_APP_ID, ds_app_id());
    if (way_keys.of->sys->way->surface) SEND(t, TOKEN_SET_SURFACE, way_keys.of->sys->way->surface);
    SEND(t, TOKEN_COMMIT);
}
static void way_front(const char* token) {
    if (!way_has.activation) return;
    if (token) SEND(way_has.activation, ACTIVATION_ACTIVATE, token, way_own()->surface); else way_ask_focus();
    way_out();
}
static void way_open(double w, double h) {
    if (!way_has.registry) way_open_all();
    way_window* own = calloc(1, sizeof *own);
    if (!own) abort();
    pthread_mutex_lock(&ds_lock);
    ds_own()->way = own;
    pthread_mutex_unlock(&ds_lock);
    own->arranged = -1;
    way_own()->free_w = w;
    way_own()->free_h = h;
    way_own()->surface = MAKE(way_has.compositor, COMPOSITOR_CREATE_SURFACE, way.surface, NONE);
    LISTEN(way_own()->surface, way_surface_calls, kw_on);
    way_own()->viewport = MAKE(way_has.viewporter, VIEWPORTER_GET, &wp_viewport, NONE, way_own()->surface);
    /* Until the desktop says something else, the window has the scale of the screens. */
    int scale = 1;
    for (int i = 0; i < way_output_count; i++) if (way_outputs[i].scale > scale) scale = way_outputs[i].scale;
    pthread_mutex_lock(&kw_lock);
    kw_on->scale = scale;
    pthread_mutex_unlock(&kw_lock);
    if (way_has.fractions) {
        way_own()->fraction = MAKE(way_has.fractions, FRACTIONS_GET, &wp_fractional_scale_v1, NONE, way_own()->surface);
        LISTEN(way_own()->fraction, way_fraction_calls, kw_on);
    }
    if (kw_on->how.glass && way_has.effects) way_own()->effect = MAKE(way_has.effects, EFFECTS_GET, &ext_background_effect_surface_v1, NONE, way_own()->surface);
    /* From the lowest to the highest. */
    void* back = way_part(PN_BACK);
    for (int i = 0; i < PIECES; i++) {
        way_piece* q = &way_own()->pieces[i];
        q->surface = MAKE(way_has.compositor, COMPOSITOR_CREATE_SURFACE, way.surface, NONE);
        q->sub = MAKE(way_has.subcompositor, SUBCOMPOSITOR_GET_SUBSURFACE, way.subsurface, NONE, q->surface, way_own()->surface);
        q->viewport = MAKE(way_has.viewporter, VIEWPORTER_GET, &wp_viewport, NONE, q->surface);
        SEND(q->sub, SUBSURFACE_PLACE_BELOW, way_own()->surface);
    }
    SEND(back, SUBSURFACE_PLACE_BELOW, way_own()->surface);
    way_part(PN_TOP);
    way_part(PN_VEIL);
    way_part(PN_ASK);

    way_own()->xdg = MAKE(way_has.shell, SHELL_GET_SURFACE, &xdg_surface, NONE, way_own()->surface);
    LISTEN(way_own()->xdg, way_xdg_calls, kw_on);
    way_own()->top = MAKE(way_own()->xdg, XDG_GET_TOPLEVEL, &xdg_toplevel, NONE);
    LISTEN(way_own()->top, way_top_calls, kw_on);
    SEND(way_own()->top, TOP_SET_TITLE, ds_own()->title);
    SEND(way_own()->top, TOP_SET_APP_ID, ds_app_id());
    way_own()->next.mode = 1;
    if (way_has.decorations) {
        way_own()->decoration = MAKE(way_has.decorations, DECORATIONS_GET, &zxdg_toplevel_decoration_v1, NONE, way_own()->top);
        LISTEN(way_own()->decoration, way_decoration_calls, kw_on);
        SEND(way_own()->decoration, DECORATION_SET_MODE, kw_on->how.has_bar ? 2u : 1u);
    }
    if (way_has.exporter) {
        way_own()->exported = MAKE(way_has.exporter, EXPORTER_EXPORT, &zxdg_exported_v2, NONE, way_own()->surface);
        LISTEN(way_own()->exported, way_exported_calls, kw_on);
    }
    SEND(way_own()->surface, SURFACE_COMMIT);
    /* Meanwhile things can happen in other windows. */
    kw_win* me = kw_on;
    while (!own->is_configured) { if (way.wl_display_dispatch(way_display) < 0) way_lost(); kw_on = me; }
    /* The first one gets the focus by what started the program. */
    const char* token = kw_on == &kw_first ? getenv("XDG_ACTIVATION_TOKEN") : NULL;
    if (token && way_has.activation) SEND(way_has.activation, ACTIVATION_ACTIVATE, token, way_own()->surface);
    if (kw_on == &kw_first) unsetenv("XDG_ACTIVATION_TOKEN"); else way_ask_focus();
    way_out();
}
static void way_open_gpu(void) { kw_on->screen = gpu_open(way_display, way_own()->surface); }
static void way_title(void) { SEND(way_own()->top, TOP_SET_TITLE, ds_own()->title); way_out(); }
/* Its menus are closed already. What the desktop says of it from now on is for nobody: the library drops the events of what is destroyed. */
static void way_close(void) {
    way_window* w = way_own();
    pthread_mutex_lock(&ds_lock);
    if (way_text.of == kw_on) {
        if (way_text.is_on) { SEND(way_text.proxy, INPUT_DISABLE); SEND(way_text.proxy, INPUT_COMMIT); }
        way_text.of = &kw_first;
        way_text.is_there = way_text.is_on = false;
    }
    if (way_keys.of == kw_on) { way_keys.of = &kw_first; way_keys.held = 0; }
    for (int i = 0; i < w->frame_count; i++) way.wl_proxy_destroy(w->frames[i]);
    if (w->token) way_end(w->token, TOKEN_DESTROY);
    if (w->exported) way_end(w->exported, EXPORTED_DESTROY);
    if (w->decoration) way_end(w->decoration, DECORATION_DESTROY);
    way_end(w->top, TOP_DESTROY);
    way_end(w->xdg, XDG_DESTROY);
    for (int i = 0; i < PANELS; i++) {
        way_panel* p = &w->panels[i];
        if (p->viewport) way_end(p->viewport, VIEWPORT_DESTROY);
        if (p->sub) way_end(p->sub, SUBSURFACE_DESTROY);
        if (p->surface) way_end(p->surface, SURFACE_DESTROY);
        for (int k = 0; k < 3; k++) way_free_buffer(&p->buffers[k]);
    }
    for (int i = 0; i < PIECES; i++) {
        way_end(w->pieces[i].viewport, VIEWPORT_DESTROY);
        way_end(w->pieces[i].sub, SUBSURFACE_DESTROY);
        way_end(w->pieces[i].surface, SURFACE_DESTROY);
    }
    if (w->effect) way_end(w->effect, EFFECT_DESTROY);
    if (w->blur) way_end(w->blur, BLUR_RELEASE);
    if (w->fraction) way_end(w->fraction, FRACTION_DESTROY);
    way_end(w->viewport, VIEWPORT_DESTROY);
    way_end(w->surface, SURFACE_DESTROY);
    ds_own()->way = NULL;
    pthread_mutex_unlock(&ds_lock);
    free(w);
    way_out();
}

static int way_file(void) { return way.wl_display_get_fd(way_display); }
static short way_before_poll(void) {
    while (way.wl_display_prepare_read(way_display)) if (way.wl_display_dispatch_pending(way_display) < 0) way_lost();
    return way.wl_display_flush(way_display) < 0 && errno == EAGAIN ? POLLIN | POLLOUT : POLLIN;
}
static void way_after_poll(short got) {
    if (got & (POLLIN | POLLERR | POLLHUP)) { if (way.wl_display_read_events(way_display) < 0) way_lost(); } else way.wl_display_cancel_read(way_display);
    if (way.wl_display_dispatch_pending(way_display) < 0) way_lost();
}

static const ds_system way_system = {
    .open = way_open, .close = way_close, .title = way_title, .open_gpu = way_open_gpu, .file = way_file, .before_poll = way_before_poll, .after_poll = way_after_poll,
    .frame = way_frame, .shows = way_shows, .shown = way_shown, .layout = way_layout, .resize = way_resize,
    .pixels = way_pixels, .put = way_put, .pop = way_pop, .unpop = way_unpop, .act = way_act, .cursor = way_cursor,
    .copy = way_copy, .paste = way_paste, .has_text = way_has_text, .takes = way_takes, .front = way_front,
};
