/* What a program draws: shapes, layers, letters and pictures, until a frame is whole. The GPU then
   gets it with `gpu_*`, and the system draws letters, icons and pictures into memory with `sys_*`.
   All lengths are pixels of the screen here. */
#include <errno.h>
#include <fcntl.h>
#include <sys/stat.h>
#include <unistd.h>
#ifdef __APPLE__
#define st_mtim st_mtimespec
#endif

#include "film.c"

static const kw_v4 kw_nothing = { 0, 0, 0, 0 };
static const kw_m4 kw_identity = { { { 1, 0, 0, 0 }, { 0, 1, 0, 0 }, { 0, 0, 1, 0 }, { 0, 0, 0, 1 } } };
static float* kw_each(kw_v4* v) { return (float*)v; }
static bool kw_is_round(kw_v4 r) { return r.x > 0 || r.y > 0 || r.z > 0 || r.w > 0; }
static kw_v4 kw_times(const kw_m4* m, kw_v4 v) {
    kw_v4 r;
    const float* a = (const float*)m->columns;
    for (int i = 0; i < 4; i++) {
        float sum = a[i] * v.x;
        sum += a[4 + i] * v.y;
        sum += a[8 + i] * v.z;
        sum += a[12 + i] * v.w;
        kw_each(&r)[i] = sum;
    }
    return r;
}
static kw_m4 kw_after(const kw_m4* a, const kw_m4* b) {
    kw_m4 r;
    for (int i = 0; i < 4; i++) r.columns[i] = kw_times(a, b->columns[i]);
    return r;
}
static int64_t kw_least(int64_t a, int64_t b) { return a < b ? a : b; }
static int64_t kw_most(int64_t a, int64_t b) { return a > b ? a : b; }

static kw_shape* kw_shapes;
static size_t kw_shape_count, kw_shape_room;
static kw_v4 kw_clip, kw_clip_radius;
static float kw_opacity = 1;
static double kw_px = 2;
static int64_t kw_frame_size;                   /* which size of the window this frame is for, and that in pixels */
static int kw_frame_w, kw_frame_h;

/* A frame is a tree of layers. What needs to be a picture of its own, to be turned, faded or
   filtered as a whole, is drawn into a texture, and then put into the layer around it. */
enum { OP_DRAW, OP_LAYER, OP_GLASS };
typedef struct { int kind; size_t at, count, cut; } kw_op;               /* shapes, a layer, or a glass. `cut` is 0, or one of `kw_cuts` counted from 1 */
typedef struct { kw_op* all; size_t count, room; } kw_ops;
/* Of a plane in 3D that others go through: only what is on one side of each line `x` `y` `z` is there. With a `w` of 1 that is where
   `x` times the one place plus `y` times the other plus `z` is more than 0. With -1 it is the other side, which is drawn before that. */
typedef struct { kw_v4 lines[MOST_CUTS]; int count; } kw_cut_of;
static kw_cut_of* kw_cuts;
static size_t kw_cut_count, kw_cut_room;
typedef struct {
    kw_ops ops;
    size_t mark;                                                        /* shapes do not join those before this operation */
    int uses;                                                           /* how often it is put down: a cut one in two parts */
    int around;
    double px;                                                          /* pixels for a point in there */
    float opacity;
    int blend;                                                          /* how it is mixed with what is behind it: `mix-blend-mode` */
    bool is_moved;                                                      /* whether `matrix` is something */
    kw_m4 matrix;                                                       /* from its pixels to those around */
    kw_filter filters[MOST_FILTERS];
    int filter_count;
    kw_v4 clip, clip_radius, box;                                       /* of what is around, and what is drawn: two corners */
    kw_v4 drawn;                                                        /* the same without the clear pixel around it */
    size_t clip_count;
    float around_opacity;
    int texture;
    kw_v4 uv;
    int pending;                                                        /* the first filter that is left for the end */
    size_t mask;                                                        /* the shape of its `clip-path`, counted from 1, or 0 */
    kw_v4 mask_box;                                                     /* around that */
} kw_layer_of;
typedef struct { kw_m4 matrix; kw_v4 seen, box, radius, clip, clip_radius; kw_filter filters[MOST_FILTERS]; int filter_count; float bend; size_t mask; } kw_pane;
static kw_layer_of* kw_layers;
static size_t kw_layer_count, kw_layer_room;
static int kw_in;                                                       /* the layer that is drawn into */
static kw_pane* kw_panes;
static size_t kw_pane_count, kw_pane_room;

/* Adds something to what is drawn now. */
static void kw_do(int kind, size_t at) {
    kw_ops* o = &kw_layers[kw_in].ops;
    kw_op* last = o->count ? &o->all[o->count - 1] : NULL;
    if (kind == OP_DRAW && last && last->kind == OP_DRAW && last->at + last->count == at && o->count > kw_layers[kw_in].mark) { last->count++; return; }
    o->all = kw_grown(o->all, o->count, &o->room, sizeof *o->all);
    o->all[o->count++] = (kw_op){ kind, at, 1, 0 };
}
static int kw_new_layer(void) {
    kw_layers = kw_grown(kw_layers, kw_layer_count, &kw_layer_room, sizeof *kw_layers);
    kw_layer_of* l = &kw_layers[kw_layer_count];
    kw_ops ops = l->ops;
    memset(l, 0, sizeof *l);
    ops.count = 0;
    l->ops = ops;
    l->matrix = kw_identity;
    l->texture = -1;
    return (int)kw_layer_count++;
}

static kw_shape* kw_add(int kind) {
    kw_shapes = kw_grown(kw_shapes, kw_shape_count, &kw_shape_room, sizeof *kw_shapes);
    kw_do(OP_DRAW, kw_shape_count);
    kw_shape* s = &kw_shapes[kw_shape_count++];
    memset(s, 0, sizeof *s);
    s->more.x = (float)kind;
    s->clip = kw_clip;
    s->clip_radius = kw_clip_radius;
    return s;
}

static kw_v4 kw_rgba(int64_t c) { return (kw_v4){ (float)(c >> 24 & 255) / 255.0f, (float)(c >> 16 & 255) / 255.0f, (float)(c >> 8 & 255) / 255.0f, (float)(c & 255) / 255.0f * kw_opacity }; }
static float kw_len(int64_t x) { return (float)((double)x / 64 * kw_px); }
/* Edges of boxes are on whole pixels, as in browsers. */
static float kw_snap(int64_t x) { return roundf(kw_len(x)); }
static kw_v4 kw_box(int64_t x, int64_t y, int64_t w, int64_t h) {
    float a = kw_snap(x), b = kw_snap(y);
    return (kw_v4){ a, b, kw_snap(x + w) - a, kw_snap(y + h) - b };
}
static float kw_line(int64_t w) { return w > 0 ? fmaxf(floorf(kw_len(w)), 1) : 0; }

/* Corners that do not fit are smaller, all by the same factor. */
static kw_v4 kw_corners(kw_v4 r, kw_v4 box) {
    float w = box.z, h = box.w, f = 1;
    float sums[4] = { r.x + r.y, r.z + r.w, r.y + r.z, r.x + r.w }, room[4] = { w, w, h, h };
    for (int i = 0; i < 4; i++) if (sums[i] > room[i] && sums[i] > 0) f = fminf(f, room[i] / sums[i]);
    return (kw_v4){ r.x * f, r.y * f, r.z * f, r.w * f };
}

static kw_v4 kw_next_radius;
void kw_radius(int64_t a, int64_t b, int64_t c, int64_t d) { kw_next_radius = (kw_v4){ kw_len(a), kw_len(b), kw_len(c), kw_len(d) }; }

static int64_t kw_side_color[4], kw_side_width[4];
void kw_border(int64_t i, int64_t width, int64_t color) { kw_side_width[i] = width; kw_side_color[i] = color; }

static kw_stop_of* kw_stops;
static size_t kw_stop_count, kw_stop_room;      /* all of the frame */
/* Those of the next box as they were said. Where they are is known with the box. */
enum { STOP_FREE, STOP_AT, STOP_HINT };
typedef struct { int64_t color, px; double part; int how; bool has_light; kw_v4 light; } kw_said_stop;
static kw_said_stop* kw_said;
static size_t kw_said_count, kw_said_room;
static int64_t kw_gradient_how;                 /* the kind of a `Gradient` in std/ui/style.snru, and 4 times its `how` */
static kw_v4 kw_gradient_at;
void kw_stop(int64_t color, double part, int64_t px, int64_t how) {
    kw_said = kw_grown(kw_said, kw_said_count, &kw_said_room, sizeof *kw_said);
    kw_said[kw_said_count++] = (kw_said_stop){ .color = color, .px = px, .part = part, .how = (int)how };
}
/* The last one was said as light, in OKLab times 1,000,000: no screen may have it. */
void kw_stop_light(int64_t l, int64_t a, int64_t b) {
    kw_said[kw_said_count - 1].has_light = true;
    kw_said[kw_said_count - 1].light = (kw_v4){ (float)l / 1e6f, (float)a / 1e6f, (float)b / 1e6f, 0 };
}
/* What the next box has these stops for: `x`, `y` is the middle within its border, and `wide` and `high` are where a radial one is at 1. */
void kw_gradient(int64_t how, int64_t x, int64_t y, int64_t wide, int64_t high) { kw_gradient_how = how; kw_gradient_at = (kw_v4){ kw_len(x), kw_len(y), kw_len(wide), kw_len(high) }; }

