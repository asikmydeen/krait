/* Letters, icons and pictures of a window on Linux: Pango for texts, Cairo for drawing them and icons, and
   gdk-pixbuf for pictures. All of these are opened when a window is, so a program needs nothing of them to be
   built, and what is used of them is written here. Lengths within a text are in 1/1024 of a point, as in Pango. */
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <math.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <unistd.h>

/* ---- What is used of the libraries. */
typedef struct { void *shape, *lang, *font; uint8_t level, gravity, flags, script; void *language, *extra; } pg_analysis;
typedef struct { int offset, length, count; pg_analysis analysis; } pg_item;
typedef struct pg_list { void* data; struct pg_list *next, *prev; } pg_list;
typedef struct { uint32_t glyph; int32_t width, x, y; uint32_t flags; } pg_info;
typedef struct { int count; pg_info* glyphs; int* clusters; int room; } pg_glyphs;
typedef struct { unsigned int can_break : 1, must_break : 1, is_char : 1, is_white : 1, is_sign : 1, others : 7, is_word_edge : 1, rest : 19; } pg_attr;
typedef struct { int x, y, w, h; } pg_box;
typedef struct { unsigned long index; double x, y; } pg_cairo_glyph;
typedef struct { double x, y, w, h, x_advance, y_advance; } pg_cairo_box;
typedef struct { double xx, yx, xy, yy, x0, y0; } pg_matrix;
enum {
    PG_LTR = 0, PG_RTL = 1, PG_ITALIC = 2, PG_EMPTY = 0x0FFFFFFF, PG_UNKNOWN = 0x10000000,
    PG_ARGB = 0, PG_A8 = 2, PG_ONLY_COLOR_ALPHA = 0x3000, PG_ONLY_ALPHA = 0x2000, PG_GRAY = 2, PG_HINT_NONE = 1, PG_METRICS_OFF = 1,
    PG_HAS_COLOR = 1 << 14, PG_BILINEAR = 2
};

#define PG_GLIB(F) F(void, g_free, (void*)) F(int, g_utf8_validate, (const char*, ssize_t, const char**)) F(void, g_list_free, (pg_list*)) F(int, g_unichar_isalnum, (uint32_t))
#define PG_GOBJECT(F) F(void*, g_object_ref, (void*)) F(void, g_object_unref, (void*)) F(unsigned long, g_signal_connect_data, (void*, const char*, void (*)(void), void*, void (*)(void*, void*), int))
#define PG_GIO(F) \
    F(void*, g_settings_schema_source_get_default, (void)) F(void*, g_settings_schema_source_lookup, (void*, const char*, int)) F(int, g_settings_schema_has_key, (void*, const char*)) \
    F(void, g_settings_schema_unref, (void*)) F(void*, g_settings_new_full, (void*, void*, const char*)) F(char*, g_settings_get_string, (void*, const char*))
#define PG_PANGO(F) \
    F(void*, pango_font_description_new, (void)) F(void*, pango_font_description_from_string, (const char*)) F(void, pango_font_description_free, (void*)) \
    F(const char*, pango_font_description_get_family, (const void*)) F(void, pango_font_description_set_family, (void*, const char*)) F(void, pango_font_description_set_weight, (void*, int)) \
    F(void, pango_font_description_set_style, (void*, int)) F(void, pango_font_description_set_absolute_size, (void*, double)) \
    F(void*, pango_font_map_create_context, (void*)) F(void, pango_context_set_font_description, (void*, const void*)) F(void, pango_context_set_language, (void*, void*)) \
    F(void, pango_context_set_round_glyph_positions, (void*, int)) F(void*, pango_context_load_font, (void*, const void*)) F(void*, pango_language_from_string, (const char*)) \
    F(void*, pango_font_get_metrics, (void*, void*)) F(int, pango_font_metrics_get_ascent, (void*)) F(int, pango_font_metrics_get_descent, (void*)) \
    F(int, pango_font_metrics_get_underline_position, (void*)) F(int, pango_font_metrics_get_underline_thickness, (void*)) F(void, pango_font_metrics_unref, (void*)) \
    F(void, pango_font_get_glyph_extents, (void*, uint32_t, pg_box*, pg_box*)) \
    F(void*, pango_attr_list_new, (void)) F(void, pango_attr_list_insert, (void*, void*)) F(void*, pango_attr_font_features_new, (const char*)) \
    F(int, pango_find_base_dir, (const char*, int)) F(pg_list*, pango_itemize_with_base_dir, (void*, int, const char*, int, int, void*, void*)) F(void, pango_item_free, (pg_item*)) \
    F(pg_glyphs*, pango_glyph_string_new, (void)) F(void, pango_shape_with_flags, (const char*, int, const char*, int, const pg_analysis*, pg_glyphs*, int)) \
    F(void, pango_get_log_attrs, (const char*, int, int, void*, pg_attr*, int))
#define PG_PANGOCAIRO(F) F(void*, pango_cairo_font_map_new, (void)) F(void, pango_cairo_context_set_font_options, (void*, const void*)) F(void*, pango_cairo_font_get_scaled_font, (void*))
#define PG_CAIRO(F) \
    F(int, cairo_version, (void)) F(void*, cairo_font_options_create, (void)) F(void, cairo_font_options_destroy, (void*)) F(void, cairo_font_options_set_antialias, (void*, int)) F(void, cairo_font_options_set_hint_style, (void*, int)) F(void, cairo_font_options_set_hint_metrics, (void*, int)) \
    F(void*, cairo_scaled_font_get_font_face, (void*)) F(void, cairo_scaled_font_get_font_matrix, (void*, pg_matrix*)) F(void, cairo_scaled_font_get_font_options, (void*, void*)) \
    F(void*, cairo_scaled_font_create, (void*, const pg_matrix*, const pg_matrix*, const void*)) F(void, cairo_scaled_font_destroy, (void*)) F(int, cairo_scaled_font_status, (void*)) \
    F(void, cairo_scaled_font_glyph_extents, (void*, const pg_cairo_glyph*, int, pg_cairo_box*)) F(void*, cairo_ft_scaled_font_lock_face, (void*)) F(void, cairo_ft_scaled_font_unlock_face, (void*)) \
    F(void*, cairo_image_surface_create, (int, int, int)) F(void*, cairo_image_surface_create_for_data, (unsigned char*, int, int, int, int)) \
    F(unsigned char*, cairo_image_surface_get_data, (void*)) F(int, cairo_image_surface_get_stride, (void*)) F(void, cairo_surface_flush, (void*)) F(void, cairo_surface_destroy, (void*)) \
    F(int, cairo_surface_status, (void*)) F(int, cairo_surface_write_to_png, (void*, const char*)) F(const char*, cairo_status_to_string, (int)) \
    F(void*, cairo_create, (void*)) F(void, cairo_destroy, (void*)) F(void, cairo_save, (void*)) F(void, cairo_restore, (void*)) F(void, cairo_scale, (void*, double, double)) F(void, cairo_transform, (void*, const pg_matrix*)) \
    F(void, cairo_set_source_rgba, (void*, double, double, double, double)) F(void, cairo_set_scaled_font, (void*, void*)) F(void, cairo_show_glyphs, (void*, const pg_cairo_glyph*, int)) \
    F(void, cairo_new_path, (void*)) F(void, cairo_move_to, (void*, double, double)) F(void, cairo_line_to, (void*, double, double)) F(void, cairo_curve_to, (void*, double, double, double, double, double, double)) \
    F(void, cairo_close_path, (void*)) F(void, cairo_set_fill_rule, (void*, int)) F(void, cairo_fill_preserve, (void*)) F(void, cairo_stroke_preserve, (void*)) \
    F(void, cairo_set_line_width, (void*, double)) F(void, cairo_set_line_cap, (void*, int)) F(void, cairo_set_line_join, (void*, int)) F(void, cairo_set_miter_limit, (void*, double)) \
    F(void, cairo_push_group_with_content, (void*, int)) F(void, cairo_pop_group_to_source, (void*)) F(void, cairo_paint_with_alpha, (void*, double))
#define PG_PIXBUF(F) \
    F(void*, gdk_pixbuf_loader_new, (void)) F(void*, gdk_pixbuf_loader_new_with_type, (const char*, void**)) F(int, gdk_pixbuf_loader_write, (void*, const unsigned char*, size_t, void**)) F(int, gdk_pixbuf_loader_close, (void*, void**)) \
    F(void, gdk_pixbuf_loader_set_size, (void*, int, int)) F(void*, gdk_pixbuf_loader_get_pixbuf, (void*)) F(void*, gdk_pixbuf_loader_get_format, (void*)) F(char*, gdk_pixbuf_format_get_name, (void*)) \
    F(const char*, gdk_pixbuf_get_option, (void*, const char*)) F(int, gdk_pixbuf_get_width, (const void*)) F(int, gdk_pixbuf_get_height, (const void*)) F(int, gdk_pixbuf_get_rowstride, (const void*)) \
    F(int, gdk_pixbuf_get_n_channels, (const void*)) F(const uint8_t*, gdk_pixbuf_read_pixels, (const void*)) F(void*, gdk_pixbuf_scale_simple, (const void*, int, int, int)) \
    F(void*, gdk_pixbuf_new_from_data, (const uint8_t*, int, int, int, int, int, int, void (*)(unsigned char*, void*), void*)) \
    F(int, gdk_pixbuf_save_to_bufferv, (void*, char**, size_t*, const char*, char**, char**, void**))
#define PG_FIELD(ret, name, args) ret (*name) args;
static struct {
    PG_GLIB(PG_FIELD) PG_GOBJECT(PG_FIELD) PG_GIO(PG_FIELD) PG_PANGO(PG_FIELD) PG_PANGOCAIRO(PG_FIELD) PG_CAIRO(PG_FIELD) PG_PIXBUF(PG_FIELD)
} pg;

static void* pg_library(const char* file, const char* name, const char* package) {
    void* lib = dlopen(file, RTLD_NOW | RTLD_LOCAL);
    if (lib) return lib;
    fprintf(stderr, "error: the window needs %s (%s), which this computer does not have: `apt install %s` adds it\n", name, file, package);
    exit(2);
}

static void* pg_symbol(void* lib, const char* symbol, const char* name, const char* package) {
    void* f = dlsym(lib, symbol);
    if (f) return f;
    fprintf(stderr, "error: the %s of this computer is too old for the window, it has no `%s`: `apt install %s` gets a newer one\n", name, symbol, package);
    exit(2);
}

/* Room for `count` in a list that only grows. */
#define PG_ROOM(list, room, count) do { if ((size_t)(count) > (room)) { (room) = (size_t)(count) * 2; (list) = realloc((list), (room) * sizeof *(list)); if (!(list)) abort(); } } while (0)

/* ---- Fonts. A font of Pango gets a number here, which stays. They are even: an icon has an odd one. */
typedef struct { void* font; void* scaled; double scale; int by; bool has_color; } pg_font;
static pg_font* pg_fonts;
static size_t pg_font_count, pg_font_room;

static uint64_t pg_number(void* font) {
    for (size_t i = pg_font_count; i-- > 0;) if (pg_fonts[i].font == font) return (i + 1) * 2;
    PG_ROOM(pg_fonts, pg_font_room, pg_font_count + 1);
    pg_font f = { .font = pg.g_object_ref(font), .scale = -1 };
    void* scaled = pg.pango_cairo_font_get_scaled_font(font);
    /* The third number of a face of FreeType says what it has. */
    const long* face = scaled ? pg.cairo_ft_scaled_font_lock_face(scaled) : NULL;
    if (face) { f.has_color = face[2] & PG_HAS_COLOR; pg.cairo_ft_scaled_font_unlock_face(scaled); }
    pg_fonts[pg_font_count++] = f;
    return pg_font_count * 2;
}

/* What a program asks for, and what is found out for it once. */
typedef struct pg_face {
    struct pg_face* next;
    int64_t size, weight, italic, family, spacing;
    void *context, *attrs, *font;
    uint64_t number;
    pg_item* plain;                     /* how to shape letters of ASCII, if this font has all of them */
    double above, below, line_at, line_high;
} pg_face;
static pg_face* pg_faces[256];
static pg_face* pg_now;                 /* the font for the next functions, and what to do with spaces */
static int64_t pg_spaces;
static void *pg_map, *pg_options, *pg_language;
static char* pg_families[3];

/* ---- Fonts of the program (fonts.c). Fontconfig gets each file under a name of ours, so that no font of the system can be taken for it, and as one that is
   neither bold nor italic: which file it is was decided already, and what is asked for beyond that is what has to be made up. */
