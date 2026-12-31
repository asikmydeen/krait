/* Queue order through wrap and growth, keyboard/pointer agreement on actual shaped glyphs, lists of dropped files, and other sizes of pictures. */
#ifdef __APPLE__
#include "../../../runtime/window.m"
#else
#include "../../../runtime/window/linux.c"
#endif
#include <assert.h>

static void fifo(int total) {
    for (int i = 0; i < 16; i++) kw_push((kw_event){ .kind = EV_KEY, .key = i });
    for (int i = 0; i < 13; i++) { assert(kw_next() == EV_KEY && kw_e.key == i); }
    for (int i = 16; i < total; i++) kw_push((kw_event){ .kind = EV_KEY, .key = i });
    kw_push((kw_event){ .kind = EV_MOVE, .window = 1, .x = 4 });
    kw_push((kw_event){ .kind = EV_MOVE, .window = 1, .x = 6 });
    kw_push((kw_event){ .kind = EV_MOVE, .window = 2, .x = 7 });
    kw_push((kw_event){ .kind = EV_SCROLL, .mods = 10 });
    kw_push((kw_event){ .kind = EV_SCROLL, .mods = 20 });
    kw_push((kw_event){ .kind = EV_MARK, .text = strdup("に") });
    kw_push((kw_event){ .kind = EV_MARK, .text = strdup("") });
    kw_push((kw_event){ .kind = EV_KEY, .key = 4 });
    kw_push((kw_event){ .kind = EV_TEXT, .text = strdup("茶") });
    for (int i = 13; i < total; i++) { assert(kw_next() == EV_KEY && kw_e.key == i); }
    assert(kw_next() == EV_MOVE && kw_e.window == 1 && kw_e.x == 6);
    assert(kw_next() == EV_MOVE && kw_e.window == 2 && kw_e.x == 7);
    assert(kw_next() == EV_SCROLL && kw_e.mods == 30);
    assert(kw_next() == EV_MARK && !strcmp(kw_e.text, "に"));
    assert(kw_next() == EV_MARK && !kw_e.text[0]);
    assert(kw_next() == EV_KEY && kw_e.key == 4);
    assert(kw_next() == EV_TEXT && !strcmp(kw_e.text, "茶"));
    assert(kw_next() == 0);
}

static void walk(const char* text, int least) {
    int64_t n = (int64_t)strlen(text), at = kw_byte_at(text, n, -64000);
    /* Check logical bytes against the platform's primary caret, including the ambiguous
       run boundaries. A matching inverse alone could pass with two equally wrong maps. */
    for (int64_t byte = 0;;) {
#ifdef __APPLE__
        KWText* shaped = kw_text_of(text, n, kw_now, -1);
        CTLineRef l = (__bridge CTLineRef)shaped->lines[0];
        CFIndex c = (CFIndex)kw_edit_char(shaped, byte);
        int64_t expected = (int64_t)llround(CTLineGetOffsetForStringIndex(l, c, NULL) * 64);
        assert(kw_caret_at(text, n, byte) == expected);
#endif
        if (byte == n) break;
        int64_t next = kw_step(text, n, byte, 1, false);
        assert(next > byte && next <= n);
        byte = next;
    }
    int steps = 0;
    assert(kw_visual_step(text, n, at, -1, -1, 0) < 0);
    for (;;) {
        int64_t next = kw_visual_step(text, n, at, 1, -1, 0);
        if (next < 0) break;
        int64_t x = kw_caret_at(text, n, at), after = kw_caret_at(text, n, next);
        assert(after > x);
        assert(kw_caret_at(text, n, kw_byte_at(text, n, after)) == after);
        int64_t back = kw_visual_step(text, n, next, -1, -1, 0);
        assert(back >= 0 && kw_caret_at(text, n, back) == x);
        at = next;
        assert(++steps <= n);
    }
    assert(steps >= least);
}

static int64_t painted(const char* text, int64_t n, int64_t from, int64_t to) {
    kw_note(true);
    kw_select(text, n, from, to, false, false, 0, 0, 1000 * 64, 20 * 64, 0xff);
    kw_note(false);
    return kw_noted(2) - kw_noted(0);
}
/* What is selected can be seen, also in bytes that are no UTF-8, and is as wide as the way of the caret. */
static void selected(void) {
    const char bad[] = "A\xFFXY";
    assert(painted(bad, 4, 2, 3) > 0);
    for (int64_t i = 0; i < 4; i++) assert(llabs(painted(bad, 4, i, i + 1) - (kw_caret_at(bad, 4, i + 1) - kw_caret_at(bad, 4, i))) <= 1);
    assert(painted("aאבb", 6, 1, 3) > 0 && painted("aאבb", 6, 1, 5) > painted("aאבb", 6, 1, 3));
}

