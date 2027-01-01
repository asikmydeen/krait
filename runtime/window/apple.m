/* What AppKit and UIKit have in common, for window.m and ios.m: Core Text for letters, Core Graphics for icons and ImageIO for pictures, and what a program hands out for
   screen readers and menus. Who includes it has the fields of `KWOwn` that are used here, and has said what `KWFont`, `KWFontDescriptor`, `KW_SERIF` and `KW_ITALIC` are. */

static NSString* kw_string(const char* p, int64_t n) { return [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @""; }

/* The main thread does this now, also while it is in the middle of something that the user does. */
static void kw_on_main(void (^action)(void)) {
    CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopCommonModes, action);
    CFRunLoopWakeUp(CFRunLoopGetMain());
}
/* The worker can open or close windows from a model handler while AppKit runs a
   termination session inside a menu action. Its outer dispatch block has not returned. */
static void kw_sync_main(void (^action)(void)) {
    dispatch_semaphore_t done = dispatch_semaphore_create(0);
    kw_on_main(^{ action(); dispatch_semaphore_signal(done); });
    dispatch_semaphore_wait(done, DISPATCH_TIME_FOREVER);
}

/* ---- Screen readers and others that use the window for its user. The program hands out what is
   in the window after each frame, but only while somebody asks for it: see `kw_is_read`. */
enum { IT_GROUP = 2, IT_TEXT = 4, IT_BUTTON, IT_INPUT, IT_CHECKBOX, IT_SCROLL = 10, IT_LIST, IT_IMAGE = 13, IT_AREA, IT_SELECT, IT_MENU = 17, IT_ITEM, IT_SEPARATOR, IT_SLIDER = 24, IT_PROGRESS, IT_TABS, IT_TAB };
static bool kw_is_typed_in(int64_t kind) { return kind == IT_INPUT || kind == IT_AREA; }
enum { DO_PRESS = 1, DO_FOCUS, DO_LEAVE, DO_SHOW, DO_WRITE, DO_SELECT, DO_MENU, DO_MORE, DO_LESS };
/* `texts` are the name, the value, the placeholder and the `tip`. `has_range` says that `now` is a number between two others. */
@interface KWItem : NSObject { @public int64_t node, ident, around, kind; bool checked, disabled, focused, has_menu, has_words, can_select, has_range, is_upright; CGRect box; NSString* texts[4]; int64_t anchor, caret, row, rows; double now, least, most; }
@end
@implementation KWItem
@end

/* With the lock: */
static double kw_asked_at = -1e9;
static bool kw_has_reader;                      /* VoiceOver or Switch Control is on */

static bool kw_is_read_locked(void) { return kw_has_reader || kw_real_clock() - kw_asked_at < 60; }
bool kw_is_read(void) {
    pthread_mutex_lock(&kw_lock);
    bool is = kw_is_read_locked();
    pthread_mutex_unlock(&kw_lock);
    return is;
}

static NSUInteger kw_chars(NSString* s, int64_t bytes) {
    const char* p = s.UTF8String;
    NSUInteger n = 0;
    for (int64_t i = 0; p && p[i] && i < bytes; i++) n += ((unsigned char)p[i] & 0xC0) == 0x80 ? 0 : (unsigned char)p[i] >= 0xF0 ? 2 : 1;
    return n;
}
static int64_t kw_bytes(NSString* s, NSUInteger chars) {
    chars = MIN(chars, s.length);
    if (chars && chars < s.length) chars = [s rangeOfComposedCharacterSequenceAtIndex:chars].location;
    return (int64_t)[[s substringToIndex:chars] lengthOfBytesUsingEncoding:NSUTF8StringEncoding];
}