#define PG_FONTCONFIG(F) \
    F(int, FcConfigAppFontAddFile, (void*, const unsigned char*)) F(pg_font_set*, FcConfigGetFonts, (void*, int)) F(int, FcPatternDel, (void*, const char*)) \
    F(int, FcPatternAddString, (void*, const char*, const unsigned char*)) F(int, FcPatternAddInteger, (void*, const char*, int)) F(int, FcPatternGetBool, (void*, const char*, int, int*))
typedef struct { int count, room; void** fonts; } pg_font_set;
static struct { PG_FONTCONFIG(PG_FIELD) } fc;
static void (*pg_set_variations)(void* description, const char* variations);

static void pg_name_of(const fn_face* f, char* name) { sprintf(name, "saanru-font-%d", (int)(f - fn_faces)); }
static void pg_add_fonts(void) {
    if (!fn_face_count) return;
    void* lib = pg_library("libfontconfig.so.1", "Fontconfig", "libfontconfig1");
#define PG_LOAD_FC(ret, name, args) *(void**)(void*)&fc.name = pg_symbol(lib, #name, "Fontconfig", "libfontconfig1");
    PG_FONTCONFIG(PG_LOAD_FC)
#undef PG_LOAD_FC
    /* Pango has it from version 1.42 on. Without it a font that can vary is as its file has it. */
    *(void**)(void*)&pg_set_variations = dlsym(dlopen("libpango-1.0.so.0", RTLD_NOW | RTLD_LOCAL), "pango_font_description_set_variations");
    enum { APPLICATION = 1, REGULAR = 80, ROMAN = 0 };
    for (size_t i = 0; i < fn_face_count; i++) {
        /* It wants a path. This is one of a file that is only in memory, and goes with the program. */
        int file = memfd_create("saanru-font", MFD_CLOEXEC);
        char path[64], name[32];
        size_t done = 0;
        ssize_t n = 0;
        while (file >= 0 && done < (size_t)fn_faces[i].size && (n = write(file, fn_faces[i].bytes + done, (size_t)fn_faces[i].size - done)) > 0) done += (size_t)n;
        snprintf(path, sizeof path, "/proc/self/fd/%d", file);
        pg_font_set* set = fc.FcConfigGetFonts(NULL, APPLICATION);
        int before = set ? set->count : 0;
        bool is_there = file >= 0 && done == (size_t)fn_faces[i].size && fc.FcConfigAppFontAddFile(NULL, (const unsigned char*)path);
        set = fc.FcConfigGetFonts(NULL, APPLICATION);
        if (!is_there || !set || set->count == before) { fprintf(stderr, "error: the window cannot use a font of the program, which this system does not know\n"); exit(2); }
        pg_name_of(&fn_faces[i], name);
        /* One that can vary is there once for each style that it names, and once as itself. */
        int varies = 0, one = 0;
        for (int k = before; k < set->count; k++) varies |= !fc.FcPatternGetBool(set->fonts[k], "variable", 0, &one) && one;
        for (int k = before; k < set->count; k++) {
            void* p = set->fonts[k];
            bool is_it = !varies || (!fc.FcPatternGetBool(p, "variable", 0, &one) && one);
            static const char* const said[] = { "family", "familylang", "weight", "slant" };
            for (int j = 0; j < 4; j++) fc.FcPatternDel(p, said[j]);
            fc.FcPatternAddString(p, "family", (const unsigned char*)(is_it ? name : "saanru-font-none"));
            fc.FcPatternAddInteger(p, "weight", REGULAR);
            fc.FcPatternAddInteger(p, "slant", ROMAN);
        }
    }
}
/* Says which font of the program it is, and which others are asked for signs that it does not have. */
static void pg_describe_own(void* d, const fn_part* stack, int64_t size, int64_t weight, bool is_italic) {
    char names[1024] = "", axes[96] = "", name[32];
    double high = (double)size / 64;
    fn_choice c = fn_choose(fn_members[stack->first], weight, is_italic, high);
    for (size_t i = 0; i < stack->count && strlen(names) + 64 < sizeof names; i++) {
        pg_name_of(fn_choose(fn_members[stack->first + i], weight, is_italic, high).face, name);
        strcat(strcat(names, name), ",");
    }
    strncat(names, pg_families[stack->generic], sizeof names - strlen(names) - 1);
    pg.pango_font_description_set_family(d, names);
    pg.pango_font_description_set_weight(d, c.is_bold ? 700 : 400);
    pg.pango_font_description_set_style(d, c.leans ? PG_ITALIC : 0);
    const char* const tags[] = { "wght", "opsz", "ital" };
    const double at[] = { c.weight, c.size, c.italic };
    for (int i = 0; i < 3; i++) if (at[i] >= 0) sprintf(axes + strlen(axes), "%s%s=%d.%03d", *axes ? "," : "", tags[i], (int)at[i], (int)(at[i] * 1000) % 1000);
    if (*axes && pg_set_variations) pg_set_variations(d, axes);
}

static pg_face* pg_new_face(int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing) {
    pg_face* f = calloc(1, sizeof *f);
    if (!f) abort();
    f->size = size; f->weight = weight; f->italic = italic; f->family = family; f->spacing = spacing;
    void* d = pg.pango_font_description_new();
    const fn_part* stack = fn_stack_of(family);
    if (stack) pg_describe_own(d, stack, size, weight, italic);
    else {
        pg.pango_font_description_set_family(d, pg_families[family == 1 || family == 2 ? family : 0]);
        pg.pango_font_description_set_weight(d, weight < 100 ? 100 : weight > 900 ? 900 : (int)weight);
        pg.pango_font_description_set_style(d, italic ? PG_ITALIC : 0);
    }
    pg.pango_font_description_set_absolute_size(d, (double)(size < 1 ? 1 : size) * 16);
    f->context = pg.pango_font_map_create_context(pg_map);
    pg.pango_cairo_context_set_font_options(f->context, pg_options);
    pg.pango_context_set_round_glyph_positions(f->context, 0);
    pg.pango_context_set_language(f->context, pg_language);
    pg.pango_context_set_font_description(f->context, d);
    f->font = pg.pango_context_load_font(f->context, d);
    pg.pango_font_description_free(d);
    if (!f->font) { fprintf(stderr, "error: the window needs a font, and this computer has none: `apt install fonts-dejavu-core` adds one\n"); exit(2); }
    f->number = pg_number(f->font);
    void* m = pg.pango_font_get_metrics(f->font, pg_language);
    f->above = pg.pango_font_metrics_get_ascent(m) / 1024.0;
    f->below = pg.pango_font_metrics_get_descent(m) / 1024.0;
    f->line_at = pg.pango_font_metrics_get_underline_position(m) / 1024.0;
    f->line_high = pg.pango_font_metrics_get_underline_thickness(m) / 1024.0;
    pg.pango_font_metrics_unref(m);
    f->attrs = pg.pango_attr_list_new();
    /* Letters with space between them are not drawn as one. */
    if (spacing) pg.pango_attr_list_insert(f->attrs, pg.pango_attr_font_features_new("liga=0, clig=0"));
    char all[96];
    for (int i = 0; i < 95; i++) all[i] = (char)(' ' + i);
    pg_list* items = pg.pango_itemize_with_base_dir(f->context, PG_LTR, all, 0, 95, f->attrs, NULL);
    for (pg_list* i = items; i; i = i->next) {
        pg_item* item = i->data;
        if (item->length == 95 && item->analysis.font == f->font) f->plain = item; else pg.pango_item_free(item);
    }
    pg.g_list_free(items);
    return f;
}

void kw_with_font(int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing, int64_t white_space) {
    pg_spaces = white_space;
#define PG_IS(f) ((f)->size == size && (f)->weight == weight && (f)->italic == italic && (f)->family == family && (f)->spacing == spacing)
    if (pg_now && PG_IS(pg_now)) return;
    pg_face** at = &pg_faces[((uint64_t)(size * 31 + weight * 7 + italic * 3 + family * 5 + spacing) * 0x9E3779B97F4A7C15ull) >> 56];
    while (*at && !PG_IS(*at)) at = &(*at)->next;
#undef PG_IS
    if (!*at) *at = pg_new_face(size, weight, italic, family, spacing);
    pg_now = *at;
}

/* ---- Texts. One is shaped once: what is drawn together, such as a letter with its accent, is a cluster, and
   those are in the order of the text. Lines are made of clusters, so they need no shaping again. */
typedef struct { uint32_t at; int32_t width; uint32_t glyph; } pg_cluster;    /* its first byte, and its first glyph */
typedef struct { uint32_t glyph; int32_t x, y; } pg_glyph;                    /* seen from the left of its cluster */
typedef struct { uint64_t font; uint32_t first; uint8_t level, base; } pg_run;    /* clusters of one font and direction; odd levels go to the left */
/* Clusters from `first` on and before `end`; from `solid` on there are only spaces. `is_soft` for want of room. */
typedef struct { uint32_t first, solid, end; bool is_soft; uint8_t base; int64_t wide, gap; } pg_line;
typedef struct { int64_t room; size_t count; pg_line one, *list; } pg_lines;
/* What is known of the sign that begins at a byte. */
enum { PG_BREAK = 1, PG_SIGN = 2, PG_WHITE = 4, PG_HARD = 8, PG_TAB = 16, PG_CLEAR = 32, PG_GONE = 64, PG_LOOSE = 128 };
typedef struct pg_text {
    struct pg_text* next;
    uint64_t hash;
    pg_face* face;
    int64_t spaces;
    size_t byte_count, size;            /* of what the program gave, and of all this */
    const char *bytes, *text;           /* the second is what is drawn */
    bool is_latin;
    uint32_t length, count, run_count;
    pg_run* runs;
    pg_cluster* clusters;               /* one more than there are, for the end */
    pg_glyph* glyphs;
    uint8_t* flags;                     /* for each byte, and the end */
    int64_t narrow, wide;
    pg_lines plain, others[2];          /* without breaks, and for the last widths */
    int oldest;
} pg_text;

/* While a text is made: */
static pg_run* pg_new_runs;
static pg_cluster* pg_new_clusters;
static pg_glyph* pg_new_glyphs;
static uint8_t* pg_new_flags;
static pg_attr* pg_attrs;
static char* pg_new_chars;
static pg_line* pg_new_lines;
static size_t pg_run_count, pg_run_room, pg_cluster_count, pg_cluster_room, pg_glyph_count, pg_glyph_room, pg_flag_room, pg_attr_room, pg_char_room, pg_line_room;
static pg_glyphs* pg_shaped;

/* The bytes as they can be shown: UTF-8, else read as Latin-1, and without zeros, at which GLib would stop.
   With `collapses` many spaces are one. */
static const char* pg_clean(const char* p, size_t* count, bool collapses, bool* is_latin) {
    size_t n = *count;
    bool has_high = false, has_zero = false, was_space = true, has_gaps = false;
    for (size_t i = 0; i < n; i++) {
        uint8_t c = (uint8_t)p[i];
        if (c > ' ') { has_high |= c >= 0x80; was_space = false; continue; }
        has_zero |= !c;
        bool is_space = c == ' ' || c == '\t' || c == '\n' || c == '\r';
        has_gaps |= is_space && (was_space || c != ' ');
        was_space = is_space;
    }
    has_gaps = collapses && (has_gaps || (was_space && n));
    *is_latin = false;
    if (has_zero) {
        PG_ROOM(pg_new_chars, pg_char_room, n * 2 + 1);
        for (size_t i = 0; i < n; i++) pg_new_chars[i] = p[i] ? p[i] : 1;
        p = pg_new_chars;
    }
    if (has_high && !pg.g_utf8_validate(p, (ssize_t)n, NULL)) {
        PG_ROOM(pg_new_chars, pg_char_room, n * 2 + 1);
        if (p != pg_new_chars) memcpy(pg_new_chars, p, n);
        size_t to = n;
        for (size_t i = 0; i < n; i++) to += (uint8_t)pg_new_chars[i] >= 0x80;
        *count = to;
        for (size_t i = n; i-- > 0;) {
            uint8_t c = (uint8_t)pg_new_chars[i];
            if (c >= 0x80) { pg_new_chars[--to] = (char)(0x80 | (c & 0x3F)); pg_new_chars[--to] = (char)(0xC0 | c >> 6); } else pg_new_chars[--to] = (char)c;
        }
        *is_latin = true;
        n = *count;
        p = pg_new_chars;
    }
    if (!has_gaps) return p;
    PG_ROOM(pg_new_chars, pg_char_room, n + 1);
    size_t to = 0;
    bool gap = false;
    for (size_t i = 0; i < n; i++) {
        char c = p[i];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r') { gap = to > 0; continue; }
        if (gap) pg_new_chars[to++] = ' ';
        gap = false;
        pg_new_chars[to++] = c;
    }
    *count = to;
    return pg_new_chars;
}

