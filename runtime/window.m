/* Windows on macOS for `std::ui`: AppKit for the window and its events, Core Text for letters, Core
   Graphics for icons and ImageIO for pictures. AppKit wants the main thread, so the program has one
   of its own, and the two meet in a queue of events and at the end of a frame. What is not of the
   Mac is in the files of `window/`, and all of it is compiled as one. */
#import <AppKit/AppKit.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#include <dlfcn.h>
#include "window/shared.h"
#include "window/events.c"
#include "window/draw.c"
#include "window/metal.m"
#include "window/remake.c"
#include "window/drop.c"
#include "window/told.c"

static bool kw_opened;                          /* with the lock */
/* Only for the main thread. */
static char* kw_title;
static CGSize kw_first_size;                    /* what the program wants */
@class KWView, KWItem, KWElement;
/* What the system has of one window. All is of the main thread, unless it says something else. */
@interface KWOwn : NSObject { @public
    int64_t number;
    kw_win* of;                                 /* NULL once the window is closed: something of the system can still hold this */
    MTScreen* screen;
    NSWindow* window;
    KWView* view;
    NSEvent* last_down;
    CADisplayLink* link;
    NSTimer* timer, *blink;
    int64_t cursor;                             /* what the pointer looks like over it, or -1 */
    NSMenu* popup;                              /* the menu that is open in it */
    NSMutableArray<NSNumber*>* asks;            /* the numbers of its questions that have no answer yet */
    /* With the lock: */
    NSRect caret;
    NSArray<KWItem*>* items;                    /* for screen readers: the last ones, until the main thread takes them */
    int64_t items_anchor, items_caret;          /* what is selected in the input with the focus, in bytes */
    int64_t items_frame;                        /* how many frames there were then */
    bool is_asked;                              /* the program knows that it has to */
    /* What was made of these: */
    NSMutableDictionary<NSNumber*, KWElement*>* elements;
    NSMutableArray<KWElement*>* outer;
    KWElement* focused;
    /* Only for the program: */
    bool ticks;
    int64_t cursor_said;
}
@end
@implementation KWOwn
@end
struct sys_window { KWOwn* it; };
static KWOwn* kw_own(void) { return kw_on->sys->it; }     /* that of the window that the program has chosen */
static NSMutableArray<KWOwn*>* kw_owns;         /* all, the main one first */
static KWOwn* kw_pointed;                       /* the one that the pointer is over */
static KWOwn* kw_own_of(NSWindow* w) {
    for (KWOwn* o in kw_owns) if (o->window == w) return o;
    return nil;
}

/* All that `kw_next` and frames need of a system is in the layer and in AppKit. */
static void sys_own(kw_event* e) {}
static void sys_frame(double w, double h, double scale, int64_t size_number) {}
static void sys_shows(int64_t size_number) {}
static void sys_under(void) {}
static void sys_over(void) {}
static void sys_shown(void) {}

@compatibility_alias KWFont NSFont;
@compatibility_alias KWFontDescriptor NSFontDescriptor;
#define KW_SERIF NSFontDescriptorSystemDesignSerif
#define KW_ITALIC NSFontDescriptorTraitItalic
#include "window/apple.m"
static CADisplayLink* sys_link(KWOwn* o, id to) { return [(NSView*)o->view displayLinkWithTarget:to selector:@selector(tick:)]; }
static NSUInteger kw_next_word(NSString* s, NSUInteger from, bool is_forward) { return [[[NSAttributedString alloc] initWithString:s] nextWordFromIndex:from forward:is_forward]; }
/* There are no fingers on a Mac, and its keyboard needs to know nothing of a text. */
void kw_way(int64_t i, int64_t node, int64_t at, int64_t most) {}
void kw_finger(int64_t what, int64_t x, int64_t y) {}
void kw_glided(int64_t aside, int64_t down) {}
void kw_reading(int64_t node, int64_t ident, const char* p, int64_t n, int64_t at, const int64_t box[4]) {}
void kw_typing(int64_t node, int64_t ident, int64_t how, const char* p, int64_t n, int64_t anchor, int64_t caret, const int64_t box[4]) {}

/* A test does not touch what the user has copied. */
static NSPasteboard* kw_board(void) {
    static NSPasteboard* own;
    if (!getenv("SAANRU_UI_PLAY")) return NSPasteboard.generalPasteboard;
    if (!own) own = [NSPasteboard pasteboardWithUniqueName];
    return own;
}

@interface KWElement : NSAccessibilityElement { @public KWOwn* own; KWItem* item; NSMutableArray<KWElement*>* kids; __weak KWElement* around; NSRange selected; NSUInteger caret; }
@end

/* Makes the elements that the others see from what was handed out last, and tells them what is new. */
static void kw_take_items(KWOwn* o) {
    pthread_mutex_lock(&kw_lock);
    NSArray<KWItem*>* items = o->items;
    int64_t anchor = o->items_anchor, caret = o->items_caret;
    o->items = nil;
    pthread_mutex_unlock(&kw_lock);
    if (!items || !o->of) return;
    NSMutableDictionary<NSNumber*, KWElement*>* old = o->elements;
    NSMutableDictionary<NSNumber*, KWElement*>* all = [NSMutableDictionary dictionaryWithCapacity:items.count];
    NSMutableArray<KWElement*>* list = [NSMutableArray arrayWithCapacity:items.count];
    NSMutableArray<KWElement*>* told = [NSMutableArray new], *moved = [NSMutableArray new];
    bool is_new = !old || old.count != items.count;
    o->outer = [NSMutableArray new];
    KWElement* focused = nil;
    for (KWItem* i in items) {
        NSNumber* key = @(i->ident);
        KWElement* e = old[key];
        if (!e) { e = [KWElement new]; e->own = o; is_new = true; }
        else if (![e->item->texts[1] isEqualToString:i->texts[1]] || e->item->checked != i->checked || e->item->now < i->now || e->item->now > i->now || (i->kind == IT_TEXT && ![e->item->texts[0] isEqualToString:i->texts[0]])) [told addObject:e];
        e->item = i;
        e->kids = [NSMutableArray new];
        e->around = i->around < 0 ? nil : list[(NSUInteger)i->around];
        [(e->around ? e->around->kids : o->outer) addObject:e];
        [list addObject:e];
        all[key] = e;
        if (i->focused) focused = e;
        bool is_typed_in = kw_is_typed_in(i->kind);
        NSRange selected = NSMakeRange(0, 0);
        NSUInteger at = 0;
        if (i->anchor != i->caret || (is_typed_in && i->focused)) {
            NSString* s = i->texts[is_typed_in];
            NSUInteger a = kw_chars(s, is_typed_in ? anchor : i->anchor);
            at = kw_chars(s, is_typed_in ? caret : i->caret);
            selected = NSMakeRange(MIN(a, at), MAX(a, at) - MIN(a, at));
        }
        /* Who hears that a text has the focus now asks what is selected there. */
        if (!NSEqualRanges(selected, e->selected) && (!is_typed_in || (i->focused && e == o->focused))) [moved addObject:e];
        e->selected = selected;
        e->caret = at;
    }
    o->elements = all;
    if (!old) { o->focused = focused; }
    if (!old) return;
    for (NSNumber* key in old) if (!all[key]) NSAccessibilityPostNotification(old[key], NSAccessibilityUIElementDestroyedNotification);
    if (is_new) NSAccessibilityPostNotification(o->window, NSAccessibilityLayoutChangedNotification);
    for (KWElement* e in told) NSAccessibilityPostNotification(e, NSAccessibilityValueChangedNotification);
    if (focused != o->focused) {
        o->focused = focused;
        NSAccessibilityPostNotification(focused ? (id)focused : (id)o->view, NSAccessibilityFocusedUIElementChangedNotification);
    }
    for (KWElement* e in moved) NSAccessibilityPostNotification(e, NSAccessibilitySelectedTextChangedNotification);
}

