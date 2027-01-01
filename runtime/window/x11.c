/* A window with X11: `desktop.c` says what it is, and this shows it. In the window is a smaller one that has only what the
   program draws, which the GPU gives to it, since that way its size changes only when a picture of that size is ready.
   What blends with the program, such as a question, is a part of its frame. The menu bar, the shadow and menus are windows of
   their own, whose background is their picture, so that the server can show them again by itself.

   There are two connections. The main thread has all events and requests on `x.display`. The thread of the program has
   `x.draws`, where the driver of the GPU is as well, and never waits for an event there. What one of them makes and the
   other one uses has to be with the server first (`XSync`). */
#include <langinfo.h>
#include <locale.h>
#include <limits.h>
#include <wchar.h>

typedef unsigned long x_id;                     /* a window, a picture, an atom, a time: all of them are this long */

/* ---- The libraries, and what they give, as their headers have it. */
#define X_OF_EVENT int type; unsigned long serial; int is_sent; void* display;
typedef struct { X_OF_EVENT x_id window, root, inner, time; int x, y, root_x, root_y; unsigned int state, key; int same; } x_key_event;
typedef struct { X_OF_EVENT x_id event, window; int x, y, w, h, border; x_id above; int is_free; } x_size_event;
typedef struct { X_OF_EVENT x_id window, kind; int format; union { char bytes[20]; long l[5]; } data; } x_message;
typedef struct { X_OF_EVENT x_id window, name, time; int state; } x_property_event;
typedef struct { X_OF_EVENT x_id window; int mode, detail; } x_focus_event;
typedef struct { X_OF_EVENT x_id window; int state; } x_visible_event;
typedef struct { X_OF_EVENT x_id owner, asker, board, target, property, time; } x_request;
typedef struct { X_OF_EVENT x_id asker, board, target, property, time; } x_answer;
typedef struct { X_OF_EVENT x_id window, board, time; } x_board_gone;
typedef struct { X_OF_EVENT int extension, kind; unsigned int cookie; void* data; } x_cookie;
typedef struct { X_OF_EVENT x_id time; int kind; unsigned int device; } x_keyboard_event;
typedef struct { X_OF_EVENT x_id window; int kind; x_id owner, board, time, since; } x_owner_event;
typedef union {
    int type;
    struct { X_OF_EVENT x_id window; } any;
    x_key_event key; x_size_event size; x_message message; x_property_event property; x_focus_event focus; x_visible_event visible;
    x_request request; x_answer answer; x_board_gone gone; x_cookie cookie; x_keyboard_event keyboard; x_owner_event owner;
    long room[24];
} x_event;
typedef struct { int type; void* display; x_id thing; unsigned long serial; unsigned char code, request, part; } x_error_event;
typedef struct { void* visual; x_id number; int screen, depth, class; unsigned long red, green, blue; int map_size, bits; } x_visual;
typedef struct {
    x_id picture; unsigned long pixel; x_id border_picture; unsigned long border; int gravity, place, store; unsigned long planes, store_pixel;
    int saves; long events, not_through; int is_free; x_id colors, cursor;
} x_look;
typedef struct { int w, h, offset, format; char* data; int order, unit, bit_order, pad, depth, row, bits; unsigned long red, green, blue; char* of; void* calls[6]; } x_image;
typedef struct { short x, y; unsigned short w, h; } x_box;
typedef struct { int hi; unsigned int lo; } x_number;
enum { X_KEY_DOWN = 2, X_KEY_UP = 3, X_FOCUS_IN = 9, X_FOCUS_OUT = 10, X_EXPOSE = 12, X_VISIBLE = 15, X_GONE = 17, X_UNMAPPED = 18, X_MAPPED = 19, X_SIZED = 22, X_PROPERTY = 28,
    X_BOARD_GONE = 29, X_REQUEST = 30, X_ANSWER = 31, X_MESSAGE = 33, X_MAPPING = 34, X_COOKIE = 35 };
enum { ON_KEYS = 1 << 0 | 1 << 1, ON_EXPOSE = 1 << 15, ON_VISIBLE = 1 << 16, ON_STRUCTURE = 1 << 17, ON_CHILDREN = 3 << 19, ON_FOCUS = 1 << 21, ON_PROPERTY = 1 << 22 };
enum { X_ATOM = 4, X_CARDINAL = 6, X_STRING = 31, X_WINDOW = 33 };      /* atoms that are always there */

#define X_LIB(X) \
    X(int, XInitThreads, (void)) \
    X(void*, XOpenDisplay, (const char* name)) \
    X(int, XDefaultScreen, (void* d)) \
    X(x_id, XRootWindow, (void* d, int screen)) \
    X(int, XConnectionNumber, (void* d)) \
    X(int, XPending, (void* d)) \
    X(int, XNextEvent, (void* d, x_event* e)) \
    X(int, XCheckTypedWindowEvent, (void* d, x_id w, int type, x_event* e)) \
    X(int, XFlush, (void* d)) \
    X(int, XSync, (void* d, int drops)) \
    X(unsigned long, XNextRequest, (void* d)) \
    X(void*, XSetErrorHandler, (int (*f)(void* d, x_error_event* e))) \
    X(void*, XSetIOErrorHandler, (int (*f)(void* d))) \
    X(int, XGetErrorText, (void* d, int code, char* to, int n)) \
    X(int, XInternAtoms, (void* d, char** names, int n, int only_old, x_id* out)) \
    X(int, XMatchVisualInfo, (void* d, int screen, int depth, int class, x_visual* out)) \
    X(x_id, XCreateColormap, (void* d, x_id w, void* visual, int all)) \
    X(x_id, XCreateWindow, (void* d, x_id in, int x, int y, unsigned int w, unsigned int h, unsigned int border, int depth, unsigned int class, void* visual, unsigned long mask, x_look* a)) \
    X(int, XDestroyWindow, (void* d, x_id w)) \
    X(int, XMapWindow, (void* d, x_id w)) \
    X(int, XMapRaised, (void* d, x_id w)) \
    X(int, XUnmapWindow, (void* d, x_id w)) \
    X(int, XResizeWindow, (void* d, x_id w, unsigned int wide, unsigned int high)) \
    X(int, XMoveResizeWindow, (void* d, x_id w, int x, int y, unsigned int wide, unsigned int high)) \
    X(int, XIconifyWindow, (void* d, x_id w, int screen)) \
    X(int, XSelectInput, (void* d, x_id w, long events)) \
    X(int, XSetWindowBackground, (void* d, x_id w, unsigned long pixel)) \
    X(int, XSetWindowBackgroundPixmap, (void* d, x_id w, x_id picture)) \
    X(int, XClearWindow, (void* d, x_id w)) \
    X(int, XTranslateCoordinates, (void* d, x_id from, x_id to, int x, int y, int* tx, int* ty, x_id* inner)) \
    X(int, XGetGeometry, (void* d, x_id w, x_id* root, int* x, int* y, unsigned int* wide, unsigned int* high, unsigned int* border, unsigned int* depth)) \
    X(int, XChangeProperty, (void* d, x_id w, x_id name, x_id type, int format, int how, const void* data, int n)) \
    X(int, XDeleteProperty, (void* d, x_id w, x_id name)) \
    X(int, XGetWindowProperty, (void* d, x_id w, x_id name, long at, long most, int deletes, x_id type, x_id* is, int* format, unsigned long* n, unsigned long* left, unsigned char** data)) \
    X(int, XSendEvent, (void* d, x_id w, int through, long events, x_event* e)) \
    X(int, XSetSelectionOwner, (void* d, x_id board, x_id w, x_id time)) \
    X(x_id, XGetSelectionOwner, (void* d, x_id board)) \
    X(int, XConvertSelection, (void* d, x_id board, x_id target, x_id property, x_id w, x_id time)) \
    X(x_id, XCreatePixmap, (void* d, x_id w, unsigned int wide, unsigned int high, unsigned int depth)) \
    X(int, XFreePixmap, (void* d, x_id p)) \
    X(void*, XCreateGC, (void* d, x_id w, unsigned long mask, void* values)) \
    X(int, XFreeGC, (void* d, void* gc)) \
    X(int, XInitImage, (x_image* i)) \
    X(int, XPutImage, (void* d, x_id to, void* gc, x_image* i, int from_x, int from_y, int x, int y, unsigned int w, unsigned int h)) \
    X(int, XDefineCursor, (void* d, x_id w, x_id cursor)) \
    X(int, XFreeCursor, (void* d, x_id cursor)) \
    X(x_id, XCreatePixmapCursor, (void* d, x_id picture, x_id mask, void* front, void* back, unsigned int x, unsigned int y)) \
    X(int, XGrabKeyboard, (void* d, x_id w, int owner, int pointer, int keyboard, x_id time)) \
    X(int, XUngrabKeyboard, (void* d, x_id time)) \
    X(int, XQueryExtension, (void* d, const char* name, int* code, int* event, int* error)) \
    X(int, XGetEventData, (void* d, x_cookie* c)) \
    X(void, XFreeEventData, (void* d, x_cookie* c)) \
    X(int, XFree, (void* p)) \
    X(int, XkbQueryExtension, (void* d, int* code, int* event, int* error, int* major, int* minor)) \
    X(int, XkbSelectEvents, (void* d, unsigned int device, unsigned int which, unsigned int values)) \
    X(int, XkbSetDetectableAutoRepeat, (void* d, int on, int* can)) \
    X(int, XRefreshKeyboardMapping, (x_event* e)) \
    X(int, XFilterEvent, (x_event* e, x_id w)) \
    X(char*, XSetLocaleModifiers, (const char* s)) \
    X(void*, XOpenIM, (void* d, void* base, char* name, char* class)) \
    X(char*, XGetIMValues, (void* im, ...)) \
    X(char*, XSetIMValues, (void* im, ...)) \
    X(int, XRegisterIMInstantiateCallback, (void* d, void* base, char* name, char* class, void (*f)(void* d, void* of, void* data), void* of)) \
    X(int, XUnregisterIMInstantiateCallback, (void* d, void* base, char* name, char* class, void (*f)(void* d, void* of, void* data), void* of)) \
    X(void*, XCreateIC, (void* im, ...)) \
    X(char*, XSetICValues, (void* ic, ...)) \
    X(void, XSetICFocus, (void* ic)) \
    X(void, XUnsetICFocus, (void* ic)) \
    X(char*, Xutf8ResetIC, (void* ic)) \
    X(int, Xutf8LookupString, (void* ic, x_event* e, char* to, int n, x_id* sym, int* status)) \
    X(void*, XVaCreateNestedList, (int none, ...)) \
    X(void*, XCreateFontSet, (void* d, const char* names, char*** missing, int* n, char** other)) \
    X(void, XDestroyIC, (void* ic)) \
    X(void, XFreeStringList, (char** all))
static struct { X_LIB(DS_FIELD) } xl;

typedef struct { int device, length; unsigned char* mask; } x_hears;
typedef struct { int device; char* name; int use, of, is_on, class_count; void** classes; } x_device_info;
typedef struct { int type, source, number, is_across; double step; int flags; } x_scroll_class;         /* type 3; `is_across` is 1 for up and down, 2 for the side */
typedef struct { int type, source, number; x_id label; double least, most, value; int resolution, mode; } x_axis_class;        /* type 2 */
typedef struct {
    X_OF_EVENT int extension, kind; x_id time; int device, source, detail; x_id root, window, inner; double root_x, root_y, x, y; int flags;
    struct { int length; unsigned char* mask; } buttons;
    struct { int length; unsigned char* mask; double* values; } axes;
    int mods[4], groups[4];
} x_pointer_event;
typedef struct {
    X_OF_EVENT int extension, kind; x_id time; int device, source, detail; x_id root, window, inner; double root_x, root_y, x, y; int mode, has_focus, same;
    struct { int length; unsigned char* mask; } buttons;
    int mods[4], groups[4];
} x_crossing_event;
enum { XI_CHANGED = 1, XI_DOWN = 4, XI_UP, XI_MOTION, XI_ENTER, XI_LEAVE, XI_TOUCH = 18, XI_TOUCH_MOVES, XI_TOUCH_ENDS };
#define X_INPUT(X) \
    X(int, XIQueryVersion, (void* d, int* major, int* minor)) \
    X(int, XISelectEvents, (void* d, x_id w, x_hears* masks, int n)) \
    X(x_device_info*, XIQueryDevice, (void* d, int device, int* n)) \
    X(void, XIFreeDeviceInfo, (x_device_info* all)) \
    X(x_id*, XIListProperties, (void* d, int device, int* n)) \
    X(int, XIGrabDevice, (void* d, int device, x_id w, x_id time, x_id cursor, int mode, int other_mode, int owner, x_hears* mask)) \
    X(int, XIUngrabDevice, (void* d, int device, x_id time))
static struct { X_INPUT(DS_FIELD) } xi;

/* What a window does not need: all of these are NULL without the library, and then so is what `x_has` says of it. */
#define X_MORE(X) \
    X(int, XShapeQueryExtension, (void* d, int* event, int* error)) \
    X(void, XShapeCombineRectangles, (void* d, x_id w, int kind, int x, int y, x_box* all, int n, int how, int order)) \
    X(void, XShapeCombineMask, (void* d, x_id w, int kind, int x, int y, x_id mask, int how)) \
    X(int, XSyncQueryExtension, (void* d, int* event, int* error)) \
    X(int, XSyncInitialize, (void* d, int* major, int* minor)) \
    X(x_id, XSyncCreateCounter, (void* d, x_number n)) \
    X(int, XSyncSetCounter, (void* d, x_id counter, x_number n)) \
    X(int, XSyncDestroyCounter, (void* d, x_id counter))
#define X_FIXES(X) \
    X(int, XFixesQueryExtension, (void* d, int* event, int* error)) \
    X(int, XFixesQueryVersion, (void* d, int* major, int* minor)) \
    X(void, XFixesSelectSelectionInput, (void* d, x_id w, x_id board, unsigned long events))
typedef struct { x_id name; int is_first, is_automatic, count, x, y, w, h, wide_mm, high_mm; x_id* outputs; } x_monitor;
#define X_RANDR(X) \
    X(int, XRRQueryExtension, (void* d, int* event, int* error)) \
    X(int, XRRQueryVersion, (void* d, int* major, int* minor)) \
    X(x_monitor*, XRRGetMonitors, (void* d, x_id w, int only_active, int* n)) \
    X(void, XRRFreeMonitors, (x_monitor* all)) \
    X(void*, XRRGetScreenInfo, (void* d, x_id w)) \
    X(short, XRRConfigCurrentRate, (void* info)) \
    X(void, XRRFreeScreenConfigInfo, (void* info))
#define X_CURSOR(X) \
    X(x_id, XcursorLibraryLoadCursor, (void* d, const char* name)) \
    X(int, XcursorSetTheme, (void* d, const char* theme)) \
    X(int, XcursorSetDefaultSize, (void* d, int size))
#define X_XCB(X) X(void*, XGetXCBConnection, (void* d))
#define X_KEYS(X) \
    X(int, xkb_x11_setup_xkb_extension, (void* c, uint16_t major, uint16_t minor, int flags, uint16_t* has_major, uint16_t* has_minor, uint8_t* event, uint8_t* error)) \
    X(int32_t, xkb_x11_get_core_keyboard_device_id, (void* c)) \
    X(void*, xkb_x11_keymap_new_from_device, (void* context, void* c, int32_t device, int flags))
typedef struct { unsigned int number; } x_cookie_of;
#define X_EVENTS(X) \
    X(const uint8_t*, xcb_get_extension_data, (void* c, void* of)) \
    X(uint32_t, xcb_generate_id, (void* c)) \
    X(void*, xcb_register_for_special_xge, (void* c, void* of, uint32_t number, uint32_t* stamp)) \
    X(uint8_t*, xcb_poll_for_special_event, (void* c, void* queue)) \
    X(void, xcb_unregister_for_special_event, (void* c, void* queue))