enum { IN_SCREEN, IN_LAB, IN_LCH, IN_HSL };
static float kw_light(float c) { return c <= 0.04045f ? c / 12.92f : powf((c + 0.055f) / 1.055f, 2.4f); }
static float kw_curve(float c) { float x = fabsf(c); return copysignf(x <= 0.0031308f ? 12.92f * x : 1.055f * powf(x, 1 / 2.4f) - 0.055f, c); }
/* A color as the shaders mix it. A hue is in degrees and apart, or NAN for a gray, which has none. */
static kw_v4 kw_in_space(const kw_said_stop* s, int space, float* hue) {
    kw_v4 c = kw_rgba(s->color);
    *hue = 0;
    if (s->has_light && (space == IN_SCREEN || space == IN_HSL)) {
        /* Less than 0 or more than 1 where no screen has it. */
        float l = s->light.x + 0.3963377774f * s->light.y + 0.2158037573f * s->light.z, m = s->light.x - 0.1055613458f * s->light.y - 0.0638541728f * s->light.z, n = s->light.x - 0.0894841775f * s->light.y - 1.2914855480f * s->light.z;
        l = l * l * l; m = m * m * m; n = n * n * n;
        c.x = kw_curve(4.0767416621f * l - 3.3077115913f * m + 0.2309699292f * n);
        c.y = kw_curve(-1.2684380046f * l + 2.6097574011f * m - 0.3413193965f * n);
        c.z = kw_curve(-0.0041960863f * l - 0.7034186147f * m + 1.7076147010f * n);
    }
    if (space == IN_SCREEN) return c;
    if (space == IN_HSL) {
        float most = fmaxf(c.x, fmaxf(c.y, c.z)), least = fminf(c.x, fminf(c.y, c.z)), d = most - least, l = (most + least) / 2;
        if (d <= 0) { *hue = NAN; return (kw_v4){ 0, l, 0, c.w }; }
        *hue = 60 * (most == c.x ? (c.y - c.z) / d + (c.y < c.z ? 6 : 0) : most == c.y ? (c.z - c.x) / d + 2 : (c.x - c.y) / d + 4);
        return (kw_v4){ d / (1 - fabsf(2 * l - 1)), l, 0, c.w };
    }
    kw_v4 out = s->light;
    if (!s->has_light) {
        float r = kw_light(c.x), g = kw_light(c.y), b = kw_light(c.z);
        float l = cbrtf(0.4122214708f * r + 0.5363325363f * g + 0.0514459929f * b), m = cbrtf(0.2119034982f * r + 0.6806995451f * g + 0.1073969566f * b), n = cbrtf(0.0883024619f * r + 0.2817188376f * g + 0.6299787005f * b);
        out = (kw_v4){ 0.2104542553f * l + 0.7936177850f * m - 0.0040720468f * n, 1.9779984951f * l - 2.4285922050f * m + 0.4505937099f * n, 0.0259040371f * l + 0.7827717662f * m - 0.8086757660f * n, 0 };
    }
    out.w = c.w;
    if (space == IN_LAB) return out;
    float chroma = hypotf(out.y, out.z);
    *hue = chroma < 1e-4f ? NAN : atan2f(out.z, out.y) * (float)(180 / M_PI);
    return (kw_v4){ out.x, chroma, 0, c.w };
}
/* The hue `to`, or that plus or minus a whole turn, so that the way there from `from` is the one that `way` says. */
static float kw_hue_after(float from, float to, int way) {
    float d = fmodf(to - from, 360);
    if (d < 0) d += 360;
    if (way == 0 ? d > 180 : way == 1 ? d > 0 && d < 180 : way == 3 && d > 0) d -= 360;
    if (way == 1 && d == 0) d = 360;
    return from + d;
}
static void kw_put_stop(kw_v4 color, float place, float hue) {
    kw_stops = kw_grown(kw_stops, kw_stop_count, &kw_stop_room, sizeof *kw_stops);
    kw_stops[kw_stop_count++] = (kw_stop_of){ color, { place, isnan(hue) ? 0 : hue, 0, 0 } };
}
/* Color `t` of the way from `a` to `b`, with what can be seen of each. */
static kw_v4 kw_mixed_color(kw_v4 a, kw_v4 b, float t) {
    float x = a.w * (1 - t), y = b.w * t, w = x + y, k = w > 0 ? 1 / w : 0;
    return (kw_v4){ (a.x * x + b.x * y) * k, (a.y * x + b.y * y) * k, (a.z * x + b.z * y) * k, w };
}
/* A hint between two stops makes nine, as in Chrome: many where the color changes fast. */
static void kw_put_hint(const kw_stop_of* from, float hint, kw_v4 color, float place, float hue) {
    kw_stop_of a = *from;
    float left = hint - a.place.x, right = place - hint, whole = place - a.place.x;
    if (whole <= 0 || fabsf(left - right) < whole * 1e-5f) return;
    if (left <= 0 || right <= 0) { if (left <= 0) kw_put_stop(color, hint, hue); else kw_put_stop(a.color, hint, a.place.y); return; }
    float power = logf(0.5f) / logf(left / whole), at[9];
    if (left > right) {
        for (int i = 0; i < 7; i++) at[i] = a.place.x + left * (float)(7 + i) / 13;
        at[7] = hint + right / 3;
        at[8] = hint + right * 2 / 3;
    } else {
        at[0] = a.place.x + left / 3;
        at[1] = a.place.x + left * 2 / 3;
        for (int i = 0; i < 7; i++) at[i + 2] = hint + right * (float)i / 13;
    }
    for (int i = 0; i < 9; i++) {
        float t = powf((at[i] - a.place.x) / whole, power);
        kw_put_stop(kw_mixed_color(a.color, color, t), at[i], a.place.y + (hue - a.place.y) * t);
    }
}
/* Gives each stop that was said its place, by the rules of CSS, and puts it with those of the frame. `length` is how many pixels are 1. */
static void kw_lay_stops(float length, bool repeats, int space, int way) {
    size_t n = kw_said_count, first = kw_stop_count;
    kw_said_stop* all = kw_said;
    double most = -INFINITY;
    if (all[n - 1].how == STOP_FREE && n > 1) { all[n - 1].how = STOP_AT; all[n - 1].part = 1; }
    if (all[0].how == STOP_FREE) { all[0].how = STOP_AT; all[0].part = 0; }
    for (size_t i = 0; i < n; i++) {
        if (all[i].how == STOP_FREE) continue;
        double at = all[i].part;
        if (all[i].px) at += (double)all[i].px / 64 * kw_px / fmaxf(length, 1e-4f);
        all[i].part = most = fmax(most, at);
    }
    for (size_t i = 1; i < n; i++) {
        if (all[i].how != STOP_FREE) continue;
        size_t next = i;
        while (all[next].how == STOP_FREE) next++;
        double from = all[i - 1].part, step = (all[next].part - from) / (double)(next - i + 1);
        for (size_t k = i; k < next; k++) { all[k].part = from + step * (double)(k - i + 1); all[k].how = STOP_AT; }
    }
    const kw_said_stop* hint = NULL;
    float was = NAN;
    for (size_t i = 0; i < n; i++) {
        if (all[i].how == STOP_HINT) { hint = &all[i]; continue; }
        float hue, place = (float)all[i].part;
        kw_v4 c = kw_in_space(&all[i], space, &hue);
        if (space >= IN_LCH) {
            /* A gray has the hue of the color on either side. */
            bool is_gray = isnan(hue);
            hue = is_gray ? was : isnan(was) ? hue : kw_hue_after(was, hue, way);
            if (!is_gray && isnan(was) && kw_stop_count > first) for (size_t k = first; k < kw_stop_count; k++) kw_stops[k].place.y = hue;
            if (is_gray && i + 1 < n && i > 0 && !isnan(was)) {
                if (hint) kw_put_hint(&kw_stops[kw_stop_count - 1], (float)hint->part, c, place, hue);
                hint = NULL;
                kw_put_stop(c, place, hue);
                size_t next = i + 1 + (all[i + 1].how == STOP_HINT);
                float after;
                kw_in_space(&all[next], space, &after);
                if (isnan(after)) continue;
                hue = after;
            }
            was = hue;
        }
        if (hint) kw_put_hint(&kw_stops[kw_stop_count - 1], (float)hint->part, c, place, hue);
        hint = NULL;
        kw_put_stop(c, place, hue);
    }
    /* What repeats without any length is one color, that of the last. */
    if (repeats && !(kw_stops[kw_stop_count - 1].place.x - kw_stops[first].place.x > 1e-6f)) { kw_stops[first].color = kw_stops[kw_stop_count - 1].color; kw_stops[first].place.y = kw_stops[kw_stop_count - 1].place.y; kw_stop_count = first + 1; }
    kw_said_count = 0;
}

/* Where the next gradient or picture of a background is, and how far it is from one to the next: 0 along an axis where there is only one. */
static bool kw_has_tile;
static kw_v4 kw_next_tile, kw_next_step;
/* These lengths are 64 times finer than others. */
void kw_tile(int64_t x, int64_t y, int64_t w, int64_t h, int64_t by_x, int64_t by_y) {
    double f = kw_px / 4096;
    float left = roundf((float)((double)x * f)), top = roundf((float)((double)y * f));
    kw_has_tile = true;
    /* What is there once has its edges on whole pixels. Of many the last one would be too far away then. */
    kw_next_tile = (kw_v4){ left, top, by_x > 0 ? (float)((double)w * f) : fmaxf(roundf((float)((double)w * f)), 1), by_y > 0 ? (float)((double)h * f) : fmaxf(roundf((float)((double)h * f)), 1) };
    kw_next_step = (kw_v4){ (float)((double)by_x * f), (float)((double)by_y * f), 0, 0 };
}
static void kw_put_tile(kw_shape* s) { s->sides[1] = kw_next_tile; s->sides[2] = kw_next_step; kw_has_tile = false; kw_has_rare = true; }

/* A box with the corners, borders and stops that were said before. */
void kw_fill(int64_t x, int64_t y, int64_t w, int64_t h, int64_t color, double angle) {
    kw_shape* s = kw_add(SH_BOX);
    s->box = kw_box(x, y, w, h);
    s->radius = kw_corners(kw_next_radius, s->box);
    s->color = kw_rgba(color);
    for (int i = 0; i < 4; i++) { kw_each(&s->widths)[i] = kw_line(kw_side_width[i]); s->sides[i] = kw_rgba(kw_side_color[i]); kw_side_width[i] = 0; }
    if (!kw_said_count) return;
    /* It begins within the border, and goes on under it from the other side. */
    float wide = fmaxf(s->box.z - s->widths.y - s->widths.w, 1e-3f), high = fmaxf(s->box.w - s->widths.x - s->widths.z, 1e-3f), length = 1;
    int64_t kind = kw_gradient_how % 4, how = kw_gradient_how / 4;
    int space = (int)(how / 4 % 4);
    /* How far the middle of what is in the border is from that of the box. */
    float right = (s->widths.w - s->widths.y) / 2, down = (s->widths.x - s->widths.z) / 2;
    bool has_tile = kw_has_tile;
    if (has_tile) { wide = fmaxf(kw_next_tile.z, 1e-3f); high = fmaxf(kw_next_tile.w, 1e-3f); right = down = 0; kw_put_tile(s); }
    kw_has_rare |= kind == 2 || how & 1 || space;
    for (int i = 0; i < 4; i++) kw_has_rare |= kw_each(&s->widths)[i] > 0 && s->sides[i].w < 1;
    s->more.x = (float)(kind == 0 ? SH_GRADIENT : kind == 1 ? SH_RADIAL : SH_CONIC);
    if (kind == 0) {
        /* Into a corner: the line through the middle goes through the other two corners. */
        double turn = (angle >= 1000 ? angle - 1000 : angle) * M_PI / 180;
        if (angle >= 1000) turn = atan2(copysign((double)high, sin(turn)), copysign((double)wide, cos(turn)));
        float a = (float)sin(turn), b = (float)-cos(turn);
        length = fmaxf(fabsf(wide * a) + fabsf(high * b), 1e-4f);
        s->uv = (kw_v4){ a / length, b / length, 0.5f - (right * a + down * b) / length, 0 };
    } else {
        /* Seen from the middle of the box. */
        s->uv = (kw_v4){ kw_gradient_at.x - wide / 2 + right, kw_gradient_at.y - high / 2 + down, kw_gradient_at.z, kw_gradient_at.w };
        if (kind == 2) s->uv.z = (float)(angle / 360);
        else length = kw_gradient_at.z;
    }
    s->from = (kw_v4){ (float)kw_stop_count, (float)(how & 1), (float)space, has_tile };
    kw_lay_stops(length, how & 1, space, (int)(how / 16));
    s->more.w = (float)kw_stop_count - s->from.x;
    if (s->more.w < 2) s->from.y = 0;
}

void kw_shadow(int64_t x, int64_t y, int64_t w, int64_t h, int64_t dx, int64_t dy, int64_t blur, int64_t spread, int64_t color, bool is_inside) {
    kw_shape* s = kw_add(is_inside ? SH_INSET : SH_SHADOW);
    s->box = kw_box(x, y, w, h);
    s->radius = kw_corners(kw_next_radius, s->box);
    s->color = kw_rgba(color);
    s->uv = (kw_v4){ kw_len(dx), kw_len(dy), kw_len(spread), 0 };
    s->more.z = kw_len(blur) / 2;
    s->more.y = is_inside ? 0 : ceilf(kw_len(blur) * 1.5f + fmaxf(kw_len(spread), 0) + fmaxf(fabsf(kw_len(dx)), fabsf(kw_len(dy)))) + 1;
}

/* From one point to another, with round ends. */
void kw_line_to(int64_t x0, int64_t y0, int64_t x1, int64_t y1, int64_t width, int64_t color) {
    kw_shape* s = kw_add(SH_LINE);
    s->uv = (kw_v4){ kw_len(x0), kw_len(y0), kw_len(x1), kw_len(y1) };
    s->box = (kw_v4){ fminf(s->uv.x, s->uv.z), fminf(s->uv.y, s->uv.w), fabsf(s->uv.z - s->uv.x), fabsf(s->uv.w - s->uv.y) };
    s->color = kw_rgba(color);
    s->more.z = fmaxf(kw_len(width), 1) / 2;
    s->more.y = s->more.z + 1;
}

/* A line around a box, outside of it. */
void kw_ring(int64_t x, int64_t y, int64_t w, int64_t h, int64_t width, int64_t offset, int64_t color) {
    int64_t out = width + offset;
    kw_v4 r = kw_next_radius;
    for (int i = 0; i < 4; i++) { float* a = &kw_each(&r)[i]; if (*a > 0) *a = fmaxf(*a + kw_len(out), 0); }
    kw_shape* s = kw_add(SH_BOX);
    s->box = kw_box(x - out, y - out, w + 2 * out, h + 2 * out);
    s->radius = kw_corners(r, s->box);
    for (int i = 0; i < 4; i++) { kw_each(&s->widths)[i] = kw_line(width); s->sides[i] = kw_rgba(color); }
}

static void kw_add_line(double x, double y, double w, double h, int64_t color) {
    kw_shape* s = kw_add(SH_BOX);
    s->box = (kw_v4){ (float)round(x), (float)round(y), (float)round(w), (float)round(h) };
    s->color = kw_rgba(color);
}

typedef struct { kw_v4 clip, radius; } kw_kept;
static kw_kept* kw_clips;
static size_t kw_clip_count, kw_clip_room;
/* From here to `kw_unclip` only what is in this box is drawn. Rounded corners are those of the
   innermost box that has them. */
void kw_clip_to(int64_t x, int64_t y, int64_t w, int64_t h) {
    kw_clips = kw_grown(kw_clips, kw_clip_count, &kw_clip_room, sizeof *kw_clips);
    kw_clips[kw_clip_count++] = (kw_kept){ kw_clip, kw_clip_radius };
    kw_v4 b = kw_box(x, y, w, h), was = kw_clip;
    kw_v4 c = { fmaxf(b.x, was.x), fmaxf(b.y, was.y), fminf(b.x + b.z, was.z), fminf(b.y + b.w, was.w) };
    kw_v4 r = kw_corners(kw_next_radius, b);
    /* A corner that something else cuts off is none any more. */
    bool l = c.x > b.x, t = c.y > b.y, e = c.z < b.x + b.z, u = c.w < b.y + b.w;
    if (l || t) r.x = 0;
    if (e || t) r.y = 0;
    if (e || u) r.z = 0;
    if (l || u) r.w = 0;
    bool is_same = c.x == was.x && c.y == was.y && c.z == was.z && c.w == was.w;
    kw_clip = c;
    if (!is_same || kw_is_round(r)) kw_clip_radius = r;
}
void kw_unclip(void) { kw_kept k = kw_clips[--kw_clip_count]; kw_clip = k.clip; kw_clip_radius = k.radius; }
void kw_fade(double by) { kw_opacity = (float)by; }

