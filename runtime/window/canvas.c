/* What a program draws in a `canvas`: goes through the numbers that `std/ui/canvas.snru` keeps, and adds shapes to the frame. Boxes, circles and
   lines are shapes of the GPU. A path, and what is stretched so that it is none of these any more, is drawn once by the system as an icon is,
   as a mask, and that stays as long as frames need it. Nothing here is of one system. */

/* The numbers of the calls, and how many numbers belong to each: as in `canvas.snru`. */
enum { CV_RECT = 1, CV_ROUND, CV_CIRCLE, CV_LINE, CV_BEGIN, CV_MOVE, CV_LINE_TO, CV_CURVE_TO, CV_CLOSE, CV_FILL, CV_STROKE, CV_TEXT, CV_FONT, CV_ALIGN, CV_ENDS, CV_CLIP, CV_SAVE, CV_RESTORE, CV_TRANSLATE, CV_ROTATE, CV_SCALE, CV_LINEAR, CV_RADIAL, CV_STOP };
static const uint8_t cv_counts[] = { 0, 5, 6, 4, 6, 2, 2, 2, 6, 0, 1, 2, 4, 2, 1, 1, 5, 0, 0, 2, 1, 2, 6, 5, 3 };

void kw_with_font(int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing, int64_t white_space);
int64_t kw_measure(const char* p, int64_t n, int64_t room), kw_above(void), kw_below(void);
void kw_text(const char* p, int64_t n, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t under, int64_t most, bool has_ellipsis);

/* ---- Masks: gray pixels of paths, by what they show. They are on pages, and a page is used again when no frame needs anything on it any more. */
enum { CV_PAGE = 2048, CV_HEADS = 256, CV_IN_FLIGHT = 4, CV_KEPT = 120 };
typedef struct { uint64_t key; int next, x, y, w, h; } cv_mask;
typedef struct { gpu_texture* texture; int w, h, x, y, high; int64_t last; int heads[CV_HEADS]; cv_mask* masks; size_t count, room; } cv_page;
static cv_page* cv_pages;
static size_t cv_page_count, cv_page_room;

static void cv_empty(cv_page* p) {
    p->x = p->y = p->high = 0;
    p->count = 0;
    for (int i = 0; i < CV_HEADS; i++) p->heads[i] = -1;
}
/* After each frame: pages that nobody needed for a while go. */
static void cv_rest(void) {
    for (size_t i = 0; i < cv_page_count; i++) {
        cv_page* p = &cv_pages[i];
        if (kw_frame_number - p->last <= CV_KEPT) continue;
        gpu_texture_free(p->texture);
        free(p->masks);
        *p = cv_pages[--cv_page_count];
        i--;
    }
}
static cv_page* cv_find(uint64_t key, const cv_mask** m) {
    for (size_t i = 0; i < cv_page_count; i++)
        for (int k = cv_pages[i].heads[key % CV_HEADS]; k >= 0; k = cv_pages[i].masks[k].next)
            if (cv_pages[i].masks[k].key == key) { *m = &cv_pages[i].masks[k]; return &cv_pages[i]; }
    return NULL;
}
static bool cv_fits(cv_page* p, int w, int h) {
    if (p->x + w > p->w) { p->x = 0; p->y += p->high; p->high = 0; }
    return w <= p->w && p->y + h <= p->h;
}
/* A page with room for a mask. One that a frame may still show is not written over: the GPU can be so many frames behind. */
static cv_page* cv_page_for(int w, int h) {
    for (size_t i = 0; i < cv_page_count; i++) if (cv_fits(&cv_pages[i], w, h)) return &cv_pages[i];
    for (size_t i = 0; i < cv_page_count; i++) {
        cv_page* p = &cv_pages[i];
        if (kw_frame_number - p->last <= CV_IN_FLIGHT || w > p->w || h > p->h) continue;
        cv_empty(p);
        return p;
    }
    int wide = w > CV_PAGE ? w : CV_PAGE, high = h > CV_PAGE / 2 ? h : CV_PAGE / 2;
    gpu_texture* t = gpu_texture_new(wide, high, GPU_GRAY, 0);
    if (!t) { fprintf(stderr, "error: the window has no memory for a drawing of %d x %d\n", w, h); exit(2); }
    cv_pages = kw_grown(cv_pages, cv_page_count, &cv_page_room, sizeof *cv_pages);
    cv_page* p = &cv_pages[cv_page_count++];
    memset(p, 0, sizeof *p);
    p->texture = t;
    p->w = wide;
    p->h = high;
    cv_empty(p);
    return p;
}