#define X_PRESENT(X) X(x_cookie_of, xcb_present_select_input, (void* c, uint32_t number, uint32_t w, uint32_t events))
static struct { X_MORE(DS_FIELD) X_FIXES(DS_FIELD) X_RANDR(DS_FIELD) X_CURSOR(DS_FIELD) X_XCB(DS_FIELD) X_KEYS(DS_FIELD) X_EVENTS(DS_FIELD) X_PRESENT(DS_FIELD) } xm;
static struct { bool shape, sync, fixes, monitors, cursors, xcb, keymap; int fixes_event, keyboard_event, input; } x_has;

/* Whether all of it is there. */
#define X_TRY(ret, name, args) *(void**)(void*)&xm.name = lib ? dlsym(lib, #name) : NULL; is_whole = is_whole && xm.name;
#define X_OPEN(file, all) static bool x_open_##all(void) { void* lib = dlopen(file, RTLD_NOW); bool is_whole = lib != NULL; all(X_TRY) return is_whole; }
X_OPEN("libXext.so.6", X_MORE)
X_OPEN("libXfixes.so.3", X_FIXES)
X_OPEN("libXrandr.so.2", X_RANDR)
X_OPEN("libXcursor.so.1", X_CURSOR)
X_OPEN("libX11-xcb.so.1", X_XCB)
X_OPEN("libxkbcommon-x11.so.0", X_KEYS)
X_OPEN("libxcb.so.1", X_EVENTS)
X_OPEN("libxcb-present.so.0", X_PRESENT)

#define X_NAMES(X) \
    X(WM_PROTOCOLS) X(WM_DELETE_WINDOW) X(WM_CLASS) X(WM_NAME) X(WM_HINTS) X(WM_NORMAL_HINTS) X(WM_CLIENT_MACHINE) X(WM_CLIENT_LEADER) X(_NET_WM_USER_TIME) X(WM_TRANSIENT_FOR) X(UTF8_STRING) X(MANAGER) X(RESOURCE_MANAGER) \
    X(_NET_WM_NAME) X(_NET_WM_ICON_NAME) X(_NET_WM_PID) X(_NET_WM_PING) X(_NET_WM_SYNC_REQUEST) X(_NET_WM_SYNC_REQUEST_COUNTER) X(_NET_WM_MOVERESIZE) X(_NET_SUPPORTED) X(_NET_WORKAREA) X(_NET_ACTIVE_WINDOW) X(_NET_WM_OPAQUE_REGION) \
    X(_NET_WM_STATE) X(_NET_WM_STATE_MAXIMIZED_VERT) X(_NET_WM_STATE_MAXIMIZED_HORZ) X(_NET_WM_STATE_FULLSCREEN) X(_NET_WM_STATE_HIDDEN) \
    X(_NET_WM_WINDOW_TYPE) X(_NET_WM_WINDOW_TYPE_NORMAL) X(_NET_WM_WINDOW_TYPE_DROPDOWN_MENU) X(_NET_WM_WINDOW_TYPE_POPUP_MENU) X(_NET_WM_WINDOW_TYPE_COMBO) \
    X(_NET_STARTUP_ID) X(_NET_STARTUP_INFO) X(_NET_STARTUP_INFO_BEGIN) X(_GTK_FRAME_EXTENTS) X(_GTK_SHOW_WINDOW_MENU) X(_GTK_EDGE_CONSTRAINTS) X(_MOTIF_WM_HINTS) X(_KDE_NET_WM_BLUR_BEHIND_REGION) \
    X(_XSETTINGS_SETTINGS) X(CLIPBOARD) X(CLIPBOARD_MANAGER) X(SAVE_TARGETS) X(TARGETS) X(MULTIPLE) X(ATOM_PAIR) X(TIMESTAMP) X(INCR) X(TEXT) X(SAANRU_SAVED) X(SAANRU_KINDS) \
    X(SAANRU_PASTE_0) X(SAANRU_PASTE_1) X(SAANRU_PASTE_2) X(SAANRU_PASTE_3) X(SAANRU_DROP) \
    X(XdndAware) X(XdndEnter) X(XdndPosition) X(XdndStatus) X(XdndLeave) X(XdndDrop) X(XdndFinished) X(XdndSelection) X(XdndTypeList) X(XdndActionCopy)
/* Behind them are those that are no words of C, and two with the number of the screen in them. */
#define X_IN_LIST(name) A##name,
enum { X_NAMES(X_IN_LIST) A_UTF8, A_PLAIN, A_TAP, A_SYNAPTICS, A_SETTINGS, A_COMPOSITOR, A_FILES, X_ATOMS };
static x_id x_atoms[X_ATOMS];
#define ATOM(name) x_atoms[A##name]

/* ---- What there is. */
static struct {
    void* display, *draws;                      /* the connection of the main thread, and that of the program */
    void* xcb;                                  /* `display` for the libraries of XCB, or NULL */
    void* present;                              /* what says that a frame is on the screen, or NULL */
    int screen;
    x_id root, board;                           /* `board` is a window that nobody sees, for the clipboard */
    x_id time;                                  /* of the last thing that the user did */
    x_id manager;                               /* who has the settings for all programs, or 0 */
    x_id* supported;                            /* what the desktop knows */
    size_t supported_count;
    void* visuals[2];                           /* one with 24 bits, and one with 32 that one can see through, or NULL */
    x_id colors[2];
    double scale;
    double rate;                                /* how often the screen shows something new, in a second */
    bool has_compositor;                        /* it mixes windows, so that one can see through them */
} x;

typedef struct { double w, h, above; int margin, wide, high; } x_size;       /* `wide` and `high` are of the whole window, in pixels */
/* A window. With `ds_lock`, but for what never changes. */
struct x_window {
    x_id window, inner, bar, pieces[8];         /* what the desktop sees; in it that of the GPU, the menu bar and the shadow */
    bool can_blend;                             /* it has the visual for it */
    double free_w, free_h;                      /* the size of the program while the desktop does not give one, in points */
    double last_w, last_h, last_at;              /* the one before that, and since when it is not that any more */
    int wide, high;                             /* of the window with all, in pixels */
    int margin;                                 /* how much of that is the shadow on each side */
    int root_x, root_y;                         /* where all of it is on the screen */
    unsigned long asked;                        /* the request that gave it a size. What is said of a size before that is old */
    bool is_max_w, is_max_h, is_full, is_tiled, is_low, is_unmapped, is_covered;
    bool is_mapped;                             /* it was shown once */
    bool had_focus;                             /* it had the keys once. Only for the main thread */
    x_id counter;                               /* tells the desktop which size is drawn, or 0 */
    x_number sync;                              /* what it is to be after the size with this number */
    int64_t sync_size;
    bool has_sync, is_synced;                   /* the desktop said a number; it is the answer to a size */
    int64_t shown;                              /* the number of the size of the last frame */
    int64_t color;                              /* what is behind the picture while there is none of the right size */
    bool is_told, was_told;                     /* somebody says when a frame is on the screen; it did so once */
    bool gpu_is_told;                           /* what the GPU knows of that. Only for the program */
    int64_t placed;                             /* the size that all parts have */
    double seen_at;                             /* when the screen had the last frame, where nobody says so. Only for the main thread */
    void* presents;                             /* the queue of what says that a frame is there, or NULL */
    uint32_t present;                           /* its number */
    x_size sizes[64];
    /* For the input method, only for the main thread: */
    void* context;
    bool is_on;                                 /* it has the keys, since a text has the focus */
    short px, py;
};
static x_window* x_own(void) { return ds_own()->x; }
/* Chooses the window that has this one of the server, whatever part of it that is. */
static bool x_choose(x_id w) {
    for (size_t i = 0; w && i < ds_all_count; i++) {
        const x_window* o = ds_all[i]->x;
        if (o && (o->window == w || o->inner == w)) { kw_on = ds_all[i]->of; return true; }
    }
    return false;
}
static bool x_is_unseen(void) { return x_own()->is_low || x_own()->is_unmapped || x_own()->is_covered; }
static bool x_is_large(void) { return x_own()->is_max_w || x_own()->is_max_h || x_own()->is_full || x_own()->is_tiled; }

/* A menu. With `ds_lock`. */
static struct { x_id window; int x, y, w, h, edge; bool blends, is_shown; } x_menus[MOST_LEVELS];      /* where its lines are on the screen; `edge` is around them, with the shadow or only a line */

static int x_pixels_of(double points, double scale) { return (int)lround(points * scale); }

/* ---- Errors. A window of another program can be gone at any time, and one of ours before a request of the other connection. */
static int x_error(void* d, x_error_event* e) {
    static unsigned char seen[256];
    if (e->code == 3 || e->code == 9 || seen[e->request]) return 0;
    seen[e->request] = 1;
    char text[128] = "";
    xl.XGetErrorText(d, e->code, text, sizeof text);
    fprintf(stderr, "the X server has refused a request of the window: %s (request %d.%d)\n", text, e->request, e->part);
    return 0;
}
static int x_lost(void* d) {
    (void)d;
    static pthread_mutex_t once = PTHREAD_MUTEX_INITIALIZER;
    pthread_mutex_lock(&once);
    fprintf(stderr, "error: the desktop has closed the window: the connection to the X server is gone\n");
    fflush(NULL);
    _exit(2);
}

/* ---- Properties. */
/* All of one, to be freed with `XFree`, or NULL. Numbers with 32 bits are `long` there. */
static void* x_get(x_id w, x_id name, x_id type, size_t* n) {
    x_id is = 0;
    int format = 0;
    unsigned long count = 0, left = 0;
    unsigned char* data = NULL;
    *n = 0;
    if (!w || xl.XGetWindowProperty(x.display, w, name, 0, LONG_MAX / 4, 0, type, &is, &format, &count, &left, &data) || !data) return NULL;
    if (is != type || !count) { xl.XFree(data); return NULL; }
    *n = count;
    return data;
}
static void x_put_longs(void* d, x_id w, x_id name, x_id type, const long* all, int n) { xl.XChangeProperty(d, w, name, type, 32, 0, all, n); }
static void x_put_text(x_id w, x_id name, x_id type, const char* s) { xl.XChangeProperty(x.display, w, name, type, 8, 0, s, (int)strlen(s)); }
static bool x_supports(x_id what) {
    for (size_t i = 0; i < x.supported_count; i++) if (x.supported[i] == what) return true;
    return false;
}
/* Asks the desktop for something about the window. */
static void x_tell_root(x_id kind, long a, long b, long c, long d, long e) {
    x_event m = { .message = { .type = X_MESSAGE, .window = x_own()->window, .kind = kind, .format = 32, .data = { .l = { a, b, c, d, e } } } };
    xl.XSendEvent(x.display, x.root, 0, ON_CHILDREN, &m);
}

/* ---- What the desktop is set to: how many pixels a point has, and what other programs look like. */
static uint32_t x_read(const uint8_t* p, int bytes, bool is_big) {
    uint32_t n = 0;
    for (int i = 0; i < bytes; i++) n |= (uint32_t)p[i] << 8 * (is_big ? bytes - 1 - i : i);
    return n;
}
static bool x_ends_with(const char* s, const char* end) { size_t n = strlen(s), k = strlen(end); return n >= k && !strcasecmp(s + n - k, end); }
static struct { char theme[128]; int size; } x_cursors_are;             /* as the manager of settings says it, or empty */
static void x_forget_cursors(void);
/* The settings that all programs share (XSETTINGS). Gives the pixels for an inch, or 0 if they do not say. */
static double x_read_settings(void) {
    size_t n = 0;
    double dpi = 0;
    x.manager = xl.XGetSelectionOwner(x.display, x_atoms[A_SETTINGS]);
    if (x.manager) xl.XSelectInput(x.display, x.manager, ON_STRUCTURE | ON_PROPERTY);
    uint8_t* all = x.manager ? x_get(x.manager, ATOM(_XSETTINGS_SETTINGS), ATOM(_XSETTINGS_SETTINGS), &n) : NULL;
    if (!all) return 0;
    bool is_big = all[0] == 1;
    char theme[128] = "";
    int cursor = 0;
    for (size_t at = 12; at + 8 <= n;) {
        int type = all[at];
        size_t length = x_read(all + at + 2, 2, is_big), value = at + 4 + (length + 3) / 4 * 4 + 4;
        if (value + 4 > n) break;
        char name[64];
        snprintf(name, sizeof name, "%.*s", (int)length, (const char*)all + at + 4);
        uint32_t v = x_read(all + value, 4, is_big);
        const char* s = (const char*)all + value + 4;
        if (type == 1 && v > n - value - 4) break;
        at = value + (type == 0 ? 4 : type == 1 ? 4 + ((size_t)v + 3) / 4 * 4 : 8);
#define IS(text) !strcmp(name, text)
        pthread_mutex_lock(&ds_lock);
        if (type == 0) {
            int64_t i = (int32_t)v;
            if (IS("Xft/DPI") && i > 0) dpi = (double)i / 1024;
            if (IS("Net/DoubleClickTime") && i >= 100 && i <= 2000) { ds_set.double_click = (double)i / 1000; ds_set.has_double_click = true; }
            if (IS("Gtk/CursorThemeSize") && i > 0 && i < 512) cursor = (int)i;
            if (IS("Gtk/EnableAnimations")) ds_set.has_calm_theme = !i;
        } else if (type == 1) {
            char text[128];
            snprintf(text, sizeof text, "%.*s", (int)(v < sizeof text ? v : sizeof text - 1), s);
            if (IS("Net/ThemeName")) ds_set.has_dark_theme = x_ends_with(text, "dark");
            if (IS("Gtk/CursorThemeName")) memcpy(theme, text, sizeof theme);
            if (IS("Gtk/DecorationLayout")) { ds_read_buttons(text); ds_set.has_buttons = true; }
        }
        pthread_mutex_unlock(&ds_lock);
#undef IS
    }
    xl.XFree(all);
    if (strcmp(theme, x_cursors_are.theme) || cursor != x_cursors_are.size) {
        memcpy(x_cursors_are.theme, theme, sizeof theme);
        x_cursors_are.size = cursor;
        x_forget_cursors();
    }
    return dpi;
}
static double x_read_resources(void) {
    size_t n;
    char* all = x_get(x.root, ATOM(RESOURCE_MANAGER), X_STRING, &n);
    double dpi = 0;
    for (char* s = all; s; s = strchr(s, '\n')) {
        while (*s == '\n') s++;
        if (!strncmp(s, "Xft.dpi:", 8)) dpi = atof(s + 8 + strspn(s + 8, " \t"));
    }
    if (all) xl.XFree(all);
    return dpi;
}
static void x_read_look(void) {
    double dpi = x_read_settings();
    if (!(dpi > 0)) dpi = x_read_resources();
    pthread_mutex_lock(&ds_lock);
    x.scale = dpi > 0 ? fmin(fmax(dpi / 96, 0.5), 8) : 1;
    ds_set.has_dense = dpi > 0;
    pthread_mutex_lock(&kw_lock);
    ds_set_look();
    pthread_mutex_unlock(&kw_lock);
    pthread_mutex_unlock(&ds_lock);
}
static void x_read_supported(void) {
    if (x.supported) xl.XFree(x.supported);
    x.supported = x_get(x.root, ATOM(_NET_SUPPORTED), X_ATOM, &x.supported_count);
}

