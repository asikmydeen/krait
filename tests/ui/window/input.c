/* Queue order through wrap and growth, the way of the caret in all directions, also next to a text of the system, lists of dropped files, and other sizes of pictures. */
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

/* All places that an arrow key comes to from `at` on, up to where it stops. */
static int went(const char* text, int64_t room, int64_t at, int64_t by, int64_t* out) {
    int64_t n = (int64_t)strlen(text);
    int count = 0;
    for (; at >= 0; at = kw_visual_step(text, n, at, by, room)) { assert(count <= n); out[count++] = at; }
    return count;
}

/* What AppKit says for these texts. Where it goes around in circles, such as in a number at the end of Hebrew in an English line, it is not asked. */
static const struct { const char* text; int64_t way[24]; } WAYS[] = {
    { "", { 0 } }, { "latin", { 0, 1, 2, 3, 4, 5 } }, { "אבגד", { 0, 2, 4, 6, 8 } },
    { "aא", { 0, 1, 3 } }, { "אa", { 0, 2, 3 } }, { "aאבb", { 0, 1, 3, 5, 6 } }, { "aאבגדb", { 0, 1, 7, 5, 3, 9, 10 } }, { "a-אב", { 0, 1, 2, 4, 6 } },
    { "אב12 גד", { 0, 2, 4, 5, 6, 7, 9, 11 } }, { "abc אבג def", { 0, 1, 2, 3, 4, 8, 6, 10, 11, 12, 13, 14 } }, { "אבג abc דהו", { 0, 2, 4, 6, 7, 9, 8, 10, 11, 13, 15, 17 } },
    { "abc אב123 גד def", { 0, 1, 2, 3, 4, 14, 12, 8, 9, 10, 11, 6, 16, 17, 18, 19, 20 } }, { "a א12-34ב b", { 0, 1, 2, 4, 5, 6, 7, 8, 9, 11, 12, 13 } },
    { "אב abc 123 def גד", { 0, 2, 4, 5, 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 16, 17, 19, 21 } }, { "אב, 12% ab-3 ג", { 0, 2, 4, 5, 6, 8, 7, 9, 10, 13, 12, 11, 14, 15, 17 } },
};
enum { MOST = 400 };

static void ways(void) {
    for (size_t i = 0; i < sizeof WAYS / sizeof *WAYS; i++) {
        const char* text = WAYS[i].text;
        int64_t n = (int64_t)strlen(text), there[MOST];
        int forward = kw_goes_back(text, n) ? -1 : 1;
        for (int64_t room = -1; room < 100 * 64; room += 21 * 64) {
            /* A line that ends among signs of both directions has them in another order. */
            if (room >= 0 && kw_measure(text, n, room) > 1 && strcmp(text, "latin") && strcmp(text, "אבגד")) continue;
            int count = went(text, room, 0, forward, there);
            for (int k = 0; k < count; k++) assert(there[k] == WAYS[i].way[k]);
            assert(there[count - 1] == n && kw_visual_step(text, n, n, forward, room) == -2 && kw_visual_step(text, n, 0, -forward, room) == -1);
        }
    }
}

/* In lines of any width each place comes once, from the start to the end, and the way back is the same. */
static void whole_ways(const char* text) {
    int64_t n = (int64_t)strlen(text), there[MOST], back[MOST];
    int signs = 1, forward = kw_goes_back(text, n) ? -1 : 1;
    for (int64_t at = 0; at < n; signs++) at = kw_step(text, n, at, 1, false);
    for (int64_t room = -1; room < 300 * 64; room = room < 0 ? 64 : room + 7 * 64) {
        int count = went(text, room, 0, forward, there);
        assert(count == signs && there[count - 1] == n);
        for (int i = 0; i < count; i++) for (int k = 0; k < i; k++) assert(there[i] != there[k]);
        assert(went(text, room, n, -forward, back) == count);
        for (int i = 0; i < count; i++) assert(back[i] == there[count - 1 - i]);
        for (int i = 0; i + 1 < count; i++) {
            /* Beside one sign are the places on its sides. */
            int64_t from = there[i], to = kw_step(text, n, from, 1, false);
            if (from == n) continue;
            int64_t before = kw_beside(text, n, from, to, false, room), behind = kw_beside(text, n, from, to, true, room);
            assert(kw_visual_step(text, n, before, forward, room) == behind);
        }
        assert(kw_beside(text, n, 0, n, false, room) == 0 && kw_beside(text, n, 0, n, true, room) == n);
    }
}