static NSRect kw_on_screen(KWOwn* o, NSRect r) { return o && o->of ? [o->window convertRectToScreen:[(NSView*)o->view convertRect:r toView:nil]] : NSZeroRect; }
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
    if (own) kw_push((kw_event){ .kind = EV_DO, .window = own->number, .key = item->node, .mods = item->ident, .clicks = what, .x = (double)a / 64, .y = (double)b / 64, .text = s ? strdup(s.UTF8String ?: "") : NULL });
}
- (bool)controls { return item->kind == IT_BUTTON || item->kind == IT_CHECKBOX || item->kind == IT_SELECT || item->kind == IT_SLIDER || item->kind == IT_TAB || kw_is_typed_in(item->kind); }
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
    case IT_SLIDER: return NSAccessibilitySliderRole;
    case IT_PROGRESS: return NSAccessibilityProgressIndicatorRole;
    case IT_TABS: return NSAccessibilityTabGroupRole;
    case IT_TAB: return NSAccessibilityRadioButtonRole;
    }
    return NSAccessibilityGroupRole;
}
- (NSAccessibilitySubrole)accessibilitySubrole { return item->kind == IT_TAB ? NSAccessibilityTabButtonSubrole : nil; }
- (NSString*)accessibilityRoleDescription { return NSAccessibilityRoleDescription(self.accessibilityRole, self.accessibilitySubrole); }
- (NSString*)accessibilityHelp { return item->texts[3].length ? item->texts[3] : nil; }
- (id)accessibilityMinValue { return item->has_range ? @(item->least) : nil; }
- (id)accessibilityMaxValue { return item->has_range ? @(item->most) : nil; }
- (NSAccessibilityOrientation)accessibilityOrientation { return item->is_upright ? NSAccessibilityOrientationVertical : NSAccessibilityOrientationHorizontal; }
- (NSArray*)accessibilityTabs { return item->kind == IT_TABS ? kids : nil; }
- (BOOL)accessibilityPerformIncrement { [self want:DO_MORE]; return YES; }
- (BOOL)accessibilityPerformDecrement { [self want:DO_LESS]; return YES; }
- (NSString*)accessibilityLabel { kw_look_again(own); return item->kind == IT_TEXT ? nil : item->texts[0]; }
- (id)accessibilityValue {
    kw_look_again(own);
    if (item->has_range) return @(item->now);
    if (item->kind == IT_TAB) return @(item->checked ? 1 : 0);
    return item->kind == IT_TEXT ? item->texts[0] : kw_is_typed_in(item->kind) || item->kind == IT_SELECT ? item->texts[1] : item->kind == IT_CHECKBOX ? @(item->checked ? 1 : 0) : nil;
}
- (NSString*)accessibilityPlaceholderValue { return item->texts[2].length ? item->texts[2] : nil; }
- (BOOL)isAccessibilityEnabled { return !item->disabled; }
- (BOOL)isAccessibilityFocused { kw_look_again(own); return item->focused; }
- (NSRect)accessibilityFrame { kw_look_again(own); return kw_on_screen(own, item->box); }
- (id)accessibilityParent { return around ?: NSAccessibilityUnignoredAncestor(own ? own->view : nil); }
- (NSArray*)accessibilityChildren { kw_look_again(own); return kids; }
- (NSArray*)accessibilityVisibleChildren {
    kw_look_again(own);
    return [kids filteredArrayUsingPredicate:[NSPredicate predicateWithBlock:^(KWElement* e, NSDictionary* d) { return (BOOL)NSIntersectsRect(e->item->box, self->item->box); }]];
}
- (id)accessibilityWindow { return own ? own->window : nil; }
- (id)accessibilityTopLevelUIElement { return own ? own->window : nil; }
- (BOOL)accessibilityPerformPress { [self want:DO_PRESS]; return YES; }
- (BOOL)accessibilityPerformShowMenu { [self want:DO_MENU]; return YES; }
- (void)setAccessibilityFocused:(BOOL)on { [self want:on ? DO_FOCUS : DO_LEAVE]; }
- (void)setAccessibilityValue:(id)v {
    if (item->kind == IT_SLIDER && [v isKindOfClass:NSNumber.class]) [self want:DO_WRITE text:[NSString stringWithFormat:@"%.17g", [v doubleValue]] from:0 to:0];
    else if (item->kind != IT_SLIDER && [v isKindOfClass:NSString.class]) [self want:DO_WRITE text:v from:0 to:0];
}
/* Of an input, and of a text as it is shown. In an input nothing is selected without the focus. */
- (NSString*)words { return item->texts[item->kind == IT_TEXT ? 0 : 1]; }
- (NSInteger)accessibilityNumberOfCharacters { return (NSInteger)self.words.length; }
- (NSRange)accessibilitySelectedTextRange { kw_look_again(own); return selected; }
- (NSString*)accessibilitySelectedText { return [self accessibilityStringForRange:self.accessibilitySelectedTextRange]; }
- (void)setAccessibilitySelectedTextRange:(NSRange)r {
    NSString* s = self.words;
    [self want:DO_SELECT text:nil from:kw_bytes(s, r.location) to:kw_bytes(s, r.location + r.length)];
}
- (void)setAccessibilitySelectedText:(NSString*)t {
    NSRange r = self.accessibilitySelectedTextRange;
    [self want:DO_WRITE text:[item->texts[1] stringByReplacingCharactersInRange:r withString:t ?: @""] from:0 to:0];
}
- (NSRange)accessibilityVisibleCharacterRange { return NSMakeRange(0, self.words.length); }
/* Lines and places are known to the program, and only if it is asked. */
- (bool)where:(int)what of:(int64_t)a and:(int64_t)b is:(int64_t[4])out { return own && own->of && kw_ask_where(own->number, item->node, item->ident, what, a, b, out); }
- (NSRange)chars:(const int64_t[4])w { NSUInteger from = kw_chars(self.words, w[0]); return NSMakeRange(from, kw_chars(self.words, w[1]) - from); }
- (NSInteger)accessibilityInsertionPointLineNumber { kw_look_again(own); return [self accessibilityLineForIndex:(NSInteger)caret]; }
- (NSInteger)accessibilityLineForIndex:(NSInteger)i {
    int64_t w[4];
    return [self where:WHERE_LINE of:kw_bytes(self.words, (NSUInteger)MAX(i, 0)) and:0 is:w] ? w[2] : 0;
}
- (NSRange)accessibilityRangeForLine:(NSInteger)i {
    int64_t w[4];
    return i >= 0 && [self where:WHERE_LINE_NUMBER of:i and:0 is:w] ? [self chars:w] : NSMakeRange(self.words.length, 0);
}
/* The letter at a place on the screen. */
- (NSRange)accessibilityRangeForPosition:(NSPoint)p {
    int64_t w[4];
    if (!own || !own->of) return NSMakeRange(NSNotFound, 0);
    NSPoint q = [(NSView*)own->view convertPoint:[own->window convertPointFromScreen:p] fromView:nil];
    return [self where:WHERE_LETTER of:llround(q.x * 64) and:llround(q.y * 64) is:w] ? [self accessibilityRangeForIndex:(NSInteger)kw_chars(self.words, w[0])] : NSMakeRange(NSNotFound, 0);
}
- (NSRange)accessibilityRangeForIndex:(NSInteger)i {
    NSString* s = self.words;
    return i >= 0 && (NSUInteger)i < s.length ? [s rangeOfComposedCharacterSequenceAtIndex:(NSUInteger)i] : NSMakeRange(0, 0);
}
- (NSString*)accessibilityStringForRange:(NSRange)r {
    NSString* s = self.words;
    return r.location > s.length ? nil : [s substringWithRange:NSMakeRange(r.location, MIN(r.length, s.length - r.location))];
}
- (NSAttributedString*)accessibilityAttributedStringForRange:(NSRange)r { NSString* s = [self accessibilityStringForRange:r]; return s ? [[NSAttributedString alloc] initWithString:s] : nil; }
- (NSRect)accessibilityFrameForRange:(NSRange)r {
    int64_t w[4];
    bool is_known = r.location <= self.words.length && [self where:WHERE_BOX of:kw_bytes(self.words, r.location) and:kw_bytes(self.words, NSMaxRange(r)) is:w];
    return kw_on_screen(own, is_known ? NSMakeRect((double)w[0] / 64, (double)w[1] / 64, (double)w[2] / 64, (double)w[3] / 64) : item->box);
}
/* Which row of a list it is in. There is no method for that, but these are what Safari has for it. */
- (NSArray*)accessibilityAttributeNames {
    NSArray* all = [super accessibilityAttributeNames];
    return item->rows ? [all arrayByAddingObjectsFromArray:@[ @"AXARIAPosInSet", @"AXARIASetSize" ]] : all;
}
- (id)accessibilityAttributeValue:(NSString*)a {
    if (item->rows && [a isEqualToString:@"AXARIAPosInSet"]) { kw_look_again(own); return @(item->row); }
    if (item->rows && [a isEqualToString:@"AXARIASetSize"]) { kw_look_again(own); return @(item->rows); }
    return [super accessibilityAttributeValue:a];
}
- (BOOL)isAccessibilitySelectorAllowed:(SEL)s {
    bool is_input = kw_is_typed_in(item->kind);
    if (s == @selector(accessibilityPerformPress)) return !item->disabled && (item->kind == IT_BUTTON || item->kind == IT_CHECKBOX || item->kind == IT_SELECT || item->kind == IT_TAB);
    if (s == @selector(accessibilityPerformIncrement) || s == @selector(accessibilityPerformDecrement)) return !item->disabled && item->kind == IT_SLIDER;
    if (s == @selector(accessibilityMinValue) || s == @selector(accessibilityMaxValue)) return item->has_range;
    if (s == @selector(accessibilityOrientation)) return item->kind == IT_SLIDER || item->kind == IT_PROGRESS;
    if (s == @selector(accessibilityHelp)) return item->texts[3].length > 0;
    if (s == @selector(accessibilityTabs)) return item->kind == IT_TABS;
    if (s == @selector(accessibilityPerformShowMenu)) return item->has_menu;
    if (s == @selector(setAccessibilityFocused:)) return !item->disabled && [self controls];
    if (s == @selector(setAccessibilitySelectedTextRange:)) return is_input ? !item->disabled : item->can_select;
    if (s == @selector(setAccessibilityValue:) && item->kind == IT_SLIDER) return !item->disabled;
    if (s == @selector(setAccessibilityValue:) || s == @selector(setAccessibilitySelectedText:)) return is_input && !item->disabled;
    if (s == @selector(accessibilityPlaceholderValue)) return is_input;
    if (s == @selector(accessibilityValue)) return is_input || item->has_range || item->kind == IT_TAB || item->kind == IT_TEXT || item->kind == IT_CHECKBOX || item->kind == IT_SELECT;
    if (s == @selector(accessibilityLabel)) return item->kind != IT_TEXT;
    if (s == @selector(accessibilityEnabled) || s == @selector(isAccessibilityEnabled) || s == @selector(isAccessibilityFocused)) return [self controls];
    static NSSet<NSString*>* of_words;
    if (!of_words) of_words = [NSSet setWithArray:@[ @"accessibilityNumberOfCharacters", @"accessibilitySelectedTextRange", @"accessibilitySelectedText", @"accessibilityVisibleCharacterRange",
        @"accessibilityInsertionPointLineNumber", @"accessibilityLineForIndex:", @"accessibilityRangeForLine:", @"accessibilityRangeForIndex:", @"accessibilityStringForRange:", @"accessibilityAttributedStringForRange:", @"accessibilityFrameForRange:", @"accessibilityRangeForPosition:" ]];
    if ([of_words containsObject:NSStringFromSelector(s)]) return is_input || item->has_words;
    return [super isAccessibilitySelectorAllowed:s];
}
/* What has no method of its own: a screen reader has this done before it reads what is out of sight. */
- (NSArray*)accessibilityActionNames {
    NSMutableArray* all = [NSMutableArray new];
    if ([self isAccessibilitySelectorAllowed:@selector(accessibilityPerformPress)]) [all addObject:NSAccessibilityPressAction];
    if ([self isAccessibilitySelectorAllowed:@selector(accessibilityPerformIncrement)]) [all addObjectsFromArray:@[ NSAccessibilityIncrementAction, NSAccessibilityDecrementAction ]];
    if (item->has_menu) [all addObject:NSAccessibilityShowMenuAction];
    [all addObject:@"AXScrollToVisible"];
    return all;
}
- (NSString*)accessibilityActionDescription:(NSString*)a { return NSAccessibilityActionDescription(a); }
- (void)accessibilityPerformAction:(NSString*)a {
    if ([a isEqualToString:NSAccessibilityPressAction]) [self want:DO_PRESS];
    if ([a isEqualToString:NSAccessibilityIncrementAction]) [self want:DO_MORE];
    if ([a isEqualToString:NSAccessibilityDecrementAction]) [self want:DO_LESS];
    if ([a isEqualToString:NSAccessibilityShowMenuAction]) [self want:DO_MENU];
    if ([a isEqualToString:@"AXScrollToVisible"]) [self want:DO_SHOW];
}
@end