/* The next layer or glass has this filter: see `Filter` in std/ui/style.snru. Lengths are in points. */
static kw_filter kw_next_filters[MOST_FILTERS];
static int kw_next_count;
void kw_filter_by(int64_t kind, double amount, int64_t x, int64_t y, int64_t color) {
    if (kw_next_count == MOST_FILTERS) return;
    float opacity = kw_opacity;
    kw_opacity = 1;
    kw_next_filters[kw_next_count++] = (kw_filter){ { (float)kind, (float)amount, (float)((double)x / 64), (float)((double)y / 64) }, kw_rgba(color) };
    kw_opacity = opacity;
}
static int kw_next_blend;
/* The next layer is mixed with what is in the one around it by now. */
void kw_blend_as(int64_t mode) { kw_next_blend = (int)mode; }
static kw_m4 kw_next_matrix;
static bool kw_has_matrix;
/* The next layer is moved by this matrix, row by row, in points of what is around it. */
void kw_matrix(int64_t i, double x) {
    if (!kw_has_matrix) kw_next_matrix = kw_identity;
    kw_has_matrix = true;
    kw_each(&kw_next_matrix.columns[i % 4])[i / 4 % 4] = (float)x;
}

/* The same for pixels, of which a point has `in` in there and `out` around it. */
static kw_m4 kw_between(double in, double out) {
    kw_m4 a = kw_identity, b = kw_identity;
    a.columns[0].x = a.columns[1].y = (float)out;
    b.columns[0].x = b.columns[1].y = (float)(1 / in);
    a = kw_after(&a, &kw_next_matrix);
    return kw_after(&a, &b);
}
/* The box around all corners of `box` after `m`. */
static kw_v4 kw_corners_of(const kw_m4* m, kw_v4 box) {
    kw_v4 b = { 1e9f, 1e9f, -1e9f, -1e9f };
    for (int i = 0; i < 4; i++) {
        kw_v4 q = kw_times(m, (kw_v4){ i & 1 ? box.z : box.x, i & 2 ? box.w : box.y, 0, 1 });
        /* Part of it is behind the eye, so it can be anywhere. */
        if (q.w < 0.01f) return (kw_v4){ -4096, -4096, 4096, 4096 };
        b = (kw_v4){ fminf(b.x, q.x / q.w), fminf(b.y, q.y / q.w), fmaxf(b.z, q.x / q.w), fmaxf(b.w, q.y / q.w) };
    }
    return b;
}

/* ---- `clip-path`: a shape that says how much of a layer or a pane of glass is left. It is drawn into a picture of its own, by which that is multiplied. */
static float* kw_mask_numbers;
static size_t kw_mask_count, kw_mask_room;
static size_t kw_next_mask;
static kw_v4 kw_next_mask_box;
void kw_mask_number(double x) {
    kw_mask_numbers = kw_grown(kw_mask_numbers, kw_mask_count, &kw_mask_room, sizeof *kw_mask_numbers);
    kw_mask_numbers[kw_mask_count++] = (float)(x / 64 * kw_px);
}
/* The numbers are those of a `Shape` in std/ui/clip.snru, with this kind, from `x`, `y` on. It is for the layer that has just begun, or else for the next glass. */
void kw_mask(int64_t kind, bool is_odd, int64_t x, int64_t y, bool is_layer) {
    kw_shapes = kw_grown(kw_shapes, kw_shape_count, &kw_shape_room, sizeof *kw_shapes);
    kw_shape* s = &kw_shapes[kw_shape_count++];
    memset(s, 0, sizeof *s);
    float* v = kw_mask_numbers;
    float left = kw_len(x), top = kw_len(y);
    kw_v4 box = { 1e6f, 1e6f, -1e6f, -1e6f };
    s->more.x = SH_MASK;
    s->clip = (kw_v4){ -1e6f, -1e6f, 1e6f, 1e6f };
    s->from.y = is_odd;
    s->from.z = kind == 1 ? 1 : kind == 4 ? 3 : 2;
    if (kind == 1) {
        s->uv = box = (kw_v4){ left + v[0], top + v[1], left + v[2], top + v[3] };
        for (int i = 0; i < 4; i++) { kw_each(&s->widths)[i] = v[4 + i * 2]; kw_each(&s->sides[0])[i] = v[5 + i * 2]; }
    } else if (kind == 4) {
        s->from.x = (float)kw_stop_count;
        s->more.w = (float)(kw_mask_count / 2);
        for (size_t i = 0; i + 1 < kw_mask_count; i += 2) {
            float a = left + v[i], b = top + v[i + 1];
            kw_put_stop(kw_nothing, a, b);
            box = (kw_v4){ fminf(box.x, a), fminf(box.y, b), fmaxf(box.z, a), fmaxf(box.w, b) };
        }
    } else {
        s->uv = (kw_v4){ left + v[0], top + v[1], v[2], v[3] };
        box = (kw_v4){ s->uv.x - v[2], s->uv.y - v[3], s->uv.x + v[2], s->uv.y + v[3] };
    }
    kw_mask_count = 0;
    kw_has_rare = true;
    if (is_layer) { kw_layers[kw_in].mask = kw_shape_count; kw_layers[kw_in].mask_box = box; } else { kw_next_mask = kw_shape_count; kw_next_mask_box = box; }
}

/* What follows is a picture of its own, until `kw_layer_end`. It has `scale` times as many pixels. */
void kw_layer_begin(double opacity, double scale) {
    int around = kw_in, i = kw_new_layer();
    kw_layer_of* l = &kw_layers[i];
    l->around = around;
    l->opacity = (float)opacity;
    l->blend = kw_next_blend;
    kw_next_blend = 0;
    l->px = kw_px * scale;
    l->is_moved = kw_has_matrix;
    if (kw_has_matrix) l->matrix = kw_between(l->px, kw_px);
    memcpy(l->filters, kw_next_filters, sizeof l->filters);
    l->filter_count = kw_next_count;
    l->clip = kw_clip;
    l->clip_radius = kw_clip_radius;
    l->clip_count = kw_clip_count;
    l->around_opacity = kw_opacity;
    kw_has_matrix = false;
    kw_next_count = 0;
    kw_opacity = 1;
    kw_in = i;
    kw_px = l->px;
    /* What is around cuts off the whole picture, not what is in it. If nothing moves, what is cut off is not drawn either. */
    if (l->is_moved || l->filter_count) kw_clip = (kw_v4){ -1e6f, -1e6f, 1e6f, 1e6f };
    kw_clip_radius = kw_nothing;
}

static bool kw_is_empty(kw_v4 a) { return a.x >= a.z || a.y >= a.w; }
static kw_v4 kw_joined(kw_v4 a, kw_v4 b) {
    if (kw_is_empty(b)) return a;
    if (kw_is_empty(a)) return b;
    return (kw_v4){ fminf(a.x, b.x), fminf(a.y, b.y), fmaxf(a.z, b.z), fmaxf(a.w, b.w) };
}
static kw_v4 kw_within(kw_v4 a, kw_v4 b) { return (kw_v4){ fmaxf(a.x, b.x), fmaxf(a.y, b.y), fminf(a.z, b.z), fminf(a.w, b.w) }; }
/* Larger by `more` on all sides, and whole pixels. */
static kw_v4 kw_wider(kw_v4 a, float more) { return (kw_v4){ floorf(a.x - more), floorf(a.y - more), ceilf(a.z + more), ceilf(a.w + more) }; }

/* Around all that these draw. */
static kw_v4 kw_drawn_box(const kw_ops* ops) {
    kw_v4 box = kw_nothing;
    for (size_t k = 0; k < ops->count; k++) {
        kw_op o = ops->all[k];
        if (o.kind == OP_DRAW) {
            for (size_t i = o.at; i < o.at + o.count; i++) {
                kw_shape* s = &kw_shapes[i];
                float out = s->more.y;
                box = kw_joined(box, kw_within((kw_v4){ s->box.x - out, s->box.y - out, s->box.x + s->box.z + out, s->box.y + s->box.w + out }, s->clip));
            }
        } else if (o.kind == OP_GLASS) {
            box = kw_joined(box, kw_panes[o.at].seen);
        } else {
            kw_layer_of* c = &kw_layers[o.at];
            if (c->box.x < c->box.z) box = kw_joined(box, kw_within(kw_corners_of(&c->matrix, c->box), c->clip));
        }
    }
    return box;
}

void kw_layer_end(void) {
    kw_layer_of* l = &kw_layers[kw_in];
    kw_v4 box = kw_drawn_box(&l->ops);
    /* A filter draws around it, and the edge of something that is turned needs a clear pixel. */
    float more = 0;
    for (int i = 0; i < l->filter_count; i++) {
        kw_v4 f = l->filters[i].what;
        if (f.x == 1) more += ceilf(f.y * 3 * (float)l->px);
        if (f.x == 10) more += ceilf((f.y * 3 + fmaxf(fabsf(f.z), fabsf(f.w))) * (float)l->px);
    }
    if (!kw_is_empty(box)) box = kw_wider(box, more);
    if (!l->is_moved) box = kw_within(box, kw_wider(l->clip, more));
    /* Of what a filter needs around it nothing is left out before. */
    if (l->mask) box = kw_is_empty(l->mask_box) ? kw_nothing : kw_within(box, kw_wider(l->mask_box, more));
    l->drawn = box;
    if (l->is_moved && !kw_is_empty(box)) box = kw_wider(box, 1);
    l->box = box;
    if (l->mask) kw_shapes[l->mask - 1].box = (kw_v4){ box.x, box.y, box.z - box.x, box.w - box.y };
    l->uses = 1;
    int me = kw_in;
    kw_in = l->around;
    kw_px = kw_layers[kw_in].px;
    kw_clip = l->clip;
    kw_clip_radius = l->clip_radius;
    kw_clip_count = l->clip_count;
    kw_opacity = l->around_opacity;
    if (!kw_is_empty(box)) kw_do(OP_LAYER, (size_t)me);
}

#include "planes.c"

/* A pane of glass with the corners and filters that were said before. What was drawn until now is
   seen through it. `bend` is how wide its round rim is. */
void kw_glass(int64_t x, int64_t y, int64_t w, int64_t h, int64_t bend) {
    kw_panes = kw_grown(kw_panes, kw_pane_count, &kw_pane_room, sizeof *kw_panes);
    kw_pane* g = &kw_panes[kw_pane_count];
    kw_v4 b = kw_box(x, y, w, h);
    g->radius = kw_corners(kw_next_radius, b);
    g->box = (kw_v4){ b.x, b.y, b.x + b.z, b.y + b.w };
    g->clip = kw_clip;
    g->clip_radius = kw_clip_radius;
    memcpy(g->filters, kw_next_filters, sizeof g->filters);
    g->filter_count = kw_next_count;
    g->bend = kw_len(bend);
    kw_next_count = 0;
    g->matrix = kw_has_matrix ? kw_between(kw_px, kw_px) : kw_identity;
    kw_has_matrix = false;
    g->mask = kw_next_mask;
    kw_next_mask = 0;
    kw_v4 seen = g->mask ? kw_within(g->box, kw_wider(kw_next_mask_box, 0)) : g->box;
    g->seen = kw_is_empty(seen) ? kw_nothing : kw_within(kw_corners_of(&g->matrix, seen), g->clip);
    if (g->mask) kw_shapes[g->mask - 1].box = b;
    if (!kw_is_empty(g->seen)) kw_do(OP_GLASS, kw_pane_count++);
}

/* ---- Letters and icons. Each letter is drawn once for each quarter of a pixel, and then copied. */
/* Most windows have few of them, and the largest sheets would take 20 MB. So a sheet begins with this many pixels on each side, the one
   for colors only when something with colors comes. When one is full, the frame is drawn again with one where all of it has room.
   `y` and `high` go on below its end for what has none, and `widest` is the widest of all that came. */
static const int kw_first_side[2] = { 1024, 512 };
typedef struct { gpu_texture* texture; int side, x, y, high, widest; } kw_sheet;
static kw_sheet kw_sheets[2];           /* gray ones, and those with colors */
typedef struct { uint64_t key[2]; float x, y, w, h; float u, v; bool has_color, is_used; } kw_glyph;
static kw_glyph* kw_glyphs;
static size_t kw_glyph_count, kw_glyph_room;
static bool kw_is_full;                 /* a sheet was full in this frame */

/* An empty sheet instead of the one that is there. A frame that still shows that one keeps it. */
static bool kw_new_sheet(int i, int side) {
    gpu_texture* t = gpu_texture_new(side, side, i ? GPU_COLOR : GPU_GRAY, 0);
    if (!t) return false;
    if (kw_sheets[i].texture) gpu_texture_free(kw_sheets[i].texture);
    kw_sheets[i] = (kw_sheet){ .texture = t, .side = side };
    return true;
}
/* Between two frames, when a sheet was full: all letters go, and it gets as high as all rows were together, if it can. As its rows are longer
   then, that is enough at once. Without memory for that it stays as it is. */
static void kw_forget_glyphs(void) {
    memset(kw_glyphs, 0, kw_glyph_room * sizeof *kw_glyphs);
    kw_glyph_count = 0;
    for (int i = 0; i < 2; i++) {
        kw_sheet* s = &kw_sheets[i];
        int side = s->side;
        while (side < SHEET && (side < s->y + s->high || side < s->widest)) side *= 2;
        if (side == s->side || !kw_new_sheet(i, side)) s->x = s->y = s->high = s->widest = 0;
    }
}

static size_t kw_slot(const uint64_t key[2]) {
    uint64_t h = (key[0] * 0x9E3779B97F4A7C15ull) ^ (key[1] * 0xC2B2AE3D27D4EB4Full);
    size_t i = (h ^ h >> 29) & (kw_glyph_room - 1);
    while (kw_glyphs[i].is_used && (kw_glyphs[i].key[0] != key[0] || kw_glyphs[i].key[1] != key[1])) i = (i + 1) & (kw_glyph_room - 1);
    return i;
}