/* ---- Where the program is with its calls. A matrix takes its places to pixels of the layer that is drawn into. */
typedef struct { double a, b, c, d, x, y; } cv_matrix;          /* x' = a x + c y + x, y' = b x + d y + y */
typedef struct { cv_matrix m; double size; int64_t weight, align; bool is_round; int layer; size_t clips; } cv_state;
typedef struct { double at; int64_t color; } cv_stop;
/* `first` is where its colors are in the frame, once a shape needed them with this opacity. */
typedef struct { bool is_radial; double v[4]; cv_stop* stops; size_t count, room; size_t first; float opacity; bool is_laid; } cv_gradient;
static cv_state* cv_states;
static size_t cv_state_count, cv_state_room;
static cv_gradient* cv_gradients;
static size_t cv_gradient_count, cv_gradient_room, cv_gradients_made;
static double* cv_points;               /* of the path: a call, and its places as they were said */
static size_t cv_point_count, cv_point_room;
static int64_t* cv_numbers;             /* the same as an icon */
static size_t cv_number_count, cv_number_room;

static double cv_x(const cv_matrix* m, double x, double y) { return m->a * x + m->c * y + m->x; }
static double cv_y(const cv_matrix* m, double x, double y) { return m->b * x + m->d * y + m->y; }
static cv_matrix cv_after(const cv_matrix* m, cv_matrix o) {
    return (cv_matrix){ m->a * o.a + m->c * o.b, m->b * o.a + m->d * o.b, m->a * o.c + m->c * o.d, m->b * o.c + m->d * o.d, cv_x(m, o.x, o.y), cv_y(m, o.x, o.y) };
}
static double cv_area(const cv_matrix* m) { return m->a * m->d - m->b * m->c; }
/* Whether a box stays one that is only turned, and with `is_even` whether a circle stays a circle. */
static bool cv_is_box(const cv_matrix* m, bool is_even) {
    double wide = hypot(m->a, m->b), high = hypot(m->c, m->d);
    return fabs(m->a * m->c + m->b * m->d) <= 1e-6 * wide * high && (!is_even || fabs(wide - high) <= 1e-6 * wide);
}