/* The sign of valid UTF-8 that begins here, and how many bytes it has. */
static uint32_t pg_sign(const char* s, int* n) {
    const uint8_t* b = (const uint8_t*)s;
    if (b[0] < 0x80) { *n = 1; return b[0]; }
    if (b[0] < 0xE0) { *n = 2; return (b[0] & 31u) << 6 | (b[1] & 63u); }
    if (b[0] < 0xF0) { *n = 3; return (b[0] & 15u) << 12 | (b[1] & 63u) << 6 | (b[2] & 63u); }
    *n = 4;
    return (b[0] & 7u) << 18 | (b[1] & 63u) << 12 | (b[2] & 63u) << 6 | (b[3] & 63u);
}

/* What Pango knows of each sign, and the end. */
static const pg_attr* pg_attrs_of(const char* text, size_t n) {
    size_t signs = 1;
    bool is_indic = false;
    for (size_t i = 0; i < n; i++) { signs += ((uint8_t)text[i] & 0xC0) != 0x80; is_indic |= (uint8_t)text[i] == 0xE0; }
    PG_ROOM(pg_attrs, pg_attr_room, signs);
    memset(pg_attrs, 0, signs * sizeof *pg_attrs);
    pg.pango_get_log_attrs(text, (int)n, -1, pg_language, pg_attrs, (int)signs);
    /* Letters that a virama joins are one sign in Devanagari, Bengali, Gujarati, Oriya, Telugu and Malayalam: rule GB9c of
       Unicode, which came later than most versions of Pango. */
    if (!is_indic) return pg_attrs;
    bool is_joined = false;
    int size;
    for (size_t i = 0, k = 0; i < n; i += (size_t)size, k++) {
        uint32_t c = pg_sign(text + i, &size), block = c >> 7, at = c & 127;
        bool is_one = block == 0x12 || block == 0x13 || block == 0x15 || block == 0x16 || block == 0x18 || block == 0x1A;
        if (is_joined && is_one && ((at >= 0x15 && at <= 0x39) || (at >= 0x58 && at <= 0x5F))) pg_attrs[k].is_sign = 0;
        is_joined = (is_one && at == 0x4D) || (is_joined && (c == 0x200D || (is_one && at == 0x3C)));
    }
    return pg_attrs;
}

/* Letters of Thai, Lao, Burmese and Khmer, whose words have no spaces between them. */
static bool pg_is_thai(uint32_t c) { return (c >= 0x0E00 && c < 0x0F00) || (c >= 0x1000 && c < 0x10A0) || (c >= 0x1780 && c < 0x1800); }
/* These, and signs that can be apart from each other, as in Chinese. */
static bool pg_is_loose(uint32_t c) { return c >= 0x2E80 || pg_is_thai(c); }

static void pg_find_flags(const char* text, size_t n, bool keeps) {
    PG_ROOM(pg_new_flags, pg_flag_room, n + 1);
    memset(pg_new_flags, 0, n + 1);
    pg_new_flags[n] = PG_SIGN;
    if (!n) return;
    const pg_attr* a = pg_attrs_of(text, n);
    int size;
    for (size_t i = 0; i < n; i += (size_t)size, a++) {
        uint32_t c = pg_sign(text + i, &size);
        int f = (i && a->can_break && a->is_sign ? PG_BREAK : 0) | (a->is_sign ? PG_SIGN : 0) | (pg_is_loose(c) ? PG_LOOSE : 0);
        if (c == ' ') f |= PG_WHITE | PG_CLEAR;
        else if (c == '\t') f |= PG_WHITE | PG_TAB | PG_CLEAR;
        else if (c == '\n' && keeps) f |= PG_HARD | PG_CLEAR | PG_GONE | PG_SIGN;
        else if (c < ' ' || (c >= 0x7F && c < 0xA0) || c == 0x2028 || c == 0x2029) f |= PG_CLEAR | PG_GONE;
        /* A space that keeps words together is as good as a letter. */
        else if (a->is_white && c != 0xA0 && c != 0x2007 && c != 0x202F) f |= PG_WHITE;
        pg_new_flags[i] = (uint8_t)f;
    }
    pg_new_flags[0] |= PG_SIGN;
}

static void pg_add_run(uint64_t font, int level, int base) {
    pg_run* last = pg_run_count ? &pg_new_runs[pg_run_count - 1] : NULL;
    if (last && last->font == font && last->level == level && last->base == base) return;
    if (last && last->first == pg_cluster_count) pg_run_count--;
    PG_ROOM(pg_new_runs, pg_run_room, pg_run_count + 1);
    pg_new_runs[pg_run_count++] = (pg_run){ font, (uint32_t)pg_cluster_count, (uint8_t)level, (uint8_t)base };
}

/* Takes the glyphs of a cluster that begins at the byte `at`. */
static void pg_add_cluster(const pg_face* f, void* font, size_t at, const pg_info* g, int count) {
    int flags = pg_new_flags[at];
    int32_t x = 0;
    PG_ROOM(pg_new_clusters, pg_cluster_room, pg_cluster_count + 2);
    PG_ROOM(pg_new_glyphs, pg_glyph_room, pg_glyph_count + (size_t)count);
    pg_cluster* c = &pg_new_clusters[pg_cluster_count++];
    *c = (pg_cluster){ (uint32_t)at, 0, (uint32_t)pg_glyph_count };
    if (flags & (PG_GONE | PG_TAB)) return;
    for (int i = 0; i < count; i++) {
        uint32_t glyph = g[i].glyph;
        int32_t width = g[i].width;
        if (glyph != PG_EMPTY && glyph & PG_UNKNOWN) {
            /* No font has it: the box that the font draws for that. */
            pg_box box = { 0, 0, 0, 0 };
            glyph = 0;
            if (font) pg.pango_font_get_glyph_extents(font, 0, NULL, &box);
            width = box.w;
        }
        if (glyph != PG_EMPTY && font && !(flags & PG_CLEAR)) pg_new_glyphs[pg_glyph_count++] = (pg_glyph){ glyph, x + g[i].x, g[i].y };
        x += width;
    }
    c->width = x > 0 ? x + (int32_t)(f->spacing / 4) : x;
}

/* Shapes what is in `item`, which begins at the byte `at` of the paragraph from `start` to `end`. */
static void pg_shape(const pg_face* f, const char* text, size_t start, size_t end, size_t at, size_t n, const pg_analysis* how, int base) {
    pg.pango_shape_with_flags(text + at, (int)n, text + start, (int)(end - start), how, pg_shaped, 0);
    uint64_t number = how->font == f->font ? f->number : how->font ? pg_number(how->font) : 0;
    const pg_info* g = pg_shaped->glyphs;
    const int* of = pg_shaped->clusters;
    int count = pg_shaped->count, level = how->level;
    bool is_back = level & 1;
    pg_add_run(number, level, base);
    for (int from = is_back ? count : 0, to; is_back ? from > 0 : from < count; from = to) {
        int cluster = of[is_back ? from - 1 : from];
        to = from;
        if (is_back) while (to > 0 && of[to - 1] == cluster) to--; else while (to < count && of[to] == cluster) to++;
        size_t byte = at + (size_t)cluster;
        /* The parts between tabs have an order of their own. */
        bool is_tab = pg_new_flags[byte] & PG_TAB;
        if (is_tab) pg_add_run(0, base, base);
        pg_add_cluster(f, how->font, byte, is_back ? g + to : g + from, is_back ? from - to : to - from);
        if (is_tab) pg_add_run(number, level, base);
    }
}

static int64_t pg_width_of(const pg_text* t, uint32_t cluster, int64_t from) {
    enum { STOP = 28 * 1024 };          /* as on the Mac */
    const pg_cluster* c = &t->clusters[cluster];
    return t->flags[c->at] & PG_TAB ? STOP - from % STOP : c->width;
}

/* The line of all from `first` on and before `end`. */
static pg_line pg_line_of(const pg_text* t, uint32_t first, uint32_t end) {
    pg_line l = { .first = first, .solid = first, .end = end };
    int64_t w = 0;
    for (uint32_t i = first; i < end; i++) {
        w += pg_width_of(t, i, w);
        if (!(t->flags[t->clusters[i].at] & PG_WHITE)) { l.solid = i + 1; l.wide = w; }
    }
    l.gap = w - l.wide;
    size_t low = 0, high = t->run_count;
    while (low + 1 < high) { size_t middle = (low + high) / 2; if (t->runs[middle].first <= first) low = middle; else high = middle; }
    if (first < t->count) l.base = t->runs[low].base;
    return l;
}

/* The end of the line that begins at `first`: as much as is within `room`, and at least one sign. */
static uint32_t pg_end_of(const pg_text* t, uint32_t first, int64_t room, bool* is_soft) {
    int64_t w = 0;
    uint32_t word = first, sign = first, i = first;
    *is_soft = false;
    for (; i < t->count; i++) {
        int flags = t->flags[t->clusters[i].at];
        if (flags & PG_HARD) return i;
        if (flags & PG_BREAK) word = i;
        if (flags & PG_SIGN) sign = i;
        w += pg_width_of(t, i, w);
        /* Spaces at the end of a line may be outside. */
        if (room < 0 || w <= room || flags & PG_WHITE) continue;
        if (word > first || sign > first) { *is_soft = true; return word > first ? word : sign; }
    }
    return i;
}

static void pg_break(const pg_text* t, int64_t room, pg_lines* out) {
    size_t count = 0;
    uint32_t at = 0;
    bool is_soft, goes_on = t->count > 0;
    while (goes_on) {
        uint32_t end = pg_end_of(t, at, room, &is_soft);
        PG_ROOM(pg_new_lines, pg_line_room, count + 1);
        pg_new_lines[count] = pg_line_of(t, at, end);
        pg_new_lines[count++].is_soft = is_soft;
        /* An end of line at the end starts one more. */
        goes_on = end < t->count;
        at = is_soft ? end : end + 1;
    }
    out->room = room;
    out->count = count;
    out->list = &out->one;
    if (count > 1) {
        out->list = malloc(count * sizeof *out->list);
        if (!out->list) abort();
    }
    if (count) memcpy(out->list, pg_new_lines, count * sizeof *out->list);
}

static void pg_find_widths(pg_text* t) {
    int64_t w = 0;
    bool was_white = false, was_loose = false;
    for (size_t i = 0; i < t->plain.count; i++) if (t->plain.list[i].wide > t->wide) t->wide = t->plain.list[i].wide;
    if (t->spaces == 1) { t->narrow = t->wide; return; }
    for (uint32_t i = 0; i < t->count; i++) {
        int flags = t->flags[t->clusters[i].at];
        /* A word with a hyphen is one part, but one of Chinese can break between any two signs. */
        if (flags & (PG_HARD | PG_TAB) || (flags & PG_BREAK && (was_white || was_loose || flags & PG_LOOSE))) w = 0;
        was_white = flags & (PG_WHITE | PG_HARD);
        was_loose = flags & PG_LOOSE;
        w += t->clusters[i].width;
        if (!was_white && w > t->narrow) t->narrow = w;
    }
}