/* ---- The size of the window. */
/* Asks the program for a picture of this size. With `ds_lock`. */
static void x_ask_size(double w, double h, double scale) {
    ds_own()->top.above = ds_above();
    pthread_mutex_lock(&kw_lock);
    kw_on->w = fmax(w, 1);
    kw_on->h = fmax(h, 1);
    kw_on->scale = scale;
    kw_on->asked_size++;
    x_own()->sizes[kw_on->asked_size % 64] = (x_size){ kw_on->w, kw_on->h, ds_own()->top.above, x_own()->margin, x_own()->wide, x_own()->high };
    pthread_mutex_unlock(&kw_lock);
    if (!kw_has_event(EV_SIZE, kw_on->number)) ds_push((kw_event){ .kind = EV_SIZE });
}
/* What the program gets of the size that the window has now. A point of which only a part is in the window is there as well. */
static void x_fit(double* w, double* h) {
    *w = ceil((x_own()->wide - 2 * x_own()->margin) / x.scale - 1.0 / 64);
    *h = ceil((x_own()->high - 2 * x_own()->margin) / x.scale - 1.0 / 64) - ds_above();
}
static void x_say_least(void) {
    long all[18] = { 1 << 4 | 1 << 3 | 1 << 9 };    /* the least size, that it was said by the program, and that its place is that of the frame */
    all[3] = x_own()->wide;
    all[4] = x_own()->high;
    all[5] = x_pixels_of(kw_on->how.least_w, x.scale) + 2 * x_own()->margin;
    all[6] = x_pixels_of(kw_on->how.least_h + ds_above(), x.scale) + 2 * x_own()->margin;
    if (!kw_on->how.can_resize) { all[0] |= 1 << 5; all[5] = all[7] = x_own()->wide; all[6] = all[8] = x_own()->high; }
    all[17] = 1;
    x_put_longs(x.display, x_own()->window, ATOM(WM_NORMAL_HINTS), 41, all, 18);
}
/* Gives the window the size that the program has. */
static void x_give_size(void) {
    x_own()->wide = (int)fmin(x_pixels_of(x_own()->free_w, x.scale) + 2 * x_own()->margin, 32767);
    x_own()->high = (int)fmin(x_pixels_of(x_own()->free_h + ds_above(), x.scale) + 2 * x_own()->margin, 32767);
    x_say_least();
    x_own()->asked = xl.XNextRequest(x.display);
    xl.XResizeWindow(x.display, x_own()->window, (unsigned)x_own()->wide, (unsigned)x_own()->high);
}
/* Something is another one now: the state of the window, its size, what is above the program, or how many pixels a point has. With `ds_lock`. */
static void x_changed(void) {
    bool was_ours = ds_own()->top.is_ours, was_large = ds_own()->top.is_large, was_full = ds_own()->top.is_full, was_solid = ds_own()->is_solid, had_no_shadow = ds_own()->has_no_shadow;
    int margin = x_own()->margin;
    double scale = kw_scale_now(), w, h, was_w, was_h;
    x_fit(&was_w, &was_h);
    ds_own()->top.is_ours = !kw_on->how.has_bar;
    ds_own()->top.is_full = x_own()->is_full;
    ds_own()->top.is_large = x_is_large();
    ds_own()->is_solid = !x_own()->can_blend || !x.has_compositor;
    ds_own()->has_no_shadow = ds_own()->is_solid || !x_has.shape || !x_supports(ATOM(_GTK_FRAME_EXTENTS));
    ds_own()->top.grip = ds_own()->top.is_ours && !ds_own()->top.is_large && ds_own()->has_no_shadow ? 5 : 0;
    x_own()->margin = ds_own()->top.is_ours && !ds_own()->top.is_large && !ds_own()->has_no_shadow ? x_pixels_of(SHADOW_EDGE, x.scale) : 0;
    if (margin != x_own()->margin) {
        long all[4] = { x_own()->margin, x_own()->margin, x_own()->margin, x_own()->margin };
        x_put_longs(x.display, x_own()->window, ATOM(_GTK_FRAME_EXTENTS), X_CARDINAL, all, 4);
    }
    bool is_free = !x_is_large();
    if (is_free && (margin != x_own()->margin || scale != x.scale || ds_above() != ds_own()->top.above)) x_give_size();
    x_fit(&w, &h);
    if (is_free && (w != x_own()->free_w || h != x_own()->free_h)) {
        x_own()->last_w = x_own()->free_w;
        x_own()->last_h = x_own()->free_h;
        x_own()->last_at = kw_real_clock();
        x_own()->free_w = w;
        x_own()->free_h = h;
    }
    /* Some desktops say how large it is before they say that it fills the screen. */
    if (!is_free && !was_large && !was_full && was_w == x_own()->free_w && was_h == x_own()->free_h && x_own()->last_w > 0 && kw_real_clock() - x_own()->last_at < 0.3) { x_own()->free_w = x_own()->last_w; x_own()->free_h = x_own()->last_h; }
    pthread_mutex_lock(&kw_lock);
    const x_size* s = &x_own()->sizes[kw_on->asked_size % 64];
    bool is_same = w == kw_on->w && h == kw_on->h && scale == x.scale && ds_above() == ds_own()->top.above && s->margin == x_own()->margin && s->wide == x_own()->wide && s->high == x_own()->high;
    pthread_mutex_unlock(&kw_lock);
    bool is_other = was_ours != ds_own()->top.is_ours || was_large != ds_own()->top.is_large || was_full != ds_own()->top.is_full || was_solid != ds_own()->is_solid || had_no_shadow != ds_own()->has_no_shadow;
    if (scale != x.scale || is_other) for (int i = 0; i < PANELS; i++) ds_own()->panels[i].is_new = true;
    if (!is_same) x_ask_size(w, h, x.scale);
    if (is_other) ds_changed();
    if (scale != x.scale) for (int i = 0; i < ds_level_count; i++) ds_draw_soon(PN_MENU + i);
}
/* `w` is 0 when only what is above the program is new. */
static void x_resize(double w, double h) {
    if (w > 0) {
        x_own()->free_w = w;
        x_own()->free_h = h;
        x_give_size();
    }
    x_changed();
}
/* Where the program begins on the screen. */
static bool x_is_at(double* px, double* py) {
    *px = x_own()->root_x + x_own()->margin;
    *py = x_own()->root_y + x_own()->margin + x_pixels_of(ds_own()->top.above, x.scale);
    return x_own()->is_mapped;
}

/* Tells the desktop that the last size it gave is on the screen, so that it gives the next one. */
static void x_answer_sync(void* of) {
    (void)of;
    pthread_mutex_lock(&ds_lock);
    if (x_own()->is_synced) xm.XSyncSetCounter(x.display, x_own()->counter, x_own()->sync);
    x_own()->is_synced = false;
    pthread_mutex_unlock(&ds_lock);
    ds_stop(x_answer_sync);
}
static void x_sized(const x_size_event* e) {
    bool answers = false;
    int a = e->x, b = e->y;
    x_id inner;
    /* The desktop says where it is on the screen, and the server where it is in the frame that the desktop has put around it. */
    if (!e->is_sent) xl.XTranslateCoordinates(x.display, x_own()->window, x.root, 0, 0, &a, &b, &inner);
    pthread_mutex_lock(&ds_lock);
    x_own()->root_x = a;
    x_own()->root_y = b;
    if (e->serial >= x_own()->asked) {
        x_own()->wide = e->w;
        x_own()->high = e->h;
        x_changed();
    }
    if (x_own()->has_sync) {
        pthread_mutex_lock(&kw_lock);
        x_own()->sync_size = kw_on->asked_size;
        pthread_mutex_unlock(&kw_lock);
        x_own()->is_synced = true;
        x_own()->has_sync = false;
        answers = x_own()->shown >= x_own()->sync_size;
        /* It waits for that, but not for ever. */
        if (!answers) ds_after(0.3, x_answer_sync, NULL);
    }
    pthread_mutex_unlock(&ds_lock);
    if (answers) x_answer_sync(NULL);
}

/* ---- Frames. */
/* The screen has all that was shown. */
static void x_on_screen(void* of) {
    (void)of;
    pthread_mutex_lock(&ds_lock);
    bool answers = x_own()->is_synced && x_own()->shown >= x_own()->sync_size, is_unseen = x_is_unseen();
    pthread_mutex_unlock(&ds_lock);
    if (answers) x_answer_sync(NULL);
    /* The server says it also of a window that nobody can see, but then nothing has to move. */
    if (!is_unseen) ds_frame_is_seen();
}
/* Nothing says when the screen has it. The driver waits for that itself, if it can; one that draws without a GPU cannot. */
static void x_on_screen_soon(void* of) {
    (void)of;
    double now = kw_real_clock(), at = x_own()->seen_at + 1 / x.rate - 0.001;
    x_own()->seen_at = fmax(at, now);
    if (at > now) ds_at(at, x_on_screen, NULL); else x_on_screen(NULL);
}
/* Somebody can see the window again, or no more. With `ds_lock` before, and `was` is what `x_is_unseen` said then. */
static void x_look_seen(bool was) {
    if (was == x_is_unseen()) return;
    ds_hide(!was);
    if (was) ds_do(x_on_screen, NULL);
}
/* Puts all parts where they belong in the window of this size. On the thread of the program. */
static void x_place(const x_size* s, double scale) {
    void* d = x.draws;
    int m = s->margin, up = x_pixels_of(s->above, scale), w = (int)lround(s->w * scale), h = (int)lround(s->h * scale);
    xl.XMoveResizeWindow(d, x_own()->inner, m, m + up, (unsigned)w, (unsigned)h);
    if (up > 0) {
        xl.XMoveResizeWindow(d, x_own()->bar, m, m, (unsigned)w, (unsigned)up);
        xl.XMapWindow(d, x_own()->bar);
    } else xl.XUnmapWindow(d, x_own()->bar);
    int corner = x_pixels_of(SHADOW_CORNER, scale);
    for (int i = 0; i < 8 && x_own()->pieces[0]; i++) {
        int k = i < 4 ? i : i + 1, a = k % 3, b = k / 3, pw = a == 1 ? s->wide - 2 * corner : corner, ph = b == 1 ? s->high - 2 * corner : corner;
        if (!m || pw < 1 || ph < 1) { xl.XUnmapWindow(d, x_own()->pieces[i]); continue; }
        xl.XMoveResizeWindow(d, x_own()->pieces[i], a == 0 ? 0 : a == 1 ? corner : s->wide - corner, b == 0 ? 0 : b == 1 ? corner : s->high - corner, (unsigned)pw, (unsigned)ph);
        xl.XMapWindow(d, x_own()->pieces[i]);
    }
    /* One can take the window a little outside of it. What is farther away is for what is behind. */
    int out = x_pixels_of(SHADOW_EDGE - 10, scale);
    x_box in = { (short)out, (short)out, (unsigned short)(s->wide - 2 * out), (unsigned short)(s->high - 2 * out) };
    if (m) xm.XShapeCombineRectangles(d, x_own()->window, 2, 0, 0, &in, 1, 0, 0);
    else if (x_has.shape) xm.XShapeCombineMask(d, x_own()->window, 2, 0, 0, 0, 0);
    if (kw_on->how.glass && ds_has_blur) {
        long all[4] = { m, m, s->wide - 2 * m, s->high - 2 * m };
        x_put_longs(d, x_own()->window, ATOM(_KDE_NET_WM_BLUR_BEHIND_REGION), X_CARDINAL, all, 4);
    } else if (!kw_on->how.glass && x_own()->can_blend) {
        long all[4] = { m, m + (up ? x_pixels_of(12, scale) : 0), s->wide - 2 * m, s->high - 2 * m - (up ? x_pixels_of(12, scale) : 0) };
        x_put_longs(d, x_own()->window, ATOM(_NET_WM_OPAQUE_REGION), X_CARDINAL, all, 4);
    }
}
static void x_frame(int64_t size_number) {
    pthread_mutex_lock(&ds_lock);
    ds_wait_for_frames();
    bool is_told = x_own()->is_told;
    if (is_told != x_own()->gpu_is_told) { x_own()->gpu_is_told = is_told; gpu_is_told(kw_on->screen, is_told); }
    pthread_mutex_lock(&kw_lock);
    x_size s = x_own()->sizes[size_number % 64];
    double scale = kw_on->scale;
    pthread_mutex_unlock(&kw_lock);
    if (size_number != x_own()->placed) {
        x_own()->placed = size_number;
        ds_arrange();
        x_place(&s, scale);
    }
    int64_t color = ds_own()->is_solid ? 0xff000000 | ds_palette().window >> 8 : 0;
    if (color != x_own()->color) { x_own()->color = color; xl.XSetWindowBackground(x.draws, x_own()->window, (unsigned long)color); }
    xl.XFlush(x.draws);
    pthread_mutex_unlock(&ds_lock);
}
static void x_shows(int64_t size_number) {
    if (!x_own()->is_mapped) {
        x_own()->is_mapped = true;
        xl.XMapWindow(x.draws, x_own()->window);
        xl.XFlush(x.draws);
    }
    ds_frame_goes();
    x_own()->shown = size_number;
    /* The driver may have to wait for the screen now, and the main thread goes on. */
    pthread_mutex_unlock(&ds_lock);
}
static void x_mind_caret(void* of);
static bool x_has_method(void);
static void x_shown(void) {
    pthread_mutex_lock(&ds_lock);
    if (!x_own()->is_told) ds_do(x_on_screen_soon, NULL);
    ds_frame_went();
    if (x_has_method()) ds_do(x_mind_caret, NULL);
}

