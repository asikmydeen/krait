/* What the parts of a window share. `window.c` has what a program calls, the same on every system.
   Behind that are:

     events.c   the queue of events, the time, what the window can do: every system
     draw.c     shapes, layers, letters on their sheets, pictures in memory, frames: every system
     film.c     pictures that move, for draw.c: every system
     fonts.c    the fonts that a program has with it: every system
     caret.c    the way of a caret through a line: every system
     canvas.c   what a program draws in a `canvas`: every system
     a GPU      `gpu_*` below: metal.m or vulkan.c
     letters    `kw_measure` and the like, and `sys_*` below: apple.m or pango.c
     a system   the window, its events, menus and questions: window.m, ios.m, or on Linux desktop.c and input.c with wayland.c or x11.c

   All of it is compiled as one file. Nothing in here is of one system. Lengths that a program gives
   are in 1/64 of a point, and those of shapes are pixels. */
#ifndef SAANRU_WINDOW_SHARED
#define SAANRU_WINDOW_SHARED
#include <errno.h>
#include <pthread.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>
#include <time.h>
#include <unistd.h>

/* As the shaders have them. */
typedef struct { float x, y, z, w; } kw_v4;
typedef struct { kw_v4 columns[4]; } kw_m4;
typedef struct { kw_v4 box, radius, color, clip, clip_radius, widths, more, uv, from, sides[4]; } kw_shape;
typedef struct { kw_v4 color, place; } kw_stop_of;      /* of a gradient: those of a shape follow each other. `place` is where it is, and its hue */
typedef struct { kw_v4 what, color; } kw_filter;        /* kind, amount, x, y */
enum { MOST_CUTS = 8 };                 /* so many lines can cut a layer */
enum { MOST_FILTERS = 8, MOST_PIXELS = 8192, SHEET = 2048 };     /* SHEET: the longest side of a sheet of letters */
typedef struct { kw_m4 matrix; kw_v4 box, uv, view, clip, clip_radius, more, radius, last; kw_filter filters[MOST_FILTERS]; kw_v4 cuts[MOST_CUTS]; } kw_put;
enum { SH_BOX, SH_SHADOW, SH_INSET, SH_GLYPH, SH_PICTURE, SH_GRADIENT, SH_RADIAL, SH_LINE, SH_CONIC, SH_DRAWN, SH_PHOTO = 20, SH_TILES, SH_MASK };

/* ---- The queue of events (events.c). */
enum { EV_NONE, EV_MOVE, EV_DOWN, EV_UP, EV_SCROLL, EV_KEY, EV_TEXT, EV_MARK, EV_SIZE, EV_LOOK, EV_CLOSE, EV_LEAVE, EV_SHOT, EV_FOCUS, EV_READ, EV_DO, EV_PICTURE, EV_BLINK = 17, EV_TICK, EV_MENU, EV_ANSWER, EV_AGAIN, EV_WHERE, EV_QUIT, EV_CARRY, EV_DROP, EV_OPEN, EV_REOPEN, EV_FINGER = 40, EV_GLIDE, EV_HELD };   /* EV_AGAIN: draw again, nothing else is new. EV_CARRY, EV_DROP: see drop.c. EV_OPEN, EV_REOPEN: see told.c. EV_FINGER: see input.c. EV_GLIDE, EV_HELD: see ios.m */
typedef struct {
    int kind;
    int64_t window;                     /* where it comes from, by its number: 0 is the main one */
    double x, y;                        /* of the pointer, or how far to scroll, or a size */
    int64_t key, mods, clicks;
    char* text;                         /* from malloc; who takes the event frees it */
    int64_t edit;                       /* of a phone: which change of the text by its keyboard this is, from 1 on (ios.m) */
} kw_event;
static void kw_push(kw_event e);                /* from any thread */
static bool kw_has_event(int kind, int64_t window);    /* whether one of this kind waits for this window, or for any with -1 */
static double kw_clock(void);                   /* in seconds; a test can stop it */
static double kw_real_clock(void);              /* the same, but nobody can stop it */
static void kw_stop_clock(double at);           /* the time is this from now on */
static struct timespec kw_until(double seconds);        /* so long from now, for pthread_cond_timedwait */
/* For screen readers, from any thread but that of the program, which answers: where something is in the text of an item.
   WHERE_LINE and WHERE_LINE_NUMBER: from which byte to which one that line goes, and its number. WHERE_BOX: what is around the letters
   between two bytes, and WHERE_LETTER: the byte of the one at a place, both in 1/64 of a point. False if there is none, or if the program is too slow. */
