/* What the user does with the pointer, a finger and the keys, once `wayland.c` or `x11.c` has said where: what it means
   for the program, for what `desktop.c` draws, and for the window. Only for the main thread, with `kw_on` as the window that it is in. */

/* ---- The keyboard as data. */
#define IN_XKB(X) \
    X(void*, xkb_context_new, (int flags)) \
    X(void*, xkb_keymap_new_from_string, (void* c, const char* s, int format, int flags)) \
    X(void*, xkb_keymap_new_from_names, (void* c, const char* const names[5], int flags)) \
    X(void, xkb_keymap_unref, (void* m)) \
    X(void*, xkb_state_new, (void* m)) \
    X(void, xkb_state_unref, (void* s)) \
    X(int, xkb_state_update_mask, (void* s, uint32_t down, uint32_t latched, uint32_t locked, uint32_t a, uint32_t b, uint32_t group)) \
    X(int, xkb_state_mod_name_is_active, (void* s, const char* name, int which)) \
    X(uint32_t, xkb_state_key_get_one_sym, (void* s, uint32_t key)) \
    X(uint32_t, xkb_state_serialize_mods, (void* s, int which)) \
    X(int, xkb_keysym_to_utf8, (uint32_t sym, char* to, size_t n)) \
    X(int, xkb_keysym_get_name, (uint32_t sym, char* to, size_t n)) \
    X(int, xkb_keymap_key_repeats, (void* m, uint32_t key)) \
    X(uint32_t, xkb_keymap_num_layouts_for_key, (void* m, uint32_t key)) \
    X(int, xkb_keymap_key_get_syms_by_level, (void* m, uint32_t key, uint32_t layout, uint32_t level, const uint32_t** out)) \
    X(void*, xkb_compose_table_new_from_locale, (void* c, const char* locale, int flags)) \
    X(void*, xkb_compose_state_new, (void* t, int flags)) \
    X(int, xkb_compose_state_feed, (void* s, uint32_t sym)) \
    X(int, xkb_compose_state_get_status, (void* s)) \
    X(void, xkb_compose_state_reset, (void* s)) \
    X(int, xkb_compose_state_get_utf8, (void* s, char* to, size_t n))
static struct { IN_XKB(DS_FIELD) } in_x;
static struct { void* context, *map, *state, *compose; } in_keys;
static bool in_alt_alone;                       /* Alt went down, and nothing since */

static void in_open_keys(void) {
#define DS_INTO in_x
#define DS_FILE "libxkbcommon.so.0"
#define DS_PACKAGE "libxkbcommon0"
    void* lib = ds_library(DS_FILE, DS_PACKAGE);
    IN_XKB(DS_LOAD)
#undef DS_INTO
#undef DS_FILE
#undef DS_PACKAGE
    in_keys.context = in_x.xkb_context_new(0);
    const char* locale = getenv("LC_ALL");
    if (!locale || !*locale) locale = getenv("LC_CTYPE");
    if (!locale || !*locale) locale = getenv("LANG");
    void* table = in_x.xkb_compose_table_new_from_locale(in_keys.context, locale && *locale ? locale : "C", 0);
    if (table) in_keys.compose = in_x.xkb_compose_state_new(table, 0);
}
/* From now on the keyboard has this map, if it is one. */
static void in_take_map(void* map) {
    void* state = map ? in_x.xkb_state_new(map) : NULL;
    if (!state) return;
    if (in_keys.state) in_x.xkb_state_unref(in_keys.state);
    if (in_keys.map) in_x.xkb_keymap_unref(in_keys.map);
    in_keys.map = map;
    in_keys.state = state;
}
static int64_t in_mods(void) {
    if (!in_keys.state) return 0;
    static const char* const names[] = { "Shift", "Mod4", "Mod1", "Control" };
    int64_t mods = 0;
    for (int i = 0; i < 4; i++) if (in_x.xkb_state_mod_name_is_active(in_keys.state, names[i], 8) > 0) mods |= 1 << i;
    return mods;
}

/* ---- The pointer. */
enum { ON_NOTHING = -100, ON_WINDOW = -1, ON_EDGE = -2 };      /* or the number of a panel */
static struct {
    kw_win* of;                                 /* the window that has the pointer */
    int on;                                     /* what it is over there */
    double x, y;                                /* there; at an edge seen from the corner of the window with all that is above the program */
    int down;                                   /* the buttons that are down: 1 left, 2 right, 4 middle */
    int swallowed;                              /* those whose going up is for nobody */
} in_at = { .of = &kw_first, .on = ON_NOTHING };