/* ---- Colors. */
/* Says how `s` is filled. False when there is nothing to see. */
static bool cv_paint(kw_shape* s, const cv_state* st, double color) {
    if (color >= 0) { s->color = kw_rgba((int64_t)color); return s->color.w > 0; }
    size_t i = (size_t)-color - 1;
    if (i >= cv_gradient_count) return false;
    cv_gradient* g = &cv_gradients[i];
    double area = cv_area(&st->m), dx = g->v[2] - g->v[0], dy = g->v[3] - g->v[1], length = dx * dx + dy * dy;
    if (area == 0 || (g->is_radial ? !(g->v[2] > 0) : !(length > 0))) return false;
    /* From pixels back to the places of the program, and from there to where 0 and 1 are. */
    cv_matrix back = { st->m.d / area, -st->m.b / area, -st->m.c / area, st->m.a / area, 0, 0 };
    back.x = -(back.a * st->m.x + back.c * st->m.y);
    back.y = -(back.b * st->m.x + back.d * st->m.y);
    cv_matrix to = g->is_radial ? (cv_matrix){ 1 / g->v[2], 0, 0, 1 / g->v[2], -g->v[0] / g->v[2], -g->v[1] / g->v[2] }
                                : (cv_matrix){ dx / length, 0, dy / length, 0, -(g->v[0] * dx + g->v[1] * dy) / length, 0 };
    to = cv_after(&to, back);
    /* Seen from the middle of the shape, so that the numbers stay small. */
    double x = s->box.x + s->box.z / 2, y = s->box.y + s->box.w / 2;
    s->sides[0] = (kw_v4){ (float)to.a, (float)to.b, (float)to.c, (float)to.d };
    s->sides[1] = (kw_v4){ (float)cv_x(&to, x, y), (float)cv_y(&to, x, y), 0, 0 };
    if (!g->is_laid || g->opacity != kw_opacity) {
        g->first = kw_stop_count;
        g->is_laid = true;
        g->opacity = kw_opacity;
        for (size_t k = 0; k < g->count; k++) kw_put_stop(kw_rgba(g->stops[k].color), (float)g->stops[k].at, 0);
    }
    s->more.z = g->is_radial ? 2 : 1;
    s->more.w = (float)g->count;
    s->from.x = (float)g->first;
    return true;
}
static void cv_add_stop(cv_gradient* g, double at, int64_t color) {
    at = at < 0 ? 0 : at > 1 ? 1 : at;
    g->stops = kw_grown(g->stops, g->count, &g->room, sizeof *g->stops);
    size_t i = g->count++;
    for (; i > 0 && g->stops[i - 1].at > at; i--) g->stops[i] = g->stops[i - 1];
    g->stops[i] = (cv_stop){ at, color };
    g->is_laid = false;
}
static void cv_new_gradient(bool is_radial, const double* v) {
    if (cv_gradient_count == cv_gradients_made) {
        cv_gradients = kw_grown(cv_gradients, cv_gradient_count, &cv_gradient_room, sizeof *cv_gradients);
        memset(&cv_gradients[cv_gradients_made++], 0, sizeof *cv_gradients);
    }
    cv_gradient* g = &cv_gradients[cv_gradient_count++];
    g->is_radial = is_radial;
    g->count = 0;
    int places = is_radial ? 3 : 4;
    memcpy(g->v, v, (size_t)places * sizeof *v);
    cv_add_stop(g, 0, (int64_t)v[places]);
    cv_add_stop(g, 1, (int64_t)v[places + 1]);
}

/* ---- Shapes. */
/* A shape that is no path, which the shader draws as exactly as it can: not on whole pixels, as boxes of elements are. */
enum { CV_SHARP, CV_SOFT, CV_MASK };
static void cv_box(const cv_state* st, double x, double y, double half_w, double half_h, double radius, double ux, double uy, double color) {
    double wide = fabs(ux) * half_w + fabs(uy) * half_h, high = fabs(uy) * half_w + fabs(ux) * half_h;
    if (!(half_w > 0 && half_h > 0)) return;
    if (x + wide + 1 < kw_clip.x || y + high + 1 < kw_clip.y || x - wide - 1 > kw_clip.z || y - high - 1 > kw_clip.w) return;
    kw_shape s = { .box = { (float)(x - wide), (float)(y - high), (float)(2 * wide), (float)(2 * high) } };
    if (!cv_paint(&s, st, color)) return;
    kw_shape* to = kw_add(SH_DRAWN);
    s.more.x = to->more.x;
    s.more.y = 1;
    s.clip = to->clip;
    s.clip_radius = to->clip_radius;
    s.uv = (kw_v4){ (float)ux, (float)uy, (float)half_w, (float)half_h };
    s.radius.x = (float)fmin(radius, fmin(half_w, half_h));
    s.from.y = radius > 0 ? CV_SOFT : CV_SHARP;
    *to = s;
}
/* A box of the program with round corners, if it still is one after the matrix. */
static bool cv_box_of(const cv_state* st, double x, double y, double w, double h, double radius, double color) {
    const cv_matrix* m = &st->m;
    if (!cv_is_box(m, radius > 0)) return false;
    double wide = hypot(m->a, m->b), high = hypot(m->c, m->d);
    if (wide > 0 && high > 0) cv_box(st, cv_x(m, x + w / 2, y + h / 2), cv_y(m, x + w / 2, y + h / 2), fabs(w) / 2 * wide, fabs(h) / 2 * high, radius * wide, m->a / wide, m->b / wide, color);
    return true;
}