enum { WHERE_LINE = 1, WHERE_BOX, WHERE_LETTER, WHERE_LINE_NUMBER,
   /* The same for what a phone has over the text with the focus (ios.m), with places in the window: WHERE_BOXES: a box for each line of what is between two bytes, as `kw_where_box` gives them.
      WHERE_CARET: what is around a caret. WHERE_NEAR: the byte next to a place. WHERE_MINE: nothing, but whether that place is the text, with nothing above it. */
   WHERE_BOXES, WHERE_CARET, WHERE_NEAR, WHERE_MINE };
static bool kw_ask_where(int64_t window, int64_t node, int64_t ident, int what, int64_t a, int64_t b, int64_t out[4]);
static bool kw_notes;                           /* `kw_select_text` fills nothing now, but says to `kw_note_box` where it would */
static void kw_note_box(int64_t x, int64_t y, int64_t w, int64_t h);
static bool kw_is_settled(void);                /* no event waits, no picture is on its way, and the program waits (draw.c) */

/* ---- The windows (events.c). The first one is the main one, whose number is 0. The program opens and closes the others, with numbers
   that no other one ever gets, and says with `kw_window` which of them everything is about that it calls from then on. */
typedef struct { double least_w, least_h; int glass; bool has_bar, can_resize, can_close; } kw_options_of;
typedef struct gpu_screen gpu_screen;           /* where a GPU shows what is drawn for one of them: metal.m, vulkan.c */
typedef struct sys_window sys_window;           /* what the system has of one: window.m, desktop.c */
typedef struct kw_picture_of kw_picture_of;     /* draw.c */
typedef struct {
    int64_t number;
    /* Said before it opens, and then the same. */
    kw_options_of how;
    /* With the lock. The system says the first lines, and tells the program with EV_SIZE. */
    double w, h, scale;                         /* in points, and pixels for a point */
    bool is_hidden;                             /* nobody can see it, so pictures in it do not move, and it is not drawn if there are others */
    bool was_hidden;                            /* see `kw_was_hidden` */
    double covered[5];                          /* so much of it is covered on the left, above, on the right and below, and by a keyboard */
    int64_t asked_size;                         /* the system adds 1 when the size or the scale is new */
    int64_t shown_size;                         /* which of these is drawn: `gpu_end` says so, and tells `kw_drawn` */
    int64_t frames_drawn;                       /* how many frames there were, or new things that are not drawn while it is hidden */
    int64_t can_do;                             /* what the Edit menu can offer: see `can` in window.snru */
    bool is_held, is_wanted;                    /* see `kw_hold`; and it has to be drawn once it is free */
    bool is_late;                               /* a picture that moves in it was not ready */
    double change_at;                           /* when a picture that can be seen in it is another one */
    bool takes;                                 /* the program wants the files that the user has over it (drop.c) */
    /* Only for the program (draw.c): */
    char* shot;                                 /* where the next frame goes, if not to the screen */
    int64_t frames;                             /* counts them */
    kw_picture_of** seen;                       /* the pictures of the last one */
    size_t seen_count, seen_room;
    gpu_screen* screen;
    sys_window* sys;
} kw_win;
static kw_win kw_first;                         /* the main one */
/* The one that this thread is about. In the thread of the program `kw_window` says so; others may use it as they like. */
static _Thread_local kw_win* kw_on = &kw_first;
/* With the lock: all that are open, the main one first, and the one with a number, or NULL. */
static kw_win** kw_all;
static size_t kw_all_count;
static kw_win* kw_win_of(int64_t number);
/* What a system does for `kw_window_open` and `kw_window_close`, called by the thread of the program. The first one makes the window, but
   shows nothing yet, and says how large it is, with a `screen`. `kw_show` shows it, after its first frame. The other one comes when the program
   says nothing about it any more, and its `screen` is gone already: when it returns, no other thread uses `w` either, and what was asked in it has the answer no. */
static void sys_open(kw_win* w, const char* title, double wide, double high), sys_close(kw_win* w);
static void sys_title(kw_win* w, const char* title);
/* From any thread: the screen does not have the last frame of the window with this number yet, or it has it now. With one window events wait
   meanwhile, and the program with them, but its tasks go on, and `kw_call` wakes it all the same. With several no window waits for another: events go
   on, and only this one is not drawn again before it is free. */