/* ---- The view. */
@interface KWView : NSView <NSTextInputClient, NSMenuItemValidation, CALayerDelegate> { @public KWOwn* own; }
@end

@implementation KWView {
    NSString* marked;
    NSTrackingArea* area;
    int downs;                                  /* which buttons went down here and are not up yet: 1 left, 2 right, 4 middle */
}
- (BOOL)isFlipped { return YES; }
- (BOOL)acceptsFirstResponder { return YES; }
- (BOOL)acceptsFirstMouse:(NSEvent*)e { return YES; }
- (BOOL)wantsUpdateLayer { return YES; }
- (BOOL)isOpaque { return !(own && own->of && own->of->how.glass); }
- (BOOL)mouseDownCanMoveWindow { return NO; }
- (BOOL)isAccessibilityElement { return NO; }
/* What a user does here, unless the window is closed already. */
- (void)push:(kw_event)e {
    if (!own || !own->of) { free(e.text); return; }
    e.window = own->number;
    kw_push(e);
}
- (NSArray*)accessibilityChildren { kw_look_again(own); return own ? own->outer : nil; }
- (id)accessibilityFocusedUIElement { kw_look_again(own); return own && own->focused ? own->focused : (id)self; }
- (id)accessibilityHitTest:(NSPoint)p {
    kw_look_again(own);
    NSPoint q = [self convertPoint:[self.window convertPointFromScreen:p] fromView:nil];
    return kw_element_at(own ? own->outer : nil, q) ?: NSAccessibilityUnignoredAncestor(self);
}
- (CALayer*)makeBackingLayer { return own->screen->layer; }
- (void)updateTrackingAreas {
    [super updateTrackingAreas];
    if (area) [self removeTrackingArea:area];
    area = [[NSTrackingArea alloc] initWithRect:NSZeroRect options:NSTrackingMouseMoved | NSTrackingMouseEnteredAndExited | NSTrackingActiveInKeyWindow | NSTrackingInVisibleRect owner:self userInfo:nil];
    [self addTrackingArea:area];
}
- (void)tell:(int)kind with:(NSEvent*)e {
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    /* The numbers of the system are those of `saanru_win_event_key`: 0 left, 1 right, 2 middle. */
    bool is_right = e.type == NSEventTypeRightMouseDown || e.type == NSEventTypeRightMouseUp, is_other = e.type == NSEventTypeOtherMouseDown || e.type == NSEventTypeOtherMouseUp;
    int64_t button = is_right ? 1 : is_other ? e.buttonNumber : 0;
    if (button > 2) return;
    if (kind == EV_DOWN) downs |= 1 << button;
    if (kind == EV_UP) downs &= ~(1 << button);
    [self push:(kw_event){ .kind = kind, .x = p.x, .y = p.y, .key = button, .mods = [self mods:e], .clicks = kind == EV_DOWN ? e.clickCount : 0 }];
}
- (int64_t)mods:(NSEvent*)e {
    NSEventModifierFlags f = e.modifierFlags;
    return (f & NSEventModifierFlagShift ? 1 : 0) | (f & NSEventModifierFlagControl ? 2 : 0) | (f & NSEventModifierFlagOption ? 4 : 0) | (f & NSEventModifierFlagCommand ? 8 : 0);
}
- (void)mouseMoved:(NSEvent*)e { kw_pointed = own; [self missed]; [self tell:EV_MOVE with:e]; }
- (void)mouseDragged:(NSEvent*)e { [self tell:EV_MOVE with:e]; }
- (void)rightMouseDragged:(NSEvent*)e { [self tell:EV_MOVE with:e]; }
- (void)otherMouseDragged:(NSEvent*)e { [self tell:EV_MOVE with:e]; }
- (void)mouseEntered:(NSEvent*)e { kw_pointed = own; [self tell:EV_MOVE with:e]; }
- (void)mouseExited:(NSEvent*)e { if (kw_pointed == own) kw_pointed = nil; [self tell:EV_LEAVE with:e]; }
- (void)mouseDown:(NSEvent*)e { own->last_down = e; [self tell:EV_DOWN with:e]; }
- (void)mouseUp:(NSEvent*)e { [self tell:EV_UP with:e]; }
- (void)rightMouseUp:(NSEvent*)e { [self tell:EV_UP with:e]; }
- (void)otherMouseDown:(NSEvent*)e { [self tell:EV_DOWN with:e]; }
- (void)otherMouseUp:(NSEvent*)e { [self tell:EV_UP with:e]; }
/* The system took the pointer while a button was down, and never said that this went up. -1 says so. */
- (void)missed {
    if (!downs) return;
    downs = 0;
    [self push:(kw_event){ .kind = EV_UP, .x = -1, .y = -1, .clicks = -1 }];
}
/* The program knows what menu is there. With Control and the left button it is the same. */
- (void)rightMouseDown:(NSEvent*)e { [self tell:EV_DOWN with:e]; }
- (void)scrollWheel:(NSEvent*)e {
    double by = e.hasPreciseScrollingDeltas ? 1 : 24;
    NSPoint p = [self convertPoint:e.locationInWindow fromView:nil];
    [self push:(kw_event){ .kind = EV_SCROLL, .x = p.x, .y = p.y, .key = (int64_t)llround(-e.scrollingDeltaX * by * 64), .mods = (int64_t)llround(-e.scrollingDeltaY * by * 64) }];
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
   in std/ui/menu.snru. */
- (bool)isForText:(NSEvent*)e {
    pthread_mutex_lock(&kw_lock);
    int64_t can = own && own->of ? own->of->can_do : 0;
    bool is_typing = can & 8, can_copy = can & 16;
    pthread_mutex_unlock(&kw_lock);
    int64_t code = [self code:e], mods = [self mods:e];
    if (!is_typing) return can_copy && mods == 8 && [e.charactersIgnoringModifiers.lowercaseString isEqualToString:@"c"];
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
    [self push:(kw_event){ .kind = EV_KEY, .key = code, .mods = mods, .text = strdup(code ? "" : e.charactersIgnoringModifiers.UTF8String ?: "") }];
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
    [self push:(kw_event){ .kind = EV_TEXT, .text = strdup(text.UTF8String ?: "") }];
}
- (void)setMarkedText:(id)s selectedRange:(NSRange)sel replacementRange:(NSRange)r {
    marked = [s isKindOfClass:NSAttributedString.class] ? [s string] : s;
    [self push:(kw_event){ .kind = EV_MARK, .text = strdup(marked.UTF8String ?: "") }];
}
/* What the Edit menu does is the key that does the same. */
- (void)press:(const char*)key with:(int64_t)mods { [self push:(kw_event){ .kind = EV_KEY, .mods = mods, .text = strdup(key) }]; }
- (void)undo:(id)s { [self press:"z" with:8]; }
- (void)redo:(id)s { [self press:"z" with:9]; }
- (void)cut:(id)s { [self press:"x" with:8]; }
- (void)copy:(id)s { [self press:"c" with:8]; }
- (void)paste:(id)s { [self press:"v" with:8]; }
- (void)selectAll:(id)s { [self press:"a" with:8]; }
- (BOOL)validateMenuItem:(NSMenuItem*)i {
    pthread_mutex_lock(&kw_lock);
    int64_t can = own && own->of ? own->of->can_do : 0;
    pthread_mutex_unlock(&kw_lock);
    SEL a = i.action;
    if (a == @selector(undo:)) return can & 1;
    if (a == @selector(redo:)) return can & 2;
    if (a == @selector(cut:)) return can & 4;
    if (a == @selector(copy:)) return can & (4 | 16);
    if (a == @selector(paste:)) return can & 8 && [kw_board() availableTypeFromArray:@[ NSPasteboardTypeString ]];
    if (a == @selector(selectAll:)) return can & (8 | 32);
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
    NSRect c = own ? own->caret : NSZeroRect;
    pthread_mutex_unlock(&kw_lock);
    return [self.window convertRectToScreen:[self convertRect:c toView:nil]];
}
- (void)viewDidChangeEffectiveAppearance { [self look]; }
/* All windows are dark or light together. */
- (void)look {
    if (!own || own->number) return;
    pthread_mutex_lock(&kw_lock);
    kw_is_dark = [[self.effectiveAppearance bestMatchFromAppearancesWithNames:@[ NSAppearanceNameAqua, NSAppearanceNameDarkAqua ]] isEqualToString:NSAppearanceNameDarkAqua];
    /* A play is the same on every machine: there only `calm` says so. */
    if (!getenv("SAANRU_UI_PLAY")) kw_less_motion = NSWorkspace.sharedWorkspace.accessibilityDisplayShouldReduceMotion;
    pthread_mutex_unlock(&kw_lock);
    [self push:(kw_event){ .kind = EV_LOOK }];
}
- (void)viewDidChangeBackingProperties { [self measure]; }
- (void)setFrameSize:(NSSize)size {
    [super setFrameSize:size];
    [self measure];
}
/* The window gets its new size together with what is drawn for it: this waits for the program,
   but not for long. */
- (void)measure {
    kw_win* w = own ? own->of : NULL;
    NSSize s = self.bounds.size;
    if (!w || s.width < 1 || s.height < 1) return;
    double scale = self.window ? self.window.backingScaleFactor : w->scale;
    pthread_mutex_lock(&kw_lock);
    if (s.width == w->w && s.height == w->h && scale == w->scale) { pthread_mutex_unlock(&kw_lock); return; }
    w->w = s.width; w->h = s.height; w->scale = scale;
    int64_t mine = ++w->asked_size;
    bool is_open = kw_opened && w->frames_drawn;
    pthread_mutex_unlock(&kw_lock);
    mt_resize(own->screen, s.width, s.height, scale);
    [self push:(kw_event){ .kind = EV_SIZE }];
    if (!is_open) return;
    struct timespec until = kw_until(0.2);
    pthread_mutex_lock(&kw_lock);
    while (w->shown_size < mine) if (pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
    pthread_mutex_unlock(&kw_lock);
    mt_show_waiting(own->screen, true);
}
@end

/* AppKit waits for the worker's model decision. Common modes include the termination run loop. */
static bool kw_quit_pending;                    /* only on the main thread */
void kw_cancel_quit(void) {
    kw_on_main(^{
        if (kw_quit_pending) { kw_quit_pending = false; [NSApp replyToApplicationShouldTerminate:NO]; }
    });
}

@interface KWDelegate : NSObject <NSApplicationDelegate, NSWindowDelegate, NSMenuItemValidation>
@end
@implementation KWDelegate
/* After a change the program starts anew, and its window opens where this one was. */
- (void)windowDidMove:(NSNotification*)n {
    NSWindow* window = n.object;
    if (!kw_is_previewed || window != kw_owns.firstObject->window) return;
    char said[64];
    NSRect all = NSScreen.mainScreen.visibleFrame;
    int count = snprintf(said, sizeof said, "at %g %g\n", NSMinX(window.frame) - NSMinX(all), NSMaxY(all) - NSMaxY(window.frame));
    kw_preview_say(said, count);
}
- (void)chose:(NSMenuItem*)i { KWEntry* e = i.representedObject; kw_push((kw_event){ .kind = EV_MENU, .window = e->window, .key = e->node, .mods = e->ident }); }
- (BOOL)validateMenuItem:(NSMenuItem*)i { KWEntry* e = i.representedObject; return !e || !e->disabled; }
- (BOOL)windowShouldClose:(NSWindow*)w { KWOwn* o = kw_own_of(w); if (o) kw_push((kw_event){ .kind = EV_CLOSE, .window = o->number }); return NO; }
- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication*)a {
    if (!kw_quit_pending) { kw_quit_pending = true; kw_push((kw_event){ .kind = EV_QUIT }); }
    return NSTerminateLater;
}
- (void)has:(NSNotification*)n keys:(bool)on { KWOwn* o = kw_own_of(n.object); if (o) kw_push((kw_event){ .kind = EV_FOCUS, .window = o->number, .key = on }); }
- (void)windowDidBecomeKey:(NSNotification*)n { [self has:n keys:true]; }
- (void)windowDidResignKey:(NSNotification*)n { [self has:n keys:false]; }
- (void)windowDidChangeOcclusionState:(NSNotification*)n { [self see:kw_own_of(n.object)]; }
- (void)see:(KWOwn*)o {
    if (!o || !o->of) return;
    /* In a test, pictures move all the same. */
    bool is_hidden = !(o->window.occlusionState & NSWindowOcclusionStateVisible) && !getenv("SAANRU_UI_PLAY");
    pthread_mutex_lock(&kw_lock);
    bool is_new = is_hidden != o->of->is_hidden;
    o->of->is_hidden = is_hidden;
    o->of->was_hidden |= is_hidden;
    pthread_mutex_unlock(&kw_lock);
    if (is_new && !is_hidden) kw_push((kw_event){ .kind = EV_AGAIN, .window = o->number });
}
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

/* An icon for a menu, whose letters are `size` high. The system gives one without colors of its own that of the item. */
static NSImage* kw_icon_image(int64_t icon, double size) {
    if (icon < 0 || icon >= kw_icon_count) return nil;
    const int64_t* v = kw_icon_numbers + kw_icon_at[icon];
    bool has_color = v[2];
    double by = size * 1.2 / (double)MAX(v[0], v[1]);
    NSImage* image = [NSImage imageWithSize:NSMakeSize((double)v[0] * by, (double)v[1] * by) flipped:NO drawingHandler:^BOOL(NSRect r) {
        NSColor* c = [NSColor.labelColor colorUsingColorSpace:NSColorSpace.sRGBColorSpace];
        int64_t color = 0xff;
        if (has_color && c) for (int i = 0; i < 4; i++) color = (i ? color << 8 : 0) | llround((i == 0 ? c.redComponent : i == 1 ? c.greenComponent : i == 2 ? c.blueComponent : c.alphaComponent) * 255);
        kw_draw_icon(NSGraphicsContext.currentContext.CGContext, v, r.size.width, r.size.height, color);
        return YES;
    }];
    image.template = !has_color;
    return image;
}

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
    double size = to.font.pointSize ?: [NSFont menuFontOfSize:0].pointSize;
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
            i.image = kw_icon_image(e->icon, size);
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
        kw_later(^{ kw_new_bar = all; kw_take_bar(); });
    }
}