/* The ends of each line of a text, also without a text of the system: one is where the line before ends, and leans to that. */
static void ends(const char* text) {
    int64_t n = (int64_t)strlen(text), far = 1000000000;
    bool is_back = kw_goes_back(text, n);
    for (int64_t room = 64; room < 300 * 64; room += 7 * 64) {
        int64_t lines = kw_measure(text, n, room), before = 0;
        for (int64_t i = 0; i < lines; i++) {
            assert(kw_byte_in(text, n, i, is_back ? far : -far, room) == before && !kw_leans());
            before = kw_byte_in(text, n, i, is_back ? -far : far, room);
            assert(kw_leans() == (i + 1 < lines));
        }
        assert(before == n);
    }
}

/* The same for any order of signs that there can be, without a system: directions are given at random, and turned around by the rule of Unicode. */
static void random_ways(void) {
    unsigned seed = 7;
#define RANDOM(n) ((seed = seed * 1103515245 + 12345) >> 16) % (n)
    for (int run = 0; run < 200000; run++) {
        int level[12], order[12], n = 1 + (int)(RANDOM(12)), base = (int)(RANDOM(2));
        for (int i = 0; i < n; i++) { level[i] = base + (int)(RANDOM(3)); order[i] = i; }
        for (int l = base + 2; l > 0; l--) for (int i = 0; i < n; i++) {
            int k = i;
            while (k < n && level[k] >= l) k++;
            for (int a = i, b = k - 1; a < b; a++, b--) { int o = order[a]; order[a] = order[b]; order[b] = o; }
            if (k > i) i = k;
        }
        cr_begin((size_t)n, base);
        for (int i = 0; i < n; i++) cr_add((size_t)order[i], (size_t)order[i] + 1, level[order[i]] & 1);
        cr_line(0, (size_t)n);
        cr_end((size_t)n);
        assert(cr.places[0] == 0 && cr.places[n] == (uint32_t)n);
        bool seen[13] = { false };
        for (int i = 0; i <= n; i++) { assert(cr.places[i] <= (uint32_t)n && !seen[cr.places[i]] && cr.numbers[cr.places[i]] == i); seen[cr.places[i]] = true; }
    }
#undef RANDOM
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

/* The caret is where the system has it, and a click there comes to a place at the same point. */
static void carets(const char* text) {
    int64_t n = (int64_t)strlen(text);
    for (int64_t byte = 0;; byte = kw_step(text, n, byte, 1, false)) {
        int64_t x = kw_caret_at(text, n, byte);
#ifdef __APPLE__
        KWText* shaped = kw_text_of(text, n, kw_now, -1);
        CTLineRef l = (__bridge CTLineRef)shaped->lines[0];
        CFIndex c = (CFIndex)[[NSString alloc] initWithBytes:text length:(NSUInteger)byte encoding:NSUTF8StringEncoding].length;
        assert(x == (int64_t)llround(CTLineGetOffsetForStringIndex(l, c, NULL) * 64));
#endif
        assert(kw_caret_at(text, n, kw_byte_at(text, n, x)) == x);
        if (byte == n) break;
    }
    /* Where the direction changes it stays with the sign before it. */
    assert(kw_caret_at("aאבb", 6, 5) == kw_caret_at("aאבb", 6, 1) && kw_caret_at("aאבb", 6, 1) == kw_caret_at("ab", 2, 1));
    /* Beside the line are its ends. */
    bool is_back = kw_goes_back(text, n);
    assert(kw_byte_at(text, n, -64000) == (is_back ? n : 0) && kw_byte_at(text, n, 64000000) == (is_back ? 0 : n));
}

#ifdef __APPLE__
/* A text of the system that nobody sees, with the same font and the same lines. */
static void as_appkit(const char* text, double room) {
    NSString* s = @(text);
    NSTextView* v = [[NSTextView alloc] initWithFrame:NSMakeRect(0, 0, room, 400)];
    v.richText = NO;
    v.font = (__bridge NSFont*)kw_font_of(kw_now);
    v.textContainerInset = NSZeroSize;
    v.textContainer.lineFragmentPadding = 0;
    v.string = s;
    int64_t n = (int64_t)strlen(text), there[MOST];
    for (int by = -1; by <= 1; by += 2) for (int is_end = 0; is_end < 2; is_end++) {
        v.selectedRange = NSMakeRange(is_end ? s.length : 0, 0);
        int count = went(text, (int64_t)(room * 64), is_end ? n : 0, by, there);
        for (int i = 0; i < count + 2; i++) {
            int64_t at = (int64_t)[[s substringToIndex:v.selectedRange.location] lengthOfBytesUsingEncoding:NSUTF8StringEncoding], want = there[i < count ? i : count - 1];
            if (at != want) { printf("%s, %g wide, step %d from %s to the %s: %lld here, and %lld in AppKit\n", text, room, i, is_end ? "the end" : "the start", by < 0 ? "left" : "right", want, at); abort(); }
            if (by < 0) [v moveLeft:nil]; else [v moveRight:nil];
        }
    }
    /* The ends of the line around each place: as it is read, and on the left and the right. */
    bool is_back = kw_goes_back(text, n);
    int64_t width = (int64_t)(room * 64), far = 1000000000;
    for (NSUInteger a = 0; a <= s.length; a++) for (int k = 0; k < 4; k++) {
        if (a < s.length && [s rangeOfComposedCharacterSequenceAtIndex:a].location != a) continue;
        int64_t from = (int64_t)[[s substringToIndex:a] lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
        [v setSelectedRange:NSMakeRange(a, 0) affinity:NSSelectionAffinityDownstream stillSelecting:NO];
        if (k == 0) [v moveToBeginningOfLine:nil]; else if (k == 1) [v moveToEndOfLine:nil]; else if (k == 2) [v moveToLeftEndOfLine:nil]; else [v moveToRightEndOfLine:nil];
        kw_place_in(text, n, from, width, false);
        int64_t ours = kw_byte_in(text, n, kw_place_line(), k == 3 || (k < 2 && (k == 1) != is_back) ? far : -far, width);
        int64_t at = (int64_t)[[s substringToIndex:v.selectedRange.location] lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
        if (at != ours) { printf("%s, %g wide, the %s of the line around %lld: %lld here, and %lld in AppKit\n", text, room, (const char*[]){ "start", "end", "left", "right" }[k], from, ours, at); abort(); }
    }
    /* The side of a selection to which an arrow goes, in one line. With numbers between two parts of Hebrew AppKit goes into the middle of it. */
    if (!strstr(text, "א12-") && kw_measure(text, n, (int64_t)(room * 64)) == 1) for (NSUInteger a = 0; a < s.length; a++) for (NSUInteger b = a + 1; b <= s.length; b++) for (int by = -1; by <= 1; by += 2) {
        /* Nobody selects half of a sign. */
        if ([s rangeOfComposedCharacterSequenceAtIndex:a].location != a || (b < s.length && [s rangeOfComposedCharacterSequenceAtIndex:b].location != b)) continue;
        int64_t from = (int64_t)[[s substringToIndex:a] lengthOfBytesUsingEncoding:NSUTF8StringEncoding], to = (int64_t)[[s substringToIndex:b] lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
        v.selectedRange = NSMakeRange(a, b - a);
        if (by < 0) [v moveLeft:nil]; else [v moveRight:nil];
        int64_t at = (int64_t)[[s substringToIndex:v.selectedRange.location] lengthOfBytesUsingEncoding:NSUTF8StringEncoding], ours = kw_beside(text, n, from, to, (by > 0) != kw_goes_back(text, n), -1);
        if (at != ours) { printf("%s, %lld to %lld is left to the %s: %lld here, and %lld in AppKit\n", text, from, to, by < 0 ? "left" : "right", ours, at); abort(); }
    }
}
#endif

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
    ways();
    random_ways();
    selected();
    const char* const texts[] = { "latin", "אבגד", "aאבגדb", "aא", "אa", "אב12 גד", "aעִבְרִית!z", "A👩‍🚀éZ", "abcd efgh ijkl", "abcdefghijkl", "אבגד הוזח טיכל", "אבגדהוזחטיכל", "abc אבגדהוזח def", "אבג abcdefgh דהו", "abc אבג דהו def", "abc אב12 def", "abc אב 12 34", "aעִבְרִית 12!z" };
    for (size_t i = 0; i < sizeof texts / sizeof *texts; i++) { whole_ways(texts[i]); ends(texts[i]); carets(texts[i]); }
#ifdef __APPLE__
    @autoreleasepool {
        [NSApplication sharedApplication];
        for (size_t i = 1; i < sizeof WAYS / sizeof *WAYS; i++) as_appkit(WAYS[i].text, 1000);
        for (size_t i = 0; i + 3 < sizeof texts / sizeof *texts; i++) for (double room = 1000; room > 40; room = room > 200 ? 75 : room - 33) as_appkit(texts[i], room);
    }
#endif
    assert(kw_step("A👩‍🚀Z", strlen("A👩‍🚀Z"), strlen("A👩‍🚀"), -1, false) == 1);
    assert(kw_step("A👩‍🚀Z", strlen("A👩‍🚀Z"), 1, 1, false) == (int64_t)strlen("A👩‍🚀"));
    return 0;
}