static pg_text* pg_new_text(const char* p, size_t n, uint64_t hash) {
    pg_face* f = pg_now;
    bool is_latin, keeps = pg_spaces == 2;
    size_t length = n;
    const char* text = pg_clean(p, &length, !keeps, &is_latin);
    pg_find_flags(text, length, keeps);
    pg_run_count = pg_cluster_count = pg_glyph_count = 0;
    bool is_plain = f->plain != NULL;
    for (size_t i = 0; is_plain && i < length; i++) is_plain = (uint8_t)text[i] < 0x7F && ((uint8_t)text[i] >= ' ' || text[i] == '\n');
    for (size_t start = 0; start < length;) {
        const char* hard = keeps ? memchr(text + start, '\n', length - start) : NULL;
        size_t end = hard ? (size_t)(hard - text) : length;
        int base = 0;
        if (end > start && is_plain) {
            pg_shape(f, text, start, end, start, end - start, &f->plain->analysis, 0);
        } else if (end > start) {
            base = pg.pango_find_base_dir(text + start, (int)(end - start)) == PG_RTL;
            pg_list* items = pg.pango_itemize_with_base_dir(f->context, base ? PG_RTL : PG_LTR, text, (int)start, (int)(end - start), f->attrs, NULL);
            for (pg_list* i = items; i; i = i->next) {
                pg_item* item = i->data;
                pg_shape(f, text, start, end, (size_t)item->offset, (size_t)item->length, &item->analysis, base);
                pg.pango_item_free(item);
            }
            pg.g_list_free(items);
        }
        if (hard) {
            pg_add_run(0, base, base);
            pg_add_cluster(f, NULL, end++, NULL, 0);
        }
        start = end;
    }
    PG_ROOM(pg_new_clusters, pg_cluster_room, pg_cluster_count + 1);
    pg_new_clusters[pg_cluster_count] = (pg_cluster){ (uint32_t)length, 0, (uint32_t)pg_glyph_count };

    /* All of it is in one piece of memory, those first that need the most even address. */
    bool is_same = length == n && (n == 0 || memcmp(text, p, n) == 0);
    size_t runs = pg_run_count * sizeof(pg_run), clusters = (pg_cluster_count + 1) * sizeof(pg_cluster), glyphs = pg_glyph_count * sizeof(pg_glyph);
    size_t size = sizeof(pg_text) + runs + clusters + glyphs + length + 1 + length + (is_same ? 0 : n);
    pg_text* t = calloc(1, size);
    if (!t) abort();
    char* at = (char*)(t + 1);
#define PG_KEEP(field, from, bytes) do { t->field = (void*)at; if (bytes) memcpy(at, from, bytes); at += (bytes); } while (0)
    PG_KEEP(runs, pg_new_runs, runs);
    PG_KEEP(clusters, pg_new_clusters, clusters);
    PG_KEEP(glyphs, pg_new_glyphs, glyphs);
    PG_KEEP(flags, pg_new_flags, length + 1);
    PG_KEEP(text, text, length);
    t->bytes = t->text;
    if (!is_same) PG_KEEP(bytes, p, n);
#undef PG_KEEP
    t->hash = hash;
    t->face = f;
    t->spaces = pg_spaces;
    t->byte_count = n;
    t->size = size;
    t->is_latin = is_latin;
    t->length = (uint32_t)length;
    t->count = (uint32_t)pg_cluster_count;
    t->run_count = (uint32_t)pg_run_count;
    t->others[0].room = t->others[1].room = -1;
    pg_break(t, -1, &t->plain);
    pg_find_widths(t);
    return t;
}

/* Texts are kept in two halves. When the first is full, the second, with what was not used since the last time,
   goes, and the first is the second then. So a text that was just asked for stays while another one is made. */
enum { PG_MOST_TEXTS = 25000, PG_MOST_BYTES = 32 << 20 };
typedef struct { pg_text** at; size_t room, count, bytes; } pg_half;
static pg_half pg_halves[2];
static pg_text* pg_last;
static const pg_text* pg_path_of;        /* whose way `caret.c` has, in lines of this room */
static int64_t pg_path_room;

static void pg_forget(pg_half* h) {
    for (size_t i = 0; i < h->room; i++) while (h->at[i]) {
        pg_text* t = h->at[i];
        h->at[i] = t->next;
        if (t == pg_last) pg_last = NULL;
        if (t == pg_path_of) pg_path_of = NULL;
        pg_lines* all[] = { &t->plain, &t->others[0], &t->others[1] };
        for (int k = 0; k < 3; k++) if (all[k]->list != &all[k]->one) free(all[k]->list);
        free(t);
    }
    h->count = h->bytes = 0;
}

static void pg_put(pg_text* t) {
    if (pg_halves[0].count >= PG_MOST_TEXTS || pg_halves[0].bytes >= PG_MOST_BYTES) {
        pg_half h = pg_halves[1];
        pg_forget(&h);
        pg_halves[1] = pg_halves[0];
        pg_halves[0] = h;
    }
    pg_half* h = &pg_halves[0];
    if (h->count >= h->room) {
        size_t room = h->room ? h->room * 2 : 1024;
        pg_text** at = calloc(room, sizeof *at);
        if (!at) abort();
        for (size_t i = 0; i < h->room; i++) while (h->at[i]) {
            pg_text* one = h->at[i];
            h->at[i] = one->next;
            one->next = at[one->hash & (room - 1)];
            at[one->hash & (room - 1)] = one;
        }
        free(h->at);
        h->at = at;
        h->room = room;
    }
    pg_text** slot = &h->at[t->hash & (h->room - 1)];
    t->next = *slot;
    *slot = t;
    h->count++;
    h->bytes += t->size;
}

static uint64_t pg_hash(const char* p, size_t n, uint64_t h) {
    for (; n >= 8; p += 8, n -= 8) { uint64_t x; memcpy(&x, p, 8); h = (h ^ x) * 0x9E3779B97F4A7C15ull; h ^= h >> 32; }
    uint64_t x = n;
    for (size_t i = 0; i < n; i++) x = x << 8 | (uint8_t)p[i];
    h = (h ^ x) * 0xC2B2AE3D27D4EB4Full;
    return h ^ h >> 29;
}

static pg_text* pg_text_of(const char* p, int64_t count) {
    size_t n = count > 0 ? (size_t)count : 0;
    uint64_t hash = pg_hash(p, n, (uint64_t)(uintptr_t)pg_now * 31 + (uint64_t)pg_spaces);
    for (int i = 0; i < 2; i++) {
        pg_half* h = &pg_halves[i];
        if (!h->room) continue;
        for (pg_text** at = &h->at[hash & (h->room - 1)]; *at; at = &(*at)->next) {
            pg_text* t = *at;
            if (t->hash != hash || t->face != pg_now || t->spaces != pg_spaces || t->byte_count != n || (n && memcmp(t->bytes, p, n))) continue;
            if (i) { *at = t->next; h->count--; h->bytes -= t->size; pg_put(t); }
            return t;
        }
    }
    kw_shaped(n);
    pg_text* t = pg_new_text(p, n, hash);
    pg_put(t);
    return t;
}

/* Its lines, which are at most 1/64 wider than `room`, so that a text has room in the box it was measured for. */
static const pg_lines* pg_lines_of(pg_text* t, int64_t room) {
    if (room < 0 || t->spaces == 1) return &t->plain;
    room = (room > INT64_MAX / 32 ? INT64_MAX / 32 : room + 1) * 16;
    if (t->wide <= room) return &t->plain;
    for (int i = 0; i < 2; i++) if (t->others[i].room == room) return &t->others[i];
    pg_lines* l = &t->others[t->oldest];
    t->oldest ^= 1;
    if (l->list != &l->one) free(l->list);
    pg_break(t, room, l);
    return l;
}

/* Between bytes that the program knows and those of what is drawn. A byte within a sign is its end. */
static size_t pg_place_of(const pg_text* t, int64_t byte) {
    size_t at = byte < 0 ? 0 : (size_t)byte, n = t->length;
    if (t->is_latin) {
        size_t most = at < t->byte_count ? at : t->byte_count;
        at = 0;
        for (size_t i = 0; i < most; i++) at += 1 + ((uint8_t)t->bytes[i] >= 0x80);
    }
    if (at > n) at = n;
    while (at < n && ((uint8_t)t->text[at] & 0xC0) == 0x80) at++;
    return at;
}
static int64_t pg_byte_of(const pg_text* t, size_t at) {
    if (!t->is_latin) return (int64_t)at;
    size_t byte = 0;
    for (size_t i = 0; i < at && byte < t->byte_count; byte++) i += 1 + ((uint8_t)t->bytes[byte] >= 0x80);
    return (int64_t)byte;
}

int64_t kw_measure(const char* p, int64_t n, int64_t room) {
    pg_last = pg_text_of(p, n);
    return (int64_t)pg_lines_of(pg_last, room)->count;
}
static int64_t pg_up(int64_t x) { return (x + 15) / 16; }
int64_t kw_narrow(void) { return pg_last ? pg_up(pg_last->narrow) : 0; }
int64_t kw_wide(void) { return pg_last ? pg_up(pg_last->wide) : 0; }
/* How far the letters go above and below their line, in whole pixels of the screen as in browsers. */
static int64_t pg_whole(double x) { double scale = kw_scale_now(); return (int64_t)llround(round(x * scale) / scale * 64); }
int64_t kw_above(void) { return pg_whole((pg_last ? pg_last->face : pg_now)->above); }
int64_t kw_below(void) { return pg_whole((pg_last ? pg_last->face : pg_now)->below); }

/* ---- Where what is in a line. Its parts of one direction, from left to right as they are seen. */
typedef struct { uint32_t first, end; const pg_run* run; int level; int64_t x, wide; } pg_piece;
static pg_piece* pg_pieces;
static size_t pg_piece_count, pg_piece_room;

/* Puts the clusters from `first` on and before `end` there, with the left end at `x`, and says where the right end is.
   What is from `solid` on, which are spaces, goes in the direction of the paragraph. */
static int64_t pg_lay(const pg_text* t, uint32_t first, uint32_t solid, uint32_t end, int base, int64_t x) {
    int64_t w = 0;
    int most = 0;
    pg_piece_count = 0;
    if (first >= end) return x;
    size_t low = 0, high = t->run_count;
    while (low + 1 < high) { size_t middle = (low + high) / 2; if (t->runs[middle].first <= first) low = middle; else high = middle; }
    for (const pg_run* r = &t->runs[low]; first < end; r++) {
        uint32_t stop = r + 1 < t->runs + t->run_count && r[1].first < end ? r[1].first : end;
        while (first < stop) {
            pg_piece p = { .first = first, .end = first < solid && stop > solid ? solid : stop, .run = r, .level = first < solid ? r->level : base };
            for (uint32_t i = first; i < p.end; i++) p.wide += pg_width_of(t, i, w + p.wide);
            w += p.wide;
            if (p.level > most) most = p.level;
            PG_ROOM(pg_pieces, pg_piece_room, pg_piece_count + 1);
            pg_pieces[pg_piece_count++] = p;
            first = p.end;
        }
    }
    /* The highest levels are turned around first: rule L2 of the bidirectional algorithm of Unicode. */
    for (int level = most; level > 0; level--) for (size_t i = 0; i < pg_piece_count; i++) {
        size_t k = i;
        while (k < pg_piece_count && pg_pieces[k].level >= level) k++;
        for (size_t a = i, b = k; a + 1 < b; a++) { pg_piece p = pg_pieces[a]; pg_pieces[a] = pg_pieces[--b]; pg_pieces[b] = p; }
        i = k;
    }
    for (size_t i = 0; i < pg_piece_count; i++) { pg_pieces[i].x = x; x += pg_pieces[i].wide; }
    return x;
}

/* A line begins at 0. Where one to the left was broken, the spaces at its end are left of that. */
static int64_t pg_lay_line(const pg_text* t, const pg_line* l) { return pg_lay(t, l->first, l->solid, l->end, l->base, l->is_soft && l->base ? -l->gap : 0); }

static int pg_signs_in(const pg_text* t, uint32_t cluster) {
    int n = 0;
    for (uint32_t i = t->clusters[cluster].at + 1; i < t->clusters[cluster + 1].at; i++) n += (t->flags[i] & PG_SIGN) != 0;
    return n + 1;
}

/* How far the place `at` is from the left in the pieces: at the side of the sign behind it where that begins, and at the
   end of all at the other side of the last one. A cluster of several signs has them side by side. */
static int64_t pg_x_of(const pg_text* t, size_t at) {
    uint32_t last = 0;
    const pg_piece* end = NULL;
    for (size_t i = 0; i < pg_piece_count; i++) {
        const pg_piece* p = &pg_pieces[i];
        if (!end || p->end > last) { last = p->end; end = p; }
        if (at < t->clusters[p->first].at || at >= t->clusters[p->end].at) continue;
        uint32_t low = p->first, high = p->end;
        while (low + 1 < high) { uint32_t middle = low + (high - low) / 2; if (t->clusters[middle].at <= at) low = middle; else high = middle; }
        int64_t x = 0, wide = p->wide;
        if (!(t->flags[t->clusters[low].at] & PG_TAB)) {
            wide = t->clusters[low].width;
            for (uint32_t k = p->first; k < low; k++) x += t->clusters[k].width;
        }
        int before = 0;
        for (size_t k = t->clusters[low].at + 1; k <= at; k++) before += (t->flags[k] & PG_SIGN) != 0;
        if (before) x += wide * before / pg_signs_in(t, low);
        return p->level & 1 ? p->x + p->wide - x : p->x + x;
    }
    if (!end) return 0;
    return end->level & 1 ? end->x : end->x + end->wide;
}

