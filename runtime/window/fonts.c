/* The fonts that a program has with it: which file has what, as `src/ui/fonts.rs` writes it, and which of them a text gets. The rules are those of
   CSS, so that a window and a page choose the same. The system only gets bytes, a weight and a slant. Nothing here is of one system. */

enum { FN_GENERIC = 3 };                /* the number of the first family of the program; those before are of the system */
typedef struct { const uint8_t* bytes; int64_t size, from, to; bool is_italic; void* sys; } fn_face;
typedef struct { size_t first, count; int64_t generic; } fn_part;       /* of the next list: the faces of a family, or the families of a stack */
static fn_face* fn_faces;
static fn_part *fn_families, *fn_stacks;
static size_t* fn_members;
static size_t fn_face_count, fn_family_count, fn_stack_count;

/* `table` are numbers with a space between them, and `file` gives the bytes of a file. Before the window opens. */
void kw_fonts_are(const char* table, int64_t n, const char* (*file)(int64_t i, int64_t* size)) {
    char* text = strndup(table, (size_t)n), *at = text;
    size_t room = 1, members = 0;
    for (int64_t i = 0; i < n; i++) room += table[i] == ' ';
    fn_faces = calloc(room, sizeof *fn_faces);
    fn_families = calloc(room, sizeof *fn_families);
    fn_stacks = calloc(room, sizeof *fn_stacks);
    fn_members = calloc(room, sizeof *fn_members);
    if (!text || !fn_faces || !fn_families || !fn_stacks || !fn_members) abort();
    fn_family_count = (size_t)strtoll(at, &at, 10);
    for (size_t i = 0; i < fn_family_count; i++) {
        fn_families[i] = (fn_part){ .first = fn_face_count, .count = (size_t)strtoll(at, &at, 10) };
        for (size_t k = 0; k < fn_families[i].count; k++) {
            fn_face* f = &fn_faces[fn_face_count++];
            f->bytes = (const uint8_t*)file(strtoll(at, &at, 10), &f->size);
            f->from = strtoll(at, &at, 10);
            f->to = strtoll(at, &at, 10);
            f->is_italic = strtoll(at, &at, 10);
        }
    }
    fn_stack_count = (size_t)strtoll(at, &at, 10);
    for (size_t i = 0; i < fn_stack_count; i++) {
        int64_t generic = strtoll(at, &at, 10);
        fn_stacks[i] = (fn_part){ .first = members, .count = (size_t)strtoll(at, &at, 10), .generic = generic };
        for (size_t k = 0; k < fn_stacks[i].count; k++) fn_members[members++] = (size_t)strtoll(at, &at, 10);
    }
    free(text);
}

/* What an axis of a font that can vary has: from where to where, or false if there is none with this name. */
static bool fn_axis(const fn_face* f, const char* name, double* least, double* most) {
#define FN_TWO(i) ((size_t)f->bytes[i] << 8 | f->bytes[(i) + 1])
#define FN_FOUR(i) (FN_TWO(i) << 16 | FN_TWO((i) + 2))
    size_t size = (size_t)f->size, tables = size > 12 ? FN_TWO(4) : 0;
    for (size_t i = 0; i < tables && 28 + i * 16 <= size; i++) {
        size_t at = 12 + i * 16;
        if (memcmp(f->bytes + at, "fvar", 4)) continue;
        size_t start = FN_FOUR(at + 8);
        if (start + 16 > size) return false;
        size_t axis = start + FN_TWO(start + 4), count = FN_TWO(start + 8), each = FN_TWO(start + 10);
        for (; count-- && axis + 16 <= size; axis += each) {
            if (memcmp(f->bytes + axis, name, 4)) continue;
            *least = (double)(int32_t)FN_FOUR(axis + 4) / 65536;
            *most = (double)(int32_t)FN_FOUR(axis + 12) / 65536;
            return true;
        }
        return false;
    }
    return false;
#undef FN_TWO
#undef FN_FOUR
}

/* How a face comes to what a text wants: where it is on its axes, or less than 0 without one, and what has to be made up. */
typedef struct { fn_face* face; double weight, size, italic; bool is_bold, leans; } fn_choice;

/* How far a face is from this weight, by section 5.2 of CSS Fonts 4: between 400 and 500 first up to 500, then down, then up. */
static int64_t fn_distance(const fn_face* f, int64_t weight) {
    enum { WORSE = 10000 };
    if (weight >= f->from && weight <= f->to) return 0;
    int64_t up = f->from - weight, down = weight - f->to;
    if (weight >= 400 && weight <= 500) return up > 0 ? (f->from <= 500 ? up : 2 * WORSE + up) : WORSE + down;
    return weight < 400 ? (down > 0 ? down : WORSE + up) : (up > 0 ? up : WORSE + down);
}
static fn_choice fn_choose(size_t family, int64_t weight, bool is_italic, double size) {
    enum { OTHER_SLANT = 100000 };
    fn_choice c = { .weight = -1, .size = -1, .italic = -1 };
    int64_t best = INT64_MAX;
    for (size_t i = 0; i < fn_families[family].count; i++) {
        fn_face* f = &fn_faces[fn_families[family].first + i];
        int64_t far = fn_distance(f, weight) + (f->is_italic != is_italic ? OTHER_SLANT : 0);
        /* Of two that say the same the last one counts, as with all rules. */
        if (far <= best) { best = far; c.face = f; }
    }
    double least, most;
    if (fn_axis(c.face, "wght", &least, &most)) c.weight = fmin(fmax(fmin(fmax((double)weight, (double)c.face->from), (double)c.face->to), least), most);
    if (fn_axis(c.face, "opsz", &least, &most)) c.size = fmin(fmax(size, least), most);
    if (c.face->is_italic && fn_axis(c.face, "ital", &least, &most)) c.italic = fmin(1, most);
    c.is_bold = weight >= 600 && c.face->to < 600;
    c.leans = is_italic && !c.face->is_italic;
    return c;
}
/* The stack that a number of a family means, or NULL for one of the system. */
static const fn_part* fn_stack_of(int64_t family) { return family >= FN_GENERIC && (size_t)(family - FN_GENERIC) < fn_stack_count ? &fn_stacks[family - FN_GENERIC] : NULL; }