static void kw_hold(int64_t window, bool on);

/* What the threads share, with the lock (events.c). */
static pthread_mutex_t kw_lock;
static pthread_cond_t kw_drawn;                 /* something of the program is there: a size that is shown, or what a reader asked for */
static double kw_scale_now(void);               /* the scale of the window that this thread is about, without having the lock */
static bool kw_is_dark, kw_less_motion;         /* the system tells the program with EV_LOOK */
static double kw_letters = 100;                 /* and so this: how large the user wants letters, in percent of the usual size */
static bool kw_has_fingers;                     /* and this: there is no mouse, but a screen that one touches */
static bool kw_is_asleep;                       /* the system wants no frame from the program now, as on a phone that shows another one */
static bool kw_is_drawing;                      /* the program may be making one. When it is done `kw_drawn` says so */

/* The system calls the first one in `kw_open`, on the thread of the program, once the GPU can make textures.
   The other one says at the end how long frames took, if somebody wants to know. */
static void kw_draw_open(void);
static void kw_say_times(void);

/* ---- What a system does around events and frames (wayland.c; nothing on the Mac). All on the thread of the program. */
enum { EV_OWN = 64 };                           /* from here on events are of the system: `kw_next` gives them to `sys_own`, not to the program */
static void sys_own(kw_event* e);               /* between two frames; may take the text, and then sets it to NULL */
/* `kw_begin` calls it when it knows these, and before anything is drawn. */
static void sys_frame(double w, double h, double scale, int64_t size_number);
static void sys_shows(int64_t size_number), sys_shown(void);        /* right before and after a `gpu_end` that shows something */
/* All of these are about the window that the program has chosen, `kw_on`. */
/* The first and the last thing of a frame that is no shot: what the system draws under and over that of the program (desktop.c). */
static void sys_under(void), sys_over(void);
/* Between two frames, so also in `sys_own` and `sys_frame`: a picture of its own, `w` x `h` pixels with `scale` for a point.
   `draw` calls `kw_fill`, `kw_text` and the like, again if the sheets of letters were full. The pixels are BGRA times
   alpha, and clear where nothing is (draw.c). */
static void kw_draw_into(int w, int h, double scale, void (*draw)(void* of), void* of, uint8_t* bgra, size_t bytes_per_row);

/* ---- What a GPU does (metal.m, vulkan.c). All but `gpu_texture_*` is only for the thread of the
   program. The order is: gpu_begin, then passes with what is in them, then gpu_end. */
typedef struct gpu_texture gpu_texture;
enum { GPU_COLOR, GPU_FINE, GPU_GRAY };                 /* BGRA with 8 bits, RGBA with 16 bits as floats, R with 8 bits */
enum { GPU_TARGET = 1, GPU_MIPS = 2, GPU_READ = 4 };    /* can be drawn into, has smaller ones, can be read by `gpu_texture_read` */
/* From any thread. NULL when there is no memory for it. */
static gpu_texture* gpu_texture_new(int w, int h, int format, int use);
/* From any thread, also while a frame that uses it is not done: the memory goes after that. */
static void gpu_texture_free(gpu_texture* t);
/* From any thread. Colors are times their alpha. With GPU_MIPS it has to be all of it, and makes the smaller ones.
   A frame that was given to the GPU before does not see it, one that is given after does. */
static void gpu_texture_fill(gpu_texture* t, int x, int y, int w, int h, const void* pixels, size_t bytes_per_row);
static void gpu_texture_read(gpu_texture* t, void* pixels, size_t bytes_per_row);     /* waits for the GPU */
static int gpu_texture_width(const gpu_texture* t), gpu_texture_height(const gpu_texture* t), gpu_texture_format(const gpu_texture* t);
static size_t gpu_texture_bytes(const gpu_texture* t);
static uint64_t gpu_texture_number(const gpu_texture* t);     /* no other one ever has it, also after this one is gone */

/* Nothing is shown in this window any more. Frames that the GPU still has are finished before it goes. Only for the thread of the program. */
static void gpu_close(gpu_screen* s);
/* Whether a frame for it could begin at once, without waiting for what the screen has. Asked only when there are other windows. */
static bool gpu_is_free(gpu_screen* s);
/* Begins a frame for the `screen` of `kw_on` with these shapes and stops, which it copies. With `is_shot` nothing is shown. Gives what the
   window will show, `w` x `h` pixels, or NULL if it shows nothing now; it can have another size while the window gets one.
   It is of the GPU, and there until the next `gpu_begin`. That texture may not be read by shaders, but that of a shot may, and
   also by `gpu_texture_read` after `gpu_end`. Without one there are no passes, but `gpu_end` comes all the same. */