static kw_glyph* kw_keep_glyph(const kw_glyph* g) {
    if (kw_glyph_count * 2 >= kw_glyph_room) {
        kw_glyph* old = kw_glyphs;
        size_t n = kw_glyph_room;
        kw_glyph_room *= 2;
        kw_glyphs = calloc(kw_glyph_room, sizeof *kw_glyphs);
        if (!kw_glyphs) abort();
        for (size_t i = 0; i < n; i++) if (old[i].is_used) kw_glyphs[kw_slot(old[i].key)] = old[i];
        free(old);
    }
    kw_glyph* to = &kw_glyphs[kw_slot(g->key)];
    *to = *g;
    kw_glyph_count++;
    return to;
}

/* Puts `w` x `h` pixels, at most SHEET each, on a sheet, and says in `g` where. A glyph without room stays without a size.
   The next attempt starts with empty sheets. */
static void kw_put_on(kw_glyph* g, const uint8_t* pixels, int w, int h) {
    kw_sheet* s = &kw_sheets[g->has_color];
    /* As long as nothing is on it, nobody notices another one. */
    int side = kw_first_side[g->has_color];
    while (side < w || side < h) side *= 2;
    if (!s->x && !s->y && !s->high && s->side < side && !kw_new_sheet(g->has_color, side)) { fprintf(stderr, "error: the window has no memory for its letters\n"); exit(2); }
    if (s->x + w > s->side) { s->x = 0; s->y += s->high; s->high = 0; }
    if (w > s->side || s->y + h > s->side) kw_is_full = true;
    else {
        gpu_texture_fill(s->texture, s->x, s->y, w, h, pixels, (size_t)w * (g->has_color ? 4 : 1));
        g->w = (float)w; g->h = (float)h; g->u = (float)s->x; g->v = (float)s->y;
    }
    s->x += w;
    if (h > s->high) s->high = h;
    if (w > s->widest) s->widest = w;
}
static void kw_add_from(const kw_glyph* g, float x, float y, kw_v4 color) {
    if (g->w == 0) return;
    float side = (float)kw_sheets[g->has_color].side;
    kw_shape* s = kw_add(g->has_color ? SH_PICTURE : SH_GLYPH);
    s->box = (kw_v4){ x, y, g->w, g->h };
    s->color = color;
    s->uv = (kw_v4){ g->u / side, g->v / side, (g->u + g->w) / side, (g->v + g->h) / side };
}

static const kw_glyph* kw_glyph_of(uint64_t font, uint32_t glyph, int quarter) {
    uint64_t key[2] = { font, (uint64_t)glyph << 32 | (uint64_t)quarter << 16 | (uint64_t)llround(kw_px * 256) };
    size_t at = kw_slot(key);
    if (kw_glyphs[at].is_used) return &kw_glyphs[at];
    sys_bitmap b = sys_glyph(font, glyph, kw_px, quarter);
    kw_glyph n = { .key = { key[0], key[1] }, .x = (float)b.x, .y = (float)b.y, .has_color = b.has_color, .is_used = true };
    if (b.pixels && b.w <= SHEET && b.h <= SHEET) kw_put_on(&n, b.pixels, b.w, b.h);
    free(b.pixels);
    return kw_keep_glyph(&n);
}

static void kw_add_glyph(uint64_t font, uint32_t glyph, double x, double y, int64_t color) {
    double whole = floor(x);
    y = round(y);
    if (x > (double)kw_clip.z + 200 || y + 400 < (double)kw_clip.y) return;
    const kw_glyph* g = kw_glyph_of(font, glyph, (int)((x - whole) * 4));
    kw_add_from(g, (float)whole + g->x, (float)y + g->y, kw_rgba(color));
}

/* ---- Textures for layers. One that nobody needs any more is there for the next, and goes after a while. */
/* It also keeps what is in it: a layer that is the same in the next frame, only turned or faded
   otherwise, is not drawn again. `key` says what that is, or 0. */
typedef struct { gpu_texture* texture; bool is_used; int64_t last; uint64_t key; int w, h; int64_t window, window_last; } kw_target;     /* the last two: whose layer it keeps, and in which of its frames that was */
static kw_target* kw_targets;
static size_t kw_target_count, kw_target_room;
static int64_t kw_frame_number;
static gpu_texture* kw_texture(int i) { return kw_targets[i].texture; }
/* Whether it keeps a layer that its window had in its last frame, whatever the others have drawn since. With the number of that frame, or -1 for a window that is gone. */
static bool kw_is_kept(const kw_target* t) {
    if (!t->key) return false;
    if (t->window == kw_on->number) return kw_on->frames - t->window_last < 2;
    for (size_t i = 0; i < kw_all_count; i++) if (kw_all[i]->number == t->window) return kw_all[i]->frames - t->window_last < 1;
    return false;
}
/* With `is_fine` it has more than 8 bits for a color, so that what is blurred has no steps. */
static int kw_take(int w, int h, bool is_fine) {
    int format = is_fine ? GPU_FINE : GPU_COLOR, best = -1;
    w = ((w > 1 ? w : 1) + 63) / 64 * 64;
    h = ((h > 1 ? h : 1) + 63) / 64 * 64;
    int64_t size = 0;
    for (size_t i = 0; i < kw_target_count; i++) {
        kw_target* t = &kw_targets[i];
        if (t->is_used || !t->texture || kw_is_kept(t) || gpu_texture_format(t->texture) != format) continue;
        int tw = gpu_texture_width(t->texture), th = gpu_texture_height(t->texture);
        int64_t has = (int64_t)tw * th;
        if (tw < w || th < h || has > (int64_t)w * h * 2 || (best >= 0 && has >= size)) continue;
        best = (int)i;
        size = has;
    }
    if (best < 0) {
        for (size_t i = 0; i < kw_target_count && best < 0; i++) if (!kw_targets[i].texture) best = (int)i;
        if (best < 0) {
            kw_targets = kw_grown(kw_targets, kw_target_count, &kw_target_room, sizeof *kw_targets);
            best = (int)kw_target_count++;
        }
        kw_targets[best].texture = gpu_texture_new(w, h, format, GPU_TARGET);
        if (!kw_texture(best)) { fprintf(stderr, "error: the window has no memory for a picture of %d x %d\n", w, h); exit(2); }
    }
    kw_target* t = &kw_targets[best];
    t->is_used = true;
    t->key = 0;
    t->last = kw_frame_number;
    return best;
}
static void kw_give_back(int i) { if (i >= 0) kw_targets[i].is_used = false; }
static void cv_rest(void);
static void kw_forget_targets(void) {
    kw_frame_number++;
    cv_rest();
    kw_on->frames++;
    for (size_t i = 0; i < kw_target_count; i++) {
        kw_target* t = &kw_targets[i];
        if (t->texture && kw_frame_number - t->last > 120) { gpu_texture_free(t->texture); t->texture = NULL; }
    }
}

/* ---- Pictures. Each file is read and decoded by a few threads, as large as it is shown, and its texture
   stays until others need the room. Where a comment says so, `kw_lock` is for what is below it. */
/* One that moves (film.c) has a clock of its own, which begins when it is shown for the first time. */
enum { PICTURES_KEPT = 128 << 20, PICTURES_KNOWN = 20000, PAINTERS = 4 };
/* Of one that moves, a few cuts are decoded ahead, or all stay if they are small. */
enum { CUTS_AHEAD = 3, CUTS_KEPT = 16 << 20 };
typedef struct {
    film_of* film;                      /* only for the thread that has `is_busy` of its picture, but for what never changes */
    /* With the lock: */
    gpu_texture** cuts;                 /* one for each, or NULL. The first one is `texture` of the picture, and stays */
    bool keeps_all;
    size_t wanted, shown;               /* which should be shown, and which is */
    double start;                       /* when the first one was shown, or less than 0 */
    size_t bytes;                       /* of all of this in memory */
} kw_moving;
struct kw_picture_of {
    char* name;                         /* the path, or for bytes and icons what tells one from the other */
    size_t name_length;
    bool is_file;
    int64_t used;                       /* the last frame that drew it */
    /* With the lock: */
    int64_t wide, high;                 /* in pixels, or 0 as long as nobody knows */
    int64_t side;                       /* how long the longer side of the texture is */
    gpu_texture* texture;
    size_t size;
    struct timespec time;               /* when the file was written, and how long it was */
    off_t length;
    double looked, look_at;             /* when somebody asked for that, and when to do it again */
    bool is_busy, is_bad, is_watched;
    kw_moving* moving;                  /* NULL for one that stands still */
};
static kw_picture_of** kw_pictures;     /* a table by name, of which at least half is free */
static size_t kw_picture_count, kw_picture_room;
static int64_t kw_picture_frame;
typedef struct { gpu_texture* texture; size_t shape; int layer; double change; uint64_t key; } kw_photo_of;     /* in which layer, and when it is another one. `key` says what a mask shows, whose texture has others too */
static kw_photo_of* kw_photos;          /* what this frame shows, in the order of the shapes */
static size_t kw_photo_count, kw_photo_room;
/* With the lock: */
static size_t kw_picture_bytes, kw_picture_most;
static int kw_picture_jobs;
static gpu_texture** kw_gone;           /* replaced, but the frame that is made now can show them */
static size_t kw_gone_count, kw_gone_room;
typedef struct { kw_picture_of* of; void* bytes; size_t count; int64_t side; bool goes_on; } kw_job;        /* or decodes the next cuts of one that moves */
static kw_job* kw_jobs;                 /* those from `kw_job_first` on wait */
static size_t kw_job_first, kw_job_count, kw_job_room;
static kw_picture_of** kw_watched;
static size_t kw_watched_count, kw_watched_room;
static pthread_cond_t kw_work = PTHREAD_COND_INITIALIZER;
static int kw_painters, kw_idle, kw_working;     /* one more than PAINTERS is there for what has its time */
static double kw_frame_time;                    /* only for the program: all pictures of a frame are of the same moment */
static double kw_wakes = INFINITY;      /* when one of them looks at files again by itself */

static bool kw_is_settled(void) {
    pthread_mutex_lock(&kw_lock);
    bool is = !kw_picture_jobs && !kw_count && kw_waits;
    for (size_t i = 0; i < kw_all_count; i++) is = is && !(kw_all[i]->is_wanted && !kw_all[i]->is_hidden);
    pthread_mutex_unlock(&kw_lock);
    return is;
}
static void kw_say_pictures(void) {
    if (kw_picture_count) fprintf(stderr, "%zu pictures, their textures: %.2f MB, most %.2f MB\n", kw_picture_count, (double)kw_picture_bytes / 1048576, (double)kw_picture_most / 1048576);
}

/* With the lock: nobody needs it any more but maybe the frame that is made now. */
static void kw_let_go(gpu_texture* t) {
    if (!t) return;
    kw_gone = kw_grown(kw_gone, kw_gone_count, &kw_gone_room, sizeof *kw_gone);
    kw_gone[kw_gone_count++] = t;
}
/* With the lock: `e` has this texture from now on. */
static void kw_has_texture(kw_picture_of* e, gpu_texture* t, int64_t side) {
    kw_let_go(e->texture);
    kw_picture_bytes -= e->size;
    e->texture = t;
    e->size = gpu_texture_bytes(t);
    e->side = side;
    kw_picture_bytes += e->size;
    if (kw_picture_bytes > kw_picture_most) kw_picture_most = kw_picture_bytes;
}

/* With the lock: when a picture is another one that can be seen in any window. */
static double kw_change_at(void) {
    double at = INFINITY;
    for (size_t i = 0; i < kw_all_count; i++) at = fmin(at, kw_all[i]->change_at);
    return at;
}
/* From any thread: this window is drawn again. One such event is enough. */
static void kw_push_again(int64_t window) { if (!kw_has_event(EV_AGAIN, window)) kw_push((kw_event){ .kind = EV_AGAIN, .window = window }); }
/* With the lock, which it gives away meanwhile: the windows are drawn again that waited for a cut. */
static void kw_not_late(void) {
    for (;;) {
        kw_win* w = NULL;
        for (size_t i = 0; i < kw_all_count && !w; i++) if (kw_all[i]->is_late) w = kw_all[i];
        if (!w) return;
        w->is_late = false;
        int64_t number = w->number;
        pthread_mutex_unlock(&kw_lock);
        kw_push_again(number);
        pthread_mutex_lock(&kw_lock);
    }
}

/* A texture with smaller ones, for when it is shown smaller. */
static gpu_texture* kw_texture_of(const void* pixels, int w, int h) {
    gpu_texture* t = gpu_texture_new(w, h, GPU_COLOR, GPU_MIPS);
    if (t) gpu_texture_fill(t, 0, 0, w, h, pixels, (size_t)w * 4);
    return t;
}

