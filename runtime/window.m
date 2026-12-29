/* A window on macOS for `std::ui`: AppKit for the window and its events, Core Text for texts,
   Metal for drawing. AppKit wants the main thread, so the program has one of its own, and the
   two meet in a queue of events and at the end of a frame. Lengths are in 1/64 of a point. */
#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <fcntl.h>
#include <pthread.h>
#include <simd/simd.h>
#include <sys/stat.h>

enum { EV_NONE, EV_MOVE, EV_DOWN, EV_UP, EV_SCROLL, EV_KEY, EV_TEXT, EV_MARK, EV_SIZE, EV_LOOK, EV_CLOSE, EV_LEAVE, EV_SHOT, EV_FOCUS, EV_READ, EV_DO, EV_PICTURE, EV_BLINK = 17, EV_TICK, EV_MENU, EV_ANSWER };

typedef struct {
    int kind;
    double x, y;                        /* of the pointer, or how far to scroll, or a size */
    int64_t key, mods, clicks;
    char* text;
} kw_event;

/* ---- What the threads share. */
static pthread_mutex_t kw_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_cond_t kw_drawn = PTHREAD_COND_INITIALIZER;
static kw_event* kw_queue;
static size_t kw_count, kw_room;
static void (*kw_waits)(void);                  /* what to call for a program that waits for an event */
static bool kw_opened, kw_is_dark, kw_less_motion;
static double kw_w, kw_h, kw_scale = 2;
static int64_t kw_asked_size, kw_shown_size;    /* how often the size was new, and which of these is drawn */
static NSRect kw_caret;
static char* kw_title;
static struct { double least_w, least_h; int glass; bool has_bar; } kw_how = { 200, 120, 0, true };   /* said before the window opens */
static int64_t kw_can_do;                       /* what the Edit menu can offer: see `can` in window.kr */

/* ---- Only for the main thread. */
@class KWView;
static NSWindow* kw_window;
static KWView* kw_view;
static CAMetalLayer* kw_layer;
static id<CAMetalDrawable> kw_waiting;          /* drawn for a window that is being resized */

/* Whoever waits goes on. With the lock, which this gives back. */
static void kw_go_on(void) {
    void (*call)(void) = kw_waits;
    kw_waits = NULL;
    pthread_mutex_unlock(&kw_lock);
    if (call) call();
}

static void kw_push(kw_event e) {
    pthread_mutex_lock(&kw_lock);
    /* Of many moves in a row only the last one counts. */
    if (kw_count && e.kind == EV_MOVE && kw_queue[kw_count - 1].kind == EV_MOVE) kw_count--;
    if (kw_count && e.kind == EV_SCROLL && kw_queue[kw_count - 1].kind == EV_SCROLL) {
        e.key += kw_queue[kw_count - 1].key;
        e.mods += kw_queue[kw_count - 1].mods;
        kw_count--;
    }
    if (kw_count == kw_room) {
        kw_room = kw_room ? kw_room * 2 : 64;
        kw_queue = realloc(kw_queue, kw_room * sizeof *kw_queue);
        if (!kw_queue) abort();
    }
    kw_queue[kw_count++] = e;
    kw_go_on();
}

/* A test does not touch what the user has copied. */
static NSPasteboard* kw_board(void) {
    static NSPasteboard* own;
    if (!getenv("KRAIT_UI_PLAY")) return NSPasteboard.generalPasteboard;
    if (!own) own = [NSPasteboard pasteboardWithUniqueName];
    return own;
}

/* ---- Screen readers and others that use the window for its user. The program hands out what is
   in the window after each frame, but only while somebody asks for it: see `kw_is_read`. */
enum { IT_GROUP = 2, IT_TEXT = 4, IT_BUTTON, IT_INPUT, IT_CHECKBOX, IT_SCROLL = 10, IT_LIST, IT_IMAGE = 13, IT_AREA, IT_SELECT, IT_MENU = 17, IT_ITEM, IT_SEPARATOR };
static bool kw_is_typed_in(int64_t kind) { return kind == IT_INPUT || kind == IT_AREA; }
enum { DO_PRESS = 1, DO_FOCUS, DO_LEAVE, DO_SHOW, DO_WRITE, DO_SELECT, DO_MENU };
@interface KWItem : NSObject { @public int64_t node, ident, around, kind; bool checked, disabled, focused, has_menu; NSRect box; NSString* texts[3]; }
@end
@implementation KWItem
@end
@interface KWElement : NSAccessibilityElement { @public KWItem* item; NSMutableArray<KWElement*>* kids; __weak KWElement* around; }
@end

/* With the lock: */
static NSArray<KWItem*>* kw_items;              /* the last ones, until the main thread takes them */
static int64_t kw_items_from, kw_items_to;      /* what is selected in the input with the focus, in bytes */
static int64_t kw_frames_drawn, kw_items_frame = -1; /* how many frames there were, now and then */
static double kw_asked_at = -1e9;
static bool kw_is_asked;                        /* the program knows that it has to */
static bool kw_has_reader;                      /* VoiceOver or Switch Control is on */
/* Only for the main thread: */
static NSMutableDictionary<NSNumber*, KWElement*>* kw_elements;
static NSMutableArray<KWElement*>* kw_outer;
static KWElement* kw_focused_element;
static NSRange kw_selected;

static bool kw_is_read_locked(void) { return kw_has_reader || CACurrentMediaTime() - kw_asked_at < 60; }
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

/* Makes the elements that the others see from what was handed out last, and tells them what is new. */
static void kw_take_items(void) {
    pthread_mutex_lock(&kw_lock);
    NSArray<KWItem*>* items = kw_items;
    int64_t from = kw_items_from, to = kw_items_to;
    kw_items = nil;
    pthread_mutex_unlock(&kw_lock);
    if (!items) return;
    NSMutableDictionary<NSNumber*, KWElement*>* old = kw_elements;
    NSMutableDictionary<NSNumber*, KWElement*>* all = [NSMutableDictionary dictionaryWithCapacity:items.count];
    NSMutableArray<KWElement*>* list = [NSMutableArray arrayWithCapacity:items.count];
    NSMutableArray<KWElement*>* told = [NSMutableArray new];
    bool is_new = !old || old.count != items.count;
    kw_outer = [NSMutableArray new];
    KWElement* focused = nil;
    for (KWItem* i in items) {
        NSNumber* key = @(i->ident);
        KWElement* e = old[key];
        if (!e) { e = [KWElement new]; is_new = true; }
        else if (![e->item->texts[1] isEqualToString:i->texts[1]] || e->item->checked != i->checked || (i->kind == IT_TEXT && ![e->item->texts[0] isEqualToString:i->texts[0]])) [told addObject:e];
        e->item = i;
        e->kids = [NSMutableArray new];
        e->around = i->around < 0 ? nil : list[(NSUInteger)i->around];
        [(e->around ? e->around->kids : kw_outer) addObject:e];
        [list addObject:e];
        all[key] = e;
        if (i->focused) focused = e;
    }
    kw_elements = all;
    if (!old) { kw_focused_element = focused; }
    NSRange selected = NSMakeRange(0, 0);
    if (focused && kw_is_typed_in(focused->item->kind)) {
        NSString* s = focused->item->texts[1];
        NSUInteger a = kw_chars(s, from);
        selected = NSMakeRange(a, kw_chars(s, to) - a);
    }
    bool moved = focused == kw_focused_element && !NSEqualRanges(selected, kw_selected);
    kw_selected = selected;
    if (!old) return;
    for (NSNumber* key in old) if (!all[key]) NSAccessibilityPostNotification(old[key], NSAccessibilityUIElementDestroyedNotification);
    if (is_new) NSAccessibilityPostNotification(kw_window, NSAccessibilityLayoutChangedNotification);
    for (KWElement* e in told) NSAccessibilityPostNotification(e, NSAccessibilityValueChangedNotification);
    if (focused != kw_focused_element) {
        kw_focused_element = focused;
        NSAccessibilityPostNotification(focused ? (id)focused : (id)kw_view, NSAccessibilityFocusedUIElementChangedNotification);
    }
    if (moved && focused) NSAccessibilityPostNotification(focused, NSAccessibilitySelectedTextChangedNotification);
}

/* Somebody asks. If nobody did for a while, the program first has to say what is there now. */
static void kw_look_again(void) {
    pthread_mutex_lock(&kw_lock);
    kw_asked_at = CACurrentMediaTime();
    /* A program that is too slow is asked once, and waited for once. */
    bool is_old = kw_items_frame < kw_frames_drawn && !kw_is_asked;
    kw_is_asked |= is_old;
    pthread_mutex_unlock(&kw_lock);
    if (is_old) {
        kw_push((kw_event){ .kind = EV_READ });
        struct timespec until;
        clock_gettime(CLOCK_REALTIME, &until);
        until.tv_nsec += 200000000;
        if (until.tv_nsec >= 1000000000) { until.tv_nsec -= 1000000000; until.tv_sec++; }
        pthread_mutex_lock(&kw_lock);
        while (kw_items_frame < kw_frames_drawn) if (pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
        pthread_mutex_unlock(&kw_lock);
    }
    kw_take_items();
}

/* The program hands out one after the other. */
static NSMutableArray<KWItem*>* kw_next_items;
void kw_item_is(int64_t node, int64_t ident, int64_t around, int64_t kind, int64_t state) {
    if (!kw_next_items) kw_next_items = [NSMutableArray new];
    KWItem* i = [KWItem new];
    i->node = node; i->ident = ident; i->around = around; i->kind = kind;
    i->checked = state & 1; i->disabled = state & 2; i->focused = state & 4; i->has_menu = state & 8;
    [kw_next_items addObject:i];
}
void kw_item_place(int64_t x, int64_t y, int64_t w, int64_t h) { kw_next_items.lastObject->box = NSMakeRect((double)x / 64, (double)y / 64, (double)w / 64, (double)h / 64); }
void kw_item_text(int which, const char* p, int64_t n) { kw_next_items.lastObject->texts[which] = n ? [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @"" : @""; }
void kw_items_end(int64_t from, int64_t to) {
    @autoreleasepool {
        pthread_mutex_lock(&kw_lock);
        kw_items = kw_next_items ?: @[];
        kw_items_from = from;
        kw_items_to = to;
        kw_items_frame = kw_frames_drawn;
        kw_is_asked = false;
        pthread_cond_broadcast(&kw_drawn);
        pthread_mutex_unlock(&kw_lock);
        kw_next_items = nil;
        dispatch_async(dispatch_get_main_queue(), ^{ kw_take_items(); });
    }
}

static NSRect kw_on_screen(NSRect r) { return [kw_window convertRectToScreen:[(NSView*)kw_view convertRect:r toView:nil]]; }
/* The innermost element at a place. What a `scroll` cuts off is not there. */
static KWElement* kw_element_at(NSArray<KWElement*>* all, NSPoint p) {
    for (KWElement* e in all.reverseObjectEnumerator) {
        bool is_in = NSPointInRect(p, e->item->box);
        bool cuts = e->item->kind == IT_SCROLL || e->item->kind == IT_LIST;
        KWElement* found = is_in || !cuts ? kw_element_at(e->kids, p) : nil;
        if (found || is_in) return found ?: e;
    }
    return nil;
}

@implementation KWElement
- (void)want:(int)what { [self want:what text:nil from:0 to:0]; }
- (void)want:(int)what text:(NSString*)s from:(int64_t)a to:(int64_t)b {
    kw_push((kw_event){ .kind = EV_DO, .key = item->node, .mods = item->ident, .clicks = what, .x = (double)a / 64, .y = (double)b / 64, .text = s ? strdup(s.UTF8String ?: "") : NULL });
}
- (bool)controls { return item->kind == IT_BUTTON || item->kind == IT_CHECKBOX || item->kind == IT_SELECT || kw_is_typed_in(item->kind); }
- (BOOL)isAccessibilityElement { return YES; }
- (NSAccessibilityRole)accessibilityRole {
    switch (item->kind) {
    case IT_TEXT: return NSAccessibilityStaticTextRole;
    case IT_BUTTON: return NSAccessibilityButtonRole;
    case IT_INPUT: return NSAccessibilityTextFieldRole;
    case IT_AREA: return NSAccessibilityTextAreaRole;
    case IT_CHECKBOX: return NSAccessibilityCheckBoxRole;
    case IT_SCROLL: return NSAccessibilityScrollAreaRole;
    case IT_LIST: return NSAccessibilityListRole;
    case IT_IMAGE: return NSAccessibilityImageRole;
    case IT_SELECT: return NSAccessibilityPopUpButtonRole;
    }
    return NSAccessibilityGroupRole;
}
- (NSString*)accessibilityRoleDescription { return NSAccessibilityRoleDescription(self.accessibilityRole, nil); }
- (NSString*)accessibilityLabel { kw_look_again(); return item->kind == IT_TEXT ? nil : item->texts[0]; }
- (id)accessibilityValue {
    kw_look_again();
    return item->kind == IT_TEXT ? item->texts[0] : kw_is_typed_in(item->kind) || item->kind == IT_SELECT ? item->texts[1] : item->kind == IT_CHECKBOX ? @(item->checked ? 1 : 0) : nil;
}
- (NSString*)accessibilityPlaceholderValue { return item->texts[2].length ? item->texts[2] : nil; }
- (BOOL)isAccessibilityEnabled { return !item->disabled; }
- (BOOL)isAccessibilityFocused { kw_look_again(); return item->focused; }
- (NSRect)accessibilityFrame { kw_look_again(); return kw_on_screen(item->box); }
- (id)accessibilityParent { return around ?: NSAccessibilityUnignoredAncestor(kw_view); }
- (NSArray*)accessibilityChildren { kw_look_again(); return kids; }
- (NSArray*)accessibilityVisibleChildren {
    kw_look_again();
    return [kids filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^(KWElement* e, NSDictionary* d) { return (BOOL)NSIntersectsRect(e->item->box, self->item->box); }]];
}
- (id)accessibilityWindow { return kw_window; }
- (id)accessibilityTopLevelUIElement { return kw_window; }
- (BOOL)accessibilityPerformPress { [self want:DO_PRESS]; return YES; }
- (BOOL)accessibilityPerformShowMenu { [self want:DO_MENU]; return YES; }
- (void)setAccessibilityFocused:(BOOL)on { [self want:on ? DO_FOCUS : DO_LEAVE]; }
- (void)setAccessibilityValue:(id)v { if ([v isKindOfClass:NSString.class]) [self want:DO_WRITE text:v from:0 to:0]; }
/* Of an input. Without the focus nothing is selected there. */
- (NSInteger)accessibilityNumberOfCharacters { return (NSInteger)item->texts[1].length; }
- (NSRange)accessibilitySelectedTextRange { kw_look_again(); return item->focused ? kw_selected : NSMakeRange(0, 0); }
- (NSString*)accessibilitySelectedText { return [self accessibilityStringForRange:self.accessibilitySelectedTextRange]; }
- (void)setAccessibilitySelectedTextRange:(NSRange)r {
    NSString* s = item->texts[1];
    [self want:DO_SELECT text:nil from:kw_bytes(s, r.location) to:kw_bytes(s, r.location + r.length)];
}
- (void)setAccessibilitySelectedText:(NSString*)t {
    NSRange r = self.accessibilitySelectedTextRange;
    [self want:DO_WRITE text:[item->texts[1] stringByReplacingCharactersInRange:r withString:t ?: @""] from:0 to:0];
}
- (NSRange)accessibilityVisibleCharacterRange { return NSMakeRange(0, item->texts[1].length); }
/* A line ends where the text says so. */
- (NSInteger)accessibilityInsertionPointLineNumber { return [self accessibilityLineForIndex:(NSInteger)self.accessibilitySelectedTextRange.location]; }
- (NSInteger)accessibilityLineForIndex:(NSInteger)i {
    NSString* s = item->texts[1];
    NSInteger n = 0;
    for (NSUInteger k = 0; k < s.length && (NSInteger)k < i; k++) n += [s characterAtIndex:k] == '\n';
    return n;
}
- (NSRange)accessibilityRangeForLine:(NSInteger)i {
    NSString* s = item->texts[1];
    NSUInteger from = 0;
    for (; i > 0 && from < s.length; from++) i -= [s characterAtIndex:from] == '\n';
    if (i) return NSMakeRange(s.length, 0);
    NSUInteger to = from;
    while (to < s.length && [s characterAtIndex:to] != '\n') to++;
    return NSMakeRange(from, to - from);
}
- (NSRange)accessibilityRangeForIndex:(NSInteger)i {
    NSString* s = item->texts[1];
    return i >= 0 && (NSUInteger)i < s.length ? [s rangeOfComposedCharacterSequenceAtIndex:(NSUInteger)i] : NSMakeRange(0, 0);
}
- (NSString*)accessibilityStringForRange:(NSRange)r {
    NSString* s = item->texts[1];
    return r.location > s.length ? nil : [s substringWithRange:NSMakeRange(r.location, MIN(r.length, s.length - r.location))];
}
- (NSAttributedString*)accessibilityAttributedStringForRange:(NSRange)r { NSString* s = [self accessibilityStringForRange:r]; return s ? [[NSAttributedString alloc] initWithString:s] : nil; }
- (NSRect)accessibilityFrameForRange:(NSRange)r {
    pthread_mutex_lock(&kw_lock);
    NSRect c = kw_caret;
    pthread_mutex_unlock(&kw_lock);
    return kw_on_screen(item->focused && !r.length ? c : item->box);
}
- (BOOL)isAccessibilitySelectorAllowed:(SEL)s {
    bool is_input = kw_is_typed_in(item->kind);
    if (s == @selector(accessibilityPerformPress)) return !item->disabled && (item->kind == IT_BUTTON || item->kind == IT_CHECKBOX || item->kind == IT_SELECT);
    if (s == @selector(accessibilityPerformShowMenu)) return item->has_menu;
    if (s == @selector(setAccessibilityFocused:)) return !item->disabled && [self controls];
    if (s == @selector(setAccessibilityValue:) || s == @selector(setAccessibilitySelectedTextRange:) || s == @selector(setAccessibilitySelectedText:)) return is_input && !item->disabled;
    if (s == @selector(accessibilityValue)) return is_input || item->kind == IT_TEXT || item->kind == IT_CHECKBOX || item->kind == IT_SELECT;
    if (s == @selector(accessibilityLabel)) return item->kind != IT_TEXT;
    if (s == @selector(accessibilityEnabled) || s == @selector(isAccessibilityEnabled) || s == @selector(isAccessibilityFocused)) return [self controls];
    static NSSet<NSString*>* of_inputs;
    if (!of_inputs) of_inputs = [NSSet setWithArray:@[ @"accessibilityPlaceholderValue", @"accessibilityNumberOfCharacters", @"accessibilitySelectedTextRange", @"accessibilitySelectedText", @"accessibilityVisibleCharacterRange",
        @"accessibilityInsertionPointLineNumber", @"accessibilityLineForIndex:", @"accessibilityRangeForLine:", @"accessibilityRangeForIndex:", @"accessibilityStringForRange:", @"accessibilityAttributedStringForRange:", @"accessibilityFrameForRange:" ]];
    if ([of_inputs containsObject:NSStringFromSelector(s)]) return is_input;
    return [super isAccessibilitySelectorAllowed:s];
}
/* What has no method of its own: a screen reader has this done before it reads what is out of sight. */
- (NSArray*)accessibilityActionNames {
    NSMutableArray* all = [NSMutableArray new];
    if ([self isAccessibilitySelectorAllowed:@selector(accessibilityPerformPress)]) [all addObject:NSAccessibilityPressAction];
    if (item->has_menu) [all addObject:NSAccessibilityShowMenuAction];
    [all addObject:@"AXScrollToVisible"];
    return all;
}
- (NSString*)accessibilityActionDescription:(NSString*)a { return NSAccessibilityActionDescription(a); }
- (void)accessibilityPerformAction:(NSString*)a {
    if ([a isEqualToString:NSAccessibilityPressAction]) [self want:DO_PRESS];
    if ([a isEqualToString:NSAccessibilityShowMenuAction]) [self want:DO_MENU];
    if ([a isEqualToString:@"AXScrollToVisible"]) [self want:DO_SHOW];
}
@end

/* ---- The view. */
static NSEvent* kw_last_down;
@interface KWView : NSView <NSTextInputClient, NSMenuItemValidation, CALayerDelegate>
@end

@implementation KWView {
    NSString* marked;
    NSTrackingArea* area;
}
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent*)e { return YES; }
- (BOOL)wantsUpdateLayer { return YES; }
- (BOOL)isOpaque { return !kw_how.glass; }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (BOOL)isAccessibilityElement { return NO; }
- (NSArray*)accessibilityChildren { kw_look_again(); return kw_outer; }
- (id)accessibilityFocusedUIElement { kw_look_again(); return kw_focused_element ?: (id)self; }
- (id)accessibilityHitTest:(NSPoint)p {
    kw_look_again();
    NSPoint q = [self convertPoint:[self.window convertPointFromScreen:p] fromView:nil];
    return kw_element_at(kw_outer, q) ?: NSAccessibilityUnignoredAncestor(self);
}
- (CALayer*)makeBackingLayer { return kw_layer; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (area) [self removeTrackingArea:area];
    area = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveInKeyWindow | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:area];
}
- (void)tell:(int)kind with:(NSEvent*)e {
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    kw_push((kw_event){ .kind = kind, .x = p.x, .y = p.y, .mods = [self mods:e], .clicks = kind == EV_DOWN ? e.clickCount : 0 });
}
- (int64_t)mods:(NSEvent*)e {
    NSEventModifierFlags f = e.modifierFlags;
    return (f & NSEventModifierFlagShift ? 1 : 0) | (f & NSEventModifierFlagControl ? 2 : 0) | (f & NSEventModifierFlagOption ? 4 : 0) | (f & NSEventModifierFlagCommand ? 8 : 0);
}
- (void)mouseMoved:(NSEvent*)e { [self tell:EV_MOVE with:e]; }
- (void)mouseDragged:(NSEvent*)e { [self tell:EV_MOVE with:e]; }
- (void)mouseEntered:(NSEvent*)e { [self tell:EV_MOVE with:e]; }
- (void)mouseExited:(NSEvent*)e { [self tell:EV_LEAVE with:e]; }
- (void)mouseDown:(NSEvent*)e { kw_last_down = e; [self tell:EV_DOWN with:e]; }
- (void)mouseUp:(NSEvent*)e { [self tell:EV_UP with:e]; }
/* The program knows what menu is there. With Control and the left button it is the same. */
- (void)rightMouseDown:(NSEvent*)e {
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    kw_push((kw_event){ .kind = EV_DOWN, .x = p.x, .y = p.y, .key = 1 });
}
- (void)scrollWheel:(NSEvent*)e {
    double by = e.hasPreciseScrollingDeltas ? 1 : 24;
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    kw_push((kw_event){ .kind = EV_SCROLL, .x = p.x, .y = p.y, .key = (int64_t)llround(-e.scrollingDeltaX * by * 64), .mods = (int64_t)llround(-e.scrollingDeltaY * by * 64) });
}
/* Which `KeyCode` of `std::ui` it is, from 1 on in their order, or 0. */
- (int64_t)code:(NSEvent*)e {
    NSString* s = e.charactersIgnoringModifiers;
    if (!s.length) return 0;
    unichar c = [s characterAtIndex:0];
    switch (c) {
    case NSCarriageReturnCharacter: case NSEnterCharacter: return 1;
    case 27: return 2;
    case NSTabCharacter: case NSBackTabCharacter: return 3;
    case NSDeleteCharacter: case NSBackspaceCharacter: return 4;
    case NSDeleteFunctionKey: return 5;
    case NSUpArrowFunctionKey: return 6;
    case NSDownArrowFunctionKey: return 7;
    case NSLeftArrowFunctionKey: return 8;
    case NSRightArrowFunctionKey: return 9;
    case NSHomeFunctionKey: return 10;
    case NSEndFunctionKey: return 11;
    case NSPageUpFunctionKey: return 12;
    case NSPageDownFunctionKey: return 13;
    }
    return c >= NSF1FunctionKey && c <= NSF35FunctionKey ? 100 + c - NSF1FunctionKey + 1 : 0;
}
/* Whether the text that has the focus needs this key itself, so that no shortcut gets it: `is_for_text`
   in std/ui/menu.kr. */
