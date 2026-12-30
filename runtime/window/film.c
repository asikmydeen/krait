/* Pictures that move: GIF, APNG and WebP. Such a file has many cuts, each with a place in the picture, how long it is
   shown, and what becomes of its place after that. Here the file is taken apart. Each cut is given to `sys_decode` as the
   file of a still picture, and then put where it belongs, so every system shows the same. Delays and how often it runs are as
   browsers have them. Nothing in here is shared by threads: whoever has a film works on it alone. */
enum { FILM_GIF, FILM_PNG, FILM_WEBP };
enum { CUT_STAYS, CUT_CLEARS, CUT_GOES_BACK };          /* what is where a cut was, once the next one comes */
typedef struct {
    size_t from, to;                                    /* its bytes in the file */
    size_t about;                                       /* of a GIF: the block with what is clear, or 0 */
    int x, y, w, h, after;
    bool is_over;                                       /* whether one sees what was there through what is clear in it */
    int64_t end;                                        /* when it ends, in microseconds from the start */
} film_cut;
typedef struct {
    uint8_t* file;                                      /* from malloc */
    size_t size;
    int kind, w, h;
    film_cut* cuts;
    size_t count, room;
    int64_t runs;                                       /* how often, or 0 for ever */
    uint8_t *canvas, *kept;                             /* `w` x `h` pixels, and what was there before a cut that goes back */
    size_t next;                                        /* the cut that comes onto the canvas next */
    const char* why;                                    /* why the first cut cannot be shown, or NULL */
} film_of;
typedef struct { uint8_t* p; size_t n, room; } film_bytes;

static uint32_t film_big(const uint8_t* p) { return (uint32_t)p[0] << 24 | (uint32_t)p[1] << 16 | (uint32_t)p[2] << 8 | p[3]; }
static int film_big2(const uint8_t* p) { return p[0] << 8 | p[1]; }
static int film_2(const uint8_t* p) { return p[0] | p[1] << 8; }
static int film_3(const uint8_t* p) { return p[0] | p[1] << 8 | p[2] << 16; }
static uint32_t film_4(const uint8_t* p) { return (uint32_t)p[0] | (uint32_t)p[1] << 8 | (uint32_t)p[2] << 16 | (uint32_t)p[3] << 24; }

/* Adds a cut that is shown so many microseconds. As in browsers, one without a time has a tenth of a second. */
static film_cut* film_add(film_of* f, int64_t time) {
    f->cuts = kw_grown(f->cuts, f->count, &f->room, sizeof *f->cuts);
    film_cut* c = &f->cuts[f->count];
    memset(c, 0, sizeof *c);
    c->end = (f->count ? c[-1].end : 0) + (time < 20000 ? 100000 : time);
    f->count++;
    return c;
}
/* Whether nothing of what was there before can be seen any more, or again. */
static bool film_covers(const film_of* f, const film_cut* c) { return !c->is_over && c->after != CUT_GOES_BACK && c->x == 0 && c->y == 0 && c->w == f->w && c->h == f->h; }

/* The end of a row of blocks, each behind its length, or 0 if the file ends before. */
static size_t film_blocks_end(const uint8_t* p, size_t n, size_t at) {
    while (at < n && p[at]) at += (size_t)p[at] + 1;
    return at < n ? at + 1 : 0;
}
static size_t film_gif_head(const uint8_t* p) { return 13 + (p[10] & 128 ? (size_t)3 << ((p[10] & 7) + 1) : 0); }
static void film_read_gif(film_of* f) {
    const uint8_t* p = f->file;
    size_t n = f->size, at = film_gif_head(p), about = 0;
    f->w = film_2(p + 6);
    f->h = film_2(p + 8);
    f->runs = 1;
    while (at + 10 < n) {
        if (p[at] == 0x21) {
            if (p[at + 1] == 0xf9 && p[at + 2] == 4 && at + 8 <= n) about = at;
            /* It says how often it runs again. */
            if (p[at + 1] == 0xff && p[at + 2] == 11 && at + 19 <= n && (!memcmp(p + at + 3, "NETSCAPE2.0", 11) || !memcmp(p + at + 3, "ANIMEXTS1.0", 11)) && p[at + 14] == 3 && p[at + 15] == 1) {
                int again = film_2(p + at + 16);
                f->runs = again ? again + 1 : 0;
            }
            at = film_blocks_end(p, n, at + 2);
            if (!at) return;
        } else if (p[at] == 0x2c) {
            size_t data = at + 10 + (p[at + 9] & 128 ? (size_t)3 << ((p[at + 9] & 7) + 1) : 0), end = data + 1 < n ? film_blocks_end(p, n, data + 1) : 0;
            if (!end) return;
            film_cut* c = film_add(f, about ? (int64_t)film_2(p + about + 4) * 10000 : 0);
            int how = about ? p[about + 3] >> 2 & 7 : 0;
            *c = (film_cut){ .from = at, .to = end, .about = about, .x = film_2(p + at + 1), .y = film_2(p + at + 3), .w = film_2(p + at + 5), .h = film_2(p + at + 7), .end = c->end,
                             .after = how == 2 ? CUT_CLEARS : how == 3 || how == 4 ? CUT_GOES_BACK : CUT_STAYS, .is_over = about && p[about + 3] & 1 };
            /* Some say a size that not even the first one has room in. */
            if (f->count == 1) {
                if (c->x + c->w > f->w) f->w = c->x + c->w;
                if (c->y + c->h > f->h) f->h = c->y + c->h;
            }
            if (!c->w || !c->h) f->count--;
            about = 0;
            at = end;
        } else return;
    }
}

