/* Queue order through wrap and growth, and keyboard/pointer agreement on actual shaped glyphs. */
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
        CFIndex c = (CFIndex)kw_bytes_to_chars(shaped->text, byte);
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