static void drops(void) {
    /* Of many places in a row only the last one counts, but no list of files is lost. */
    kw_carry(0, 1, 1, true);
    kw_carry(0, 2, 2, true);
    kw_drop(0, 2, 2, strdup("/a"));
    kw_drop(0, 3, 3, strdup("/b"));
    kw_carry(0, 0, 0, false);
    assert(kw_next() == EV_CARRY && kw_e.x == 2 && kw_e.key == 1);
    assert(kw_next() == EV_DROP && !strcmp(kw_e.text, "/a"));
    assert(kw_next() == EV_DROP && !strcmp(kw_e.text, "/b"));
    assert(kw_next() == EV_CARRY && kw_e.key == 0);
    assert(kw_next() == 0 && !kw_wants(0) && !kw_wants(77));
    kw_paths all = { 0 };
    kw_add_path(&all, "/50%\n", 5, false);
    kw_add_path(&all, "", 0, false);
    kw_add_path(&all, "/%20", 4, true);
    assert(!strcmp(all.text, "/50%25%0A\n/%20"));
    free(all.text);
#ifndef __APPLE__
    char host[256] = "", list[1024];
    gethostname(host, sizeof host - 1);
    int n = snprintf(list, sizeof list, "# a comment\r\nfile:///a%%20b\r\nhttp://x/y\r\nfile://localhost/c\nfile://%s/d\r\nfile://elsewhere/e\r\nfile:/f\r\nfile:g\r\nfile://\r\nfile:", host);
    char* paths = ca_paths(list, (size_t)n);
    assert(!strcmp(paths, "/a%20b\n/c\n/d\n/f"));
    free(paths);
    assert(!ca_paths("file://elsewhere/e", 18) && !ca_paths("", 0) && !ca_paths("file:", 5));
#endif
}

/* One color stays that color, however small or large the picture becomes, and nothing is read beside it. */
static void sizes(void) {
    for (int from = 1; from < 40; from += 6) for (int to = 1; to < 90; to += 7) {
        uint8_t* pixels = malloc((size_t)from * 3 * 4);
        for (int i = 0; i < from * 3; i++) memcpy(pixels + i * 4, (uint8_t[4]){ 10, 100, 200, 250 }, 4);
        uint8_t* wide = kw_resized(pixels, from, 3, to, 5), *high = kw_resized(pixels, 3, from, 2, to);
        for (int i = 0; i < to * 5; i++) assert(!memcmp(wide + i * 4, (uint8_t[4]){ 10, 100, 200, 250 }, 4));
        for (int i = 0; i < to * 2; i++) assert(!memcmp(high + i * 4, (uint8_t[4]){ 10, 100, 200, 250 }, 4));
        free(pixels);
        free(wide);
        free(high);
    }
    int64_t n = -1;
    const char* why = NULL;
    assert(!kw_remade("no picture", 10, 0, 0, -1, &n, &why) && !n && why);
    assert(!kw_remade("", 0, 5, 5, 90, &n, &why) && !n && why);
}

int main(void) {
#ifdef __APPLE__
    kw_fonts = [NSMutableDictionary new];
    kw_texts = [NSMutableDictionary new];
#else
    pg_open();
#endif
    kw_with_font(16 * 64, 400, 0, 0, 0, 2);
    fifo(8192);
    fifo(16384);
    drops();
    sizes();
    selected();
    walk("latin", 5);
    walk("אבגד", 4);
    walk("aאבגדb", 4);
    walk("אב12 גד", 5);
    walk("aעִבְרִית 12!z", 7);
    walk("A👩‍🚀éZ", 4);
    assert(kw_step("A👩‍🚀Z", strlen("A👩‍🚀Z"), strlen("A👩‍🚀"), -1, false) == 1);
    assert(kw_step("A👩‍🚀Z", strlen("A👩‍🚀Z"), 1, 1, false) == (int64_t)strlen("A👩‍🚀"));
    return 0;
}