/* ---- Pictures of what we draw ourselves. On the thread of the program. */
static bool x_is_in_frame(int panel) { return panel == PN_BACK || panel == PN_VEIL || panel == PN_ASK || (panel == PN_TOP && !(ds_above() > 0)); }
static struct { uint8_t* pixels; size_t room; int w, h; } x_drawn;
static uint8_t* x_pixels(int panel, int w, int h, size_t* bytes_per_row) {
    if (panel >= PN_MENU && !x_menus[panel - PN_MENU].window) return NULL;
    size_t bytes = (size_t)w * (size_t)h * 4;
    if (x_drawn.room < bytes) {
        free(x_drawn.pixels);
        x_drawn.pixels = malloc(bytes);
        if (!x_drawn.pixels) abort();
        x_drawn.room = bytes;
    }
    x_drawn.w = w;
    x_drawn.h = h;
    *bytes_per_row = (size_t)w * 4;
    return x_drawn.pixels;
}
/* A part of what was drawn is the background of a window, which is as large. */
static void x_paint(x_id w, bool blends, int from_x, int from_y, int wide, int high) {
    int depth = blends ? 32 : 24;
    x_image i = { .w = x_drawn.w, .h = x_drawn.h, .format = 2, .data = (char*)x_drawn.pixels, .unit = 32, .pad = 32, .depth = depth, .row = x_drawn.w * 4, .bits = 32, .red = 0xff0000, .green = 0xff00, .blue = 0xff };
    if (wide < 1 || high < 1 || !xl.XInitImage(&i)) return;
    x_id picture = xl.XCreatePixmap(x.draws, w, (unsigned)wide, (unsigned)high, (unsigned)depth);
    void* gc = xl.XCreateGC(x.draws, picture, 0, NULL);
    xl.XPutImage(x.draws, picture, gc, &i, from_x, from_y, 0, 0, (unsigned)wide, (unsigned)high);
    xl.XFreeGC(x.draws, gc);
    xl.XSetWindowBackgroundPixmap(x.draws, w, picture);
    xl.XFreePixmap(x.draws, picture);
    xl.XClearWindow(x.draws, w);
}
/* Where one cannot see through a window, this color is behind it. */
static void x_make_solid(int64_t color) {
    uint32_t under[3] = { color >> 8 & 255, color >> 16 & 255, color >> 24 & 255 };
    for (size_t i = 0, n = (size_t)x_drawn.w * (size_t)x_drawn.h * 4; i < n; i += 4) {
        uint32_t left = 255u - x_drawn.pixels[i + 3];
        for (int k = 0; left && k < 3; k++) x_drawn.pixels[i + (size_t)k] = (uint8_t)(x_drawn.pixels[i + (size_t)k] + (under[k] * left + 127) / 255);
    }
}
/* Cuts the corners of a menu, which are as round as `ds_draw_menu` has them, with the line around it. */
static void x_cut(x_id w, int wide, int high, double round) {
    x_box all[64];
    int n = 0, r = (int)ceil(round);
    if (r > 30) r = 30;
    for (int y = 0; y < r; y++) {
        double up = round - y - 0.5;
        int in = (int)lround(round - sqrt(fmax(round * round - up * up, 0)));
        all[n++] = (x_box){ (short)in, (short)y, (unsigned short)(wide - 2 * in), 1 };
        all[n++] = (x_box){ (short)in, (short)(high - 1 - y), (unsigned short)(wide - 2 * in), 1 };
    }
    all[n++] = (x_box){ 0, (short)r, (unsigned short)wide, (unsigned short)(high - 2 * r) };
    xm.XShapeCombineRectangles(x.draws, w, 0, 0, 0, all, n, 0, 0);
}
static void x_put(int panel) {
    ds_colors c = ds_palette();
    if (panel == PN_TOP) {
        if (ds_own()->is_solid) x_make_solid(ds_own()->top.is_active ? c.bar : c.window);
        x_paint(x_own()->bar, x_own()->can_blend, 0, 0, x_drawn.w, x_drawn.h);
    } else if (panel == PN_SHADOW) {
        int corner = x_drawn.w * SHADOW_CORNER / SHADOW_ALL, between = x_drawn.w - 2 * corner;
        for (int i = 0; i < 8; i++) {
            int k = i < 4 ? i : i + 1, a = k % 3, b = k / 3;
            x_paint(x_own()->pieces[i], true, a == 0 ? 0 : a == 1 ? corner : x_drawn.w - corner, b == 0 ? 0 : b == 1 ? corner : x_drawn.w - corner, a == 1 ? between : corner, b == 1 ? between : corner);
        }
    } else {
        int i = panel - PN_MENU;
        const ds_panel* p = &ds_own()->panels[panel];
        if (x_menus[i].blends) x_paint(x_menus[i].window, true, 0, 0, x_drawn.w, x_drawn.h);
        else {
            int wide = x_menus[i].w + 2 * x_menus[i].edge, high = x_menus[i].h + 2 * x_menus[i].edge, from = (int)lround(MENU_EDGE * x_drawn.w / p->w) - x_menus[i].edge;
            if (x_has.shape) x_cut(x_menus[i].window, wide, high, 13 * x_drawn.w / p->w);
            x_make_solid(c.menu);
            x_paint(x_menus[i].window, false, from, from, wide, high);
        }
        if (!x_menus[i].is_shown) xl.XMapRaised(x.draws, x_menus[i].window);
        x_menus[i].is_shown = true;
    }
    xl.XFlush(x.draws);
}

/* ---- The pointer. Its events say where it is in the window that got them, which is ours also while it is outside, if a button is
   down or a menu is open. */
static struct { int device; double root_x, root_y; x_id cursors[sizeof in_cursors / sizeof *in_cursors]; bool has_cursor[sizeof in_cursors / sizeof *in_cursors]; } x_at = { .device = 2 };
static void x_forget_cursors(void) {
    if (!x_has.cursors) return;
    for (size_t i = 0; i < sizeof in_cursors / sizeof *in_cursors; i++) {
        if (x_at.cursors[i]) xl.XFreeCursor(x.display, x_at.cursors[i]);
        x_at.cursors[i] = 0;
        x_at.has_cursor[i] = false;
    }
    if (x_cursors_are.theme[0]) xm.XcursorSetTheme(x.display, x_cursors_are.theme);
    if (x_cursors_are.size) xm.XcursorSetDefaultSize(x.display, x_cursors_are.size);
}
static x_id x_cursor_of(int c) {
    if (x_at.has_cursor[c]) return x_at.cursors[c];
    x_id found = 0;
    if (!in_cursors[c].shape) {
        unsigned short black[8] = { 0 };
        x_id nothing = xl.XCreatePixmap(x.display, x.root, 1, 1, 1);
        void* gc = xl.XCreateGC(x.display, nothing, 0, NULL);
        static char none[4];
        x_image i = { .w = 1, .h = 1, .format = 0, .data = none, .unit = 8, .pad = 8, .depth = 1, .row = 1, .bits = 1 };
        if (xl.XInitImage(&i)) xl.XPutImage(x.display, nothing, gc, &i, 0, 0, 0, 0, 1, 1);
        found = xl.XCreatePixmapCursor(x.display, nothing, nothing, black, black, 0, 0);
        xl.XFreeGC(x.display, gc);
        xl.XFreePixmap(x.display, nothing);
    }
    for (int i = 0; i < 3 && x_has.cursors && !found && in_cursors[c].names[i]; i++) found = xm.XcursorLibraryLoadCursor(x.display, in_cursors[c].names[i]);
    x_at.has_cursor[c] = true;
    return x_at.cursors[c] = found;
}
static void x_cursor(int c) { if (in_at.on < PN_MENU) xl.XDefineCursor(x.display, x_own()->window, x_cursor_of(c)); }

static bool x_is_in(const ds_panel* p, double px, double py) { return p->is_shown && px >= p->x && px < p->x + p->w && py >= p->y && py < p->y + p->h; }
/* What is at this pixel of the window. With `ds_lock`. */
static int x_what(double px, double py) {
    double left = (px - x_own()->margin) / x.scale, top = (py - x_own()->margin) / x.scale, wide = (x_own()->wide - 2 * x_own()->margin) / x.scale, high = (x_own()->high - 2 * x_own()->margin) / x.scale;
    double out = x_own()->margin ? 10 : 0, in = ds_own()->top.grip;
    if (left < -out || top < -out || left >= wide + out || top >= high + out) return ON_NOTHING;
    double y = top - ds_own()->top.above;
    const ds_panel* t = &ds_own()->panels[PN_TOP];
    bool is_top = x_is_in(t, left, y);
    /* Between buttons that lie on what the program draws, the pointer is for that. */
    if (is_top && !(ds_above() > 0)) is_top = left - t->x < ds_buttons_wide(ds_own()->left) || left - t->x >= t->w - ds_buttons_wide(ds_own()->right);
    if (left < in || top < in || left >= wide - in || top >= high - in) return ON_EDGE;
    if (x_is_in(&ds_own()->panels[PN_ASK], left, y)) return PN_ASK;
    if (x_is_in(&ds_own()->panels[PN_VEIL], left, y)) return PN_VEIL;
    return is_top ? PN_TOP : ON_WINDOW;
}
/* Where the pointer is in that, from the pixels of `window` and those of the screen. */
static void x_where(int on, x_id window, double px, double py, double root_x, double root_y, double to[2]) {
    if (on >= PN_MENU) {
        /* The place of a menu is known, and that of the window only by the event. */
        to[0] = (root_x - x_menus[on - PN_MENU].x) / x.scale + MENU_EDGE;
        to[1] = (root_y - x_menus[on - PN_MENU].y) / x.scale + MENU_EDGE;
        return;
    }
    if (window != x_own()->window) {
        int a, b;
        x_id inner;
        xl.XTranslateCoordinates(x.display, x.root, x_own()->window, 0, 0, &a, &b, &inner);
        px = root_x + a;
        py = root_y + b;
    }
    to[0] = (px - x_own()->margin) / x.scale;
    to[1] = (py - x_own()->margin) / x.scale;
    if (on == ON_EDGE) return;
    to[1] -= ds_own()->top.above;
    if (on >= 0) { to[0] -= ds_own()->panels[on].x; to[1] -= ds_own()->panels[on].y; }
}
/* The menu at this place of the screen. Events do not always say it: those of a finger are for the window that has the grab. */
static int x_menu_at(double root_x, double root_y) {
    for (int i = ds_level_count - 1; i >= 0; i--) if (root_x >= x_menus[i].x && root_x < x_menus[i].x + x_menus[i].w && root_y >= x_menus[i].y && root_y < x_menus[i].y + x_menus[i].h) return PN_MENU + i;
    return ON_NOTHING;
}
/* Chooses the window that this is in, and says what it is there. */
static int x_find(x_id window, double px, double py, double root_x, double root_y, double to[2]) {
    int menu = x_menu_at(root_x, root_y), on = ON_NOTHING;
    if (menu != ON_NOTHING) { on = menu; kw_on = ds_menu_of; }
    else if (x_choose(window)) on = x_what(px, py);
    if (on != ON_NOTHING) x_where(on, window, px, py, root_x, root_y, to);
    return on;
}
static void x_go_to(x_id window, double px, double py, double root_x, double root_y) {
    double to[2] = { 0, 0 };
    pthread_mutex_lock(&ds_lock);
    /* What a button went down on has the pointer until that goes up, unless a menu has opened. */
    bool is_kept = in_at.down && in_at.on != ON_NOTHING && x_menu_at(root_x, root_y) == ON_NOTHING;
    int on = in_at.on;
    if (is_kept) { kw_on = in_at.of; x_where(on, window, px, py, root_x, root_y, to); }
    else on = x_find(window, px, py, root_x, root_y, to);
    bool is_other = on != in_at.on || (on != ON_NOTHING && in_at.of != kw_on);
    pthread_mutex_unlock(&ds_lock);
    x_at.root_x = root_x;
    x_at.root_y = root_y;
    if (is_other) in_left();
    pthread_mutex_lock(&ds_lock);
    in_at.of = kw_on;
    in_at.on = on;
    in_at.x = to[0];
    in_at.y = to[1];
    if (is_other) in_set_cursor();
    pthread_mutex_unlock(&ds_lock);
    in_pointed();
}

/* What a device scrolls with: a number for each direction that only grows, and how much of it is one click of a wheel. */
typedef struct { int device; bool is_pad; struct { int number; bool is_across, has_last; double step, last; } ways[4]; int count; } x_device;
static x_device* x_devices;
static size_t x_device_count, x_device_room;
static bool x_is_pad(int device) {
    int n = 0;
    bool is = false;
    x_id* all = xi.XIListProperties(x.display, device, &n);
    for (int i = 0; i < n; i++) is |= all[i] == x_atoms[A_TAP] || all[i] == x_atoms[A_SYNAPTICS];
    if (all) xl.XFree(all);
    return is;
}
/* Also when the pointer comes back: it may have scrolled something else. */
static void x_read_devices(void) {
    int n = 0;
    x_device_info* all = xi.XIQueryDevice(x.display, 0, &n);
    x_device_count = 0;
    for (int i = 0; all && i < n; i++) {
        x_device d = { .device = all[i].device };
        for (int k = 0; k < all[i].class_count; k++) {
            const x_scroll_class* s = all[i].classes[k];
            if (s->type != 3 || d.count == 4 || !(fabs(s->step) > 0)) continue;
            d.ways[d.count].number = s->number;
            d.ways[d.count].is_across = s->is_across == 2;
            d.ways[d.count++].step = s->step;
        }
        for (int k = 0; k < all[i].class_count; k++) {
            const x_axis_class* v = all[i].classes[k];
            for (int j = 0; v->type == 2 && j < d.count; j++) if (d.ways[j].number == v->number) { d.ways[j].last = v->value; d.ways[j].has_last = true; }
        }
        if (!d.count) continue;
        d.is_pad = x_is_pad(d.device);
        x_devices = kw_grown(x_devices, x_device_count, &x_device_room, sizeof *x_devices);
        x_devices[x_device_count++] = d;
    }
    if (all) xi.XIFreeDeviceInfo(all);
}
static void x_scrolled(const x_pointer_event* e) {
    x_device* d = NULL;
    for (size_t i = 0; i < x_device_count; i++) if (x_devices[i].device == e->source) d = &x_devices[i];
    if (!d) return;
    double by[2] = { 0, 0 };
    bool has = false;
    const double* value = e->axes.values;
    for (int i = 0; i < e->axes.length * 8; i++) {
        if (!(e->axes.mask[i / 8] >> i % 8 & 1)) continue;
        double v = *value++;
        for (int k = 0; k < d->count; k++) {
            if (d->ways[k].number != i) continue;
            has = true;
            if (d->ways[k].has_last) by[d->ways[k].is_across ? 0 : 1] += (v - d->ways[k].last) / d->ways[k].step;
            d->ways[k].last = v;
            d->ways[k].has_last = true;
        }
    }
    if (!has) return;
    /* A click of a wheel is 24 points. Of fingers the driver says points, of which it makes a click of 15. When they leave it says that they moved by nothing. */
    double each = d->is_pad ? 15 : 24;
    if (by[0] != 0 || by[1] != 0) in_scroll(by[0] * each, by[1] * each, !d->is_pad);
    else if (d->is_pad) in_scroll_ends();
}
static void x_take_mods(const int mods[4], const int groups[4]) {
    if (in_keys.state) in_x.xkb_state_update_mask(in_keys.state, (uint32_t)mods[0], (uint32_t)mods[1], (uint32_t)mods[2], (uint32_t)groups[0], (uint32_t)groups[1], (uint32_t)groups[2]);
}
static void x_pointer(const x_cookie* c) {
    const x_pointer_event* e = c->data;
    const x_crossing_event* o = c->data;
    if (e->kind == XI_CHANGED) { x_read_devices(); return; }
    x_at.device = e->device;
    if (e->kind == XI_ENTER || e->kind == XI_LEAVE) {
        x_take_mods(o->mods, o->groups);
        /* From here into a part of it, or while a button is down, which ends with another one. */
        if (o->detail == 2 || in_at.down) return;
        /* The one that it leaves may hear of it after the one that it is in now. */
        if (e->kind == XI_LEAVE && x_choose(o->window) && in_at.of != kw_on) return;
        if (e->kind == XI_ENTER) { x_read_devices(); x_go_to(o->window, o->x, o->y, o->root_x, o->root_y); return; }
        pthread_mutex_lock(&ds_lock);
        bool counts = !ds_level_count;
        pthread_mutex_unlock(&ds_lock);
        in_alt_alone = false;
        if (counts) { ds_glide_stop(); in_left(); }
        return;
    }
    x_take_mods(e->mods, e->groups);
    if (e->kind != XI_MOTION) x.time = e->time;
    if (e->kind >= XI_TOUCH) {
        double to[2] = { 0, 0 };
        pthread_mutex_lock(&ds_lock);
        int on = in_finger.on;
        if (e->kind == XI_TOUCH) on = x_find(e->window, e->x, e->y, e->root_x, e->root_y, to);
        else { kw_on = in_finger.of; x_where(on, e->window, e->x, e->y, e->root_x, e->root_y, to); }
        pthread_mutex_unlock(&ds_lock);
        x_at.root_x = e->root_x;
        x_at.root_y = e->root_y;
        if (e->kind == XI_TOUCH) in_finger_down(e->detail, on, to[0], to[1]);
        else if (e->kind == XI_TOUCH_MOVES) in_finger_moves(e->detail, to[0], to[1]);
        else in_finger_up(e->detail);
        return;
    }
    x_go_to(e->window, e->x, e->y, e->root_x, e->root_y);
    if (e->kind == XI_MOTION) { x_scrolled(e); return; }
    if (e->detail >= 4 && e->detail <= 7) {
        /* A wheel that has only these buttons. What the server makes of the numbers above is there already. */
        double by = e->detail % 2 ? 24 : -24;
        if (e->kind == XI_DOWN && !(e->flags & 1 << 16)) in_scroll(e->detail > 5 ? by : 0, e->detail > 5 ? 0 : by, true);
        return;
    }
    int button = e->detail == 1 ? 0 : e->detail == 3 ? 1 : e->detail == 2 ? 2 : -1;
    if (button >= 0) in_press(button, e->kind == XI_DOWN);
}