static void film_read_png(film_of* f) {
    const uint8_t* p = f->file;
    size_t n = f->size;
    bool is_open = false;
    f->w = (int)film_big(p + 16);
    f->h = (int)film_big(p + 20);
    for (size_t at = 8; at + 12 <= n;) {
        size_t length = film_big(p + at), end = at + 12 + length;
        const uint8_t *kind = p + at + 4, *d = p + at + 8;
        if (length > n || end > n) break;
        if (!memcmp(kind, "acTL", 4) && length >= 8) f->runs = film_big(d + 4);
        if ((!memcmp(kind, "fcTL", 4) || !memcmp(kind, "IEND", 4)) && is_open) { f->cuts[f->count - 1].to = at; is_open = false; }
        if (!memcmp(kind, "fcTL", 4) && length >= 26) {
            int per = film_big2(d + 22);
            film_cut* c = film_add(f, (int64_t)film_big2(d + 20) * 1000000 / (per ? per : 100));
            *c = (film_cut){ .from = end, .to = n, .x = (int)film_big(d + 12), .y = (int)film_big(d + 16), .w = (int)film_big(d + 4), .h = (int)film_big(d + 8), .end = c->end,
                             .after = d[24] == 1 ? CUT_CLEARS : d[24] == 2 ? CUT_GOES_BACK : CUT_STAYS, .is_over = d[25] == 1 };
            is_open = true;
        }
        at = end;
    }
    /* The last one can be half of a picture. */
    if (is_open) f->count--;
}

static void film_read_webp(film_of* f) {
    const uint8_t* p = f->file;
    size_t n = f->size;
    f->w = film_3(p + 24) + 1;
    f->h = film_3(p + 27) + 1;
    for (size_t at = 12; at + 8 <= n;) {
        size_t length = film_4(p + at + 4), end = at + 8 + length;
        const uint8_t* d = p + at + 8;
        if (length > n || end > n) return;
        if (!memcmp(p + at, "ANIM", 4) && length >= 6) f->runs = film_2(d + 4);
        if (!memcmp(p + at, "ANMF", 4) && length >= 24) {
            film_cut* c = film_add(f, (int64_t)film_3(d + 12) * 1000);
            *c = (film_cut){ .from = at + 24, .to = end, .x = film_3(d) * 2, .y = film_3(d + 3) * 2, .w = film_3(d + 6) + 1, .h = film_3(d + 9) + 1, .end = c->end,
                             .after = d[15] & 1 ? CUT_CLEARS : CUT_STAYS, .is_over = !(d[15] & 2) };
        }
        at = end + (length & 1);
    }
}

static void film_free(film_of* f) {
    if (!f) return;
    free(f->file);
    free(f->cuts);
    free(f->canvas);
    free(f->kept);
    free(f);
}