- (bool)isForText:(NSEvent*)e {
    pthread_mutex_lock(&kw_lock);
    bool is_typing = kw_can_do & 8;
    pthread_mutex_unlock(&kw_lock);
    if (!is_typing) return false;
    int64_t code = [self code:e], mods = [self mods:e];
    if (code) return code < 100 && code != 2;
    if (!(mods & (2 | 8))) return true;
    NSString* s = e.charactersIgnoringModifiers.lowercaseString;
    NSString* keys = mods == 8 ? @"acvxz" : mods == 9 ? @"z" : (mods & ~1) == 2 ? @"abdefhknp" : @"";
    return s.length && [keys containsString:s];
}
- (void)keyDown:(NSEvent*)e {
    int64_t code = [self code:e], mods = [self mods:e];
    /* A shortcut without Command does not come by itself. */
    if (!marked.length && !(mods & 8) && ![self isForText:e] && [NSApp.mainMenu performKeyEquivalent:e]) return;
    /* While an input method is at work, it gets everything. */
    if (marked.length || (!code && !(mods & (2 | 8)))) { [self interpretKeyEvents:@[ e ]]; return; }
    kw_push((kw_event){ .kind = EV_KEY, .key = code, .mods = mods, .text = strdup(code ? "" : e.charactersIgnoringModifiers.UTF8String ?: "") });
}
/* With Command keys come here first. The menu has had its chance when this says no. */
- (BOOL)performKeyEquivalent:(NSEvent*)e {
    if (e.type != NSEventTypeKeyDown || !([self mods:e] & 8)) return NO;
    if (![self isForText:e] && [NSApp.mainMenu performKeyEquivalent:e]) return YES;
    [self keyDown:e];
    return YES;
}
- (void)insertText:(id)s replacementRange:(NSRange)r {
    NSString* text = [s isKindOfClass:NSAttributedString.class] ? [s string] : s;
    marked = nil;
    kw_push((kw_event){ .kind = EV_TEXT, .text = strdup(text.UTF8String ?: "") });
}
- (void)setMarkedText:(id)s selectedRange:(NSRange)sel replacementRange:(NSRange)r {
    marked = [s isKindOfClass:NSAttributedString.class] ? [s string] : s;
    kw_push((kw_event){ .kind = EV_MARK, .text = strdup(marked.UTF8String ?: "") });
}
/* What the Edit menu does is the key that does the same. */
- (void)press:(const char*)key with:(int64_t)mods { kw_push((kw_event){ .kind = EV_KEY, .mods = mods, .text = strdup(key) }); }
- (void)undo:(id)s { [self press:"z" with:8]; }
- (void)redo:(id)s { [self press:"z" with:9]; }
- (void)cut:(id)s { [self press:"x" with:8]; }
- (void)copy:(id)s { [self press:"c" with:8]; }
- (void)paste:(id)s { [self press:"v" with:8]; }
- (void)selectAll:(id)s { [self press:"a" with:8]; }
- (BOOL)validateMenuItem:(NSMenuItem*)i {
    pthread_mutex_lock(&kw_lock);
    int64_t can = kw_can_do;
    pthread_mutex_unlock(&kw_lock);
    SEL a = i.action;
    if (a == @selector(undo:)) return can & 1;
    if (a == @selector(redo:)) return can & 2;
    if (a == @selector(cut:) || a == @selector(copy:)) return can & 4;
    if (a == @selector(paste:)) return can & 8 && [kw_board() availableTypeFromArray:@[ NSPasteboardTypeString ]];
    if (a == @selector(selectAll:)) return can & 8;
    return YES;
}
- (void)unmarkText { if (marked.length) [self insertText:marked replacementRange:NSMakeRange(NSNotFound, 0)]; }
- (void)doCommandBySelector:(SEL)s {}
- (BOOL)hasMarkedText { return marked.length > 0; }
- (NSRange)markedRange { return marked.length ? NSMakeRange(0, marked.length) : NSMakeRange(NSNotFound, 0); }
- (NSRange)selectedRange { return NSMakeRange(marked.length, 0); }
- (NSArray<NSAttributedStringKey>*)validAttributesForMarkedText { return @[]; }
- (NSAttributedString*)attributedSubstringForProposedRange:(NSRange)r actualRange:(NSRangePointer)a { return nil; }
- (NSUInteger)characterIndexForPoint:(NSPoint)p { return NSNotFound; }
- (NSRect)firstRectForCharacterRange:(NSRange)r actualRange:(NSRangePointer)a {
    pthread_mutex_lock(&kw_lock);
    NSRect c = kw_caret;
    pthread_mutex_unlock(&kw_lock);
    return [self.window convertRectToScreen:[self convertRect:c toView:nil]];
}
- (void)viewDidChangeEffectiveAppearance { [self look]; }
- (void)look {
    pthread_mutex_lock(&kw_lock);
    kw_is_dark = [[self.effectiveAppearance bestMatchFromAppearancesWithNames:@[ NSAppearanceNameAqua, NSAppearanceNameDarkAqua ]] isEqualToString:NSAppearanceNameDarkAqua];
    kw_less_motion = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    pthread_mutex_unlock(&kw_lock);
    kw_push((kw_event){ .kind = EV_LOOK });
}
- (void)viewDidChangeBackingProperties { [self measure]; }
- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    [self measure];
}
/* The window gets its new size together with what is drawn for it: this waits for the program,
   but not for long. */
- (void)measure {
    double scale = self.window ? self.window.backingScaleFactor : kw_scale;
    NSSize s = self.bounds.size;
    if (s.width < 1 || s.height < 1) return;
    pthread_mutex_lock(&kw_lock);
    if (s.width == kw_w && s.height == kw_h && scale == kw_scale) { pthread_mutex_unlock(&kw_lock); return; }
    kw_w = s.width; kw_h = s.height; kw_scale = scale;
    int64_t mine = ++kw_asked_size;
    bool is_open = kw_opened;
    pthread_mutex_unlock(&kw_lock);
    kw_layer.contentsScale = scale;
    kw_layer.drawableSize = CGSizeMake(round(s.width * scale), round(s.height * scale));
    kw_push((kw_event){ .kind = EV_SIZE });
    if (!is_open) return;
    struct timespec until;
    clock_gettime(CLOCK_REALTIME, &until);
    until.tv_nsec += 200000000;
    if (until.tv_nsec >= 1000000000) { until.tv_nsec -= 1000000000; until.tv_sec++; }
    pthread_mutex_lock(&kw_lock);
    while (kw_shown_size < mine) if (pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
    id<CAMetalDrawable> d = kw_waiting;
    kw_waiting = nil;
    pthread_mutex_unlock(&kw_lock);
    [d present];
}
@end

/* A line of a menu, as the program has it. */
@interface KWEntry : NSObject { @public int64_t node, ident, around, kind, key, held; bool checked, disabled; NSString* title; }
@end
@implementation KWEntry
@end

@interface KWDelegate : NSObject <NSApplicationDelegate, NSWindowDelegate, NSMenuItemValidation>
@end
@implementation KWDelegate
- (void)chose:(NSMenuItem*)i { KWEntry* e = i.representedObject; kw_push((kw_event){ .kind = EV_MENU, .key = e->node, .mods = e->ident }); }
- (BOOL)validateMenuItem:(NSMenuItem*)i { KWEntry* e = i.representedObject; return !e || !e->disabled; }
- (BOOL)windowShouldClose:(NSWindow*)w { kw_push((kw_event){ .kind = EV_CLOSE }); return NO; }
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication*)a { kw_push((kw_event){ .kind = EV_CLOSE }); return NSTerminateCancel; }
- (void)windowDidBecomeKey:(NSNotification*)n { kw_push((kw_event){ .kind = EV_FOCUS, .key = 1 }); }
- (void)windowDidResignKey:(NSNotification*)n { kw_push((kw_event){ .kind = EV_FOCUS }); }
- (void)observeValueForKeyPath:(NSString*)path ofObject:(id)o change:(NSDictionary*)c context:(void*)x {
    NSWorkspace* s = NSWorkspace.sharedWorkspace;
    bool is_on = s.voiceOverEnabled || s.switchControlEnabled;
    pthread_mutex_lock(&kw_lock);
    kw_has_reader = is_on;
    pthread_mutex_unlock(&kw_lock);
    if (is_on) kw_push((kw_event){ .kind = EV_READ });
}
@end

static KWDelegate* kw_delegate;

/* The key of `KeyCode` with this number, or a sign from 1000 on, as a menu has it. */
static NSString* kw_key_of(int64_t key) {
    static const unichar keys[] = { 0, NSCarriageReturnCharacter, 27, NSTabCharacter, NSBackspaceCharacter, NSDeleteFunctionKey, NSUpArrowFunctionKey, NSDownArrowFunctionKey, NSLeftArrowFunctionKey, NSRightArrowFunctionKey,
        NSHomeFunctionKey, NSEndFunctionKey, NSPageUpFunctionKey, NSPageDownFunctionKey };
    if (key >= 1000) { UTF32Char c = CFSwapInt32HostToLittle((uint32_t)(key - 1000)); return [[NSString alloc] initWithBytes:&c length:4 encoding:NSUTF32LittleEndianStringEncoding] ?: @""; }
    unichar c = key > 100 ? (unichar)(NSF1FunctionKey + key - 101) : key > 0 && key < 14 ? keys[key] : 0;
    return c ? [NSString stringWithCharacters:&c length:1] : @"";
}
static NSMenu* kw_menu_named(NSMenu* bar, NSString* title) {
    for (NSMenuItem* i in bar.itemArray) if ([i.submenu.title isEqualToString:title]) return i.submenu;
    return nil;
}
/* Adds what is in `around` to `to`. The outermost go into `bar`, if there is one: to a menu of the system with their name,
   first for File, last for Help, and else in front of Window. Returns the item for `wanted`. */
static NSMenuItem* kw_add_entries(NSArray<KWEntry*>* all, int64_t around, NSMenu* to, NSMenu* bar, int64_t wanted) {
    NSMenuItem* found = nil;
    for (NSUInteger k = 0; k < all.count; k++) {
        KWEntry* e = all[k];
        if (e->around != around) continue;
        if (e->kind == IT_SEPARATOR) { [to addItem:NSMenuItem.separatorItem]; continue; }
        NSMenuItem* i = nil;
        if (e->kind == IT_MENU) {
            NSMenu* inner = bar ? kw_menu_named(bar, e->title) : nil;
            if (inner) [inner addItem:NSMenuItem.separatorItem];
            else {
                inner = [[NSMenu alloc] initWithTitle:e->title];
                i = [[NSMenuItem alloc] initWithTitle:e->title action:nil keyEquivalent:@""];
                i.submenu = inner;
                i.representedObject = e;
                if (!bar) [to addItem:i];
                else if ([e->title isEqualToString:@"File"]) [bar insertItem:i atIndex:1];
                else if ([e->title isEqualToString:@"Help"]) { [bar addItem:i]; NSApp.helpMenu = inner; }
                else [bar insertItem:i atIndex:[bar indexOfItemWithSubmenu:kw_menu_named(bar, @"Window")]];
            }
            NSMenuItem* one = kw_add_entries(all, (int64_t)k, inner, nil, wanted);
            if (one) found = one;
        } else {
            i = [[NSMenuItem alloc] initWithTitle:e->title action:@selector(chose:) keyEquivalent:kw_key_of(e->key)];
            i.keyEquivalentModifierMask = (e->held & 1 ? NSEventModifierFlagShift : 0) | (e->held & 2 ? NSEventModifierFlagControl : 0) | (e->held & 4 ? NSEventModifierFlagOption : 0) | (e->held & 8 ? NSEventModifierFlagCommand : 0);
            i.target = kw_delegate;
            i.representedObject = e;
            i.state = e->checked ? NSControlStateValueOn : NSControlStateValueOff;
            [to addItem:i];
            if ((int64_t)k == wanted) found = i;
        }
    }
    return found;
}

static void kw_menu(NSString* name, NSArray<KWEntry*>* more) {
    NSMenu* bar = [NSMenu new];
    NSMenuItem* first = [bar addItemWithTitle:@"" action:nil keyEquivalent:@""];
    NSMenu* app = [NSMenu new];
    [app addItemWithTitle:[@"About " stringByAppendingString:name] action:@selector(orderFrontStandardAboutPanel:) keyEquivalent:@""];
    [app addItem:NSMenuItem.separatorItem];
    [app addItemWithTitle:[@"Hide " stringByAppendingString:name] action:@selector(hide:) keyEquivalent:@"h"];
    [app addItemWithTitle:@"Hide Others" action:@selector(hideOtherApplications:) keyEquivalent:@"h"].keyEquivalentModifierMask = NSEventModifierFlagOption | NSEventModifierFlagCommand;
    [app addItemWithTitle:@"Show All" action:@selector(unhideAllApplications:) keyEquivalent:@""];
    [app addItem:NSMenuItem.separatorItem];
    [app addItemWithTitle:[@"Quit " stringByAppendingString:name] action:@selector(terminate:) keyEquivalent:@"q"];
    first.submenu = app;
    NSMenu* edit = [[NSMenu alloc] initWithTitle:@"Edit"];
    [edit addItemWithTitle:@"Undo" action:@selector(undo:) keyEquivalent:@"z"];
    [edit addItemWithTitle:@"Redo" action:@selector(redo:) keyEquivalent:@"Z"];
    [edit addItem:NSMenuItem.separatorItem];
    [edit addItemWithTitle:@"Cut" action:@selector(cut:) keyEquivalent:@"x"];
    [edit addItemWithTitle:@"Copy" action:@selector(copy:) keyEquivalent:@"c"];
    [edit addItemWithTitle:@"Paste" action:@selector(paste:) keyEquivalent:@"v"];
    [edit addItemWithTitle:@"Select All" action:@selector(selectAll:) keyEquivalent:@"a"];
    [bar addItemWithTitle:@"" action:nil keyEquivalent:@""].submenu = edit;
    NSMenuItem* second = [bar addItemWithTitle:@"" action:nil keyEquivalent:@""];
    NSMenu* window = [[NSMenu alloc] initWithTitle:@"Window"];
    [window addItemWithTitle:@"Close" action:@selector(performClose:) keyEquivalent:@"w"];
    [window addItemWithTitle:@"Minimize" action:@selector(performMiniaturize:) keyEquivalent:@"m"];
    NSMenuItem* full = [window addItemWithTitle:@"Enter Full Screen" action:@selector(toggleFullScreen:) keyEquivalent:@"f"];
    full.keyEquivalentModifierMask = NSEventModifierFlagControl | NSEventModifierFlagCommand;
    second.submenu = window;
    kw_add_entries(more, -1, nil, bar, -1);
    NSApp.mainMenu = bar;
    NSApp.windowsMenu = window;
}

/* Only for the program: the lines of the next menu. */
static NSMutableArray<KWEntry*>* kw_next_entries;
void kw_entry(int64_t node, int64_t ident, int64_t around, int64_t kind, int64_t state, int64_t key, int64_t held, const char* p, int64_t n) {
    @autoreleasepool {
        if (!kw_next_entries) kw_next_entries = [NSMutableArray new];
        KWEntry* e = [KWEntry new];
        e->node = node; e->ident = ident; e->around = around; e->kind = kind; e->key = key; e->held = held;
        e->checked = state & 1; e->disabled = state & 2;
        e->title = [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @"";
        [kw_next_entries addObject:e];
    }
}
static NSArray<KWEntry*>* kw_take_entries(void) { NSArray* all = kw_next_entries ?: @[]; kw_next_entries = nil; return all; }

/* Only for the main thread: menus for the bar that wait until the user has closed the one that is open. */
static NSArray<KWEntry*>* kw_new_bar;
static void kw_take_bar(void) {
    if (!kw_new_bar) return;
    if ([NSRunLoop.currentRunLoop.currentMode isEqualToString:NSEventTrackingRunLoopMode]) {
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 10), dispatch_get_main_queue(), ^{ kw_take_bar(); });
        return;
    }
    NSArray<KWEntry*>* all = kw_new_bar;
    kw_new_bar = nil;
    kw_menu(@(kw_title), all);
}
void kw_bar(void) {
    @autoreleasepool {
        NSArray<KWEntry*>* all = kw_take_entries();
        dispatch_async(dispatch_get_main_queue(), ^{ kw_new_bar = all; kw_take_bar(); });
    }
}

static NSArray<KWEntry*>* kw_open_menu;         /* where nothing is shown */
static void kw_say_entries(NSArray<KWEntry*>* all) {
    for (KWEntry* e in all) {
        for (int64_t a = e->around; a >= -1; a = a < 0 ? -2 : all[(NSUInteger)a]->around) printf("  ");
        if (e->kind == IT_SEPARATOR) printf("---\n");
        else printf("%s%s%s\n", e->title.UTF8String, e->checked ? " (checked)" : "", e->disabled ? " (disabled)" : "");
    }
}
/* Opens a menu with these lines at `x` and `y`. Of a dropdown that is the text that shows the line `checked`, in letters of
   `size`, and the middle of its height. */
void kw_pop(int64_t checked, int64_t x, int64_t y, int64_t w, int64_t size, bool is_select) {
    @autoreleasepool {
        NSArray<KWEntry*>* all = kw_take_entries();
        /* Not on the queue of the main thread, which would do nothing else until the menu is closed. */
        CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopDefaultMode, ^{
            if (getenv("KRAIT_UI_PLAY")) { printf("opens\n"); kw_say_entries(all); kw_open_menu = all; return; }
            NSMenu* m = [NSMenu new];
            NSPoint at = NSMakePoint((double)x / 64, (double)y / 64);
            NSMenuItem* over = kw_add_entries(all, -1, m, nil, checked);
            if (is_select) {
                m.font = [NSFont menuFontOfSize:MIN(MAX((double)size / 64, 11), 24)];
                m.minimumWidth = (double)w / 64;
                /* The title of an item is this far inside, as measured on macOS 27, and an item higher than its letters. */
                at.x -= 18 + 0.875 * m.font.pointSize;
                at.y -= over ? ceil(m.font.ascender - m.font.descender + m.font.leading + 6) / 2 : 0;
            }
            [m popUpMenuPositioningItem:over ?: (is_select ? m.itemArray.firstObject : nil) atLocation:at inView:kw_view];
            NSPoint p = [kw_view convertPoint:kw_window.mouseLocationOutsideOfEventStream fromView:nil];
            kw_push((kw_event){ .kind = NSPointInRect(p, kw_view.bounds) ? EV_MOVE : EV_LEAVE, .x = p.x, .y = p.y });
        });
        CFRunLoopWakeUp(CFRunLoopGetMain());
    }
}
/* The first item with this title, also in the menus in there. */
static NSMenuItem* kw_item_titled(NSMenu* m, NSString* title) {
    for (NSMenuItem* i in m.itemArray) {
        if (!i.submenu && [i.title isEqualToString:title]) return i;
        NSMenuItem* found = i.submenu ? kw_item_titled(i.submenu, title) : nil;
        if (found) return found;
    }
    return nil;
}
static void kw_say_bar(NSMenu* m, int depth) {
    for (NSMenuItem* i in m.itemArray) {
        if (i == NSApp.mainMenu.itemArray.firstObject) continue;
        if (!depth) { printf("%s\n", i.submenu.title.UTF8String); kw_say_bar(i.submenu, 1); continue; }
        /* The rest is of the system, and not the same everywhere. */
        if (![i.representedObject isKindOfClass:KWEntry.class]) continue;
        printf("%*s%s%s%s", depth * 2, "", i.title.UTF8String, i.state ? " (checked)" : "", i.action && ![kw_delegate validateMenuItem:i] ? " (disabled)" : "");
        if (i.keyEquivalent.length) printf(" %lx+%x", (unsigned long)i.keyEquivalentModifierMask >> 17, [i.keyEquivalent characterAtIndex:0]);
        printf("\n");
        if (i.submenu) kw_say_bar(i.submenu, depth + 1);
    }
}