static void cv_point(int call, const double* v, int count) {
    if (cv_point_count + 7 > cv_point_room) {
        cv_point_room = cv_point_room ? cv_point_room * 2 : 256;
        cv_points = realloc(cv_points, cv_point_room * sizeof *cv_points);
        if (!cv_points) abort();
    }
    cv_points[cv_point_count++] = call;
    for (int i = 0; i < count; i++) cv_points[cv_point_count++] = v[i];
}
static void cv_number(int64_t x) {
    if (cv_number_count == cv_number_room) {
        cv_number_room = cv_number_room ? cv_number_room * 2 : 1024;
        cv_numbers = realloc(cv_numbers, cv_number_room * sizeof *cv_numbers);
        if (!cv_numbers) abort();
    }
    cv_numbers[cv_number_count++] = x;
}

/* The path is filled, or with a `width` drawn as a line. Places in its icon are in 1/256 of a pixel. */
static void cv_path(const cv_state* st, double width, double color) {
    enum { FINE = 256 };
    const cv_matrix* m = &st->m;
    double left = INFINITY, top = INFINITY, right = -INFINITY, bottom = -INFINITY;
    int joints = 0;
    for (size_t i = 0; i < cv_point_count;) {
        int count = cv_counts[(int)cv_points[i++]];
        joints++;
        for (int k = 0; k < count; k += 2) {
            double x = cv_x(m, cv_points[i + (size_t)k], cv_points[i + (size_t)k + 1]), y = cv_y(m, cv_points[i + (size_t)k], cv_points[i + (size_t)k + 1]);
            left = fmin(left, x); top = fmin(top, y); right = fmax(right, x); bottom = fmax(bottom, y);
        }
        i += (size_t)count;
    }
    bool is_even = cv_is_box(m, true);
    double by = sqrt(fabs(cv_area(m)));
    if (!(left <= right) || by <= 0) return;
    /* A corner without round ends can go out to 10 times half of the line, before it is cut off. */
    double out = width > 0 ? width / 2 * fmax(hypot(m->a, m->b), hypot(m->c, m->d)) * (st->is_round ? 1 : joints > 2 ? 10 : 1.5) + 1 : 0;
    left = floor(left - out); top = floor(top - out); right = ceil(right + out); bottom = ceil(bottom + out);
    if (right <= kw_clip.x || bottom <= kw_clip.y || left >= kw_clip.z || top >= kw_clip.w) return;
    /* Of a large one only what can be seen now. The others are the same wherever they are. */
    if (right - left > CV_PAGE || bottom - top > CV_PAGE) {
        left = fmax(left, floor(fmax(kw_clip.x, -MOST_PIXELS))); top = fmax(top, floor(fmax(kw_clip.y, -MOST_PIXELS)));
        right = fmin(fmin(right, ceil(kw_clip.z)), left + MOST_PIXELS); bottom = fmin(fmin(bottom, ceil(kw_clip.w)), top + MOST_PIXELS);
    }
    int w = (int)(right - left), h = (int)(bottom - top);
    if (w < 1 || h < 1) return;
    cv_number_count = 0;
    cv_number(0);
    cv_number((int64_t)w * FINE);
    cv_number((int64_t)h * FINE);
    cv_number(0);
    for (size_t i = 0; i < cv_point_count;) {
        int call = (int)cv_points[i++], count = cv_counts[call];
        cv_number(call == CV_BEGIN || call == CV_MOVE ? 1 : call == CV_LINE_TO ? 2 : call == CV_CURVE_TO ? 3 : 4);
        for (int k = 0; k < count; k += 2) {
            double x = cv_points[i + (size_t)k], y = cv_points[i + (size_t)k + 1];
            cv_number(llround((cv_x(m, x, y) - left) * FINE));
            cv_number(llround((cv_y(m, x, y) - top) * FINE));
        }
        i += (size_t)count;
    }
    if (width > 0) {
        double pen[4] = { 1, 0, 0, 1 };
        if (!is_even) { pen[0] = m->a / by; pen[1] = m->b / by; pen[2] = m->c / by; pen[3] = m->d / by; }
        cv_number(6);
        cv_number(llround(width * by * FINE));
        cv_number(st->is_round);
        cv_number(st->is_round);
        cv_number(10000);
        for (int i = 0; i < 4; i++) cv_number(llround(pen[i] * 1000));
    } else { cv_number(5); cv_number(0); }
    cv_number(1);
    cv_number(255);
    cv_numbers[0] = (int64_t)cv_number_count - 1;
    kw_shape s = { .box = { (float)left, (float)top, (float)w, (float)h } };
    if (!cv_paint(&s, st, color)) return;
    uint64_t key = kw_mixed(1469598103934665603ull, cv_numbers, cv_number_count * sizeof *cv_numbers);
    if (!key) key = 1;
    const cv_mask* mask = NULL;
    cv_page* page = cv_find(key, &mask);
    if (!page) {
        page = cv_page_for(w, h);
        uint8_t* pixels = calloc((size_t)w * (size_t)h, 1);
        if (!pixels) abort();
        sys_icon(pixels, w, h, false, cv_numbers + 1, 0xff);
        gpu_texture_fill(page->texture, page->x, page->y, w, h, pixels, (size_t)w);
        free(pixels);
        page->masks = kw_grown(page->masks, page->count, &page->room, sizeof *page->masks);
        page->masks[page->count] = (cv_mask){ key, page->heads[key % CV_HEADS], page->x, page->y, w, h };
        page->heads[key % CV_HEADS] = (int)page->count;
        mask = &page->masks[page->count++];
        page->x += w;
        if (h > page->high) page->high = h;
    }
    page->last = kw_frame_number;
    kw_photos = kw_grown(kw_photos, kw_photo_count, &kw_photo_room, sizeof *kw_photos);
    kw_photos[kw_photo_count++] = (kw_photo_of){ .texture = page->texture, .shape = kw_shape_count, .layer = kw_in, .change = INFINITY, .key = key };
    kw_shape* to = kw_add(SH_DRAWN);
    s.more.x = to->more.x;
    s.clip = to->clip;
    s.clip_radius = to->clip_radius;
    s.from.y = CV_MASK;
    float pw = (float)page->w, ph = (float)page->h;
    s.uv = (kw_v4){ (float)mask->x / pw, (float)mask->y / ph, (float)(mask->x + w) / pw, (float)(mask->y + h) / ph };
    *to = s;
}