/* Whether a file that begins like this can be a film. Of a PNG, `n` bytes may not be enough to know, and then it says so too. */
static bool film_begins(const uint8_t* p, size_t n) {
    if (n < 33) return false;
    if (!memcmp(p, "GIF8", 4)) return true;
    if (!memcmp(p, "RIFF", 4) && !memcmp(p + 8, "WEBPVP8X", 8)) return p[20] & 2;
    if (memcmp(p, "\x89PNG\r\n\x1a\n", 8)) return false;
    for (size_t at = 8; at + 8 <= n; at += 12 + (size_t)film_big(p + at)) {
        if (!memcmp(p + at + 4, "acTL", 4)) return true;
        if (!memcmp(p + at + 4, "IDAT", 4)) return false;
    }
    return true;
}

/* The film in these bytes, which it takes if it is one. NULL for a picture that stands still. */
static film_of* film_open(uint8_t* bytes, size_t n) {
    if (!film_begins(bytes, n)) return NULL;
    film_of* f = calloc(1, sizeof *f);
    if (!f) return NULL;
    f->file = bytes;
    f->size = n;
    f->kind = bytes[0] == 'G' ? FILM_GIF : bytes[0] == 'R' ? FILM_WEBP : FILM_PNG;
    if (f->kind == FILM_GIF) film_read_gif(f); else if (f->kind == FILM_PNG) film_read_png(f); else film_read_webp(f);
    /* All of it is in memory, so one that is too large for that stands still. */
    bool is_good = f->count > 1 && f->w > 0 && f->h > 0 && (int64_t)f->w * f->h <= 1 << 26;
    for (size_t i = 0; i < f->count && is_good; i++) {
        film_cut* c = &f->cuts[i];
        /* A place outside of the picture is allowed only in a GIF, which has it cut off. */
        is_good = c->w > 0 && c->h > 0 && c->x >= 0 && c->y >= 0 && c->w <= 65535 && c->h <= 65535 && (f->kind == FILM_GIF || (c->x <= f->w - c->w && c->y <= f->h - c->h));
        if (!i && c->after == CUT_GOES_BACK) c->after = CUT_CLEARS;
    }
    if (is_good) f->canvas = calloc((size_t)f->w * (size_t)f->h, 4);
    if (f->canvas) return f;
    f->file = NULL;
    film_free(f);
    return NULL;
}

static void film_put(film_bytes* b, const void* p, size_t n) {
    if (!n) return;
    if (b->n + n > b->room) {
        b->room = (b->n + n) * 2;
        b->p = realloc(b->p, b->room);
        if (!b->p) abort();
    }
    memcpy(b->p + b->n, p, n);
    b->n += n;
}
static void film_put_big(film_bytes* b, uint32_t x) { film_put(b, (uint8_t[4]){ (uint8_t)(x >> 24), (uint8_t)(x >> 16), (uint8_t)(x >> 8), (uint8_t)x }, 4); }
static void film_put_4(film_bytes* b, uint32_t x) { film_put(b, (uint8_t[4]){ (uint8_t)x, (uint8_t)(x >> 8), (uint8_t)(x >> 16), (uint8_t)(x >> 24) }, 4); }
static void film_put_2(film_bytes* b, int x) { film_put(b, (uint8_t[2]){ (uint8_t)x, (uint8_t)(x >> 8) }, 2); }
/* A chunk of a PNG, with the sum that is behind it. */
static void film_put_chunk(film_bytes* b, const char* kind, const uint8_t* p, size_t n) {
    film_put_big(b, (uint32_t)n);
    size_t from = b->n;
    film_put(b, kind, 4);
    film_put(b, p, n);
    uint32_t sum = ~0u;
    for (size_t i = from; i < b->n; i++) { sum ^= b->p[i]; for (int k = 0; k < 8; k++) sum = sum >> 1 ^ (sum & 1 ? 0xedb88320u : 0); }
    film_put_big(b, ~sum);
}