/* What another program finds in this one, in the words of the system: for tests. */
static id kw_read(AXUIElementRef e, NSString* what) {
    CFTypeRef v = NULL;
    AXUIElementCopyAttributeValue(e, (__bridge CFStringRef)what, &v);
    return CFBridgingRelease(v);
}
static void kw_read_out(AXUIElementRef e, int depth, NSMutableString* out) {
    NSString* role = kw_read(e, @"AXRole");
    NSUInteger start = out.length;
    if (depth) {
        [out appendFormat:@"%*s%@", depth * 2 - 2, "", role];
        for (NSString* what in @[ @"AXDescription", @"AXValue", @"AXPlaceholderValue", @"AXSelectedTextRange" ]) {
            id v = kw_read(e, what);
            CFRange r;
            if (!v || [v isEqual:@""]) continue;
            if (CFGetTypeID((__bridge CFTypeRef)v) == AXValueGetTypeID()) { AXValueGetValue((__bridge AXValueRef)v, kAXValueTypeCFRange, &r); v = [NSString stringWithFormat:@"%ld+%ld", r.location, r.length]; }
            [out appendFormat:@" %@=%@", [what substringFromIndex:2], v];
        }
        if ([kw_read(e, @"AXEnabled") isEqual:@NO]) [out appendString:@" disabled"];
        if ([kw_read(e, @"AXFocused") isEqual:@YES]) [out appendString:@" focused"];
        CFArrayRef actions = NULL;
        AXUIElementCopyActionNames(e, &actions);
        for (NSString* a in (__bridge NSArray*)actions) if (![a isEqualToString:@"AXScrollToVisible"]) [out appendFormat:@" %@", a];
        if (actions) CFRelease(actions);
        CGPoint p = { 0 };
        CGSize s = { 0 };
        id at = kw_read(e, @"AXPosition"), size = kw_read(e, @"AXSize");
        if (at) AXValueGetValue((__bridge AXValueRef)at, kAXValueTypeCGPoint, &p);
        if (size) AXValueGetValue((__bridge AXValueRef)size, kAXValueTypeCGSize, &s);
        __block NSRect v;
        dispatch_sync(dispatch_get_main_queue(), ^{ v = [kw_window convertRectToScreen:[(NSView*)kw_view convertRect:((NSView*)kw_view).bounds toView:nil]]; v.origin.y = NSMaxY(NSScreen.screens[0].frame) - NSMaxY(v); });
        /* That is the title of the window. */
        if (p.y < v.origin.y && depth == 1) { [out setString:[out substringToIndex:start]]; return; }
        [out appendFormat:@" at %g %g %g %g\n", p.x - v.origin.x, p.y - v.origin.y, s.width, s.height];
    }
    for (id c in kw_read(e, @"AXChildren")) if (depth || !kw_read((__bridge AXUIElementRef)c, @"AXSubrole")) kw_read_out((__bridge AXUIElementRef)c, depth + 1, out);
}
/* The first element with this name, or this text. */
static id kw_read_find(AXUIElementRef e, NSString* name) {
    for (id c in kw_read(e, @"AXChildren")) {
        AXUIElementRef x = (__bridge AXUIElementRef)c;
        if ([kw_read(x, @"AXDescription") isEqual:name] || ([kw_read(x, @"AXRole") isEqual:@"AXStaticText"] && [kw_read(x, @"AXValue") isEqual:name])) return c;
        id found = kw_read_find(x, name);
        if (found) return found;
    }
    return nil;
}
static void kw_play_told(AXObserverRef o, AXUIElementRef e, CFStringRef what, void* of) {
    id name = kw_read(e, @"AXDescription");
    printf("told %s %s\n", ((__bridge NSString*)what).UTF8String, [(name ?: kw_read(e, @"AXTitle") ?: kw_read(e, @"AXValue") ?: @"") description].UTF8String);
}
/* `read`, `read at 20 30`, `read watch` for what is told from then on, or `read press Add`, `read focus Name`, `read show Row`, `read write Name=text`, `read select Name=1+2`. */
static void kw_play_reader(NSArray<NSString*>* w, void (^then)(void)) {
    dispatch_async(dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), ^{
        id app = CFBridgingRelease(AXUIElementCreateApplication(getpid()));
        id window = [kw_read((__bridge AXUIElementRef)app, @"AXWindows") firstObject];
        AXUIElementRef root = (__bridge AXUIElementRef)window;
        AXError e = window ? kAXErrorSuccess : kAXErrorCannotComplete;
        /* The system tells of no window while another Space is in front, as that of a program in full screen. */
        __block bool is_here;
        dispatch_sync(dispatch_get_main_queue(), ^{ is_here = kw_window.onActiveSpace; });
        if (!is_here) printf("read: another Space is in front\n");
        if (w.count < 2) {
            NSMutableString* out = [NSMutableString new];
            if (root) kw_read_out(root, 0, out);
            printf("%s", out.UTF8String);
        } else if ([w[1] isEqualToString:@"watch"]) {
            AXObserverRef o = NULL;
            e = AXObserverCreate(getpid(), kw_play_told, &o);
            for (NSString* what in @[ @"AXFocusedUIElementChanged", @"AXValueChanged", @"AXSelectedTextChanged", @"AXLayoutChanged" ]) if (!e) e = AXObserverAddNotification(o, (__bridge AXUIElementRef)app, (__bridge CFStringRef)what, NULL);
            static CFRunLoopRef loop;
            dispatch_semaphore_t begun = dispatch_semaphore_create(0);
            /* A thread of its own, since it asks the main one. */
            [NSThread detachNewThreadWithBlock:^{ loop = CFRunLoopGetCurrent(); CFRunLoopAddSource(loop, AXObserverGetRunLoopSource(o), kCFRunLoopDefaultMode); dispatch_semaphore_signal(begun); CFRunLoopRun(); }];
            dispatch_semaphore_wait(begun, DISPATCH_TIME_FOREVER);
        } else if (root && [w[1] isEqualToString:@"at"]) {
            __block NSRect r;
            dispatch_sync(dispatch_get_main_queue(), ^{ r = kw_on_screen(NSMakeRect(w[2].doubleValue, w[3].doubleValue, 0, 0)); r.origin.y = NSMaxY(NSScreen.screens[0].frame) - r.origin.y; });
            AXUIElementRef x = NULL;
            e = AXUIElementCopyElementAtPosition((__bridge AXUIElementRef)app, (float)r.origin.x, (float)r.origin.y, &x);
            if (x) printf("at %s\n", [(kw_read(x, @"AXDescription") ?: kw_read(x, @"AXValue") ?: kw_read(x, @"AXRole")) description].UTF8String);
            if (x) CFRelease(x);
        } else if (root) {
            NSArray<NSString*>* rest = [[[w subarrayWithRange:NSMakeRange(2, w.count - 2)] componentsJoinedByString:@" "] componentsSeparatedByString:@"="];
            id found = kw_read_find(root, rest[0]);
            AXUIElementRef x = (__bridge AXUIElementRef)found;
            if (!x) e = kAXErrorNoValue;
            else if ([w[1] isEqualToString:@"press"]) e = AXUIElementPerformAction(x, kAXPressAction);
            else if ([w[1] isEqualToString:@"show"]) e = AXUIElementPerformAction(x, CFSTR("AXScrollToVisible"));
            else if ([w[1] isEqualToString:@"focus"]) e = AXUIElementSetAttributeValue(x, kAXFocusedAttribute, kCFBooleanTrue);
            else if ([w[1] isEqualToString:@"write"]) e = AXUIElementSetAttributeValue(x, kAXValueAttribute, (__bridge CFTypeRef)rest[1]);
            else if ([w[1] isEqualToString:@"select"]) {
                CFRange r = { [rest[1] integerValue], [[rest[1] componentsSeparatedByString:@"+"][1] integerValue] };
                AXValueRef v = AXValueCreate(kAXValueTypeCFRange, &r);
                e = AXUIElementSetAttributeValue(x, kAXSelectedTextRangeAttribute, v);
                CFRelease(v);
            }
        }
        if (e) printf("read %s: error %d\n", w.count > 1 ? w[1].UTF8String : "", (int)e);
        dispatch_async(dispatch_get_main_queue(), then);
    });
}

static bool kw_can_blink = true;
static double kw_stopped_at, kw_clock(void);
static int64_t kw_open_question = -1;           /* where nothing is shown */
static void kw_answer(int64_t number, bool is_yes, NSString* text);
static bool kw_is_settled(void);
/* Events for tests, as if a user had made them: `click 20 40;type tea;key 1;wait 100;shot a.png;quit`.
   `type` alone is a space, and `settle` waits until all pictures are there. */
static void kw_play(NSArray<NSString*>* steps, NSUInteger i) {
    if (i >= steps.count) return;
    NSArray<NSString*>* w = [[steps[i] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet] componentsSeparatedByString:@" "];
    NSString* what = w[0];
    double wait = 0.03;
    NSPoint p = w.count > 2 ? [kw_view convertPoint:NSMakePoint(w[1].doubleValue, w[2].doubleValue) toView:nil] : NSZeroPoint;
    NSEvent* (^mouse)(NSEventType) = ^(NSEventType t) {
        return [NSEvent mouseEventWithType:t location:p modifierFlags:w.count > 3 && t != NSEventTypeMouseMoved ? NSEventModifierFlagShift : 0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:kw_window.windowNumber context:nil eventNumber:0 clickCount:1 pressure:1];
    };
    if ([what isEqualToString:@"click"]) {
        [kw_view mouseMoved:mouse(NSEventTypeMouseMoved)];
        [kw_window sendEvent:mouse(NSEventTypeLeftMouseDown)];
        [kw_window sendEvent:mouse(NSEventTypeLeftMouseUp)];
    } else if ([what isEqualToString:@"down"]) { [kw_window sendEvent:mouse(NSEventTypeLeftMouseDown)];
    } else if ([what isEqualToString:@"drag"]) { [kw_view mouseDragged:mouse(NSEventTypeLeftMouseDragged)];
    } else if ([what isEqualToString:@"up"]) { [kw_window sendEvent:mouse(NSEventTypeLeftMouseUp)];
    } else if ([what isEqualToString:@"move"]) { [kw_view mouseMoved:mouse(NSEventTypeMouseMoved)];
    } else if ([what isEqualToString:@"scroll"]) { kw_push((kw_event){ .kind = EV_SCROLL, .x = w[1].doubleValue, .y = w[2].doubleValue, .key = w.count > 4 ? (int64_t)(w[4].doubleValue * 64) : 0, .mods = (int64_t)(w[3].doubleValue * 64) });
    } else if ([what isEqualToString:@"glide"]) {
        /* `glide x y by times`, 120 in a second. */
        int64_t left = w[4].longLongValue;
        kw_push((kw_event){ .kind = EV_SCROLL, .x = w[1].doubleValue, .y = w[2].doubleValue, .mods = (int64_t)(w[3].doubleValue * 64) });
        if (left > 1) {
            NSMutableArray* more = [steps mutableCopy];
            more[i] = [NSString stringWithFormat:@"glide %@ %@ %@ %lld", w[1], w[2], w[3], left - 1];
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 120), dispatch_get_main_queue(), ^{ kw_play(more, i); });
            return;
        }
    } else if ([what isEqualToString:@"type"]) { [kw_view insertText:w.count == 1 ? @" " : [[w subarrayWithRange:NSMakeRange(1, w.count - 1)] componentsJoinedByString:@" "] replacementRange:NSMakeRange(NSNotFound, 0)];
    } else if ([what isEqualToString:@"mark"]) { [kw_view setMarkedText:w[1] selectedRange:NSMakeRange(0, 0) replacementRange:NSMakeRange(NSNotFound, 0)];
    } else if ([what isEqualToString:@"key"]) { kw_push((kw_event){ .kind = EV_KEY, .key = w[1].longLongValue, .mods = w.count > 2 ? w[2].longLongValue : 0, .text = strdup(w.count > 3 ? w[3].UTF8String : "") });
    } else if ([what isEqualToString:@"stroke"]) {
        /* `stroke 8 n`, or `stroke 4 #6` for a key with a number: as the keyboard sends it, so that the menu bar gets it first. */
        NSString* key = [w[2] hasPrefix:@"#"] ? kw_key_of([w[2] substringFromIndex:1].longLongValue) : w[2];
        int64_t held = w[1].longLongValue;
        NSEventModifierFlags flags = (held & 1 ? NSEventModifierFlagShift : 0) | (held & 2 ? NSEventModifierFlagControl : 0) | (held & 4 ? NSEventModifierFlagOption : 0) | (held & 8 ? NSEventModifierFlagCommand : 0);
        NSEvent* e = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:kw_window.windowNumber context:nil characters:key charactersIgnoringModifiers:key isARepeat:NO keyCode:0];
        if (!(held & 8) || ![kw_window performKeyEquivalent:e]) [kw_view keyDown:e];
    } else if ([what isEqualToString:@"size"]) { [kw_window setContentSize:NSMakeSize(w[1].doubleValue, w[2].doubleValue)];
    } else if ([what isEqualToString:@"dark"]) { NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    } else if ([what isEqualToString:@"light"]) { NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    } else if ([what isEqualToString:@"read"]) {
        kw_play_reader(w, ^{ dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 20), dispatch_get_main_queue(), ^{ kw_play(steps, i + 1); }); });
        return;
    } else if ([what isEqualToString:@"stop"] || [what isEqualToString:@"pass"]) {
        /* `stop`: the time stands still. `pass 100`: so many milliseconds go by at once. */
        double t = kw_clock() + (w.count > 1 ? w[1].doubleValue / 1000 : 0);
        pthread_mutex_lock(&kw_lock);
        kw_stopped_at = t;
        pthread_mutex_unlock(&kw_lock);
        kw_push((kw_event){ .kind = EV_TICK });
    } else if ([what isEqualToString:@"answer"]) {
        /* `answer /a/path` or `answer yes`, and `answer` alone for no. */
        if (kw_open_question >= 0) kw_answer(kw_open_question, w.count > 1, w.count > 1 ? [[w subarrayWithRange:NSMakeRange(1, w.count - 1)] componentsJoinedByString:@" "] : @"");
        kw_open_question = -1;
    } else if ([what isEqualToString:@"blink"]) { kw_can_blink = true;
    } else if ([what isEqualToString:@"menu"]) {
        /* `menu Undo`: chooses it, or says that it cannot be chosen. `menu` says what is in the menu bar. */
        NSString* title = [[w subarrayWithRange:NSMakeRange(1, w.count - 1)] componentsJoinedByString:@" "];
        NSMenuItem* item = title.length ? kw_item_titled(NSApp.mainMenu, title) : nil;
        /* The system would ask the window with the focus, which this one is not. */
        id to = item.target ?: kw_view;
        if (!title.length) kw_say_bar(NSApp.mainMenu, 0);
        else if (!item) printf("menu: no %s\n", title.UTF8String);
        else if ([to validateMenuItem:item]) [NSApp sendAction:item.action to:to from:item]; else printf("menu: disabled\n");
    } else if ([what isEqualToString:@"right"]) { [kw_view rightMouseDown:mouse(NSEventTypeRightMouseDown)];
    } else if ([what isEqualToString:@"pick"]) {
        /* `pick Large`: chooses it in the menu that is open, and `pick` alone closes that. */
        NSString* title = [[w subarrayWithRange:NSMakeRange(1, w.count - 1)] componentsJoinedByString:@" "];
        KWEntry* found = nil;
        for (KWEntry* e in kw_open_menu) if (!found && e->kind == IT_ITEM && [e->title isEqualToString:title]) found = e;
        if (!kw_open_menu) printf("pick: no menu is open\n");
        else if (found && !found->disabled) kw_push((kw_event){ .kind = EV_MENU, .key = found->node, .mods = found->ident });
        else if (title.length) printf(found ? "pick: disabled\n" : "pick: no %s\n", title.UTF8String);
        kw_open_menu = nil;
    } else if ([what isEqualToString:@"wait"]) { wait = w[1].doubleValue / 1000;
    } else if ([what isEqualToString:@"settle"]) {
        if (!kw_is_settled()) { dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 50), dispatch_get_main_queue(), ^{ kw_play(steps, i); }); return; }
    } else if ([what isEqualToString:@"shot"]) { kw_push((kw_event){ .kind = EV_SHOT, .text = strdup(w[1].UTF8String) }); wait = 0.2;
    } else if ([what isEqualToString:@"quit"]) { kw_push((kw_event){ .kind = EV_CLOSE }); }
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(wait * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{ kw_play(steps, i + 1); });
}

/* ---- Drawing. All lengths are pixels of the screen here. */
typedef struct {
    simd_float4 box, radius, color, clip, clip_radius, widths, more, uv, from;
    simd_float4 sides[4];
} kw_shape;
typedef struct { simd_float4 color, place; } kw_stop_of;    /* of a gradient: those of a shape follow each other */

enum { SH_BOX, SH_SHADOW, SH_INSET, SH_GLYPH, SH_PICTURE, SH_GRADIENT, SH_RADIAL, SH_LINE, SH_PHOTO = 20 };