/* With the lock: how much memory it has now. */
static void kw_moving_has(kw_moving* m, size_t bytes) {
    kw_picture_bytes += bytes - m->bytes;
    m->bytes = bytes;
    if (kw_picture_bytes > kw_picture_most) kw_picture_most = kw_picture_bytes;
}
static size_t kw_canvas_bytes(const film_of* f) { return f->size + (size_t)f->w * (size_t)f->h * 4 * (f->kept ? 2 : 1); }
/* With the lock, and only when it is not busy. */
static void kw_moving_end(kw_picture_of* e) {
    kw_moving* m = e->moving;
    if (!m) return;
    e->moving = NULL;
    kw_moving_has(m, 0);
    for (size_t i = 1; i < m->film->count; i++) kw_let_go(m->cuts[i]);
    film_free(m->film);
    free(m->cuts);
    free(m);
}
/* The texture of a cut, once it is decoded. NULL when there is no memory for it. */
static gpu_texture* kw_cut_texture(film_of* f, size_t i, int64_t side) {
    int w, h;
    film_go_to(f, i);
    uint8_t* pixels = film_shot(f, side, &w, &h);
    gpu_texture* t = pixels ? kw_texture_of(pixels, w, h) : NULL;
    free(pixels);
    return t;
}
/* With the lock: the next cut that has to be decoded, or -1. */
static int64_t kw_cut_missing(const kw_moving* m) {
    const film_of* f = m->film;
    for (size_t k = 0; k <= CUTS_AHEAD && k < f->count; k++) {
        size_t i = (m->wanted + k) % f->count;
        if (i && !m->cuts[i]) return (int64_t)i;
    }
    return -1;
}
/* Decodes what comes next in a picture that moves. */
static void kw_go_ahead(kw_picture_of* e) {
    kw_moving* m = e->moving;
    film_of* f = m->film;
    pthread_mutex_lock(&kw_lock);
    for (int64_t i; (i = kw_cut_missing(m)) >= 0;) {
        int64_t side = e->side;
        pthread_mutex_unlock(&kw_lock);
        gpu_texture* t = kw_cut_texture(f, (size_t)i, side);
        if (!t) { fprintf(stderr, "error: the window has no memory for a picture of %d x %d that moves\n", f->w, f->h); exit(2); }
        pthread_mutex_lock(&kw_lock);
        m->cuts[i] = t;
        size_t bytes = kw_canvas_bytes(f);
        for (size_t k = 1; k < f->count; k++) {
            /* Those that were shown go, but for the one that is shown now. */
            if (m->cuts[k] && !m->keeps_all && k != m->shown && (k + f->count - m->wanted) % f->count > CUTS_AHEAD) { kw_let_go(m->cuts[k]); m->cuts[k] = NULL; }
            if (m->cuts[k]) bytes += gpu_texture_bytes(m->cuts[k]);
        }
        kw_moving_has(m, bytes);
        bool is_late = (size_t)i == m->wanted && m->shown != m->wanted;
        pthread_cond_broadcast(&kw_drawn);
        if (is_late) kw_not_late();
    }
    e->is_busy = false;
    kw_picture_jobs--;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
}

/* All of a file that can be one that moves, or NULL. Of a PNG the start says it, but only behind what else is there. */
static uint8_t* kw_read_film(int file, off_t length, size_t* count) {
    uint8_t start[4096];
    ssize_t n = pread(file, start, sizeof start, 0);
    if (n < 0 || !film_begins(start, (size_t)n) || length > 1 << 30) return NULL;
    uint8_t* all = malloc((size_t)length);
    size_t has = 0;
    while (all && has < (size_t)length && (n = pread(file, all + has, (size_t)length - has, (off_t)has)) > 0) has += (size_t)n;
    *count = has;
    return all;
}

static void kw_loaded(void) {
    /* One event is enough for many. */
    if (!kw_has_event(EV_PICTURE, -1)) kw_push((kw_event){ .kind = EV_PICTURE });
    /* The event is there before it counts as done, for `kw_is_settled`. */
    pthread_mutex_lock(&kw_lock);
    kw_picture_jobs--;
    pthread_mutex_unlock(&kw_lock);
}
/* The end of `kw_load` for one that moves. When it is only larger than before, it goes on from where it is. */
static void kw_load_moving(kw_job job, film_of* film, const struct stat* s) {
    kw_picture_of* e = job.of;
    kw_moving* m = calloc(1, sizeof *m);
    gpu_texture* first = kw_cut_texture(film, 0, job.side);
    if (!m || !first || !(m->cuts = calloc(film->count, sizeof *m->cuts))) { fprintf(stderr, "error: the window has no memory for a picture of %d x %d that moves\n", film->w, film->h); exit(2); }
    /* The rest may be good, but then somebody has to know why the picture is empty. */
    if (film->why && !e->moving) fprintf(stderr, "cannot show the picture %s: %s\n", e->is_file ? e->name : "of a program", film->why);
    m->film = film;
    m->start = -1;
    m->keeps_all = gpu_texture_bytes(first) * film->count <= CUTS_KEPT;
    pthread_mutex_lock(&kw_lock);
    kw_moving* old = e->moving;
    bool is_same = old && old->film->count == film->count && (!e->is_file || (e->time.tv_sec == s->st_mtim.tv_sec && e->time.tv_nsec == s->st_mtim.tv_nsec && e->length == s->st_size));
    if (is_same) { m->start = old->start; m->wanted = m->shown = old->wanted; }
    size_t now = m->wanted;
    pthread_mutex_unlock(&kw_lock);
    if (now) m->cuts[now] = kw_cut_texture(film, now, job.side);
    if (!m->cuts[now]) m->shown = 0;
    pthread_mutex_lock(&kw_lock);
    kw_moving_end(e);
    kw_has_texture(e, first, kw_least(job.side, kw_most(film->w, film->h)));
    e->moving = m;
    kw_moving_has(m, kw_canvas_bytes(film) + (m->cuts[now] ? gpu_texture_bytes(m->cuts[now]) : 0));
    e->wide = film->w;
    e->high = film->h;
    e->is_bad = e->is_busy = false;
    e->time = s->st_mtim;
    e->length = s->st_size;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
    kw_loaded();
}

/* Puts what is in the file or the bytes into its picture: how large it is, and with a `side` its texture,
   whose longer side is at most that. */