/* Which edges of the window are under the pointer: 1 top, 2 bottom, 4 left, 8 right. Near a corner it is that. */
static int in_edges(void) {
    if (!kw_on->how.can_resize) return 0;
    double wide = ds_own()->top.wide - 2 * ds_own()->top.grip, high = kw_height() + ds_own()->top.above - 2 * ds_own()->top.grip, x = in_at.x - ds_own()->top.grip, y = in_at.y - ds_own()->top.grip;
    bool is_beside = x < 0 || x >= wide, is_above = y < 0 || y >= high;
    int edges = 0;
    if (y < 0 || (is_beside && y < 16)) edges |= 1;
    else if (y >= high || (is_beside && y >= high - 16)) edges |= 2;
    if (x < 0 || (is_above && x < 16)) edges |= 4;
    else if (x >= wide || (is_above && x >= wide - 16)) edges |= 8;
    return edges;
}
/* What it looks like, by the numbers of `cursor_name` in std/ui/style.snru, and from 16 on those for edges. `shape` is the
   number that Wayland has for it. */
static const struct { uint8_t shape; const char* names[3]; } in_cursors[] = {
    { 1, { "default", "left_ptr" } }, { 4, { "pointer", "hand2" } }, { 9, { "text", "xterm" } }, { 15, { "not-allowed", "crossed_circle" } }, { 16, { "grab", "openhand", "hand1" } }, { 17, { "grabbing", "closedhand", "fleur" } },
    { 13, { "move", "fleur" } }, { 6, { "wait", "watch" } }, { 26, { "ew-resize", "sb_h_double_arrow" } }, { 27, { "ns-resize", "sb_v_double_arrow" } }, { 8, { "crosshair", "cross" } }, { 3, { "help", "question_arrow" } }, { 0, { NULL } }, { 1, { "default", "left_ptr" } },
    { 1, { "default", "left_ptr" } }, { 1, { "default", "left_ptr" } }, { 1, { "default", "left_ptr" } }, { 19, { "n-resize", "top_side" } }, { 22, { "s-resize", "bottom_side" } }, { 1, { "default", "left_ptr" } },
    { 25, { "w-resize", "left_side" } }, { 21, { "nw-resize", "top_left_corner" } }, { 24, { "sw-resize", "bottom_left_corner" } }, { 1, { "default", "left_ptr" } }, { 18, { "e-resize", "right_side" } }, { 20, { "ne-resize", "top_right_corner" } }, { 23, { "se-resize", "bottom_right_corner" } },
};
/* With `ds_lock`. */
static void in_set_cursor(void) {
    if (!ds->cursor || in_at.on == ON_NOTHING || in_at.of != kw_on) return;
    int64_t c = in_at.on == ON_WINDOW ? ds_own()->cursor : in_at.on == ON_EDGE ? 16 + in_edges() : 0;
    ds->cursor(c < 0 || c >= (int64_t)(sizeof in_cursors / sizeof *in_cursors) ? 0 : (int)c);
}

