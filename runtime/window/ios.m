/* Windows on the iPhone and the iPad for `std::ui`: UIKit for the view, fingers, the keyboard and what the system asks. What draws and what letters are is the same as on the
   Mac. UIKit wants the main thread, so the program has one of its own here too, and the two meet in the queue of events.

   The main window is the whole screen, and a `window` of the view is a sheet over it. All of the program is in one view, a `KWView`. */
#import <UIKit/UIKit.h>
#import <CoreText/CoreText.h>
#import <ImageIO/ImageIO.h>
#import <UniformTypeIdentifiers/UniformTypeIdentifiers.h>
#import <UserNotifications/UserNotifications.h>
#include <crt_externs.h>
#include <termios.h>
#include "shared.h"
#include "events.c"
#include "draw.c"
#include "metal.m"
#include "remake.c"
#include "drop.c"
#include "told.c"
#import <objc/runtime.h>

static bool kw_opened;                          /* with the lock */
/* Only for the main thread. */
static NSString* kw_title;                      /* of the main window */
static CGSize kw_first_size;                    /* what the program wants, which only a play gives it */
static bool kw_is_play;                         /* steps come from SAANRU_UI_PLAY. The system is asked nothing then, and its menus and questions do not come up */
static bool kw_is_desk;                         /* for a test, with SAANRU_UI_DESKTOP: the window has the size that the program wants, there is a mouse, and the system says nothing. So all is as on a Mac */
@class KWView, KWPage, KWScroller, KWField, KWReader, KWSheet, KWItem, KWElement;
/* What the system has of one window. All is of the main thread, unless it says something else. */
@interface KWOwn : NSObject { @public
    int64_t number;
    kw_win* of;                                 /* NULL once the window is closed: something of the system can still hold this */
    MTScreen* screen;
    KWView* view;
    KWPage* page;
    KWSheet* sheet;                             /* around the page of a window that is not the main one, once it is shown (device.m) */
    CGSize wished;
    KWScroller* scroller;
    KWField* field;                             /* over the text with the focus, if there is one (typing.m) */
    KWReader* reader;                           /* over the text that the user selects something of, if there is one */
    NSString* title;
    CADisplayLink* link;
    NSTimer* timer, *blink;
    NSMutableArray<NSNumber*>* asks;            /* the numbers of its questions that have no answer yet */
    NSMutableDictionary<NSNumber*, KWElement*>* elements;   /* by their `ident`: voice.m */
    NSMutableArray* outer;                      /* those that are in no other one */
    KWElement* first;
    /* With the lock: */
    CGRect caret;
    NSArray<KWItem*>* items;                    /* for screen readers: the last ones, until the main thread takes them */
    int64_t items_anchor, items_caret;          /* what is selected in the input with the focus, in bytes */
    int64_t items_frame;                        /* how many frames there were then */
    bool is_asked;                              /* the program knows that it has to */
    /* Only for the program: */
    bool ticks;
}
@end
@implementation KWOwn
@end
struct sys_window { KWOwn* it; };
static KWOwn* kw_own(void) { return kw_on->sys->it; }     /* that of the window that the program has chosen */
static NSMutableArray<KWOwn*>* kw_owns;         /* all, the main one first */

/* All that `kw_next` and frames need of a system is in the layer and in UIKit. */
static void sys_own(kw_event* e) {}
static void sys_frame(double w, double h, double scale, int64_t size_number) {}
static void sys_shows(int64_t size_number) {}
static void sys_under(void) {}
static void sys_over(void);
static void sys_shown(void) {}

@compatibility_alias KWFont UIFont;
@compatibility_alias KWFontDescriptor UIFontDescriptor;
#define KW_SERIF UIFontDescriptorSystemDesignSerif
#define KW_ITALIC UIFontDescriptorTraitItalic
#include "apple.m"

static CADisplayLink* sys_link(KWOwn* o, id to) {
    /* A phone that folds has two screens, and the program goes from one to the other. */
    UIWindowScene* scene = ((UIView*)kw_owns[0]->view).window.windowScene;
    CADisplayLink* l = nil;
#if __IPHONE_OS_VERSION_MAX_ALLOWED >= 270000   /* the headers of Xcode 26 do not have it */
    if (@available(iOS 27, *)) l = [scene displayLinkWithTarget:to selector:@selector(tick:)];
#endif
    if (!l) l = [CADisplayLink displayLinkWithTarget:to selector:@selector(tick:)];
    l.preferredFrameRateRange = CAFrameRateRangeMake(60, 120, 120);
    return l;
}
/* The Mac has a function for that, and this finds the same. */
static NSUInteger kw_next_word(NSString* s, NSUInteger from, bool is_forward) {
    __block NSUInteger found = is_forward ? s.length : 0;
    NSRange all = is_forward ? NSMakeRange(from, s.length - from) : NSMakeRange(0, from);
    [s enumerateSubstringsInRange:all options:NSStringEnumerationByWords | NSStringEnumerationSubstringNotRequired | (is_forward ? 0 : NSStringEnumerationReverse) usingBlock:^(NSString* word, NSRange r, NSRange around, BOOL* stop) {
        found = is_forward ? NSMaxRange(r) : r.location;
        *stop = YES;
    }];
    return found;
}

/* ---- What a finger does. The program is asked with EV_FINGER when one goes down, since only the view knows whether an element takes it as the pointer there, and what it would
   scroll. Until the answer is there the finger waits, and all that waits is where it is, and whether it is still down. */
enum { FINGER_FREE, FINGER_TAKEN, FINGER_ASIDE, FINGER_UPRIGHT, FINGER_KINDS = 15, FINGER_SHOWS = 16, FINGER_STAYS = 32, FINGER_ASKED = 64, FINGER_READS = 128 };   /* as `meet_finger` in window.snru says it */
/* For each way, to the left, the right, up and down: what would be scrolled, how far that is, and how far it can go. */
typedef struct { int64_t node; double at, most; } kw_way_of;
typedef struct { int64_t finger; int means; double x, y; kw_way_of ways[4]; } kw_answer_of;
static kw_answer_of kw_finger_is;                    /* with the lock: the last one. `kw_drawn` tells of it */
static kw_way_of kw_ways[4];                    /* only for the program: those of the next one */
enum { SLOP = 10, FAR = 50 };                   /* so far a finger can move and still press, and so far it can go until it lets go of what it has pressed */