static void kw_take_items(KWOwn* o);            /* on the main thread: makes what others see of what was handed out last */
/* Somebody asks. If nobody did for a while, the program first has to say what is there now. */
static void kw_look_again(KWOwn* o) {
    if (!o || !o->of) return;
    pthread_mutex_lock(&kw_lock);
    kw_asked_at = kw_real_clock();
    /* A program that is too slow is asked once, and waited for once. */
    bool is_old = o->items_frame < o->of->frames_drawn && !o->is_asked;
    o->is_asked |= is_old;
    pthread_mutex_unlock(&kw_lock);
    if (is_old) {
        kw_push((kw_event){ .kind = EV_READ, .window = o->number });
        struct timespec until = kw_until(0.2);
        pthread_mutex_lock(&kw_lock);
        while (o->items_frame < o->of->frames_drawn) if (pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
        pthread_mutex_unlock(&kw_lock);
    }
    kw_take_items(o);
}

/* The program hands out one after the other. */
static NSMutableArray<KWItem*>* kw_next_items;
void kw_item_is(int64_t node, int64_t ident, int64_t around, int64_t kind, int64_t state) {
    if (!kw_next_items) kw_next_items = [NSMutableArray new];
    KWItem* i = [KWItem new];
    i->node = node; i->ident = ident; i->around = around; i->kind = kind;
    i->checked = state & 1; i->disabled = state & 2; i->focused = state & 4; i->has_menu = state & 8; i->has_words = state & 16; i->can_select = state & 32;
    [kw_next_items addObject:i];
}
void kw_item_place(int64_t x, int64_t y, int64_t w, int64_t h) { kw_next_items.lastObject->box = CGRectMake((double)x / 64, (double)y / 64, (double)w / 64, (double)h / 64); }
void kw_item_text(int which, const char* p, int64_t n) { kw_next_items.lastObject->texts[which] = n ? [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @"" : @""; }
void kw_item_row(int64_t row, int64_t rows) { KWItem* i = kw_next_items.lastObject; i->row = row; i->rows = rows; }
void kw_item_range(double now, double least, double most, double step, bool is_upright) { KWItem* i = kw_next_items.lastObject; i->has_range = true; i->now = now; i->least = least; i->most = most; i->is_upright = is_upright; }
void kw_item_marks(int64_t anchor, int64_t caret) { KWItem* i = kw_next_items.lastObject; i->anchor = anchor; i->caret = caret; }
void kw_items_end(int64_t anchor, int64_t caret) {
    @autoreleasepool {
        KWOwn* o = kw_own();
        pthread_mutex_lock(&kw_lock);
        o->items = kw_next_items ?: @[];
        o->items_anchor = anchor;
        o->items_caret = caret;
        o->items_frame = kw_on->frames_drawn;
        o->is_asked = false;
        pthread_cond_broadcast(&kw_drawn);
        pthread_mutex_unlock(&kw_lock);
        kw_next_items = nil;
        kw_later(^{ kw_take_items(o); });
    }
}

/* A line of a menu, as the program has it. */
@interface KWEntry : NSObject { @public int64_t window, node, ident, around, kind, key, held, icon; bool checked, disabled; NSString* title; }
@end
@implementation KWEntry
@end

/* Only for the program: the lines of the next menu. */
static NSMutableArray<KWEntry*>* kw_next_entries;
void kw_entry(int64_t node, int64_t ident, int64_t around, int64_t kind, int64_t state, int64_t key, int64_t held, const char* p, int64_t n) {
    @autoreleasepool {
        if (!kw_next_entries) kw_next_entries = [NSMutableArray new];
        KWEntry* e = [KWEntry new];
        e->node = node; e->ident = ident; e->around = around; e->kind = kind; e->key = key; e->held = held;
        e->checked = state & 1; e->disabled = state & 2; e->icon = -1;
        e->title = [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @"";
        e->window = kw_on->number;
        [kw_next_entries addObject:e];
    }
}
/* The one that was given last has this icon. */
void kw_entry_icon(int64_t icon) { kw_next_entries.lastObject->icon = icon; }
static NSArray<KWEntry*>* kw_take_entries(void) { NSArray* all = kw_next_entries ?: @[]; kw_next_entries = nil; return all; }
/* Where nothing is shown: for tests. */
static void kw_say_entries(NSArray<KWEntry*>* all) {
    for (KWEntry* e in all) {
        for (int64_t a = e->around; a >= -1; a = a < 0 ? -2 : all[(NSUInteger)a]->around) printf("  ");
        if (e->kind == IT_SEPARATOR) printf("---\n");
        else printf("%s%s%s", e->title.UTF8String, e->checked ? " (checked)" : "", e->disabled ? " (disabled)" : "");
        if (e->icon >= 0) printf(" (icon %lld)", e->icon);
        if (e->kind != IT_SEPARATOR) printf("\n");
    }
}

void kw_caret_is(int64_t x, int64_t y, int64_t w, int64_t h) {
    pthread_mutex_lock(&kw_lock);
    kw_own()->caret = CGRectMake((double)x / 64, (double)y / 64, (double)w / 64, (double)h / 64);
    pthread_mutex_unlock(&kw_lock);
}

static bool kw_can_blink = true;
static CADisplayLink* sys_link(KWOwn* o, id to);                /* calls its `tick:` with each frame of the screen that the window is on */
/* From now on, or no more: an event for each frame that the screen shows. */
@interface KWTicker : NSObject { @public int64_t number; }
@end
@implementation KWTicker
- (void)tick:(id)link {
    if (!kw_has_event(EV_TICK, number)) kw_push((kw_event){ .kind = EV_TICK, .window = number });
}
@end
static void kw_stop_ticks(KWOwn* o) {
    [o->link invalidate];
    [o->timer invalidate];
    o->link = nil;
    o->timer = nil;
}
void kw_tick(bool on) {
    KWOwn* o = kw_own();
    if (on == o->ticks) return;
    o->ticks = on;
    kw_later(^{
        kw_stop_ticks(o);
        if (!on || !o->of) return;
        KWTicker* ticker = [KWTicker new];
        ticker->number = o->number;
        /* A window that nobody can see gets nothing from the screen. In a test it moves all the same. */
        if (getenv("SAANRU_UI_PLAY")) { if (kw_stopped_at <= 0) { o->timer = [NSTimer timerWithTimeInterval:1.0 / 120 target:ticker selector:@selector(tick:) userInfo:nil repeats:YES]; [NSRunLoop.mainRunLoop addTimer:o->timer forMode:NSRunLoopCommonModes]; } return; }
        o->link = sys_link(o, ticker);
        [o->link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    });
}

/* The caret goes and comes from now on, or stays away. Not in a test, whose pictures would differ,
   unless it says `blink`. */
void kw_blink(bool on) {
    KWOwn* o = kw_own();
    kw_later(^{
        if (o->blink && on) { o->blink.fireDate = [NSDate dateWithTimeIntervalSinceNow:0.53]; return; }
        [o->blink invalidate];
        o->blink = nil;
        if (!on || !kw_can_blink || !o->of) return;
        int64_t number = o->number;
        o->blink = [NSTimer timerWithTimeInterval:0.53 repeats:YES block:^(NSTimer* t) { kw_push((kw_event){ .kind = EV_BLINK, .window = number }); }];
        o->blink.tolerance = 0.05;
        [NSRunLoop.mainRunLoop addTimer:o->blink forMode:NSRunLoopCommonModes];
    });
}

static NSUInteger kw_next_word(NSString* s, NSUInteger from, bool is_forward);          /* where the next word ends, or the one before begins */
/* ---- Letters in memory. A context for `w` x `h` pixels, which have to be clear; without colors it has nothing but alpha. */
static CGContextRef kw_context(void* pixels, int w, int h, bool has_color) {
    if (!has_color) return CGBitmapContextCreate(pixels, (size_t)w, (size_t)h, 8, (size_t)w, NULL, (CGBitmapInfo)kCGImageAlphaOnly);
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(pixels, (size_t)w, (size_t)h, 8, (size_t)w * 4, space, (CGBitmapInfo)kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little);
    CGColorSpaceRelease(space);
    return c;
}

/* A font that is made bolder than its file has a matrix that is so much larger, which nobody sees. So it is another font than the one it comes from. */
static const double KW_BOLDER = 1.00001;
/* How thick the line around its letters is for that, as Skia has it. */
static double kw_bolder(CTFontRef font) {
    if (CTFontGetMatrix(font).a < (1 + KW_BOLDER) / 2) return 0;
    double size = CTFontGetSize(font), part = (fmin(fmax(size, 9), 36) - 9) / 27;
    return size * (1 / 24.0 + part * (1 / 32.0 - 1 / 24.0));
}
/* A font is the address of a CTFont, which `kw_draw_line` keeps alive. */
static sys_bitmap sys_glyph(uint64_t font_number, uint32_t glyph, double scale, int quarter) {
    CTFontRef font = (CTFontRef)(uintptr_t)font_number;
    CGGlyph g = (CGGlyph)glyph;
    sys_bitmap b = { .has_color = CTFontGetSymbolicTraits(font) & kCTFontTraitColorGlyphs };
    CGRect r = CTFontGetBoundingRectsForGlyphs(font, kCTFontOrientationHorizontal, &g, NULL, 1);
    if (!(r.size.width > 0 && r.size.height > 0)) return b;
    double off = quarter / 4.0, bolder = kw_bolder(font);
    if (bolder > 0) r = CGRectInset(r, -bolder, -bolder);
    int left = (int)floor(r.origin.x * scale + off) - 1, right = (int)ceil(CGRectGetMaxX(r) * scale + off) + 1;
    int low = (int)floor(r.origin.y * scale) - 1, high = (int)ceil(CGRectGetMaxY(r) * scale) + 1;
    b.x = left; b.y = -high; b.w = right - left; b.h = high - low;
    /* No sheet has room for it. */
    if (b.w > SHEET || b.h > SHEET) return b;
    b.pixels = calloc((size_t)b.w * (size_t)b.h, b.has_color ? 4 : 1);
    if (!b.pixels) abort();
    @autoreleasepool {
        CGContextRef c = kw_context(b.pixels, b.w, b.h, b.has_color);
        CGContextSetAllowsFontSubpixelPositioning(c, true);
        CGContextSetShouldSubpixelPositionFonts(c, true);
        CGContextSetAllowsFontSubpixelQuantization(c, false);
        CGContextSetShouldSubpixelQuantizeFonts(c, false);
        CGContextTranslateCTM(c, off - left, -low);
        CGContextScaleCTM(c, scale, scale);
        CGPoint zero = CGPointZero;
        if (bolder > 0) { CGContextSetTextDrawingMode(c, kCGTextFillStroke); CGContextSetLineWidth(c, bolder); CGContextSetLineJoin(c, kCGLineJoinMiter); }
        CTFontDrawGlyphs(font, &g, &zero, 1, c);
        CGContextRelease(c);
    }
    return b;
}

/* ---- Texts. */
@interface KWText : NSObject {
@public
    NSString* text;
    NSMutableArray* lines;              /* of CTLine */
    NSMutableArray<NSNumber*>* starts;  /* the first character of each, and the end */
    double narrow, wide, above, below;
    NSData* charBytes;                    /* for edits: original byte offset at each UTF-16 index */
    NSMutableDictionary<NSNumber*, NSArray<NSData*>*>* stops;
    bool latinBytes;
    int direction;                      /* of the paragraph: 1 from the left, -1 from the right, and 0 as long as nobody asked */
}
@end
@implementation KWText
@end

typedef struct { int64_t size, weight, italic, family, spacing, white_space; } kw_font;
static NSMutableDictionary<NSString*, id>* kw_fonts;
static NSMutableDictionary<NSData*, KWText*>* kw_texts;

#include "fonts.c"
#include "caret.c"

static CTFontRef kw_font_of(kw_font f);
/* What the system needs to know of a face, with its places on the axes. */
static CTFontDescriptorRef kw_describe(fn_choice c) {
    if (!c.face->sys) {
        NSData* data = [NSData dataWithBytesNoCopy:(void*)c.face->bytes length:(NSUInteger)c.face->size freeWhenDone:NO];
        c.face->sys = (void*)CTFontManagerCreateFontDescriptorFromData((__bridge CFDataRef)data);
        if (!c.face->sys) { fprintf(stderr, "error: the window cannot use a font of the program, which this system does not know\n"); exit(2); }
    }
    /* As numbers: `@('wght')` would be one letter. */
    const uint32_t weight = 'wght', optical = 'opsz', italic = 'ital';
    NSMutableDictionary* at = [NSMutableDictionary new];
    if (c.weight >= 0) at[@(weight)] = @(c.weight);
    if (c.size >= 0) at[@(optical)] = @(c.size);
    if (c.italic >= 0) at[@(italic)] = @(c.italic);
    if (!at.count) return (CTFontDescriptorRef)CFRetain(c.face->sys);
    return CTFontDescriptorCreateCopyWithAttributes(c.face->sys, (__bridge CFDictionaryRef)@{ (id)kCTFontVariationAttribute : at });
}
/* A font of the program. For signs that it does not have the next ones of the stack are asked, and then that of the system. */
static CTFontRef kw_own_font(const fn_part* stack, kw_font f) {
    double size = (double)f.size / 64;
    fn_choice c = fn_choose(fn_members[stack->first], f.weight, f.italic, size);
    NSMutableArray* others = [NSMutableArray new];
    for (size_t i = 1; i < stack->count; i++) [others addObject:(__bridge_transfer id)kw_describe(fn_choose(fn_members[stack->first + i], f.weight, f.italic, size))];
    kw_font system = f;
    system.family = stack->generic;
    [others addObject:(__bridge_transfer id)CTFontCopyFontDescriptor(kw_font_of(system))];
    CTFontDescriptorRef plain = kw_describe(c), whole = CTFontDescriptorCreateCopyWithAttributes(plain, (__bridge CFDictionaryRef)@{ (id)kCTFontCascadeListAttribute : others });
    CGAffineTransform how = CGAffineTransformMake(c.is_bold ? KW_BOLDER : 1, 0, c.leans ? 0.25 : 0, 1, 0, 0);
    CTFontRef font = CTFontCreateWithFontDescriptor(whole, size, c.is_bold || c.leans ? &how : NULL);
    CFRelease(plain);
    CFRelease(whole);
    return font;
}

static CTFontRef kw_font_of(kw_font f) {
    NSString* key = [NSString stringWithFormat:@"%lld %lld %lld %lld", f.size, f.weight, f.italic, f.family];
    id known = kw_fonts[key];
    if (known) return (__bridge CTFontRef)known;
    const fn_part* stack = fn_stack_of(f.family);
    if (stack) {
        id own = (__bridge_transfer id)kw_own_font(stack, f);
        kw_fonts[key] = own;
        return (__bridge CTFontRef)own;
    }
    static const double weights[] = { -0.8, -0.6, -0.4, 0, 0.23, 0.3, 0.4, 0.56, 0.62 };
    int64_t w = f.weight < 100 ? 100 : f.weight > 900 ? 900 : f.weight;
    double weight = weights[(w + 50) / 100 - 1], size = (double)f.size / 64;
    KWFont* font = f.family == 2 ? [KWFont monospacedSystemFontOfSize:size weight:weight] : [KWFont systemFontOfSize:size weight:weight];
    if (f.family == 1) {
        KWFontDescriptor* d = [font.fontDescriptor fontDescriptorWithDesign:KW_SERIF];
        if (d) font = [KWFont fontWithDescriptor:d size:size] ?: font;
    }
    if (f.italic) {
        KWFontDescriptor* d = [font.fontDescriptor fontDescriptorWithSymbolicTraits:font.fontDescriptor.symbolicTraits | KW_ITALIC];
        font = [KWFont fontWithDescriptor:d size:size] ?: font;
    }
    kw_fonts[key] = font;
    return (__bridge CTFontRef)font;
}

static NSString* kw_collapse(NSString* s) {
    NSMutableString* out = [NSMutableString stringWithCapacity:s.length];
    bool gap = false;
    for (NSUInteger i = 0; i < s.length; i++) {
        unichar c = [s characterAtIndex:i];
        if (c == ' ' || c == '\t' || c == '\n' || c == '\r') { gap = out.length > 0; continue; }
        if (gap) [out appendString:@" "];
        gap = false;
        [out appendFormat:@"%C", c];
    }
    return out;
}

static bool kw_needs_collapse(NSString* s) {
    bool was = true;
    for (NSUInteger i = 0; i < s.length; i++) {
        unichar c = [s characterAtIndex:i];
        if (c == '\t' || c == '\n' || c == '\r' || (c == ' ' && was)) return true;
        was = c == ' ';
    }
    return was && s.length;
}

static double kw_width_of(CTLineRef l) { return CTLineGetTypographicBounds(l, NULL, NULL, NULL) - CTLineGetTrailingWhitespaceWidth(l); }

/* The text in lines of at most `room`, or without breaks for -1. Kept for the next time. */
static KWText* kw_text_of(const char* p, int64_t n, kw_font f, int64_t room) {
    if (f.white_space == 1) room = -1;
    NSMutableData* key = [NSMutableData dataWithCapacity:sizeof f + 8 + (size_t)n];
    [key appendBytes:&f length:sizeof f];
    [key appendBytes:&room length:sizeof room];
    [key appendBytes:p length:(NSUInteger)n];
    KWText* t = kw_texts[key];
    if (t) return t;
    kw_shaped((size_t)n);
    if (kw_texts.count > 50000) [kw_texts removeAllObjects];
    t = [KWText new];
    NSString* s = [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding];
    t->latinBytes = !s;
    if (!s) s = [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSISOLatin1StringEncoding];
    if (f.white_space != 2 && kw_needs_collapse(s)) s = kw_collapse(s);
    CTFontRef font = kw_font_of(f);
    NSMutableDictionary* how = [@{ (id)kCTFontAttributeName : (__bridge id)font, (id)kCTForegroundColorFromContextAttributeName : @YES } mutableCopy];
    if (f.spacing) how[(id)kCTKernAttributeName] = @((double)f.spacing / 4096);
    NSAttributedString* a = [[NSAttributedString alloc] initWithString:s attributes:how];
    t->text = s;
    t->lines = [NSMutableArray new];
    t->starts = [NSMutableArray new];
    t->above = CTFontGetAscent(font);
    t->below = CTFontGetDescent(font);
    CTTypesetterRef set = CTTypesetterCreateWithAttributedString((__bridge CFAttributedStringRef)a);
    CFIndex at = 0, end = (CFIndex)s.length;
    while (at < end) {
        NSRange hard = f.white_space == 2 ? [s rangeOfString:@"\n" options:0 range:NSMakeRange((NSUInteger)at, (NSUInteger)(end - at))] : NSMakeRange(NSNotFound, 0);
        CFIndex stop = hard.location == NSNotFound ? end : (CFIndex)hard.location;
        CFIndex take = stop - at;
        if (room >= 0 && take > 0) take = MIN(take, MAX(CTTypesetterSuggestLineBreak(set, at, ((double)room + 1) / 64), 1));
        CTLineRef l = CTTypesetterCreateLine(set, CFRangeMake(at, take));
        [t->lines addObject:(__bridge_transfer id)l];
        [t->starts addObject:@(at)];
        at += take;
        if (at == stop && stop < end) {
            at++;
            /* An end of line at the end starts one more. */
            if (at == end) { [t->lines addObject:(__bridge_transfer id)CTTypesetterCreateLine(set, CFRangeMake(at, 0))]; [t->starts addObject:@(at)]; }
        }
    }
    [t->starts addObject:@(end)];
    if (room < 0) {
        for (id l in t->lines) t->wide = MAX(t->wide, kw_width_of((__bridge CTLineRef)l));
        CFIndex from = 0;
        for (CFIndex i = 0; i <= end; i++) {
            if (i < end && ![NSCharacterSet.whitespaceAndNewlineCharacterSet characterIsMember:[s characterAtIndex:(NSUInteger)i]]) continue;
            if (i > from) {
                /* A word of Chinese can break between any two signs. */
                CFIndex k = from;
                while (k < i) {
                    CFIndex step = i - k;
                    if ([s characterAtIndex:(NSUInteger)k] >= 0x2E80) step = MIN(step, MAX(CTTypesetterSuggestLineBreak(set, k, 1), 1));
                    CTLineRef l = CTTypesetterCreateLine(set, CFRangeMake(k, step));
                    t->narrow = MAX(t->narrow, kw_width_of(l));
                    CFRelease(l);
                    k += step;
                }
            }
            from = i + 1;
        }
        if (f.white_space == 1) t->narrow = t->wide;
    }
    CFRelease(set);
    kw_texts[key] = t;
    return t;
}

static KWText* kw_last;
static kw_font kw_now;
/* The font for the next functions. */
void kw_with_font(int64_t size, int64_t weight, int64_t italic, int64_t family, int64_t spacing, int64_t white_space) { kw_now = (kw_font){ size, weight, italic, family, spacing, white_space }; }
int64_t kw_measure(const char* p, int64_t n, int64_t room) { @autoreleasepool { kw_last = kw_text_of(p, n, kw_now, room); return (int64_t)kw_last->lines.count; } }
int64_t kw_narrow(void) { return (int64_t)ceil(kw_last->narrow * 64); }
int64_t kw_wide(void) { return (int64_t)ceil(kw_last->wide * 64); }
static int64_t kw_whole(double x) { double scale = kw_scale_now(); return (int64_t)llround(round(x * scale) / scale * 64); }
/* How far the letters go above and below their line, in whole pixels of the screen as in browsers. */
int64_t kw_above(void) { return kw_whole(kw_last ? kw_last->above : CTFontGetAscent(kw_font_of(kw_now))); }
int64_t kw_below(void) { return kw_whole(kw_last ? kw_last->below : CTFontGetDescent(kw_font_of(kw_now))); }


/* Caret positions in one shaped line, sorted left to right, for what is under the pointer. A byte can have two visual
   positions at a bidi boundary; both hosts use the primary position, as they do when painting. The arrow keys go by `caret.c`. */
typedef struct { int64_t x; size_t at; } kw_caret_stop;
static int kw_by_x(const void* a, const void* b) {
    const kw_caret_stop *u = a, *v = b;
    if (u->x != v->x) return u->x > v->x ? 1 : -1;
    return u->at > v->at ? 1 : u->at < v->at ? -1 : 0;
}
/* Returns the first stop at or past x, or strictly past x when after is set. */
static size_t kw_stop_index(const kw_caret_stop* stops, size_t count, int64_t x, bool after) {
    size_t lo = 0, hi = count;
    while (lo < hi) {
        size_t mid = lo + (hi - lo) / 2;
        if (stops[mid].x < x || (after && stops[mid].x == x)) lo = mid + 1;
        else hi = mid;
    }
    return lo;
}

/* UTF-16 offsets in Core Text and byte offsets in Saanru. Keep both directions cheap during
   repeated editing of this shaping. The two code units of a surrogate pair start at the same byte. */
static const int64_t* kw_edit_offsets(KWText* t) {
    static KWText* previous;
    if (t != previous) {
        if (previous) { previous->charBytes = nil; previous->stops = nil; }
        previous = t;
    }
    if (!t->charBytes) {
        NSUInteger n = t->text.length;
        NSMutableData* data = [NSMutableData dataWithLength:(n + 1) * sizeof(int64_t)];
        int64_t* bytes = data.mutableBytes;
        int64_t at = 0;
        for (NSUInteger i = 0; i < n; ) {
            unichar c = [t->text characterAtIndex:i];
            bytes[i++] = at;
            if (t->latinBytes || c < 0x80) at++;
            else if (CFStringIsSurrogateHighCharacter(c) && i < n) { bytes[i++] = at; at += 4; }
            else at += c < 0x800 ? 2 : 3;
        }
        bytes[n] = at;
        t->charBytes = data;
    }
    return t->charBytes.bytes;
}
static NSUInteger kw_edit_char(KWText* t, int64_t byte) {
    const int64_t* bytes = kw_edit_offsets(t);
    NSUInteger lo = 0, hi = t->text.length;
    while (lo < hi) {
        NSUInteger m = lo + (hi - lo) / 2;
        if (bytes[m] < byte) lo = m + 1; else hi = m;
    }
    return lo;
}
static NSArray<NSData*>* kw_line_stops(KWText* t, NSUInteger line) {
    kw_edit_offsets(t);
    NSArray<NSData*>* known = t->stops[@(line)];
    if (known) return known;
    if (!t->stops) t->stops = [NSMutableDictionary new];
    CTLineRef l = (__bridge CTLineRef)t->lines[line];
    CFRange range = CTLineGetStringRange(l);
    NSUInteger first = (NSUInteger)range.location, end = first + (NSUInteger)range.length;
    NSMutableData* logical = [NSMutableData dataWithLength:(range.length + 1) * sizeof(int64_t)];
    int64_t* positions = logical.mutableBytes;
    for (NSUInteger i = 0; i <= (NSUInteger)range.length; i++) positions[i] = INT64_MIN;
    /* Core Text supplies both edges in one pass. Only a boundary between two directions
       needs a query for which of its two possible positions Core Text paints. */
    CTLineEnumerateCaretOffsets(l, ^(double offset, CFIndex ch, bool leading, bool* stop) {
        CFIndex at = ch + (leading ? 0 : 1);
        if (at < range.location || at > (CFIndex)end) return;
        int64_t* value = &positions[at - range.location];
        int64_t x = (int64_t)llround(offset * 64);
        if (*value == INT64_MIN) *value = x;
        else if (*value != x) *value = (int64_t)llround(CTLineGetOffsetForStringIndex(l, at, NULL) * 64);
    });
    /* At the ends of the line there is only one edge to be had, and it can be the other one. */
    positions[0] = (int64_t)llround(CTLineGetOffsetForStringIndex(l, range.location, NULL) * 64);
    positions[range.length] = (int64_t)llround(CTLineGetOffsetForStringIndex(l, (CFIndex)end, NULL) * 64);
    NSMutableData* data = [NSMutableData new];
    for (NSUInteger c = first;;) {
        if (positions[c-first] == INT64_MIN) positions[c-first] = (int64_t)llround(CTLineGetOffsetForStringIndex(l, (CFIndex)c, NULL) * 64);
        kw_caret_stop s = { positions[c-first], c };
        [data appendBytes:&s length:sizeof s];
        if (c >= end) break;
        c = MIN(end, NSMaxRange([t->text rangeOfComposedCharacterSequenceAtIndex:c]));
    }
    qsort(data.mutableBytes, data.length / sizeof(kw_caret_stop), sizeof(kw_caret_stop), kw_by_x);
    return t->stops[@(line)] = @[data, logical];
}
static int64_t kw_cursor_x(KWText* t, NSUInteger line, NSUInteger at) {
    CTLineRef l = (__bridge CTLineRef)t->lines[line];
    CFRange r = CTLineGetStringRange(l);
    if ((CFIndex)at >= r.location && (CFIndex)at <= r.location + r.length) {
        NSData* data = kw_line_stops(t, line)[1];
        int64_t x = ((const int64_t*)data.bytes)[at - (NSUInteger)r.location];
        if (x != INT64_MIN) return x;
    }
    return (int64_t)llround(CTLineGetOffsetForStringIndex(l, (CFIndex)at, NULL) * 64);
}
/* Whether the paragraph is read from right to left: the first letter that has a direction says that, but for those in isolates. */
static bool kw_is_back(KWText* t) {
    if (!t->direction) {
        static NSRegularExpression* first;
        if (!first) first = [NSRegularExpression regularExpressionWithPattern:@"^(?:[\u2066-\u2068][^\u2069]*(?:\u2069|$)|[^\\p{Bidi_Class=L}\\p{Bidi_Class=R}\\p{Bidi_Class=AL}])*[\\p{Bidi_Class=R}\\p{Bidi_Class=AL}]" options:0 error:NULL];
        NSUInteger n = t->text.length, i = 0;
        while (i < n && [t->text characterAtIndex:i] < 0x590) i++;
        t->direction = i < n && [first rangeOfFirstMatchInString:t->text options:0 range:NSMakeRange(0, n)].location != NSNotFound ? -1 : 1;
    }
    return t->direction < 0;
}
static NSUInteger kw_nearest(KWText* t, NSUInteger line, int64_t x) {
    /* Beside the line is its start or its end, also where another place is at the same point. */
    CTLineRef l = (__bridge CTLineRef)t->lines[line];
    bool is_right = x > (int64_t)ceil(CTLineGetTypographicBounds(l, NULL, NULL, NULL) * 64);
    if (is_right || x < 0) {
        CFRange r = CTLineGetStringRange(l);
        return (NSUInteger)(is_right == kw_is_back(t) ? r.location : r.location + r.length);
    }
    NSData* data = kw_line_stops(t, line)[0];
    const kw_caret_stop* s = data.bytes;
    size_t n = data.length / sizeof *s, i = kw_stop_index(s, n, x, false);
    if (!i) return s[0].at;
    if (i == n || x - s[i-1].x < s[i].x - x) i = kw_stop_index(s, n, s[i-1].x, false);
    return s[i].at;
}

/* Where the caret is in a text of one line, for a place in bytes, and the other way round. */
int64_t kw_caret_at(const char* p, int64_t n, int64_t byte) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, -1);
        if (!t->lines.count) return 0;
        return kw_cursor_x(t, 0, kw_edit_char(t, byte));
    }
}
int64_t kw_byte_at(const char* p, int64_t n, int64_t x) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, -1);
        if (!t->lines.count) return 0;
        return kw_edit_offsets(t)[kw_nearest(t, 0, x)];
    }
}
/* The same in a text whose lines are at most `room` wide: how far from the left, and `kw_place_line`.
   Where a line was broken for want of room, `leans` is for its end and not the start of the next. */