static void x_left(void* of) { (void)of; in_left(); }
static void x_act(int what, int edges) {
    static const int ways[] = { 0, 1, 5, 0, 7, 0, 6, 0, 3, 2, 4 };       /* for the edges 1 top, 2 bottom, 4 left, 8 right: clockwise from the corner left above */
    if (what == DO_MOVE || what == DO_RESIZE) {
        if (what == DO_MOVE && !(in_at.down & 1)) return;
        int way = what == DO_MOVE ? 8 : ways[edges];
        /* The desktop takes the pointer, which nobody else may have then. */
        xi.XIUngrabDevice(x.display, x_at.device, x.time);
        x_tell_root(ATOM(_NET_WM_MOVERESIZE), (long)x_at.root_x, (long)x_at.root_y, way, 1, 1);
        ds_do(x_left, NULL);
    }
    if (what == DO_MAXIMIZE) x_tell_root(ATOM(_NET_WM_STATE), !(x_own()->is_max_w && x_own()->is_max_h), (long)ATOM(_NET_WM_STATE_MAXIMIZED_VERT), (long)ATOM(_NET_WM_STATE_MAXIMIZED_HORZ), 1, 0);
    if (what == DO_MINIMIZE) xl.XIconifyWindow(x.display, x_own()->window, x.screen);
    if (what == DO_WINDOW_MENU && x_supports(ATOM(_GTK_SHOW_WINDOW_MENU))) {
        xi.XIUngrabDevice(x.display, x_at.device, x.time);
        x_tell_root(ATOM(_GTK_SHOW_WINDOW_MENU), x_at.device, (long)x_at.root_x, (long)x_at.root_y, 0, 0);
        ds_do(x_left, NULL);
    }
}

/* ---- Menus. */
/* The part of the screens that has this pixel. */
static x_box x_screen_at(int px, int py) {
    x_id root;
    int a, b, n = 0;
    unsigned int w = 0, h = 0, border, depth;
    x_monitor* all = x_has.monitors ? xm.XRRGetMonitors(x.display, x.root, 1, &n) : NULL;
    x_box out = { 0, 0, 0, 0 };
    double best = INFINITY;
    for (int i = 0; i < n; i++) {
        double dx = fmax(fmax(all[i].x - px, px - (all[i].x + all[i].w - 1)), 0), dy = fmax(fmax(all[i].y - py, py - (all[i].y + all[i].h - 1)), 0);
        if (hypot(dx, dy) >= best) continue;
        best = hypot(dx, dy);
        out = (x_box){ (short)all[i].x, (short)all[i].y, (unsigned short)all[i].w, (unsigned short)all[i].h };
    }
    if (all) xm.XRRFreeMonitors(all);
    if (n > 0) return out;
    xl.XGetGeometry(x.display, x.root, &root, &a, &b, &w, &h, &border, &depth);
    return (x_box){ 0, 0, (unsigned short)w, (unsigned short)h };
}
static x_id x_new_window(x_id in, int px, int py, int w, int h, bool blends, bool is_free, long events) {
    x_look look = { .gravity = 1, .colors = x.colors[blends], .events = events, .is_free = is_free };
    return xl.XCreateWindow(x.display, in, px, py, (unsigned)w, (unsigned)h, 0, blends ? 32 : 24, 1, x.visuals[blends], 1 << 0 | 1 << 3 | 1 << 4 | 1 << 9 | 1 << 11 | 1 << 13, &look);
}
/* Pointers and fingers of this window are for us. */
static void x_hear(x_id w, x_hears* to) {
    static unsigned char mask[4];
    for (int i = XI_CHANGED; i <= XI_TOUCH_ENDS; i++) if (i == XI_CHANGED || (i >= XI_DOWN && i <= XI_LEAVE) || i >= XI_TOUCH) mask[i / 8] |= (unsigned char)(1 << i % 8);
    *to = (x_hears){ 1, sizeof mask, mask };
    if (w) xi.XISelectEvents(x.display, w, to, 1);
}
static bool x_pop(int level, double px, double py, double w, double h, bool is_beside) {
    const ds_level* l = &ds_levels[level];
    double s = x.scale;
    int left, top;
    if (level) { left = x_menus[level - 1].x; top = x_menus[level - 1].y; }
    else {
        x_id inner;
        xl.XTranslateCoordinates(x.display, x_own()->window, x.root, x_own()->margin, x_own()->margin + x_pixels_of(ds_own()->top.above, s), &left, &top, &inner);
    }
    /* The box that it belongs to, and where it goes if there is room. */
    int bx = left + x_pixels_of(px, s), by = top + x_pixels_of(py, s), bw = x_pixels_of(w, s), bh = x_pixels_of(h, s), mw = x_pixels_of(l->w, s), mh = x_pixels_of(l->h, s);
    x_box in = x_screen_at(bx + bw / 2, by + bh / 2);
    int right = in.x + in.w, bottom = in.y + in.h, mx = is_beside ? bx + bw : bx, my = is_beside ? by : by + bh;
    if (is_beside && mx + mw > right && bx - mw >= in.x) mx = bx - mw;
    if (!is_beside && h > 0 && my + mh > bottom && by - mh >= in.y) my = by - mh;
    if (mh > in.h) { mh = in.h; ds_fit_level(level, floor(mh / s)); mh = x_pixels_of(l->seen, s); }
    if (mx + mw > right) mx = right - mw;
    if (my + mh > bottom) my = bottom - mh;
    if (mx < in.x) mx = in.x;
    if (my < in.y) my = in.y;
    bool blends = x.has_compositor && x.visuals[1];
    ds_place_level(level, (mx - left) / s, (my - top) / s + (level ? 0 : ds_own()->top.above));
    ds_panel* p = &ds_own()->panels[PN_MENU + level];
    int edge = x_pixels_of(blends ? MENU_EDGE : 1, s), all_w = blends ? (int)llround(p->w * s) : mw + 2 * edge, all_h = blends ? (int)llround(p->h * s) : mh + 2 * edge;
    x_id window = x_new_window(x.root, mx - edge, my - edge, all_w, all_h, blends, true, 0);
    x_menus[level].window = window;
    x_menus[level].x = mx;
    x_menus[level].y = my;
    x_menus[level].w = mw;
    x_menus[level].h = mh;
    x_menus[level].edge = edge;
    x_menus[level].blends = blends;
    x_menus[level].is_shown = false;
    long kind = (long)(ds_menu_is_select ? ATOM(_NET_WM_WINDOW_TYPE_COMBO) : ds_bar_open >= 0 ? ATOM(_NET_WM_WINDOW_TYPE_DROPDOWN_MENU) : ATOM(_NET_WM_WINDOW_TYPE_POPUP_MENU)), edges[4] = { edge, edge, edge, edge }, owner = (long)x_own()->window;
    x_put_longs(x.display, window, ATOM(_NET_WM_WINDOW_TYPE), X_ATOM, &kind, 1);
    x_put_longs(x.display, window, ATOM(WM_TRANSIENT_FOR), X_WINDOW, &owner, 1);
    if (blends) x_put_longs(x.display, window, ATOM(_GTK_FRAME_EXTENTS), X_CARDINAL, edges, 4);
    x_box takes = { (short)edge, (short)edge, (unsigned short)mw, (unsigned short)mh };
    if (blends && x_has.shape) xm.XShapeCombineRectangles(x.display, window, 2, 0, 0, &takes, 1, 0, 0);
    x_hears hears;
    x_hear(window, &hears);
    xl.XDefineCursor(x.display, window, x_cursor_of(0));
    if (!level) {
        /* All that the user does is for the menu now, wherever the pointer is. If another program has it, the menu works without. */
        xi.XIGrabDevice(x.display, x_at.device, x_own()->window, x.time, 0, 1, 1, 1, &hears);
        xl.XGrabKeyboard(x.display, x_own()->window, 1, 1, 1, x.time);
    }
    xl.XSync(x.display, 0);
    p->is_shown = true;
    ds_draw_soon(PN_MENU + level);
    return true;
}
static void x_unpop(int level) {
    if (!x_menus[level].window) return;
    if (in_at.on == PN_MENU + level) { in_at.on = ON_NOTHING; in_at.down = 0; }
    xl.XDestroyWindow(x.display, x_menus[level].window);
    x_menus[level].window = 0;
    if (level) return;
    xi.XIUngrabDevice(x.display, x_at.device, x.time);
    xl.XUngrabKeyboard(x.display, x.time);
}

/* ---- Keys. The server has the map of the keyboard, and repeats keys itself. */
static void x_read_keys(void) {
    void* map = NULL;
    if (x_has.keymap) {
        int32_t device = xm.xkb_x11_get_core_keyboard_device_id(x.xcb);
        if (device >= 0) map = xm.xkb_x11_keymap_new_from_device(in_keys.context, x.xcb, device, 0);
    }
    if (!map) {
        /* Without that library: a map by the names of the one that the server was told to have. */
        x_id name;
        const char* names[5] = { NULL };
        size_t n = 0;
        xl.XInternAtoms(x.display, (char*[]){ (char*)(uintptr_t)"_XKB_RULES_NAMES" }, 1, 0, &name);
        char* all = x_get(x.root, name, X_STRING, &n);
        size_t at = 0;
        for (int i = 0; i < 5 && at < n; i++) { names[i] = all + at; at += strlen(all + at) + 1; }
        map = in_x.xkb_keymap_new_from_names(in_keys.context, names, 0);
        if (!map) map = in_x.xkb_keymap_new_from_names(in_keys.context, (const char*[5]){ NULL }, 0);
        if (all) xl.XFree(all);
    }
    in_take_map(map);
}

/* ---- Input methods: ibus, fcitx and others listen to X11 with a protocol of its own (XIM), and `XMODIFIERS` names the one
   that there is. Without it the library is never asked, and the signs that two keys make come from `input.c`. */