static NSArray<KWEntry*>* kw_open_menu;         /* where nothing is shown */
/* Opens a menu with these lines at `x` and `y`. Of a dropdown that is the text that shows the line `checked`, in letters of
   `size`, and the middle of its height. */
void kw_pop(int64_t checked, int64_t x, int64_t y, int64_t w, int64_t size, bool is_select) {
    @autoreleasepool {
        NSArray<KWEntry*>* all = kw_take_entries();
        KWOwn* o = kw_own();
        /* Not on the queue of the main thread, which would do nothing else until the menu is closed. */
        CFRunLoopPerformBlock(CFRunLoopGetMain(), kCFRunLoopDefaultMode, ^{
            if (!o->of) return;
            if (getenv("SAANRU_UI_PLAY")) { printf("opens\n"); kw_say_entries(all); kw_open_menu = all; return; }
            NSMenu* m = [NSMenu new];
            NSPoint at = NSMakePoint((double)x / 64, (double)y / 64);
            if (is_select) m.font = [NSFont menuFontOfSize:MIN(MAX((double)size / 64, 11), 24)];
            NSMenuItem* over = kw_add_entries(all, -1, m, nil, checked);
            if (is_select) {
                m.minimumWidth = (double)w / 64;
                /* The title of an item is this far inside, as measured on macOS 27, and an item higher than its letters. */
                at.x -= 18 + 0.875 * m.font.pointSize;
                at.y -= over ? ceil(m.font.ascender - m.font.descender + m.font.leading + 6) / 2 : 0;
            }
            o->popup = m;
            [m popUpMenuPositioningItem:over ?: (is_select ? m.itemArray.firstObject : nil) atLocation:at inView:o->view];
            o->popup = nil;
            /* The window can be closed by now. */
            if (!o->of) return;
            NSPoint p = [o->view convertPoint:o->window.mouseLocationOutsideOfEventStream fromView:nil];
            kw_push((kw_event){ .kind = NSPointInRect(p, o->view.bounds) ? EV_MOVE : EV_LEAVE, .window = o->number, .x = p.x, .y = p.y });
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
        if (((KWEntry*)i.representedObject)->icon >= 0 && i.image) printf(" (icon %lld%s)", ((KWEntry*)i.representedObject)->icon, i.image.template ? "" : " in color");
        if (i.keyEquivalent.length) printf(" %lx+%x", (unsigned long)i.keyEquivalentModifierMask >> 17, [i.keyEquivalent characterAtIndex:0]);
        printf("\n");
        if (i.submenu) kw_say_bar(i.submenu, depth + 1);
    }
}

/* The window that the steps of a test are about, and the one that would have the focus: none has it really. */
static KWOwn* kw_chosen, *kw_front;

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
        for (NSString* what in @[ @"AXDescription", @"AXValue", @"AXMinValue", @"AXMaxValue", @"AXPlaceholderValue", @"AXSelectedTextRange", @"AXHelp" ]) {
            id v = kw_read(e, what);
            CFRange r;
            if (!v || [v isEqual:@""]) continue;
            if (CFGetTypeID((__bridge CFTypeRef)v) == AXValueGetTypeID()) {
                AXValueGetValue((__bridge AXValueRef)v, kAXValueTypeCFRange, &r);
                if (!r.length && [role isEqual:@"AXStaticText"]) continue;
                v = [NSString stringWithFormat:@"%ld+%ld", r.location, r.length];
            }
            [out appendFormat:@" %@=%@", [what substringFromIndex:2], v];
        }
        if ([kw_read(e, @"AXEnabled") isEqual:@NO]) [out appendString:@" disabled"];
        if ([kw_read(e, @"AXFocused") isEqual:@YES]) [out appendString:@" focused"];
        CFArrayRef actions = NULL;
        AXUIElementCopyActionNames(e, &actions);
        for (NSString* a in (__bridge NSArray*)actions) if (![a isEqualToString:@"AXScrollToVisible"]) [out appendFormat:@" %@", a];
        if (actions) CFRelease(actions);
        id row = kw_read(e, @"AXARIAPosInSet"), rows = kw_read(e, @"AXARIASetSize");
        if (row && rows) [out appendFormat:@" row %@ of %@", row, rows];
        CGPoint p = { 0 };
        CGSize s = { 0 };
        id at = kw_read(e, @"AXPosition"), size = kw_read(e, @"AXSize");
        if (at) AXValueGetValue((__bridge AXValueRef)at, kAXValueTypeCGPoint, &p);
        if (size) AXValueGetValue((__bridge AXValueRef)size, kAXValueTypeCGSize, &s);
        NSRect v = kw_on_screen(kw_chosen, kw_chosen->view.bounds);
        v.origin.y = NSMaxY(NSScreen.screens[0].frame) - NSMaxY(v);
        /* That is the title of the window. */
        if (p.y < v.origin.y && depth == 1) { [out setString:[out substringToIndex:start]]; return; }
        [out appendFormat:@" at %g %g %g %g\n", p.x - v.origin.x, p.y - v.origin.y, s.width, s.height];
    }
    for (id c in kw_read(e, @"AXChildren")) if (depth || !kw_read((__bridge AXUIElementRef)c, @"AXSubrole")) kw_read_out((__bridge AXUIElementRef)c, depth + 1, out);
}
/* The first element with this name, or this text, but none of the title bar. */
static id kw_read_find(AXUIElementRef e, int depth, NSString* name) {
    for (id c in kw_read(e, @"AXChildren")) {
        AXUIElementRef x = (__bridge AXUIElementRef)c;
        if (!depth && kw_read(x, @"AXSubrole")) continue;
        if ([kw_read(x, @"AXDescription") isEqual:name] || ([kw_read(x, @"AXRole") isEqual:@"AXStaticText"] && [kw_read(x, @"AXValue") isEqual:name])) return c;
        id found = kw_read_find(x, depth + 1, name);
        if (found) return found;
    }
    return nil;
}
static void kw_play_told(AXObserverRef o, AXUIElementRef e, CFStringRef what, void* of) {
    NSString* name = [(kw_read(e, @"AXDescription") ?: kw_read(e, @"AXTitle") ?: kw_read(e, @"AXValue") ?: @"") description];
    /* Without a name it is the window, when nothing has the focus any more. */
    if (name.length) printf("told %s %s\n", ((__bridge NSString*)what).UTF8String, name.UTF8String);
}
static id kw_read_with(AXUIElementRef e, NSString* what, id with) {
    CFTypeRef v = NULL;
    AXUIElementCopyParameterizedAttributeValue(e, (__bridge CFStringRef)what, (__bridge CFTypeRef)with, &v);
    return CFBridgingRelease(v);
}
static id kw_range_value(CFRange r) { return CFBridgingRelease(AXValueCreate(kAXValueTypeCFRange, &r)); }
/* How a text is broken into lines. */
static void kw_read_lines(AXUIElementRef x) {
    long last = [kw_read_with(x, @"AXLineForIndex", kw_read(x, @"AXNumberOfCharacters")) longValue];
    for (long i = 0; i <= last; i++) {
        id r = kw_read_with(x, @"AXRangeForLine", @(i));
        CFRange range = { 0, 0 };
        if (r) AXValueGetValue((__bridge AXValueRef)r, kAXValueTypeCFRange, &range);
        NSString* s = r ? kw_read_with(x, @"AXStringForRange", r) : nil;
        printf("line %ld+%ld %s\n", range.location, range.length, [s stringByReplacingOccurrencesOfString:@"\n" withString:@""].UTF8String);
    }
}
/* Where a part of a text is, and which letter is in its middle. */
static void kw_read_place(AXUIElementRef x, CFRange r) {
    CGRect box = CGRectZero;
    CFRange letter = { -1, 0 };
    id v = kw_read_with(x, @"AXBoundsForRange", kw_range_value(r));
    if (v) AXValueGetValue((__bridge AXValueRef)v, kAXValueTypeCGRect, &box);
    CGPoint middle = { CGRectGetMidX(box), CGRectGetMidY(box) };
    id l = kw_read_with(x, @"AXRangeForPosition", CFBridgingRelease(AXValueCreate(kAXValueTypeCGPoint, &middle)));
    if (l) AXValueGetValue((__bridge AXValueRef)l, kAXValueTypeCFRange, &letter);
    double top = NSMaxY(NSScreen.screens[0].frame) - NSMaxY(kw_on_screen(kw_chosen, kw_chosen->view.bounds));
    printf("place %g %g %s", box.origin.y - top, box.size.height, box.size.width > 0 ? "wide" : "empty");
    /* In a longer one that depends on the font. */
    if (r.length <= 3) printf(", has %ld", letter.location == NSNotFound ? -1 : letter.location);
    printf("\n");
}
/* `read`, `read at 20 30`, `read watch` for what is told from then on, or `read press Add`, `read more Volume`, `read less Volume`, `read focus Name`, `read show Row`, `read write Name=text`, `read select Name=1+2`,
   `read lines Name`, `read place Name=1+2`. */