/* Scrolls as everything does on this system, with a push that gets slower and ends that give way. But it has nothing in it, and nobody sees it: it counts, and the program puts
   what it scrolls there. */
@interface KWScroller : UIScrollView <UIScrollViewDelegate> { @public __weak KWView* around; int64_t finger; int way[2]; bool is_led; }
- (void)rests;
- (bool)halt;
- (void)over;
@end

static void kw_reads_no_more(KWOwn* o);         /* typing.m */
static void kw_settle(KWOwn* o);

@interface KWView : UIView { @public
    KWOwn* own;
    bool is_down, is_up, is_pressed, is_held, has_moved, stops, wants_press;
    bool is_over_text;                          /* of the finger: what it does there but for scrolling is up to the system */
    bool is_wheel;                              /* there is none, but something scrolls as if there were */
    int means;
    __weak UITouch* touch;                      /* the one finger that counts as long as it is down */
    int64_t finger, settled;                    /* its number, and that of the last one that did not wait for its answer */
    CGPoint from, now, to;                      /* where it went down, where it is, and where a click is meant to be */
    int taps;
    kw_way_of ways[4];
    NSTimer* soon, *later;
    double keyboard;                            /* how high that is over this view */
    UIView* probe;                              /* nobody sees it: it grows as the keyboard comes, and says how far that is */
    CADisplayLink* rising;
    NSTimer* repeats;                           /* of a key that is down */
    int64_t button;                             /* that of the mouse that is down, as an event has it */
}
- (void)beginsAt:(CGPoint)p taps:(int)n;
- (void)movesTo:(CGPoint)p;
- (void)endsAt:(CGPoint)p;
- (void)tapsNow;
- (void)lost;
- (void)answered:(int64_t)number;
- (void)awaitAnswer;
- (void)scrollsAt:(CGPoint)p;
- (bool)keys:(NSSet<UIPress*>*)all isText:(bool)is_text;
- (void)endKeys;
- (void)push:(kw_event)e;
- (void)measure;
- (void)look;
@end

@implementation KWScroller
/* With nothing to scroll it would not look at fingers at all, and between two of them nobody knows yet what there is. */
- (void)rests { self.alwaysBounceVertical = self.alwaysBounceHorizontal = YES; }
- (bool)halt {
    bool was = self.isDecelerating;
    if (was) { [self setContentOffset:self.contentOffset animated:NO]; [self over]; }
    return was;
}
/* The finger has moved far enough to scroll. Whether it does, and what, is known by now, or soon. */
- (BOOL)gestureRecognizerShouldBegin:(UIGestureRecognizer*)g {
    if (g != self.panGestureRecognizer) return [super gestureRecognizerShouldBegin:g];
    /* A wheel, or two fingers beside the screen. */
    if (!g.numberOfTouches) [around scrollsAt:[g locationInView:around]];
    [around awaitAnswer];
    return [self takes:[self.panGestureRecognizer translationInView:around]] && [super gestureRecognizerShouldBegin:g];
}
- (bool)takes:(CGPoint)by {
    KWView* v = around;
    bool is_aside = fabs(by.x) > fabs(by.y);
    int kind = v->means & FINGER_KINDS;
    bool is_down = v->is_down;
    if (v->is_wheel) v->is_wheel = v->is_down = false;
    if (!is_down || v->means & FINGER_ASKED || v->is_held || kind == FINGER_TAKEN || kind == (is_aside ? FINGER_ASIDE : FINGER_UPRIGHT)) return false;
    int x = by.x > 0 ? 0 : 1, y = by.y > 0 ? 2 : 3;
    const kw_way_of* w = v->ways, *first = &w[is_aside ? x : y], *second = &w[is_aside ? y : x];
    if (!(first->most > 0)) return false;
    /* The other way too, if that is the same thing. */
    bool is_both = second->most > 0 && second->node == first->node;
    way[0] = is_aside || is_both ? x : -1;
    way[1] = !is_aside || is_both ? y : -1;
    finger = v->finger;
    is_led = false;
    CGSize s = self.bounds.size;
    self.contentSize = CGSizeMake(s.width + (way[0] < 0 ? 0 : w[x].most), s.height + (way[1] < 0 ? 0 : w[y].most));
    self.contentOffset = CGPointMake(way[0] < 0 ? 0 : w[x].at, way[1] < 0 ? 0 : w[y].at);
    self.alwaysBounceHorizontal = way[0] >= 0;
    self.alwaysBounceVertical = way[1] >= 0;
    is_led = true;
    return true;
}
/* There is more to scroll by now, or less. */
- (void)reaches:(double)aside down:(double)down of:(int64_t)number {
    if (!is_led || finger != number) return;
    CGSize s = self.bounds.size, all = self.contentSize;
    if (way[0] >= 0 && aside >= 0) all.width = s.width + aside;
    if (way[1] >= 0 && down >= 0) all.height = s.height + down;
    if (!CGSizeEqualToSize(all, self.contentSize)) self.contentSize = all;
}
- (void)scrollViewDidScroll:(UIScrollView*)s {
    if (!is_led) return;
    CGPoint at = self.contentOffset;
    [around push:(kw_event){ .kind = EV_GLIDE, .key = finger, .mods = way[0], .clicks = way[1], .x = at.x, .y = at.y }];
}
- (void)over {
    if (!is_led) return;
    is_led = false;
    [self rests];
    [around push:(kw_event){ .kind = EV_GLIDE, .key = finger, .mods = -1, .clicks = -1 }];
}
- (void)scrollViewDidEndDragging:(UIScrollView*)s willDecelerate:(BOOL)goes_on { if (!goes_on) [self over]; }
- (void)scrollViewDidEndDecelerating:(UIScrollView*)s { [self over]; }
@end

void kw_way(int64_t i, int64_t node, int64_t at, int64_t most) { if (i >= 0 && i < 4) kw_ways[i] = (kw_way_of){ node, (double)at / 64, (double)most / 64 }; }
void kw_finger(int64_t what, int64_t x, int64_t y) {
    KWOwn* o = kw_own();
    int64_t number = kw_e.key;
    pthread_mutex_lock(&kw_lock);
    kw_finger_is = (kw_answer_of){ .finger = number, .means = (int)what, .x = (double)x / 64, .y = (double)y / 64 };
    memcpy(kw_finger_is.ways, kw_ways, sizeof kw_ways);
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
    memset(kw_ways, 0, sizeof kw_ways);
    kw_later(^{ [o->view answered:number]; });
}
void kw_glided(int64_t aside, int64_t down) {
    KWOwn* o = kw_own();
    int64_t number = kw_e.key;
    kw_later(^{ [o->scroller reaches:(double)aside / 64 down:(double)down / 64 of:number]; });
}