static NSString* const kw_shader = @"\n\
#include <metal_stdlib>\n\
using namespace metal;\n\
struct Shape { float4 box, radius, color, clip, clip_radius, widths, more, uv, from; float4 sides[4]; };\n\
struct Stop { float4 color, place; };\n\
struct Out { float4 at [[position]]; float2 p; float2 uv; uint i [[flat]]; };\n\
vertex Out kw_vertex(uint v [[vertex_id]], uint i [[instance_id]], constant Shape* shapes [[buffer(0)]], constant float4& view [[buffer(1)]]) {\n\
  constant Shape& s = shapes[i]; float2 c = float2(v & 1, v >> 1); float out = s.more.y;\n\
  float2 lo = s.box.xy - out, hi = s.box.xy + s.box.zw + out;\n\
  lo = max(lo, s.clip.xy); hi = max(min(hi, s.clip.zw), lo);\n\
  float2 p = mix(lo, hi, c); Out o; o.p = p; o.i = i;\n\
  o.uv = mix(s.uv.xy, s.uv.zw, (p - s.box.xy) / max(s.box.zw, 1e-4));\n\
  o.at = float4((p - view.xy) / view.zw * float2(2, -2) + float2(-1, 1), 0, 1); return o; }\n\
static float edge(float2 p, float2 half_size, float4 r) {\n\
  float2 q = p; float k = q.x < 0 ? (q.y < 0 ? r.x : r.w) : (q.y < 0 ? r.y : r.z);\n\
  float2 d = abs(q) - half_size + k; return min(max(d.x, d.y), 0.0) + length(max(d, 0.0)) - k; }\n\
static float cover(float d) { return saturate(0.5 - d); }\n\
static float4 above(float4 a, float4 b) { return a + b * (1 - a.a); }\n\
static float4 ready(float4 c) { return float4(c.rgb * c.a, c.a); }\n\
static float ramp(float x) { float t = 1 / (1 + 0.3275911 * abs(x)); float e = 1 - (((((1.061405429 * t - 1.453152027) * t) + 1.421413741) * t - 0.284496736) * t + 0.254829592) * t * exp(-x * x); return x < 0 ? -e : e; }\n\
static float blurred(float2 p, float2 h, float4 r, float sigma) {\n\
  if (sigma < 0.25) return cover(edge(p, h, r));\n\
  /* Along y only where the box is, so that no line begins or ends there with a step. */\n\
  float a = clamp(-3 * sigma, p.y - h.y, p.y + h.y), b = clamp(3 * sigma, p.y - h.y, p.y + h.y); const int N = 12; float each = (b - a) / N, sum = 0;\n\
  for (int k = 0; k < N; k++) {\n\
    float t = a + (k + 0.5) * each, y = p.y - t; float g = exp(-0.5 * t * t / (sigma * sigma)) * each / (sigma * 2.50662827);\n\
    float kl = y < 0 ? r.x : r.w, kr = y < 0 ? r.y : r.z;\n\
    float dl = max(abs(y) - (h.y - kl), 0.0), dr = max(abs(y) - (h.y - kr), 0.0);\n\
    float left = -h.x + (kl - sqrt(max(kl * kl - dl * dl, 0.0))), right = h.x - (kr - sqrt(max(kr * kr - dr * dr, 0.0)));\n\
    sum += g * 0.5 * (ramp((right - p.x) / (sigma * 1.41421356)) - ramp((left - p.x) / (sigma * 1.41421356)));\n\
  } return sum; }\n\
fragment float4 kw_fragment(Out in [[stage_in]], constant Shape* shapes [[buffer(0)]], constant Stop* stops [[buffer(1)]], texture2d<float> gray [[texture(0)]], texture2d<float> picture [[texture(1)]], texture2d<float> photo [[texture(2)]]) {\n\
  constant Shape& s = shapes[in.i]; constexpr sampler near(filter::nearest);\n\
  int kind = int(s.more.x); float2 p = in.p - s.box.xy - s.box.zw / 2, h = s.box.zw / 2;\n\
  float2 mid = (s.clip.xy + s.clip.zw) / 2; float shown = any(s.clip_radius > 0) ? cover(edge(in.p - mid, (s.clip.zw - s.clip.xy) / 2, s.clip_radius)) : 1;\n\
  float4 out = 0;\n\
  if (kind == 3) out = ready(s.color) * gray.sample(near, in.uv).r;\n\
  else if (kind == 7) { float2 a = s.uv.xy, b = s.uv.zw - a, q = in.p - a; out = ready(s.color) * cover(length(q - b * saturate(dot(q, b) / max(dot(b, b), 1e-4))) - s.more.z); }\n\
  else if (kind == 4) out = picture.sample(near, in.uv) * s.color.a;\n\
  else if (kind == 20) { constexpr sampler soft(filter::linear, mip_filter::linear); float4 b = s.sides[0]; out = photo.sample(soft, in.uv) * s.color.a * cover(edge(in.p - b.xy - b.zw / 2, b.zw / 2, s.radius)); }\n\
  else if (kind == 1) { float2 c = float2(s.uv.x, s.uv.y); out = ready(s.color) * blurred(p - c, h + s.uv.z, max(s.radius + (s.uv.z > 0 ? select(float4(0), float4(s.uv.z), s.radius > 0) : float4(s.uv.z)), 0.0), s.more.z) * (1 - cover(edge(p, h, s.radius))); }\n\
  else if (kind == 2) { float2 c = float2(s.uv.x, s.uv.y); out = ready(s.color) * (1 - blurred(p - c, max(h - s.uv.z, 0.0), max(s.radius - s.uv.z, 0.0), s.more.z)) * cover(edge(p, h, s.radius)); }\n\
  else {\n\
    float whole = cover(edge(p, h, s.radius)); float4 fill = ready(s.color);\n\
    if (kind >= 5) {\n\
      float a = s.more.z; float2 dir = float2(sin(a), -cos(a)); float len = abs(s.box.z * dir.x) + abs(s.box.w * dir.y); float t = kind == 6 ? length((p + h - s.uv.xy) / s.uv.zw) : dot(p, dir) / max(len, 1e-4) + 0.5;\n\
      int n = int(s.more.w); constant Stop* c = stops + int(s.from.x); float4 g = ready(c[0].color);\n\
      for (int k = 1; k < n; k++) { float a = c[k - 1].place.x, b = c[k].place.x; g = mix(g, ready(c[k].color), t >= b ? 1.0 : saturate((t - a) / max(b - a, 1e-5)) * step(a, t)); }\n\
      fill = above(g, fill); }\n\
    float4 w = s.widths;\n\
    if (any(w > 0)) {\n\
      float2 lo = -h + w.wx, hi = h - w.yz; float2 c = (lo + hi) / 2;\n\
      float4 r = max(s.radius - float4(max(w.x, w.w), max(w.x, w.y), max(w.z, w.y), max(w.z, w.w)), 0.0);\n\
      float inner = all(hi > lo) ? cover(edge(p - c, (hi - lo) / 2, r)) : 0;\n\
      float4 far = float4(p.y + h.y, h.x - p.x, h.y - p.y, p.x + h.x) / max(w, 1e-4); far = select(far, float4(1e9), w <= 0);\n\
      int side = 0; for (int k = 1; k < 4; k++) if (far[k] < far[side]) side = k;\n\
      fill = above(ready(s.sides[side]) * (1 - inner), fill); }\n\
    out = fill * whole; }\n\
  return out * shown; }\n\
struct Filter { float4 what, color; };\n\
struct Put { float4x4 matrix; float4 box, uv, view, clip, clip_radius, more, radius, last; Filter filters[8]; };\n\
struct PutOut { float4 at [[position]]; float2 q; float2 uv; };\n\
struct Mixed { float4 color [[color(0), index(0)]]; float4 cover [[color(0), index(1)]]; };\n\
static float4 filtered(float4 c, constant Filter* f, int n) {\n\
  if (n == 0) return c; float3 x = c.a > 0 ? c.rgb / c.a : float3(0); float a = c.a;\n\
  for (int k = 0; k < n; k++) {\n\
    float v = f[k].what.y; float gray = dot(x, float3(0.2126, 0.7152, 0.0722));\n\
    switch (int(f[k].what.x)) {\n\
    case 2: x *= v; break;\n\
    case 3: x = (x - 0.5) * v + 0.5; break;\n\
    case 4: x = mix(x, float3(gray), saturate(v)); break;\n\
    case 5: { float s = sin(v * M_PI_F / 180), o = cos(v * M_PI_F / 180);\n\
      x = float3(dot(x, float3(0.213 + o * 0.787 - s * 0.213, 0.715 - o * 0.715 - s * 0.715, 0.072 - o * 0.072 + s * 0.928)),\n\
        dot(x, float3(0.213 - o * 0.213 + s * 0.143, 0.715 + o * 0.285 + s * 0.140, 0.072 - o * 0.072 - s * 0.283)),\n\
        dot(x, float3(0.213 - o * 0.213 - s * 0.787, 0.715 - o * 0.715 + s * 0.715, 0.072 + o * 0.928 + s * 0.072))); break; }\n\
    case 6: x = mix(x, 1 - x, saturate(v)); break;\n\
    case 7: x = mix(float3(dot(x, float3(0.213, 0.715, 0.072))), x, v); break;\n\
    case 8: { float t = 1 - saturate(v);\n\
      x = float3(dot(x, float3(0.393 + 0.607 * t, 0.769 - 0.769 * t, 0.189 - 0.189 * t)), dot(x, float3(0.349 - 0.349 * t, 0.686 + 0.314 * t, 0.168 - 0.168 * t)), dot(x, float3(0.272 - 0.272 * t, 0.534 - 0.534 * t, 0.131 + 0.869 * t))); break; }\n\
    case 9: a *= saturate(v); break;\n\
    }\n\
    x = saturate(x); }\n\
  return float4(x * a, a); }\n\
vertex PutOut kw_put_vertex(uint v [[vertex_id]], constant Put& s [[buffer(0)]]) {\n\
  float2 c = float2(v & 1, v >> 1), q = mix(s.box.xy, s.box.zw, c); float4 r = s.matrix * float4(q, 0, 1);\n\
  PutOut o; o.q = q; o.uv = mix(s.uv.xy, s.uv.zw, c); float2 t = (r.xy - s.view.xy * r.w) / s.view.zw;\n\
  o.at = float4(t.x * 2 - r.w, r.w - t.y * 2, 0, r.w); return o; }\n\
static float clipped(constant Put& s, float2 p) {\n\
  float2 mid = (s.clip.xy + s.clip.zw) / 2, h = (s.clip.zw - s.clip.xy) / 2; if (any(s.clip_radius > 0)) return cover(edge(p - mid, h, s.clip_radius)); return all(abs(p - mid) <= h) ? 1 : 0; }\n\
/* A layer: `more` is its opacity and how many filters there are. */\n\
fragment float4 kw_put_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge);\n\
  return filtered(t.sample(soft, in.uv), s.filters, int(s.more.y)) * s.more.x * clipped(s, in.at.xy + s.view.xy); }\n\
/* Glass: what is behind it, bent at the edge as by a thick pane with a round rim, which also catches some light. */\n\
fragment Mixed kw_glass_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge);\n\
  float2 mid = (s.box.xy + s.box.zw) / 2, h = (s.box.zw - s.box.xy) / 2, p = in.q - mid; float d = edge(p, h, s.radius), whole = cover(d) * clipped(s, in.at.xy + s.view.xy);\n\
  float2 per = s.uv.zw, uv = (in.at.xy + s.view.xy - s.uv.xy) * per; float4 c; float bend = s.more.z;\n\
  if (bend > 0) {\n\
    float wide = min(bend, min(h.x, h.y)); float k = saturate(1 + d / wide);\n\
    float2 n = float2(edge(p + float2(0.5, 0), h, s.radius) - edge(p - float2(0.5, 0), h, s.radius), edge(p + float2(0, 0.5), h, s.radius) - edge(p - float2(0, 0.5), h, s.radius));\n\
    n = length(n) > 1e-4 ? normalize(n) : float2(0);\n\
    float far = (1 - sqrt(max(1 - k * k, 0.0))) * wide; float2 by = -n * far * per;\n\
    float4 g = t.sample(soft, min(uv + by, s.last.xy)); c = float4(t.sample(soft, min(uv + by * 0.94, s.last.xy)).r, g.g, t.sample(soft, min(uv + by * 1.06, s.last.xy)).b, g.a);\n\
    c = filtered(c, s.filters, int(s.more.y));\n\
    float rim = saturate(1 + d / (1.5 * s.more.w)); float light = dot(n, normalize(float2(-0.6, -0.8)));\n\
    float shine = rim * (0.12 + 0.55 * pow(max(light, 0.0), 1.5) + 0.3 * pow(max(-light, 0.0), 2.0)) + 0.05 * k * k;\n\
    c = c * (1 - shine) + float4(shine);\n\
  } else c = filtered(t.sample(soft, min(uv, s.last.xy)), s.filters, int(s.more.y));\n\
  Mixed o; o.color = c * whole; o.cover = float4(whole); return o; }\n\
/* One picture made from another: `more` is what to do, the direction of a blur in the picture and how wide it is. */\n\
fragment float4 kw_pass_fragment(PutOut in [[stage_in]], constant Put& s [[buffer(0)]], texture2d<float> t [[texture(0)]], texture2d<float> shade [[texture(1)]]) {\n\
  constexpr sampler soft(filter::linear, address::clamp_to_edge); int what = int(s.more.x); float2 lo = s.clip.xy, hi = s.clip.zw;\n\
  if (what == 0) return filtered(t.sample(soft, clamp(in.uv, lo, hi)), s.filters, int(s.radius.x));\n\
  if (what == 1) {\n\
    float2 by = s.more.yz; float w = s.more.w; float4 sum = t.sample(soft, clamp(in.uv, lo, hi)); float all = 1; int n = int(ceil(w * 3));\n\
    for (int k = 1; k <= n; k += 2) {\n\
      float a = exp(-0.5 * k * k / (w * w)), b = exp(-0.5 * (k + 1) * (k + 1) / (w * w)), g = a + b, o = k + b / g; all += 2 * g;\n\
      sum += g * (t.sample(soft, clamp(in.uv + by * o, lo, hi)) + t.sample(soft, clamp(in.uv - by * o, lo, hi))); }\n\
    return sum / all; }\n\
  float2 q = in.uv - s.more.yz; float a = all(q >= lo) && all(q <= hi) ? shade.sample(soft, s.radius.xy + (q - lo) / max(hi - lo, 1e-6) * s.radius.zw).a : 0; float4 c = s.filters[0].color;\n\
  return above(t.sample(soft, in.uv), float4(c.rgb * c.a, c.a) * a); }\n";

static id<MTLDevice> kw_device;
static id<MTLCommandQueue> kw_commands;
static id<MTLRenderPipelineState> kw_pipeline, kw_put_pipeline, kw_glass_pipeline, kw_pass_pipeline, kw_fine_pipeline;
static dispatch_semaphore_t kw_free_buffers;
static id<MTLBuffer> kw_buffers[3], kw_stop_buffers[3];
static int kw_turn;
static kw_shape* kw_shapes;
static size_t kw_shape_count, kw_shape_room;
static simd_float4 kw_clip, kw_clip_radius;
static float kw_opacity = 1;
static double kw_px = 2;                        /* pixels for a point, for this frame */
static int64_t kw_frame_size;
static char* kw_shot;

/* A frame is a tree of layers. What needs to be a picture of its own, to be turned, faded or
   filtered as a whole, is drawn into a texture, and then put into the layer around it. */
typedef struct { simd_float4 what, color; } kw_filter;                  /* kind, amount, x, y */
enum { MOST_FILTERS = 8, MOST_PIXELS = 8192 };
typedef struct {
    simd_float4x4 matrix;
    simd_float4 box, uv, view, clip, clip_radius, more, radius, last;
    kw_filter filters[MOST_FILTERS];
} kw_put;
enum { OP_DRAW, OP_LAYER, OP_GLASS };
typedef struct { int kind; size_t at, count; } kw_op;                    /* shapes, a layer, or a glass */
typedef struct { kw_op* all; size_t count, room; } kw_ops;
typedef struct {
    kw_ops ops;
    int around;
    double px;                                                          /* pixels for a point in there */
    float opacity;
    bool is_moved;                                                      /* whether `matrix` is something */
    simd_float4x4 matrix;                                               /* from its pixels to those around */
    kw_filter filters[MOST_FILTERS];
    int filter_count;
    simd_float4 clip, clip_radius, box;                                 /* of what is around, and what is drawn: two corners */
    size_t clip_count;
    float around_opacity;
    int texture;
    simd_float4 uv;
    int pending;                                                        /* the first filter that is left for the end */
} kw_layer_of;
typedef struct { simd_float4x4 matrix; simd_float4 seen, box, radius, clip, clip_radius; kw_filter filters[MOST_FILTERS]; int filter_count; float bend; } kw_pane;
static kw_layer_of* kw_layers;
static size_t kw_layer_count, kw_layer_room;
static int kw_in;                                                       /* the layer that is drawn into */
static kw_pane* kw_panes;
static size_t kw_pane_count, kw_pane_room;

static void* kw_grown(void* all, size_t count, size_t* room, size_t each) {
    if (count < *room) return all;
    size_t old = *room;
    *room = old ? old * 2 : 16;
    all = realloc(all, *room * each);
    if (!all) abort();
    memset((char*)all + old * each, 0, (*room - old) * each);
    return all;
}
/* Adds something to what is drawn now. */
static void kw_do(int kind, size_t at) {
    kw_ops* o = &kw_layers[kw_in].ops;
    kw_op* last = o->count ? &o->all[o->count - 1] : NULL;
    if (kind == OP_DRAW && last && last->kind == OP_DRAW && last->at + last->count == at) { last->count++; return; }
    o->all = kw_grown(o->all, o->count, &o->room, sizeof *o->all);
    o->all[o->count++] = (kw_op){ kind, at, 1 };
}
static int kw_new_layer(void) {
    kw_layers = kw_grown(kw_layers, kw_layer_count, &kw_layer_room, sizeof *kw_layers);
    kw_layer_of* l = &kw_layers[kw_layer_count];
    kw_ops ops = l->ops;
    memset(l, 0, sizeof *l);
    ops.count = 0;
    l->ops = ops;
    l->matrix = matrix_identity_float4x4;
    l->texture = -1;
    return (int)kw_layer_count++;
}

static kw_shape* kw_add(int kind) {
    if (kw_shape_count == kw_shape_room) {
        kw_shape_room = kw_shape_room ? kw_shape_room * 2 : 1024;
        kw_shapes = realloc(kw_shapes, kw_shape_room * sizeof *kw_shapes);
        if (!kw_shapes) abort();
    }
    kw_do(OP_DRAW, kw_shape_count);
    kw_shape* s = &kw_shapes[kw_shape_count++];
    memset(s, 0, sizeof *s);
    s->more.x = kind;
    s->clip = kw_clip;
    s->clip_radius = kw_clip_radius;
    return s;
}

static simd_float4 kw_rgba(int64_t c) { return (simd_float4){ (c >> 24 & 255) / 255.0f, (c >> 16 & 255) / 255.0f, (c >> 8 & 255) / 255.0f, (c & 255) / 255.0f * kw_opacity }; }
static float kw_len(int64_t x) { return (float)((double)x / 64 * kw_px); }
/* Edges of boxes are on whole pixels, as in browsers. */
static float kw_snap(int64_t x) { return roundf(kw_len(x)); }
static simd_float4 kw_box(int64_t x, int64_t y, int64_t w, int64_t h) {
    float a = kw_snap(x), b = kw_snap(y);
    return (simd_float4){ a, b, kw_snap(x + w) - a, kw_snap(y + h) - b };
}
static float kw_line(int64_t w) { return w > 0 ? fmaxf(floorf(kw_len(w)), 1) : 0; }

/* Corners that do not fit are smaller, all by the same factor. */
static simd_float4 kw_corners(simd_float4 r, simd_float4 box) {
    float w = box.z, h = box.w, f = 1;
    float sums[4] = { r.x + r.y, r.z + r.w, r.y + r.z, r.x + r.w }, room[4] = { w, w, h, h };
    for (int i = 0; i < 4; i++) if (sums[i] > room[i] && sums[i] > 0) f = fminf(f, room[i] / sums[i]);
    return r * f;
}

static simd_float4 kw_next_radius;
void kw_radius(int64_t a, int64_t b, int64_t c, int64_t d) { kw_next_radius = (simd_float4){ kw_len(a), kw_len(b), kw_len(c), kw_len(d) }; }

static int64_t kw_side_color[4], kw_side_width[4];
void kw_border(int64_t i, int64_t width, int64_t color) { kw_side_width[i] = width; kw_side_color[i] = color; }

static kw_stop_of* kw_stops;
static size_t kw_stop_count, kw_stop_room, kw_stop_start;      /* all of the frame, and where those for the next box begin */
static bool kw_is_radial;
static simd_float4 kw_radial_size;
static void* kw_grown(void* all, size_t count, size_t* room, size_t each);
void kw_stop(int64_t color, double place) {
    kw_stops = kw_grown(kw_stops, kw_stop_count, &kw_stop_room, sizeof *kw_stops);
    kw_stops[kw_stop_count++] = (kw_stop_of){ kw_rgba(color), { (float)place, 0, 0, 0 } };
}
/* These stops go from `x`, `y` in the box to all sides, until `wide` and `high`. */
void kw_radial(int64_t x, int64_t y, int64_t wide, int64_t high) { kw_is_radial = true; kw_radial_size = (simd_float4){ kw_len(x), kw_len(y), kw_len(wide), kw_len(high) }; }

/* A box with the corners, borders and stops that were said before. */
void kw_fill(int64_t x, int64_t y, int64_t w, int64_t h, int64_t color, double angle) {
    size_t stops = kw_stop_count - kw_stop_start;
    kw_shape* s = kw_add(!stops ? SH_BOX : kw_is_radial ? SH_RADIAL : SH_GRADIENT);
    s->box = kw_box(x, y, w, h);
    s->radius = kw_corners(kw_next_radius, s->box);
    s->color = kw_rgba(color);
    if (angle >= 1000) {
        /* Into a corner: the line through the middle goes through the other two corners. */
        double turn = (angle - 1000) * M_PI / 180;
        angle = atan2(copysign(s->box.w, sin(turn)), copysign(s->box.z, cos(turn)));
    } else {
        angle *= M_PI / 180;
    }
    s->more.z = (float)angle;
    s->more.w = stops;
    s->from.x = kw_stop_start;
    if (kw_is_radial) s->uv = kw_radial_size;
    kw_is_radial = false;
    kw_stop_start = kw_stop_count;
    for (int i = 0; i < 4; i++) { s->widths[i] = kw_line(kw_side_width[i]); s->sides[i] = kw_rgba(kw_side_color[i]); kw_side_width[i] = 0; }
}

void kw_shadow(int64_t x, int64_t y, int64_t w, int64_t h, int64_t dx, int64_t dy, int64_t blur, int64_t spread, int64_t color, bool is_inside) {
    kw_shape* s = kw_add(is_inside ? SH_INSET : SH_SHADOW);
    s->box = kw_box(x, y, w, h);
    s->radius = kw_corners(kw_next_radius, s->box);
    s->color = kw_rgba(color);
    s->uv = (simd_float4){ kw_len(dx), kw_len(dy), kw_len(spread), 0 };
    s->more.z = kw_len(blur) / 2;
    s->more.y = is_inside ? 0 : ceilf(kw_len(blur) * 1.5f + fmaxf(kw_len(spread), 0) + fmaxf(fabsf(kw_len(dx)), fabsf(kw_len(dy)))) + 1;
}

/* From one point to another, with round ends. */
void kw_line_to(int64_t x0, int64_t y0, int64_t x1, int64_t y1, int64_t width, int64_t color) {
    kw_shape* s = kw_add(SH_LINE);
    s->uv = (simd_float4){ kw_len(x0), kw_len(y0), kw_len(x1), kw_len(y1) };
    s->box = (simd_float4){ fminf(s->uv.x, s->uv.z), fminf(s->uv.y, s->uv.w), fabsf(s->uv.z - s->uv.x), fabsf(s->uv.w - s->uv.y) };
    s->color = kw_rgba(color);
    s->more.z = fmaxf(kw_len(width), 1) / 2;
    s->more.y = s->more.z + 1;
}

/* A line around a box, outside of it. */
void kw_ring(int64_t x, int64_t y, int64_t w, int64_t h, int64_t width, int64_t offset, int64_t color) {
    int64_t out = width + offset;
    simd_float4 r = kw_next_radius;
    for (int i = 0; i < 4; i++) if (r[i] > 0) r[i] = fmaxf(r[i] + kw_len(out), 0);
    kw_shape* s = kw_add(SH_BOX);
    s->box = kw_box(x - out, y - out, w + 2 * out, h + 2 * out);
    s->radius = kw_corners(r, s->box);
    for (int i = 0; i < 4; i++) { s->widths[i] = kw_line(width); s->sides[i] = kw_rgba(color); }
}

typedef struct { simd_float4 clip, radius; } kw_kept;
static kw_kept* kw_clips;
static size_t kw_clip_count, kw_clip_room;
/* From here to `kw_unclip` only what is in this box is drawn. Rounded corners are those of the
   innermost box that has them. */
void kw_clip_to(int64_t x, int64_t y, int64_t w, int64_t h) {
    if (kw_clip_count == kw_clip_room) {
        kw_clip_room = kw_clip_room ? kw_clip_room * 2 : 32;
        kw_clips = realloc(kw_clips, kw_clip_room * sizeof *kw_clips);
        if (!kw_clips) abort();
    }
    kw_clips[kw_clip_count++] = (kw_kept){ kw_clip, kw_clip_radius };
    simd_float4 b = kw_box(x, y, w, h);
    simd_float4 c = { fmaxf(b.x, kw_clip.x), fmaxf(b.y, kw_clip.y), fminf(b.x + b.z, kw_clip.z), fminf(b.y + b.w, kw_clip.w) };
    simd_float4 r = kw_corners(kw_next_radius, b);
    /* A corner that something else cuts off is none any more. */
    bool l = c.x > b.x, t = c.y > b.y, e = c.z < b.x + b.z, u = c.w < b.y + b.w;
    if (l || t) r.x = 0;
    if (e || t) r.y = 0;
    if (e || u) r.z = 0;
    if (l || u) r.w = 0;
    bool is_same = simd_all(c == kw_clip);
    kw_clip = c;
    if (!is_same || simd_any(r > 0)) kw_clip_radius = r;
}
void kw_unclip(void) { kw_kept k = kw_clips[--kw_clip_count]; kw_clip = k.clip; kw_clip_radius = k.radius; }
void kw_fade(double by) { kw_opacity = (float)by; }

/* The next layer or glass has this filter: see `Filter` in std/ui/style.kr. Lengths are in points. */
static kw_filter kw_next_filters[MOST_FILTERS];
static int kw_next_count;
void kw_filter_by(int64_t kind, double amount, int64_t x, int64_t y, int64_t color) {
    if (kw_next_count == MOST_FILTERS) return;
    float opacity = kw_opacity;
    kw_opacity = 1;
    kw_next_filters[kw_next_count++] = (kw_filter){ { (float)kind, (float)amount, (float)((double)x / 64), (float)((double)y / 64) }, kw_rgba(color) };
    kw_opacity = opacity;
}
static simd_float4x4 kw_next_matrix;
static bool kw_has_matrix;
/* The next layer is moved by this matrix, row by row, in points of what is around it. */
void kw_matrix(int64_t i, double x) {
    if (!kw_has_matrix) kw_next_matrix = matrix_identity_float4x4;
    kw_has_matrix = true;
    kw_next_matrix.columns[i % 4][i / 4 % 4] = (float)x;
}

/* The same for pixels, of which a point has `in` in there and `out` around it. */
static simd_float4x4 kw_between(double in, double out) {
    simd_float4x4 a = matrix_identity_float4x4, b = matrix_identity_float4x4;
    a.columns[0][0] = a.columns[1][1] = (float)out;
    b.columns[0][0] = b.columns[1][1] = (float)(1 / in);
    return matrix_multiply(matrix_multiply(a, kw_next_matrix), b);
}
/* The box around all corners of `box` after `m`. */
static simd_float4 kw_corners_of(simd_float4x4 m, simd_float4 box) {
    simd_float4 b = { 1e9f, 1e9f, -1e9f, -1e9f };
    for (int i = 0; i < 4; i++) {
        simd_float4 q = matrix_multiply(m, (simd_float4){ i & 1 ? box.z : box.x, i & 2 ? box.w : box.y, 0, 1 });
        /* Part of it is behind the eye, so it can be anywhere. */
        if (q.w < 0.01f) return (simd_float4){ -4096, -4096, 4096, 4096 };
        b = (simd_float4){ fminf(b.x, q.x / q.w), fminf(b.y, q.y / q.w), fmaxf(b.z, q.x / q.w), fmaxf(b.w, q.y / q.w) };
    }
    return b;
}