/* The same for a caret, which stays with the sign before it where the direction changes, as on the Mac: so it is where one has just typed. */
static int64_t pg_caret_x(const pg_text* t, size_t at) {
    for (size_t i = 0; i < pg_piece_count; i++) {
        const pg_piece* p = &pg_pieces[i];
        if (t->clusters[p->end].at == at && p->end > p->first) return p->level & 1 ? p->x : p->x + p->wide;
    }
    return pg_x_of(t, at);
}

/* The nearest place where a caret can be. Outside of the pieces it is `start` or `end`. */
static size_t pg_at_x(const pg_text* t, int64_t x, size_t start, size_t end, int base) {
    if (!pg_piece_count) return start;
    const pg_piece* last = &pg_pieces[pg_piece_count - 1];
    if (x + 8 < pg_pieces[0].x) return base ? end : start;
    if (x > last->x + last->wide + 8) return base ? start : end;
    const pg_piece* p = pg_pieces;
    while (p < last && x >= p->x + p->wide) p++;
    bool is_back = p->level & 1;
    int64_t from = is_back ? p->x + p->wide - x : x - p->x;    /* in the direction in which it is read */
    uint32_t i = p->first;
    int64_t wide = p->wide, way = 0;
    if (!(t->flags[t->clusters[i].at] & PG_TAB)) for (; wide = t->clusters[i].width, i + 1 < p->end && from >= wide; i++) { from -= wide; way += wide; }
    int signs = pg_signs_in(t, i);
    int64_t nearest = wide > 0 ? (from * signs * 2 + wide) / (wide * 2) : 0;
    if (nearest > signs) nearest = signs;
    size_t at = t->clusters[i].at, stop = t->clusters[i + 1].at;
    if (nearest == signs) at = stop;
    else for (int64_t k = nearest; k > 0; k--) do at++; while (!(t->flags[at] & PG_SIGN));
    /* A sign can be several clusters. */
    while (at > start && at < end && !(t->flags[at] & PG_SIGN)) if (nearest) at++; else at--;
    /* Where two directions meet, two places have a side there, but a caret is shown there for only one of them. */
    int64_t side = way + wide * nearest / signs;
    side = is_back ? p->x + p->wide - side : p->x + side;
    if (pg_caret_x(t, at) == side) return at;
    for (size_t k = 0; k < pg_piece_count; k++) for (int is_right = 0; is_right < 2; is_right++) {
        const pg_piece* q = &pg_pieces[k];
        if ((is_right ? q->x + q->wide : q->x) != side) continue;
        /* What has no width is there as well. */
        bool is_first = is_right == (q->level & 1);
        for (uint32_t c = is_first ? q->first : q->end;; c = is_first ? c + 1 : c - 1) {
            size_t other = t->clusters[c].at;
            if (t->flags[other] & PG_SIGN && pg_caret_x(t, other) == side) return other;
            if (c == (is_first ? q->end : q->first) || t->clusters[is_first ? c : c - 1].width) break;
        }
    }
    return at;
}
static int64_t pg_to_64(int64_t x) { return x >= 0 ? (x + 8) / 16 : -((8 - x) / 16); }

/* Where the caret is in a text of one line, for a place in bytes, and the other way round. */
static int64_t pg_found_line;
static bool pg_found_leans, pg_found_letters;
static size_t pg_start_of(const pg_text* t, const pg_lines* l, size_t i) { return i < l->count ? t->clusters[l->list[i].first].at : t->length; }

static int64_t pg_caret(const pg_text* t, const pg_lines* lines, size_t i, size_t at) {
    pg_lay_line(t, &lines->list[i]);
    while (at > 0 && !(t->flags[at] & PG_SIGN)) at--;
    int64_t x = pg_to_64(pg_caret_x(t, at));
    return x > 0 ? x : 0;
}
int64_t kw_caret_at(const char* p, int64_t n, int64_t byte) {
    pg_text* t = pg_text_of(p, n);
    return t->plain.count ? pg_caret(t, &t->plain, 0, pg_place_of(t, byte)) : 0;
}

static size_t pg_place_at(const pg_text* t, const pg_lines* lines, size_t i, int64_t x) {
    const pg_line* l = &lines->list[i];
    /* More than any text is wide, so that nothing below is too large. */
    const int64_t most = (int64_t)1 << 50;
    x = x > most ? most : x < -most ? -most : x;
    pg_lay_line(t, l);
    return pg_at_x(t, x * 16, t->clusters[l->first].at, t->clusters[l->end].at, l->base);
}
int64_t kw_byte_at(const char* p, int64_t n, int64_t x) {
    pg_text* t = pg_text_of(p, n);
    return t->plain.count ? pg_byte_of(t, pg_place_at(t, &t->plain, 0, x)) : 0;
}

/* The same in a text whose lines are at most `room` wide: how far from the left, and `kw_place_line`.
   Where a line was broken for want of room, `leans` is for its end and not the start of the next. */
int64_t kw_place_in(const char* p, int64_t n, int64_t byte, int64_t room, bool leans) {
    pg_text* t = pg_text_of(p, n);
    const pg_lines* lines = pg_lines_of(t, room);
    pg_found_line = 0;
    if (!lines->count) return 0;
    size_t at = pg_place_of(t, byte), low = 0, high = lines->count;
    while (low + 1 < high) { size_t middle = (low + high) / 2; if (pg_start_of(t, lines, middle) <= at) low = middle; else high = middle; }
    if (leans && low && pg_start_of(t, lines, low) == at) low--;
    pg_found_line = (int64_t)low;
    return pg_caret(t, lines, low, at);
}
int64_t kw_place_line(void) { return pg_found_line; }
int64_t kw_byte_in(const char* p, int64_t n, int64_t line, int64_t x, int64_t room) {
    pg_text* t = pg_text_of(p, n);
    const pg_lines* lines = pg_lines_of(t, room);
    pg_found_leans = false;
    if (!lines->count) return 0;
    size_t i = line < 0 ? 0 : (size_t)line < lines->count ? (size_t)line : lines->count - 1;
    size_t at = pg_place_at(t, lines, i, x);
    pg_found_leans = i + 1 < lines->count && at >= pg_start_of(t, lines, i + 1);
    return pg_byte_of(t, at);
}
bool kw_leans(void) { return pg_found_leans; }

/* The way of the caret through a text with such lines. That of the last one is kept, since a key is often pressed again. */
static void pg_find_way(const pg_text* t, const pg_lines* lines) {
    if (t == pg_path_of && lines->room == pg_path_room) return;
    pg_path_of = t;
    pg_path_room = lines->room;
    cr_begin(t->length, lines->count && lines->list[0].base & 1);
    for (size_t i = 0; i < lines->count; i++) {
        const pg_line* l = &lines->list[i];
        size_t start = t->clusters[l->first].at, next = i + 1 < lines->count ? t->clusters[lines->list[i + 1].first].at : t->length, end = t->clusters[l->end].at;
        pg_lay_line(t, l);
        /* An end of line is in no piece. It is behind all that is read. */
        if (end < next && cr.is_back) cr_add(end, next, true);
        for (size_t k = 0; k < pg_piece_count; k++) {
            bool is_back = pg_pieces[k].level & 1;
            size_t from = t->clusters[pg_pieces[k].first].at, stop = t->clusters[pg_pieces[k].end].at;
            for (size_t at = is_back ? stop : from; is_back ? at > from : at < stop;) {
                size_t other = at;
                if (is_back) {
                    do at--; while (at > from && !(t->flags[at] & PG_SIGN));
                    /* The end of a sign that begins in another piece. */
                    if (!(t->flags[at] & PG_SIGN)) break;
                    while (other < t->length && !(t->flags[other] & PG_SIGN)) other++;
                    cr_add(at, other, true);
                } else {
                    do other++; while (other < t->length && !(t->flags[other] & PG_SIGN));
                    if (t->flags[at] & PG_SIGN) cr_add(at, other, false);
                    at = other;
                }
            }
        }
        if (end < next && !cr.is_back) cr_add(end, next, false);
        cr_line(start, next);
    }
    cr_end(t->length);
}
int64_t kw_visual_step(const char* p, int64_t n, int64_t byte, int64_t by, int64_t room) {
    pg_text* t = pg_text_of(p, n);
    pg_find_way(t, pg_lines_of(t, room));
    int64_t at = cr_step(pg_place_of(t, byte), by);
    return at < 0 ? at : pg_byte_of(t, (size_t)at);
}
/* Where the caret goes when what is selected is left on one side: that of the start of the paragraph, or of its end. */
int64_t kw_beside(const char* p, int64_t n, int64_t from, int64_t to, bool is_last, int64_t room) {
    pg_text* t = pg_text_of(p, n);
    pg_find_way(t, pg_lines_of(t, room));
    return pg_byte_of(t, cr_beside(pg_place_of(t, from), pg_place_of(t, to), is_last));
}
bool kw_goes_back(const char* p, int64_t n) {
    const pg_text* t = pg_text_of(p, n);
    return t->plain.count && t->plain.list[0].base & 1;
}

/* The end of the sign or word before (-1) or after (1) a place, which can be several characters. */
int64_t kw_step(const char* p, int64_t n, int64_t byte, int64_t by, bool is_word) {
    size_t length = n > 0 ? (size_t)n : 0;
    pg_text t = { .bytes = p, .byte_count = length };
    t.text = pg_clean(p, &length, false, &t.is_latin);
    t.length = (uint32_t)length;
    size_t at = pg_place_of(&t, byte);
    if (by > 0 ? at >= length : at == 0) return pg_byte_of(&t, at);
#define PG_ASCII(i) ((uint8_t)t.text[i] < 0x80 && t.text[i] != '\r')
    /* Between two letters of ASCII there is nothing to find out. */
    if (!is_word && by > 0 && PG_ASCII(at) && (at + 1 == length || PG_ASCII(at + 1))) return pg_byte_of(&t, at + 1);
    if (!is_word && by <= 0 && PG_ASCII(at - 1) && (at == 1 || PG_ASCII(at - 2))) return pg_byte_of(&t, at - 1);
#undef PG_ASCII
    const pg_attr* a = pg_attrs_of(t.text, length);
    size_t before = 0, start = 0, i = 0;
    /* What is between two edges is a word if there is a letter, a number or a picture in it. */
    bool is_some = !is_word, was_thai = false;
    for (int size;; i += (size_t)size, a++) {
        uint32_t c = i < length ? pg_sign(t.text + i, &size) : 0;
        bool is_thai = pg_is_thai(c), is_edge = is_word ? i == length || (a->is_word_edge && !(is_thai && was_thai && !a->can_break)) : a->is_sign;
        if (i && is_edge) {
            if (is_some) before = start;
            if (by > 0 ? i > at && is_some : i >= at) return pg_byte_of(&t, by > 0 ? i : before);
            start = i;
            is_some = !is_word;
        }
        if (i == length) return pg_byte_of(&t, length);
        /* Back from within a word is to where it begins. */
        if (by <= 0 && i >= at && i > start) return pg_byte_of(&t, is_some ? start : before);
        is_some |= c >= 0x1F000 || pg.g_unichar_isalnum(c);
        was_thai = is_thai;
    }
}

/* ---- Drawing texts. */
/* A line as it is drawn: `pg_pieces` has its letters. One that is cut has only those before `end`, and an ellipsis. */
typedef struct { pg_text* dots; int64_t dots_x, start, wide; double left; size_t end; } pg_shown;

static size_t pg_count_of(const pg_lines* lines, int64_t most) { return most > 0 && (uint64_t)most < lines->count ? (size_t)most : lines->count; }