static void kw_play_reader(NSArray<NSString*>* w, void (^then)(void)) {
    /* On the main thread, where the questions of other programs come too: the system answers those of a program to itself on the thread that asks. */
    kw_later(^{
        id app = CFBridgingRelease(AXUIElementCreateApplication(getpid()));
        id window = nil;
        for (id one in kw_read((__bridge AXUIElementRef)app, @"AXWindows")) if (!window && (kw_owns.count == 1 || [kw_read((__bridge AXUIElementRef)one, @"AXTitle") isEqual:kw_chosen->window.title])) window = one;
        AXUIElementRef root = (__bridge AXUIElementRef)window;
        AXError e = window ? kAXErrorSuccess : kAXErrorCannotComplete;
        /* The system tells of no window while another Space is in front, as that of a program in full screen. */
        if (!kw_chosen->window.onActiveSpace) printf("read: another Space is in front\n");
        if (w.count < 2) {
            NSMutableString* out = [NSMutableString new];
            if (root) kw_read_out(root, 0, out);
            printf("%s", out.UTF8String);
        } else if ([w[1] isEqualToString:@"watch"]) {
            AXObserverRef o = NULL;
            e = AXObserverCreate(getpid(), kw_play_told, &o);
            for (NSString* what in @[ @"AXFocusedUIElementChanged", @"AXValueChanged", @"AXSelectedTextChanged", @"AXLayoutChanged" ]) if (!e) e = AXObserverAddNotification(o, (__bridge AXUIElementRef)app, (__bridge CFStringRef)what, NULL);
            if (o) CFRunLoopAddSource(CFRunLoopGetMain(), AXObserverGetRunLoopSource(o), kCFRunLoopCommonModes);
        } else if (root && [w[1] isEqualToString:@"at"]) {
            NSRect r = kw_on_screen(kw_chosen, NSMakeRect(w[2].doubleValue, w[3].doubleValue, 0, 0));
            r.origin.y = NSMaxY(NSScreen.screens[0].frame) - r.origin.y;
            AXUIElementRef x = NULL;
            e = AXUIElementCopyElementAtPosition((__bridge AXUIElementRef)app, (float)r.origin.x, (float)r.origin.y, &x);
            if (x) printf("at %s\n", [(kw_read(x, @"AXDescription") ?: kw_read(x, @"AXValue") ?: kw_read(x, @"AXRole")) description].UTF8String);
            if (x) CFRelease(x);
        } else if (root) {
            NSArray<NSString*>* rest = [[[w subarrayWithRange:NSMakeRange(2, w.count - 2)] componentsJoinedByString:@" "] componentsSeparatedByString:@"="];
            id found = kw_read_find(root, 0, rest[0]);
            AXUIElementRef x = (__bridge AXUIElementRef)found;
            if (!x) e = kAXErrorNoValue;
            else if ([w[1] isEqualToString:@"press"]) e = AXUIElementPerformAction(x, kAXPressAction);
            else if ([w[1] isEqualToString:@"more"]) e = AXUIElementPerformAction(x, kAXIncrementAction);
            else if ([w[1] isEqualToString:@"less"]) e = AXUIElementPerformAction(x, kAXDecrementAction);
            else if ([w[1] isEqualToString:@"show"]) e = AXUIElementPerformAction(x, CFSTR("AXScrollToVisible"));
            else if ([w[1] isEqualToString:@"focus"]) e = AXUIElementSetAttributeValue(x, kAXFocusedAttribute, kCFBooleanTrue);
            else if ([w[1] isEqualToString:@"write"]) e = AXUIElementSetAttributeValue(x, kAXValueAttribute, [kw_read(x, @"AXRole") isEqual:@"AXSlider"] ? (__bridge CFTypeRef)@([rest[1] doubleValue]) : (__bridge CFTypeRef)rest[1]);
            else if ([w[1] isEqualToString:@"lines"]) kw_read_lines(x);
            else if ([w[1] isEqualToString:@"place"]) kw_read_place(x, CFRangeMake([rest[1] integerValue], [[rest[1] componentsSeparatedByString:@"+"][1] integerValue]));
            else if ([w[1] isEqualToString:@"select"]) {
                CFRange r = { [rest[1] integerValue], [[rest[1] componentsSeparatedByString:@"+"][1] integerValue] };
                AXValueRef v = AXValueCreate(kAXValueTypeCFRange, &r);
                e = AXUIElementSetAttributeValue(x, kAXSelectedTextRangeAttribute, v);
                CFRelease(v);
            }
        }
        if (e) printf("read %s: error %d\n", w.count > 1 ? w[1].UTF8String : "", (int)e);
        then();
    });
}

