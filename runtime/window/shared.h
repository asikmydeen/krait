/* What the parts of a window share. `window.c` has what a program calls, the same on every system.
   Behind that are:

     events.c   the queue of events, the time, what the window can do: every system
     draw.c     shapes, layers, letters on their sheets, pictures in memory, frames: every system
     film.c     pictures that move, for draw.c: every system
     a GPU      `gpu_*` below: metal.m or vulkan.c
     letters    `kw_measure` and the like, and `sys_*` below: window.m or pango.c
     a system   the window, its events, menus and questions: window.m, or on Linux desktop.c and input.c with wayland.c or x11.c

   All of it is compiled as one file. Nothing in here is of one system. Lengths that a program gives
   are in 1/64 of a point, and those of shapes are pixels. */
#ifndef KRAIT_WINDOW_SHARED
#define KRAIT_WINDOW_SHARED
#include <pthread.h>
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
#include <sys/types.h>
#include <time.h>

/* As the shaders have them. */
typedef struct { float x, y, z, w; } kw_v4;
typedef struct { kw_v4 columns[4]; } kw_m4;
typedef struct { kw_v4 box, radius, color, clip, clip_radius, widths, more, uv, from, sides[4]; } kw_shape;
typedef struct { kw_v4 color, place; } kw_stop_of;      /* of a gradient: those of a shape follow each other. `place` is where it is, and its hue */
typedef struct { kw_v4 what, color; } kw_filter;        /* kind, amount, x, y */
enum { MOST_CUTS = 8 };                 /* so many lines can cut a layer */
enum { MOST_FILTERS = 8, MOST_PIXELS = 8192, SHEET = 2048 };
typedef struct { kw_m4 matrix; kw_v4 box, uv, view, clip, clip_radius, more, radius, last; kw_filter filters[MOST_FILTERS]; kw_v4 cuts[MOST_CUTS]; } kw_put;
enum { SH_BOX, SH_SHADOW, SH_INSET, SH_GLYPH, SH_PICTURE, SH_GRADIENT, SH_RADIAL, SH_LINE, SH_CONIC, SH_PHOTO = 20 };

/* ---- The queue of events (events.c). */
enum { EV_NONE, EV_MOVE, EV_DOWN, EV_UP, EV_SCROLL, EV_KEY, EV_TEXT, EV_MARK, EV_SIZE, EV_LOOK, EV_CLOSE, EV_LEAVE, EV_SHOT, EV_FOCUS, EV_READ, EV_DO, EV_PICTURE, EV_BLINK = 17, EV_TICK, EV_MENU, EV_ANSWER, EV_AGAIN, EV_WHERE };   /* EV_AGAIN: draw again, nothing else is new */
typedef struct {
    int kind;
    double x, y;                        /* of the pointer, or how far to scroll, or a size */
    int64_t key, mods, clicks;
    char* text;                         /* from malloc; who takes the event frees it */
} kw_event;
static void kw_push(kw_event e);                /* from any thread */
static bool kw_has_event(int kind);             /* whether one of this kind waits */
/* From any thread: from now on events wait, since the screen does not have the last frame yet, or no more. The program
   waits with them, but its tasks go on, and `kw_call` wakes it all the same. Nobody needs this on the Mac. */
static void kw_hold(bool on);
static double kw_clock(void);                   /* in seconds; a test can stop it */
static double kw_real_clock(void);              /* the same, but nobody can stop it */
static void kw_stop_clock(double at);           /* the time is this from now on */
static struct timespec kw_until(double seconds);        /* so long from now, for pthread_cond_timedwait */
/* For screen readers, from any thread but that of the program, which answers: where something is in the text of an item.
   WHERE_LINE and WHERE_LINE_NUMBER: from which byte to which one that line goes, and its number. WHERE_BOX: what is around the letters
   between two bytes, and WHERE_LETTER: the byte of the one at a place, both in 1/64 of a point. False if there is none, or if the program is too slow. */