/* ---- The view. */
/* A key as `KeyCode` in std/ui/mod.snru has it, or 0 if it is for a letter, and what is held with it. */
static int64_t kw_code(UIKeyboardHIDUsage u) {
    switch (u) {
    case UIKeyboardHIDUsageKeyboardReturnOrEnter: case UIKeyboardHIDUsageKeyboardReturn: case UIKeyboardHIDUsageKeypadEnter: return 1;
    case UIKeyboardHIDUsageKeyboardEscape: return 2;
    case UIKeyboardHIDUsageKeyboardTab: return 3;
    case UIKeyboardHIDUsageKeyboardDeleteOrBackspace: return 4;
    case UIKeyboardHIDUsageKeyboardDeleteForward: return 5;
    case UIKeyboardHIDUsageKeyboardUpArrow: return 6;
    case UIKeyboardHIDUsageKeyboardDownArrow: return 7;
    case UIKeyboardHIDUsageKeyboardLeftArrow: return 8;
    case UIKeyboardHIDUsageKeyboardRightArrow: return 9;
    case UIKeyboardHIDUsageKeyboardHome: return 10;
    case UIKeyboardHIDUsageKeyboardEnd: return 11;
    case UIKeyboardHIDUsageKeyboardPageUp: return 12;
    case UIKeyboardHIDUsageKeyboardPageDown: return 13;
    default: return u >= UIKeyboardHIDUsageKeyboardF1 && u <= UIKeyboardHIDUsageKeyboardF12 ? 101 + u - UIKeyboardHIDUsageKeyboardF1 : 0;
    }
}
static int64_t kw_mods(UIKeyModifierFlags f) {
    return (f & UIKeyModifierShift ? 1 : 0) | (f & UIKeyModifierControl ? 2 : 0) | (f & UIKeyModifierAlternate ? 4 : 0) | (f & UIKeyModifierCommand ? 8 : 0);
}
@implementation KWView
+ (Class)layerClass { return CAMetalLayer.class; }
- (instancetype)initWithFrame:(CGRect)r {
    if (!(self = [super initWithFrame:r])) return nil;
    self.opaque = YES;
    probe = [UIView new];
    probe.userInteractionEnabled = NO;
    [self addSubview:probe];
    [self registerForTraitChanges:@[ UITraitUserInterfaceStyle.class, UITraitPreferredContentSizeCategory.class ] withAction:@selector(look)];
    return self;
}
/* What a user does here, unless the window is closed already. */
- (void)push:(kw_event)e {
    if (!own || !own->of) { free(e.text); return; }
    if (e.kind == EV_DOWN) kw_settle(own);
    e.window = own->number;
    kw_push(e);
}
- (void)push:(int)kind at:(CGPoint)p key:(int64_t)key clicks:(int64_t)clicks { [self push:(kw_event){ .kind = kind, .x = p.x, .y = p.y, .key = key, .clicks = clicks }]; }
/* Nobody presses it any more, and nothing happens. */
- (void)letGo { [self push:EV_UP at:CGPointMake(-1, -1) key:0 clicks:-1]; }

/* Fingers, and the pointer of a mouse, which some have with an iPad. While one finger is down others do nothing, wherever they are: the field is a view of its own, which hands on what it gets. */
static bool kw_is_mouse(UITouch* t) { return t.type == UITouchTypeIndirectPointer; }
- (bool)counts:(NSSet<UITouch*>*)all { return touch && [all containsObject:touch]; }
- (void)mouse:(int)kind with:(UITouch*)t of:(UIEvent*)e {
    if (kind == EV_DOWN) button = e.buttonMask & UIEventButtonMaskSecondary ? 1 : 0;
    CGPoint p = [t locationInView:self];
    [self push:(kw_event){ .kind = kind, .x = p.x, .y = p.y, .key = kind == EV_MOVE ? 0 : button, .mods = kw_mods(e.modifierFlags), .clicks = kind == EV_DOWN ? (int64_t)MAX(t.tapCount, 1u) : 0 }];
}
- (void)touchesBegan:(NSSet<UITouch*>*)all withEvent:(UIEvent*)e {
    UITouch* t = all.anyObject;
    if (kw_is_mouse(t)) { [self mouse:EV_DOWN with:t of:e]; return; }
    if (is_down && !is_up) return;
    touch = t;
    [self beginsAt:[t locationInView:self] taps:(int)t.tapCount];
}
- (void)touchesMoved:(NSSet<UITouch*>*)all withEvent:(UIEvent*)e {
    UITouch* t = all.anyObject;
    if (kw_is_mouse(t)) [self mouse:EV_MOVE with:t of:e]; else if ([self counts:all]) [self movesTo:[touch locationInView:self]];
}
- (void)touchesEnded:(NSSet<UITouch*>*)all withEvent:(UIEvent*)e {
    UITouch* t = all.anyObject;
    if (kw_is_mouse(t)) [self mouse:EV_UP with:t of:e]; else if ([self counts:all]) [self endsAt:[touch locationInView:self]];
}
/* The system has it now, or it scrolls. */
- (void)touchesCancelled:(NSSet<UITouch*>*)all withEvent:(UIEvent*)e { if (kw_is_mouse(all.anyObject)) [self letGo]; else if ([self counts:all]) [self lost]; }
- (void)hovers:(UIHoverGestureRecognizer*)g {
    bool is_gone = g.state == UIGestureRecognizerStateEnded || g.state == UIGestureRecognizerStateCancelled;
    [self push:is_gone ? EV_LEAVE : EV_MOVE at:[g locationInView:self] key:0 clicks:0];
}

