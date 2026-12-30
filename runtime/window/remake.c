/* Pictures that a program makes from others: smaller or larger ones, as a PNG or a JPEG. It needs no window, and any thread can
   do it. `sys_decode` reads what the window can show, and `sys_encode` below writes; what is in between is the same on every system. */

/* What is `w` x `h` BGRA times alpha as the bytes of a file, from malloc, or NULL: a PNG with a `quality` below 0, else a JPEG, whose
   pixels have an alpha of 255 (window/system.m, pango.c). */
static char* sys_encode(const uint8_t* bgra, int w, int h, int quality, size_t* count);
/* Before the first of these in a program without a window. */
static void sys_open_pictures(void);

/* From which pixels one in a row of another length comes, and how much of each: a triangle that is at least as wide as two of them. */
typedef struct { int from, count; float* parts; } kw_share;
static kw_share* kw_shares(int now, int wanted) {
    double each = (double)now / wanted, reach = each > 1 ? each : 1;
    int most = (int)(2 * reach) + 3;
    kw_share* all = malloc((size_t)wanted * (sizeof *all + (size_t)most * sizeof(float)));
    if (!all) return NULL;
    float* parts = (float*)(void*)(all + wanted);
    for (int i = 0; i < wanted; i++, parts += most) {
        double middle = (i + 0.5) * each, sum = 0;
        int from = (int)floor(middle - reach), to = (int)ceil(middle + reach);
        if (from < 0) from = 0;
        if (to > now) to = now;
        all[i] = (kw_share){ from, to - from, parts };
        for (int k = from; k < to; k++) {
            double part = 1 - fabs(k + 0.5 - middle) / reach;
            parts[k - from] = part > 0 ? (float)part : 0;
            sum += parts[k - from];
        }
        for (int k = from; k < to; k++) parts[k - from] /= (float)sum;
    }
    return all;
}

static uint8_t* kw_resized(const uint8_t* pixels, int pw, int ph, int w, int h) {
    kw_share *across = kw_shares(pw, w), *down = kw_shares(ph, h);
    float* row = malloc((size_t)pw * 4 * sizeof *row);
    uint8_t* out = malloc((size_t)w * (size_t)h * 4);
    for (int y = 0; across && down && row && out && y < h; y++) {
        /* All rows that count, as one. */
        memset(row, 0, (size_t)pw * 4 * sizeof *row);
        for (int k = 0; k < down[y].count; k++) {
            const uint8_t* from = pixels + (size_t)(down[y].from + k) * (size_t)pw * 4;
            float part = down[y].parts[k];
            for (size_t i = 0; i < (size_t)pw * 4; i++) row[i] += part * from[i];
        }
        uint8_t* to = out + (size_t)y * (size_t)w * 4;
        for (int x = 0; x < w; x++, to += 4) {
            const float* from = row + (size_t)across[x].from * 4;
            float sum[4] = { 0.5f, 0.5f, 0.5f, 0.5f };
            for (int k = 0; k < across[x].count; k++, from += 4) for (int c = 0; c < 4; c++) sum[c] += across[x].parts[k] * from[c];
            for (int c = 0; c < 4; c++) to[c] = (uint8_t)(sum[c] < 255 ? sum[c] : 255);
        }
    }
    bool is_good = across && down && row && out;
    free(across);
    free(down);
    free(row);
    if (!is_good) { free(out); return NULL; }
    return out;
}

/* The picture in these bytes with another size, or with its own if both are 0. If one of them is 0, it goes by the other one. NULL with
   a reason in `why`. */
enum { MOST_REMADE = 16384 };
char* kw_remade(const char* p, int64_t n, int64_t w, int64_t h, int64_t quality, int64_t* count, const char** why) {
    static const char no_memory[] = "there is not enough memory";
    sys_open_pictures();
    sys_picture own = { 0 };
    *count = 0;
    *why = n > 0 ? sys_decode(NULL, p, (size_t)n, 0, &own) : NULL;
    if (*why) return NULL;
    if (own.w <= 0 || own.h <= 0) { *why = "it is no picture that this system knows"; return NULL; }
    if (w <= 0 && h > 0) w = (own.w * kw_least(h, MOST_REMADE + 1) + own.h / 2) / own.h;
    else if (h <= 0 && w > 0) h = (own.h * kw_least(w, MOST_REMADE + 1) + own.w / 2) / own.w;
    else if (w <= 0) { w = own.w; h = own.h; }
    if (w < 1) w = 1;
    if (h < 1) h = 1;
    if (w > MOST_REMADE || h > MOST_REMADE) { *why = "it would have more than 16384 pixels on one side"; return NULL; }
    /* A photo is read faster if it need not be as large as it is. Twice of what is wanted is enough to see no difference. */
    int64_t longer = own.w > own.h ? own.w : own.h, by_w = (2 * w * longer + own.w - 1) / own.w, by_h = (2 * h * longer + own.h - 1) / own.h;
    int64_t side = by_w > by_h ? by_w : by_h;
    sys_picture all = { 0 };
    *why = sys_decode(NULL, p, (size_t)n, side < longer ? side : longer, &all);
    if (*why || !all.pixels) { if (!*why) *why = "it cannot be read, or is too large"; free(all.pixels); return NULL; }
    uint8_t* pixels = all.pixels;
    if (all.pw != w || all.ph != h) {
        pixels = kw_resized(all.pixels, all.pw, all.ph, (int)w, (int)h);
        free(all.pixels);
        if (!pixels) { *why = no_memory; return NULL; }
    }
    if (quality >= 0) {
        /* A JPEG is never clear: what is behind it is white. */
        for (size_t i = 0; i < (size_t)w * (size_t)h * 4; i += 4) {
            int rest = 255 - pixels[i + 3];
            for (int c = 0; c < 3; c++) pixels[i + (size_t)c] = (uint8_t)kw_least(pixels[i + (size_t)c] + rest, 255);
            pixels[i + 3] = 255;
        }
    }
    size_t size = 0;
    char* out = sys_encode(pixels, (int)w, (int)h, quality < 0 ? -1 : (int)kw_least(quality > 1 ? quality : 1, 100), &size);
    free(pixels);
    if (!out) *why = no_memory;
    *count = (int64_t)size;
    return out;
}