enum { WHERE_LINE = 1, WHERE_BOX, WHERE_LETTER, WHERE_LINE_NUMBER };
static bool kw_ask_where(int64_t node, int64_t ident, int what, int64_t a, int64_t b, int64_t out[4]);
static bool kw_notes;                           /* `kw_select_text` fills nothing now, but says to `kw_note_box` where it would */
static void kw_note_box(int64_t x, int64_t y, int64_t w, int64_t h);
static bool kw_is_settled(void);                /* no event waits, no picture is on its way, and the program waits (draw.c) */

/* What the threads share, with the lock (events.c). The system says the first lines, and tells the program with EV_SIZE
   and EV_LOOK. */
static pthread_mutex_t kw_lock;
static pthread_cond_t kw_drawn;                 /* something of the program is there: the next two, or what a reader asked for */
static double kw_w, kw_h, kw_scale;             /* of the window in points, and pixels for a point */
static double kw_scale_now(void);               /* that, without having the lock */
static bool kw_is_dark, kw_less_motion;
static bool kw_is_hidden;                       /* nobody can see the window, so pictures in it do not move */
static int64_t kw_asked_size;                   /* the system adds 1 when the size or the scale is new */
static int64_t kw_shown_size;                   /* which of these is drawn: `gpu_end` says so, and tells `kw_drawn` */
static int64_t kw_frames_drawn;                 /* how many frames there were */
static int64_t kw_can_do;                       /* what the Edit menu can offer: see `can` in window.kr */
/* Said before the window opens, and then the same. */
typedef struct { double least_w, least_h; int glass; bool has_bar; } kw_options_of;
static kw_options_of kw_how;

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

/* Begins a frame with these shapes and stops, which it copies. With `is_shot` nothing is shown. Gives what the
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
   sheets of letters, and `photo` is for the shape SH_PHOTO. */
static void gpu_shapes(size_t first, size_t count, const kw_v4* view, gpu_texture* gray, gpu_texture* colors, gpu_texture* photo);
/* One rectangle: a layer, a pane of glass, or a pass over a whole texture without blending. `cuts` are the lines that cut a layer or a
   pane, as `kw_cut_of` in draw.c has them, until one with a `w` of 0. `shade` is NULL or the shadow of a pass. In a layer `more.z` is its `mix-blend-mode`, by the numbers of `blend_name` in std/ui/style.kr. Where
   `gpu_sees_behind` says no, `shade` is then a copy of what is there, and `last` says where: its first pixel, and the part of it for a pixel. */
enum { PUT_LAYER, PUT_GLASS, PUT_PASS };
static void gpu_put(int how, const kw_put* s, gpu_texture* from, gpu_texture* shade);
static bool gpu_sees_behind(int mode, bool is_cut);
static void gpu_pass_end(void);
/* Gives the frame to the GPU, and shows it unless it is a shot. `size_number` is which size of the window it is for: if that is
   more than `kw_shown_size`, it is that from now on, unless it is a shot. */
static void gpu_end(int64_t size_number);
/* What the GPU calls, from any thread, when a frame that is no shot is done: how long it took (events.c). */
static void kw_gpu_took(double seconds);

/* ---- What draws letters, icons and pictures into memory (window.m, pango.c). Gray is one byte for a pixel, color is
   BGRA times its alpha. The first row is the top one. */
typedef struct { int x, y, w, h; bool has_color; uint8_t* pixels; } sys_bitmap;    /* where it is, seen from the pixel of its base; from malloc */
/* A letter, `scale` pixels for a point, and `quarter` quarters of a pixel to the right. No pixels for a space. */
static sys_bitmap sys_glyph(uint64_t font, uint32_t glyph, double scale, int quarter);
/* `v` has the numbers of the icon, as `kw_draw_icon` in window.m reads them. It fills `w` x `h`. */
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