static int64_t kw_found_line;
static bool kw_found_leans;
static NSUInteger kw_line_start(KWText* t, NSUInteger i) { return t->starts[i].unsignedIntegerValue; }
int64_t kw_place_in(const char* p, int64_t n, int64_t byte, int64_t room, bool leans) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, room);
        NSUInteger at = kw_edit_char(t, byte), line = 0;
        kw_found_line = 0;
        if (!t->lines.count) return 0;
        while (line + 1 < t->lines.count && kw_line_start(t, line + 1) <= at) line++;
        if (leans && line && kw_line_start(t, line) == at) line--;
        kw_found_line = (int64_t)line;
        return kw_cursor_x(t, line, at);
    }
}
int64_t kw_place_line(void) { return kw_found_line; }
int64_t kw_byte_in(const char* p, int64_t n, int64_t line, int64_t x, int64_t room) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, room);
        kw_found_leans = false;
        if (!t->lines.count) return 0;
        NSUInteger i = MIN((NSUInteger)MAX(line, 0), t->lines.count - 1);
        NSUInteger at = kw_nearest(t, i, x);
        kw_found_leans = i + 1 < t->lines.count && at >= kw_line_start(t, i + 1);
        return kw_edit_offsets(t)[at];
    }
}
bool kw_leans(void) { return kw_found_leans; }