/* A box with corners that are no circles any more, as a path of its own. That of the program stays. */
static void cv_as_path(const cv_state* st, double x, double y, double w, double h, double radius, double color) {
    enum { MOST = 64 };
    double kept[MOST], *more = NULL;
    size_t count = cv_point_count;
    if (count > MOST) { more = malloc(count * sizeof *more); if (!more) abort(); }
    if (count) memcpy(more ? more : kept, cv_points, count * sizeof *cv_points);
    cv_point_count = 0;
    if (w < 0) { x += w; w = -w; }
    if (h < 0) { y += h; h = -h; }
    double r = fmin(radius, fmin(w, h) / 2), k = r * 0.44771525016920655, e = x + w, u = y + h;
    cv_point(CV_BEGIN, (double[]){ x + r, y }, 2);
    cv_point(CV_LINE_TO, (double[]){ e - r, y }, 2);
    if (r > 0) cv_point(CV_CURVE_TO, (double[]){ e - k, y, e, y + k, e, y + r }, 6);
    cv_point(CV_LINE_TO, (double[]){ e, u - r }, 2);
    if (r > 0) cv_point(CV_CURVE_TO, (double[]){ e, u - k, e - k, u, e - r, u }, 6);
    cv_point(CV_LINE_TO, (double[]){ x + r, u }, 2);
    if (r > 0) cv_point(CV_CURVE_TO, (double[]){ x + k, u, x, u - k, x, u - r }, 6);
    cv_point(CV_LINE_TO, (double[]){ x, y + r }, 2);
    if (r > 0) cv_point(CV_CURVE_TO, (double[]){ x, y + k, x + k, y, x + r, y }, 6);
    cv_point(CV_CLOSE, NULL, 0);
    cv_path(st, 0, color);
    if (count) memcpy(cv_points, more ? more : kept, count * sizeof *cv_points);
    cv_point_count = count;
    free(more);
}