/* Cut `i` as the file of a still picture. */
static film_bytes film_still(const film_of* f, size_t i) {
    const film_cut* c = &f->cuts[i];
    const uint8_t* p = f->file;
    film_bytes b = { 0 };
    if (f->kind == FILM_GIF) {
        film_put(&b, "GIF89a", 6);
        film_put_2(&b, c->w);
        film_put_2(&b, c->h);
        film_put(&b, p + 10, film_gif_head(p) - 10);
        if (c->is_over) film_put(&b, (uint8_t[8]){ 0x21, 0xf9, 4, 1, 0, 0, p[c->about + 6], 0 }, 8);
        film_put(&b, (uint8_t[5]){ 0x2c, 0, 0, 0, 0 }, 5);
        film_put(&b, p + c->from + 5, c->to - c->from - 5);
        film_put(&b, ";", 1);
    } else if (f->kind == FILM_PNG) {
        uint8_t head[13];
        memcpy(head, p + 16, 13);
        for (int k = 0; k < 4; k++) { head[k] = (uint8_t)(c->w >> (24 - 8 * k)); head[4 + k] = (uint8_t)(c->h >> (24 - 8 * k)); }
        film_put(&b, p, 8);
        film_put_chunk(&b, "IHDR", head, 13);
        /* What is before the first pixels is about all of them. */
        for (size_t at = 33; at + 12 <= f->size && memcmp(p + at + 4, "IDAT", 4); at += 12 + (size_t)film_big(p + at)) {
            size_t length = film_big(p + at);
            if (length > f->size || at + 12 + length > f->size) break;
            if (memcmp(p + at + 4, "acTL", 4) && memcmp(p + at + 4, "fcTL", 4) && memcmp(p + at + 4, "fdAT", 4)) film_put(&b, p + at, 12 + length);
        }
        for (size_t at = c->from; at + 12 <= c->to; at += 12 + (size_t)film_big(p + at)) {
            size_t length = film_big(p + at);
            if (!memcmp(p + at + 4, "IDAT", 4)) film_put(&b, p + at, 12 + length);
            if (!memcmp(p + at + 4, "fdAT", 4) && length >= 4) film_put_chunk(&b, "IDAT", p + at + 12, length - 4);
        }
        film_put_chunk(&b, "IEND", NULL, 0);
    } else {
        const uint8_t *profile = NULL, *alpha = NULL, *picture = NULL;
        for (size_t at = 12; at + 8 <= f->size && !profile; at += 8 + ((size_t)film_4(p + at + 4) + 1) / 2 * 2) if (!memcmp(p + at, "ICCP", 4) && film_4(p + at + 4) <= f->size - at - 8) profile = p + at;
        for (size_t at = c->from; at + 8 <= c->to; at += 8 + ((size_t)film_4(p + at + 4) + 1) / 2 * 2) {
            if (film_4(p + at + 4) > c->to - at - 8) break;
            if (!memcmp(p + at, "ALPH", 4)) alpha = p + at;
            if (!memcmp(p + at, "VP8 ", 4) || !memcmp(p + at, "VP8L", 4)) picture = p + at;
        }
        film_put(&b, "RIFF\0\0\0\0WEBP", 12);
        if (profile || alpha) {
            film_put(&b, "VP8X", 4);
            film_put_4(&b, 10);
            film_put_4(&b, (profile ? 32 : 0) | (p[20] & 16));
            for (int k = 0; k < 2; k++) { int side = (k ? c->h : c->w) - 1; film_put(&b, (uint8_t[3]){ (uint8_t)side, (uint8_t)(side >> 8), (uint8_t)(side >> 16) }, 3); }
        }
        const uint8_t* all[3] = { profile, alpha, picture };
        for (int k = 0; k < 3; k++) {
            if (!all[k]) continue;
            film_put(&b, all[k], 8 + (size_t)film_4(all[k] + 4));
            if (film_4(all[k] + 4) & 1) film_put(&b, "", 1);
        }
        for (int k = 0; k < 4; k++) b.p[4 + k] = (uint8_t)((b.n - 8) >> (8 * k));
    }
    return b;
}

/* The part of a cut that is in the picture, row by row: `to` is on the canvas, or `kept`. */
static void film_part(const film_of* f, const film_cut* c, int* w, int* h) {
    *w = c->x + c->w > f->w ? f->w - c->x : c->w;
    *h = c->y + c->h > f->h ? f->h - c->y : c->h;
}
static uint8_t* film_row(const film_of* f, uint8_t* of, const film_cut* c, int y) { return of + ((size_t)(c->y + y) * (size_t)f->w + (size_t)c->x) * 4; }