/* The way of the caret through a text with such lines. That of the last one is kept, since a key is often pressed again. */
static void kw_find_way(KWText* t) {
    static KWText* known;
    if (t == known) return;
    known = t;
    NSString* s = t->text;
    NSUInteger n = s.length, count = t->lines.count;
    cr_begin(n, kw_is_back(t));
    for (NSUInteger i = 0; i < count; i++) {
        NSUInteger start = [t->starts[i] unsignedIntegerValue], next = [t->starts[i + 1] unsignedIntegerValue], end = start;
        for (id each in (__bridge NSArray*)CTLineGetGlyphRuns((__bridge CTLineRef)t->lines[i])) {
            CTRunRef run = (__bridge CTRunRef)each;
            CFRange r = CTRunGetStringRange(run);
            bool is_back = CTRunGetStatus(run) & kCTRunStatusRightToLeft;
            NSUInteger from = (NSUInteger)r.location, stop = from + (NSUInteger)r.length;
            end = MAX(end, stop);
            /* What begins before the run belongs to that one. */
            if (from > start && from < stop) { NSRange sign = [s rangeOfComposedCharacterSequenceAtIndex:from]; if (sign.location < from) from = NSMaxRange(sign); }
            for (NSUInteger at = is_back ? stop : from; is_back ? at > from : at < stop;) {
                unichar c = [s characterAtIndex:is_back ? at - 1 : at], other = is_back ? (at - 1 > from ? [s characterAtIndex:at - 2] : 0) : at + 1 < n ? [s characterAtIndex:at + 1] : 0;
                bool is_single = c < 0x300 && other < 0x300 && c != '\r' && other != '\r';
                NSRange sign = is_single ? NSMakeRange(is_back ? at - 1 : at, 1) : [s rangeOfComposedCharacterSequenceAtIndex:is_back ? at - 1 : at];
                cr_add(sign.location, NSMaxRange(sign), is_back);
                at = is_back ? sign.location : NSMaxRange(sign);
            }
        }
        /* An end of line is in no run. */
        if (end < next) {
            size_t signs = cr.count - cr.first;
            cr_add(end, next, cr.is_back);
            if (cr.is_back && signs) { cr_sign last = cr.signs[cr.count - 1]; memmove(&cr.signs[cr.first + 1], &cr.signs[cr.first], signs * sizeof last); cr.signs[cr.first] = last; }
        }
        cr_line(start, next);
    }
    cr_end(n);
}
int64_t kw_visual_step(const char* p, int64_t n, int64_t byte, int64_t by, int64_t room) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, room);
        kw_find_way(t);
        int64_t at = cr_step(kw_edit_char(t, byte), by);
        return at < 0 ? at : kw_edit_offsets(t)[at];
    }
}
/* Where the caret goes when what is selected is left on one side: that of the start of the paragraph, or of its end. */
int64_t kw_beside(const char* p, int64_t n, int64_t from, int64_t to, bool is_last, int64_t room) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, room);
        kw_find_way(t);
        return kw_edit_offsets(t)[cr_beside(kw_edit_char(t, from), kw_edit_char(t, to), is_last)];
    }
}
bool kw_goes_back(const char* p, int64_t n) { @autoreleasepool { return kw_is_back(kw_text_of(p, n, kw_now, -1)); } }