static void cv_line(const cv_state* st, const double* v) {
    const cv_matrix* m = &st->m;
    double dx = v[2] - v[0], dy = v[3] - v[1], length = hypot(dx, dy);
    /* One without a length is nothing, also with round ends, as in browsers. */
    if (!(v[4] > 0) || !(length > 0)) return;
    double ux = dx / length, uy = dy / length, more = st->is_round ? v[4] / 2 : 0;
    /* A box around the line, turned as that is. */
    cv_state turned = *st;
    turned.m = cv_after(m, (cv_matrix){ ux, uy, -uy, ux, v[0], v[1] });
    double x = -more, y = -v[4] / 2, w = length + 2 * more, h = v[4], radius = st->is_round ? v[4] / 2 : 0;
    /* A gradient is where the program is, and not where the line is. */
    if (cv_is_box(&turned.m, radius > 0)) {
        double wide = hypot(turned.m.a, turned.m.b), high = hypot(turned.m.c, turned.m.d);
        if (wide > 0 && high > 0) cv_box(st, cv_x(&turned.m, x + w / 2, 0), cv_y(&turned.m, x + w / 2, 0), w / 2 * wide, h / 2 * high, radius * wide, turned.m.a / wide, turned.m.b / wide, v[5]);
        return;
    }
    if (v[5] >= 0) { cv_as_path(&turned, x, y, w, h, radius, v[5]); return; }
    /* As a path it is stretched with the matrix, and its gradient is too. */
    double* kept = cv_points;
    size_t count = cv_point_count, room = cv_point_room;
    cv_points = NULL;
    cv_point_count = cv_point_room = 0;
    cv_point(CV_BEGIN, v, 2);
    cv_point(CV_LINE_TO, v + 2, 2);
    cv_path(st, v[4], v[5]);
    free(cv_points);
    cv_points = kept;
    cv_point_count = count;
    cv_point_room = room;
}

/* ---- What is around. */
/* What follows is a picture of its own, which is then turned: for what is only drawn upright. */
static void cv_open_layer(cv_state* st) {
    double px = kw_px, by = sqrt(fabs(cv_area(&st->m))) / px;
    const cv_matrix* m = &st->m;
    const double rows[16] = { m->a / px, m->c / px, 0, m->x / px, m->b / px, m->d / px, 0, m->y / px, 0, 0, 1, 0, 0, 0, 0, 1 };
    for (int i = 0; i < 16; i++) kw_matrix(i, rows[i]);
    double scale = fmin(fmax(ceil(by * 2 - 0.05) / 2, 0.5), 4);
    kw_layer_begin(kw_opacity, scale);
    st->m = (cv_matrix){ kw_px, 0, 0, kw_px, 0, 0 };
}
static int64_t cv_64(double pixels) { return llround(pixels / kw_px * 64); }