/* What follows is a picture of its own, until `kw_layer_end`. It has `scale` times as many pixels. */
void kw_layer_begin(double opacity, double scale) {
    int around = kw_in, i = kw_new_layer();
    kw_layer_of* l = &kw_layers[i];
    l->around = around;
    l->opacity = (float)opacity;
    l->px = kw_px * scale;
    l->is_moved = kw_has_matrix;
    if (kw_has_matrix) {
        l->matrix = kw_between(l->px, kw_px);
    }
    memcpy(l->filters, kw_next_filters, sizeof l->filters);
    l->filter_count = kw_next_count;
    l->clip = kw_clip;
    l->clip_radius = kw_clip_radius;
    l->clip_count = kw_clip_count;
    l->around_opacity = kw_opacity;
    kw_has_matrix = false;
    kw_next_count = 0;
    kw_opacity = 1;
    kw_in = i;
    kw_px = l->px;
    /* What is around cuts off the whole picture, not what is in it. If nothing moves, what is cut off is not drawn either. */
    if (l->is_moved || l->filter_count) kw_clip = (simd_float4){ -1e6f, -1e6f, 1e6f, 1e6f };
    kw_clip_radius = (simd_float4){ 0, 0, 0, 0 };
}

static simd_float4 kw_joined(simd_float4 a, simd_float4 b) {
    if (b.x >= b.z || b.y >= b.w) return a;
    if (a.x >= a.z || a.y >= a.w) return b;
    return (simd_float4){ fminf(a.x, b.x), fminf(a.y, b.y), fmaxf(a.z, b.z), fmaxf(a.w, b.w) };
}
static simd_float4 kw_within(simd_float4 a, simd_float4 b) { return (simd_float4){ fmaxf(a.x, b.x), fmaxf(a.y, b.y), fminf(a.z, b.z), fminf(a.w, b.w) }; }

void kw_layer_end(void) {
    kw_layer_of* l = &kw_layers[kw_in];
    simd_float4 box = { 0, 0, 0, 0 };
    for (size_t k = 0; k < l->ops.count; k++) {
        kw_op o = l->ops.all[k];
        if (o.kind == OP_DRAW) {
            for (size_t i = o.at; i < o.at + o.count; i++) {
                kw_shape* s = &kw_shapes[i];
                float out = s->more.y;
                box = kw_joined(box, kw_within((simd_float4){ s->box.x - out, s->box.y - out, s->box.x + s->box.z + out, s->box.y + s->box.w + out }, s->clip));
            }
        } else if (o.kind == OP_GLASS) {
            kw_pane* g = &kw_panes[o.at];
            box = kw_joined(box, g->seen);
        } else {
            kw_layer_of* c = &kw_layers[o.at];
            simd_float4 b = kw_corners_of(c->matrix, c->box);
            if (c->box.x < c->box.z) box = kw_joined(box, kw_within(b, c->clip));
        }
    }
    /* A filter draws around it, and the edge of something that is turned needs a clear pixel. */
    float more = l->is_moved ? 1 : 0;
    for (int i = 0; i < l->filter_count; i++) {
        if (l->filters[i].what.x == 1) more += ceilf(l->filters[i].what.y * 3 * (float)l->px);
        if (l->filters[i].what.x == 10) more += ceilf((l->filters[i].what.y * 3 + fmaxf(fabsf(l->filters[i].what.z), fabsf(l->filters[i].what.w))) * (float)l->px);
    }
    if (box.x < box.z && box.y < box.w) box = (simd_float4){ floorf(box.x - more), floorf(box.y - more), ceilf(box.z + more), ceilf(box.w + more) };
    if (!l->is_moved) { simd_float4 c = l->clip; box = kw_within(box, (simd_float4){ floorf(c.x - more), floorf(c.y - more), ceilf(c.z + more), ceilf(c.w + more) }); }
    l->box = box;
    int me = kw_in;
    kw_in = l->around;
    kw_px = kw_layers[kw_in].px;
    kw_clip = l->clip;
    kw_clip_radius = l->clip_radius;
    kw_clip_count = l->clip_count;
    kw_opacity = l->around_opacity;
    if (box.x < box.z && box.y < box.w) kw_do(OP_LAYER, (size_t)me);
}

/* A pane of glass with the corners and filters that were said before. What was drawn until now is
   seen through it. `bend` is how wide its round rim is. */
void kw_glass(int64_t x, int64_t y, int64_t w, int64_t h, int64_t bend) {
    kw_panes = kw_grown(kw_panes, kw_pane_count, &kw_pane_room, sizeof *kw_panes);
    kw_pane* g = &kw_panes[kw_pane_count];
    simd_float4 b = kw_box(x, y, w, h);
    g->radius = kw_corners(kw_next_radius, b);
    g->box = (simd_float4){ b.x, b.y, b.x + b.z, b.y + b.w };
    g->clip = kw_clip;
    g->clip_radius = kw_clip_radius;
    memcpy(g->filters, kw_next_filters, sizeof g->filters);
    g->filter_count = kw_next_count;
    g->bend = kw_len(bend);
    kw_next_count = 0;
    g->matrix = kw_has_matrix ? kw_between(kw_px, kw_px) : matrix_identity_float4x4;
    kw_has_matrix = false;
    g->seen = kw_within(kw_corners_of(g->matrix, g->box), g->clip);
    if (g->seen.x < g->seen.z && g->seen.y < g->seen.w) kw_do(OP_GLASS, kw_pane_count++);
}

/* ---- Letters. Each is drawn once for each quarter of a pixel, and then copied. */
enum { SHEET = 2048 };
typedef struct { id<MTLTexture> texture; int x, y, high; } kw_sheet;
static kw_sheet kw_sheets[2];           /* gray ones, and those with colors */
typedef struct { uint64_t key[2]; float x, y, w, h; float u, v; bool has_color, is_used; } kw_glyph;
static kw_glyph* kw_glyphs;
static size_t kw_glyph_count, kw_glyph_room;
static bool kw_is_full;                 /* a sheet was full in this frame */

static void kw_forget_glyphs(void) {
    memset(kw_glyphs, 0, kw_glyph_room * sizeof *kw_glyphs);
    kw_glyph_count = 0;
    for (int i = 0; i < 2; i++) kw_sheets[i].x = kw_sheets[i].y = kw_sheets[i].high = 0;
}

static size_t kw_slot(const uint64_t key[2]) {
    uint64_t h = (key[0] * 0x9E3779B97F4A7C15ull) ^ (key[1] * 0xC2B2AE3D27D4EB4Full);
    size_t i = (h ^ h >> 29) & (kw_glyph_room - 1);
    while (kw_glyphs[i].is_used && (kw_glyphs[i].key[0] != key[0] || kw_glyphs[i].key[1] != key[1])) i = (i + 1) & (kw_glyph_room - 1);
    return i;
}

/* Makes room for one more, and says where that goes. */
static size_t kw_new_slot(const uint64_t key[2]) {
    if (kw_glyph_count * 2 >= kw_glyph_room) {
        kw_glyph* old = kw_glyphs;
        size_t n = kw_glyph_room;
        kw_glyph_room *= 2;
        kw_glyphs = calloc(kw_glyph_room, sizeof *kw_glyphs);
        if (!kw_glyphs) abort();
        for (size_t i = 0; i < n; i++) if (old[i].is_used) kw_glyphs[kw_slot(old[i].key)] = old[i];
        free(old);
    }
    return kw_slot(key);
}

static kw_glyph* kw_glyph_of(CTFontRef font, CGGlyph g, int quarter) {
    uint64_t key[2] = { (uint64_t)(uintptr_t)font, (uint64_t)g << 32 | (uint64_t)quarter << 16 | (uint64_t)llround(kw_px * 256) };
    size_t at = kw_slot(key);
    if (kw_glyphs[at].is_used) return &kw_glyphs[at];
    at = kw_new_slot(key);
    bool has_color = CTFontGetSymbolicTraits(font) & kCTFontTraitColorGlyphs;
    CGRect r = CTFontGetBoundingRectsForGlyphs(font, kCTFontOrientationHorizontal, &g, NULL, 1);
    kw_glyph n = { .key = { key[0], key[1] }, .has_color = has_color, .is_used = true };
    if (r.size.width > 0 && r.size.height > 0) {
        double s = kw_px, off = quarter / 4.0;
        int left = (int)floor(r.origin.x * s + off) - 1, right = (int)ceil(CGRectGetMaxX(r) * s + off) + 1;
        int low = (int)floor(r.origin.y * s) - 1, high = (int)ceil(CGRectGetMaxY(r) * s) + 1;
        int w = right - left, h = high - low;
        kw_sheet* sheet = &kw_sheets[has_color];
        if (w > SHEET || h > SHEET) goto out;
        if (sheet->x + w > SHEET) { sheet->x = 0; sheet->y += sheet->high; sheet->high = 0; }
        if (sheet->y + h > SHEET) { kw_is_full = true; return NULL; }
        int each = has_color ? 4 : 1;
        uint8_t* pixels = calloc((size_t)(w * h), (size_t)each);
        CGColorSpaceRef space = has_color ? CGColorSpaceCreateWithName(kCGColorSpaceSRGB) : NULL;
        CGContextRef c = has_color ? CGBitmapContextCreate(pixels, (size_t)w, (size_t)h, 8, (size_t)(w * 4), space, (CGBitmapInfo)kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little)
                                   : CGBitmapContextCreate(pixels, (size_t)w, (size_t)h, 8, (size_t)w, NULL, (CGBitmapInfo)kCGImageAlphaOnly);
        CGContextSetAllowsFontSubpixelPositioning(c, true);
        CGContextSetShouldSubpixelPositionFonts(c, true);
        CGContextSetAllowsFontSubpixelQuantization(c, false);
        CGContextSetShouldSubpixelQuantizeFonts(c, false);
        CGContextTranslateCTM(c, off - left, -low);
        CGContextScaleCTM(c, s, s);
        CGPoint zero = CGPointZero;
        CTFontDrawGlyphs(font, &g, &zero, 1, c);
        [sheet->texture replaceRegion:MTLRegionMake2D((NSUInteger)sheet->x, (NSUInteger)sheet->y, (NSUInteger)w, (NSUInteger)h) mipmapLevel:0 withBytes:pixels bytesPerRow:(NSUInteger)(w * each)];
        CGContextRelease(c);
        if (space) CGColorSpaceRelease(space);
        free(pixels);
        n.x = left; n.y = -high; n.w = w; n.h = h; n.u = sheet->x; n.v = sheet->y;
        sheet->x += w;
        if (h > sheet->high) sheet->high = h;
    }
out:
    kw_glyphs[at] = n;
    kw_glyph_count++;
    return &kw_glyphs[at];
}

/* ---- Texts. */
@interface KWText : NSObject {
@public
    NSString* text;
    NSMutableArray* lines;              /* of CTLine */
    NSMutableArray<NSNumber*>* starts;  /* the first character of each, and the end */
    double narrow, wide, above, below;
}
@end
@implementation KWText
@end

typedef struct { int64_t size, weight, italic, family, spacing, white_space; } kw_font;
static NSMutableDictionary<NSString*, id>* kw_fonts;
static NSMutableDictionary<NSData*, KWText*>* kw_texts;

static CTFontRef kw_font_of(kw_font f) {
    NSString* key = [NSString stringWithFormat:@"%lld %lld %lld %lld", f.size, f.weight, f.italic, f.family];
    id known = kw_fonts[key];
    if (known) return (__bridge CTFontRef)known;
    static const double weights[] = { -0.8, -0.6, -0.4, 0, 0.23, 0.3, 0.4, 0.56, 0.62 };
    int64_t w = f.weight < 100 ? 100 : f.weight > 900 ? 900 : f.weight;
    double weight = weights[(w + 50) / 100 - 1], size = (double)f.size / 64;
    NSFont* font = f.family == 2 ? [NSFont monospacedSystemFontOfSize:size weight:weight] : [NSFont systemFontOfSize:size weight:weight];
    if (f.family == 1) {
        NSFontDescriptor* d = [font.fontDescriptor fontDescriptorWithDesign:NSFontDescriptorSystemDesignSerif];
        if (d) font = [NSFont fontWithDescriptor:d size:size] ?: font;
    }
    if (f.italic) {
        NSFontDescriptor* d = [font.fontDescriptor fontDescriptorWithSymbolicTraits:font.fontDescriptor.symbolicTraits | NSFontDescriptorTraitItalic];
        font = [NSFont fontWithDescriptor:d size:size] ?: font;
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
    if (kw_texts.count > 50000) [kw_texts removeAllObjects];
    t = [KWText new];
    NSString* s = [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSISOLatin1StringEncoding];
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
static int64_t kw_whole(double x) { double scale; pthread_mutex_lock(&kw_lock); scale = kw_scale; pthread_mutex_unlock(&kw_lock); return (int64_t)llround(round(x * scale) / scale * 64); }
/* How far the letters go above and below their line, in whole pixels of the screen as in browsers. */
int64_t kw_above(void) { return kw_whole(kw_last ? kw_last->above : CTFontGetAscent(kw_font_of(kw_now))); }
int64_t kw_below(void) { return kw_whole(kw_last ? kw_last->below : CTFontGetDescent(kw_font_of(kw_now))); }

static NSUInteger kw_bytes_to_chars(NSString* s, int64_t bytes) {
    NSUInteger i = 0;
    int64_t at = 0;
    while (i < s.length && at < bytes) {
        unichar c = [s characterAtIndex:i];
        if (CFStringIsSurrogateHighCharacter(c) && i + 1 < s.length) { at += 4; i += 2; } else { at += c < 0x80 ? 1 : c < 0x800 ? 2 : 3; i++; }
    }
    return i;
}
static int64_t kw_chars_to_bytes(NSString* s, NSUInteger chars) { return (int64_t)[[s substringToIndex:MIN(chars, s.length)] lengthOfBytesUsingEncoding:NSUTF8StringEncoding]; }

/* Where the caret is in a text of one line, for a place in bytes, and the other way round. */
int64_t kw_caret_at(const char* p, int64_t n, int64_t byte) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, -1);
        if (!t->lines.count) return 0;
        return (int64_t)llround(CTLineGetOffsetForStringIndex((__bridge CTLineRef)t->lines[0], (CFIndex)kw_bytes_to_chars(t->text, byte), NULL) * 64);
    }
}
int64_t kw_byte_at(const char* p, int64_t n, int64_t x) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, -1);
        if (!t->lines.count) return 0;
        CFIndex i = CTLineGetStringIndexForPosition((__bridge CTLineRef)t->lines[0], CGPointMake((double)x / 64, 0));
        return i == kCFNotFound ? 0 : kw_chars_to_bytes(t->text, (NSUInteger)i);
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
        NSUInteger at = kw_bytes_to_chars(t->text, byte), line = 0;
        kw_found_line = 0;
        if (!t->lines.count) return 0;
        while (line + 1 < t->lines.count && kw_line_start(t, line + 1) <= at) line++;
        if (leans && line && kw_line_start(t, line) == at) line--;
        kw_found_line = (int64_t)line;
        return (int64_t)llround(CTLineGetOffsetForStringIndex((__bridge CTLineRef)t->lines[line], (CFIndex)at, NULL) * 64);
    }
}
int64_t kw_place_line(void) { return kw_found_line; }
int64_t kw_byte_in(const char* p, int64_t n, int64_t line, int64_t x, int64_t room) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, room);
        kw_found_leans = false;
        if (!t->lines.count) return 0;
        NSUInteger i = MIN((NSUInteger)MAX(line, 0), t->lines.count - 1);
        CFIndex c = CTLineGetStringIndexForPosition((__bridge CTLineRef)t->lines[i], CGPointMake((double)x / 64, 0));
        NSUInteger at = c == kCFNotFound ? kw_line_start(t, i) : (NSUInteger)c;
        kw_found_leans = i + 1 < t->lines.count && at >= kw_line_start(t, i + 1);
        return kw_chars_to_bytes(t->text, at);
    }
}
bool kw_leans(void) { return kw_found_leans; }

/* The end of the sign or word before (-1) or after (1) a place, which can be several characters. */
int64_t kw_step(const char* p, int64_t n, int64_t byte, int64_t by, bool is_word) {
    @autoreleasepool {
        NSString* s = [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding];
        NSUInteger i = kw_bytes_to_chars(s, byte), end = s.length;
        if (is_word) {
            NSAttributedString* a = [[NSAttributedString alloc] initWithString:s];
            i = [a nextWordFromIndex:i forward:by > 0];
        } else if (by > 0) {
            if (i < end) i = NSMaxRange([s rangeOfComposedCharacterSequenceAtIndex:i]);
        } else if (i > 0) {
            i = [s rangeOfComposedCharacterSequenceAtIndex:i - 1].location;
        }
        return kw_chars_to_bytes(s, i);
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
            for (CFIndex i = 0; i < m; i++) {
                double px = x + places[i].x * kw_px, whole = floor(px);
                double py = round(y - places[i].y * kw_px);
                if (px > kw_clip.z + 200 || py + 400 < kw_clip.y) continue;
                kw_glyph* g = kw_glyph_of(font, few[i], (int)((px - whole) * 4));
                if (!g || g->w == 0) continue;
                kw_shape* s = kw_add(g->has_color ? SH_PICTURE : SH_GLYPH);
                s->box = (simd_float4){ (float)whole + g->x, (float)py + g->y, g->w, g->h };
                s->color = kw_rgba(color);
                s->uv = (simd_float4){ g->u, g->v, g->u + g->w, g->v + g->h } / SHEET;
            }
        }
    }
}

/* `align` is 1 for left, 2 for the middle, 3 for right; `under` has 1 for a line under it,
   2 through it and 4 over it. More lines than `most` are left out, with an ellipsis. */
void kw_text(const char* p, int64_t n, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color, int64_t align, int64_t under, int64_t most, bool has_ellipsis) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, w);
        double above = round(t->above * kw_px) / kw_px, below = round(t->below * kw_px) / kw_px, high = (double)line_height / 64;
        NSUInteger count = t->lines.count;
        if (most > 0 && (NSUInteger)most < count) count = (NSUInteger)most;
        for (NSUInteger i = 0; i < count; i++) {
            CTLineRef l = (__bridge CTLineRef)t->lines[i];
            CTLineRef cut = NULL;
            double room = (double)w / 64, wide = kw_width_of(l);
            bool is_last = most > 0 && i + 1 == count && count < t->lines.count;
            if ((has_ellipsis && wide > room + 0.02) || is_last) {
                NSMutableDictionary* how = [@{ (id)kCTFontAttributeName : (__bridge id)kw_font_of(kw_now), (id)kCTForegroundColorFromContextAttributeName : @YES } mutableCopy];
                NSString* rest = [t->text substringFromIndex:t->starts[i].unsignedIntegerValue];
                CTLineRef all = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc] initWithString:rest attributes:how]);
                CTLineRef dots = CTLineCreateWithAttributedString((__bridge CFAttributedStringRef)[[NSAttributedString alloc] initWithString:@"\u2026" attributes:how]);
                cut = CTLineCreateTruncatedLine(all, room, kCTLineTruncationEnd, dots);
                CFRelease(all);
                CFRelease(dots);
                if (cut) { l = cut; wide = kw_width_of(l); }
            }
            double left = align == 2 ? (room - wide) / 2 : align == 3 ? room - wide : 0;
            if (left < 0) left = 0;
            double top = (double)y / 64 + high * (double)i, base = top + floor((high - above - below) / 2 * kw_px) / kw_px + above;
            double px = ((double)x / 64 + left) * kw_px;
            if ((top + high + 20) * kw_px >= kw_clip.y && (top - 20) * kw_px <= kw_clip.w) {
                kw_draw_line(l, px, round(base * kw_px), color);
                CTFontRef font = kw_font_of(kw_now);
                double thick = MAX(round(CTFontGetUnderlineThickness(font) * kw_px), 1), size = (double)kw_now.size / 64;
                double ys[3] = { base - CTFontGetUnderlinePosition(font), base - size * 0.28, base - above };
                for (int k = 0; k < 3; k++) if (under >> k & 1) {
                    kw_shape* s = kw_add(SH_BOX);
                    s->box = (simd_float4){ (float)round(px), (float)round(ys[k] * kw_px), (float)round(wide * kw_px), (float)thick };
                    s->color = kw_rgba(color);
                }
            }
            if (cut) CFRelease(cut);
        }
    }
}

/* What is selected in such a text, or with `is_mark` a line under it, before the text itself is drawn.
   With `goes_on` the end of the last line is in there. */
void kw_select(const char* p, int64_t n, int64_t from, int64_t to, bool goes_on, bool is_mark, int64_t x, int64_t y, int64_t w, int64_t line_height, int64_t color) {
    @autoreleasepool {
        KWText* t = kw_text_of(p, n, kw_now, w);
        NSUInteger a = kw_bytes_to_chars(t->text, from), b = kw_bytes_to_chars(t->text, to), count = MAX(t->lines.count, 1);
        for (NSUInteger i = 0; i < count; i++) {
            bool is_last = i + 1 == count;
            NSUInteger start = t->lines.count ? kw_line_start(t, i) : 0, end = is_last ? t->text.length : kw_line_start(t, i + 1);
            if (b < start || a > end || (!is_last && a == end) || (i && b == start && !goes_on)) continue;
            double left = 0, right = 0;
            if (t->lines.count) {
                CTLineRef l = (__bridge CTLineRef)t->lines[i];
                left = CTLineGetOffsetForStringIndex(l, (CFIndex)MAX(a, start), NULL);
                right = CTLineGetOffsetForStringIndex(l, (CFIndex)MIN(b, end), NULL);
            }
            if (!is_mark && (is_last ? goes_on : b > end || (b == end && goes_on))) right = (double)w / 64;
            right = MIN(right, (double)w / 64);
            if (right <= left) continue;
            int64_t top = y + line_height * (int64_t)i;
            kw_next_radius = (simd_float4){ 0, 0, 0, 0 };
            kw_fill(x + (int64_t)llround(left * 64), is_mark ? top + line_height - 128 : top, (int64_t)llround((right - left) * 64), is_mark ? 64 : line_height, color, 0);
        }
    }
}

/* ---- Textures for layers. One that nobody needs any more is there for the next, and goes after a while. */
/* It also keeps what is in it: a layer that is the same in the next frame, only turned or faded
   otherwise, is not drawn again. `key` says what that is, or 0. */