/* The end of the sign or word before (-1) or after (1) a place, which can be several characters. */
int64_t kw_step(const char* p, int64_t n, int64_t byte, int64_t by, bool is_word) {
    @autoreleasepool {
        kw_font f = kw_now;
        f.white_space = 2;
        KWText* t = kw_text_of(p, n, f, -1);
        NSString* s = t->text;
        NSUInteger i = kw_edit_char(t, byte), end = s.length;
        if (is_word) {
            i = kw_next_word(s, i, by > 0);
        } else if (by > 0) {
            if (i < end) i = NSMaxRange([s rangeOfComposedCharacterSequenceAtIndex:i]);
        } else if (i > 0) {
            i = [s rangeOfComposedCharacterSequenceAtIndex:i - 1].location;
        }
        return kw_edit_offsets(t)[i];
    }
}

static void kw_draw_line(CTLineRef line, double x, double y, int64_t color) {
    for (id each in (__bridge NSArray*)CTLineGetGlyphRuns(line)) {
        CTRunRef run = (__bridge CTRunRef)each;
        CFIndex n = CTRunGetGlyphCount(run);
        CTFontRef font = CFDictionaryGetValue(CTRunGetAttributes(run), kCTFontAttributeName);
        /* Fonts that stand in for another one are made anew for each line. */
        static NSMutableDictionary* same;
        if (!same) same = [NSMutableDictionary new];
        id one = same[(__bridge id)font];
        if (!one) { one = (__bridge id)font; same[one] = one; }
        font = (__bridge CTFontRef)one;
        CGGlyph few[256];
        CGPoint places[256];
        for (CFIndex from = 0; from < n; from += 256) {
            CFIndex m = MIN(n - from, 256);
            CTRunGetGlyphs(run, CFRangeMake(from, m), few);
            CTRunGetPositions(run, CFRangeMake(from, m), places);
            for (CFIndex i = 0; i < m; i++) kw_add_glyph((uint64_t)(uintptr_t)font, few[i], x + places[i].x * kw_px, y - places[i].y * kw_px, color);
        }
    }
}