/* Whether a box shows some of a round corner of what is around it. */
static bool cv_has_corner(double left, double top, double right, double bottom) {
    const kw_v4 c = kw_clip, r = kw_clip_radius;
    const float size[4] = { r.x, r.y, r.z, r.w };
    for (int i = 0; i < 4; i++) {
        double x = i == 0 || i == 3 ? c.x : c.z - size[i], y = i < 2 ? c.y : c.w - size[i];
        if (size[i] > 0 && left < x + size[i] && right > x && top < y + size[i] && bottom > y) return true;
    }
    return false;
}

static void cv_clip(cv_state* st, const double* v) {
    double radius = v[4] > 0 ? v[4] : 0;
    bool is_upright = (st->m.b == 0 && st->m.c == 0) || (st->m.a == 0 && st->m.d == 0);
    if (!is_upright || !cv_is_box(&st->m, radius > 0)) cv_open_layer(st);
    const cv_matrix* m = &st->m;
    double x0 = cv_x(m, v[0], v[1]), y0 = cv_y(m, v[0], v[1]), x1 = cv_x(m, v[0] + v[2], v[1] + v[3]), y1 = cv_y(m, v[0] + v[2], v[1] + v[3]);
    /* Corners of two boxes are more than a shape can have, so what follows is a picture, which the outer one cuts. */
    if (cv_has_corner(fmin(x0, x1), fmin(y0, y1), fmax(x0, x1), fmax(y0, y1))) kw_layer_begin(kw_opacity, 1);
    int64_t r = cv_64(radius * hypot(m->a, m->b)), x = cv_64(fmin(x0, x1)), y = cv_64(fmin(y0, y1));
    kw_radius(r, r, r, r);
    kw_clip_to(x, y, cv_64(fmax(x0, x1)) - x, cv_64(fmax(y0, y1)) - y);
}

typedef struct { const char* p; int64_t n; } cv_text_of;
static cv_text_of* cv_texts;
static size_t cv_text_room;
/* A text of the drawing that comes next, by its number. It has to stay until that is done. */
void kw_canvas_text(int64_t i, const char* p, int64_t n) {
    while ((size_t)i >= cv_text_room) {
        cv_text_room = cv_text_room ? cv_text_room * 2 : 64;
        cv_texts = realloc(cv_texts, cv_text_room * sizeof *cv_texts);
        if (!cv_texts) abort();
    }
    cv_texts[i] = (cv_text_of){ p, n };
}

static void cv_text(const cv_state* st, const double* v, int64_t italic, int64_t family, int64_t spacing) {
    cv_text_of t = cv_texts[(size_t)v[0]];
    int64_t color = (int64_t)v[3];
    if (!t.n || !(st->size > 0) || cv_area(&st->m) == 0) return;
    cv_state s = *st;
    bool is_plain = s.m.b == 0 && s.m.c == 0 && s.m.a > 0 && s.m.a == s.m.d;
    int layer = kw_in;
    if (!is_plain) cv_open_layer(&s);
    double by = s.m.a / kw_px;
    kw_with_font(llround(s.size * by * 64), s.weight, italic, family, llround((double)spacing * by), 1);
    kw_measure(t.p, t.n, -1);
    /* `kw_text` draws in a room, whose edges are far away if the text is not at the left one. */
    const int64_t room = (int64_t)1 << 24;
    int64_t above = kw_above(), below = kw_below(), x = cv_64(cv_x(&s.m, v[1], v[2])), y = cv_64(cv_y(&s.m, v[1], v[2]));
    kw_text(t.p, t.n, s.align == 2 ? x - room / 2 : s.align == 3 ? x - room : x, y - above, room, above + below, color, s.align, 0, 1, false);
    if (kw_in != layer) kw_layer_end();
}