typedef struct { void* of; void* call; } x_callback;
typedef struct { unsigned short length; unsigned long* feedback; int is_wide; union { char* bytes; wchar_t* wide; } text; } x_marked_text;
typedef struct { int caret, first, length; x_marked_text* text; } x_marked;
static struct {
    void* method;
    unsigned long style;                        /* how it shows what is not yet a text */
    void* letters;                              /* with which it does so, if it needs some */
    bool has_place, is_waiting;                 /* it wants to know where the caret is; it is not there yet */
    kw_win* of;                                 /* the window that it writes in */
    wchar_t* marked;                            /* what it shows in the text, of which it says only what is new */
    size_t length, room;
} x_text = { .of = &kw_first };
/* For each window it has a context. */
static bool x_has_method(void) { return x_own()->context != NULL; }
static void x_mark(void) {
    char* s = malloc(x_text.length * 4 + 1), *to = s;
    if (!s) abort();
    for (size_t i = 0; i < x_text.length; i++) {
        uint32_t c = (uint32_t)x_text.marked[i];
        if (c < 0x80) *to++ = (char)c;
        else if (c < 0x800) { *to++ = (char)(0xC0 | c >> 6); *to++ = (char)(0x80 | (c & 63)); }
        else if (c < 0x10000) { *to++ = (char)(0xE0 | c >> 12); *to++ = (char)(0x80 | (c >> 6 & 63)); *to++ = (char)(0x80 | (c & 63)); }
        else { *to++ = (char)(0xF0 | (c >> 18 & 7)); *to++ = (char)(0x80 | (c >> 12 & 63)); *to++ = (char)(0x80 | (c >> 6 & 63)); *to++ = (char)(0x80 | (c & 63)); }
    }
    *to = 0;
    in_marks(s);
}
/* The input method says it with a message that is for no window, but for a context. */
static void x_choose_context(void* ic) {
    for (size_t i = 0; i < ds_all_count; i++) if (ds_all[i]->x && ds_all[i]->x->context == ic) kw_on = ds_all[i]->of;
}
static void x_mark_none(void) { x_text.length = 0; in_marks(NULL); }
static int x_mark_begins(void* ic, void* of, void* data) { (void)ic; (void)of; (void)data; x_text.length = 0; return -1; }
static void x_mark_ends(void* ic, void* of, void* data) {
    (void)of; (void)data;
    kw_win* was = kw_on;
    x_choose_context(ic);
    x_mark_none();
    kw_on = was;
}
static void x_mark_draws(void* ic, void* of, x_marked* m) {
    (void)of;
    size_t n = m->text ? m->text->length : 0, first = m->first > 0 ? (size_t)m->first : 0;
    /* Without letters only the look of some is new. */
    if (m->text && !m->text->text.bytes && n) return;
    first = first < x_text.length ? first : x_text.length;
    size_t old = m->length > 0 ? (size_t)m->length : 0;
    if (old > x_text.length - first) old = x_text.length - first;
    size_t all = x_text.length - old + n;
    if (all > x_text.room) {
        x_text.room = all * 2;
        x_text.marked = realloc(x_text.marked, x_text.room * sizeof *x_text.marked);
        if (!x_text.marked) abort();
    }
    if (x_text.marked) memmove(x_text.marked + first + n, x_text.marked + first + old, (x_text.length - first - old) * sizeof *x_text.marked);
    if (n && m->text->is_wide) memcpy(x_text.marked + first, m->text->text.wide, n * sizeof *x_text.marked);
    else if (n) {
        const char* s = m->text->text.bytes;
        mbstate_t state = { 0 };
        for (size_t i = 0; i < n; i++) {
            size_t k = mbrtowc(&x_text.marked[first + i], s, 8, &state);
            if (k == 0 || k > 8) { x_text.marked[first + i] = 0xFFFD; memset(&state, 0, sizeof state); if (*s) s++; } else s += k;
        }
    }
    x_text.length = all;
    kw_win* was = kw_on;
    x_choose_context(ic);
    x_mark();
    kw_on = was;
}
static void x_mark_caret(void* ic, void* of, void* data) { (void)ic; (void)of; (void)data; }
static void x_find_method(void* d, void* of, void* data);
static void x_open_context(void);
enum { IM_CALLS = 2 | 0x400, IM_PLACE = 4 | 0x400, IM_NOTHING = 8 | 0x400 };
static void x_method_gone(void* im, void* of, void* data) {
    (void)im; (void)of; (void)data;
    x_text.method = NULL;
    for (size_t i = 0; i < ds_all_count; i++) if (ds_all[i]->x) { ds_all[i]->x->context = NULL; ds_all[i]->x->is_on = false; }
    kw_on = x_text.of;
    x_mark_none();
    x_text.is_waiting = true;
    xl.XRegisterIMInstantiateCallback(x.display, NULL, NULL, NULL, x_find_method, NULL);
}
static void x_find_method(void* d, void* of, void* data) {
    (void)d; (void)of; (void)data;
    struct { unsigned short count; unsigned long* all; }* styles = NULL;
    static x_callback gone;
    if (x_text.method) return;
    x_text.method = xl.XOpenIM(x.display, NULL, NULL, NULL);
    if (!x_text.method) {
        if (!x_text.is_waiting) xl.XRegisterIMInstantiateCallback(x.display, NULL, NULL, NULL, x_find_method, NULL);
        x_text.is_waiting = true;
        return;
    }
    if (x_text.is_waiting) xl.XUnregisterIMInstantiateCallback(x.display, NULL, NULL, NULL, x_find_method, NULL);
    x_text.is_waiting = false;
    *(void (**)(void*, void*, void*))(void*)&gone.call = x_method_gone;
    xl.XSetIMValues(x_text.method, "destroyCallback", &gone, NONE);
    xl.XGetIMValues(x_text.method, "queryInputStyle", &styles, NONE);
    /* It says what is not yet a text and we show it, or it has a window for that beside the caret, or somewhere. */
    unsigned long style = 0;
    for (int i = 0; styles && i < styles->count; i++) {
        unsigned long s = styles->all[i];
        if (s == IM_CALLS || (s == IM_PLACE && style != IM_CALLS) || (s == IM_NOTHING && !style)) style = s;
    }
    if (styles) xl.XFree(styles);
    if (style == IM_PLACE && !x_text.letters) {
        /* The letters are those of the input method, but it cannot be asked for a place without some. */
        char** missing = NULL;
        int n = 0;
        x_text.letters = xl.XCreateFontSet(x.display, "-*-fixed-medium-r-normal-*-*-120-*-*-*-*-*-*,-*-*-medium-r-normal-*-*-120-*-*-*-*-*-*,*", &missing, &n, NULL);
        if (missing) xl.XFreeStringList(missing);
        if (!x_text.letters) style = IM_NOTHING;
    }
    x_text.style = style;
    x_text.has_place = style == IM_CALLS || style == IM_PLACE;
    kw_win* was = kw_on;
    for (size_t i = 0; i < ds_all_count; i++) if (ds_all[i]->x) { kw_on = ds_all[i]->of; x_open_context(); }
    kw_on = was;
}
/* The window can be written in with it, if there is one. */
static void x_open_context(void) {
    x_window* w = x_own();
    static x_callback calls[4];
    static short place[2];
    void* how = NULL;
    if (!x_text.method || !x_text.style || w->context) return;
    if (x_text.style == IM_CALLS) {
        *(int (**)(void*, void*, void*))(void*)&calls[0].call = x_mark_begins;
        *(void (**)(void*, void*, void*))(void*)&calls[1].call = x_mark_ends;
        *(void (**)(void*, void*, x_marked*))(void*)&calls[2].call = x_mark_draws;
        *(void (**)(void*, void*, void*))(void*)&calls[3].call = x_mark_caret;
        how = xl.XVaCreateNestedList(0, "preeditStartCallback", &calls[0], "preeditDoneCallback", &calls[1], "preeditDrawCallback", &calls[2], "preeditCaretCallback", &calls[3], "spotLocation", place, NONE);
    } else if (x_text.style == IM_PLACE) how = xl.XVaCreateNestedList(0, "spotLocation", place, "fontSet", x_text.letters, NONE);
    w->context = how ? xl.XCreateIC(x_text.method, "inputStyle", x_text.style, "clientWindow", w->window, "focusWindow", w->window, "preeditAttributes", how, NONE)
                     : xl.XCreateIC(x_text.method, "inputStyle", x_text.style, "clientWindow", w->window, "focusWindow", w->window, NONE);
    if (how) xl.XFree(how);
    w->px = w->py = -1;
}
static void x_open_method(void) {
    const char* names = getenv("XMODIFIERS"), *at = names ? strstr(names, "@im=") : NULL;
    if (!at || !at[4] || !strncmp(at + 4, "none", 4) || !strncmp(at + 4, "local", 5)) return;
    /* What it writes comes as the locale has it. The thread of the program waits until the window is there. */
    if (!setlocale(LC_CTYPE, "") || strcmp(nl_langinfo(CODESET), "UTF-8")) setlocale(LC_CTYPE, "C.UTF-8");
    if (xl.XSetLocaleModifiers("")) x_find_method(NULL, NULL, NULL);
}
/* After each frame, if there is an input method: it has the keys while a text has the focus, and knows where the caret is. */
static void x_mind_caret(void* of) {
    (void)of;
    if (!x_own()->context) return;
    pthread_mutex_lock(&ds_lock);
    pthread_mutex_lock(&kw_lock);
    bool is_typing = kw_on->can_do & 8;
    double px = ds_own()->caret.x, py = ds_own()->caret.y + ds_own()->caret.h;
    pthread_mutex_unlock(&kw_lock);
    is_typing &= ds_own()->top.is_active && !ds_level_count && !ds_own()->asked;
    short to[2] = { (short)(x_own()->margin + lround(px * x.scale)), (short)(x_own()->margin + lround((py + ds_own()->top.above) * x.scale)) };
    pthread_mutex_unlock(&ds_lock);
    if (is_typing != x_own()->is_on) {
        x_own()->is_on = is_typing;
        if (is_typing) { x_text.of = kw_on; xl.XSetICFocus(x_own()->context); }
        else {
            char* left = xl.Xutf8ResetIC(x_own()->context);
            if (left) xl.XFree(left);
            xl.XUnsetICFocus(x_own()->context);
            x_mark_none();
        }
    }
    if (!is_typing || !x_text.has_place || (to[0] == x_own()->px && to[1] == x_own()->py)) return;
    x_own()->px = to[0];
    x_own()->py = to[1];
    void* place = xl.XVaCreateNestedList(0, "spotLocation", to, NONE);
    xl.XSetICValues(x_own()->context, "preeditAttributes", place, NONE);
    xl.XFree(place);
}
static void x_key(x_event* e) {
    const x_key_event* k = &e->key;
    if (!in_keys.state) return;
    if (e->type == X_KEY_DOWN) x.time = k->time;
    if (x_own()->context && !k->key) {
        /* No key at all, but what the input method has written. */
        char some[256], *s = some;
        int status = 0, n = xl.Xutf8LookupString(x_own()->context, e, some, sizeof some - 1, NULL, &status);
        if (status == -1) {
            s = malloc((size_t)n + 1);
            if (!s) abort();
            n = xl.Xutf8LookupString(x_own()->context, e, s, n, NULL, &status);
        }
        s[n > 0 ? n : 0] = 0;
        in_writes(strdup(s));
        if (s != some) free(s);
        return;
    }
    in_x.xkb_state_update_mask(in_keys.state, k->state & 255, 0, 0, 0, 0, k->state >> 13 & 3);
    in_key(k->key, e->type == X_KEY_DOWN);
}

/* ---- The clipboard (CLIPBOARD, 0) and what is selected with the mouse (PRIMARY, 1). All requests are made by the main thread. */
enum { X_CHUNK = 240000 };                      /* what is longer goes in pieces: a request has 262144 bytes */
typedef struct { int uses; size_t n; char text[]; } x_copied;    /* `uses` with `ds_lock` */
static struct { x_copied* own; x_id since; bool has_text; } x_boards[2];                /* `own` and `has_text` with `ds_lock` */
static pthread_cond_t x_board_says = PTHREAD_COND_INITIALIZER;
static x_id x_board_of(bool is_primary) { return is_primary ? 1 : ATOM(CLIPBOARD); }
static void x_drop_copied(x_copied* c) { if (c && !--c->uses) free(c); }
static x_copied* x_own_text(int k) {
    pthread_mutex_lock(&ds_lock);
    x_copied* c = x_boards[k].own;
    if (c) c->uses++;
    pthread_mutex_unlock(&ds_lock);
    return c;
}
static void x_let_go(x_copied* c) {
    pthread_mutex_lock(&ds_lock);
    x_drop_copied(c);
    pthread_mutex_unlock(&ds_lock);
}
static void x_own_board(void* of) {
    int k = of != NULL;
    x_id board = x_board_of(k);
    xl.XSetSelectionOwner(x.display, board, x.board, x.time);
    x_boards[k].since = x.time;
    if (xl.XGetSelectionOwner(x.display, board) == x.board) return;
    pthread_mutex_lock(&ds_lock);
    x_drop_copied(x_boards[k].own);
    x_boards[k].own = NULL;
    pthread_mutex_unlock(&ds_lock);
}
static void x_save(void);
static void x_copy(const char* p, size_t n, bool is_primary) {
    static bool will_save;
    x_copied* c = malloc(sizeof *c + n);
    if (!c) abort();
    c->uses = 1;
    c->n = n;
    memcpy(c->text, p, n);
    pthread_mutex_lock(&ds_lock);
    x_drop_copied(x_boards[is_primary].own);
    x_boards[is_primary].own = c;
    bool is_first = !is_primary && !will_save;
    will_save |= is_first;
    pthread_mutex_unlock(&ds_lock);
    ds_do(x_own_board, is_primary ? &x_boards[1] : NULL);
    if (is_first) atexit(x_save);
}
static bool x_has_text(void) { return x_boards[0].own || x_boards[0].has_text; }

/* What others get of it. A long text goes piece by piece, each when they have taken the last one. */
typedef struct { x_id window, property, type; x_copied* what; size_t at; double last; } x_sending;
static x_sending* x_sends;
static size_t x_send_count, x_send_room;
static void x_send_ends(size_t i) {
    x_sending s = x_sends[i];
    x_sends[i] = x_sends[--x_send_count];
    bool is_last = true;
    for (size_t k = 0; k < x_send_count; k++) is_last &= x_sends[k].window != s.window;
    if (is_last) xl.XSelectInput(x.display, s.window, 0);
    x_let_go(s.what);
}
/* Who does not take the next piece for ten seconds gets none any more. */
static void x_mind_sends(void* of) {
    (void)of;
    double now = kw_real_clock();
    for (size_t i = x_send_count; i-- > 0;) if (now - x_sends[i].last > 10) x_send_ends(i);
    if (x_send_count) ds_after(5, x_mind_sends, NULL);
}
static void x_send_next(x_id window, x_id property) {
    for (size_t i = 0; i < x_send_count; i++) {
        x_sending* s = &x_sends[i];
        if (s->window != window || s->property != property) continue;
        size_t n = s->what->n - s->at;
        if (n > X_CHUNK) n = X_CHUNK;
        xl.XChangeProperty(x.display, window, property, s->type, 8, 0, s->what->text + s->at, (int)n);
        s->at += n;
        s->last = kw_real_clock();
        /* One with nothing in it says that this was all. */
        if (!n) x_send_ends(i);
        return;
    }
}
/* As Latin letters of one byte, which very old programs want. */
static x_copied* x_latin(const x_copied* c) {
    x_copied* out = malloc(sizeof *out + c->n);
    if (!out) abort();
    out->uses = 1;
    out->n = 0;
    for (size_t i = 0; i < c->n;) {
        unsigned char a = (unsigned char)c->text[i++];
        if (a >= 0x80 && i < c->n && (a == 0xC2 || a == 0xC3)) a = (unsigned char)(a << 6 | (c->text[i++] & 63));
        else if (a >= 0x80) { a = '?'; while (i < c->n && (c->text[i] & 0xC0) == 0x80) i++; }
        out->text[out->n++] = (char)a;
    }
    return out;
}
/* Puts it into the property of the other window. False if it cannot be had like that. */
static bool x_give(int k, x_id window, x_id target, x_id property) {
    x_copied* c = x_own_text(k);
    if (!c) return false;
    const x_id texts[] = { ATOM(UTF8_STRING), x_atoms[A_UTF8], x_atoms[A_PLAIN], ATOM(TEXT), X_STRING };
    bool is_text = false;
    for (int i = 0; i < 5; i++) is_text |= target == texts[i];
    if (target == ATOM(TARGETS)) {
        long all[8] = { (long)ATOM(TARGETS), (long)ATOM(TIMESTAMP), (long)ATOM(MULTIPLE) };
        for (int i = 0; i < 5; i++) all[3 + i] = (long)texts[i];
        x_put_longs(x.display, window, property, X_ATOM, all, 8);
    } else if (target == ATOM(TIMESTAMP)) {
        long since = (long)x_boards[k].since;
        x_put_longs(x.display, window, property, 19, &since, 1);
    } else if (is_text) {
        x_id type = target == ATOM(TEXT) ? ATOM(UTF8_STRING) : target;
        if (target == X_STRING) { x_copied* latin = x_latin(c); x_let_go(c); c = latin; }
        if (c->n <= X_CHUNK) xl.XChangeProperty(x.display, window, property, type, 8, 0, c->text, (int)c->n);
        else {
            long size = c->n < INT_MAX ? (long)c->n : INT_MAX;
            xl.XSelectInput(x.display, window, ON_PROPERTY);
            x_sends = kw_grown(x_sends, x_send_count, &x_send_room, sizeof *x_sends);
            x_sends[x_send_count++] = (x_sending){ window, property, type, c, 0, kw_real_clock() };
            x_put_longs(x.display, window, property, ATOM(INCR), &size, 1);
            ds_after(5, x_mind_sends, NULL);
            return true;
        }
    } else property = 0;
    x_let_go(c);
    return property != 0;
}
static void x_asked(const x_request* r) {
    int k = r->board == 1;
    x_id property = r->property ? r->property : r->target;
    bool is_done = false;
    if (r->board == 1 || r->board == ATOM(CLIPBOARD)) {
        size_t n = 0;
        long* pairs = r->target == ATOM(MULTIPLE) ? x_get(r->asker, property, ATOM(ATOM_PAIR), &n) : NULL;
        for (size_t i = 0; i + 1 < n; i += 2) if (!pairs[i + 1] || !x_give(k, r->asker, (x_id)pairs[i], (x_id)pairs[i + 1])) pairs[i + 1] = 0;
        if (pairs) { x_put_longs(x.display, r->asker, property, ATOM(ATOM_PAIR), pairs, (int)n); xl.XFree(pairs); is_done = true; }
        else is_done = x_give(k, r->asker, r->target, property);
    }
    x_event a = { .answer = { .type = X_ANSWER, .asker = r->asker, .board = r->board, .target = r->target, .property = is_done ? property : 0, .time = r->time } };
    xl.XSendEvent(x.display, r->asker, 0, 0, &a);
}