/* A line of a text as it is drawn: `left` from the edge of its room, and `wide`. One that is cut has an ellipsis behind the
   first `kept` of `all`, which is the line with the rest of the text. */
typedef struct { CTLineRef line, all; double left, wide, kept; bool is_cut; } kw_drawn_line;
static NSUInteger kw_lines_drawn(KWText* t, int64_t most) { return most > 0 ? MIN(t->lines.count, (NSUInteger)most) : t->lines.count; }
static kw_drawn_line kw_drawn_at(KWText* t, NSUInteger i, double room, int64_t align, int64_t most, bool has_ellipsis) {
    kw_drawn_line d = { .line = (CTLineRef)CFRetain((__bridge CTLineRef)t->lines[i]) };
    NSUInteger count = kw_lines_drawn(t, most);
    d.wide = kw_width_of(d.line);
    if ((has_ellipsis && d.wide > room + 0.02) || (i + 1 == count && count < t->lines.count)) {
        NSMutableDictionary* how = [@{ (id)kCTFontAttributeName : (__bridge id)kw_font_of(kw_now), (id)kCTForegroundColorFromContextAttributeName : @YES } mutableCopy];
        NSString* rest = [t->text substringFromIndex:kw_line_start(t, i)];
        d.all = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc] initWithString:rest attributes:how]);
        CTLineRef dots = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc] initWithString:@"\u2026" attributes:how]);
        CTLineRef cut = CTLineCreateTruncatedLine(d.all, room, kCTLineTruncationEnd, dots);
        if (cut) {
            CFRelease(d.line);
            d.line = cut;
            d.wide = kw_width_of(cut);
            d.is_cut = kw_width_of(d.all) > room;
            d.kept = MAX(d.wide - kw_width_of(dots), 0);
        }
        CFRelease(dots);
    }
    d.left = MAX(align == 2 ? (room - d.wide) / 2 : align == 3 ? room - d.wide : 0, 0);
    return d;
}
static void kw_drop_line(kw_drawn_line d) { CFRelease(d.line); if (d.all) CFRelease(d.all); }

/* `align` is 1 for left, 2 for the middle, 3 for right; `under` has 1 for a line under it,
   2 through it and 4 over it. More lines than `most` are left out, with an ellipsis. */
void kw_text(const char* p, int64_t n, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t under, int64_t most, bool has_ellipsis) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, w);
        double above = round(t->above * kw_px) / kw_px, below = round(t->below * kw_px) / kw_px, high = (double)line_height / 64;
        for (NSUInteger i = 0; i < kw_lines_drawn(t, most); i++) {
            double top = (double)y / 64 + high * (double)i, base = top + floor((high - above - below) / 2 * kw_px) / kw_px + above;
            if ((top + high + 20) * kw_px >= kw_clip.y && (top - 20) * kw_px <= kw_clip.w) {
                kw_drawn_line d = kw_drawn_at(t, i, (double)w / 64, align, most, has_ellipsis);
                double px = ((double)x / 64 + d.left) * kw_px;
                kw_draw_line(d.line, px, round(base * kw_px), color);
                CTFontRef font = kw_font_of(kw_now);
                double thick = MAX(round(CTFontGetUnderlineThickness(font) * kw_px), 1), size = (double)kw_now.size / 64;
                double ys[3] = { base - CTFontGetUnderlinePosition(font), base - size * 0.28, base - above };
                for (int k = 0; k < 3; k++) if (under >> k & 1) kw_add_line(px, ys[k] * kw_px, d.wide * kw_px, thick, color);
                kw_drop_line(d);
            }
        }
    }
}

/* The byte at `x` in such a text, drawn with the same room and the rest, in this line of it. Above it that is the start, and below it
   or behind an ellipsis the end of the whole text. `kw_is_over` says whether there are letters. */
static bool kw_found_letters;
bool kw_is_over(void) { return kw_found_letters; }
int64_t kw_byte_under(const char* p, int64_t n, int64_t line, int64_t x, int64_t w, int64_t align, int64_t most, bool has_ellipsis) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, w);
        kw_found_letters = false;
        if (line < 0) return 0;
        if ((NSUInteger)line >= kw_lines_drawn(t, most)) return kw_edit_offsets(t)[t->text.length];
        kw_drawn_line d = kw_drawn_at(t, (NSUInteger)line, (double)w / 64, align, most, has_ellipsis);
        double at = (double)x / 64 - d.left;
        kw_found_letters = at >= 0 && at < d.wide;
        CFIndex i;
        if (d.is_cut) {
            /* From right to left the ellipsis is on the left. */
            bool is_rtl = CTLineGetOffsetForStringIndex(d.all, 0, NULL) > 0;
            if (is_rtl ? at <= d.wide - d.kept : at >= d.kept) i = (CFIndex)t->text.length;
            else i = (CFIndex)kw_line_start(t, (NSUInteger)line) + CTLineGetStringIndexForPosition(d.all, CGPointMake(is_rtl ? at + kw_width_of(d.all) - d.wide : at, 0));
        } else i = CTLineGetStringIndexForPosition(d.line, CGPointMake(at, 0));
        kw_drop_line(d);
        return i == kCFNotFound ? 0 : kw_edit_offsets(t)[MIN((NSUInteger)i, t->text.length)];
    }
}