static void kw_load(kw_job job) {
    kw_picture_of* e = job.of;
    const char* why = NULL;
    struct stat s = { 0 };
    film_of* film = NULL;
    if (e->is_file) {
        /* Something else than a file could let this wait for ever. */
        int f = open(e->name, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
        if (f < 0 || fstat(f, &s)) why = strerror(errno);
        else if (!S_ISREG(s.st_mode)) why = "it is no file";
        else if (job.side > 0) {
            size_t count = 0;
            uint8_t* all = kw_read_film(f, s.st_size, &count);
            if (all && !(film = film_open(all, count))) free(all);
        }
        if (f >= 0) close(f);
        if (why) memset(&s, 0, sizeof s);
    }
    if (!e->is_file && job.side > 0 && (film = film_open(job.bytes, job.count))) job.bytes = NULL;
    if (film) { kw_load_moving(job, film, &s); return; }
    sys_picture p = { 0 };
    if (!why) why = sys_decode(e->is_file ? e->name : NULL, job.bytes, job.count, kw_least(job.side, MOST_PIXELS), &p);
    free(job.bytes);
    if (!why && (p.w <= 0 || p.h <= 0 || (job.side > 0 && !p.pixels))) why = "it is no picture that this system knows";
    if (!why && (p.w > INT32_MAX || p.h > INT32_MAX)) why = "it is too large";
    gpu_texture* texture = !why && p.pixels ? kw_texture_of(p.pixels, p.pw, p.ph) : NULL;
    if (!why && p.pixels && !texture) why = "there is no memory for it";
    free(p.pixels);
    bool is_new = !why;
    char* said = NULL;
    pthread_mutex_lock(&kw_lock);
    if (why && !e->texture) {
        if (!e->is_bad) said = strdup(e->is_file ? e->name : "of a program");
        e->is_bad = true;
    } else if (!why) {
        /* While a program writes it again, the old one stays. */
        e->is_bad = false;
        e->wide = p.w;
        e->high = p.h;
        if (texture) { kw_moving_end(e); kw_has_texture(e, texture, kw_least(job.side, kw_most(p.w, p.h))); }
    }
    e->time = s.st_mtim;
    e->length = s.st_size;
    e->is_busy = false;
    pthread_mutex_unlock(&kw_lock);
    if (said) fprintf(stderr, "cannot show the picture %s: %s\n", said, why);
    free(said);
    if (is_new) { kw_loaded(); return; }
    pthread_mutex_lock(&kw_lock);
    kw_picture_jobs--;
    pthread_mutex_unlock(&kw_lock);
}

/* With the lock: somebody has to do what is there to do. */
static void* kw_paint(void* of);
static void kw_wake(void) {
    if (kw_idle) { pthread_cond_signal(&kw_work); return; }
    if (kw_painters > PAINTERS) return;
    pthread_attr_t how;
    pthread_t t;
    pthread_attr_init(&how);
    pthread_attr_setdetachstate(&how, PTHREAD_CREATE_DETACHED);
#ifdef __APPLE__
    pthread_attr_set_qos_class_np(&how, QOS_CLASS_USER_INITIATED, 0);
#endif
    if (!pthread_create(&t, &how, kw_paint, NULL)) kw_painters++;
    else if (!kw_painters) { fprintf(stderr, "error: the window cannot start a thread for its pictures\n"); exit(2); }
    pthread_attr_destroy(&how);
}

static void kw_start_job(kw_job job) {
    job.of->is_busy = true;
    kw_picture_jobs++;
    if (kw_job_first && kw_job_count == kw_job_room) {
        kw_job_count -= kw_job_first;
        memmove(kw_jobs, kw_jobs + kw_job_first, kw_job_count * sizeof *kw_jobs);
        kw_job_first = 0;
    }
    kw_jobs = kw_grown(kw_jobs, kw_job_count, &kw_job_room, sizeof *kw_jobs);
    kw_jobs[kw_job_count++] = job;
    kw_wake();
}
static void kw_start_load(kw_picture_of* e, void* bytes, size_t count, int64_t side) { kw_start_job((kw_job){ e, bytes, count, side, false }); }

/* With the lock: whether the file is another one by now is asked some time later, at most four times in
   a second and only while it is shown. */
static void kw_watch(kw_picture_of* e) {
    if (!e->is_file || e->is_watched) return;
    e->is_watched = true;
    e->look_at = fmin(fmax(e->looked + 0.25, kw_real_clock()), kw_real_clock() + 0.25);
    kw_watched = kw_grown(kw_watched, kw_watched_count, &kw_watched_room, sizeof *kw_watched);
    kw_watched[kw_watched_count++] = e;
    if (e->look_at >= kw_wakes) return;
    /* Whoever sleeps until later has to know. */
    if (kw_wakes < INFINITY) pthread_cond_broadcast(&kw_work); else kw_wake();
}
/* With the lock, which it gives away meanwhile. */
static void kw_look_at(kw_picture_of* e) {
    pthread_mutex_unlock(&kw_lock);
    struct stat s;
    if (stat(e->name, &s) || !S_ISREG(s.st_mode)) memset(&s, 0, sizeof s);
    pthread_mutex_lock(&kw_lock);
    e->looked = kw_real_clock();
    e->is_watched = false;
    bool is_other = s.st_mtim.tv_sec != e->time.tv_sec || s.st_mtim.tv_nsec != e->time.tv_nsec || s.st_size != e->length;
    if (is_other && !e->is_busy) kw_start_load(e, NULL, 0, e->side);
}

/* What each of these threads does. One of those that sleep wakes up for the next file to look at. */
static void* kw_paint(void* of) {
    pthread_mutex_lock(&kw_lock);
    for (;;) {
        double change = kw_change_at(), now = kw_watched_count || change < INFINITY ? kw_real_clock() : 0, next = change;
        if (change <= now) {
            int64_t number = 0;
            for (size_t i = 0; i < kw_all_count; i++) if (kw_all[i]->change_at == change) { kw_all[i]->change_at = INFINITY; number = kw_all[i]->number; break; }
            pthread_mutex_unlock(&kw_lock);
            kw_push_again(number);
            pthread_mutex_lock(&kw_lock);
            continue;
        }
        kw_picture_of* look = NULL;
        for (size_t i = 0; i < kw_watched_count && !look; i++) {
            if (kw_watched[i]->look_at <= now) { look = kw_watched[i]; kw_watched[i] = kw_watched[--kw_watched_count]; }
            else next = fmin(next, kw_watched[i]->look_at);
        }
        kw_job job = { 0 };
        if (!look && kw_job_first < kw_job_count && kw_working < PAINTERS) {
            job = kw_jobs[kw_job_first++];
            if (kw_job_first == kw_job_count) kw_job_first = kw_job_count = 0;
        }
        if (look || job.of) {
            /* Somebody else for the rest. */
            kw_working++;
            if (kw_job_first < kw_job_count || ((kw_watched_count || change < INFINITY) && kw_wakes == INFINITY)) kw_wake();
            if (look) { kw_look_at(look); kw_working--; continue; }
            pthread_mutex_unlock(&kw_lock);
            if (job.goes_on) kw_go_ahead(job.of); else kw_load(job);
            pthread_mutex_lock(&kw_lock);
            kw_working--;
            continue;
        }
        kw_idle++;
        if (next < kw_wakes) {
            struct timespec until = kw_until(next - now);
            kw_wakes = next;
            pthread_cond_timedwait(&kw_work, &kw_lock, &until);
            if (kw_wakes == next) kw_wakes = INFINITY;
        } else pthread_cond_wait(&kw_work, &kw_lock);
        kw_idle--;
    }
    return of;
}

static size_t kw_picture_slot(const char* name, size_t n, bool is_file) {
    uint64_t h = 1469598103934665603ull + is_file;
    for (size_t i = 0; i < n; i++) h = (h ^ (unsigned char)name[i]) * 1099511628211ull;
    size_t i = (h ^ h >> 32) & (kw_picture_room - 1);
    for (; kw_pictures[i]; i = (i + 1) & (kw_picture_room - 1)) {
        kw_picture_of* e = kw_pictures[i];
        if (e->name_length == n && e->is_file == is_file && !memcmp(e->name, name, n)) break;
    }
    return i;
}
static kw_picture_of* kw_picture_named(const char* name, size_t n, bool is_file) {
    size_t at = kw_picture_slot(name, n, is_file);
    if (kw_pictures[at]) return kw_pictures[at];
    if (kw_picture_count * 2 >= kw_picture_room) {
        kw_picture_of** old = kw_pictures;
        size_t room = kw_picture_room;
        kw_picture_room *= 2;
        kw_pictures = calloc(kw_picture_room, sizeof *kw_pictures);
        if (!kw_pictures) abort();
        for (size_t i = 0; i < room; i++) if (old[i]) kw_pictures[kw_picture_slot(old[i]->name, old[i]->name_length, old[i]->is_file)] = old[i];
        free(old);
        at = kw_picture_slot(name, n, is_file);
    }
    kw_picture_of* e = calloc(1, sizeof *e);
    if (!e || !(e->name = malloc(n + 1))) abort();
    memcpy(e->name, name, n);
    e->name[n] = 0;
    e->name_length = n;
    e->is_file = is_file;
    e->used = kw_picture_frame;
    kw_picture_count++;
    return kw_pictures[at] = e;
}
/* The path of a file, or with an `ident` bytes. */
static kw_picture_of* kw_picture_for(const char* p, int64_t n, int64_t ident) {
    char name[32];
    if (!ident) return kw_picture_named(p, (size_t)n, true);
    return kw_picture_named(name, (size_t)snprintf(name, sizeof name, "%lld", (long long)ident), false);
}
/* With the lock. */
static void kw_load_from(kw_picture_of* e, const char* p, int64_t n, int64_t side) {
    void* bytes = NULL;
    if (!e->is_file) {
        bytes = malloc((size_t)n);
        if (!bytes) abort();
        memcpy(bytes, p, (size_t)n);
    }
    kw_start_load(e, bytes, bytes ? (size_t)n : 0, side);
}

/* The path of a file, or with an `ident` its bytes: how wide it is times 2^32, and how high, or 0
   until an event says that somebody knows. */
int64_t kw_picture_size(const char* p, int64_t n, int64_t ident) {
    if (!n) return 0;
    kw_picture_of* e = kw_picture_for(p, n, ident);
    pthread_mutex_lock(&kw_lock);
    if (!e->wide && !e->is_bad && !e->is_busy) kw_load_from(e, p, n, 0);
    int64_t size = e->wide << 32 | e->high;
    pthread_mutex_unlock(&kw_lock);
    return size;
}

/* The first photo at this shape or after it. */
static size_t kw_photo_from(size_t shape) {
    size_t a = 0, b = kw_photo_count;
    while (a < b) { size_t m = (a + b) / 2; if (kw_photos[m].shape < shape) a = m + 1; else b = m; }
    return a;
}

/* With the lock: what is shown of a picture that moves, and when that is another one. */
static gpu_texture* kw_moving_now(kw_picture_of* e, double* change) {
    if (kw_less_motion) { e->moving->start = -1; e->moving->wanted = e->moving->shown = 0; return e->texture; }
    for (;;) {
        kw_moving* m = e->moving;
        if (!m) return e->texture;
        if (m->start < 0) m->start = kw_frame_time;
        int64_t next;
        m->wanted = film_at(m->film, llround(fmax(kw_frame_time - m->start, 0) * 1e6), &next);
        if (next >= 0) *change = m->start + (double)next / 1e6;
        if (!e->is_busy && kw_cut_missing(m) >= 0) kw_start_job((kw_job){ .of = e, .goes_on = true });
        if (!m->wanted || m->cuts[m->wanted]) m->shown = m->wanted; else kw_on->is_late = true;
        /* In a test the time stands still until it is there. */
        if (m->shown == m->wanted || kw_stopped_at <= 0 || !e->is_busy) return m->shown ? m->cuts[m->shown] : e->texture;
        pthread_cond_wait(&kw_drawn, &kw_lock);
    }
}

/* This frame shows it. The window may stand still for long while others are drawn, so it is remembered for the next `kw_drop_pictures`. */
static void kw_uses(kw_picture_of* e) {
    e->used = kw_picture_frame;
    kw_on->seen = kw_grown(kw_on->seen, kw_on->seen_count, &kw_on->seen_room, sizeof *kw_on->seen);
    kw_on->seen[kw_on->seen_count++] = e;
}

/* Draws `t` into `whole`, but only what is within `room`, whose corners are round. */
static void kw_photo(gpu_texture* t, kw_v4 whole, kw_v4 room, kw_v4 radius, double change) {
    float x = fmaxf(whole.x, room.x), y = fmaxf(whole.y, room.y), r = fminf(whole.x + whole.z, room.x + room.z), b = fminf(whole.y + whole.w, room.y + room.w);
    if (r <= x || b <= y) return;
    kw_photos = kw_grown(kw_photos, kw_photo_count, &kw_photo_room, sizeof *kw_photos);
    kw_photos[kw_photo_count++] = (kw_photo_of){ t, kw_shape_count, kw_in, change, 0 };
    kw_shape* s = kw_add(SH_PHOTO);
    s->box = (kw_v4){ x, y, r - x, b - y };
    s->uv = (kw_v4){ (x - whole.x) / whole.z, (y - whole.y) / whole.w, (r - whole.x) / whole.z, (b - whole.y) / whole.w };
    s->sides[0] = room;
    s->radius = kw_corners(radius, room);
    s->color.w = kw_opacity;
}

/* The texture of a picture that is shown with this size, or NULL if it is still on its way or cannot be seen. */
static gpu_texture* kw_picture_now(const char* p, int64_t n, int64_t ident, kw_v4 size, bool is_seen, double* change) {
    kw_picture_of* e = kw_picture_for(p, n, ident);
    kw_uses(e);
    /* One size for many, so that not each step of a window that gets larger decodes it again. */
    int64_t side = 64;
    while ((float)side < fmaxf(size.z, size.w) && side < MOST_PIXELS) side *= 2;
    pthread_mutex_lock(&kw_lock);
    kw_watch(e);
    *change = INFINITY;
    gpu_texture* t = e->moving && is_seen ? kw_moving_now(e, change) : e->texture;
    bool is_small = e->side < (e->wide ? kw_least(side, kw_most(e->wide, e->high)) : side);
    if (is_seen && is_small && !e->is_busy && !e->is_bad) kw_load_from(e, p, n, side);
    pthread_mutex_unlock(&kw_lock);
    return is_seen ? t : NULL;
}

/* A picture that is `wide` and `high`, of which can be seen what is in the box `x` `y` `w` `h`. That
   has the corners that were said before. */
void kw_picture(const char* p, int64_t n, int64_t ident, int64_t x, int64_t y, int64_t w, int64_t h, int64_t left, int64_t top, int64_t wide, int64_t high) {
    if (!n) return;
    kw_v4 whole = kw_box(left, top, wide, high), room = kw_box(x, y, w, h);
    double change;
    gpu_texture* t = kw_picture_now(p, n, ident, whole, whole.z >= 1 && whole.w >= 1 && room.z >= 1 && room.w >= 1, &change);
    if (t) kw_photo(t, whole, room, kw_next_radius, change);
}

/* A picture as the background of a box, with the corners and the place that were said before. */
void kw_tiles(const char* p, int64_t n, int64_t ident, int64_t x, int64_t y, int64_t w, int64_t h) {
    kw_v4 room = kw_box(x, y, w, h);
    double change;
    gpu_texture* t = n ? kw_picture_now(p, n, ident, kw_next_tile, kw_next_tile.z > 0 && kw_next_tile.w > 0 && room.z >= 1 && room.w >= 1, &change) : NULL;
    if (!t) { kw_has_tile = false; return; }
    kw_photos = kw_grown(kw_photos, kw_photo_count, &kw_photo_room, sizeof *kw_photos);
    kw_photos[kw_photo_count++] = (kw_photo_of){ t, kw_shape_count, kw_in, change, 0 };
    kw_shape* s = kw_add(SH_TILES);
    s->box = room;
    s->radius = kw_corners(kw_next_radius, room);
    s->color.w = kw_opacity;
    kw_put_tile(s);
}

static int kw_by_use(const void* a, const void* b) { int64_t x = (*(kw_picture_of* const*)a)->used, y = (*(kw_picture_of* const*)b)->used; return x < y ? -1 : x > y; }
/* Between two frames: pictures that were not shown for a while go, the oldest first, when all
   together have too much. */
static void kw_drop_pictures(void) {
    pthread_mutex_lock(&kw_lock);
    bool is_full = kw_picture_bytes > PICTURES_KEPT;
    pthread_mutex_unlock(&kw_lock);
    if (!is_full && kw_picture_count <= PICTURES_KNOWN) return;
    for (size_t i = 0; i < kw_all_count; i++) for (size_t k = 0; k < kw_all[i]->seen_count; k++) kw_all[i]->seen[k]->used = kw_picture_frame;
    size_t count = 0, all_count = kw_picture_count;
    kw_picture_of** all = malloc(all_count * sizeof *all);
    if (!all) abort();
    for (size_t i = 0; i < kw_picture_room; i++) if (kw_pictures[i]) all[count++] = kw_pictures[i];
    qsort(all, count, sizeof *all, kw_by_use);
    pthread_mutex_lock(&kw_lock);
    for (size_t i = 0; i < all_count; i++) {
        kw_picture_of* e = all[i];
        bool is_known_too_long = kw_picture_count > PICTURES_KNOWN;
        if (e->used >= kw_picture_frame - 2 || (kw_picture_bytes <= PICTURES_KEPT && !is_known_too_long)) break;
        if (e->is_busy) continue;
        kw_moving_end(e);
        if (e->texture) gpu_texture_free(e->texture);
        kw_picture_bytes -= e->size;
        e->size = 0;
        e->side = 0;
        e->texture = NULL;
        if (!is_known_too_long || e->is_watched) continue;
        free(e->name);
        free(e);
        all[i] = NULL;
        kw_picture_count--;
    }
    pthread_mutex_unlock(&kw_lock);
    if (kw_picture_count < all_count) {
        memset(kw_pictures, 0, kw_picture_room * sizeof *kw_pictures);
        for (size_t i = 0; i < all_count; i++) if (all[i]) kw_pictures[kw_picture_slot(all[i]->name, all[i]->name_length, all[i]->is_file)] = all[i];
    }
    free(all);
}

/* ---- Icons: numbers as `src/ui/svg.rs` writes them. */
static int64_t* kw_icon_numbers;
static size_t* kw_icon_at;              /* where each begins, behind how many it has */
static int64_t kw_icon_count;
void kw_icons(const char* p, int64_t n) {
    size_t count = 1;
    for (int64_t i = 0; i < n; i++) count += p[i] == ' ';
    char* text = malloc((size_t)n + 1);
    kw_icon_numbers = malloc(count * sizeof *kw_icon_numbers);
    if (!text || !kw_icon_numbers) abort();
    memcpy(text, p, (size_t)n);
    text[n] = 0;
    char* at = text;
    for (size_t i = 0; i < count; i++) kw_icon_numbers[i] = strtoll(at, &at, 10);
    free(text);
    kw_icon_count = kw_icon_numbers[0];
    kw_icon_at = calloc((size_t)kw_icon_count + 1, sizeof *kw_icon_at);
    if (!kw_icon_at) abort();
    size_t next = 1;
    for (int64_t i = 0; i < kw_icon_count; i++) { kw_icon_at[i] = next + 1; next += (size_t)kw_icon_numbers[next] + 1; }
}

/* As large as there is room, in the middle of the box, on whole pixels. */
void kw_icon(int64_t icon, int64_t x, int64_t y, int64_t w, int64_t h, int64_t color) {
    if (icon < 0 || icon >= kw_icon_count) return;
    const int64_t* v = kw_icon_numbers + kw_icon_at[icon];
    kw_v4 room = kw_box(x, y, w, h);
    float by = fminf(room.z / (float)v[0], room.w / (float)v[1]);
    float wide = roundf((float)v[0] * by), high = roundf((float)v[1] * by);
    if (!(wide >= 1 && high >= 1)) return;
    kw_v4 box = { room.x + roundf((room.z - wide) / 2), room.y + roundf((room.w - high) / 2), wide, high };
    if (box.y > kw_clip.w || box.y + high < kw_clip.y || box.x > kw_clip.z || box.x + wide < kw_clip.x) return;
    bool has_color = v[2];
    /* A large one has a texture for itself, or a few of them would fill the sheet. */
    if (wide > 512 || high > 512) {
        float less = fminf(1, MOST_PIXELS / fmaxf(wide, high));
        int pw = (int)fmaxf(wide * less, 1), ph = (int)fmaxf(high * less, 1);
        char name[96];
        kw_picture_of* e = kw_picture_named(name, (size_t)snprintf(name, sizeof name, "%lld %d %d %llx", (long long)icon, pw, ph, (unsigned long long)color), false);
        kw_uses(e);
        /* Nobody else has a texture for it, so that needs no lock. */
        if (!e->texture) {
            uint8_t* pixels = calloc((size_t)pw * (size_t)ph, 4);
            if (!pixels) return;
            sys_icon(pixels, pw, ph, true, v, color);
            gpu_texture* t = kw_texture_of(pixels, pw, ph);
            free(pixels);
            if (!t) return;
            pthread_mutex_lock(&kw_lock);
            kw_has_texture(e, t, 0);
            pthread_mutex_unlock(&kw_lock);
        }
        kw_photo(e->texture, box, box, kw_nothing, INFINITY);
        return;
    }
    /* An odd number, which is no font. One with colors of its own is another one for each color of the text. */
    uint64_t key[2] = { (has_color ? (uint64_t)color << 32 : 0) | (uint64_t)icon << 1 | 1, (uint64_t)wide << 32 | (uint64_t)high };
    const kw_glyph* g = &kw_glyphs[kw_slot(key)];
    if (!g->is_used) {
        int iw = (int)wide, ih = (int)high;
        uint8_t* pixels = calloc((size_t)iw * (size_t)ih, has_color ? 4 : 1);
        if (!pixels) abort();
        sys_icon(pixels, iw, ih, has_color, v, has_color ? color : 0xff);
        kw_glyph n = { .key = { key[0], key[1] }, .has_color = has_color, .is_used = true };
        kw_put_on(&n, pixels, iw, ih);
        free(pixels);
        g = kw_keep_glyph(&n);
    }
    kw_add_from(g, box.x, box.y, kw_rgba(has_color ? 0xffffffff : color));
}

/* ---- Frames. */
/* The first pixels of a texture. */
typedef struct { int texture; int w, h; } kw_image;
static kw_v4 kw_part(gpu_texture* t, kw_v4 box) { float w = (float)gpu_texture_width(t), h = (float)gpu_texture_height(t); return (kw_v4){ box.x / w, box.y / h, box.z / w, box.w / h }; }
static kw_v4 kw_part_of(kw_image a) { return kw_part(kw_texture(a.texture), (kw_v4){ 0, 0, (float)a.w, (float)a.h }); }

/* Draws the part `uv` of `from` over the first pixels of `to`. */
static void kw_pass(gpu_texture* from, kw_v4 uv, gpu_texture* shade, kw_image to, kw_v4 more, kw_v4 radius, const kw_filter* filters, int count) {
    float w = (float)to.w, h = (float)to.h, x = 0.5f / (float)gpu_texture_width(from), y = 0.5f / (float)gpu_texture_height(from);
    kw_put s = { .matrix = kw_identity, .box = { 0, 0, w, h }, .uv = uv, .view = { 0, 0, w, h }, .clip = { uv.x + x, uv.y + y, uv.z - x, uv.w - y }, .more = more, .radius = radius };
    if (more.x == 0) s.radius.x = (float)count;
    for (int i = 0; i < count; i++) s.filters[i] = filters[i];
    gpu_pass(kw_texture(to.texture), to.w, to.h, &kw_nothing);
    gpu_put(PUT_PASS, &s, from, shade);
    gpu_pass_end();
}

/* `from` blurred, where `w` and `h` are the size of its part `uv`. A wide blur is done in a smaller
   picture, which nobody can see in the end. */
static kw_image kw_blurred(gpu_texture* from, kw_v4 uv, int w, int h, float sigma) {
    kw_image a = { -1, w, h };
    while (sigma > 5 && a.w > 8 && a.h > 8) {
        kw_image b = { kw_take((a.w + 1) / 2, (a.h + 1) / 2, true), (a.w + 1) / 2, (a.h + 1) / 2 };
        kw_pass(a.texture < 0 ? from : kw_texture(a.texture), uv, NULL, b, kw_nothing, kw_nothing, NULL, 0);
        kw_give_back(a.texture);
        a = b;
        uv = kw_part_of(a);
        sigma /= 2;
    }
    for (int i = 0; i < 2; i++) {
        gpu_texture* t = a.texture < 0 ? from : kw_texture(a.texture);
        kw_image b = { kw_take(a.w, a.h, true), a.w, a.h };
        kw_pass(t, uv, NULL, b, (kw_v4){ 1, i ? 0 : 1.0f / (float)gpu_texture_width(t), i ? 1.0f / (float)gpu_texture_height(t) : 0, fmaxf(sigma, 0.05f) }, kw_nothing, NULL, 0);
        kw_give_back(a.texture);
        a = b;
        uv = kw_part_of(a);
    }
    return a;
}

/* Does what `filters` say with the first pixels of a texture, and gives that back. Colors that are
   changed last are left for who puts it down: these are the filters from `pending` on. */
static kw_image kw_filtered(kw_image a, const kw_filter* filters, int count, float px, int* pending) {
    int w = a.w, h = a.h, from = 0;
    for (int i = 0; i < count; i++) {
        kw_v4 f = filters[i].what;
        if (f.x != 1 && f.x != 10) continue;
        if (i > from || (f.x == 10 && a.w != w)) {
            kw_image b = { kw_take(w, h, true), w, h };
            kw_pass(kw_texture(a.texture), kw_part_of(a), NULL, b, kw_nothing, kw_nothing, filters + from, i - from);
            kw_give_back(a.texture);
            a = b;
        }
        from = i + 1;
        float sigma = f.y * px * (float)a.w / (float)w;
        kw_v4 uv = kw_part_of(a);
        kw_image b = kw_blurred(kw_texture(a.texture), uv, a.w, a.h, sigma);
        if (f.x == 10) {
            kw_image out = { kw_take(w, h, true), w, h };
            gpu_texture* t = kw_texture(a.texture);
            kw_v4 more = { 2, f.z * px / (float)gpu_texture_width(t), f.w * px / (float)gpu_texture_height(t), 0 };
            kw_pass(t, uv, kw_texture(b.texture), out, more, kw_part_of(b), filters + i, 1);
            kw_give_back(b.texture);
            b = out;
        }
        kw_give_back(a.texture);
        a = b;
    }
    *pending = from;
    return a;
}

static uint64_t kw_mixed(uint64_t h, const void* p, size_t n) {
    for (size_t i = 0; i + 4 <= n; i += 4) {
        uint32_t w;
        memcpy(&w, (const char*)p + i, 4);
        h = (h ^ w) * 0x9E3779B97F4A7C15ull;
        h ^= h >> 32;
    }
    return h;
}
static uint64_t kw_mixed_shape(uint64_t h, size_t j) {
    /* Where the colors of a gradient are in this frame says nothing, but they do. */
    kw_shape s = kw_shapes[j];
    size_t from = (size_t)s.from.x, count = (size_t)s.more.w;
    s.from.x = 0;
    h = kw_mixed(h, &s, sizeof s);
    return count ? kw_mixed(h, kw_stops + from, count * sizeof *kw_stops) : h;
}
/* A number for all that layer `i` draws, or 0 when that depends on what is behind it. */
static uint64_t kw_key(int i) {
    kw_layer_of* l = &kw_layers[i];
    uint64_t h = kw_mixed(1469598103934665603ull, &l->box, sizeof l->box);
    float px = (float)l->px;
    h = kw_mixed(kw_mixed(h, &px, sizeof px), l->filters, (size_t)l->filter_count * sizeof *l->filters);
    if (l->mask) h = kw_mixed_shape(h, l->mask - 1);
    for (size_t k = 0; k < l->ops.count; k++) {
        kw_op o = l->ops.all[k];
        if (o.kind == OP_GLASS) return 0;
        if (o.cut) h = kw_mixed(h, kw_cuts[o.cut - 1].lines, (size_t)kw_cuts[o.cut - 1].count * sizeof(kw_v4));
        if (o.kind == OP_LAYER) {
            kw_layer_of* c = &kw_layers[o.at];
            uint64_t in = kw_key((int)o.at);
            if (!in) return 0;
            h = kw_mixed(kw_mixed(h, &in, sizeof in), &c->matrix, sizeof c->matrix);
            h = kw_mixed(kw_mixed(h, &c->clip, sizeof c->clip), &c->clip_radius, sizeof c->clip_radius);
            h = kw_mixed(kw_mixed(h, &c->opacity, sizeof c->opacity), &c->blend, sizeof c->blend);
            continue;
        }
        for (size_t j = o.at; j < o.at + o.count; j++) {
            h = kw_mixed_shape(h, j);
            if (kw_shapes[j].more.x == SH_PHOTO || kw_shapes[j].more.x == SH_DRAWN || kw_shapes[j].more.x == SH_TILES) { size_t p = kw_photo_from(j); if (p < kw_photo_count && kw_photos[p].shape == j) { uint64_t t = kw_photos[p].key ? kw_photos[p].key : gpu_texture_number(kw_photos[p].texture); h = kw_mixed(h, &t, sizeof t); } }
        }
    }
    return h ? h : 1;
}

/* The shapes from `from` on and before `to`. Where a photo or a mask needs another texture it begins anew. */
static void kw_draw_shapes(size_t from, size_t to, const kw_v4* view) {
    gpu_texture* photo = NULL;
    for (size_t i = kw_photo_from(from); from < to; i++) {
        while (i < kw_photo_count && kw_photos[i].shape < to && kw_photos[i].texture == photo) i++;
        size_t at = i < kw_photo_count && kw_photos[i].shape < to ? kw_photos[i].shape : to;
        if (at > from) gpu_shapes(from, at - from, view, kw_sheets[0].texture, kw_sheets[1].texture, photo);
        if (at < to) photo = kw_photos[i].texture;
        from = at;
    }
}

/* How much is left of each pixel of a layer or a pane that has a `clip-path`: the first `w` x `h` pixels of its box. */
static kw_image kw_mask_of(size_t mask, int w, int h) {
    kw_v4 b = kw_shapes[mask - 1].box, view = { b.x, b.y, (float)w, (float)h };
    kw_image m = { kw_take(w, h, false), w, h };
    gpu_pass(kw_texture(m.texture), w, h, &kw_nothing);
    kw_draw_shapes(mask - 1, mask, &view);
    gpu_pass_end();
    return m;
}
static kw_image kw_masked(kw_image a, size_t mask, int w, int h) {
    kw_image m = kw_mask_of(mask, w, h), b = { kw_take(w, h, false), w, h };
    kw_pass(kw_texture(a.texture), kw_part_of(a), kw_texture(m.texture), b, (kw_v4){ 3, 0, 0, 0 }, kw_part_of(m), NULL, 0);
    kw_give_back(a.texture);
    kw_give_back(m.texture);
    return b;
}

/* Gives `s` the lines that cut it, for places in there, of which there are `scale` for a pixel around it. */
static void kw_add_cuts(kw_put* s, size_t cut, double scale) {
    if (!cut) return;
    const kw_cut_of* c = &kw_cuts[cut - 1];
    float by = (float)(1 / scale);
    for (int i = 0; i < c->count; i++) s->cuts[i] = (kw_v4){ c->lines[i].x * by, c->lines[i].y * by, c->lines[i].z, c->lines[i].w };
}

/* A copy of what is in `target` by now, as far as it is in `box` of the layer, or none. It is made between two passes. `b` says which part it is. */
static bool kw_copy_behind(gpu_texture* target, float x, float y, int w, int h, kw_v4 box, kw_v4* b, kw_image* a) {
    *b = kw_wider(kw_within(box, (kw_v4){ x, y, x + (float)w, y + (float)h }), 0);
    if (kw_is_empty(*b)) return false;
    gpu_pass_end();
    *a = (kw_image){ 0, (int)(b->z - b->x), (int)(b->w - b->y) };
    a->texture = kw_take(a->w, a->h, false);
    kw_pass(target, kw_part(target, (kw_v4){ b->x - x, b->y - y, b->z - x, b->w - y }), NULL, *a, kw_nothing, kw_nothing, NULL, 0);
    return true;
}

/* Draws layer `i` into `target`, whose first pixel is at `x`, `y` of the layer. */
static void kw_encode(int i, gpu_texture* target, float x, float y, int w, int h, const kw_v4* clear) {
    kw_layer_of* l = &kw_layers[i];
    /* First what is put into it, so that it is drawn in as few passes as can be. */
    for (size_t k = 0; k < l->ops.count; k++) {
        if (l->ops.all[k].kind != OP_LAYER) continue;
        int in = (int)l->ops.all[k].at;
        kw_layer_of* o = &kw_layers[in];
        if (o->texture >= 0) continue;
        /* No texture can be larger. What is beyond that is left out. */
        o->box.z = fminf(o->box.z, o->box.x + MOST_PIXELS);
        o->box.w = fminf(o->box.w, o->box.y + MOST_PIXELS);
        uint64_t key = kw_key(in);
        int kept = -1;
        for (size_t j = 0; key && j < kw_target_count; j++) if (kw_targets[j].key == key && !kw_targets[j].is_used && kw_targets[j].texture) kept = (int)j;
        if (kept >= 0) {
            kw_target* t = &kw_targets[kept];
            t->is_used = true;
            t->last = kw_frame_number;
            t->window = kw_on->number;
            t->window_last = kw_on->frames;
            o->pending = o->filter_count;
            while (o->pending > 0 && o->filters[o->pending - 1].what.x != 1 && o->filters[o->pending - 1].what.x != 10) o->pending--;
            o->texture = kept;
            o->uv = kw_part_of((kw_image){ kept, t->w, t->h });
            continue;
        }
        kw_image a = { 0, (int)(o->box.z - o->box.x), (int)(o->box.w - o->box.y) };
        a.texture = kw_take(a.w, a.h, false);
        kw_encode(in, kw_texture(a.texture), o->box.x, o->box.y, a.w, a.h, &kw_nothing);
        int all_w = a.w, all_h = a.h;
        a = kw_filtered(a, o->filters, o->filter_count, (float)o->px, &o->pending);
        if (o->mask) a = kw_masked(a, o->mask, all_w, all_h);
        o->texture = a.texture;
        kw_target* t = &kw_targets[a.texture];
        t->key = key;
        t->window = kw_on->number;
        t->window_last = kw_on->frames;
        t->w = a.w;
        t->h = a.h;
        o->uv = kw_part_of(a);
    }
    kw_v4 view = { x, y, (float)w, (float)h };
    gpu_pass(target, w, h, clear);
    for (size_t k = 0; k < l->ops.count; k++) {
        kw_op o = l->ops.all[k];
        if (o.kind == OP_DRAW) {
            kw_draw_shapes(o.at, o.at + o.count, &view);
        } else if (o.kind == OP_LAYER) {
            kw_layer_of* n = &kw_layers[o.at];
            int count = n->filter_count - n->pending;
            kw_put s = { .matrix = n->matrix, .box = n->box, .uv = n->uv, .view = view, .clip = n->clip, .clip_radius = n->clip_radius, .more = { n->opacity, (float)count, 0, 0 } };
            memcpy(s.filters, n->filters + n->pending, (size_t)count * sizeof *s.filters);
            kw_image a = { -1, 0, 0 };
            s.more.z = (float)n->blend;
            kw_add_cuts(&s, o.cut, n->px / l->px);
            bool is_seen = true;
            if (n->blend && !gpu_sees_behind(n->blend, o.cut)) {
                kw_v4 b;
                is_seen = kw_copy_behind(target, x, y, w, h, kw_within(kw_corners_of(&n->matrix, n->box), n->clip), &b, &a);
                if (is_seen) {
                    gpu_pass(target, w, h, NULL);
                    kw_v4 all = kw_part_of(a);
                    s.last = (kw_v4){ b.x, b.y, all.z / (b.z - b.x), all.w / (b.w - b.y) };
                }
            }
            if (is_seen) gpu_put(PUT_LAYER, &s, kw_texture(n->texture), a.texture < 0 ? NULL : kw_texture(a.texture));
            kw_give_back(a.texture);
            if (--n->uses > 0) continue;
            kw_give_back(n->texture);
            n->texture = -1;
        } else {
            kw_pane* g = &kw_panes[o.at];
            /* What can be seen through it, with as much around it as the blur needs. */
            float more = 2 + g->bend;
            for (int j = 0; j < g->filter_count; j++) if (g->filters[j].what.x == 1) more += ceilf(g->filters[j].what.y * 3 * (float)l->px);
            kw_v4 b;
            kw_image a;
            if (!kw_copy_behind(target, x, y, w, h, (kw_v4){ g->seen.x - more, g->seen.y - more, g->seen.z + more, g->seen.w + more }, &b, &a)) continue;
            int pending = 0;
            a = kw_filtered(a, g->filters, g->filter_count, (float)l->px, &pending);
            kw_image m = { -1, 0, 0 };
            if (g->mask) m = kw_mask_of(g->mask, (int)fminf(g->box.z - g->box.x, MOST_PIXELS), (int)fminf(g->box.w - g->box.y, MOST_PIXELS));
            gpu_pass(target, w, h, NULL);
            gpu_texture* t = kw_texture(a.texture);
            kw_v4 all = kw_part_of(a);
            int count = g->filter_count - pending;
            kw_put s = { .matrix = g->matrix, .box = g->box, .view = view, .clip = g->clip, .clip_radius = g->clip_radius, .more = { 1, (float)count, g->bend, (float)l->px }, .radius = g->radius };
            /* From places in the layer to those in the texture. */
            s.uv = (kw_v4){ b.x, b.y, all.z / (b.z - b.x), all.w / (b.w - b.y) };
            /* Behind that is what was in the texture before. */
            s.last = (kw_v4){ all.z - 0.5f / (float)gpu_texture_width(t), all.w - 0.5f / (float)gpu_texture_height(t), 0, 0 };
            memcpy(s.filters, g->filters + pending, (size_t)count * sizeof *s.filters);
            kw_add_cuts(&s, o.cut, 1);
            if (g->mask) { s.last.z = 1 / (float)gpu_texture_width(kw_texture(m.texture)); s.last.w = 1 / (float)gpu_texture_height(kw_texture(m.texture)); }
            gpu_put(PUT_GLASS, &s, t, g->mask ? kw_texture(m.texture) : NULL);
            kw_give_back(m.texture);
            kw_give_back(a.texture);
        }
    }
    gpu_pass_end();
}

/* Everything that was drawn, into `target`, which can be read only if it is `readable`. */
static void kw_encode_all(gpu_texture* target, const kw_v4* clear, bool readable) {
    int w = gpu_texture_width(target), h = gpu_texture_height(target), own = -1;
    /* What a pane of glass shows has to be read again, so then the frame is made elsewhere. So has what a layer is mixed with. */
    for (size_t i = 0; i < kw_layers[0].ops.count && !readable && own < 0; i++) {
        kw_op o = kw_layers[0].ops.all[i];
        int blend = o.kind == OP_LAYER ? kw_layers[o.at].blend : 0;
        if (o.kind == OP_GLASS || (blend && !gpu_sees_behind(blend, o.cut))) own = kw_take(w, h, false);
    }
    kw_encode(0, own < 0 ? target : kw_texture(own), 0, 0, w, h, clear);
    if (own >= 0) {
        kw_v4 all = { 0, 0, (float)w, (float)h };
        kw_put s = { .matrix = kw_identity, .box = all, .uv = kw_part(kw_texture(own), all), .view = all, .clip = all, .more = { 1, 0, 0, 0 } };
        gpu_pass(target, w, h, clear);
        gpu_put(PUT_LAYER, &s, kw_texture(own), NULL);
        gpu_pass_end();
        kw_give_back(own);
    }
    kw_forget_targets();
}

static void kw_draw_open(void) {
    kw_time_frames();
    /* The first step of a play comes some time after the first frame, longer on a busy machine, and a picture that moves would be on its way by then. */
    const char* play = getenv("SAANRU_UI_PLAY");
    if (play && !strncmp(play, "stop", 4)) kw_stop_clock(kw_clock());
    /* The GPU wants a texture for both in each frame, also where nothing is on them. */
    for (int i = 0; i < 2; i++) if (!kw_new_sheet(i, 1)) { fprintf(stderr, "error: the window has no memory for its letters\n"); exit(2); }
    kw_glyph_room = 4096;
    kw_glyphs = calloc(kw_glyph_room, sizeof *kw_glyphs);
    kw_picture_room = 64;
    kw_pictures = calloc(kw_picture_room, sizeof *kw_pictures);
    if (!kw_glyphs || !kw_pictures) abort();
}

/* Nothing is drawn yet, on `w` x `h` pixels. */
static void kw_start(int w, int h, double px) {
    kw_px = px;
    kw_shape_count = kw_layer_count = kw_pane_count = kw_stop_count = kw_said_count = kw_photo_count = 0;
    kw_has_rare = false;
    kw_in = kw_new_layer();
    kw_layers[0].px = px;
    kw_next_count = kw_next_blend = 0;
    kw_cut_count = pl_space_count = pl_start_count = 0;
    kw_has_matrix = false;
    kw_clip = (kw_v4){ 0, 0, (float)w, (float)h };
    kw_clip_radius = kw_next_radius = kw_nothing;
    kw_clip_count = 0;
    kw_opacity = 1;
    if (kw_is_full) { kw_forget_glyphs(); kw_is_full = false; }
    pthread_mutex_lock(&kw_lock);
    for (size_t i = 0; i < kw_gone_count; i++) gpu_texture_free(kw_gone[i]);
    kw_gone_count = 0;
    pthread_mutex_unlock(&kw_lock);
}

/* Starts a frame, with the size that the window has now. */
void kw_begin(void) {
    kw_time_part(PART_PROGRAM);
    pthread_mutex_lock(&kw_lock);
    double w = kw_on->w, h = kw_on->h, px = kw_on->scale;
    kw_frame_size = kw_on->asked_size;
    kw_on->is_late = false;
    pthread_mutex_unlock(&kw_lock);
    sys_frame(w, h, px, kw_frame_size);
    kw_frame_w = (int)round(w * px);
    kw_frame_h = (int)round(h * px);
    kw_start(kw_frame_w, kw_frame_h, px);
    kw_picture_frame++;
    kw_frame_time = kw_clock();
    kw_drop_pictures();
    kw_on->seen_count = 0;
    if (!kw_on->shot) sys_under();
}

/* Whether something of a shape can be seen in the window, wherever its layers are. */
static bool kw_is_in_sight(const kw_photo_of* p) {
    const kw_shape* s = &kw_shapes[p->shape];
    kw_v4 box = kw_within((kw_v4){ s->box.x, s->box.y, s->box.x + s->box.z, s->box.y + s->box.w }, s->clip);
    for (int i = p->layer; i && !kw_is_empty(box); i = kw_layers[i].around) {
        if (kw_layers[i].opacity <= 0) return false;
        box = kw_within(kw_corners_of(&kw_layers[i].matrix, box), kw_layers[i].clip);
    }
    return !kw_is_empty(kw_within(box, (kw_v4){ 0, 0, (float)kw_frame_w, (float)kw_frame_h }));
}
/* An event comes at this time, or before, that lets the window be drawn again. */
static void kw_again_at(kw_win* w, double at) {
    pthread_mutex_lock(&kw_lock);
    w->change_at = at = fmin(at, w->change_at);
    if (at < kw_wakes) { if (kw_wakes < INFINITY) pthread_cond_broadcast(&kw_work); else kw_wake(); }
    pthread_mutex_unlock(&kw_lock);
}
/* Somebody draws again when the first of the pictures that can be seen is another one. */
static void kw_wait_for_change(void) {
    double at = INFINITY;
    for (size_t i = 0; i < kw_photo_count; i++) if (kw_photos[i].change < at && kw_is_in_sight(&kw_photos[i])) at = kw_photos[i].change;
    pthread_mutex_lock(&kw_lock);
    if (kw_stopped_at > 0 || kw_on->is_hidden) at = INFINITY;
    kw_on->change_at = INFINITY;
    pthread_mutex_unlock(&kw_lock);
    if (at < INFINITY) kw_again_at(kw_on, at);
}

/* Allow one retry with empty, possibly larger sheets. If the visible frame alone exceeds their capacity,
   present its other shapes and the glyphs that fit, as kw_draw_into does for an offscreen target. */
static void kw_has_drawn(void) {
    pthread_mutex_lock(&kw_lock);
    kw_is_drawing = false;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
}
bool kw_end(int64_t background, bool last_attempt) {
    if (!kw_on->shot) sys_over();
    if (kw_is_full && !last_attempt) return false;
    kw_time_part(PART_PAINT);
    pthread_mutex_lock(&kw_lock);
    kw_on->frames_drawn++;
    pthread_mutex_unlock(&kw_lock);
    bool is_shot = kw_on->shot;
    kw_wait_for_change();
    gpu_texture* target = gpu_begin(kw_shapes, kw_shape_count, kw_stops, kw_stop_count, kw_frame_w, kw_frame_h, is_shot);
    kw_time_part(PART_SCREEN);
    kw_v4 clear = kw_nothing;
    if (background & 255) clear = (kw_v4){ (float)(background >> 24 & 255) / 255.0f, (float)(background >> 16 & 255) / 255.0f, (float)(background >> 8 & 255) / 255.0f, 1 };
    if (target) kw_encode_all(target, &clear, is_shot);
    kw_time_frame();
    bool shows = target && !is_shot;
    if (shows) sys_shows(kw_frame_size);
    gpu_end(kw_frame_size);
    kw_has_drawn();
    if (shows) sys_shown();
    if (!target && !is_shot) {
        /* The screen gave nothing to draw into, so nobody saw this. A hidden window is drawn again when it is seen. */
        pthread_mutex_lock(&kw_lock);
        bool is_hidden = kw_on->is_hidden;
        pthread_mutex_unlock(&kw_lock);
        if (!is_hidden) kw_again_at(kw_on, kw_real_clock() + 0.1);
    }
    if (!is_shot) return true;
    if (target) {
        int w = gpu_texture_width(target), h = gpu_texture_height(target);
        uint8_t* pixels = malloc((size_t)w * (size_t)h * 4);
        if (!pixels) abort();
        gpu_texture_read(target, pixels, (size_t)w * 4);
        sys_save_png(kw_on->shot, pixels, w, h);
        free(pixels);
    }
    free(kw_on->shot);
    kw_on->shot = NULL;
    return true;
}

/* A window is closed: layers that were kept for it go. */
static void kw_window_gone(kw_win* w) {
    for (size_t i = 0; i < kw_target_count; i++) {
        kw_target* t = &kw_targets[i];
        if (t->texture && !t->is_used && t->window == w->number) { gpu_texture_free(t->texture); t->texture = NULL; }
    }
}

static void kw_draw_into(int w, int h, double scale, void (*draw)(void* of), void* of, uint8_t* bgra, size_t bytes_per_row) {
    /* On sheets that were empty there is room, unless it is too much for any. */
    for (int i = 0; i < 2 && (!i || kw_is_full); i++) {
        kw_start(w, h, scale);
        draw(of);
    }
    gpu_texture* target = gpu_begin(kw_shapes, kw_shape_count, kw_stops, kw_stop_count, w, h, true);
    if (target) kw_encode_all(target, &kw_nothing, true);
    gpu_end(0);
    if (target) gpu_texture_read(target, bgra, bytes_per_row);
    else for (int y = 0; y < h; y++) memset(bgra + (size_t)y * bytes_per_row, 0, (size_t)w * 4);
}