static pg_shown pg_show(const pg_text* t, const pg_lines* lines, size_t i, int64_t w, int64_t align, int64_t most, bool has_ellipsis) {
    const pg_line* l = &lines->list[i];
    int64_t room = w * 16;
    pg_shown s = { .end = t->clusters[l->end].at };
    bool is_last = most > 0 && i + 1 == (size_t)most && (size_t)most < lines->count;
    if ((has_ellipsis && l->wide > room + 20) || is_last) {
        int64_t spaces = pg_spaces;
        pg_spaces = 1;
        s.dots = pg_text_of("\xE2\x80\xA6", 3);
        pg_spaces = spaces;
        if (s.dots->wide > room) s.dots = NULL;
    }
    if (s.dots) {
        /* As much as is before the ellipsis, without spaces at its end. */
        int64_t more = s.dots->wide, x = 0;
        uint32_t k = l->first, solid = k, end = k;
        for (;; k++) {
            int flags = t->flags[t->clusters[k].at];
            if (flags & PG_SIGN) end = solid;
            if (k == t->count || flags & PG_HARD) break;
            x += pg_width_of(t, k, x);
            if (x + more > room) break;
            if (!(flags & PG_WHITE)) solid = k + 1;
        }
        while (end > l->first && !(t->flags[t->clusters[end].at] & PG_SIGN)) end--;
        s.end = t->clusters[end].at;
        int64_t right = pg_lay(t, l->first, end, end, l->base, l->base ? more : 0);
        s.dots_x = l->base ? 0 : right;
        s.wide = l->base ? right : right + more;
    } else {
        pg_lay_line(t, l);
        s.start = l->base && !l->is_soft ? l->gap : 0;
        s.wide = l->wide;
    }
    s.left = align == 2 ? (double)(room - s.wide) / 2048 : align == 3 ? (double)(room - s.wide) / 1024 : 0;
    if (s.left < 0) s.left = 0;
    return s;
}

static void pg_draw(const pg_text* t, double x, double y, int64_t color) {
    double by = kw_px / 1024;
    for (size_t i = 0; i < pg_piece_count; i++) {
        const pg_piece* p = &pg_pieces[i];
        double left = x + (double)p->x * by;
        /* A letter can be larger than its place, but not by much. */
        if (left > kw_clip.z + 200 || left + (double)p->wide * by < kw_clip.x - 200) continue;
        int64_t at = p->x;
        bool is_back = p->level & 1;
        for (uint32_t k = 0; k < p->end - p->first; k++) {
            const pg_cluster* c = &t->clusters[is_back ? p->end - 1 - k : p->first + k];
            for (uint32_t g = c->glyph; g < c[1].glyph; g++)
                kw_add_glyph(p->run->font, t->glyphs[g].glyph, x + (double)(at + t->glyphs[g].x) * by, y + t->glyphs[g].y * by, color);
            at += c->width;
        }
    }
}

/* The first line that can be seen of those from `y` on. The others are left out at the end of a loop. */
static size_t pg_first_seen(int64_t y, int64_t line_height) {
    double lines = line_height > 0 ? (kw_clip.y / kw_px - 20 - (double)y / 64) / ((double)line_height / 64) - 1 : 0;
    return lines > 0 ? (size_t)lines : 0;
}

/* `align` is 1 for left, 2 for the middle, 3 for right; `under` has 1 for a line under it,
   2 through it and 4 over it. More lines than `most` are left out, with an ellipsis. */
void kw_text(const char* p, int64_t n, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t under, int64_t most, bool has_ellipsis) {
    pg_text* t = pg_text_of(p, n);
    const pg_lines* lines = pg_lines_of(t, w);
    const pg_face* f = t->face;
    double above = round(f->above * kw_px) / kw_px, below = round(f->below * kw_px) / kw_px, high = (double)line_height / 64;
    size_t count = pg_count_of(lines, most);
    for (size_t i = pg_first_seen(y, line_height); i < count; i++) {
        double top = (double)y / 64 + high * (double)i, base = top + floor((high - above - below) / 2 * kw_px) / kw_px + above;
        if ((top - 20) * kw_px > kw_clip.w) break;
        pg_shown s = pg_show(t, lines, i, w, align, most, has_ellipsis);
        double px = ((double)x / 64 + s.left) * kw_px, at = round(base * kw_px);
        pg_draw(t, px, at, color);
        if (s.dots) {
            pg_lay_line(s.dots, &s.dots->plain.one);
            pg_draw(s.dots, px + (double)s.dots_x * kw_px / 1024, at, color);
        }
        double thick = round(f->line_high * kw_px), size = (double)f->size / 64;
        double ys[3] = { base - f->line_at, base - size * 0.28, base - above };
        for (int k = 0; k < 3; k++) if (under >> k & 1) kw_add_line(px + (double)s.start * kw_px / 1024, ys[k] * kw_px, (double)s.wide * kw_px / 1024, thick < 1 ? 1 : thick, color);
    }
}

void kw_radius(int64_t a, int64_t b, int64_t c, int64_t d);
void kw_fill(int64_t x, int64_t y, int64_t w, int64_t h, int64_t color, double angle);

static void pg_fill(int64_t left, int64_t right, int64_t y, int64_t h, int64_t color) {
    if (right <= left) return;
    if (kw_notes) { kw_note_box(left, y, right - left, h); return; }
    kw_radius(0, 0, 0, 0);
    kw_fill(left, y, right - left, h, color, 0);
}

/* Fills what is behind the places from `a` to `b` in the pieces, whose 0 is at `x`, as far as that is from `least` to `most`. */
static void pg_fill_pieces(const pg_text* t, size_t a, size_t b, double x, int64_t least, int64_t most, int64_t y, int64_t h, int64_t color) {
    int64_t left = 0, right = 0;
    for (size_t i = 0; i < pg_piece_count; i++) {
        const pg_piece* p = &pg_pieces[i];
        size_t start = t->clusters[p->first].at, end = t->clusters[p->end].at;
        size_t from = a > start ? a : start, to = b < end ? b : end;
        if (from >= to) continue;
        bool is_back = p->level & 1;
        int64_t one = pg_x_of(t, from), other = to == end ? (is_back ? p->x : p->x + p->wide) : pg_x_of(t, to);
        int64_t l = (int64_t)llround(x * 64 + (double)(is_back ? other : one) / 16), r = (int64_t)llround(x * 64 + (double)(is_back ? one : other) / 16);
        if (l < least) l = least;
        if (r > most) r = most;
        if (l > right || right <= left) { pg_fill(left, right, y, h, color); left = l; }
        right = r;
    }
    pg_fill(left, right, y, h, color);
}

/* What is selected in such a text, or with `is_mark` a line under it, before the text itself is drawn.
   With `goes_on` the end of the last line is in there. */
void kw_select(const char* p, int64_t n, int64_t from, int64_t to, bool goes_on, bool is_mark, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color) {
    pg_text* t = pg_text_of(p, n);
    const pg_lines* lines = pg_lines_of(t, w);
    size_t a = pg_place_of(t, from), b = pg_place_of(t, to), count = lines->count ? lines->count : 1;
    for (size_t i = pg_first_seen(y, line_height); i < count; i++) {
        int64_t top = y + line_height * (int64_t)i, high = line_height;
        if ((double)top / 64 * kw_px > kw_clip.w) break;
        bool is_last = i + 1 == count;
        size_t start = pg_start_of(t, lines, i), end = is_last ? t->length : pg_start_of(t, lines, i + 1);
        if (b < start || a > end || (!is_last && a == end) || (i && b == start && !goes_on)) continue;
        if (is_mark) { top += line_height - 128; high = 64; }
        int64_t right = 0;
        int base = 0;
        pg_piece_count = 0;
        if (lines->count) {
            right = pg_lay_line(t, &lines->list[i]);
            base = lines->list[i].base;
            pg_fill_pieces(t, a, b, (double)x / 64, x, x + w, top, high, color);
        }
        /* The end of the line is what is right of it, but not where one to the left ends. */
        if (!is_mark && (is_last ? goes_on : b > end || (b == end && goes_on)) && !(base && right > 0)) pg_fill(x + pg_to_64(right), x + w, top, high, color);
    }
}

/* ---- Selecting in a text as `kw_text` draws it. The byte at `x`, which is from the left of the room `w`. A line below the
   last one, and the ellipsis with all behind it, is the end of the text. */
int64_t kw_byte_under(const char* p, int64_t n, int64_t line, int64_t x, int64_t w, int64_t align, int64_t most, bool has_ellipsis) {
    pg_text* t = pg_text_of(p, n);
    const pg_lines* lines = pg_lines_of(t, w);
    pg_found_letters = false;
    if (line < 0) return 0;
    if ((uint64_t)line >= pg_count_of(lines, most)) return pg_byte_of(t, t->length);
    size_t i = (size_t)line;
    const pg_line* l = &lines->list[i];
    pg_shown s = pg_show(t, lines, i, w, align, most, has_ellipsis);
    int64_t at = (int64_t)llround((double)x * 16 - s.left * 1024);
    pg_found_letters = at >= s.start && at < s.start + s.wide;
    if (s.dots && (l->base ? at < s.dots->wide : at >= s.dots_x)) return pg_byte_of(t, t->length);
    return pg_byte_of(t, pg_at_x(t, at, t->clusters[l->first].at, s.end, l->base));
}
/* Whether that place was on letters. */
bool kw_is_over(void) { return pg_found_letters; }

/* What is behind the letters from `from` to `to`, before the text is drawn. If any of what an ellipsis stands for
   is selected, the ellipsis is. */
void kw_select_text(const char* p, int64_t n, int64_t from, int64_t to, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t most, bool has_ellipsis) {
    pg_text* t = pg_text_of(p, n);
    const pg_lines* lines = pg_lines_of(t, w);
    size_t a = pg_place_of(t, from), b = pg_place_of(t, to), count = pg_count_of(lines, most);
    if (a >= b) return;
    for (size_t i = pg_first_seen(y, line_height); i < count; i++) {
        int64_t top = y + line_height * (int64_t)i;
        if ((double)top / 64 * kw_px > kw_clip.w || pg_start_of(t, lines, i) >= b) break;
        const pg_line* l = &lines->list[i];
        pg_shown s = pg_show(t, lines, i, w, align, most, has_ellipsis);
        double left = (double)x / 64 + s.left;
        /* The spaces where a line was broken cannot be seen. */
        size_t end = !s.dots && l->is_soft ? t->clusters[l->solid].at : s.end;
        pg_fill_pieces(t, a, b < end ? b : end, left, INT64_MIN, INT64_MAX, top, line_height, color);
        if (s.dots && b > s.end && a < t->length) {
            int64_t at = (int64_t)llround(left * 64 + (double)s.dots_x / 16);
            pg_fill(at, at + pg_to_64(s.dots->wide), top, line_height, color);
        }
    }
}

/* ---- Letters in memory. */
/* The mean of each `by` x `by` numbers, which are `each` bytes apart. */
static void pg_shrink(const uint8_t* from, size_t row, uint8_t* to, int w, int h, int each, int by) {
    if (by == 1) { for (int y = 0; y < h; y++) memcpy(to + (size_t)y * (size_t)(w * each), from + (size_t)y * row, (size_t)(w * each)); return; }
    for (int y = 0; y < h; y++) for (int x = 0; x < w; x++) for (int c = 0; c < each; c++) {
        const uint8_t* p = from + (size_t)(y * 4) * row + (size_t)(x * 4 * each + c);
        unsigned int sum = 8;
        for (int k = 0; k < 4; k++, p += row) sum += (unsigned int)p[0] + p[each] + p[2 * each] + p[3 * each];
        *to++ = (uint8_t)(sum >> 4);
    }
}

/* A version of Cairo before 1.17.4 only begins letters at whole pixels. There a letter is drawn 4 times as large, and
   made smaller then. So is one whose size is no whole number, as many fonts make it one, and one of a font with
   colors, which can be a picture. Others are not, because Cairo keeps each letter that it draws. */