/* The pointer is at another place, or over something else. */
static void in_pointed(void) {
    pthread_mutex_lock(&ds_lock);
    if (in_at.on >= 0) ds_pointer(in_at.on, PT_MOVE, in_at.x, in_at.y, 0, 0);
    if (in_at.on == ON_EDGE) {
        static int last;
        int edges = in_edges();
        if (edges != last) { last = edges; in_set_cursor(); }
    }
    pthread_mutex_unlock(&ds_lock);
    if (in_at.on == ON_WINDOW) ds_push((kw_event){ .kind = EV_MOVE, .x = in_at.x, .y = in_at.y, .mods = in_mods() });
}
static void in_left(void) {
    kw_win* was = kw_on;
    kw_on = in_at.of;
    if (in_at.on == ON_WINDOW) {
        /* The desktop took the pointer away while a button was down, to move the window or for a menu. -1 says so. */
        if (in_at.down & ~in_at.swallowed) ds_push((kw_event){ .kind = EV_UP, .x = -1, .y = -1, .clicks = -1 });
        ds_push((kw_event){ .kind = EV_LEAVE });
    } else if (in_at.on >= 0) {
        pthread_mutex_lock(&ds_lock);
        ds_pointer(in_at.on, PT_LEAVE, 0, 0, 0, 0);
        if (in_at.on == PN_TOP) ds_own()->top.pressed = 0;
        pthread_mutex_unlock(&ds_lock);
    }
    in_at.on = ON_NOTHING;
    in_at.down = in_at.swallowed = 0;
    kw_on = was;
}
/* How often the finger that is a click now came down there. It was counted then. */
static int in_finger_clicks;
/* A button of the mouse, or a finger that stands for it: 0 left, 1 right, 2 middle. */
static void in_press(int button, bool is_down) {
    int bit = 1 << button;
    int64_t mods = in_mods();
    in_alt_alone = false;
    if (is_down) { in_at.down |= bit; ds_glide_stop(); } else in_at.down &= ~bit;
    pthread_mutex_lock(&ds_lock);
    int clicks = !is_down ? 0 : in_finger_clicks ? in_finger_clicks : ds_clicks(in_at.on, in_at.x, in_at.y, button);
    bool has_menu = ds_level_count > 0, was_on_window = in_at.on == ON_WINDOW;
    if (in_at.on >= 0) ds_pointer(in_at.on, is_down ? PT_DOWN : PT_UP, in_at.x, in_at.y, button, clicks);
    else if (is_down && has_menu) { ds_close_menu(); in_at.swallowed |= bit; }
    else if (is_down && in_at.on == ON_EDGE && button == 0 && in_edges()) ds->act(DO_RESIZE, in_edges());
    bool is_ours = !was_on_window || in_at.swallowed & bit;
    if (!is_down) in_at.swallowed &= ~bit;
    pthread_mutex_unlock(&ds_lock);
    if (is_ours) return;
    if (is_down) ds_push((kw_event){ .kind = EV_DOWN, .x = in_at.x, .y = in_at.y, .key = button, .mods = mods, .clicks = clicks });
    else ds_push((kw_event){ .kind = EV_UP, .x = in_at.x, .y = in_at.y, .key = button, .mods = mods });
}
/* A wheel or two fingers moved what is under the pointer by so many points. */
static void in_scroll(double dx, double dy, bool is_wheel) {
    /* As everywhere, Shift turns the wheel to the side. */
    if (is_wheel && !(dx != 0) && in_mods() & 1) { dx = dy; dy = 0; }
    if (in_at.on == ON_WINDOW) {
        if (is_wheel) ds_glide_stop(); else ds_note_scroll(dx, dy);
        ds_scroll(in_at.x, in_at.y, dx, dy);
    } else if (in_at.on >= PN_MENU) {
        pthread_mutex_lock(&ds_lock);
        ds_menu_scroll(in_at.on - PN_MENU, dy);
        pthread_mutex_unlock(&ds_lock);
    }
}
/* The two fingers have left. */
static void in_scroll_ends(void) { if (in_at.on == ON_WINDOW) ds_glide_from(in_at.x, in_at.y); }

/* ---- A finger is a pointer that is there only while it is down. If it moves over what the program draws, it scrolls;
   if it stays, it is the right button. But first the program is asked with EV_FINGER, since only the view knows whether an element takes the pointer there: then
   the finger is the left button at once, wherever it moves. A slider takes it only when it moves in its direction. What the finger does until the answer is there
   has to wait for that, and all that waits is where it is, and whether it is still down. */
