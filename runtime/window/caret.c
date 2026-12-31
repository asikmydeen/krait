/* The way of the caret through a paragraph that is read in both directions, one place after the other as they are seen. Two places can be at the
   same point: in `aא` one is behind the `a`, and one behind the letter of Hebrew. So the way is a list of places, and not one of points. A key
   goes to the next one in it. The system says which signs a line has from left to right. Nothing here is of one system. */

/* One sign: from which place to which, and whether it is read from right to left. */
typedef struct { uint32_t from, end; bool is_back; } cr_sign;
/* All signs, in the direction of the paragraph, line after line. `places` has one before each sign and one at the end, and `numbers` says
   which of them a place is, or -1 within a sign. */
static struct {
    cr_sign* signs;
    uint32_t *places, *sides;
    int64_t* numbers;
    size_t count, room, first, number_room;
    bool is_back;
} cr;

static void cr_begin(size_t length, bool is_back) {
    cr.count = cr.first = 0;
    cr.is_back = is_back;
    if (length + 1 > cr.number_room) {
        cr.number_room = length + 1 + length / 2;
        free(cr.numbers);
        free(cr.sides);
        cr.numbers = malloc(cr.number_room * sizeof *cr.numbers);
        cr.sides = malloc(cr.number_room * 2 * sizeof *cr.sides);
        if (!cr.numbers || !cr.sides) abort();
    }
    for (size_t i = 0; i <= length; i++) cr.numbers[i] = -1;
}
/* The signs of a line come from left to right. */
static void cr_add(size_t from, size_t end, bool is_back) {
    if (cr.count + 2 > cr.room) {
        cr.room = cr.room ? cr.room * 2 : 256;
        cr.signs = realloc(cr.signs, cr.room * sizeof *cr.signs);
        cr.places = realloc(cr.places, cr.room * sizeof *cr.places);
        if (!cr.signs || !cr.places) abort();
    }
    cr.signs[cr.count++] = (cr_sign){ (uint32_t)from, (uint32_t)end, is_back };
}
/* Where one is when one leaves the sign before the `i`th gap of the line, or comes to the one behind it. */
static uint32_t cr_leaves(size_t i, uint32_t start) {
    if (i == cr.first) return start;
    const cr_sign* s = &cr.signs[i - 1];
    return s->is_back == cr.is_back ? s->end : s->from;
}
static uint32_t cr_enters(size_t i, uint32_t end) {
    if (i == cr.count) return end;
    const cr_sign* s = &cr.signs[i];
    return s->is_back == cr.is_back ? s->from : s->end;
}
/* The line with the places from `start` to `end` is whole. Each gap between two signs is next to two places, which are the same unless the direction
   changes there, and each place is next to two gaps: behind the sign before it, and before the sign behind it. So when one gap has its place,
   that says which one the next gap has, and so on. The first one has that of the sign which is read as the paragraph is. AppKit does the same. */
static void cr_line(size_t start, size_t end) {
    enum { NONE = UINT32_MAX };
    uint32_t a = (uint32_t)start, b = (uint32_t)end;
    if (cr.is_back) for (size_t i = cr.first, k = cr.count; i + 1 < k; i++) { cr_sign s = cr.signs[i]; cr.signs[i] = cr.signs[--k]; cr.signs[k] = s; }
    if (cr.count == cr.first) return;
    bool is_plain = true;
    for (size_t i = cr.first; i < cr.count; i++) is_plain &= cr.signs[i].is_back == cr.is_back;
    if (is_plain) {
        for (size_t i = cr.first; i < cr.count; i++) cr.places[i] = cr.signs[i].from;
    } else {
        for (size_t i = cr.first; i <= cr.count; i++) {
            /* The gap behind the sign that ends at a place, and the gap before the one that begins there. */
            bool from_back = i > cr.first && cr.signs[i - 1].is_back != cr.is_back, to_back = i < cr.count && cr.signs[i].is_back != cr.is_back;
            cr.sides[cr_leaves(i, a) * 2 + from_back] = (uint32_t)i;
            cr.sides[cr_enters(i, b) * 2 + !to_back] = (uint32_t)i;
            cr.places[i] = NONE;
        }
        for (size_t i = cr.first; i <= cr.count; i++) {
            uint32_t place = i == cr.first || cr.signs[i - 1].is_back == cr.is_back ? cr_leaves(i, a) : cr_enters(i, b);
            for (size_t k = i; cr.places[k] == NONE;) {
                cr.places[k] = place;
                k = cr.sides[place * 2] == k ? cr.sides[place * 2 + 1] : cr.sides[place * 2];
                place = cr_leaves(k, a) == place ? cr_enters(k, b) : cr_leaves(k, a);
            }
        }
    }
    /* The end of a line is the start of the next one. */
    for (size_t i = cr.first; i < cr.count; i++) cr.numbers[cr.places[i]] = (int64_t)i;
    cr.first = cr.count;
}
static void cr_end(size_t length) {
    if (!cr.count) cr_add(0, 0, false), cr.count = 0;
    cr.places[cr.count] = (uint32_t)length;
    cr.numbers[length] = (int64_t)cr.count;
}

/* The next place to the left (-1) or to the right (1), or -1 before the start of the paragraph and -2 behind its end. */
static int64_t cr_step(size_t place, int64_t by) {
    int64_t i = cr.numbers[place];
    while (i < 0 && place > 0) i = cr.numbers[--place];
    i += (by < 0) == cr.is_back ? 1 : -1;
    return i < 0 ? -1 : (size_t)i > cr.count ? -2 : (int64_t)cr.places[i];
}
/* The place beside all signs from `from` to `end`: before the first of them that one comes to, or behind the last. */
static size_t cr_beside(size_t from, size_t end, bool is_last) {
    for (size_t i = 0; i < cr.count; i++) {
        const cr_sign* s = &cr.signs[is_last ? cr.count - 1 - i : i];
        if (s->from >= from && s->from < end) return cr.places[(size_t)(s - cr.signs) + is_last];
    }
    return is_last ? end : from;
}