static sys_bitmap sys_glyph(uint64_t font, uint32_t glyph, double scale, int quarter) {
    sys_bitmap out = { .pixels = NULL };
    if (font < 2 || font & 1 || font / 2 > pg_font_count) return out;
    pg_font* f = &pg_fonts[font / 2 - 1];
    if (f->scale != scale) {
        void* plain = pg.pango_cairo_font_get_scaled_font(f->font);
        if (!plain) return out;
        if (f->scaled) pg.cairo_scaled_font_destroy(f->scaled);
        pg_matrix m, same = { 1, 0, 0, 1, 0, 0 };
        pg.cairo_scaled_font_get_font_matrix(plain, &m);
        double size = fabs(m.yy) * scale;
        bool is_exact = !f->has_color && pg.cairo_version() >= 11704 && fabs(size - round(size)) < 0.01;
        /* A very large one is good enough in any case. */
        f->by = is_exact || size > 256 ? 1 : 4;
        double by = scale * f->by;
        m.xx *= by; m.yx *= by; m.xy *= by; m.yy *= by;
        /* Its own options say where it is on its axes. */
        void* how = pg.cairo_font_options_create();
        pg.cairo_scaled_font_get_font_options(plain, how);
        f->scaled = pg.cairo_scaled_font_create(pg.cairo_scaled_font_get_font_face(plain), &m, &same, how);
        pg.cairo_font_options_destroy(how);
        f->scale = scale;
    }
    if (pg.cairo_scaled_font_status(f->scaled)) return out;
    int by = f->by;
    double shift = quarter * by / 4.0;
    pg_cairo_glyph g = { glyph, 0, 0 };
    pg_cairo_box box;
    pg.cairo_scaled_font_glyph_extents(f->scaled, &g, 1, &box);
    if (!(box.w > 0 && box.h > 0) || box.w > SHEET * by || box.h > SHEET * by) return out;
    int left = (int)floor((box.x + shift) / by) - 1, right = (int)ceil((box.x + box.w + shift) / by) + 1;
    int top = (int)floor(box.y / by) - 1, bottom = (int)ceil((box.y + box.h) / by) + 1;
    int w = right - left, h = bottom - top, each = f->has_color ? 4 : 1;
    void* surface = pg.cairo_image_surface_create(f->has_color ? PG_ARGB : PG_A8, w * by, h * by);
    uint8_t* pixels = pg.cairo_surface_status(surface) ? NULL : malloc((size_t)w * (size_t)h * (size_t)each);
    if (pixels) {
        void* c = pg.cairo_create(surface);
        g.x = shift - left * by;
        g.y = -top * by;
        pg.cairo_set_source_rgba(c, 1, 1, 1, 1);
        pg.cairo_set_scaled_font(c, f->scaled);
        pg.cairo_show_glyphs(c, &g, 1);
        pg.cairo_destroy(c);
        pg.cairo_surface_flush(surface);
        pg_shrink(pg.cairo_image_surface_get_data(surface), (size_t)pg.cairo_image_surface_get_stride(surface), pixels, w, h, each, by);
        out = (sys_bitmap){ left, top, w, h, f->has_color, pixels };
        if (f->has_color) {
            /* A font with colors can have letters without, which are white here and take the color of the text. */
            size_t count = (size_t)w * (size_t)h, i = 0;
            while (i < count && pixels[i * 4] == pixels[i * 4 + 3] && pixels[i * 4 + 1] == pixels[i * 4 + 3] && pixels[i * 4 + 2] == pixels[i * 4 + 3]) i++;
            if (i == count) {
                for (i = 0; i < count; i++) pixels[i] = pixels[i * 4 + 3];
                out.has_color = false;
            }
        }
    }
    pg.cairo_surface_destroy(surface);
    return out;
}

/* ---- Icons: numbers as `src/ui/svg.rs` writes them. */
static void sys_icon(uint8_t* pixels, int w, int h, bool has_color, const int64_t* v, int64_t color) {
    void* surface = pg.cairo_image_surface_create(has_color ? PG_ARGB : PG_A8, w, h);
    if (pg.cairo_surface_status(surface)) { pg.cairo_surface_destroy(surface); return; }
    void* c = pg.cairo_create(surface);
    enum { MOST_DEPTH = 64 };           /* as in `src/ui/svg.rs` */
    double alphas[MOST_DEPTH];          /* of the groups that are open */
    int depth = 0;
    const int64_t* end = v + v[-1];
    double r = (double)(color >> 24 & 255) / 255, g = (double)(color >> 16 & 255) / 255, b = (double)(color >> 8 & 255) / 255, text = (double)(color & 255) / 255;
    pg.cairo_scale(c, w / (double)v[0], h / (double)v[1]);
    v += 3;
#define PLACE(i) (double)v[i], (double)v[(i) + 1]
#define PAINT(p) do { const int64_t* q = v + (p); if (q[0]) pg.cairo_set_source_rgba(c, r, g, b, text * (double)q[1] / 255); else pg.cairo_set_source_rgba(c, (double)(q[1] >> 24 & 255) / 255, (double)(q[1] >> 16 & 255) / 255, (double)(q[1] >> 8 & 255) / 255, (double)(q[1] & 255) / 255); } while (0)
    while (v < end) switch (*v) {
    case 1: pg.cairo_move_to(c, PLACE(1)); v += 3; break;
    case 2: pg.cairo_line_to(c, PLACE(1)); v += 3; break;
    case 3: pg.cairo_curve_to(c, PLACE(1), PLACE(3), PLACE(5)); v += 7; break;
    case 4: pg.cairo_close_path(c); v++; break;
    case 5:
        PAINT(2);
        pg.cairo_set_fill_rule(c, v[1] ? 1 : 0);
        pg.cairo_fill_preserve(c);
        v += 4;
        break;
    case 6: {
        PAINT(9);
        pg_matrix pen = { (double)v[5] / 1000, (double)v[6] / 1000, (double)v[7] / 1000, (double)v[8] / 1000, 0, 0 };
        /* Cairo draws nothing at all any more after a pen without an area. */
        if (fabs(pen.xx * pen.yy - pen.yx * pen.xy) > 1e-9) {
            pg.cairo_save(c);
            pg.cairo_transform(c, &pen);
            pg.cairo_set_line_width(c, (double)v[1]);
            pg.cairo_set_line_cap(c, (int)v[2]);
            pg.cairo_set_line_join(c, (int)v[3]);
            pg.cairo_set_miter_limit(c, (double)v[4] / 1000);
            pg.cairo_stroke_preserve(c);
            pg.cairo_restore(c);
        }
        v += 11;
        break;
    }
    case 7: pg.cairo_new_path(c); v++; break;
    case 8:
        if (depth == MOST_DEPTH) { v = end; break; }
        alphas[depth++] = (double)v[1] / 255;
        pg.cairo_push_group_with_content(c, has_color ? PG_ONLY_COLOR_ALPHA : PG_ONLY_ALPHA);
        v += 2;
        break;
    case 9:
        pg.cairo_pop_group_to_source(c);
        pg.cairo_paint_with_alpha(c, alphas[--depth]);
        v++;
        break;
    default: v = end;
    }
#undef PLACE
#undef PAINT
    pg.cairo_destroy(c);
    pg.cairo_surface_flush(surface);
    pg_shrink(pg.cairo_image_surface_get_data(surface), (size_t)pg.cairo_image_surface_get_stride(surface), pixels, w, h, has_color ? 4 : 1, 1);
    pg.cairo_surface_destroy(surface);
}

/* ---- Pictures. */
/* `way` is how the camera was held, as EXIF numbers it, or 0 if nobody knows yet. */
typedef struct { int64_t w, h, side; int way; bool is_known, is_png, is_webp; } pg_loading;

/* `n` bytes from `at` on, of the file or of `bytes`. */
static bool pg_bytes_at(int file, const uint8_t* bytes, size_t count, size_t at, uint8_t* to, size_t n) {
    if (!bytes) return pread(file, to, n, (off_t)at) == (ssize_t)n;
    if (at > count || n > count - at) return false;
    memcpy(to, bytes + at, n);
    return true;
}

/* How large a JPEG or WebP is, and how the camera was held, is found out here from its first parts: gdk-pixbuf would
   decode it for that. */
static bool pg_look(int file, const uint8_t* bytes, size_t count, pg_loading* l) {
    uint8_t b[30];
#define PG_AT(at, n) pg_bytes_at(file, bytes, count, at, b, n)
#define PG_TWO(i) (is_little ? b[i] | b[(i) + 1] << 8 : b[i] << 8 | b[(i) + 1])
#define PG_FOUR(i) (is_little ? (size_t)PG_TWO((i) + 2) << 16 | (size_t)PG_TWO(i) : (size_t)PG_TWO(i) << 16 | (size_t)PG_TWO((i) + 2))
    bool is_little = false;
    if (!PG_AT(0, 30)) return false;
    if (!memcmp(b, "RIFF", 4) && !memcmp(b + 8, "WEBPVP8", 7)) {
        l->is_webp = true;
        is_little = true;
        if (b[15] == 'X') {
            l->w = 1 + (b[24] | b[25] << 8 | b[26] << 16);
            l->h = 1 + (b[27] | b[28] << 8 | b[29] << 16);
        } else if (b[15] == 'L') {
            l->w = 1 + (b[21] | (b[22] & 63) << 8);
            l->h = 1 + (b[22] >> 6 | b[23] << 2 | (b[24] & 15) << 10);
        } else {
            l->w = PG_TWO(26) & 0x3FFF;
            l->h = PG_TWO(28) & 0x3FFF;
        }
        l->way = 1;
        return l->w > 0 && l->h > 0;
    }
    if (!memcmp(b, "\x89PNG\r\n\x1a\n", 8)) {
        l->w = PG_FOUR(16);
        l->h = PG_FOUR(20);
        l->way = 1;
        l->is_png = true;
        return l->w > 0 && l->h > 0;
    }
    if (b[0] != 0xFF || b[1] != 0xD8) return false;
    int way = 0;
    for (size_t at = 2; PG_AT(at, 10);) {
        if (b[0] != 0xFF) return false;
        int mark = b[1];
        if (mark == 0xFF) { at++; continue; }                               /* one more before a mark means nothing */
        if (mark == 1 || (mark >= 0xD0 && mark <= 0xD7)) { at += 2; continue; }
        if (mark == 0xD9 || mark == 0xDA) return false;                     /* the pixels, but no size before them */
        size_t next = at + 2 + (size_t)PG_TWO(2);
        if (mark >= 0xC0 && mark <= 0xCF && mark != 0xC4 && mark != 0xC8 && mark != 0xCC) {
            l->h = PG_TWO(5);
            l->w = PG_TWO(7);
            l->way = way ? way : 1;
            return l->w > 0 && l->h > 0;
        }
        /* What is in EXIF is a small TIFF, and the number is in its first folder. */
        if (mark == 0xE1 && !way && !memcmp(b + 4, "Exif", 4) && PG_AT(at + 10, 8)) {
            size_t start = at + 10;
            is_little = b[0] == 'I';
            size_t folder = start + PG_FOUR(4);
            int entries = PG_AT(folder, 2) ? PG_TWO(0) : 0;
            for (int i = 0; i < entries && folder + 14 + (size_t)i * 12 <= next && PG_AT(folder + 2 + (size_t)i * 12, 12); i++) {
                if (PG_TWO(0) != 0x112) continue;
                if (PG_TWO(8) >= 1 && PG_TWO(8) <= 8) way = PG_TWO(8);
                break;
            }
            is_little = false;
        }
        at = next;
    }
    return false;
#undef PG_AT
#undef PG_TWO
#undef PG_FOUR
}

static int64_t pg_part(int64_t x, int64_t side, int64_t longer) { x = (x * side + longer / 2) / longer; return x > 0 ? x : 1; }

/* Called when the size is known, before there are pixels. JPEG is decoded smaller then, which is much faster. */
static void pg_sized(void* loader, int w, int h, void* of) {
    pg_loading* l = of;
    l->w = w;
    l->h = h;
    int64_t longer = w > h ? w : h;
    if (l->side && l->side < longer) pg.gdk_pixbuf_loader_set_size(loader, (int)pg_part(w, l->side, longer), (int)pg_part(h, l->side, longer));
}

/* The same for other formats. Only photos are turned, which is also what `std/ui/pictures.snru` says. */
static int pg_way_of(void* loader, void* pixbuf) {
    const char* way = pixbuf ? pg.gdk_pixbuf_get_option(pixbuf, "orientation") : NULL;
    void* format = pg.gdk_pixbuf_loader_get_format(loader);
    char* name = format ? pg.gdk_pixbuf_format_get_name(format) : NULL;
    bool turns = name && strcmp(name, "png") && strcmp(name, "gif") && strcmp(name, "webp");
    pg.g_free(name);
    return turns && way && way[0] >= '1' && way[0] <= '8' && !way[1] ? way[0] - '0' : 1;
}

/* Called when there is a place for pixels, which is before they are decoded for most formats and without another size. */
static void pg_prepared(void* loader, void* of) {
    pg_loading* l = of;
    if (!l->side && !l->way) l->way = pg_way_of(loader, pg.gdk_pixbuf_loader_get_pixbuf(loader));
    l->is_known = true;
}