enum { FINGER_FREE, FINGER_TAKEN, FINGER_ASIDE, FINGER_UPRIGHT, FINGER_ASKED };     /* what the program says, and that it has not said it yet */
static struct {
    kw_win* of;
    int32_t id;
    bool is_down, scrolls, is_held;
    int means;                                  /* one of the above. After it has moved a slider's way it is FINGER_TAKEN too */
    bool is_up;                                 /* it went up again before the answer came */
    double x, y;                                /* where it went down, or was the last time that it scrolled */
    double now_x, now_y;
    int on, clicks;
    int64_t asked;                              /* how many were asked about: an answer is for one of them */
    double to_x, to_y;                          /* where a click is meant to be: a finger can miss something small */
} in_finger = { .of = &kw_first };
static void in_finger_stays(void* of) {
    (void)of;
    in_finger.is_held = true;
    in_finger.means = FINGER_FREE;
    in_at.of = kw_on;
    in_at.on = in_finger.on;
    in_at.x = in_finger.to_x;
    in_at.y = in_finger.to_y;
    in_press(1, true);
    in_press(1, false);
}
static void in_finger_down(int32_t id, int on, double x, double y) {
    /* One whose answer is still on its way is over for the user. */
    if (in_finger.is_down && !in_finger.is_up) return;
    in_finger.of = kw_on;
    in_finger.on = on;
    in_finger.id = id;
    in_finger.is_down = true;
    in_finger.scrolls = in_finger.is_held = in_finger.is_up = false;
    in_finger.x = in_finger.now_x = in_finger.to_x = x;
    in_finger.y = in_finger.now_y = in_finger.to_y = y;
    in_finger.means = FINGER_FREE;
    ds_glide_stop();
    if (on == ON_WINDOW) {
        pthread_mutex_lock(&ds_lock);
        bool has_menu = ds_level_count > 0;
        in_finger.clicks = has_menu ? 0 : ds_clicks(on, x, y, 0);
        pthread_mutex_unlock(&ds_lock);
        ds_after(0.5, in_finger_stays, NULL);
        /* A menu that is open goes first. */
        if (has_menu) return;
        in_finger.means = FINGER_ASKED;
        ds_push((kw_event){ .kind = EV_FINGER, .x = x, .y = y, .key = ++in_finger.asked, .mods = in_mods(), .clicks = in_finger.clicks });
        return;
    }
    in_at.of = kw_on;
    in_at.on = on;
    in_at.x = x;
    in_at.y = y;
    in_pointed();
    in_press(0, true);
}
static void in_finger_up(int32_t id) {
    if (!in_finger.is_down || id != in_finger.id) return;
    kw_on = in_finger.of;
    if (in_finger.means == FINGER_ASKED) { in_finger.is_up = true; return; }
    in_finger.is_down = false;
    ds_stop(in_finger_stays);
    if (in_finger.means == FINGER_TAKEN) {
        ds_push((kw_event){ .kind = EV_UP, .x = in_finger.now_x, .y = in_finger.now_y, .mods = in_mods() });
        ds_push((kw_event){ .kind = EV_LEAVE });
        return;
    }
    if (in_finger.scrolls) { ds_glide_from(in_finger.x, in_finger.y); return; }
    if (in_finger.is_held) return;
    in_at.of = kw_on;
    in_at.on = in_finger.on;
    if (in_finger.on == ON_WINDOW) {
        in_at.x = in_finger.to_x;
        in_at.y = in_finger.to_y;
        in_pointed();
        in_finger_clicks = in_finger.clicks;
        in_press(0, true);
        in_finger_clicks = 0;
    }
    in_press(0, false);
    in_left();
}
/* `x` and `y` are in what it went down on. */
static void in_finger_moves(int32_t id, double x, double y) {
    if (!in_finger.is_down || id != in_finger.id || in_finger.is_held || in_finger.is_up) return;
    kw_on = in_finger.of;
    in_finger.now_x = x;
    in_finger.now_y = y;
    double dx = in_finger.x - x, dy = in_finger.y - y;
    if (in_finger.means == FINGER_TAKEN) { ds_push((kw_event){ .kind = EV_MOVE, .x = x, .y = y, .mods = in_mods() }); return; }
    if (in_finger.means == FINGER_ASKED) { if (hypot(dx, dy) >= 8) ds_stop(in_finger_stays); return; }
    if (in_finger.on != ON_WINDOW) { in_at.x = x; in_at.y = y; in_pointed(); return; }
    if (!in_finger.scrolls && hypot(dx, dy) < 8) return;
    if (!in_finger.scrolls) ds_stop(in_finger_stays);
    if (!in_finger.scrolls && in_finger.means == (fabs(dx) > fabs(dy) ? FINGER_ASIDE : FINGER_UPRIGHT)) {
        in_finger.means = FINGER_TAKEN;
        ds_push((kw_event){ .kind = EV_DOWN, .x = in_finger.to_x, .y = in_finger.to_y, .mods = in_mods(), .clicks = 1 });
        ds_push((kw_event){ .kind = EV_MOVE, .x = x, .y = y, .mods = in_mods() });
        return;
    }
    in_finger.scrolls = true;
    in_finger.x = x;
    in_finger.y = y;
    ds_note_scroll(dx, dy);
    ds_scroll(x, y, dx, dy);
}
/* It counts for nothing, since the desktop has it now. */
static void in_finger_gone(void) {
    ds_stop_all(in_finger_stays);
    if (in_finger.is_down && in_finger.on != ON_WINDOW) in_left();
    /* -1 says so to the element that has it, or will have it once the answer is there. */
    if (in_finger.is_down && (in_finger.means == FINGER_TAKEN || in_finger.means == FINGER_ASKED)) {
        kw_on = in_finger.of;
        ds_push((kw_event){ .kind = EV_UP, .x = -1, .y = -1, .clicks = -1 });
        ds_push((kw_event){ .kind = EV_LEAVE });
    }
    in_finger.is_down = false;
    in_finger.means = FINGER_FREE;
}
/* The answer is there. Now the finger does what it did meanwhile. */
typedef struct { int64_t asked; int means; double x, y; } in_answer;
static void in_finger_means(void* of) {
    in_answer a = *(in_answer*)of;
    free(of);
    if (!in_finger.is_down || in_finger.means != FINGER_ASKED || in_finger.asked != a.asked) {
        /* It is something else by now, so nobody else says that this one has gone. */
        if (a.means == FINGER_TAKEN) ds_push((kw_event){ .kind = EV_UP, .x = -1, .y = -1, .clicks = -1 });
        return;
    }
    in_finger.means = a.means;
    in_finger.to_x = a.x;
    in_finger.to_y = a.y;
    bool is_up = in_finger.is_up;
    in_finger.is_up = false;
    if (a.means == FINGER_TAKEN) ds_stop(in_finger_stays);
    double x = in_finger.now_x, y = in_finger.now_y;
    if (fabs(x - in_finger.x) + fabs(y - in_finger.y) > 0) in_finger_moves(in_finger.id, x, y);
    if (is_up) in_finger_up(in_finger.id);
}
void kw_finger(int64_t what, int64_t x, int64_t y) {
    in_answer* a = malloc(sizeof *a);
    if (!a) abort();
    /* The rest is for phones. */
    *a = (in_answer){ kw_e.key, (int)(what & 15), (double)x / 64, (double)y / 64 };
    ds_do(in_finger_means, a);
}