/* What is in the box `x` `y` of the window, whose upper left corner is on whole pixels as in browsers. The font is that of the element. */
void kw_canvas(const double* calls, int64_t count, int64_t x, int64_t y, int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing) {
    cv_state_count = 0;
    cv_gradient_count = 0;
    cv_point_count = 0;
    int layer = kw_in;
    size_t clips = kw_clip_count;
    cv_state st = { .m = { kw_px, 0, 0, kw_px, kw_snap(x), kw_snap(y) }, .size = (double)size / 64, .weight = weight, .align = 1 };
    for (int64_t at = 0; at < count;) {
        int call = (int)calls[at++];
        const double* v = calls + at;
        int n = cv_counts[call];
        at += n;
        bool is_real = true;
        for (int i = 0; i < n; i++) is_real = is_real && fabs(v[i]) < 1e15;
        /* `save` and `restore` have no numbers. The number of each gradient counts, whatever is in it. */
        if (!is_real && call != CV_LINEAR && call != CV_RADIAL) continue;
        switch (call) {
        case CV_RECT: if (!cv_box_of(&st, v[0], v[1], v[2], v[3], 0, v[4])) cv_as_path(&st, v[0], v[1], v[2], v[3], 0, v[4]); break;
        case CV_ROUND: {
            double r = fmax(fmin(v[4], fmin(fabs(v[2]), fabs(v[3])) / 2), 0);
            if (!cv_box_of(&st, v[0], v[1], v[2], v[3], r, v[5])) cv_as_path(&st, v[0], v[1], v[2], v[3], r, v[5]);
            break;
        }
        case CV_CIRCLE: if (v[2] > 0 && !cv_box_of(&st, v[0] - v[2], v[1] - v[2], 2 * v[2], 2 * v[2], v[2], v[3])) cv_as_path(&st, v[0] - v[2], v[1] - v[2], 2 * v[2], 2 * v[2], v[2], v[3]); break;
        case CV_LINE: cv_line(&st, v); break;
        case CV_BEGIN: cv_point_count = 0; cv_point(call, v, n); break;
        case CV_MOVE: case CV_LINE_TO: case CV_CURVE_TO: case CV_CLOSE: cv_point(call, v, n); break;
        case CV_FILL: cv_path(&st, 0, v[0]); break;
        case CV_STROKE: if (v[0] > 0) cv_path(&st, v[0], v[1]); break;
        case CV_TEXT: cv_text(&st, v, italic, family, spacing); break;
        case CV_FONT: st.size = v[0]; st.weight = (int64_t)v[1]; break;
        case CV_ALIGN: st.align = (int64_t)v[0]; break;
        case CV_ENDS: st.is_round = v[0] > 0; break;
        case CV_CLIP: cv_clip(&st, v); break;
        case CV_SAVE:
            cv_states = kw_grown(cv_states, cv_state_count, &cv_state_room, sizeof *cv_states);
            st.layer = kw_in;
            st.clips = kw_clip_count;
            cv_states[cv_state_count++] = st;
            break;
        case CV_RESTORE:
            if (!cv_state_count) break;
            st = cv_states[--cv_state_count];
            while (kw_in != st.layer) kw_layer_end();
            while (kw_clip_count > st.clips) kw_unclip();
            break;
        case CV_TRANSLATE: st.m = cv_after(&st.m, (cv_matrix){ 1, 0, 0, 1, v[0], v[1] }); break;
        case CV_ROTATE: {
            /* A quarter of a turn is exactly that. */
            double turn = fmod(v[0], 360), c = cos(turn * M_PI / 180), s = sin(turn * M_PI / 180);
            if (fmod(turn, 90) == 0) { c = round(c); s = round(s); }
            st.m = cv_after(&st.m, (cv_matrix){ c, s, -s, c, 0, 0 });
            break;
        }
        case CV_SCALE: st.m = cv_after(&st.m, (cv_matrix){ v[0], 0, 0, v[1], 0, 0 }); break;
        case CV_LINEAR: case CV_RADIAL: cv_new_gradient(call == CV_RADIAL, v); break;
        case CV_STOP: { size_t i = (size_t)-v[0] - 1; if (i < cv_gradient_count) cv_add_stop(&cv_gradients[i], v[1], (int64_t)v[2]); break; }
        }
    }
    while (kw_in != layer) kw_layer_end();
    while (kw_clip_count > clips) kw_unclip();
}