static int64_t kw_open_question = -1;           /* where nothing is shown */
static void kw_answer(KWOwn* o, int64_t number, bool is_yes, NSString* text);
static KWOwn* kw_asker(int64_t number) { for (KWOwn* o in kw_owns) if ([o->asks containsObject:@(number)]) return o; return nil; }
/* The window that the step is about has the focus now, as it would when a user does something there. */
static void kw_play_focus(KWOwn* o) {
    if (o == kw_front) return;
    if (kw_front && kw_front->of) kw_push((kw_event){ .kind = EV_FOCUS, .window = kw_front->number });
    kw_front = o;
    kw_push((kw_event){ .kind = EV_FOCUS, .window = o->number, .key = 1 });
}
/* What the screen shows of the window at this place, from its upper left corner on: a digit for red, green and blue. A program may always
   look at its own windows. The SDK does not name the function any more, but systems have it. */
static void kw_play_seen(NSWindow* window, double x, double y) {
    CGImageRef (*look)(CGRect, uint32_t, uint32_t, uint32_t) = dlsym(RTLD_DEFAULT, "CGWindowListCreateImage");
    CGImageRef all = look ? look(CGRectNull, kCGWindowListOptionIncludingWindow, (uint32_t)window.windowNumber, kCGWindowImageBoundsIgnoreFraming) : NULL;
    if (!all) { printf("seen: nothing\n"); return; }
    double w = window.frame.size.width, h = window.frame.size.height, bar = h - window.contentView.frame.size.height;
    uint8_t p[4] = { 0 };
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef c = CGBitmapContextCreate(p, 1, 1, 8, 4, space, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGContextDrawImage(c, CGRectMake(-x, y + bar - h, w, h), all);
    printf("seen #%x%x%x\n", (p[0] + 8) / 17, (p[1] + 8) / 17, (p[2] + 8) / 17);
    CGContextRelease(c);
    CGColorSpaceRelease(space);
    CGImageRelease(all);
}

/* Events for tests, as if a user had made them: `click 20 40;type tea;key 1;wait 100;shot a.png;quit`.
   `type` alone is a space, and `settle` waits until all pictures are there. `window 1` chooses the first window beside the main one, in the
   order in which they were opened, for the steps after it, and `window 0` that again. `windows` says which there are, and `close` presses the button that
   closes the one that is chosen. */
static void kw_play_files(KWView* view, NSString* step);     /* system.m */
static void sys_begin(void);
static void kw_play(NSArray<NSString*>* steps, NSUInteger i);
/* A slow computer does first what came before, and a picture is there before the program ends. */
static void kw_play_once_done(NSArray<NSString*>* steps, NSUInteger i, double since) {
    if (kw_has_done() || kw_real_clock() - since > 10) kw_play(steps, i);
    else dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 2 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ kw_play_once_done(steps, i, since); });
}
static void kw_play_after(double wait, NSArray<NSString*>* steps, NSUInteger i) {
    double since = kw_real_clock() + wait;
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(wait * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{ kw_play_once_done(steps, i, since); });
}
static void kw_play(NSArray<NSString*>* steps, NSUInteger i) {
    if (i >= steps.count) return;
    NSArray<NSString*>* w = [[steps[i] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet] componentsSeparatedByString:@" "];
    NSString* what = w[0];
    if (!kw_chosen->of) kw_chosen = kw_owns[0];
    NSWindow* window = kw_chosen->window;
    KWView* view = kw_chosen->view;
    int64_t number = kw_chosen->number;
    if ([@[ @"click", @"clicks", @"down", @"right", @"middle", @"type", @"mark", @"key", @"stroke" ] containsObject:what]) kw_play_focus(kw_chosen);
    static int kw_last_button;
    if ([@[ @"click", @"clicks", @"down", @"right", @"middle" ] containsObject:what]) kw_last_button = [what isEqualToString:@"right"] ? 1 : [what isEqualToString:@"middle"] ? 2 : 0;
    double wait = 0.03;
    const char* step = [steps[i] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet].UTF8String;
    if (kw_play_app(step) || kw_play_look(step, number)) {
        kw_play_after(wait, steps, i + 1);
        return;
    }
    NSPoint p = w.count > 2 ? [view convertPoint:NSMakePoint(w[1].doubleValue, w[2].doubleValue) toView:nil] : NSZeroPoint;
    /* `clicks 20 40 2`: the second click of a double one. */
    NSInteger clicks = [what isEqualToString:@"clicks"] && w.count > 3 ? w[3].integerValue : 1;
    NSEvent* (^mouse)(NSEventType) = ^(NSEventType t) {
        return [NSEvent mouseEventWithType:t location:p modifierFlags:w.count > 3 && clicks == 1 && t != NSEventTypeMouseMoved ? NSEventModifierFlagShift : 0 timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil eventNumber:0 clickCount:clicks pressure:1];
    };
    if ([what isEqualToString:@"click"] || [what isEqualToString:@"clicks"]) {
        [view mouseMoved:mouse(NSEventTypeMouseMoved)];
        [window sendEvent:mouse(NSEventTypeLeftMouseDown)];
        [window sendEvent:mouse(NSEventTypeLeftMouseUp)];
    } else if ([what isEqualToString:@"down"]) { [window sendEvent:mouse(NSEventTypeLeftMouseDown)];
    } else if ([what isEqualToString:@"drag"]) { [view mouseDragged:mouse(NSEventTypeLeftMouseDragged)];
    } else if ([what isEqualToString:@"up"]) {
        /* The button that went down last. */
        if (kw_last_button == 1) [view rightMouseUp:mouse(NSEventTypeRightMouseUp)];
        else if (kw_last_button == 2) kw_push((kw_event){ .kind = EV_UP, .window = number, .x = w[1].doubleValue, .y = w[2].doubleValue, .key = 2 });
        else [window sendEvent:mouse(NSEventTypeLeftMouseUp)];
    } else if ([what isEqualToString:@"move"]) { [view mouseMoved:mouse(NSEventTypeMouseMoved)];
    } else if ([what isEqualToString:@"carry"] || [what isEqualToString:@"drop"]) { kw_play_files(view, steps[i]);
    } else if ([what isEqualToString:@"scroll"]) { kw_push((kw_event){ .kind = EV_SCROLL, .window = number, .x = w[1].doubleValue, .y = w[2].doubleValue, .key = w.count > 4 ? (int64_t)(w[4].doubleValue * 64) : 0, .mods = (int64_t)(w[3].doubleValue * 64) });
    } else if ([what isEqualToString:@"glide"]) {
        /* `glide x y by times`, 120 in a second. */
        int64_t left = w[4].longLongValue;
        kw_push((kw_event){ .kind = EV_SCROLL, .window = number, .x = w[1].doubleValue, .y = w[2].doubleValue, .mods = (int64_t)(w[3].doubleValue * 64) });
        if (left > 1) {
            NSMutableArray* more = [steps mutableCopy];
            more[i] = [NSString stringWithFormat:@"glide %@ %@ %@ %lld", w[1], w[2], w[3], left - 1];
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 120), dispatch_get_main_queue(), ^{ kw_play(more, i); });
            return;
        }
    } else if ([what isEqualToString:@"type"]) { [view insertText:w.count == 1 ? @" " : [[w subarrayWithRange:NSMakeRange(1, w.count - 1)] componentsJoinedByString:@" "] replacementRange:NSMakeRange(NSNotFound, 0)];
    } else if ([what isEqualToString:@"mark"]) { [view setMarkedText:w.count > 1 ? w[1] : @"" selectedRange:NSMakeRange(0, 0) replacementRange:NSMakeRange(NSNotFound, 0)];
    } else if ([what isEqualToString:@"cancelmark"]) {
        /* The input method clears its preedit and forwards a key in the same turn. */
        [view setMarkedText:@"" selectedRange:NSMakeRange(0, 0) replacementRange:NSMakeRange(NSNotFound, 0)];
        kw_push((kw_event){ .kind = EV_KEY, .window = number, .key = w[1].longLongValue });
    } else if ([what isEqualToString:@"key"]) { kw_push((kw_event){ .kind = EV_KEY, .window = number, .key = w[1].longLongValue, .mods = w.count > 2 ? w[2].longLongValue : 0, .text = strdup(w.count > 3 ? w[3].UTF8String : "") });
    } else if ([what isEqualToString:@"stroke"]) {
        /* `stroke 8 n`, or `stroke 4 #6` for a key with a number: as the keyboard sends it, so that the menu bar gets it first. */
        NSString* key = [w[2] hasPrefix:@"#"] ? kw_key_of([w[2] substringFromIndex:1].longLongValue) : w[2];
        int64_t held = w[1].longLongValue;
        NSEventModifierFlags flags = (held & 1 ? NSEventModifierFlagShift : 0) | (held & 2 ? NSEventModifierFlagControl : 0) | (held & 4 ? NSEventModifierFlagOption : 0) | (held & 8 ? NSEventModifierFlagCommand : 0);
        NSEvent* e = [NSEvent keyEventWithType:NSEventTypeKeyDown location:NSZeroPoint modifierFlags:flags timestamp:NSProcessInfo.processInfo.systemUptime windowNumber:window.windowNumber context:nil characters:key charactersIgnoringModifiers:key isARepeat:NO keyCode:0];
        /* The background test has no system key window for the Close menu's responder chain. */
        NSMenuItem* close = [NSApp.windowsMenu itemWithTitle:@"Close"];
        close.target = window;
        if (!(held & 8) || ![window performKeyEquivalent:e]) [view keyDown:e];
        close.target = nil;
    } else if ([what isEqualToString:@"at"]) {
        NSRect all = NSScreen.mainScreen.visibleFrame;
        [window setFrameTopLeftPoint:NSMakePoint(NSMinX(all) + w[1].doubleValue, NSMaxY(all) - w[2].doubleValue)];
    } else if ([what isEqualToString:@"size"]) {
        /* The corner with the title stays. */
        NSRect old = window.frame, now = [window frameRectForContentRect:NSMakeRect(0, 0, w[1].doubleValue, w[2].doubleValue)];
        [window setFrame:NSMakeRect(old.origin.x, NSMaxY(old) - now.size.height, now.size.width, now.size.height) display:YES];
    } else if ([what isEqualToString:@"dark"]) { NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameDarkAqua];
    } else if ([what isEqualToString:@"light"]) { NSApp.appearance = [NSAppearance appearanceNamed:NSAppearanceNameAqua];
    } else if ([what isEqualToString:@"calm"]) {
        /* Less motion from here on. */
        pthread_mutex_lock(&kw_lock);
        kw_less_motion = true;
        pthread_mutex_unlock(&kw_lock);
        kw_push((kw_event){ .kind = EV_LOOK });
    } else if ([what isEqualToString:@"read"]) {
        kw_play_reader(w, ^{ kw_play_after(0.05, steps, i + 1); });
        return;
    } else if ([what isEqualToString:@"stop"] || [what isEqualToString:@"pass"]) {
        /* `stop`: the time stands still. `pass 100`: so many milliseconds go by at once. */
        kw_stop_clock(kw_clock() + (w.count > 1 ? w[1].doubleValue / 1000 : 0));
        for (KWOwn* o in kw_owns) kw_push((kw_event){ .kind = EV_TICK, .window = o->number });
    } else if ([what isEqualToString:@"answer"]) {
        /* `answer /a/path` or `answer yes`, and `answer` alone for no. */
        if (kw_open_question >= 0) kw_answer(kw_asker(kw_open_question), kw_open_question, w.count > 1, w.count > 1 ? [[w subarrayWithRange:NSMakeRange(1, w.count - 1)] componentsJoinedByString:@" "] : @"");
        kw_open_question = -1;
    } else if ([what isEqualToString:@"blink"]) { kw_can_blink = true;
    } else if ([what isEqualToString:@"menu"]) {
        /* `menu Undo`: chooses it, or says that it cannot be chosen. `menu` says what is in the menu bar. */
        NSString* title = [[w subarrayWithRange:NSMakeRange(1, w.count - 1)] componentsJoinedByString:@" "];
        NSMenuItem* item = title.length ? kw_item_titled(NSApp.mainMenu, title) : nil;
        /* The system would ask the window with the focus, which this one is not. */
        id to = item.target ?: view;
        if (!title.length) kw_say_bar(NSApp.mainMenu, 0);
        else if (!item) printf("menu: no %s\n", title.UTF8String);
        else if ([to validateMenuItem:item]) [NSApp sendAction:item.action to:to from:item]; else printf("menu: disabled\n");
    } else if ([what isEqualToString:@"middle"]) { kw_push((kw_event){ .kind = EV_DOWN, .window = number, .x = w[1].doubleValue, .y = w[2].doubleValue, .key = 2, .clicks = 1 });
    } else if ([what isEqualToString:@"cursor"]) { printf("cursor %lld\n", kw_chosen->cursor);
    } else if ([what isEqualToString:@"copied"]) { printf("copied %s\n", ([kw_board() stringForType:NSPasteboardTypeString] ?: @"").UTF8String);
    } else if ([what isEqualToString:@"right"]) { [view rightMouseDown:mouse(NSEventTypeRightMouseDown)];
    } else if ([what isEqualToString:@"pick"]) {
        /* `pick Large`: chooses it in the menu that is open, and `pick` alone closes that. */
        NSString* title = [[w subarrayWithRange:NSMakeRange(1, w.count - 1)] componentsJoinedByString:@" "];
        KWEntry* found = nil;
        for (KWEntry* e in kw_open_menu) if (!found && e->kind == IT_ITEM && [e->title isEqualToString:title]) found = e;
        if (!kw_open_menu) printf("pick: no menu is open\n");
        else if (found && !found->disabled) kw_push((kw_event){ .kind = EV_MENU, .window = found->window, .key = found->node, .mods = found->ident });
        else if (title.length) printf(found ? "pick: disabled\n" : "pick: no %s\n", title.UTF8String);
        kw_open_menu = nil;
    } else if ([what isEqualToString:@"window"]) {
        NSUInteger at = w.count > 1 ? (NSUInteger)w[1].integerValue : 0;
        if (at < kw_owns.count) kw_chosen = kw_owns[at]; else printf("window: there is no %lu\n", (unsigned long)at);
    } else if ([what isEqualToString:@"windows"]) {
        for (NSUInteger k = 0; k < kw_owns.count; k++) { NSSize s = kw_owns[k]->view.bounds.size; printf("window %lu %s, %g x %g%s\n", (unsigned long)k, kw_owns[k]->window.title.UTF8String, s.width, s.height, kw_owns[k] == kw_front ? ", has the focus" : ""); }
    } else if ([what isEqualToString:@"close"]) {
        if (window.styleMask & NSWindowStyleMaskClosable) [window performClose:nil]; else printf("close: it has no button for that\n");
    } else if ([what isEqualToString:@"wait"]) { wait = w[1].doubleValue / 1000;
    } else if ([what isEqualToString:@"hang"]) {
        /* `hang 100`: the main thread does nothing for so many milliseconds, as when the system is slow. */
        usleep((useconds_t)(w[1].doubleValue * 1000));
    } else if ([what isEqualToString:@"seen"]) { kw_play_seen(window, w[1].doubleValue, w[2].doubleValue);
    } else if ([what isEqualToString:@"settle"]) {
        if (!kw_is_settled()) { dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 50), dispatch_get_main_queue(), ^{ kw_play(steps, i); }); return; }
    } else if ([what isEqualToString:@"shot"]) { kw_push((kw_event){ .kind = EV_SHOT, .window = number, .text = strdup(w[1].UTF8String) }); wait = 0.2;
    } else if ([what isEqualToString:@"quit"]) { [NSApp terminate:nil]; }
    kw_play_after(wait, steps, i + 1);
}