/* What we get of others. The thread of the program waits for it, and what comes after it has stopped to wait has another number. */
static struct {
    int number, kind;                           /* `kind` is which of the names below it was asked for */
    bool is_primary, is_done, comes_in_pieces;
    double last;                                /* when something came */
    char* text;
    size_t n, room;
} x_paste_is;
static x_id x_paste_property(void) { return x_atoms[ASAANRU_PASTE_0 + x_paste_is.number % 4]; }
static void x_pasted(void) { x_paste_is.is_done = true; pthread_cond_broadcast(&x_board_says); }
static void x_ask_board(void) {
    const x_id kinds[] = { ATOM(UTF8_STRING), x_atoms[A_UTF8], X_STRING };
    xl.XDeleteProperty(x.display, x.board, x_paste_property());
    xl.XConvertSelection(x.display, x_board_of(x_paste_is.is_primary), kinds[x_paste_is.kind], x_paste_property(), x.board, x.time);
}
static void x_paste_now(void* of) {
    pthread_mutex_lock(&ds_lock);
    if ((int)(intptr_t)of == x_paste_is.number && !x_paste_is.is_done) {
        if (xl.XGetSelectionOwner(x.display, x_board_of(x_paste_is.is_primary))) x_ask_board(); else x_pasted();
    }
    pthread_mutex_unlock(&ds_lock);
}
/* Takes what is in the property. With `ds_lock`. */
static void x_take_piece(bool is_first) {
    x_id type = 0;
    int format = 0;
    unsigned long n = 0, left = 0;
    unsigned char* data = NULL;
    x_paste_is.last = kw_real_clock();
    if (xl.XGetWindowProperty(x.display, x.board, x_paste_property(), 0, LONG_MAX / 4, 1, 0, &type, &format, &n, &left, &data)) { x_pasted(); return; }
    if (is_first && type == ATOM(INCR)) x_paste_is.comes_in_pieces = true;
    else if (format == 8 && n) {
        size_t most = type == X_STRING ? 2 * n : n;
        if (x_paste_is.n + most + 1 > x_paste_is.room) {
            x_paste_is.room = (x_paste_is.n + most + 1) * 2;
            x_paste_is.text = realloc(x_paste_is.text, x_paste_is.room);
            if (!x_paste_is.text) abort();
        }
        char* to = x_paste_is.text + x_paste_is.n;
        if (type != X_STRING) { memcpy(to, data, n); to += n; }
        else for (size_t i = 0; i < n; i++) { if (data[i] >= 0x80) { *to++ = (char)(0xC0 | data[i] >> 6); *to++ = (char)(0x80 | (data[i] & 63)); } else *to++ = (char)data[i]; }
        *to = 0;
        x_paste_is.n = (size_t)(to - x_paste_is.text);
        if (!x_paste_is.comes_in_pieces) x_pasted();
    } else x_pasted();
    if (data) xl.XFree(data);
}
static bool x_is_saved;                         /* the manager of the clipboard has it */
static void x_drag_answered(const x_answer* a), x_drag_piece(bool is_first), x_takes(void);
static void x_answered(const x_answer* a) {
    if (a->board == ATOM(XdndSelection)) { x_drag_answered(a); return; }
    pthread_mutex_lock(&ds_lock);
    if (a->board == ATOM(CLIPBOARD_MANAGER)) { x_is_saved = true; pthread_cond_broadcast(&x_board_says); }
    else if (a->board == ATOM(CLIPBOARD) && a->target == ATOM(TARGETS)) {
        /* Whether there is a text, for the menus. */
        size_t n = 0;
        x_id* all = a->property ? x_get(x.board, ATOM(SAANRU_KINDS), X_ATOM, &n) : NULL;
        x_boards[0].has_text = false;
        for (size_t i = 0; i < n; i++) x_boards[0].has_text |= all[i] == ATOM(UTF8_STRING) || all[i] == x_atoms[A_UTF8] || all[i] == X_STRING;
        if (all) xl.XFree(all);
    } else if (!x_paste_is.is_done && (!a->property || a->property == x_paste_property())) {
        if (a->property) x_take_piece(true);
        else if (++x_paste_is.kind < 3) x_ask_board();
        else x_pasted();
    }
    pthread_mutex_unlock(&ds_lock);
}
/* Another program that does not say anything for two seconds is not waited for any longer. */
static char* x_paste(bool is_primary) {
    static pthread_mutex_t one = PTHREAD_MUTEX_INITIALIZER;
    pthread_mutex_lock(&one);
    pthread_mutex_lock(&ds_lock);
    x_copied* own = x_boards[is_primary].own;
    char* text = own ? strndup(own->text, own->n) : NULL;
    if (!own) {
        x_paste_is.number++;
        x_paste_is.kind = 0;
        x_paste_is.is_primary = is_primary;
        x_paste_is.is_done = x_paste_is.comes_in_pieces = false;
        x_paste_is.n = x_paste_is.room = 0;
        x_paste_is.text = NULL;
        x_paste_is.last = kw_real_clock();
        ds_do(x_paste_now, (void*)(intptr_t)x_paste_is.number);
        while (!x_paste_is.is_done && kw_real_clock() - x_paste_is.last < 2) {
            struct timespec until = kw_until(0.5);
            pthread_cond_timedwait(&x_board_says, &ds_lock, &until);
        }
        x_paste_is.is_done = true;
        text = x_paste_is.text;
        x_paste_is.text = NULL;
    }
    pthread_mutex_unlock(&ds_lock);
    pthread_mutex_unlock(&one);
    return text;
}
/* Another program has the clipboard now. */
static void x_look_at_board(void) {
    if (xl.XGetSelectionOwner(x.display, ATOM(CLIPBOARD)) == x.board) return;
    pthread_mutex_lock(&ds_lock);
    x_boards[0].has_text = !x_has.fixes;
    pthread_mutex_unlock(&ds_lock);
    if (x_has.fixes) xl.XConvertSelection(x.display, ATOM(CLIPBOARD), ATOM(TARGETS), ATOM(SAANRU_KINDS), x.board, x.time);
}
/* The program ends, and with it what it has copied, unless somebody keeps that. */
static void x_hand_over(void* of) {
    (void)of;
    bool can = xl.XGetSelectionOwner(x.display, ATOM(CLIPBOARD)) == x.board && xl.XGetSelectionOwner(x.display, ATOM(CLIPBOARD_MANAGER));
    if (can) {
        long kinds[2] = { (long)ATOM(UTF8_STRING), (long)x_atoms[A_UTF8] };
        x_put_longs(x.display, x.board, ATOM(SAANRU_SAVED), X_ATOM, kinds, 2);
        xl.XConvertSelection(x.display, ATOM(CLIPBOARD_MANAGER), ATOM(SAVE_TARGETS), ATOM(SAANRU_SAVED), x.board, x.time);
        return;
    }
    pthread_mutex_lock(&ds_lock);
    x_is_saved = true;
    pthread_cond_broadcast(&x_board_says);
    pthread_mutex_unlock(&ds_lock);
}
static pthread_t x_main_thread;
static void x_save(void) {
    /* The main thread cannot wait for itself. It ends the program only with an error. */
    if (pthread_equal(pthread_self(), x_main_thread)) return;
    pthread_mutex_lock(&ds_lock);
    if (x_boards[0].own) {
        ds_do(x_hand_over, NULL);
        double until = kw_real_clock() + 2;
        while (!x_is_saved && kw_real_clock() < until) {
            struct timespec soon = kw_until(0.1);
            pthread_cond_timedwait(&x_board_says, &ds_lock, &soon);
        }
    }
    pthread_mutex_unlock(&ds_lock);
}

/* ---- What the server says. */
static void x_read_state(void) {
    size_t n = 0;
    x_id* all = x_get(x_own()->window, ATOM(_NET_WM_STATE), X_ATOM, &n);
    pthread_mutex_lock(&ds_lock);
    bool was = x_is_unseen();
    x_own()->is_max_w = x_own()->is_max_h = x_own()->is_full = x_own()->is_low = false;
    for (size_t i = 0; i < n; i++) {
        if (all[i] == ATOM(_NET_WM_STATE_MAXIMIZED_HORZ)) x_own()->is_max_w = true;
        if (all[i] == ATOM(_NET_WM_STATE_MAXIMIZED_VERT)) x_own()->is_max_h = true;
        if (all[i] == ATOM(_NET_WM_STATE_FULLSCREEN)) x_own()->is_full = true;
        if (all[i] == ATOM(_NET_WM_STATE_HIDDEN)) x_own()->is_low = true;
    }
    if (all) xl.XFree(all);
    long* tiled = x_get(x_own()->window, ATOM(_GTK_EDGE_CONSTRAINTS), X_CARDINAL, &n);
    x_own()->is_tiled = tiled && tiled[0] & (1 | 4 | 16 | 64);
    if (tiled) xl.XFree(tiled);
    x_look_seen(was);
    x_changed();
    pthread_mutex_unlock(&ds_lock);
}
static void x_read_compositor(void) {
    size_t n = 0;
    pthread_mutex_lock(&ds_lock);
    x.has_compositor = xl.XGetSelectionOwner(x.display, x_atoms[A_COMPOSITOR]) != 0;
    /* Only the one of KDE blurs what is behind a window, and says so. */
    x_id type = 0;
    int format;
    unsigned long left;
    unsigned char* data = NULL;
    xl.XGetWindowProperty(x.display, x.root, ATOM(_KDE_NET_WM_BLUR_BEHIND_REGION), 0, 0, 0, 0, &type, &format, &n, &left, &data);
    if (data) xl.XFree(data);
    ds_has_blur = x.has_compositor && type != 0;
    pthread_mutex_unlock(&ds_lock);
}
static void x_look_again(void) {
    x_read_look();
    pthread_mutex_lock(&ds_lock);
    for (size_t i = 0; i < ds_all_count; i++) { kw_on = ds_all[i]->of; x_changed(); }
    kw_on = &kw_first;
    pthread_mutex_unlock(&ds_lock);
    ds_new_look(NULL);
}
static void x_property(const x_property_event* e) {
    if (x_choose(e->window)) { if (e->name == ATOM(_NET_WM_STATE) || e->name == ATOM(_GTK_EDGE_CONSTRAINTS)) x_read_state(); }
    else if (e->window == x.root) {
        if (e->name == ATOM(RESOURCE_MANAGER)) x_look_again();
        if (e->name == ATOM(_NET_SUPPORTED) || e->name == ATOM(_KDE_NET_WM_BLUR_BEHIND_REGION)) { x_read_supported(); x_read_compositor(); x_look_again(); }
    } else if (e->window == x.manager) { if (e->name == ATOM(_XSETTINGS_SETTINGS)) x_look_again(); }
    else if (e->window == x.board && e->name == ATOM(SAANRU_DROP)) { if (e->state == 0) x_drag_piece(false); }
    else if (e->window == x.board) {
        pthread_mutex_lock(&ds_lock);
        if (e->state == 0 && x_paste_is.comes_in_pieces && !x_paste_is.is_done && e->name == x_paste_property()) x_take_piece(false);
        pthread_mutex_unlock(&ds_lock);
    } else if (e->state == 1) x_send_next(e->window, e->name);
}
static void x_focused(const x_focus_event* e) {
    /* A grab takes the keys only for a moment, and what is with the pointer is not about them. */
    if (e->mode == 1 || e->mode == 2 || e->detail >= 5) return;
    bool is_active = e->type == X_FOCUS_IN;
    x_own()->had_focus |= is_active;
    pthread_mutex_lock(&ds_lock);
    bool is_new = ds_own()->top.is_active != is_active;
    ds_own()->top.is_active = is_active;
    if (is_new) { ds_own()->panels[PN_TOP].is_new = ds_own()->panels[PN_SHADOW].is_new = true; ds_changed(); }
    if (!is_active && ds_level_count && ds_menu_of == kw_on) ds_close_menu();
    pthread_mutex_unlock(&ds_lock);
    in_alt_alone = false;
    if (!is_new) return;
    if (!ds_is_play) ds_push((kw_event){ .kind = EV_FOCUS, .key = is_active });
    if (x_own()->context) x_mind_caret(NULL);
}
/* It was shown a while ago, and the desktop has not given it the keys. */
static void x_mind_focus(void* of) {
    (void)of;
    if (!x_own()->had_focus) x_focused(&(x_focus_event){ .type = X_FOCUS_OUT });
}
static bool x_drag_said(const x_message* m);    /* carry.c, as the other two */
static void x_said(const x_message* m) {
    if (x_drag_said(m)) return;
    if (m->kind == ATOM(MANAGER) && m->window == x.root) {
        if ((x_id)m->data.l[1] == x_atoms[A_SETTINGS] || (x_id)m->data.l[1] == x_atoms[A_COMPOSITOR]) { x_read_compositor(); x_look_again(); }
        return;
    }
    if (m->kind != ATOM(WM_PROTOCOLS) || m->format != 32) return;
    x_id what = (x_id)m->data.l[0];
    if (!x_choose(m->window)) return;
    if (what == ATOM(WM_DELETE_WINDOW) && kw_on->how.can_close) ds_push((kw_event){ .kind = EV_CLOSE });
    if (what == ATOM(_NET_WM_PING)) {
        x_event back = { .message = *m };
        back.message.window = x.root;
        xl.XSendEvent(x.display, x.root, 0, ON_CHILDREN, &back);
    }
    if (what == ATOM(_NET_WM_SYNC_REQUEST) && x_own()->counter) {
        pthread_mutex_lock(&ds_lock);
        x_own()->sync = (x_number){ (int)m->data.l[3], (unsigned int)m->data.l[2] };
        x_own()->has_sync = true;
        pthread_mutex_unlock(&ds_lock);
    }
}
static void x_event_is(x_event* e) {
    kw_on = &kw_first;
    /* A key is for the input method only while a text has it, which a menu or a question can have changed since the last frame. */
    bool is_key = e->type == X_KEY_DOWN || e->type == X_KEY_UP;
    if (is_key && !x_choose(e->any.window)) return;
    if (is_key && x_own()->is_on) x_mind_caret(NULL);
    if ((is_key ? x_own()->is_on : x_text.method || x_text.is_waiting) && xl.XFilterEvent(e, 0)) return;
    switch (e->type) {
    case X_KEY_DOWN: case X_KEY_UP: x_key(e); return;
    case X_COOKIE:
        if (e->cookie.extension == x_has.input && xl.XGetEventData(x.display, &e->cookie)) { x_pointer(&e->cookie); xl.XFreeEventData(x.display, &e->cookie); }
        return;
    case X_SIZED:
        if (e->size.window != e->size.event || !x_choose(e->size.window) || e->size.window != x_own()->window) return;
        /* Of many only the last one counts. If the desktop waits for an answer to this one, there are no others. */
        while (!x_own()->has_sync && xl.XCheckTypedWindowEvent(x.display, x_own()->window, X_SIZED, e)) {}
        x_sized(&e->size);
        return;
    case X_EXPOSE: if (x_choose(e->any.window)) ds_again(); return;
    case X_VISIBLE: case X_MAPPED: case X_UNMAPPED:
        if (!x_choose(e->any.window) || e->any.window != x_own()->window) return;
        pthread_mutex_lock(&ds_lock);
        bool was = x_is_unseen();
        /* With a compositor a window that is behind others can still be seen, for example as a small picture of it. */
        if (e->type == X_VISIBLE) x_own()->is_covered = e->visible.state == 2 && !x.has_compositor; else x_own()->is_unmapped = e->type == X_UNMAPPED;
        x_look_seen(was);
        pthread_mutex_unlock(&ds_lock);
        if (e->type == X_MAPPED && !x_own()->had_focus) ds_after(0.5, x_mind_focus, NULL);
        return;
    case X_FOCUS_IN: case X_FOCUS_OUT: if (x_choose(e->any.window)) x_focused(&e->focus); return;
    case X_PROPERTY: x_property(&e->property); return;
    case X_MESSAGE: x_said(&e->message); return;
    case X_REQUEST: x_asked(&e->request); return;
    case X_ANSWER: x_answered(&e->answer); return;
    case X_BOARD_GONE: {
        int k = e->gone.board == 1;
        pthread_mutex_lock(&ds_lock);
        x_drop_copied(x_boards[k].own);
        x_boards[k].own = NULL;
        pthread_mutex_unlock(&ds_lock);
        if (!k) x_look_at_board();
        return;
    }
    case X_MAPPING: xl.XRefreshKeyboardMapping(e); return;
    case X_GONE:
        if (e->any.window == x.manager) x_look_again();
        /* Another program has taken it away. */
        else if (x_choose(e->any.window)) ds_push((kw_event){ .kind = EV_CLOSE });
        return;
    }
    if (x_has.keyboard_event && e->type == x_has.keyboard_event) { if (e->keyboard.kind <= 1) x_read_keys(); return; }
    if (x_has.fixes && e->type == x_has.fixes_event) { if (e->owner.board == ATOM(CLIPBOARD)) x_look_at_board(); else { x_read_compositor(); x_look_again(); } }
}
/* Whether the screen has a frame of the window now, which has a queue of its own. */
static bool x_is_there(void) {
    bool has = false, shows = false;
    for (uint8_t* e; x_own()->presents && (e = xm.xcb_poll_for_special_event(x.xcb, x_own()->presents));) {
        uint16_t kind;
        memcpy(&kind, e + 8, 2);
        /* It is about a picture, and that was not left out for the next one. */
        has = true;
        shows |= kind == 1 && e[10] == 0 && e[11] != 2;
        free(e);
    }
    if (!shows) return has;
    pthread_mutex_lock(&ds_lock);
    x_own()->was_told = true;
    pthread_mutex_unlock(&ds_lock);
    x_on_screen(NULL);
    return true;
}
/* The driver has another way to the screen than the one that is told, if nothing came of a frame that somebody could see. */
static void x_mind_told(void) {
    pthread_mutex_lock(&ds_lock);
    bool is_new = x_own()->is_told ? !x_own()->was_told && ds_own()->screen.ahead && ds_own()->screen.is_hidden && !x_is_unseen() : x_own()->was_told;
    x_own()->is_told ^= is_new;
    pthread_mutex_unlock(&ds_lock);
    if (is_new) x_on_screen(NULL);
}
static int x_file(void) { return xl.XConnectionNumber(x.display); }
static short x_before_poll(void) {
    bool has_more;
    do {
        while (xl.XPending(x.display)) {
            x_event e;
            xl.XNextEvent(x.display, &e);
            x_event_is(&e);
        }
        has_more = false;
        for (size_t i = 0; i < ds_all_count; i++) { kw_on = ds_all[i]->of; has_more |= x_is_there(); }
    } while (has_more);
    for (size_t i = 0; i < ds_all_count; i++) { kw_on = ds_all[i]->of; x_mind_told(); }
    kw_on = &kw_first;
    xl.XFlush(x.display);
    return POLLIN;
}