/* Puts the next cut onto the canvas. */
static void film_step(film_of* f) {
    film_cut *c = &f->cuts[f->next], *before = f->next ? c - 1 : NULL;
    int w, h;
    if (!before) memset(f->canvas, 0, (size_t)f->w * (size_t)f->h * 4);
    else if (before->after != CUT_STAYS) {
        film_part(f, before, &w, &h);
        for (int y = 0; y < h && w > 0; y++) {
            if (before->after == CUT_CLEARS) memset(film_row(f, f->canvas, before, y), 0, (size_t)w * 4);
            else memcpy(film_row(f, f->canvas, before, y), film_row(f, f->kept, before, y), (size_t)w * 4);
        }
    }
    film_part(f, c, &w, &h);
    if (c->after == CUT_GOES_BACK) {
        if (!f->kept && !(f->kept = malloc((size_t)f->w * (size_t)f->h * 4))) abort();
        for (int y = 0; y < h && w > 0; y++) memcpy(film_row(f, f->kept, c, y), film_row(f, f->canvas, c, y), (size_t)w * 4);
    }
    film_bytes still = film_still(f, f->next);
    sys_picture p = { 0 };
    const char* why = sys_decode(NULL, still.p, still.n, c->w > c->h ? c->w : c->h, &p);
    free(still.p);
    if (!f->next) f->why = why;
    /* One that is broken shows nothing, and the others go on. */
    if (!why && p.pixels && p.pw == c->w && p.ph == c->h) {
        for (int y = 0; y < h && w > 0; y++) {
            uint8_t* to = film_row(f, f->canvas, c, y);
            const uint8_t* from = p.pixels + (size_t)y * (size_t)p.pw * 4;
            if (!c->is_over) { memcpy(to, from, (size_t)w * 4); continue; }
            for (int x = 0; x < w; x++, to += 4, from += 4) {
                int rest = 255 - from[3];
                if (!rest) memcpy(to, from, 4);
                else if (rest < 255) for (int k = 0; k < 4; k++) to[k] = (uint8_t)(from[k] + (to[k] * rest + 127) / 255);
            }
        }
    }
    free(p.pixels);
    f->next = (f->next + 1) % f->count;
}

/* Brings the canvas to cut `i`, from where it is or from the last cut before it that covers everything. */
static void film_go_to(film_of* f, size_t i) {
    size_t from = i;
    while (from > 0 && from != f->next && !film_covers(f, &f->cuts[from])) from--;
    if (from != f->next && from > 0 && f->cuts[from - 1].after == CUT_GOES_BACK && !f->kept && !(f->kept = calloc((size_t)f->w * (size_t)f->h, 4))) abort();
    f->next = from;
    do film_step(f); while (f->next != (i + 1) % f->count);
}

/* A copy of the canvas, halved until its longer side would be less than `side`. From malloc. */
static uint8_t* film_shot(const film_of* f, int64_t side, int* pw, int* ph) {
    int w = f->w, h = f->h;
    uint8_t* out = malloc((size_t)w * (size_t)h * 4);
    if (!out) return NULL;
    const uint8_t* from = f->canvas;
    for (; (w > h ? w : h) / 2 >= side; from = out) {
        int nw = w > 1 ? w / 2 : 1, nh = h > 1 ? h / 2 : 1;
        for (int y = 0; y < nh; y++) {
            const uint8_t *a = from + (size_t)(y * 2) * (size_t)w * 4, *b = h > 1 ? a + (size_t)w * 4 : a;
            uint8_t* to = out + (size_t)y * (size_t)nw * 4;
            int step = w > 1 ? 4 : 0;
            for (int x = 0; x < nw; x++, a += 8, b += 8) for (int k = 0; k < 4; k++) *to++ = (uint8_t)((a[k] + a[k + step] + b[k] + b[k + step] + 2) / 4);
        }
        w = nw;
        h = nh;
    }
    if (from == f->canvas) memcpy(out, f->canvas, (size_t)w * (size_t)h * 4);
    *pw = w;
    *ph = h;
    return out;
}

/* Which cut is shown after so many microseconds, and when the next one is, or -1 if none is. */
static size_t film_at(const film_of* f, int64_t time, int64_t* change) {
    int64_t whole = f->cuts[f->count - 1].end, run = time / whole;
    if (f->runs && run >= f->runs) { *change = -1; return f->count - 1; }
    time -= run * whole;
    size_t a = 0, b = f->count - 1;
    while (a < b) { size_t m = (a + b) / 2; if (f->cuts[m].end > time) b = m; else a = m + 1; }
    *change = f->runs && run + 1 == f->runs && a == f->count - 1 ? -1 : run * whole + f->cuts[a].end;
    return a;
}