/* ---- What a program says to the window. */
/* The window goes with the pointer, which is down on something that does nothing else. */
void kw_drag(void) { KWOwn* o = kw_own(); kw_later(^{ if (o->last_down && NSEvent.pressedMouseButtons & 1) [o->window performWindowDragWithEvent:o->last_down]; }); }

/* ---- Questions for the user that the system asks. The answer is an event with the same `number`. */
enum { ASK_OPEN = 1, ASK_FOLDER, ASK_SAVE, ASK_CONFIRM };
/* Each question has one answer, also when its window goes. */
static void kw_answer(KWOwn* o, int64_t number, bool is_yes, NSString* text) {
    if (!o || ![o->asks containsObject:@(number)]) return;
    [o->asks removeObject:@(number)];
    kw_push((kw_event){ .kind = EV_ANSWER, .window = o->number, .key = number, .mods = is_yes, .text = strdup(text.UTF8String ?: "") });
}
/* In a test nothing is shown. What the program says itself comes first. */
static void kw_play_question(int64_t number, NSString* title) {
    if (!kw_has_done()) { dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ kw_play_question(number, title); }); return; }
    printf("asks %s\n", title.UTF8String);
    kw_open_question = number;
}
/* `text` is a name to start with or an explanation, and `yes` and `no` are buttons. For files `yes` has the
   endings that they may have, with commas. */