@interface KWTarget : NSObject { @public id<MTLTexture> texture; bool is_used; int64_t last; uint64_t key; int w, h; }
@end
@implementation KWTarget
@end
static NSMutableArray<KWTarget*>* kw_targets;
static int64_t kw_frame_number;
static id<MTLTexture> kw_texture(int i) { return kw_targets[(NSUInteger)i]->texture; }
/* With `is_fine` it has more than 8 bits for a color, so that what is blurred has no steps. */
static int kw_take(NSUInteger w, NSUInteger h, bool is_fine) {
    MTLPixelFormat format = is_fine ? MTLPixelFormatRGBA16Float : MTLPixelFormatBGRA8Unorm;
    w = (MAX(w, 1) + 63) / 64 * 64;
    h = (MAX(h, 1) + 63) / 64 * 64;
    int best = -1;
    for (NSUInteger i = 0; i < kw_targets.count; i++) {
        KWTarget* t = kw_targets[i];
        if (t->is_used || !t->texture || (t->key && kw_frame_number - t->last < 2) || t->texture.pixelFormat != format || t->texture.width < w || t->texture.height < h || t->texture.width * t->texture.height > w * h * 2) continue;
        if (best < 0 || t->texture.width * t->texture.height < kw_texture(best).width * kw_texture(best).height) best = (int)i;
    }
    if (best < 0) {
        MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:format width:w height:h mipmapped:NO];
        d.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
        d.storageMode = MTLStorageModePrivate;
        for (NSUInteger i = 0; i < kw_targets.count && best < 0; i++) if (!kw_targets[i]->texture) best = (int)i;
        if (best < 0) { [kw_targets addObject:[KWTarget new]]; best = (int)kw_targets.count - 1; }
        kw_targets[(NSUInteger)best]->texture = [kw_device newTextureWithDescriptor:d];
        if (!kw_texture(best)) { fprintf(stderr, "error: the window has no memory for a picture of %lu x %lu\n", (unsigned long)w, (unsigned long)h); exit(2); }
    }
    kw_targets[(NSUInteger)best]->is_used = true;
    kw_targets[(NSUInteger)best]->key = 0;
    kw_targets[(NSUInteger)best]->last = kw_frame_number;
    return best;
}
static void kw_give_back(int i) { if (i >= 0) kw_targets[(NSUInteger)i]->is_used = false; }
static void kw_forget_targets(void) {
    kw_frame_number++;
    for (KWTarget* t in kw_targets) if (kw_frame_number - t->last > 120) t->texture = nil;
}

/* ---- Pictures. Each file is read and decoded by a queue, as large as it is shown, and its texture
   stays until others need the room. Where a comment says so, `kw_lock` is for what is below it. */
enum { PICTURE_SIDE = 8192, PICTURES_KEPT = 128 << 20, PICTURES_KNOWN = 20000 };
@interface KWPicture : NSObject {
@public
    NSString* path;                     /* or nil for bytes, which who draws it has */
    int64_t used;                       /* the last frame that drew it */
    /* With the lock: */
    int64_t wide, high;                 /* in pixels, or 0 as long as nobody knows */
    int64_t side;                       /* how long the longer side of the texture is */
    id<MTLTexture> texture;
    size_t size;
    struct timespec time;               /* when the file was written, and how long it was */
    off_t length;
    double looked;                      /* when somebody asked for that */
    bool is_busy, is_bad, is_watched;
}
@end
@implementation KWPicture
@end
static NSMutableDictionary<NSString*, KWPicture*>* kw_pictures;
static NSOperationQueue* kw_painters;
static int64_t kw_picture_frame;
static NSMutableArray<id<MTLTexture>>* kw_photos; /* what this frame shows, and at which shape */
static size_t* kw_photo_at;
static size_t kw_photo_room;
/* With the lock: */
static size_t kw_picture_bytes, kw_picture_most;
static int kw_picture_jobs;

static bool kw_is_settled(void) {
    pthread_mutex_lock(&kw_lock);
    bool is = !kw_picture_jobs && !kw_count && kw_waits;
    pthread_mutex_unlock(&kw_lock);
    return is;
}

/* Tells the program that a picture is there. One event is enough for many. */
static void kw_push_picture(void) {
    pthread_mutex_lock(&kw_lock);
    bool is_told = false;
    for (size_t i = 0; i < kw_count; i++) is_told |= kw_queue[i].kind == EV_PICTURE;
    pthread_mutex_unlock(&kw_lock);
    if (!is_told) kw_push((kw_event){ .kind = EV_PICTURE });
}

/* A texture with these pixels, each `BGRA` with the color times its alpha, and with smaller ones
   for when it is shown smaller. */
static id<MTLTexture> kw_texture_of(const void* pixels, size_t w, size_t h) {
    MTLTextureDescriptor* d = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:w height:h mipmapped:YES];
    id<MTLTexture> t = [kw_device newTextureWithDescriptor:d];
    [t replaceRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0 withBytes:pixels bytesPerRow:w * 4];
    if (t.mipmapLevelCount > 1) {
        id<MTLCommandBuffer> commands = [kw_commands commandBuffer];
        id<MTLBlitCommandEncoder> e = [commands blitCommandEncoder];
        [e generateMipmapsForTexture:t];
        [e endEncoding];
        [commands commit];
        [commands waitUntilCompleted];
    }
    return t;
}

static id<MTLTexture> kw_texture_from(CGImageRef image) {
    size_t w = CGImageGetWidth(image), h = CGImageGetHeight(image);
    if (!w || !h || w > 2 * PICTURE_SIDE || h > 2 * PICTURE_SIDE) return nil;
    void* pixels = calloc(w * h, 4);
    if (!pixels) return nil;
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(pixels, w, h, 8, w * 4, space, (CGBitmapInfo)kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little);
    CGContextDrawImage(c, CGRectMake(0, 0, (CGFloat)w, (CGFloat)h), image);
    CGContextRelease(c);
    CGColorSpaceRelease(space);
    id<MTLTexture> t = kw_texture_of(pixels, w, h);
    free(pixels);
    return t;
}

static int64_t kw_number_of(NSDictionary* d, CFStringRef key) { NSNumber* n = d[(__bridge NSString*)key]; return [n isKindOfClass:NSNumber.class] ? n.longLongValue : 0; }

/* Puts what is in the file or the bytes into `e`: how large it is, and with a `side` its texture,
   whose longer side is at most that. */
static void kw_load(KWPicture* e, NSData* bytes, int64_t side) {
    const char* why = NULL;
    struct stat s = { 0 };
    CGImageSourceRef source = NULL;
    NSDictionary* how = @{ (__bridge NSString*)kCGImageSourceShouldCache : @NO };
    if (bytes) {
        source = CGImageSourceCreateWithData((__bridge CFDataRef)bytes, (__bridge CFDictionaryRef)how);
    } else {
        const char* path = e->path.fileSystemRepresentation;
        /* Something else than a file could let this wait for ever. */
        int f = open(path, O_RDONLY | O_NONBLOCK | O_CLOEXEC);
        if (f < 0 || fstat(f, &s)) why = strerror(errno);
        else if (!S_ISREG(s.st_mode)) why = "it is no file";
        else source = CGImageSourceCreateWithURL((__bridge CFURLRef)[NSURL fileURLWithPath:e->path isDirectory:NO], (__bridge CFDictionaryRef)how);
        if (f >= 0) close(f);
        if (why) memset(&s, 0, sizeof s);
    }
    int64_t w = 0, h = 0;
    id<MTLTexture> texture = nil;
    if (source && CGImageSourceGetCount(source)) {
        size_t at = CGImageSourceGetPrimaryImageIndex(source);
        NSDictionary* about = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, at, NULL));
        w = kw_number_of(about, kCGImagePropertyPixelWidth);
        h = kw_number_of(about, kCGImagePropertyPixelHeight);
        /* Only photos are turned as the camera was, which is also what `std/ui/pictures.kr` says. */
        NSString* type = (__bridge NSString*)CGImageSourceGetType(source);
        bool turns = ![@[ @"public.png", @"com.compuserve.gif", @"org.webmproject.webp", @"public.webp" ] containsObject:type ?: @""];
        int64_t way = turns ? kw_number_of(about, kCGImagePropertyOrientation) : 1;
        int64_t longer = MIN(MAX(w, h), PICTURE_SIDE);
        side = MIN(side, longer);
        if (side > 0) {
            NSDictionary* small = @{ (__bridge NSString*)kCGImageSourceShouldCache : @NO, (__bridge NSString*)kCGImageSourceCreateThumbnailFromImageAlways : @YES,
                (__bridge NSString*)kCGImageSourceCreateThumbnailWithTransform : @(turns), (__bridge NSString*)kCGImageSourceThumbnailMaxPixelSize : @(side) };
            CGImageRef image = side == MAX(w, h) && way <= 1 ? CGImageSourceCreateImageAtIndex(source, at, (__bridge CFDictionaryRef)how) : CGImageSourceCreateThumbnailAtIndex(source, at, (__bridge CFDictionaryRef)small);
            if (image) texture = kw_texture_from(image);
            if (image) CGImageRelease(image);
        }
        if (way >= 5) { int64_t x = w; w = h; h = x; }
    }
    if (source) CFRelease(source);
    if (!why && (w <= 0 || h <= 0 || (side > 0 && !texture))) why = "it is no picture that this system knows";
    if (w > INT32_MAX || h > INT32_MAX) why = "it is too large";
    size_t size = texture.allocatedSize;
    pthread_mutex_lock(&kw_lock);
    bool is_new = true, is_said = false;
    if (why && e->texture) {
        /* While a program writes it again, the old one stays. */
        is_new = false;
    } else if (why) {
        is_said = !e->is_bad;
        is_new = false;
        e->is_bad = true;
    } else {
        e->is_bad = false;
        e->wide = w;
        e->high = h;
        if (texture) {
            kw_picture_bytes += size - e->size;
            kw_picture_most = MAX(kw_picture_most, kw_picture_bytes);
            e->texture = texture;
            e->size = size;
            e->side = side;
        }
    }
    e->time = s.st_mtimespec;
    e->length = s.st_size;
    e->is_busy = false;
    pthread_mutex_unlock(&kw_lock);
    if (is_said) fprintf(stderr, "cannot show the picture %s: %s\n", e->path ? e->path.UTF8String : "of a program", why);
    if (is_new) kw_push_picture();
    /* The event is there before it counts as done, for `kw_is_settled`. */
    pthread_mutex_lock(&kw_lock);
    kw_picture_jobs--;
    pthread_mutex_unlock(&kw_lock);
}

/* With the lock. */
static void kw_start_load(KWPicture* e, NSData* bytes, int64_t side) {
    e->is_busy = true;
    kw_picture_jobs++;
    [kw_painters addOperationWithBlock:^{ kw_load(e, bytes, side); }];
}

/* With the lock: whether the file is another one by now is asked some time later, at most four times in
   a second and only while it is shown. */
static void kw_watch(KWPicture* e) {
    if (!e->path || e->is_watched) return;
    e->is_watched = true;
    double wait = MIN(MAX(e->looked + 0.25 - CACurrentMediaTime(), 0), 0.25);
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(wait * NSEC_PER_SEC)), dispatch_get_global_queue(QOS_CLASS_UTILITY, 0), ^{
        struct stat s;
        if (stat(e->path.fileSystemRepresentation, &s) || !S_ISREG(s.st_mode)) memset(&s, 0, sizeof s);
        pthread_mutex_lock(&kw_lock);
        e->looked = CACurrentMediaTime();
        e->is_watched = false;
        bool is_other = s.st_mtimespec.tv_sec != e->time.tv_sec || s.st_mtimespec.tv_nsec != e->time.tv_nsec || s.st_size != e->length;
        if (is_other && !e->is_busy) kw_start_load(e, nil, e->side);
        pthread_mutex_unlock(&kw_lock);
    });
}

static KWPicture* kw_picture_of(const char* p, int64_t n, int64_t ident) {
    NSString* key = ident ? [NSString stringWithFormat:@"\n%lld", ident] : [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSISOLatin1StringEncoding];
    KWPicture* e = kw_pictures[key];
    if (!e) {
        e = [KWPicture new];
        if (!ident) e->path = key;
        e->used = kw_picture_frame;
        kw_pictures[key] = e;
    }
    return e;
}

/* The path of a file, or with an `ident` its bytes: how wide it is times 2^32, and how high, or 0
   until an event says that somebody knows. */
int64_t kw_picture_size(const char* p, int64_t n, int64_t ident) {
    if (!n) return 0;
    @autoreleasepool {
        KWPicture* e = kw_picture_of(p, n, ident);
        pthread_mutex_lock(&kw_lock);
        if (!e->wide && !e->is_bad && !e->is_busy) kw_start_load(e, ident ? [NSData dataWithBytes:p length:(NSUInteger)n] : nil, 0);
        int64_t size = e->wide << 32 | e->high;
        pthread_mutex_unlock(&kw_lock);
        return size;
    }
}

/* Draws `t` into `whole`, but only what is within `room`, whose corners are round. */
/* Which picture a shape shows. */
static uint64_t kw_photo_key(size_t shape) {
    for (NSUInteger i = 0; i < kw_photos.count; i++) if (kw_photo_at[i] == shape) return (uint64_t)kw_photos[i].label.longLongValue;
    return 0;
}

static void kw_photo(id<MTLTexture> t, simd_float4 whole, simd_float4 room, simd_float4 radius) {
    float x = fmaxf(whole.x, room.x), y = fmaxf(whole.y, room.y), r = fminf(whole.x + whole.z, room.x + room.z), b = fminf(whole.y + whole.w, room.y + room.w);
    if (r <= x || b <= y) return;
    if (kw_photos.count == kw_photo_room) {
        kw_photo_room = kw_photo_room ? kw_photo_room * 2 : 64;
        kw_photo_at = realloc(kw_photo_at, kw_photo_room * sizeof *kw_photo_at);
        if (!kw_photo_at) abort();
    }
    /* An address can come back with another picture. */
    static int64_t number;
    if (!t.label) t.label = [NSString stringWithFormat:@"%lld", ++number];
    kw_photo_at[kw_photos.count] = kw_shape_count;
    [kw_photos addObject:t];
    kw_shape* s = kw_add(SH_PHOTO);
    s->box = (simd_float4){ x, y, r - x, b - y };
    s->uv = (simd_float4){ (x - whole.x) / whole.z, (y - whole.y) / whole.w, (r - whole.x) / whole.z, (b - whole.y) / whole.w };
    s->sides[0] = room;
    s->radius = kw_corners(radius, room);
    s->color.w = kw_opacity;
}

/* A picture that is `wide` and `high`, of which can be seen what is in the box `x` `y` `w` `h`. That
   has the corners that were said before. */
void kw_picture(const char* p, int64_t n, int64_t ident, int64_t x, int64_t y, int64_t w, int64_t h, int64_t left, int64_t top, int64_t wide, int64_t high) {
    if (!n) return;
    @autoreleasepool {
        KWPicture* e = kw_picture_of(p, n, ident);
        e->used = kw_picture_frame;
        simd_float4 whole = kw_box(left, top, wide, high), room = kw_box(x, y, w, h);
        /* One size for many, so that not each step of a window that gets larger decodes it again. */
        int64_t side = 64;
        while ((float)side < fmaxf(whole.z, whole.w) && side < PICTURE_SIDE) side *= 2;
        bool is_seen = whole.z >= 1 && whole.w >= 1 && room.z >= 1 && room.w >= 1;
        pthread_mutex_lock(&kw_lock);
        kw_watch(e);
        id<MTLTexture> t = e->texture;
        bool is_small = e->side < MIN(side, e->wide ? MIN(MAX(e->wide, e->high), PICTURE_SIDE) : side);
        if (is_seen && is_small && !e->is_busy && !e->is_bad) kw_start_load(e, ident ? [NSData dataWithBytes:p length:(NSUInteger)n] : nil, side);
        pthread_mutex_unlock(&kw_lock);
        if (is_seen && t) kw_photo(t, whole, room, kw_next_radius);
    }
}

/* Between two frames: pictures that were not shown for a while go, the oldest first, when all
   together have too much. */
static void kw_drop_pictures(void) {
    pthread_mutex_lock(&kw_lock);
    bool is_full = kw_picture_bytes > PICTURES_KEPT;
    pthread_mutex_unlock(&kw_lock);
    if (!is_full && kw_pictures.count <= PICTURES_KNOWN) return;
    NSArray<NSString*>* keys = [kw_pictures keysSortedByValueUsingComparator:^(KWPicture* a, KWPicture* b) { return a->used < b->used ? NSOrderedAscending : a->used > b->used ? NSOrderedDescending : NSOrderedSame; }];
    pthread_mutex_lock(&kw_lock);
    for (NSString* key in keys) {
        KWPicture* e = kw_pictures[key];
        bool is_known_too_long = kw_pictures.count > PICTURES_KNOWN;
        if (e->used >= kw_picture_frame - 2 || (kw_picture_bytes <= PICTURES_KEPT && !is_known_too_long)) break;
        if (e->is_busy) continue;
        kw_picture_bytes -= e->size;
        e->size = 0;
        e->side = 0;
        e->texture = nil;
        if (is_known_too_long) [kw_pictures removeObjectForKey:key];
    }
    pthread_mutex_unlock(&kw_lock);
}

/* The shapes from `from` on and before `to`. Each photo has a texture of its own, so there it begins anew. */
static void kw_draw_shapes(id<MTLRenderCommandEncoder> e, size_t from, size_t to) {
    size_t start = from;
    [e setFragmentTexture:kw_sheets[1].texture atIndex:2];
    for (NSUInteger i = 0; i <= kw_photos.count; i++) {
        size_t at = i < kw_photos.count ? kw_photo_at[i] : to;
        if (at < from) continue;
        if (at > to) at = to;
        if (at > start) [e drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4 instanceCount:at - start baseInstance:start];
        if (at == to) return;
        [e setFragmentTexture:kw_photos[i] atIndex:2];
        start = at;
    }
}