- (void)wait:(bool)on {
    [soon invalidate];
    [later invalidate];
    soon = later = nil;
    if (!on) return;
    __weak KWView* me = self;
    soon = [NSTimer timerWithTimeInterval:0.08 repeats:NO block:^(NSTimer* t) { [me pressSoon]; }];
    later = [NSTimer timerWithTimeInterval:0.5 repeats:NO block:^(NSTimer* t) { [me stays]; }];
    for (NSTimer* t in @[ soon, later ]) [NSRunLoop.mainRunLoop addTimer:t forMode:NSRunLoopCommonModes];
}
- (void)asksAt:(CGPoint)p taps:(int)n {
    static int64_t count;
    is_down = true;
    is_up = is_pressed = is_held = has_moved = wants_press = is_over_text = false;
    from = now = to = p;
    taps = n;
    means = FINGER_ASKED;
    finger = ++count;
    [self push:EV_FINGER at:p key:finger clicks:n];
}
/* A tap at a place, with all that a mouse would do there. */
- (void)tapsAt:(CGPoint)p {
    if (!is_pressed) [self push:EV_DOWN at:p key:0 clicks:taps];
    is_pressed = false;
    [self push:EV_UP at:p key:0 clicks:0];
    [self push:EV_LEAVE at:p key:0 clicks:0];
}
/* A finger is up again, and the program is busy and has not yet said what it was for. If it did not move, all it can have been is a tap. Another finger comes after that, and so does a letter. */
- (void)tapsNow {
    if (!is_down || !is_up || has_moved || stops || is_over_text) return;
    settled = finger;
    is_down = false;
    [self wait:false];
    [self tapsAt:from];
}
- (void)beginsAt:(CGPoint)p taps:(int)n {
    [self tapsNow];
    /* One that stops what still glides does nothing else. */
    stops = [own->scroller halt];
    [self asksAt:p taps:n];
    [self wait:true];
}
- (void)scrollsAt:(CGPoint)p {
    if (is_down) return;
    stops = is_wheel = true;
    [self asksAt:p taps:0];
}
/* The program has said what the finger is for. Now it does what it did meanwhile. */
- (void)answered:(int64_t)number {
    pthread_mutex_lock(&kw_lock);
    kw_answer_of a = kw_finger_is;
    pthread_mutex_unlock(&kw_lock);
    if (number <= settled || a.finger != number || (is_down && finger == number && !(means & FINGER_ASKED))) return;
    /* It is something else by now, so nobody else says that this one has gone. */
    if (!is_down || finger != number) { if ((a.means & FINGER_KINDS) == FINGER_TAKEN) [self letGo]; return; }
    means = a.means;
    to = CGPointMake(a.x, a.y);
    memcpy(ways, a.ways, sizeof ways);
    if ((means & FINGER_KINDS) == FINGER_TAKEN) [self wait:false];
    else if (wants_press) [self pressSoon];
    if (!CGPointEqualToPoint(now, from)) [self movesTo:now];
    if (is_up) [self endsAt:now];
}
/* Waits for that, but not for long. */
- (void)awaitAnswer {
    if (!is_down || !(means & FINGER_ASKED)) return;
    struct timespec until = kw_until(0.1);
    pthread_mutex_lock(&kw_lock);
    while (kw_finger_is.finger < finger) if (pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
    bool is_there = kw_finger_is.finger == finger;
    pthread_mutex_unlock(&kw_lock);
    if (is_there) [self answered:finger];
}
/* A button shows that it is pressed, but not when the finger only comes by to scroll. */
- (void)pressSoon {
    if (!is_down || has_moved || is_held || is_pressed || stops || is_over_text) return;
    if (means & FINGER_ASKED) { wants_press = true; return; }
    if (!(means & FINGER_SHOWS) || means & FINGER_KINDS) return;
    is_pressed = true;
    [self push:EV_DOWN at:to key:0 clicks:taps];
}
/* A finger that stays is the right button of a mouse, or chooses a word to read. */
- (void)stays {
    if (!is_down || has_moved || stops || is_over_text || means & (FINGER_ASKED | FINGER_KINDS) || !(means & (FINGER_STAYS | FINGER_READS))) return;
    if (is_pressed) { is_pressed = false; [self letGo]; }
    is_held = true;
    [[[UIImpactFeedbackGenerator alloc] initWithStyle:UIImpactFeedbackStyleMedium] impactOccurred];
    if (means & FINGER_READS) { [self push:EV_HELD at:to key:0 clicks:0]; return; }
    [self push:EV_DOWN at:to key:1 clicks:1];
    [self push:EV_UP at:to key:1 clicks:0];
}
- (void)movesTo:(CGPoint)p {
    if (!is_down) return;
    now = p;
    double dx = p.x - from.x, dy = p.y - from.y, far = hypot(dx, dy);
    int kind = means & FINGER_KINDS;
    if (!(means & FINGER_ASKED) && kind == FINGER_TAKEN) { [self push:EV_MOVE at:p key:0 clicks:0]; return; }
    if (is_held || (!has_moved && far < SLOP)) return;
    if (!has_moved) { has_moved = true; [self wait:false]; }
    if (means & FINGER_ASKED) return;
    if (kind == (fabs(dx) > fabs(dy) ? FINGER_ASIDE : FINGER_UPRIGHT)) {
        means = FINGER_TAKEN;
        [self push:EV_DOWN at:to key:0 clicks:1];
        [self push:EV_MOVE at:p key:0 clicks:0];
        return;
    }
    if (is_pressed && far > FAR) { is_pressed = false; [self letGo]; }
}
- (void)endsAt:(CGPoint)p {
    if (!is_down) return;
    now = p;
    if (means & FINGER_ASKED) {
        is_up = true;
        /* What is typed from now on does not belong to the word that is being put together. */
        if (!has_moved && !stops && !is_over_text) kw_settle(own);
        return;
    }
    [self wait:false];
    is_down = false;
    if ((means & FINGER_KINDS) == FINGER_TAKEN) {
        [self push:EV_UP at:p key:0 clicks:0];
        [self push:EV_LEAVE at:p key:0 clicks:0];
        return;
    }
    if (is_held || stops || is_over_text || (has_moved && !is_pressed)) return;
    /* Two taps choose a word, as everywhere on this system. */
    if (taps == 2 && means & FINGER_READS) { [self push:EV_HELD at:to key:0 clicks:0]; return; }
    kw_reads_no_more(own);
    [self tapsAt:to];
}
- (void)lost {
    if (!is_down) return;
    [self wait:false];
    is_down = false;
    if (is_pressed || (!(means & FINGER_ASKED) && (means & FINGER_KINDS) == FINGER_TAKEN)) { [self letGo]; [self push:EV_LEAVE at:now key:0 clicks:0]; }
    is_pressed = false;
}

/* ---- How large it is, and what covers it. */
- (void)layoutSubviews {
    [super layoutSubviews];
    if (own) own->scroller.frame = self.bounds;
    [self measure];
}
/* The window gets its new size together with what is drawn for it: this waits for the program, but not for long. */
- (void)measure {
    kw_win* w = own ? own->of : NULL;
    CGSize s = self.bounds.size;
    if (!w || s.width < 1 || s.height < 1) return;
    double scale = kw_is_desk ? 2 : self.traitCollection.displayScale > 0 ? self.traitCollection.displayScale : 3;
    pthread_mutex_lock(&kw_lock);
    if (s.width == w->w && s.height == w->h && scale == w->scale) { pthread_mutex_unlock(&kw_lock); return; }
    w->w = s.width; w->h = s.height; w->scale = scale;
    int64_t mine = ++w->asked_size;
    bool is_open = kw_opened && w->frames_drawn && !kw_is_asleep;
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
- (void)safeAreaInsetsDidChange { [super safeAreaInsetsDidChange]; [self covers]; }
/* What lies over it: a camera and a clock, the bar at its lower edge, and a keyboard. */
- (void)covers {
    kw_win* w = own ? own->of : NULL;
    if (!w || kw_is_desk) return;
    UIEdgeInsets s = self.safeAreaInsets;
    double all[5] = { s.left, s.top, s.right, s.bottom, keyboard };
    pthread_mutex_lock(&kw_lock);
    bool is_new = memcmp(all, w->covered, sizeof all);
    memcpy(w->covered, all, sizeof all);
    pthread_mutex_unlock(&kw_lock);
    if (is_new) [self push:(kw_event){ .kind = EV_SIZE }];
}
/* It comes up or goes, and what is above it goes with it. */
- (void)keyboard:(NSNotification*)n {
    if (!self.window || kw_is_desk) return;
    CGRect over = [self convertRect:[n.userInfo[UIKeyboardFrameEndUserInfoKey] CGRectValue] fromCoordinateSpace:self.window.screen.coordinateSpace], mine = self.bounds;
    /* One that floats covers nothing that the program could leave free. */
    bool is_there = CGRectIntersectsRect(over, mine) && CGRectGetMaxY(over) >= CGRectGetMaxY(mine) - 1;
    double high = is_there ? CGRectGetMaxY(mine) - MAX(CGRectGetMinY(over), 0) : 0, time = [n.userInfo[UIKeyboardAnimationDurationUserInfoKey] doubleValue];
    UIViewAnimationOptions curve = (UIViewAnimationOptions)[n.userInfo[UIKeyboardAnimationCurveUserInfoKey] integerValue] << 16;
    [rising invalidate];
    rising = nil;
    if (!(time > 0)) { probe.frame = CGRectMake(0, 0, 1, high); [self rises:high]; return; }
    rising = [CADisplayLink displayLinkWithTarget:self selector:@selector(rise:)];
    [rising addToRunLoop:NSRunLoop.mainRunLoop forMode:NSRunLoopCommonModes];
    CADisplayLink* mine_only = rising;
    [UIView animateWithDuration:time delay:0 options:curve | UIViewAnimationOptionBeginFromCurrentState animations:^{ self->probe.frame = CGRectMake(0, 0, 1, high); } completion:^(BOOL is_done) {
        if (self->rising != mine_only) return;
        [self->rising invalidate];
        self->rising = nil;
        [self rises:high];
    }];
}
- (void)rise:(CADisplayLink*)l { [self rises:(probe.layer.presentationLayer ?: probe.layer).frame.size.height]; }
- (void)rises:(double)high { keyboard = high; [self covers]; }

/* ---- What its user has chosen. All windows are dark or light together. */
- (void)look {
    if (!own || own->number) return;
    pthread_mutex_lock(&kw_lock);
    kw_is_dark = self.traitCollection.userInterfaceStyle == UIUserInterfaceStyleDark;
    /* There only steps say such things. */
    if (!kw_is_desk) {
        kw_less_motion = UIAccessibilityIsReduceMotionEnabled();
        kw_letters = round(100 * [UIFont preferredFontForTextStyle:UIFontTextStyleBody compatibleWithTraitCollection:self.traitCollection].pointSize / 17);
    }
    pthread_mutex_unlock(&kw_lock);
    [self push:(kw_event){ .kind = EV_LOOK }];
}
- (void)calm:(NSNotification*)n { [self look]; }

/* ---- Keys of a real keyboard. */
- (BOOL)canBecomeFirstResponder { return own && own->of; }
/* Those for letters go to the keyboard of the system while somebody types, which combines them. Returns whether the program has all of them. */
- (bool)keys:(NSSet<UIPress*>*)all isText:(bool)is_text {
    bool has_all = true;
    [self tapsNow];
    for (UIPress* p in all) {
        UIKey* k = p.key;
        int64_t code = k ? kw_code(k.keyCode) : 0, mods = k ? kw_mods(k.modifierFlags) : 0;
        NSString* sign = code ? @"" : mods & (2 | 8) ? k.charactersIgnoringModifiers : is_text ? nil : k.characters;
        if (!code && !sign.length) { has_all = false; continue; }
        kw_event e = { .kind = code || mods & (2 | 8) ? EV_KEY : EV_TEXT, .key = code, .mods = mods };
        __weak KWView* me = self;
        void (^press)(void) = ^{ kw_event one = e; one.text = strdup(sign.UTF8String ?: ""); [me push:one]; };
        press();
        [self endKeys];
        if (code < 4 || code > 13) continue;
        repeats = [NSTimer timerWithTimeInterval:0.04 repeats:YES block:^(NSTimer* t) { press(); }];
        repeats.fireDate = [NSDate dateWithTimeIntervalSinceNow:0.4];
        [NSRunLoop.mainRunLoop addTimer:repeats forMode:NSRunLoopCommonModes];
    }
    return has_all;
}
- (void)endKeys { [repeats invalidate]; repeats = nil; }
- (void)pressesBegan:(NSSet<UIPress*>*)all withEvent:(UIPressesEvent*)e { if (![self keys:all isText:false]) [super pressesBegan:all withEvent:e]; }
- (void)pressesEnded:(NSSet<UIPress*>*)all withEvent:(UIPressesEvent*)e { [self endKeys]; [super pressesEnded:all withEvent:e]; }
- (void)pressesCancelled:(NSSet<UIPress*>*)all withEvent:(UIPressesEvent*)e { [self endKeys]; [super pressesCancelled:all withEvent:e]; }
@end

/* ---- The clock and the signs beside it are the system's, and dark or light. What the program has painted behind them decides that, as they could not be read otherwise. */
static int kw_signs;                            /* 1: dark ones, 2: light ones, 0: as the system has them */
/* How bright a place is, from 0 to 1, or below 0 if nobody knows. `is` is how it was before what is in this layer. */
static float kw_bright_at(const kw_layer_of* l, float x, float y, float is) {
    for (size_t i = 0; i < l->ops.count; i++) {
        const kw_op* o = &l->ops.all[i];
        if (o->kind == OP_LAYER && !kw_layers[o->at].is_moved && kw_layers[o->at].opacity >= 0.5f) is = kw_bright_at(&kw_layers[o->at], x, y, is);
        for (size_t k = o->at; o->kind == OP_DRAW && k < o->at + o->count; k++) {
            const kw_shape* s = &kw_shapes[k];
            int kind = (int)s->more.x;
            bool is_gradient = kind == SH_GRADIENT || kind == SH_RADIAL || kind == SH_CONIC;
            if (kind != SH_BOX && !is_gradient) continue;
            if (x < fmaxf(s->box.x, s->clip.x) || x > fminf(s->box.x + s->box.z, s->clip.z) || y < fmaxf(s->box.y, s->clip.y) || y > fminf(s->box.y + s->box.w, s->clip.w)) continue;
            float light = 0, part = 0;
            int first = is_gradient ? (int)s->from.x : 0, count = is_gradient ? (int)s->more.w : 1;
            for (int j = 0; j < count; j++) {
                kw_v4 c = is_gradient ? kw_stops[first + j].color : s->color;
                int space = is_gradient ? (int)s->from.z : IN_SCREEN;
                light += (space == IN_SCREEN ? 0.2126f * kw_light(c.x) + 0.7152f * kw_light(c.y) + 0.0722f * kw_light(c.z) : space == IN_HSL ? kw_light(c.y) : c.x * c.x * c.x) / (float)count;
                part += c.w / (float)count;
            }
            if (is >= 0) is += (light - is) * part; else if (part > 0.5f) is = light;
        }
    }
    return is;
}
static void sys_over(void) {
    static int was;
    if (kw_on->number || kw_is_desk) return;
    pthread_mutex_lock(&kw_lock);
    double left = kw_on->covered[0], above = kw_on->covered[1], right = kw_on->covered[2];
    pthread_mutex_unlock(&kw_lock);
    /* Where the clock is: at the left above, or beside the camera. On the other side can be something else, but all signs have one color. */
    bool is_beside = above < 20 && fmax(left, right) >= 20;
    if (above < 20 && !is_beside) return;
    float x = is_beside ? (float)((right > left ? kw_on->w - right / 2 : left / 2) * kw_px) : (float)kw_frame_w * 0.12f;
    float is = kw_bright_at(&kw_layers[0], x, (float)((is_beside ? 92 : above / 2) * kw_px), -1);
    int signs = is < 0 ? 0 : is > 0.3f ? 1 : 2;
    if (signs == was) return;
    was = signs;
    kw_later(^{ kw_signs = signs; [UIView animateWithDuration:0.2 animations:^{ [(UIViewController*)kw_owns.firstObject->page setNeedsStatusBarAppearanceUpdate]; }]; });
}

/* What has the view. */
@interface KWPage : UIViewController { @public KWOwn* own; }
@end
@implementation KWPage
- (void)loadView {
    if (!kw_is_desk) { self.view = own->view; return; }
    self.view = [UIView new];
    self.view.backgroundColor = UIColor.grayColor;
    own->view.frame = CGRectMake(0, 0, kw_first_size.width, kw_first_size.height);
    [self.view addSubview:own->view];
}
- (UIInterfaceOrientationMask)supportedInterfaceOrientations { return UIInterfaceOrientationMaskAll; }
- (UIStatusBarStyle)preferredStatusBarStyle { return kw_signs == 1 ? UIStatusBarStyleDarkContent : kw_signs == 2 ? UIStatusBarStyleLightContent : UIStatusBarStyleDefault; }
@end


/* ---- What a program says to the window. */
void kw_drag(void) {}
void kw_cursor(int64_t c) {}
void kw_cancel_quit(void) {}
int64_t kw_kind(void) { return kw_is_desk ? 0 : 2; }
/* What the middle button pastes, which is only for a test with the keys of Linux. */
static char* kw_held;
void kw_primary(const char* p, int64_t n) { free(kw_held); kw_held = strndup(p, (size_t)n); }
const char* kw_primary_text(void) { return kw_held ?: ""; }

/* A test does not touch what the user has copied. */
static UIPasteboard* kw_board(void) {
    static UIPasteboard* own;
    if (!kw_is_play) return UIPasteboard.generalPasteboard;
    if (!own) own = [UIPasteboard pasteboardWithUniqueName];
    return own;
}
void kw_copy(const char* p, int64_t n) {
    @autoreleasepool {
        NSString* s = kw_string(p, n);
        kw_sync_main(^{ kw_board().string = s; });
    }
}
#include "typing.m"
const char* kw_paste(void) {
    static char* kept;
    free(kept);
    kept = NULL;
    kw_sync_main(^{ NSString* s = kw_pasted ?: kw_board().string; kw_pasted = nil; if (s) kept = strdup(s.UTF8String ?: ""); });
    return kept ? kept : "";
}

#include "device.m"
#include "voice.m"
#include "steps.m"

/* ---- Beginning and end. The main thread waits until the program wants a window or ends, but not for long: the system stops a program that says nothing. */
static dispatch_semaphore_t kw_wanted, kw_ready;
static bool kw_is_ended, kw_has_begun;          /* with the lock: the program is over, or UIKit has the main thread */

void kw_open(const char* title, int64_t n, int64_t w, int64_t h) {
    kw_title = [[NSString alloc] initWithBytes:title length:(NSUInteger)n encoding:NSUTF8StringEncoding] ?: @"";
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
/* After the first frame: a window that is not the main one comes up with something in it. */
void kw_show(void) {
    KWOwn* o = kw_own();
    if (kw_is_play) kw_play_shown(o);
    if (kw_is_desk || !o->number) return;
    kw_later(^{ if (o->of && !o->sheet) { o->sheet = kw_sheet_for(o, o->wished.width, o->wished.height); kw_stack(); } });
}

/* On the main thread: makes what belongs to a window. */
static KWOwn* kw_make(kw_win* w, NSString* title) {
    KWOwn* o = [KWOwn new];
    o->number = w->number;
    o->of = w;
    o->title = title;
    o->items_frame = -1;
    o->asks = [NSMutableArray new];
    /* It gets its size from what it is put into. */
    KWView* view = o->view = [[KWView alloc] initWithFrame:CGRectMake(0, 0, kw_first_size.width, kw_first_size.height)];
    w->screen = mt_open(w->number, (CAMetalLayer*)view.layer);
    o->screen = w->screen->it;
    w->sys = calloc(1, sizeof *w->sys);
    if (!w->sys) abort();
    w->sys->it = o;
    view->own = o;
    view.multipleTouchEnabled = NO;
    view.opaque = view.layer.opaque = !w->how.glass;
    KWScroller* s = o->scroller = [[KWScroller alloc] initWithFrame:view.bounds];
    s->around = view;
    s.hidden = YES;
    s.delegate = s;
    s.directionalLockEnabled = YES;
    s.contentInsetAdjustmentBehavior = UIScrollViewContentInsetAdjustmentNever;
    s.scrollsToTop = NO;
    [s rests];
    [view addSubview:s];
    [view addGestureRecognizer:s.panGestureRecognizer];
    [view addGestureRecognizer:[[UIHoverGestureRecognizer alloc] initWithTarget:view action:@selector(hovers:)]];
    [view addInteraction:[[UIDropInteraction alloc] initWithDelegate:view]];
    NSNotificationCenter* c = NSNotificationCenter.defaultCenter;
    [c addObserver:view selector:@selector(keyboard:) name:UIKeyboardWillChangeFrameNotification object:nil];
    [c addObserver:view selector:@selector(calm:) name:UIAccessibilityReduceMotionStatusDidChangeNotification object:nil];
    [c addObserver:view selector:@selector(reads:) name:UIAccessibilityVoiceOverStatusDidChangeNotification object:nil];
    [c addObserver:view selector:@selector(reads:) name:UIAccessibilitySwitchControlStatusDidChangeNotification object:nil];
    KWPage* page = o->page = [KWPage new];
    page->own = o;
    [kw_owns addObject:o];
    return o;
}
static void sys_open(kw_win* w, const char* title, double wide, double high) {
    kw_sync_main(^{
        @autoreleasepool {
            KWOwn* o = kw_make(w, @(title));
            CGSize most = kw_owns[0]->view.bounds.size;
            o->wished = CGSizeMake(wide, high);
            /* About as large as its sheet will be. */
            bool is_wide = kw_is_desk || most.width >= 600;
            o->view.frame = CGRectMake(0, 0, is_wide ? wide : most.width, kw_is_desk ? high : MIN(high, most.height - 110));
            [o->view measure];
        }
    });
}
static void sys_title(kw_win* w, const char* title) { KWOwn* o = w->sys->it; NSString* s = @(title); kw_later(^{ o->title = s; o->page.title = s; }); }
static void sys_close(kw_win* w) {
    KWOwn* o = w->sys->it;
    kw_sync_main(^{
        @autoreleasepool {
            kw_stop_ticks(o);
            [o->blink invalidate];
            o->blink = nil;
            if (kw_open_question >= 0 && kw_asker(kw_open_question) == o) kw_open_question = -1;
            for (NSNumber* n in [o->asks copy]) kw_answer(o, n.longLongValue, false, @"");
            [kw_owns removeObject:o];
            if (kw_chosen == o) kw_chosen = kw_owns[0];
            if (kw_front == o) { kw_front = nil; kw_play_focus(kw_owns[0]); }
            o->of = NULL;
            /* What it shows stays until it is out of sight. */
            if (o->sheet) { kw_stack(); [kw_owns.lastObject->view push:(kw_event){ .kind = EV_FOCUS, .key = 1 }]; }
            [NSNotificationCenter.defaultCenter removeObserver:o->view];
            [o->view endKeys];
            [o->view wait:false];
            /* Each of these has this one, so none of them would ever go. */
            o->field = nil;
            o->reader = nil;
            o->view = nil;
            o->screen = nil;
            o->scroller = nil;
            o->page = nil;
            o->sheet = nil;
            o->elements = nil;
            o->outer = nil;
            o->first = nil;
        }
    });
    w->sys->it = nil;
    free(w->sys);
}

/* The program ends with an error. */
void kw_rest(void) {}
/* In the simulator `saanru run` says where the program writes what it prints. The tool between them can end before it has handed on all of it. */
static void kw_prints_to(const char* name, int to) {
    const char* path = getenv(name);
    int way = path ? open(path, O_WRONLY | O_CLOEXEC) : -1;
    if (way < 0) return;
    dup2(way, to);
    close(way);
}
/* Tells `saanru run` with what status it ends. Only what can be called while a signal is handled is in this. */
static int kw_status = -1;
void kw_ends(int code) {
    /* On a phone both are a terminal, and what nobody has read from it by the end is lost. */
    tcdrain(STDOUT_FILENO);
    tcdrain(STDERR_FILENO);
    if (kw_status < 0) return;
    char text[4] = { '0' + code / 100 % 10, '0' + code / 10 % 10, '0' + code % 10, '\n' };
    if (write(kw_status, text, 4) == 4) close(kw_status);
    kw_status = -1;
}

static void* kw_program(void* arg) {
    int (*run)(void) = (int (*)(void))arg;
    int code = run();
    fflush(NULL);
    if (kw_opened) kw_say_times();
    pthread_mutex_lock(&kw_lock);
    kw_is_ended = true;
    bool has_begun = kw_has_begun;
    pthread_mutex_unlock(&kw_lock);
    kw_ends(code & 255);
    if (has_begun) exit(code);
    dispatch_semaphore_signal(kw_wanted);
    return (void*)(intptr_t)code;
}

/* The one scene of the program. The system can take it away while nobody looks, and make another one later, which has the same view then. */
@interface KWScene : UIResponder <UIWindowSceneDelegate>
@property(nonatomic, strong) UIWindow* window;
@end
@implementation KWScene
- (void)scene:(UIScene*)scene willConnectToSession:(UISceneSession*)session options:(UISceneConnectionOptions*)options {
    bool is_first = !kw_owns.count;
    if (is_first) kw_make(&kw_first, kw_title ?: @"");
    KWOwn* o = kw_owns[0];
    self.window = [[UIWindow alloc] initWithWindowScene:(UIWindowScene*)scene];
    self.window.rootViewController = o->page;
    scene.title = o->title;
    /* What one sees through the program, if it has glass. Behind a sheet the system has its own. */
    self.window.backgroundColor = UIColor.systemBackgroundColor;
    [self.window makeKeyAndVisible];
    [self.window layoutIfNeeded];
    [o->view measure];
    [o->view covers];
    [o->view look];
    [o->view reads:nil];
    if (!o->field) [o->view becomeFirstResponder];
    kw_opens([self of:options.URLContexts]);
    if (is_first) dispatch_semaphore_signal(kw_ready); else kw_stack();
}
- (void)sceneDidDisconnect:(UIScene*)scene { kw_unstack(); self.window = nil; }
- (NSArray<NSURL*>*)of:(NSSet<UIOpenURLContext*>*)all { NSMutableArray* out = [NSMutableArray new]; for (UIOpenURLContext* one in all) [out addObject:one.URL]; return out; }
- (void)scene:(UIScene*)scene openURLContexts:(NSSet<UIOpenURLContext*>*)all { kw_opens([self of:all]); }
- (void)tell:(bool)on { if (kw_is_play) return; for (KWOwn* o in kw_owns) [o->view push:(kw_event){ .kind = EV_FOCUS, .key = on }]; }
- (void)sceneDidBecomeActive:(UIScene*)scene { [self tell:true]; }
- (void)sceneWillResignActive:(UIScene*)scene { [self tell:false]; }
/* Nothing may be drawn while another program has the screen. */
- (void)sceneDidEnterBackground:(UIScene*)scene {
    struct timespec until = kw_until(1);
    pthread_mutex_lock(&kw_lock);
    kw_is_asleep = true;
    while (kw_is_drawing) if (pthread_cond_timedwait(&kw_drawn, &kw_lock, &until)) break;
    for (size_t i = 0; i < kw_all_count; i++) kw_all[i]->is_hidden = kw_all[i]->was_hidden = true;
    pthread_mutex_unlock(&kw_lock);
}
- (void)sceneWillEnterForeground:(UIScene*)scene {
    pthread_mutex_lock(&kw_lock);
    bool was = kw_is_asleep;
    kw_is_asleep = false;
    for (size_t i = 0; i < kw_all_count; i++) kw_all[i]->is_hidden = false;
    pthread_cond_broadcast(&kw_drawn);
    pthread_mutex_unlock(&kw_lock);
    if (was) for (KWOwn* o in kw_owns) [o->view push:(kw_event){ .kind = EV_AGAIN }];
}
@end

@interface KWDelegate : UIResponder <UIApplicationDelegate, UNUserNotificationCenterDelegate>
@end
@implementation KWDelegate
- (BOOL)application:(UIApplication*)a didFinishLaunchingWithOptions:(NSDictionary*)o {
    UNUserNotificationCenter.currentNotificationCenter.delegate = self;
    return YES;
}
/* Also while somebody looks at the program. */
- (void)userNotificationCenter:(UNUserNotificationCenter*)c willPresentNotification:(UNNotification*)n withCompletionHandler:(void (^)(UNNotificationPresentationOptions))then { then(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList | UNNotificationPresentationOptionSound); }
- (void)userNotificationCenter:(UNUserNotificationCenter*)c didReceiveNotificationResponse:(UNNotificationResponse*)r withCompletionHandler:(void (^)(void))then { kw_reopened(); then(); }
- (void)buildMenuWithBuilder:(id<UIMenuBuilder>)to { [super buildMenuWithBuilder:to]; kw_build_bar(to); }
- (UISceneConfiguration*)application:(UIApplication*)a configurationForConnectingSceneSession:(UISceneSession*)session options:(UISceneConnectionOptions*)o {
    UISceneConfiguration* c = [UISceneConfiguration configurationWithName:nil sessionRole:session.role];
    /* The system can ask for one on a screen beside the phone, which shows the same as the phone if nobody has it. */
    if ([session.role isEqualToString:UIWindowSceneSessionRoleApplication]) c.delegateClass = KWScene.class;
    return c;
}
@end

int kw_main(int (*run)(void), size_t stack) {
    kw_prints_to("SAANRU_UI_OUT", STDOUT_FILENO);
    kw_prints_to("SAANRU_UI_ERRORS", STDERR_FILENO);
    const char* status = getenv("SAANRU_UI_STATUS");
    if (status) kw_status = open(status, O_WRONLY | O_CREAT | O_TRUNC | O_CLOEXEC, 0600);
    kw_wanted = dispatch_semaphore_create(0);
    kw_ready = dispatch_semaphore_create(0);
    kw_owns = [NSMutableArray new];
    kw_is_play = getenv("SAANRU_UI_PLAY") != NULL;
    kw_is_desk = kw_is_play && getenv("SAANRU_UI_DESKTOP");
    kw_has_fingers = !kw_is_desk;
    pthread_attr_t attr;
    pthread_t t;
    pthread_attr_init(&attr);
    pthread_attr_setstacksize(&attr, stack);
    pthread_attr_set_qos_class_np(&attr, QOS_CLASS_USER_INTERACTIVE, 0);
    if (pthread_create(&t, &attr, kw_program, (void*)run)) return run();
    dispatch_semaphore_wait(kw_wanted, dispatch_time(DISPATCH_TIME_NOW, 3 * NSEC_PER_SEC));
    pthread_mutex_lock(&kw_lock);
    bool is_ended = kw_is_ended;
    kw_has_begun = !is_ended;
    pthread_mutex_unlock(&kw_lock);
    if (is_ended) {
        void* code;
        pthread_join(t, &code);
        return (int)(intptr_t)code;
    }
    @autoreleasepool { return UIApplicationMain(*_NSGetArgc(), *_NSGetArgv(), nil, NSStringFromClass(KWDelegate.class)); }
}