/* ---- Beginning. */
static bool x_connect(void) {
#define DS_INTO xl
#define DS_FILE "libX11.so.6"
#define DS_PACKAGE "libx11-6"
    void* lib = ds_library(DS_FILE, DS_PACKAGE);
    X_LIB(DS_LOAD)
#undef DS_INTO
#undef DS_FILE
#undef DS_PACKAGE
    xl.XInitThreads();
    x.display = xl.XOpenDisplay(NULL);
    if (!x.display) return false;
#define DS_INTO xi
#define DS_FILE "libXi.so.6"
#define DS_PACKAGE "libxi6"
    lib = ds_library(DS_FILE, DS_PACKAGE);
    X_INPUT(DS_LOAD)
#undef DS_INTO
#undef DS_FILE
#undef DS_PACKAGE
    return true;
}
static void x_open_extensions(void) {
    int a, b, major = 2, minor = 2;
    if (!xl.XQueryExtension(x.display, "XInputExtension", &x_has.input, &a, &b) || xi.XIQueryVersion(x.display, &major, &minor) || major < 2) {
        fprintf(stderr, "error: the window needs XInput 2, which this X server does not have\n");
        exit(2);
    }
    bool has_more = x_open_X_MORE();
    x_has.shape = has_more && xm.XShapeQueryExtension(x.display, &a, &b);
    x_has.sync = has_more && xm.XSyncQueryExtension(x.display, &a, &b) && xm.XSyncInitialize(x.display, &major, &minor);
    x_has.fixes = x_open_X_FIXES() && xm.XFixesQueryExtension(x.display, &x_has.fixes_event, &b) && xm.XFixesQueryVersion(x.display, &major, &minor);
    x_has.monitors = x_open_X_RANDR() && xm.XRRQueryExtension(x.display, &a, &b) && xm.XRRQueryVersion(x.display, &major, &minor) && (major > 1 || minor >= 5);
    x_has.cursors = x_open_X_CURSOR();
    x_has.xcb = x_open_X_XCB() && (x.xcb = xm.XGetXCBConnection(x.display));
    x_has.keymap = x_has.xcb && x_open_X_KEYS() && xm.xkb_x11_setup_xkb_extension(x.xcb, 1, 0, 0, NULL, NULL, NULL, NULL);
    major = 1;
    minor = 0;
    if (xl.XkbQueryExtension(x.display, &a, &x_has.keyboard_event, &b, &major, &minor)) {
        /* The map is another one, or a part of it. */
        xl.XkbSelectEvents(x.display, 0x100, 3, 3);
        xl.XkbSetDetectableAutoRepeat(x.display, 1, NULL);
    } else x_has.keyboard_event = 0;
    char number[3][32];
    snprintf(number[0], 32, "_XSETTINGS_S%d", x.screen);
    snprintf(number[1], 32, "_NET_WM_CM_S%d", x.screen);
#define X_AS_TEXT(name) #name,
    const char* names[] = { X_NAMES(X_AS_TEXT) "text/plain;charset=utf-8", "text/plain", "libinput Tapping Enabled", "Synaptics Off", number[0], number[1], "text/uri-list" };
    xl.XInternAtoms(x.display, (char**)(uintptr_t)names, X_ATOMS, 0, x_atoms);
}
static void x_title(void) {
    const x_id names[] = { ATOM(WM_NAME), ATOM(_NET_WM_NAME), ATOM(_NET_WM_ICON_NAME) };
    for (int i = 0; i < 3; i++) x_put_text(x_own()->window, names[i], ATOM(UTF8_STRING), ds_own()->title);
}
/* 2: the user wants it. A desktop looks closer at what a program wants by itself. */
static void x_front(const char* token) {
    const char* time = token ? strstr(token, "_TIME") : NULL;
    x_event m = { .message = { .type = X_MESSAGE, .window = x_own()->window, .kind = ATOM(_NET_ACTIVE_WINDOW), .format = 32 } };
    m.message.data.l[0] = 2;
    m.message.data.l[1] = time ? (long)strtoul(time + 5, NULL, 10) : (long)x.time;
    xl.XSendEvent(x.display, x.root, 0, ON_CHILDREN, &m);
    xl.XFlush(x.display);
}
static void x_open_window(void) {
    int w = (int)lround(x_own()->free_w * x.scale), h = (int)lround((x_own()->free_h + ds_above()) * x.scale);
    bool blends = x_own()->can_blend;
    void* d = x.display;
    x_own()->wide = w;
    x_own()->high = h;
    x_own()->window = x_new_window(x.root, 0, 0, w, h, blends, false, ON_KEYS | ON_VISIBLE | ON_STRUCTURE | ON_FOCUS | ON_PROPERTY);
    for (int i = 0; blends && !kw_on->how.has_bar && i < 8; i++) x_own()->pieces[i] = x_new_window(x_own()->window, 0, 0, 1, 1, true, false, 0);
    x_own()->inner = x_new_window(x_own()->window, 0, 0, w, h, blends, false, ON_EXPOSE);
    x_own()->bar = x_new_window(x_own()->window, 0, 0, w, 1, blends, false, 0);
    xl.XMapWindow(d, x_own()->inner);
    x_hears hears;
    x_hear(x_own()->window, &hears);

    char host[256] = "", class[600];
    gethostname(host, sizeof host - 1);
    const char* name = ds_app_id();
    int n = snprintf(class, sizeof class, "%.250s%c%.250s", name, 0, name);
    xl.XChangeProperty(d, x_own()->window, ATOM(WM_CLASS), X_STRING, 8, 0, class, n + 1);
    x_title();
    x_put_text(x_own()->window, ATOM(WM_CLIENT_MACHINE), X_STRING, host);
    long pid = getpid(), kind = (long)ATOM(_NET_WM_WINDOW_TYPE_NORMAL), hints[9] = { 1 | 2 | 1 << 6, 1, 1 }, leader = (long)kw_first.sys->x->window;      /* it takes the keys, begins as a window, and belongs to the main one */
    hints[8] = leader;
    x_put_longs(d, x_own()->window, ATOM(WM_CLIENT_LEADER), X_WINDOW, &leader, 1);
    /* Files can be dropped on it, by this version of the protocol. */
    long drops = 5;
    x_put_longs(d, x_own()->window, ATOM(XdndAware), X_ATOM, &drops, 1);
    /* What the user did last has opened it, so it gets the keys, unless something else was used since. */
    long since = (long)x.time;
    if (kw_on != &kw_first && since) x_put_longs(d, x_own()->window, ATOM(_NET_WM_USER_TIME), X_CARDINAL, &since, 1);
    x_put_longs(d, x_own()->window, ATOM(_NET_WM_PID), X_CARDINAL, &pid, 1);
    x_put_longs(d, x_own()->window, ATOM(_NET_WM_WINDOW_TYPE), X_ATOM, &kind, 1);
    x_put_longs(d, x_own()->window, ATOM(WM_HINTS), 35, hints, 9);
    long protocols[3] = { (long)ATOM(WM_DELETE_WINDOW), (long)ATOM(_NET_WM_PING), (long)ATOM(_NET_WM_SYNC_REQUEST) };
    if (x_has.sync) {
        x_own()->counter = xm.XSyncCreateCounter(d, (x_number){ 0, 0 });
        long counter = (long)x_own()->counter;
        x_put_longs(d, x_own()->window, ATOM(_NET_WM_SYNC_REQUEST_COUNTER), X_CARDINAL, &counter, 1);
    }
    x_put_longs(d, x_own()->window, ATOM(WM_PROTOCOLS), X_ATOM, protocols, x_own()->counter ? 3 : 2);
    const kw_options_of* how = &kw_on->how;
    if (!how->has_bar || !how->can_resize || !how->can_close) {
        /* What is around the window, which is nothing or all, and what can be done with it: to move it (4), to minimize it (8) and more. */
        long all[5] = { how->has_bar ? 1 : how->can_resize && how->can_close ? 2 : 3, 4 | 8 | (how->can_resize ? 2 | 16 : 0) | (how->can_close ? 32 : 0) };
        x_put_longs(d, x_own()->window, ATOM(_MOTIF_WM_HINTS), ATOM(_MOTIF_WM_HINTS), all, 5);
    }
    x_say_least();
    const char* start = getenv("DESKTOP_STARTUP_ID");
    if (start && *start) {
        /* Who started the program shows that it does so until this comes. */
        char all[512];
        int length = snprintf(all, sizeof all, "remove: ID=\"%.480s\"", start) + 1;
        x_put_text(x_own()->window, ATOM(_NET_STARTUP_ID), ATOM(UTF8_STRING), start);
        for (int at = 0; at < length; at += 20) {
            x_event m = { .message = { .type = X_MESSAGE, .window = x_own()->window, .kind = at ? ATOM(_NET_STARTUP_INFO) : ATOM(_NET_STARTUP_INFO_BEGIN), .format = 8 } };
            memcpy(m.message.data.bytes, all + at, (size_t)(length - at < 20 ? length - at : 20));
            xl.XSendEvent(d, x.root, 0, ON_PROPERTY, &m);
        }
        unsetenv("DESKTOP_STARTUP_ID");
    }
    snprintf(ds_own()->parent, sizeof ds_own()->parent, "x11:%lx", x_own()->window);
}
/* What all windows share. */
static void x_open_all(void) {
    x_main_thread = pthread_self();
    x.screen = xl.XDefaultScreen(x.display);
    x.root = xl.XRootWindow(x.display, x.screen);
    xl.XSetErrorHandler(x_error);
    xl.XSetIOErrorHandler(x_lost);
    x_open_extensions();
    x.draws = xl.XOpenDisplay(NULL);
    x_visual v;
    for (int i = 0; i < 2; i++) if (xl.XMatchVisualInfo(x.display, x.screen, i ? 32 : 24, 4, &v)) { x.visuals[i] = v.visual; x.colors[i] = xl.XCreateColormap(x.display, x.root, v.visual, 0); }
    if (!x.draws || !x.visuals[0]) { fprintf(stderr, "error: the window needs an X server with colors of 24 bits\n"); exit(2); }
    xl.XSelectInput(x.display, x.root, ON_PROPERTY | ON_STRUCTURE);
    x.board = x_new_window(x.root, -1, -1, 1, 1, false, true, ON_PROPERTY);
    in_open_keys();
    x_read_keys();
    x_read_supported();
    x_read_look();
    x_read_compositor();
    if (x_has.fixes) {
        xm.XFixesSelectSelectionInput(x.display, x.board, ATOM(CLIPBOARD), 7);
        xm.XFixesSelectSelectionInput(x.display, x.board, x_atoms[A_COMPOSITOR], 7);
    }
    x_look_at_board();
    /* Says when a frame is on the screen, whoever has put it there. */
    if (x_has.xcb && x_open_X_EVENTS() && x_open_X_PRESENT()) {
        void* present = dlsym(dlopen("libxcb-present.so.0", RTLD_NOW), "xcb_present_id");
        const uint8_t* is = present ? xm.xcb_get_extension_data(x.xcb, present) : NULL;
        if (is && is[8]) x.present = present;
    }
    void* info = x_has.monitors ? xm.XRRGetScreenInfo(x.display, x.root) : NULL;
    x.rate = info ? fmax(xm.XRRConfigCurrentRate(info), 60) : 60;
    if (info) xm.XRRFreeScreenConfigInfo(info);
}
static void x_open(double w, double h) {
    if (!x.root) x_open_all();
    x_window* own = calloc(1, sizeof *own);
    if (!own) abort();
    own->placed = -1;
    own->is_unmapped = true;
    pthread_mutex_lock(&ds_lock);
    ds_own()->x = own;
    pthread_mutex_unlock(&ds_lock);
    own->can_blend = (kw_on->how.glass || !kw_on->how.has_bar) && x.visuals[1];
    own->free_w = w;
    own->free_h = h;
    if (!ds_is_play) {
        /* It does not begin larger than the screen, of which the desktop may need a part, and its title as well. */
        size_t n = 0;
        x_box s = x_screen_at(0, 0);
        long* room = x_get(x.root, ATOM(_NET_WORKAREA), X_CARDINAL, &n);
        double most_w = s.w, most_h = s.h;
        if (n >= 4) { most_w = fmin(most_w, (double)room[2]); most_h = fmin(most_h, (double)room[3]); }
        if (room) xl.XFree(room);
        own->free_w = fmax(fmin(w, floor(most_w / x.scale)), 1);
        own->free_h = fmax(fmin(h, floor(most_h / x.scale) - (kw_on->how.has_bar ? 40 : 0)), 1);
    }
    pthread_mutex_lock(&ds_lock);
    pthread_mutex_lock(&kw_lock);
    kw_on->scale = x.scale;
    pthread_mutex_unlock(&kw_lock);
    x_open_window();
    x_changed();
    pthread_mutex_unlock(&ds_lock);
    if (kw_on == &kw_first) x_open_method(); else x_open_context();
    if (x.present) {
        own->present = xm.xcb_generate_id(x.xcb);
        xm.xcb_present_select_input(x.xcb, own->present, (uint32_t)own->inner, 2);
        own->presents = xm.xcb_register_for_special_xge(x.xcb, x.present, own->present, NULL);
    }
    own->is_told = own->gpu_is_told = own->presents != NULL;
    xl.XSync(x.display, 0);
}
static void x_open_gpu(void) { kw_on->screen = gpu_open_x11(x.draws, x_own()->inner, x_own()->gpu_is_told); }
/* Its menus are closed already. Requests that are on their way about it are refused, and nobody hears of that. */
static void x_close(void) {
    x_window* w = x_own();
    if (x_text.of == kw_on) { x_text.of = &kw_first; x_text.length = 0; }
    if (w->context) xl.XDestroyIC(w->context);
    pthread_mutex_lock(&ds_lock);
    if (w->presents) xm.xcb_unregister_for_special_event(x.xcb, w->presents);
    /* What the program has said of it comes before it goes. */
    xl.XSync(x.draws, 0);
    if (w->counter) xm.XSyncDestroyCounter(x.display, w->counter);
    xl.XDestroyWindow(x.display, w->window);
    xl.XSync(x.display, 0);
    ds_own()->x = NULL;
    pthread_mutex_unlock(&ds_lock);
    free(w);
}

static const ds_system x_system = {
    .open = x_open, .close = x_close, .title = x_title, .open_gpu = x_open_gpu, .file = x_file, .before_poll = x_before_poll,
    .frame = x_frame, .shows = x_shows, .shown = x_shown, .is_in_frame = x_is_in_frame, .resize = x_resize, .place = x_is_at,
    .pixels = x_pixels, .put = x_put, .pop = x_pop, .unpop = x_unpop, .act = x_act, .cursor = x_cursor,
    .copy = x_copy, .paste = x_paste, .has_text = x_has_text, .takes = x_takes, .front = x_front,
};