/* ---- Icons: numbers as `src/ui/svg.rs` writes them. */
static int64_t* kw_icon_numbers;
static size_t* kw_icon_at;              /* where each begins, behind how many it has */
static int64_t kw_icon_count;
void kw_icons(const char* p, int64_t n) {
    size_t count = 1;
    for (int64_t i = 0; i < n; i++) count += p[i] == ' ';
    char* text = strndup(p, (size_t)n);
    kw_icon_numbers = malloc(count * sizeof *kw_icon_numbers);
    if (!text || !kw_icon_numbers) abort();
    char* at = text;
    for (size_t i = 0; i < count; i++) kw_icon_numbers[i] = strtoll(at, &at, 10);
    free(text);
    kw_icon_count = kw_icon_numbers[0];
    kw_icon_at = calloc((size_t)kw_icon_count + 1, sizeof *kw_icon_at);
    if (!kw_icon_at) abort();
    size_t next = 1;
    for (int64_t i = 0; i < kw_icon_count; i++) { kw_icon_at[i] = next + 1; next += (size_t)kw_icon_numbers[next] + 1; }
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

/* As large as there is room, in the middle of the box, on whole pixels. */
void kw_icon(int64_t icon, int64_t x, int64_t y, int64_t w, int64_t h, int64_t color) {
    if (icon < 0 || icon >= kw_icon_count) return;
    const int64_t* v = kw_icon_numbers + kw_icon_at[icon];
    simd_float4 room = kw_box(x, y, w, h);
    float by = fminf(room.z / (float)v[0], room.w / (float)v[1]);
    float wide = roundf((float)v[0] * by), high = roundf((float)v[1] * by);
    if (!(wide >= 1 && high >= 1)) return;
    simd_float4 box = { room.x + roundf((room.z - wide) / 2), room.y + roundf((room.w - high) / 2), wide, high };
    if (box.y > kw_clip.w || box.y + high < kw_clip.y || box.x > kw_clip.z || box.x + wide < kw_clip.x) return;
    bool has_color = v[2];
    @autoreleasepool {
        /* A large one has a texture for itself, or a few of them would fill the sheet. */
        if (wide > 512 || high > 512) {
            float less = fminf(1, PICTURE_SIDE / fmaxf(wide, high));
            size_t pw = (size_t)MAX(wide * less, 1), ph = (size_t)MAX(high * less, 1);
            NSString* key = [NSString stringWithFormat:@"\n%lld %zu %zu %llx", icon, pw, ph, color];
            KWPicture* e = kw_pictures[key];
            if (!e) { e = [KWPicture new]; kw_pictures[key] = e; }
            e->used = kw_picture_frame;
            pthread_mutex_lock(&kw_lock);
            id<MTLTexture> t = e->texture;
            pthread_mutex_unlock(&kw_lock);
            if (!t) {
                void* pixels = calloc(pw * ph, 4);
                if (!pixels) return;
                CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
                CGContextRef c = CGBitmapContextCreate(pixels, pw, ph, 8, pw * 4, space, (CGBitmapInfo)kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little);
                kw_draw_icon(c, v, (double)pw, (double)ph, color);
                CGContextRelease(c);
                CGColorSpaceRelease(space);
                t = kw_texture_of(pixels, pw, ph);
                free(pixels);
                pthread_mutex_lock(&kw_lock);
                e->texture = t;
                e->size = t.allocatedSize;
                kw_picture_bytes += e->size;
                kw_picture_most = MAX(kw_picture_most, kw_picture_bytes);
                pthread_mutex_unlock(&kw_lock);
            }
            kw_photo(t, box, box, (simd_float4){ 0, 0, 0, 0 });
            return;
        }
        /* An odd number, which is no font. One with colors of its own is another one for each color of the text. */
        uint64_t key[2] = { (has_color ? (uint64_t)color << 32 : 0) | (uint64_t)icon << 1 | 1, (uint64_t)wide << 32 | (uint64_t)high };
        size_t at = kw_slot(key);
        if (!kw_glyphs[at].is_used) {
            int iw = (int)wide, ih = (int)high;
            kw_sheet* sheet = &kw_sheets[has_color];
            if (sheet->x + iw > SHEET) { sheet->x = 0; sheet->y += sheet->high; sheet->high = 0; }
            if (sheet->y + ih > SHEET) { kw_is_full = true; return; }
            int each = has_color ? 4 : 1;
            uint8_t* pixels = calloc((size_t)(iw * ih), (size_t)each);
            if (!pixels) abort();
            CGColorSpaceRef space = has_color ? CGColorSpaceCreateWithName(kCGColorSpaceSRGB) : NULL;
            CGContextRef c = has_color ? CGBitmapContextCreate(pixels, (size_t)iw, (size_t)ih, 8, (size_t)(iw * 4), space, (CGBitmapInfo)kCGImageAlphaPremultipliedFirst | kCGBitmapByteOrder32Little)
                                       : CGBitmapContextCreate(pixels, (size_t)iw, (size_t)ih, 8, (size_t)iw, NULL, (CGBitmapInfo)kCGImageAlphaOnly);
            kw_draw_icon(c, v, iw, ih, has_color ? color : 0xff);
            [sheet->texture replaceRegion:MTLRegionMake2D((NSUInteger)sheet->x, (NSUInteger)sheet->y, (NSUInteger)iw, (NSUInteger)ih) mipmapLevel:0 withBytes:pixels bytesPerRow:(NSUInteger)(iw * each)];
            CGContextRelease(c);
            if (space) CGColorSpaceRelease(space);
            free(pixels);
            at = kw_new_slot(key);
            kw_glyphs[at] = (kw_glyph){ .key = { key[0], key[1] }, .w = wide, .h = high, .u = sheet->x, .v = sheet->y, .has_color = has_color, .is_used = true };
            kw_glyph_count++;
            sheet->x += iw;
            if (ih > sheet->high) sheet->high = ih;
        }
        kw_glyph* g = &kw_glyphs[at];
        kw_shape* s = kw_add(has_color ? SH_PICTURE : SH_GLYPH);
        s->box = box;
        s->color = kw_rgba(has_color ? 0xffffffff : color);
        s->uv = (simd_float4){ g->u, g->v, g->u + g->w, g->v + g->h } / SHEET;
    }
}

/* ---- Frames. */
/* A part of a texture. */
typedef struct { int texture; int w, h; } kw_image;
static simd_float4 kw_part(id<MTLTexture> t, simd_float4 box) { float w = t.width, h = t.height; return box / (simd_float4){ w, h, w, h }; }

/* Draws `from`, or its part `uv`, over the first pixels of `to`. */
static void kw_pass(id<MTLCommandBuffer> c, id<MTLTexture> from, simd_float4 uv, id<MTLTexture> shade, kw_image to, simd_float4 more, simd_float4 radius, const kw_filter* filters, int count) {
    kw_put s = { .matrix = matrix_identity_float4x4, .box = { 0, 0, to.w, to.h }, .uv = uv, .view = { 0, 0, to.w, to.h }, .more = more, .radius = radius };
    float x = 0.5f / from.width, y = 0.5f / from.height;
    s.clip = (simd_float4){ uv.x + x, uv.y + y, uv.z - x, uv.w - y };
    if (more.x == 0) s.radius.x = count;
    for (int i = 0; i < count; i++) s.filters[i] = filters[i];
    MTLRenderPassDescriptor* pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = kw_texture(to.texture);
    pass.colorAttachments[0].loadAction = MTLLoadActionClear;
    pass.colorAttachments[0].clearColor = MTLClearColorMake(0, 0, 0, 0);
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    id<MTLRenderCommandEncoder> e = [c renderCommandEncoderWithDescriptor:pass];
    [e setViewport:(MTLViewport){ 0, 0, to.w, to.h, 0, 1 }];
    [e setRenderPipelineState:kw_texture(to.texture).pixelFormat == MTLPixelFormatRGBA16Float ? kw_fine_pipeline : kw_pass_pipeline];
    [e setVertexBytes:&s length:sizeof s atIndex:0];
    [e setFragmentBytes:&s length:sizeof s atIndex:0];
    [e setFragmentTexture:from atIndex:0];
    [e setFragmentTexture:shade ?: from atIndex:1];
    [e drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4];
    [e endEncoding];
}

/* `from` blurred, where `w` and `h` are the size of its part `uv`. A wide blur is done in a smaller
   picture, which nobody can see in the end. */
static kw_image kw_blurred(id<MTLCommandBuffer> c, id<MTLTexture> from, simd_float4 uv, int w, int h, float sigma) {
    kw_image a = { -1, w, h };
    while (sigma > 5 && a.w > 8 && a.h > 8) {
        kw_image b = { kw_take((NSUInteger)(a.w + 1) / 2, (NSUInteger)(a.h + 1) / 2, true), (a.w + 1) / 2, (a.h + 1) / 2 };
        kw_pass(c, a.texture < 0 ? from : kw_texture(a.texture), uv, nil, b, (simd_float4){ 0, 0, 0, 0 }, (simd_float4){ 0, 0, 0, 0 }, NULL, 0);
        kw_give_back(a.texture);
        a = b;
        uv = kw_part(kw_texture(a.texture), (simd_float4){ 0, 0, a.w, a.h });
        sigma /= 2;
    }
    for (int i = 0; i < 2; i++) {
        id<MTLTexture> t = a.texture < 0 ? from : kw_texture(a.texture);
        kw_image b = { kw_take((NSUInteger)a.w, (NSUInteger)a.h, true), a.w, a.h };
        kw_pass(c, t, uv, nil, b, (simd_float4){ 1, i ? 0 : 1.0f / t.width, i ? 1.0f / t.height : 0, fmaxf(sigma, 0.05f) }, (simd_float4){ 0, 0, 0, 0 }, NULL, 0);
        kw_give_back(a.texture);
        a = b;
        uv = kw_part(kw_texture(a.texture), (simd_float4){ 0, 0, a.w, a.h });
    }
    return a;
}

/* Does what `filters` say with the first pixels of a texture, and gives that back. Colors that are
   changed last are left for who puts it down: these are the filters from `pending` on. */
static kw_image kw_filtered(id<MTLCommandBuffer> c, kw_image a, const kw_filter* filters, int count, float px, int* pending) {
    int w = a.w, h = a.h, from = 0;
    for (int i = 0; i < count; i++) {
        int kind = (int)filters[i].what.x;
        if (kind != 1 && kind != 10) continue;
        simd_float4 uv = kw_part(kw_texture(a.texture), (simd_float4){ 0, 0, a.w, a.h });
        if (i > from || (kind == 10 && a.w != w)) {
            kw_image b = { kw_take((NSUInteger)w, (NSUInteger)h, true), w, h };
            kw_pass(c, kw_texture(a.texture), uv, nil, b, (simd_float4){ 0, 0, 0, 0 }, (simd_float4){ 0, 0, 0, 0 }, filters + from, i - from);
            kw_give_back(a.texture);
            a = b;
            uv = kw_part(kw_texture(a.texture), (simd_float4){ 0, 0, a.w, a.h });
        }
        from = i + 1;
        float sigma = filters[i].what.y * px * (float)a.w / w;
        kw_image b = kw_blurred(c, kw_texture(a.texture), uv, a.w, a.h, sigma);
        if (kind == 10) {
            kw_image out = { kw_take((NSUInteger)w, (NSUInteger)h, true), w, h };
            id<MTLTexture> t = kw_texture(a.texture);
            simd_float4 part = kw_part(kw_texture(b.texture), (simd_float4){ 0, 0, b.w, b.h });
            kw_pass(c, t, uv, kw_texture(b.texture), out, (simd_float4){ 2, filters[i].what.z * px / t.width, filters[i].what.w * px / t.height, 0 }, part, filters + i, 1);
            kw_give_back(b.texture);
            b = out;
        }
        kw_give_back(a.texture);
        a = b;
    }
    *pending = from;
    return a;
}

static id<MTLRenderCommandEncoder> kw_encoder(id<MTLCommandBuffer> c, id<MTLTexture> target, const MTLClearColor* clear) {
    MTLRenderPassDescriptor* pass = [MTLRenderPassDescriptor renderPassDescriptor];
    pass.colorAttachments[0].texture = target;
    pass.colorAttachments[0].loadAction = clear ? MTLLoadActionClear : MTLLoadActionLoad;
    if (clear) pass.colorAttachments[0].clearColor = *clear;
    pass.colorAttachments[0].storeAction = MTLStoreActionStore;
    return [c renderCommandEncoderWithDescriptor:pass];
}

static void kw_put_down(id<MTLRenderCommandEncoder> e, id<MTLRenderPipelineState> how, const kw_put* s, id<MTLTexture> t) {
    [e setRenderPipelineState:how];
    [e setVertexBytes:s length:sizeof *s atIndex:0];
    [e setFragmentBytes:s length:sizeof *s atIndex:0];
    [e setFragmentTexture:t atIndex:0];
    [e drawPrimitives:MTLPrimitiveTypeTriangleStrip vertexStart:0 vertexCount:4];
}

/* A number for all that layer `i` draws, or 0 when that depends on what is behind it. */
static uint64_t kw_mixed(uint64_t h, const void* p, size_t n) {
    const uint32_t* w = p;
    for (size_t i = 0; i < n / 4; i++) { h = (h ^ w[i]) * 0x9E3779B97F4A7C15ull; h ^= h >> 32; }
    return h;
}
static uint64_t kw_key(int i) {
    kw_layer_of* l = &kw_layers[i];
    uint64_t h = kw_mixed(1469598103934665603ull, &l->box, sizeof l->box);
    float px = (float)l->px;
    h = kw_mixed(kw_mixed(h, &px, sizeof px), l->filters, (size_t)l->filter_count * sizeof *l->filters);
    for (size_t k = 0; k < l->ops.count; k++) {
        kw_op o = l->ops.all[k];
        if (o.kind == OP_GLASS) return 0;
        if (o.kind == OP_LAYER) {
            kw_layer_of* c = &kw_layers[o.at];
            uint64_t in = kw_key((int)o.at);
            if (!in) return 0;
            h = kw_mixed(kw_mixed(kw_mixed(kw_mixed(h, &in, sizeof in), &c->matrix, sizeof c->matrix), &c->clip, 2 * sizeof c->clip), &c->opacity, sizeof c->opacity);
            continue;
        }
        for (size_t j = o.at; j < o.at + o.count; j++) {
            /* Where the colors of a gradient are in this frame says nothing, but they do. */
            kw_shape s = kw_shapes[j];
            size_t from = (size_t)s.from.x, count = s.more.x == SH_GRADIENT || s.more.x == SH_RADIAL ? (size_t)s.more.w : 0;
            s.from.x = 0;
            h = kw_mixed(kw_mixed(h, &s, sizeof s), kw_stops + from, count * sizeof *kw_stops);
            if (s.more.x == SH_PHOTO) { uint64_t t = kw_photo_key(j); h = kw_mixed(h, &t, sizeof t); }
        }
    }
    return h ? h : 1;
}

static id<MTLBuffer> kw_stop_now;
/* Draws layer `i` into `target`, whose first pixel is at `x`, `y` of the layer. */
static void kw_encode(id<MTLCommandBuffer> c, int i, id<MTLTexture> target, float x, float y, float w, float h, MTLClearColor clear, id<MTLBuffer> shapes) {
    kw_layer_of* l = &kw_layers[i];
    /* First what is put into it, so that it is drawn in as few passes as can be. */
    for (size_t k = 0; k < l->ops.count; k++) {
        if (l->ops.all[k].kind != OP_LAYER) continue;
        kw_layer_of* o = &kw_layers[l->ops.all[k].at];
        /* No texture can be larger. What is beyond that is left out. */
        o->box.z = fminf(o->box.z, o->box.x + MOST_PIXELS);
        o->box.w = fminf(o->box.w, o->box.y + MOST_PIXELS);
        kw_image a = { 0, (int)(o->box.z - o->box.x), (int)(o->box.w - o->box.y) };
        uint64_t key = kw_key((int)l->ops.all[k].at);
        int kept = -1;
        for (NSUInteger j = 0; key && j < kw_targets.count; j++) if (kw_targets[j]->key == key && !kw_targets[j]->is_used && kw_targets[j]->texture) kept = (int)j;
        if (kept >= 0) {
            KWTarget* t = kw_targets[(NSUInteger)kept];
            t->is_used = true;
            t->last = kw_frame_number;
            o->pending = o->filter_count;
            while (o->pending > 0 && o->filters[o->pending - 1].what.x != 1 && o->filters[o->pending - 1].what.x != 10) o->pending--;
            o->texture = kept;
            o->uv = kw_part(t->texture, (simd_float4){ 0, 0, t->w, t->h });
            continue;
        }
        a.texture = kw_take((NSUInteger)a.w, (NSUInteger)a.h, false);
        kw_encode(c, (int)l->ops.all[k].at, kw_texture(a.texture), o->box.x, o->box.y, a.w, a.h, MTLClearColorMake(0, 0, 0, 0), shapes);
        a = kw_filtered(c, a, o->filters, o->filter_count, (float)o->px, &o->pending);
        o->texture = a.texture;
        kw_targets[(NSUInteger)a.texture]->key = key;
        kw_targets[(NSUInteger)a.texture]->w = a.w;
        kw_targets[(NSUInteger)a.texture]->h = a.h;
        o->uv = kw_part(kw_texture(a.texture), (simd_float4){ 0, 0, a.w, a.h });
    }
    simd_float4 view = { x, y, w, h };
    id<MTLRenderCommandEncoder> e = kw_encoder(c, target, &clear);
    [e setViewport:(MTLViewport){ 0, 0, w, h, 0, 1 }];
    for (size_t k = 0; k < l->ops.count; k++) {
        kw_op o = l->ops.all[k];
        if (o.kind == OP_DRAW) {
            [e setRenderPipelineState:kw_pipeline];
            [e setVertexBuffer:shapes offset:0 atIndex:0];
            [e setVertexBytes:&view length:sizeof view atIndex:1];
            [e setFragmentBuffer:shapes offset:0 atIndex:0];
            [e setFragmentBuffer:kw_stop_now offset:0 atIndex:1];
            [e setFragmentTexture:kw_sheets[0].texture atIndex:0];
            [e setFragmentTexture:kw_sheets[1].texture atIndex:1];
            kw_draw_shapes(e, o.at, o.at + o.count);
        } else if (o.kind == OP_LAYER) {
            kw_layer_of* n = &kw_layers[o.at];
            kw_put s = { .matrix = n->matrix, .box = n->box, .uv = n->uv, .view = view, .clip = n->clip, .clip_radius = n->clip_radius, .more = { n->opacity, n->filter_count - n->pending, 0, 0 } };
            memcpy(s.filters, n->filters + n->pending, (size_t)(n->filter_count - n->pending) * sizeof *s.filters);
            kw_put_down(e, kw_put_pipeline, &s, kw_texture(n->texture));
            kw_give_back(n->texture);
            n->texture = -1;
        } else {
            kw_pane* g = &kw_panes[o.at];
            /* What can be seen through it, with as much around it as the blur needs. */
            float more = 2 + g->bend;
            for (int j = 0; j < g->filter_count; j++) if (g->filters[j].what.x == 1) more += ceilf(g->filters[j].what.y * 3 * (float)l->px);
            simd_float4 b = kw_within((simd_float4){ g->seen.x - more, g->seen.y - more, g->seen.z + more, g->seen.w + more }, (simd_float4){ x, y, x + w, y + h });
            b = (simd_float4){ floorf(b.x), floorf(b.y), ceilf(b.z), ceilf(b.w) };
            if (b.x >= b.z || b.y >= b.w) continue;
            [e endEncoding];
            kw_image a = { 0, (int)(b.z - b.x), (int)(b.w - b.y) };
            a.texture = kw_take((NSUInteger)a.w, (NSUInteger)a.h, false);
            kw_pass(c, target, kw_part(target, (simd_float4){ b.x - x, b.y - y, b.z - x, b.w - y }), nil, a, (simd_float4){ 0, 0, 0, 0 }, (simd_float4){ 0, 0, 0, 0 }, NULL, 0);
            int pending = 0;
            a = kw_filtered(c, a, g->filters, g->filter_count, (float)l->px, &pending);
            e = kw_encoder(c, target, NULL);
            [e setViewport:(MTLViewport){ 0, 0, w, h, 0, 1 }];
            simd_float4 all = kw_part(kw_texture(a.texture), (simd_float4){ 0, 0, a.w, a.h });
            simd_float2 per = { all.z / (b.z - b.x), all.w / (b.w - b.y) };
            kw_put s = { .matrix = g->matrix, .box = g->box, .view = view, .clip = g->clip, .clip_radius = g->clip_radius, .more = { 1, g->filter_count - pending, g->bend, (float)l->px }, .radius = g->radius };
            /* From places in the layer to those in the texture. */
            s.uv = (simd_float4){ b.x, b.y, per.x, per.y };
            /* Behind that is what was in the texture before. */
            s.last = (simd_float4){ all.z - 0.5f / kw_texture(a.texture).width, all.w - 0.5f / kw_texture(a.texture).height, 0, 0 };
            memcpy(s.filters, g->filters + pending, (size_t)(g->filter_count - pending) * sizeof *s.filters);
            kw_put_down(e, kw_glass_pipeline, &s, kw_texture(a.texture));
            kw_give_back(a.texture);
        }
    }
    [e endEncoding];
}

static void kw_prepare(void) {
    NSError* why = nil;
    id<MTLLibrary> lib = [kw_device newLibraryWithSource:kw_shader options:nil error:&why];
    if (!lib) { fprintf(stderr, "error: the window cannot draw: %s\n", why.localizedDescription.UTF8String); exit(2); }
    MTLRenderPipelineDescriptor* d = [MTLRenderPipelineDescriptor new];
    d.vertexFunction = [lib newFunctionWithName:@"kw_vertex"];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_fragment"];
    d.colorAttachments[0].pixelFormat = MTLPixelFormatBGRA8Unorm;
    d.colorAttachments[0].blendingEnabled = YES;
    d.colorAttachments[0].sourceRGBBlendFactor = MTLBlendFactorOne;
    d.colorAttachments[0].sourceAlphaBlendFactor = MTLBlendFactorOne;
    d.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    d.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSourceAlpha;
    kw_pipeline = [kw_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.vertexFunction = [lib newFunctionWithName:@"kw_put_vertex"];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_put_fragment"];
    if (kw_pipeline) kw_put_pipeline = [kw_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_glass_fragment"];
    d.colorAttachments[0].destinationRGBBlendFactor = MTLBlendFactorOneMinusSource1Color;
    d.colorAttachments[0].destinationAlphaBlendFactor = MTLBlendFactorOneMinusSource1Alpha;
    if (kw_put_pipeline) kw_glass_pipeline = [kw_device newRenderPipelineStateWithDescriptor:d error:&why];
    d.fragmentFunction = [lib newFunctionWithName:@"kw_pass_fragment"];
    d.colorAttachments[0].blendingEnabled = NO;
    if (kw_glass_pipeline) kw_pass_pipeline = [kw_device newRenderPipelineStateWithDescriptor:d error:&why];
    kw_targets = [NSMutableArray new];
    d.colorAttachments[0].pixelFormat = MTLPixelFormatRGBA16Float;
    if (kw_pass_pipeline) kw_fine_pipeline = [kw_device newRenderPipelineStateWithDescriptor:d error:&why];
    if (!kw_fine_pipeline) { fprintf(stderr, "error: the window cannot draw: %s\n", why.localizedDescription.UTF8String); exit(2); }
    for (int i = 0; i < 2; i++) {
        MTLTextureDescriptor* t = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:i ? MTLPixelFormatBGRA8Unorm : MTLPixelFormatR8Unorm width:SHEET height:SHEET mipmapped:NO];
        kw_sheets[i].texture = [kw_device newTextureWithDescriptor:t];
    }
    kw_glyph_room = 4096;
    kw_glyphs = calloc(kw_glyph_room, sizeof *kw_glyphs);
    if (!kw_glyphs) abort();
    kw_free_buffers = dispatch_semaphore_create(3);
    kw_fonts = [NSMutableDictionary new];
    kw_texts = [NSMutableDictionary new];
    kw_pictures = [NSMutableDictionary new];
    kw_photos = [NSMutableArray new];
    kw_painters = [NSOperationQueue new];
    kw_painters.maxConcurrentOperationCount = 4;
    kw_painters.qualityOfService = NSQualityOfServiceUserInitiated;
}

/* Starts a frame, and says how wide the window is. Its height is `kw_height`. */
void kw_begin(void) {
    pthread_mutex_lock(&kw_lock);
    kw_px = kw_scale;
    kw_frame_size = kw_asked_size;
    double w = kw_w, h = kw_h;
    pthread_mutex_unlock(&kw_lock);
    kw_shape_count = 0;
    kw_layer_count = kw_pane_count = kw_stop_count = kw_stop_start = 0;
    kw_in = kw_new_layer();
    kw_layers[0].px = kw_px;
    kw_next_count = 0;
    kw_has_matrix = false;
    kw_clip = (simd_float4){ 0, 0, (float)round(w * kw_px), (float)round(h * kw_px) };
    kw_clip_radius = (simd_float4){ 0, 0, 0, 0 };
    kw_clip_count = 0;
    kw_opacity = 1;
    kw_next_radius = (simd_float4){ 0, 0, 0, 0 };
    if (kw_is_full) { kw_forget_glyphs(); kw_is_full = false; }
    [kw_photos removeAllObjects];
    kw_picture_frame++;
    kw_drop_pictures();
}

static void kw_save(id<MTLTexture> t, const char* path) {
    NSUInteger w = t.width, h = t.height;
    NSBitmapImageRep* rep = [[NSBitmapImageRep alloc] initWithBitmapDataPlanes:NULL pixelsWide:(NSInteger)w pixelsHigh:(NSInteger)h bitsPerSample:8 samplesPerPixel:4 hasAlpha:YES isPlanar:NO colorSpaceName:NSDeviceRGBColorSpace bytesPerRow:(NSInteger)(w * 4) bitsPerPixel:32];
    [t getBytes:rep.bitmapData bytesPerRow:w * 4 fromRegion:MTLRegionMake2D(0, 0, w, h) mipmapLevel:0];
    uint8_t* p = rep.bitmapData;
    for (NSUInteger i = 0; i < w * h; i++) { uint8_t b = p[i * 4]; p[i * 4] = p[i * 4 + 2]; p[i * 4 + 2] = b; }
    [[rep representationUsingType:NSBitmapImageFileTypePNG properties:@{}] writeToFile:@(path) atomically:YES];
}

/* Shows the frame. Returns false when it has to be drawn again, since the letters did not fit
   on their sheets any more. `background` is behind everything. */
static void kw_time_frame(id<MTLCommandBuffer> c);
bool kw_end(int64_t background) {
    if (kw_is_full) return false;
    pthread_mutex_lock(&kw_lock);
    kw_frames_drawn++;
    pthread_mutex_unlock(&kw_lock);
    @autoreleasepool {
        dispatch_semaphore_wait(kw_free_buffers, DISPATCH_TIME_FOREVER);
        size_t bytes = MAX(kw_shape_count, 1) * sizeof *kw_shapes;
        id<MTLBuffer> buffer = kw_buffers[kw_turn];
        if (buffer.length < bytes) buffer = kw_buffers[kw_turn] = [kw_device newBufferWithLength:bytes * 2 options:MTLResourceStorageModeShared | MTLResourceCPUCacheModeWriteCombined];
        size_t stop_bytes = MAX(kw_stop_count, 1) * sizeof *kw_stops;
        if (kw_stop_buffers[kw_turn].length < stop_bytes) kw_stop_buffers[kw_turn] = [kw_device newBufferWithLength:stop_bytes * 2 options:MTLResourceStorageModeShared | MTLResourceCPUCacheModeWriteCombined];
        kw_stop_now = kw_stop_buffers[kw_turn];
        if (kw_stop_count) memcpy(kw_stop_now.contents, kw_stops, stop_bytes);
        kw_turn = (kw_turn + 1) % 3;
        memcpy(buffer.contents, kw_shapes, kw_shape_count * sizeof *kw_shapes);
        id<CAMetalDrawable> drawable = [kw_layer nextDrawable];
        id<MTLCommandBuffer> commands = [kw_commands commandBuffer];
        dispatch_semaphore_t done = kw_free_buffers;
        [commands addCompletedHandler:^(id<MTLCommandBuffer> c) { dispatch_semaphore_signal(done); }];
        id<MTLTexture> target = drawable.texture;
        if (kw_shot) {
            CGSize s = kw_layer.drawableSize;
            MTLTextureDescriptor* t = [MTLTextureDescriptor texture2DDescriptorWithPixelFormat:MTLPixelFormatBGRA8Unorm width:(NSUInteger)s.width height:(NSUInteger)s.height mipmapped:NO];
            t.usage = MTLTextureUsageRenderTarget | MTLTextureUsageShaderRead;
            t.storageMode = MTLStorageModeShared;
            target = [kw_device newTextureWithDescriptor:t];
        }
        if (target) {
            MTLClearColor clear = MTLClearColorMake((background >> 24 & 255) / 255.0, (background >> 16 & 255) / 255.0, (background >> 8 & 255) / 255.0, 1);
            if (!(background & 255)) clear = MTLClearColorMake(0, 0, 0, 0);
            /* What the window shows cannot be read again, so with glass the frame is made elsewhere. */
            bool has_glass = false;
            for (size_t i = 0; i < kw_layers[0].ops.count; i++) has_glass |= kw_layers[0].ops.all[i].kind == OP_GLASS;
            int own = has_glass && !kw_shot ? kw_take(target.width, target.height, false) : -1;
            kw_encode(commands, 0, own < 0 ? target : kw_texture(own), 0, 0, target.width, target.height, clear, buffer);
            if (own >= 0) {
                kw_put s = { .matrix = matrix_identity_float4x4, .box = { 0, 0, target.width, target.height }, .view = { 0, 0, target.width, target.height }, .clip = { 0, 0, target.width, target.height }, .more = { 1, 0, 0, 0 } };
                s.uv = kw_part(kw_texture(own), s.box);
                id<MTLRenderCommandEncoder> e = kw_encoder(commands, target, &clear);
                kw_put_down(e, kw_put_pipeline, &s, kw_texture(own));
                [e endEncoding];
                kw_give_back(own);
            }
            kw_forget_targets();
        }
        kw_time_frame(commands);
        [commands commit];
        if (kw_shot) {
            [commands waitUntilCompleted];
            kw_save(target, kw_shot);
            free(kw_shot);
            kw_shot = NULL;
            return true;
        }
        [commands waitUntilScheduled];
        pthread_mutex_lock(&kw_lock);
        bool is_new = kw_frame_size > kw_shown_size;
        if (is_new) {
            kw_shown_size = kw_frame_size;
            kw_waiting = drawable;
            pthread_cond_broadcast(&kw_drawn);
        }
        pthread_mutex_unlock(&kw_lock);
        /* Metal shows it with the size of the window. If nobody waited for it, it is shown now. */
        if (is_new) dispatch_async(dispatch_get_main_queue(), ^{
            pthread_mutex_lock(&kw_lock);
            id<CAMetalDrawable> d = kw_waiting;
            kw_waiting = nil;
            pthread_mutex_unlock(&kw_lock);
            [d present];
        });
        else if (kw_layer.presentsWithTransaction) dispatch_async(dispatch_get_main_queue(), ^{ [drawable present]; });
        else [drawable present];
    }
    return true;
}

/* ---- With KRAIT_UI_TIMES=1: how long frames took, said at the end. */
static double kw_since, *kw_cpu, *kw_gpu;
static size_t kw_frames, kw_gpu_frames;
static bool kw_is_timed;
static int kw_by_size(const void* a, const void* b) { double x = *(const double*)a, y = *(const double*)b; return x < y ? -1 : x > y; }
static void kw_say_times(void) {
    if (!kw_is_timed || !kw_frames) return;
    size_t n = kw_frames, g = kw_gpu_frames;
    qsort(kw_cpu, n, sizeof *kw_cpu, kw_by_size);
    qsort(kw_gpu, g, sizeof *kw_gpu, kw_by_size);
    fprintf(stderr, "%zu frames, from event to drawn: median %.2f ms, 99%% %.2f ms, most %.2f ms; GPU: median %.2f ms, most %.2f ms\n", n, kw_cpu[n / 2] * 1e3, kw_cpu[n * 99 / 100] * 1e3, kw_cpu[n - 1] * 1e3, g ? kw_gpu[g / 2] * 1e3 : 0, g ? kw_gpu[g - 1] * 1e3 : 0);
    pthread_mutex_lock(&kw_lock);
    if (kw_pictures.count) fprintf(stderr, "%zu pictures, their textures: %.2f MB, most %.2f MB\n", (size_t)kw_pictures.count, (double)kw_picture_bytes / 1048576, (double)kw_picture_most / 1048576);
    pthread_mutex_unlock(&kw_lock);
}

/* ---- What the program calls for events. */
static kw_event kw_e;
static bool kw_is_ended;
static void kw_time_frame(id<MTLCommandBuffer> c) {
    if (!kw_is_timed || kw_shot || kw_frames == 100000) return;
    if (kw_since > 0) kw_cpu[kw_frames++] = CACurrentMediaTime() - kw_since;
    kw_since = 0;
    [c addCompletedHandler:^(id<MTLCommandBuffer> d) { if (kw_gpu_frames < 100000) kw_gpu[kw_gpu_frames++] = d.GPUEndTime - d.GPUStartTime; }];
}
/* `call` is called once, from any thread, when an event comes or `kw_call` is; false if there
   is one already. */
bool kw_await(void (*call)(void)) {
    pthread_mutex_lock(&kw_lock);
    bool waits = !kw_count;
    if (waits) kw_waits = call;
    pthread_mutex_unlock(&kw_lock);
    return waits;
}
void kw_call(void) { pthread_mutex_lock(&kw_lock); kw_go_on(); }
/* Takes the next event and says what it is, or 0. */
int64_t kw_next(void) {
    free(kw_e.text);
    kw_e = (kw_event){ 0 };
    pthread_mutex_lock(&kw_lock);
    if (kw_count) {
        kw_e = kw_queue[0];
        memmove(kw_queue, kw_queue + 1, --kw_count * sizeof *kw_queue);
    }
    pthread_mutex_unlock(&kw_lock);
    if (kw_is_timed && kw_e.kind && kw_since == 0) kw_since = CACurrentMediaTime();
    if (kw_e.kind == EV_SHOT) kw_shot = strdup(kw_e.text);
    return kw_e.kind;
}
int64_t kw_event_x(void) { return (int64_t)llround(kw_e.x * 64); }
int64_t kw_event_y(void) { return (int64_t)llround(kw_e.y * 64); }
int64_t kw_event_key(void) { return kw_e.key; }
int64_t kw_event_mods(void) { return kw_e.mods; }
int64_t kw_event_clicks(void) { return kw_e.clicks; }
const char* kw_event_text(void) { return kw_e.text ? kw_e.text : ""; }
int64_t kw_width(void) { pthread_mutex_lock(&kw_lock); int64_t w = (int64_t)kw_w; pthread_mutex_unlock(&kw_lock); return w; }
int64_t kw_height(void) { pthread_mutex_lock(&kw_lock); int64_t h = (int64_t)kw_h; pthread_mutex_unlock(&kw_lock); return h; }
bool kw_dark(void) { pthread_mutex_lock(&kw_lock); bool d = kw_is_dark; pthread_mutex_unlock(&kw_lock); return d; }
bool kw_calm(void) { pthread_mutex_lock(&kw_lock); bool d = kw_less_motion; pthread_mutex_unlock(&kw_lock); return d; }

void kw_caret_is(int64_t x, int64_t y, int64_t w, int64_t h) {
    pthread_mutex_lock(&kw_lock);
    kw_caret = NSMakeRect((double)x / 64, (double)y / 64, (double)w / 64, (double)h / 64);
    pthread_mutex_unlock(&kw_lock);
}

/* What the Edit menu can offer. */
void kw_can(int64_t what) { pthread_mutex_lock(&kw_lock); kw_can_do = what; pthread_mutex_unlock(&kw_lock); }

/* The window goes with the pointer, which is down on something that does nothing else. */
void kw_drag(void) { dispatch_async(dispatch_get_main_queue(), ^{ if (kw_last_down && NSEvent.pressedMouseButtons & 1) [kw_window performWindowDragWithEvent:kw_last_down]; }); }

/* ---- Questions for the user that the system asks. The answer is an event with the same `number`. */
enum { ASK_OPEN = 1, ASK_FOLDER, ASK_SAVE, ASK_CONFIRM };
static void kw_answer(int64_t number, bool is_yes, NSString* text) { kw_push((kw_event){ .kind = EV_ANSWER, .key = number, .mods = is_yes, .text = strdup(text.UTF8String ?: "") }); }
static NSString* kw_string(const char* p, int64_t n) { return [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @""; }
/* `text` is a name to start with or an explanation, and `yes` and `no` are buttons. For files `yes` has the
   endings that they may have, with commas. */
void kw_ask(int64_t number, int64_t kind, const char* const parts[4], const int64_t lengths[4]) {
    @autoreleasepool {
        NSString* title = kw_string(parts[0], lengths[0]), *text = kw_string(parts[1], lengths[1]), *yes = kw_string(parts[2], lengths[2]), *no = kw_string(parts[3], lengths[3]);
        dispatch_async(dispatch_get_main_queue(), ^{
            if (getenv("KRAIT_UI_PLAY")) {
                printf("asks %s\n", title.UTF8String);
                kw_open_question = number;
                return;
            }
            if (kind == ASK_CONFIRM) {
                NSAlert* a = [NSAlert new];
                a.messageText = title;
                a.informativeText = text;
                [a addButtonWithTitle:yes];
                if (no.length) [a addButtonWithTitle:no].keyEquivalent = @"\033";
                [a beginSheetModalForWindow:kw_window completionHandler:^(NSModalResponse r) { kw_answer(number, r == NSAlertFirstButtonReturn, @""); }];
                return;
            }
            NSSavePanel* p = kind == ASK_SAVE ? [NSSavePanel savePanel] : [NSOpenPanel openPanel];
            p.message = title;
            NSMutableArray<UTType*>* types = [NSMutableArray new];
            for (NSString* one in [yes componentsSeparatedByString:@","]) {
                NSString* ending = [one stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@" ."]];
                UTType* t = ending.length ? [UTType typeWithFilenameExtension:ending] : nil;
                if (t) [types addObject:t];
            }
            if (types.count) p.allowedContentTypes = types;
            if (kind == ASK_SAVE) p.nameFieldStringValue = text;
            else {
                ((NSOpenPanel*)p).canChooseFiles = kind == ASK_OPEN;
                ((NSOpenPanel*)p).canChooseDirectories = kind == ASK_FOLDER;
                p.canCreateDirectories = kind == ASK_FOLDER;
            }
            [p beginSheetModalForWindow:kw_window completionHandler:^(NSModalResponse r) { kw_answer(number, r == NSModalResponseOK, r == NSModalResponseOK ? p.URL.path : @""); }];
        });
    }
}

/* Before the window opens: its smallest size, what one sees through it (1 frosted, 2 clear glass), and whether it has a bar with
   its title. */
void kw_options(int64_t least_w, int64_t least_h, int64_t glass, bool has_bar) {
    kw_how.least_w = (double)MAX(least_w, 1);
    kw_how.least_h = (double)MAX(least_h, 1);
    kw_how.glass = (int)glass;
    kw_how.has_bar = has_bar;
}

/* The time in microseconds, for what moves. A test can stop it, and let it go on by itself. */
static double kw_clock(void) {
    pthread_mutex_lock(&kw_lock);
    double t = kw_stopped_at;
    pthread_mutex_unlock(&kw_lock);
    return t > 0 ? t : CACurrentMediaTime();
}
int64_t kw_now_is(void) { return (int64_t)(kw_clock() * 1e6); }

/* From now on, or no more: an event for each frame that the screen shows. */
@interface KWTicker : NSObject
@end
@implementation KWTicker
- (void)tick:(id)link {
    pthread_mutex_lock(&kw_lock);
    bool has_one = false;
    for (size_t i = 0; i < kw_count; i++) has_one |= kw_queue[i].kind == EV_TICK;
    pthread_mutex_unlock(&kw_lock);
    if (!has_one) kw_push((kw_event){ .kind = EV_TICK });
}
@end
void kw_tick(bool on) {
    static bool is_on;
    if (on == is_on) return;
    is_on = on;
    dispatch_async(dispatch_get_main_queue(), ^{
        static KWTicker* ticker;
        static CADisplayLink* link;
        static NSTimer* timer;
        if (!ticker) ticker = [KWTicker new];
        [link invalidate];
        [timer invalidate];
        link = nil;
        timer = nil;
        if (!on) return;
        /* A window that nobody can see gets nothing from the screen. In a test it moves all the same. */
        if (getenv("KRAIT_UI_PLAY")) { if (kw_stopped_at <= 0) { timer = [NSTimer timerWithTimeInterval:1.0 / 120 target:ticker selector:@selector(tick:) userInfo:nil repeats:YES]; [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes]; } return; }
        link = [(NSView*)kw_view displayLinkWithTarget:ticker selector:@selector(tick:)];
        [link addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    });
}

/* The caret goes and comes from now on, or stays away. Not in a test, whose pictures would differ,
   unless it says `blink`. */
void kw_blink(bool on) {
    dispatch_async(dispatch_get_main_queue(), ^{
        static NSTimer* timer;
        if (timer && on) { timer.fireDate = [NSDate dateWithTimeIntervalSinceNow:0.53]; return; }
        [timer invalidate];
        timer = nil;
        if (!on || !kw_can_blink) return;
        timer = [NSTimer timerWithTimeInterval:0.53 repeats:YES block:^(NSTimer* t) { kw_push((kw_event){ .kind = EV_BLINK }); }];
        timer.tolerance = 0.05;
        [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
    });
}

void kw_cursor(int64_t c) {
    static int64_t last = -1;
    if (c == last) return;
    last = c;
    dispatch_async(dispatch_get_main_queue(), ^{
        NSCursor* all[] = { NSCursor.arrowCursor, NSCursor.pointingHandCursor, NSCursor.IBeamCursor, NSCursor.operationNotAllowedCursor, NSCursor.openHandCursor, NSCursor.closedHandCursor, NSCursor.openHandCursor, NSCursor.arrowCursor, NSCursor.resizeLeftRightCursor, NSCursor.resizeUpDownCursor, NSCursor.crosshairCursor };
        [(c >= 0 && c < 11 ? all[c] : NSCursor.arrowCursor) set];
    });
}

void kw_copy(const char* p, int64_t n) {
    @autoreleasepool {
        NSString* s = [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @"";
        dispatch_sync(dispatch_get_main_queue(), ^{ [kw_board() clearContents]; [kw_board() setString:s forType:NSPasteboardTypeString]; });
    }
}
const char* kw_paste(void) {
    static char* kept;
    free(kept);
    kept = NULL;
    dispatch_sync(dispatch_get_main_queue(), ^{ NSString* s = [kw_board() stringForType:NSPasteboardTypeString]; if (s) kept = strdup(s.UTF8String ?: ""); });
    return kept ? kept : "";
}

/* ---- Beginning and end. The main thread waits here until the program wants a window or ends. */
static dispatch_semaphore_t kw_wanted, kw_ready;

void kw_open(const char* title, int64_t n, int64_t w, int64_t h) {
    kw_title = strndup(title, (size_t)n);
    kw_w = 0;
    kw_e.x = (double)w;
    kw_e.y = (double)h;
    dispatch_semaphore_signal(kw_wanted);
    dispatch_semaphore_wait(kw_ready, DISPATCH_TIME_FOREVER);
    kw_prepare();
    kw_is_timed = getenv("KRAIT_UI_TIMES") != NULL;
    if (kw_is_timed) { kw_cpu = calloc(100000, sizeof *kw_cpu); kw_gpu = calloc(100000, sizeof *kw_gpu); if (!kw_cpu || !kw_gpu) abort(); }
    pthread_mutex_lock(&kw_lock);
    kw_opened = true;
    pthread_mutex_unlock(&kw_lock);
}

/* After the first frame. */
void kw_show(void) {
    dispatch_async(dispatch_get_main_queue(), ^{
        const char* play = getenv("KRAIT_UI_PLAY");
        if (play) kw_can_blink = false;
        if (play) [kw_window orderFront:nil]; else { [kw_window makeKeyAndOrderFront:nil]; [NSApp activateIgnoringOtherApps:YES]; }
        [kw_window makeFirstResponder:kw_view];
        if (play) kw_play([@(play) componentsSeparatedByString:@";"], 0);
    });
}

static void* kw_program(void* arg) {
    int (*run)(void) = (int (*)(void))arg;
    int code = run();
    fflush(NULL);
    if (kw_opened) { kw_say_times(); exit(code); }
    kw_is_ended = true;
    dispatch_semaphore_signal(kw_wanted);
    return (void*)(intptr_t)code;
}

/* What `main` does in a program that can have a window. */
int kw_main(int (*run)(void), size_t stack) {
    kw_wanted = dispatch_semaphore_create(0);
    kw_ready = dispatch_semaphore_create(0);
    pthread_attr_t attr;
    pthread_t t;
    pthread_attr_init(&attr);
    pthread_attr_setstacksize(&attr, stack);
    pthread_attr_set_qos_class_np(&attr, QOS_CLASS_USER_INTERACTIVE, 0);
    if (pthread_create(&t, &attr, kw_program, (void*)run)) return run();
    dispatch_semaphore_wait(kw_wanted, DISPATCH_TIME_FOREVER);
    if (kw_is_ended) {
        void* code;
        pthread_join(t, &code);
        return (int)(intptr_t)code;
    }
    @autoreleasepool {
        [NSApplication sharedApplication];
        NSApp.activationPolicy = NSApplicationActivationPolicyRegular;
        kw_delegate = [KWDelegate new];
        NSApp.delegate = kw_delegate;
        kw_menu(@(kw_title), @[]);
        kw_device = MTLCreateSystemDefaultDevice();
        if (!kw_device) { fprintf(stderr, "error: the window needs Metal, which this computer does not have\n"); exit(2); }
        kw_commands = [kw_device newCommandQueue];
        kw_layer = [CAMetalLayer layer];
        kw_layer.device = kw_device;
        kw_layer.pixelFormat = MTLPixelFormatBGRA8Unorm;
        kw_layer.presentsWithTransaction = YES;
        kw_layer.contentsGravity = kCAGravityTopLeft;
        CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
        kw_layer.colorspace = space;
        CGColorSpaceRelease(space);
        NSRect r = NSMakeRect(0, 0, kw_e.x, kw_e.y);
        kw_window = [[NSWindow alloc] initWithContentRect:r styleMask:NSWindowStyleMaskTitled | NSWindowStyleMaskClosable | NSWindowStyleMaskMiniaturizable | NSWindowStyleMaskResizable backing:NSBackingStoreBuffered defer:NO];
        kw_window.releasedWhenClosed = NO;
        kw_window.title = @(kw_title);
        kw_window.delegate = kw_delegate;
        for (NSString* path in @[ @"voiceOverEnabled", @"switchControlEnabled" ]) [NSWorkspace.sharedWorkspace addObserver:kw_delegate forKeyPath:path options:NSKeyValueObservingOptionInitial context:NULL];
        kw_window.contentMinSize = NSMakeSize(kw_how.least_w, kw_how.least_h);
        kw_window.acceptsMouseMovedEvents = YES;
        kw_view = [[KWView alloc] initWithFrame:r];
        kw_view.wantsLayer = YES;
        kw_view.layerContentsRedrawPolicy = NSViewLayerContentsRedrawNever;
        if (!kw_how.has_bar) {
            kw_window.styleMask |= NSWindowStyleMaskFullSizeContentView;
            kw_window.titlebarAppearsTransparent = YES;
            kw_window.titleVisibility = NSWindowTitleHidden;
        }
        if (kw_how.glass) {
            /* The system blurs what is behind the window, and ours lies on that. */
            kw_window.opaque = NO;
            kw_window.backgroundColor = NSColor.clearColor;
            kw_layer.opaque = NO;
            NSView* all = [[NSView alloc] initWithFrame:r];
            NSView* glass = nil;
            Class clear = NSClassFromString(@"NSGlassEffectView");
            if (kw_how.glass == 2 && clear) {
                glass = [[clear alloc] initWithFrame:r];
                /* 1 is the clear one of its two styles. An older SDK does not know the class. */
                if ([glass respondsToSelector:NSSelectorFromString(@"setStyle:")]) [glass setValue:@1 forKey:@"style"];
            } else {
                NSVisualEffectView* v = [[NSVisualEffectView alloc] initWithFrame:r];
                v.material = NSVisualEffectMaterialUnderWindowBackground;
                v.blendingMode = NSVisualEffectBlendingModeBehindWindow;
                v.state = NSVisualEffectStateFollowsWindowActiveState;
                glass = v;
            }
            for (NSView* v in @[ glass, kw_view ]) { v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable; [all addSubview:v]; }
            kw_window.contentView = all;
            kw_view.frame = all.bounds;
        } else kw_window.contentView = kw_view;
        [kw_view measure];
        [kw_view look];
        [kw_window center];
        dispatch_semaphore_signal(kw_ready);
        [NSApp run];
    }
    return 0;
}