/* Calls `with` for each stretch of a line that has characters from `a` to `b`: several where it goes both ways. */
static void kw_stretches(CTLineRef line, CFIndex a, CFIndex b, void (^with)(double left, double right)) {
    NSArray* runs = (__bridge NSArray*)CTLineGetGlyphRuns(line);
    bool is_rtl = false;
    for (id r in runs) is_rtl |= (CTRunGetStatus((__bridge CTRunRef)r) & kCTRunStatusRightToLeft) != 0;
    if (!is_rtl) { with(CTLineGetOffsetForStringIndex(line, a, NULL), CTLineGetOffsetForStringIndex(line, b, NULL)); return; }
    for (id r in runs) {
        CTRunRef run = (__bridge CTRunRef)r;
        double left = INFINITY, right = -INFINITY;
        for (CFIndex i = 0; i < CTRunGetGlyphCount(run); i++) {
            CFIndex c;
            CGPoint at;
            CGSize size;
            CTRunGetStringIndices(run, CFRangeMake(i, 1), &c);
            if (c < a || c >= b) continue;
            CTRunGetPositions(run, CFRangeMake(i, 1), &at);
            CTRunGetAdvances(run, CFRangeMake(i, 1), &size);
            left = MIN(left, at.x);
            right = MAX(right, at.x + size.width);
        }
        if (right > left) with(left, right);
    }
}

/* What is selected of such a text, only behind the letters, before the text itself is drawn. */
void kw_select_text(const char* p, int64_t n, int64_t from, int64_t to, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t most, bool has_ellipsis) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, w);
        NSUInteger a = kw_edit_char(t, from), b = kw_edit_char(t, to);
        for (NSUInteger i = 0; i < kw_lines_drawn(t, most); i++) {
            NSUInteger start = kw_line_start(t, i), end = kw_line_start(t, i + 1);
            int64_t top = y + line_height * (int64_t)i;
            double room = (double)w / 64, high = (double)line_height / 64;
            if (((double)top / 64 + high) * kw_px < kw_clip.y || (double)top / 64 * kw_px > kw_clip.w || b <= start) continue;
            kw_drawn_line d = kw_drawn_at(t, i, room, align, most, has_ellipsis);
            void (^fill)(double, double) = ^(double left, double right) {
                left = MAX(left, 0);
                right = MIN(right, d.wide);
                if (right <= left) return;
                int64_t at = x + (int64_t)llround((d.left + left) * 64), wide = (int64_t)llround((right - left) * 64);
                if (kw_notes) { kw_note_box(at, top, wide, line_height); return; }
                kw_radius(0, 0, 0, 0);
                kw_fill(at, top, wide, line_height, color, 0);
            };
            if (d.is_cut) {
                /* Where `all` begins in what is drawn, and between which edges that shows it. */
                bool is_rtl = CTLineGetOffsetForStringIndex(d.all, 0, NULL) > 0;
                double by = is_rtl ? d.wide - kw_width_of(d.all) : 0, least = is_rtl ? d.wide - d.kept : 0, last = is_rtl ? d.wide : d.kept;
                __block bool is_hidden = false;
                kw_stretches(d.all, (CFIndex)(MAX(a, start) - start), (CFIndex)(b - start), ^(double left, double right) {
                    is_hidden |= left + by < least - 0.01 || right + by > last + 0.01;
                    fill(MAX(left + by, least), MIN(right + by, last));
                });
                if (is_hidden) fill(is_rtl ? 0 : d.kept, is_rtl ? least : d.wide);
            } else if (a < end) kw_stretches(d.line, (CFIndex)MAX(a, start), (CFIndex)MIN(b, end), fill);
            kw_drop_line(d);
        }
    }
}

/* What is selected in such a text, or with `is_mark` a line under it, before the text itself is drawn.
   With `goes_on` the end of the last line is in there. */
void kw_select(const char* p, int64_t n, int64_t from, int64_t to, bool goes_on, bool is_mark, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, w);
        NSUInteger a = kw_edit_char(t, from), b = kw_edit_char(t, to), count = MAX(t->lines.count, 1);
        for (NSUInteger i = 0; i < count; i++) {
            bool is_last = i + 1 == count;
            NSUInteger start = t->lines.count ? kw_line_start(t, i) : 0, end = is_last ? t->text.length : kw_line_start(t, i + 1);
            if (b < start || a > end || (!is_last && a == end) || (i && b == start && !goes_on)) continue;
            int64_t top = y + line_height * (int64_t)i;
            if (is_mark) top += line_height - 128;
            void (^fill)(double, double) = ^(double left, double right) {
                int64_t l = MAX((int64_t)llround(left * 64), 0);
                int64_t r = MIN((int64_t)llround(right * 64), w);
                if (l >= r) return;
                if (kw_notes) { kw_note_box(x + l, top, r - l, line_height); return; }
                kw_radius(0, 0, 0, 0);
                kw_fill(x + l, top, r - l, is_mark ? 64 : line_height, color, 0);
            };
            double tail = 0;
            bool rtl = false;
            if (t->lines.count) {
                CTLineRef l = (__bridge CTLineRef)t->lines[i];
                if (a < end && b > start) kw_stretches(l, (CFIndex)MAX(a, start), (CFIndex)MIN(b, end), fill);
                tail = CTLineGetOffsetForStringIndex(l, (CFIndex)end, NULL);
                rtl = CTLineGetOffsetForStringIndex(l, (CFIndex)start, NULL) > tail;
            }
            if (!rtl && !is_mark && (is_last ? goes_on : b > end || (b == end && goes_on))) fill(tail, (double)w / 64);
        }
    }
}

/* ---- Pictures and icons in memory. */
static int64_t kw_number_of(NSDictionary* d, CFStringRef key) { NSNumber* n = d[(__bridge NSString*)key]; return [n isKindOfClass:NSNumber.class] ? n.longLongValue : 0; }