void kw_way(int64_t i, int64_t node, int64_t at, int64_t most) { (void)i, (void)node, (void)at, (void)most; }
void kw_glided(int64_t aside, int64_t down) { (void)aside, (void)down; }
void kw_reading(int64_t node, int64_t ident, const char* p, int64_t n, int64_t at, const int64_t box[4]) { (void)node, (void)ident, (void)p, (void)n, (void)at, (void)box; }
void kw_typing(int64_t node, int64_t ident, int64_t how, const char* p, int64_t n, int64_t anchor, int64_t caret, const int64_t box[4]) { (void)node, (void)ident, (void)how, (void)p, (void)n, (void)anchor, (void)caret, (void)box; }

/* ---- Keys. */
/* Which `KeyCode` of `std::ui` it is, from 1 on in their order, or 0. */
static int64_t in_code(uint32_t sym) {
    if (sym >= 0xffbe && sym <= 0xffe0) return 101 + sym - 0xffbe;
    switch (sym) {
    case 0xff0d: case 0xff8d: return 1;
    case 0xff1b: return 2;
    case 0xff09: case 0xfe20: return 3;
    case 0xff08: return 4;
    case 0xffff: case 0xff9f: return 5;
    case 0xff52: case 0xff97: return 6;
    case 0xff54: case 0xff99: return 7;
    case 0xff51: case 0xff96: return 8;
    case 0xff53: case 0xff98: return 9;
    case 0xff50: case 0xff95: return 10;
    case 0xff57: case 0xff9c: return 11;
    case 0xff55: case 0xff9a: return 12;
    case 0xff56: case 0xff9b: return 13;
    case 0xff63: case 0xff9e: return 14;
    }
    return 0;
}
/* What a key with Control or Alt is called: the letter on it, also where the layout has others than Latin ones. */
static void in_letter_of(uint32_t key, uint32_t sym, bool has_shift, char out[8]) {
    out[0] = 0;
    in_x.xkb_keysym_to_utf8(sym, out, 8);
    for (uint32_t l = 0; out[0] & 0x80 && l < in_x.xkb_keymap_num_layouts_for_key(in_keys.map, key); l++) {
        const uint32_t* all;
        char other[8] = "";
        if (in_x.xkb_keymap_key_get_syms_by_level(in_keys.map, key, l, has_shift, &all) == 1 && in_x.xkb_keysym_to_utf8(all[0], other, 8) > 0 && other[0] > 32) memcpy(out, other, 8);
    }
    if (!out[1] && (out[0] | 32) >= 'a' && (out[0] | 32) <= 'z') out[0] = (char)(has_shift ? out[0] & ~32 : out[0] | 32);
    if ((unsigned char)out[0] < 32) out[0] = 0;
}
static void in_type(uint32_t key, uint32_t sym, int64_t mods) {
    int64_t code = in_code(sym);
    char text[64] = "";
    if (code) { if (in_keys.compose) in_x.xkb_compose_state_reset(in_keys.compose); ds_key(code, mods, ""); return; }
    if (mods & (2 | 4 | 8)) { in_letter_of(key, sym, mods & 1, text); if (text[0]) ds_key(0, mods, text); return; }
    /* Two keys can make one sign: a dead one, or what begins with Compose. */
    if (in_keys.compose && in_x.xkb_compose_state_feed(in_keys.compose, sym) == 1) {
        int is = in_x.xkb_compose_state_get_status(in_keys.compose);
        if (is == 1) return;
        if (is == 2) in_x.xkb_compose_state_get_utf8(in_keys.compose, text, sizeof text);
        if (is >= 2) { in_x.xkb_compose_state_reset(in_keys.compose); if (text[0]) ds_key(0, mods, text); return; }
    }
    in_x.xkb_keysym_to_utf8(sym, text, sizeof text);
    if ((unsigned char)text[0] >= 32 && text[0] != 127) ds_key(0, mods, text);
}
/* A key that went down or up, with what it is called and what was held with it then. */
static void in_key_counts(uint32_t key, uint32_t sym, int64_t mods, bool is_down) {
    bool is_alt = sym == 0xffe9;
    if (!is_down) {
        if (is_alt && in_alt_alone) ds_alt();
        in_alt_alone = false;
        return;
    }
    in_alt_alone = is_alt && !mods;
    if (in_alt_alone) return;
    ds_glide_stop();
    in_type(key, sym, mods);
}
/* A key goes down or up. The state of the keyboard is still that before it. A screen reader may want the key for itself. */
static bool at_takes_key(uint32_t key, uint32_t sym, int64_t mods, bool is_down);      /* atspi.c; if so, it calls `in_key_counts` unless the reader wants it */
static void in_key(uint32_t key, bool is_down) {
    uint32_t sym = in_x.xkb_state_key_get_one_sym(in_keys.state, key);
    int64_t mods = in_mods();
    if (!at_takes_key(key, sym, mods, is_down)) in_key_counts(key, sym, mods, is_down);
}

/* ---- What an input method writes. */
static bool in_has_mark;                        /* the program shows something that is not yet a text */
static kw_win* in_mark_of;                      /* there */
/* Takes the text, which can be NULL for none. */
static void in_marks(char* text) {
    bool has = text && *text;
    if (has || in_has_mark) { ds_push((kw_event){ .kind = EV_MARK, .text = has ? text : strdup("") }); if (!has) free(text); } else free(text);
    in_has_mark = has;
    in_mark_of = kw_on;
}
static void in_writes(char* text) {
    if (!text || !*text) { free(text); return; }
    ds_push((kw_event){ .kind = EV_TEXT, .text = text });
    in_has_mark = false;
}
/* The window goes, and nothing of the above is in it any more. */
static void in_forget_window(void) {
    in_alt_alone = false;
    if (in_at.of == kw_on) { in_at.of = &kw_first; in_at.on = ON_NOTHING; in_at.down = in_at.swallowed = 0; }
    if (in_finger.of == kw_on) { in_finger.of = &kw_first; in_finger.is_down = false; in_finger.means = FINGER_FREE; }
    if (in_mark_of == kw_on) in_has_mark = false;
}