/* The pixels as `sys_decode` gives them, turned by `way`, which is the number of EXIF. */
static uint8_t* pg_pixels_of(void* pixbuf, int way, int* pw, int* ph) {
    int w = pg.gdk_pixbuf_get_width(pixbuf), h = pg.gdk_pixbuf_get_height(pixbuf), channels = pg.gdk_pixbuf_get_n_channels(pixbuf);
    size_t row = (size_t)pg.gdk_pixbuf_get_rowstride(pixbuf);
    const uint8_t* from = pg.gdk_pixbuf_read_pixels(pixbuf);
    bool is_turned = way >= 5;
    *pw = is_turned ? h : w;
    *ph = is_turned ? w : h;
    uint8_t* out = malloc((size_t)w * (size_t)h * 4);
    if (!out || !from) { free(out); return NULL; }
    /* Where the first pixel goes, and how far it is from there to the next one and the next row. */
    bool goes_left = way == 2 || way == 3 || way == 6 || way == 7, goes_up = way == 3 || way == 4 || way == 7 || way == 8;
    ptrdiff_t x = goes_left ? -4 : 4, y = (goes_up ? -4 : 4) * (ptrdiff_t)*pw;
    uint8_t* start = out + (goes_left ? (ptrdiff_t)(*pw - 1) * 4 : 0) + (goes_up ? (ptrdiff_t)(*ph - 1) * *pw * 4 : 0);
    ptrdiff_t next = is_turned ? y : x, down = is_turned ? x : y;
    for (int i = 0; i < h; i++) {
        const uint8_t* p = from + (size_t)i * row;
        uint8_t* to = start + i * down;
        if (channels == 3) for (int k = 0; k < w; k++, p += 3, to += next) { to[0] = p[2]; to[1] = p[1]; to[2] = p[0]; to[3] = 255; }
        else for (int k = 0; k < w; k++, p += 4, to += next) {
            unsigned int a = p[3];
            to[0] = (uint8_t)((p[2] * a + 127) / 255);
            to[1] = (uint8_t)((p[1] * a + 127) / 255);
            to[2] = (uint8_t)((p[0] * a + 127) / 255);
            to[3] = (uint8_t)a;
        }
    }
    return out;
}

static const char* sys_decode(const char* path, const void* bytes, size_t count, int64_t side, sys_picture* out) {
    static const char unknown[] = "it is no picture that this system knows";
    *out = (sys_picture){ .pixels = NULL };
    int file = -1;
    if (!bytes) {
        /* Something else than a file could let this wait for ever. */
        file = open(path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
        struct stat s;
        const char* why = file < 0 || fstat(file, &s) ? strerror(errno) : S_ISREG(s.st_mode) ? NULL : "it is no file";
        if (why) { if (file >= 0) close(file); return why; }
    }
    if (side < 0) side = 0;
    pg_loading l = { .side = side };
    l.is_known = pg_look(file, bytes, count, &l);
    if (l.is_known && !side) {
        if (file >= 0) close(file);
        out->w = l.way >= 5 ? l.h : l.w;
        out->h = l.way >= 5 ? l.w : l.h;
        return NULL;
    }
    /* One that moves has another type for the system, for which it has no loader. */
    void* loader = l.is_png ? pg.gdk_pixbuf_loader_new_with_type("png", NULL) : NULL;
    if (!loader) loader = pg.gdk_pixbuf_loader_new();
    pg.g_signal_connect_data(loader, "size-prepared", (void (*)(void))pg_sized, &l, NULL, 0);
    pg.g_signal_connect_data(loader, "area-prepared", (void (*)(void))pg_prepared, &l, NULL, 0);
    enum { PART = 1 << 16, FIRST = 1 << 12 };
    uint8_t* part = bytes ? NULL : malloc(PART);
    const uint8_t* at = bytes ? bytes : part;
    bool is_good = at != NULL;
    /* For the size alone, no more is read than it takes. */
    while (is_good && !(l.is_known && !side)) {
        size_t most = side ? PART : FIRST, n = count < most ? count : most;
        if (!bytes) {
            ssize_t got;
            do got = read(file, part, most); while (got < 0 && errno == EINTR);
            is_good = got >= 0;
            n = got > 0 ? (size_t)got : 0;
        }
        if (!n) break;
        is_good = pg.gdk_pixbuf_loader_write(loader, at, n, NULL);
        if (bytes) { at += n; count -= n; }
    }
    if (file >= 0) close(file);
    free(part);
    is_good = pg.gdk_pixbuf_loader_close(loader, NULL) && is_good;
    if (side && is_good) {
        /* Asked once: to ask again can make it anew, and the first one is gone. */
        void* pixbuf = pg.gdk_pixbuf_loader_get_pixbuf(loader);
        if (!l.way) l.way = pg_way_of(loader, pixbuf);
        if (pixbuf) {
            pg.g_object_ref(pixbuf);
            int64_t w = pg.gdk_pixbuf_get_width(pixbuf), h = pg.gdk_pixbuf_get_height(pixbuf), longer = w > h ? w : h;
            if (longer > side) {
                void* less = pg.gdk_pixbuf_scale_simple(pixbuf, (int)pg_part(w, side, longer), (int)pg_part(h, side, longer), PG_BILINEAR);
                pg.g_object_unref(pixbuf);
                pixbuf = less;
            }
        }
        if (pixbuf) {
            out->pixels = pg_pixels_of(pixbuf, l.way, &out->pw, &out->ph);
            pg.g_object_unref(pixbuf);
        }
    }
    pg.g_object_unref(loader);
    out->w = l.way >= 5 ? l.h : l.w;
    out->h = l.way >= 5 ? l.w : l.h;
    if (l.w > 0 && l.h > 0 && (side ? out->pixels != NULL : l.is_known)) return NULL;
    if (l.is_webp) {
        void* one = pg.gdk_pixbuf_loader_new_with_type("webp", NULL);
        if (!one) return "nothing here reads WebP (apt install webp-pixbuf-loader)";
        pg.gdk_pixbuf_loader_close(one, NULL);
        pg.g_object_unref(one);
    }
    return unknown;
}

static void sys_save_png(const char* path, const uint8_t* bgra, int w, int h) {
    /* It is only read. */
    void* surface = pg.cairo_image_surface_create_for_data((unsigned char*)(uintptr_t)bgra, PG_ARGB, w, h, w * 4);
    int status = pg.cairo_surface_write_to_png(surface, path);
    if (status) fprintf(stderr, "cannot write the picture %s: %s\n", path, pg.cairo_status_to_string(status));
    pg.cairo_surface_destroy(surface);
}

static char* sys_encode(const uint8_t* bgra, int w, int h, int quality, size_t* count) {
    int each = quality < 0 ? 4 : 3;
    uint8_t* pixels = malloc((size_t)w * (size_t)h * (size_t)each);
    if (!pixels) return NULL;
    for (size_t i = 0; i < (size_t)w * (size_t)h; i++) {
        const uint8_t* from = bgra + i * 4;
        uint8_t* to = pixels + i * (size_t)each;
        int a = from[3];
        for (int c = 0; c < 3; c++) to[c] = (uint8_t)(a == 255 || !a ? from[2 - c] : kw_least((from[2 - c] * 255 + a / 2) / a, 255));
        if (each == 4) to[3] = (uint8_t)a;
    }
    char number[8], *made = NULL, *out = NULL;
    snprintf(number, sizeof number, "%d", quality);
    char *keys[] = { quality < 0 ? NULL : "quality", NULL }, *values[] = { quality < 0 ? NULL : number, NULL };
    void* pixbuf = pg.gdk_pixbuf_new_from_data(pixels, 0, each == 4, 8, w, h, w * each, NULL, NULL);
    size_t n = 0;
    if (pixbuf && pg.gdk_pixbuf_save_to_bufferv(pixbuf, &made, &n, quality < 0 ? "png" : "jpeg", keys, values, NULL) && (out = malloc(n ? n : 1))) { memcpy(out, made, n); *count = n; }
    if (pixbuf) pg.g_object_unref(pixbuf);
    pg.g_free(made);
    free(pixels);
    return out;
}

/* ---- Beginning. */
/* The families to look for, the first one first: that of a test, that of the desktop, and what fontconfig has. */
static char* pg_family(const char* name, const char* key, void* settings, void* schema, const char* rest) {
    const char* own = getenv(name);
    char* out = NULL;
    if (own && *own) {
        if (asprintf(&out, "%s,%s", own, rest) < 0) abort();
        return out;
    }
    if (settings && pg.g_settings_schema_has_key(schema, key)) {
        char* text = pg.g_settings_get_string(settings, key);
        void* d = text ? pg.pango_font_description_from_string(text) : NULL;
        const char* family = d ? pg.pango_font_description_get_family(d) : NULL;
        if (family && *family && asprintf(&out, "%s,%s", family, rest) < 0) abort();
        if (d) pg.pango_font_description_free(d);
        pg.g_free(text);
    }
    if (!out) out = strdup(rest);
    if (!out) abort();
    return out;
}

/* Which language decides how signs look that several share, such as those of Chinese and Japanese. */
static void* pg_find_language(void) {
    const char* names[] = { "LC_ALL", "LC_CTYPE", "LANG" };
    char language[32] = "en";
    for (int i = 0; i < 3; i++) {
        const char* s = getenv(names[i]);
        if (!s || !*s) continue;
        size_t n = strcspn(s, ".@");
        if (n >= 2 && n < sizeof language && strncmp(s, "POSIX", n)) { memcpy(language, s, n); language[n] = 0; }
        break;
    }
    return pg.pango_language_from_string(language);
}

#define PG_LOAD(name, what, package) *(void**)(void*)&pg.name = pg_symbol(lib, #name, what, package);
#define PG_LOAD_GLIB(ret, name, args) PG_LOAD(name, "GLib", glib)
#define PG_LOAD_PANGO(ret, name, args) PG_LOAD(name, "Pango", pango)
#define PG_LOAD_CAIRO(ret, name, args) PG_LOAD(name, "Cairo", cairo)
#define PG_LOAD_PIXBUF(ret, name, args) PG_LOAD(name, "gdk-pixbuf", pixbuf)
/* What pictures need. A program can use them before it has a window, on any thread. */
static void pg_open_pictures(void) {
    static const char pixbuf[] = "libgdk-pixbuf-2.0-0", glib[] = "libglib2.0-0";
    void* lib = pg_library("libgdk_pixbuf-2.0.so.0", "gdk-pixbuf", pixbuf);
    PG_PIXBUF(PG_LOAD_PIXBUF)
    lib = pg_library("libglib-2.0.so.0", "GLib", glib);
    PG_GLIB(PG_LOAD_GLIB)
    lib = pg_library("libgobject-2.0.so.0", "GLib", glib);
    PG_GOBJECT(PG_LOAD_GLIB)
}
static void sys_open_pictures(void) {
    static pthread_once_t once = PTHREAD_ONCE_INIT;
    pthread_once(&once, pg_open_pictures);
}

static void pg_open(void) {
    static const char pango[] = "libpangocairo-1.0-0", glib[] = "libglib2.0-0", cairo[] = "libcairo2";
    void* lib;
    lib = pg_library("libpango-1.0.so.0", "Pango", pango);
    PG_PANGO(PG_LOAD_PANGO)
    lib = pg_library("libpangocairo-1.0.so.0", "Pango", pango);
    PG_PANGOCAIRO(PG_LOAD_PANGO)
    lib = pg_library("libcairo.so.2", "Cairo", cairo);
    PG_CAIRO(PG_LOAD_CAIRO)
    sys_open_pictures();
    lib = pg_library("libgio-2.0.so.0", "GLib", glib);
    PG_GIO(PG_LOAD_GLIB)

    void* source = pg.g_settings_schema_source_get_default();
    /* To ask for settings that are not installed would end the program. */
    void* schema = source ? pg.g_settings_schema_source_lookup(source, "org.gnome.desktop.interface", 1) : NULL;
    void* settings = schema ? pg.g_settings_new_full(schema, NULL, NULL) : NULL;
    pg_families[0] = pg_family("SAANRU_UI_FONT", "font-name", settings, schema, "sans-serif");
    pg_families[1] = strdup("serif");
    pg_families[2] = pg_family("SAANRU_UI_MONO", "monospace-font-name", settings, schema, "monospace");
    if (!pg_families[1]) abort();
    if (settings) pg.g_object_unref(settings);
    if (schema) pg.g_settings_schema_unref(schema);

    pg_language = pg_find_language();
    /* Nothing is made to fit the pixels: so a text is as wide at each scale, and looks as on the Mac. */
    pg_options = pg.cairo_font_options_create();
    pg.cairo_font_options_set_antialias(pg_options, PG_GRAY);
    pg.cairo_font_options_set_hint_style(pg_options, PG_HINT_NONE);
    pg.cairo_font_options_set_hint_metrics(pg_options, PG_METRICS_OFF);
    pg_add_fonts();
    pg_map = pg.pango_cairo_font_map_new();
    pg_shaped = pg.pango_glyph_string_new();
    kw_with_font(16 * 64, 400, 0, 0, 0, 0);
}