static const char* sys_decode(const char* path, const void* bytes, size_t count, int64_t side, sys_picture* out) {
    @autoreleasepool {
        NSDictionary* how = @{ (__bridge NSString*)kCGImageSourceShouldCache : @NO };
        CGImageSourceRef source = path ? CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil], (__bridge CFDictionaryRef)how)
                                       : CGImageSourceCreateWithData((__bridge CFDataRef)[NSData dataWithBytesNoCopy:(void*)bytes length:count freeWhenDone:NO], (__bridge CFDictionaryRef)how);
        if (source && CGImageSourceGetCount(source)) {
            size_t at = CGImageSourceGetPrimaryImageIndex(source);
            NSDictionary* about = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, at, NULL));
            int64_t w = kw_number_of(about, kCGImagePropertyPixelWidth), h = kw_number_of(about, kCGImagePropertyPixelHeight);
            /* Only photos are turned as the camera was, which is also what `std/ui/pictures.snru` says. */
            NSString* type = (__bridge NSString*)CGImageSourceGetType(source);
            bool turns = ![@[ @"public.png", @"com.compuserve.gif", @"org.webmproject.webp", @"public.webp" ] containsObject:type ?: @""];
            int64_t way = turns ? kw_number_of(about, kCGImagePropertyOrientation) : 1;
            side = MIN(side, MAX(w, h));
            if (side > 0) {
                NSDictionary* small = @{ (__bridge NSString*)kCGImageSourceShouldCache : @NO, (__bridge NSString*)kCGImageSourceCreateThumbnailFromImageAlways : @YES,
                    (__bridge NSString*)kCGImageSourceCreateThumbnailWithTransform : @(turns), (__bridge NSString*)kCGImageSourceThumbnailMaxPixelSize : @(side) };
                CGImageRef image = side == MAX(w, h) && way <= 1 ? CGImageSourceCreateImageAtIndex(source, at, (__bridge CFDictionaryRef)how) : CGImageSourceCreateThumbnailAtIndex(source, at, (__bridge CFDictionaryRef)small);
                size_t pw = image ? CGImageGetWidth(image) : 0, ph = image ? CGImageGetHeight(image) : 0;
                if (pw && ph && pw <= 2 * MOST_PIXELS && ph <= 2 * MOST_PIXELS) out->pixels = calloc(pw * ph, 4);
                if (out->pixels) {
                    out->pw = (int)pw;
                    out->ph = (int)ph;
                    CGContextRef c = kw_context(out->pixels, out->pw, out->ph, true);
                    CGContextDrawImage(c, CGRectMake(0, 0, (CGFloat)pw, (CGFloat)ph), image);
                    CGContextRelease(c);
                }
                if (image) CGImageRelease(image);
            }
            out->w = way >= 5 ? h : w;
            out->h = way >= 5 ? w : h;
        }
        if (source) CFRelease(source);
        return NULL;
    }
}

static void sys_save_png(const char* path, const uint8_t* bgra, int w, int h) {
    size_t n = 0;
    char* all = sys_encode(bgra, w, h, -1, &n);
    if (all) [[NSData dataWithBytesNoCopy:all length:n freeWhenDone:YES] writeToFile:@(path) atomically:YES];
}

/* Draws an icon as large as `w` x `h`. In the colors of a file, `color` is that of the text; else the
   context has nothing but alpha. */
static void kw_draw_icon(CGContextRef c, const int64_t* v, double w, double h, int64_t color) {
    const int64_t* end = v + v[-1];
    double r = (double)(color >> 24 & 255) / 255, g = (double)(color >> 16 & 255) / 255, b = (double)(color >> 8 & 255) / 255, text = (double)(color & 255) / 255;
    CGContextTranslateCTM(c, 0, h);
    CGContextScaleCTM(c, w / (double)v[0], -h / (double)v[1]);
    v += 3;
    CGMutablePathRef path = CGPathCreateMutable();
#define PLACE(i) (double)v[i], (double)v[(i) + 1]
#define PAINT(p, set) do { const int64_t* q = v + (p); if (q[0]) set(c, r, g, b, text * (double)q[1] / 255); else set(c, (double)(q[1] >> 24 & 255) / 255, (double)(q[1] >> 16 & 255) / 255, (double)(q[1] >> 8 & 255) / 255, (double)(q[1] & 255) / 255); } while (0)
    while (v < end) switch (*v) {
    case 1: CGPathMoveToPoint(path, NULL, PLACE(1)); v += 3; break;
    case 2: CGPathAddLineToPoint(path, NULL, PLACE(1)); v += 3; break;
    case 3: CGPathAddCurveToPoint(path, NULL, PLACE(1), PLACE(3), PLACE(5)); v += 7; break;
    case 4: CGPathCloseSubpath(path); v++; break;
    case 5:
        PAINT(2, CGContextSetRGBFillColor);
        CGContextAddPath(c, path);
        if (v[1]) CGContextEOFillPath(c); else CGContextFillPath(c);
        v += 4;
        break;
    case 6:
        PAINT(9, CGContextSetRGBStrokeColor);
        CGContextSaveGState(c);
        CGContextAddPath(c, path);
        CGContextConcatCTM(c, CGAffineTransformMake((double)v[5] / 1000, (double)v[6] / 1000, (double)v[7] / 1000, (double)v[8] / 1000, 0, 0));
        CGContextSetLineWidth(c, (double)v[1]);
        CGContextSetLineCap(c, (CGLineCap)v[2]);
        CGContextSetLineJoin(c, (CGLineJoin)v[3]);
        CGContextSetMiterLimit(c, (double)v[4] / 1000);
        CGContextStrokePath(c);
        CGContextRestoreGState(c);
        v += 11;
        break;
    case 7: CGPathRelease(path); path = CGPathCreateMutable(); v++; break;
    case 8:
        CGContextSaveGState(c);
        CGContextSetAlpha(c, (double)v[1] / 255);
        CGContextBeginTransparencyLayer(c, NULL);
        v += 2;
        break;
    case 9: CGContextEndTransparencyLayer(c); CGContextRestoreGState(c); v++; break;
    default: v = end;
    }
#undef PLACE
#undef PAINT
    CGPathRelease(path);
}
static void sys_icon(uint8_t* pixels, int w, int h, bool has_color, const int64_t* v, int64_t color) {
    @autoreleasepool {
        CGContextRef c = kw_context(pixels, w, h, has_color);
        kw_draw_icon(c, v, w, h, color);
        CGContextRelease(c);
    }
}

#include "canvas.c"

/* ---- Files of pictures, and paths. */
static void sys_open_pictures(void) {}

static char* sys_encode(const uint8_t* bgra, int w, int h, int quality, size_t* count) {
    @autoreleasepool {
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        CGDataProviderRef from = CGDataProviderCreateWithData(NULL, bgra, (size_t)w * (size_t)h * 4, NULL);
        CGBitmapInfo how = (CGBitmapInfo)(quality < 0 ? kCGImageAlphaPremultipliedFirst : kCGImageAlphaNoneSkipFirst) | kCGBitmapByteOrder32Little;
        CGImageRef image = CGImageCreate((size_t)w, (size_t)h, 8, 32, (size_t)w * 4, space, how, from, NULL, false, kCGRenderingIntentDefault);
        NSMutableData* data = [NSMutableData new];
        CGImageDestinationRef to = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)data, (__bridge CFStringRef)(quality < 0 ? UTTypePNG : UTTypeJPEG).identifier, 1, NULL);
        char* out = NULL;
        if (image && to) {
            CGImageDestinationAddImage(to, image, (__bridge CFDictionaryRef)(quality < 0 ? @{} : @{ (__bridge NSString*)kCGImageDestinationLossyCompressionQuality : @(quality / 100.0) }));
            if (CGImageDestinationFinalize(to) && data.length && (out = malloc(data.length))) { memcpy(out, data.bytes, data.length); *count = data.length; }
        }
        if (to) CFRelease(to);
        if (image) CGImageRelease(image);
        CGDataProviderRelease(from);
        CGColorSpaceRelease(space);
        return out;
    }
}

/* The letters of the name are as on the disk. In an address, and in `fileSystemRepresentation`, an `é` can be two, and then the path is not the
   one that `read_dir` gives. */
static const char* kw_path_of(NSURL* u) {
    NSString* own = nil;
    [u getResourceValue:&own forKey:NSURLCanonicalPathKey error:nil];
    /* The Finder gives numbers of files, and wants no path of them. */
    return (own ?: (u.filePathURL ?: u).path).UTF8String;
}