void kw_ask(int64_t number, int64_t kind, const char* const parts[4], const int64_t lengths[4]) {
    @autoreleasepool {
        NSString* title = kw_string(parts[0], lengths[0]), *text = kw_string(parts[1], lengths[1]), *yes = kw_string(parts[2], lengths[2]), *no = kw_string(parts[3], lengths[3]);
        KWOwn* o = kw_own();
        kw_later(^{
            [o->asks addObject:@(number)];
            if (getenv("SAANRU_UI_PLAY")) { kw_play_question(number, title); return; }
            if (kind == ASK_CONFIRM) {
                NSAlert* a = [NSAlert new];
                a.messageText = title;
                a.informativeText = text;
                [a addButtonWithTitle:yes];
                if (no.length) [a addButtonWithTitle:no].keyEquivalent = @"\033";
                [a beginSheetModalForWindow:o->window completionHandler:^(NSModalResponse r) { kw_answer(o, number, r == NSAlertFirstButtonReturn, @""); }];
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
            [p beginSheetModalForWindow:o->window completionHandler:^(NSModalResponse r) { kw_answer(o, number, r == NSModalResponseOK, r == NSModalResponseOK ? p.URL.path : @""); }];
        });
    }
}

/* For when the pointer is over this window. */
void kw_cursor(int64_t c) {
    KWOwn* o = kw_own();
    if (c == o->cursor_said) return;
    o->cursor_said = c;
    kw_later(^{
        o->cursor = c;
        if (kw_pointed && kw_pointed != o) return;
        NSCursor* all[] = { NSCursor.arrowCursor, NSCursor.pointingHandCursor, NSCursor.IBeamCursor, NSCursor.operationNotAllowedCursor, NSCursor.openHandCursor, NSCursor.closedHandCursor, NSCursor.openHandCursor, NSCursor.arrowCursor, NSCursor.resizeLeftRightCursor, NSCursor.resizeUpDownCursor, NSCursor.crosshairCursor };
        [(c >= 0 && c < 11 ? all[c] : NSCursor.arrowCursor) set];
    });
}

/* Whose keys it has: 0 those of a Mac, 1 those of Linux. */
int64_t kw_kind(void) { return 0; }
/* What the middle button pastes. No Mac has that, so this is only for a test with the keys of Linux. */
static char* kw_held;
void kw_primary(const char* p, int64_t n) { free(kw_held); kw_held = strndup(p, (size_t)n); }
const char* kw_primary_text(void) { return kw_held ?: ""; }

void kw_copy(const char* p, int64_t n) {
    @autoreleasepool {
        NSString* s = [[NSString alloc] initWithBytes:p length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @"";
        kw_sync_main(^{ [kw_board() clearContents]; [kw_board() setString:s forType:NSPasteboardTypeString]; });
    }
}
const char* kw_paste(void) {
    static char* kept;
    free(kept);
    kept = NULL;
    kw_sync_main(^{ NSString* s = [kw_board() stringForType:NSPasteboardTypeString]; if (s) kept = strdup(s.UTF8String ?: ""); });
    return kept ? kept : "";
}

/* ---- Beginning and end. The main thread waits here until the program wants a window or ends. */
static dispatch_semaphore_t kw_wanted, kw_ready;
static bool kw_is_ended;

void kw_open(const char* title, int64_t n, int64_t w, int64_t h) {
    kw_title = strndup(title, (size_t)n);
    kw_first_size = CGSizeMake((double)w, (double)h);
    dispatch_semaphore_signal(kw_wanted);
    dispatch_semaphore_wait(kw_ready, DISPATCH_TIME_FOREVER);
    @autoreleasepool {
        mt_prepare();
        kw_draw_open();
        kw_fonts = [NSMutableDictionary new];
        kw_texts = [NSMutableDictionary new];
    }
    pthread_mutex_lock(&kw_lock);
    kw_opened = true;
    pthread_mutex_unlock(&kw_lock);
}

/* After the first frame. */
void kw_show(void) {
    KWOwn* o = kw_own();
    kw_later(^{
        const char* play = getenv("SAANRU_UI_PLAY");
        if (!o->of) return;
        if (play) kw_can_blink = false;
        /* The mouse of who sits here stays out of a play, and goes to what is below the window.
           But `read at` finds only windows that the mouse can meet, and the system needs a while to learn of a change. */
        if (play) { o->window.ignoresMouseEvents = !strstr(play, "read at"); [o->window orderFront:nil]; } else { [o->window makeKeyAndOrderFront:nil]; if (!o->number) [NSApp activateIgnoringOtherApps:YES]; }
        [o->window makeFirstResponder:o->view];
        /* One that opens behind others was never seen, so nobody says that it is not. */
        dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 2), dispatch_get_main_queue(), ^{ [kw_delegate see:o]; });
        if (play && o->number) kw_play_focus(o);
        if (play && !o->number) { kw_chosen = kw_front = o; kw_play([@(play) componentsSeparatedByString:@";"], 0); }
    });
}

static void sys_play(char* step) {
    kw_later(^{
        NSString* one = @(step);
        free(step);
        if (!kw_owns.count || !one) return;
        kw_chosen = kw_owns[0];
        kw_play(@[ one ], 0);
    });
}

/* The system makes a window lower that is higher than the screen. One that is played has the size that it is told, as its pictures have. */
@interface KWWindow : NSWindow
@end
@implementation KWWindow
- (NSRect)constrainFrameRect:(NSRect)r toScreen:(NSScreen*)s { return getenv("SAANRU_UI_PLAY") ? r : [super constrainFrameRect:r toScreen:s]; }
@end

/* On the main thread: makes a window, which is not shown yet. */
static void kw_make(kw_win* w, const char* title, NSSize size) {
    KWOwn* o = [KWOwn new];
    o->number = w->number;
    o->of = w;
    o->items_frame = -1;
    o->cursor = o->cursor_said = -1;
    o->asks = [NSMutableArray new];
    w->screen = mt_open(w->number, [CAMetalLayer layer]);
    o->screen = w->screen->it;
    w->sys = calloc(1, sizeof *w->sys);
    if (!w->sys) abort();
    w->sys->it = o;
    NSRect r = NSMakeRect(0, 0, size.width, size.height);
    NSWindowStyleMask style = NSWindowStyleMaskTitled | NSWindowStyleMaskMiniaturizable | (w->how.can_close ? NSWindowStyleMaskClosable : 0) | (w->how.can_resize ? NSWindowStyleMaskResizable : 0);
    NSWindow* window = o->window = [[KWWindow alloc] initWithContentRect:r styleMask:style backing:NSBackingStoreBuffered defer:NO];
    window.releasedWhenClosed = NO;
    window.title = @(title);
    window.delegate = kw_delegate;
    window.contentMinSize = NSMakeSize(w->how.least_w, w->how.least_h);
    window.acceptsMouseMovedEvents = YES;
    window.tabbingMode = NSWindowTabbingModeDisallowed;
    KWView* view = o->view = [[KWView alloc] initWithFrame:r];
    view->own = o;
    [view registerForDraggedTypes:@[ NSPasteboardTypeFileURL ]];
    view.wantsLayer = YES;
    view.layerContentsRedrawPolicy = NSViewLayerContentsRedrawNever;
    if (!w->how.has_bar) {
        window.styleMask |= NSWindowStyleMaskFullSizeContentView;
        window.titlebarAppearsTransparent = YES;
        window.titleVisibility = NSWindowTitleHidden;
    }
    if (w->how.glass) {
        /* The system blurs what is behind the window, and ours lies on that. */
        window.opaque = NO;
        window.backgroundColor = NSColor.clearColor;
        o->screen->layer.opaque = NO;
        NSView* all = [[NSView alloc] initWithFrame:r];
        NSView* glass = nil;
        Class clear = NSClassFromString(@"NSGlassEffectView");
        if (w->how.glass == 2 && clear) {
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
        for (NSView* v in @[ glass, view ]) { v.autoresizingMask = NSViewWidthSizable | NSViewHeightSizable; [all addSubview:v]; }
        window.contentView = all;
        view.frame = all.bounds;
    } else window.contentView = view;
    [view measure];
    /* Each a little below and beside the one that was in front. */
    if (!kw_owns.count) {
        [window center];
        /* `saanru preview` puts two programs beside each other. */
        double x, y;
        const char* at = getenv("SAANRU_UI_AT");
        NSRect all = NSScreen.mainScreen.visibleFrame;
        if (at && sscanf(at, "%lf %lf", &x, &y) == 2) [window setFrameTopLeftPoint:NSMakePoint(NSMinX(all) + x, NSMaxY(all) - y)];
    }
    else {
        NSWindow* last = kw_own_of(NSApp.keyWindow) ? NSApp.keyWindow : kw_owns.lastObject->window;
        [window setFrameTopLeftPoint:[last cascadeTopLeftFromPoint:NSMakePoint(NSMinX(last.frame) + 1, NSMaxY(last.frame) - 1)]];
    }
    [kw_owns addObject:o];
}
static void sys_open(kw_win* w, const char* title, double wide, double high) { kw_sync_main(^{ @autoreleasepool { kw_make(w, title, NSMakeSize(wide, high)); } }); }
static void sys_title(kw_win* w, const char* title) {
    KWOwn* o = w->sys->it;
    NSString* s = @(title);
    kw_later(^{ o->window.title = s; });
}
static void sys_close(kw_win* w) {
    KWOwn* o = w->sys->it;
    kw_sync_main(^{
        @autoreleasepool {
            kw_stop_ticks(o);
            [o->blink invalidate];
            o->blink = nil;
            [o->popup cancelTracking];
            if (kw_open_question >= 0 && kw_asker(kw_open_question) == o) kw_open_question = -1;
            while (o->window.attachedSheet) { NSWindow* s = o->window.attachedSheet; [o->window endSheet:s returnCode:NSModalResponseCancel]; if (o->window.attachedSheet == s) break; }
            for (NSNumber* n in [o->asks copy]) kw_answer(o, n.longLongValue, false, @"");
            [kw_owns removeObject:o];
            if (kw_pointed == o) kw_pointed = nil;
            if (kw_chosen == o) kw_chosen = kw_owns[0];
            if (kw_front == o) { kw_front = nil; kw_play_focus(kw_owns[0]); }
            o->of = NULL;
            o->window.delegate = nil;
            [o->window close];
            o->window.contentView = nil;
            o->elements = nil;
            o->outer = nil;
            o->focused = nil;
            o->window = nil;
            o->view = nil;
            o->screen = nil;
        }
    });
    w->sys->it = nil;
    free(w->sys);
}

/* The program ends with an error. On Linux the GPU has to be done with everything first. */
void kw_rest(void) {}
void kw_ends(int code) {}

static void* kw_program(void* arg) {
    int (*run)(void) = (int (*)(void))arg;
    int code = run();
    fflush(NULL);
    if (kw_opened) {
        kw_say_times();
        kw_on_main(^{
            if (kw_quit_pending && !code) [NSApp replyToApplicationShouldTerminate:YES];
            exit(code);
        });
        return NULL;
    }
    kw_is_ended = true;
    dispatch_semaphore_signal(kw_wanted);
    return (void*)(intptr_t)code;
}

/* What `main` does in a program that can have a window. */
#include "window/system.m"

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
        sys_begin();
        [NSApplication sharedApplication];
        /* A test stays behind the program that the user works with. */
        NSApp.activationPolicy = getenv("SAANRU_UI_PLAY") ? NSApplicationActivationPolicyProhibited : NSApplicationActivationPolicyRegular;
        kw_delegate = [KWDelegate new];
        NSApp.delegate = kw_delegate;
        kw_menu(@(kw_title), @[]);
        kw_owns = [NSMutableArray new];
        for (NSString* path in @[ @"voiceOverEnabled", @"switchControlEnabled" ]) [NSWorkspace.sharedWorkspace addObserver:kw_delegate forKeyPath:path options:NSKeyValueObservingOptionInitial context:NULL];
        kw_make(&kw_first, kw_title, NSSizeFromCGSize(kw_first_size));
        [kw_owns[0]->view look];
        dispatch_semaphore_signal(kw_ready);
        [NSApp run];
    }
    return 0;
}