static gpu_texture* gpu_begin(const kw_shape* shapes, size_t shape_count, const kw_stop_of* stops, size_t stop_count, int w, int h, bool is_shot);
/* A pass draws into the first `w` x `h` pixels of `target`. With `clear` it has that color before, else what it had. */
static void gpu_pass(gpu_texture* target, int w, int h, const kw_v4* clear);
/* Whether the frame has a gradient that is conic, repeats, is mixed elsewhere than in sRGB, or is seen under a border. Shapes are
   drawn by a larger shader then, and by a faster one if not. */
static bool kw_has_rare;
/* Shapes of the frame. `view` is which part of the layer the pass shows: x, y, width, height. `gray` and `colors` are the
   sheets of letters, and `photo` is for the shapes SH_PHOTO and SH_TILES. */
static void gpu_shapes(size_t first, size_t count, const kw_v4* view, gpu_texture* gray, gpu_texture* colors, gpu_texture* photo);
/* One rectangle: a layer, a pane of glass, or a pass over a whole texture without blending. `cuts` are the lines that cut a layer or a
   pane, as `kw_cut_of` in draw.c has them, until one with a `w` of 0. `shade` is NULL, the shadow of a pass, or what of a pane can be seen, where `last` has then how much of it is for a pixel in `z` and `w`. In a layer `more.z` is its `mix-blend-mode`, by the numbers of `blend_name` in std/ui/style.snru. Where
   `gpu_sees_behind` says no, `shade` is then a copy of what is there, and `last` says where: its first pixel, and the part of it for a pixel. */
enum { PUT_LAYER, PUT_GLASS, PUT_PASS };
static void gpu_put(int how, const kw_put* s, gpu_texture* from, gpu_texture* shade);
static bool gpu_sees_behind(int mode, bool is_cut);
static void gpu_pass_end(void);
/* Gives the frame to the GPU, and shows it unless it is a shot. `size_number` is which size of the window it is for: if that is
   more than its `shown_size`, it is that from now on, unless it is a shot. */
static void gpu_end(int64_t size_number);
/* What the GPU calls, from any thread, when a frame that is no shot is done: how long it took (events.c). */
static void kw_gpu_took(double seconds);

/* ---- What draws letters, icons and pictures into memory (apple.m, pango.c). Gray is one byte for a pixel, color is
   BGRA times its alpha. The first row is the top one. */
typedef struct { int x, y, w, h; bool has_color; uint8_t* pixels; } sys_bitmap;    /* where it is, seen from the pixel of its base; from malloc */
/* A letter, `scale` pixels for a point, and `quarter` quarters of a pixel to the right. No pixels for a space. */
static sys_bitmap sys_glyph(uint64_t font, uint32_t glyph, double scale, int quarter);
/* `v` has the numbers of the icon, as `kw_draw_icon` in apple.m reads them. It fills `w` x `h`. */
static void sys_icon(uint8_t* pixels, int w, int h, bool has_color, const int64_t* v, int64_t color);
/* The file, which can be opened, or the bytes, on any thread. `w` and `h` are how large the picture is, as it has to be shown. With a `side` also its
   pixels, whose longer side is at most that; `pw` and `ph` say how many. Of a picture that moves it is the first one: film.c takes such a file
   apart, and gives each cut of it as the bytes of a still picture. Returns NULL, or why not. */
typedef struct { int64_t w, h; int pw, ph; uint8_t* pixels; } sys_picture;
static const char* sys_decode(const char* path, const void* bytes, size_t count, int64_t side, sys_picture* out);
static void sys_save_png(const char* path, const uint8_t* bgra, int w, int h);

/* What `kw_text` of the system calls for each letter of a line: `x` and `y` are pixels, where its base begins (draw.c). */
static void kw_add_glyph(uint64_t font, uint32_t glyph, double x, double y, int64_t color);
static void kw_add_line(double x, double y, double w, double h, int64_t color);     /* under a text, in pixels, which it makes whole */
static double kw_px;                    /* pixels for a point where it draws now */
static kw_v4 kw_clip;                   /* two corners: what can be seen there */

#endif
