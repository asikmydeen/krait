/* What a program has of macOS besides its windows: files of pictures, and files that the user drops on a window. */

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

/* ---- Files that are dragged over a window. The system asks again and again, also while nothing moves, so what the program said last is
   never old for long. */
static void sys_takes(void) {}
/* The letters of the name are as on the disk. In an address, and in `fileSystemRepresentation`, an `é` can be two, and then the path is not the
   one that `read_dir` gives. */
static const char* kw_path_of(NSURL* u) {
    NSString* own = nil;
    [u getResourceValue:&own forKey:NSURLCanonicalPathKey error:nil];
    /* The Finder gives numbers of files, and wants no path of them. */
    return (own ?: (u.filePathURL ?: u).path).UTF8String;
}
@implementation KWView (Files)
- (NSArray<NSURL*>*)filesOf:(id<NSDraggingInfo>)d { return [d.draggingPasteboard readObjectsForClasses:@[ NSURL.class ] options:@{ NSPasteboardURLReadingFileURLsOnlyKey : @YES }]; }
- (NSDragOperation)draggingUpdated:(id<NSDraggingInfo>)d {
    NSPoint p = [self convertPoint:d.draggingLocation fromView:nil];
    kw_carry(own->number, p.x, p.y, true);
    if (!kw_wants(own->number)) return NSDragOperationNone;
    /* The file stays where it is. Some offer that by another name. */
    NSDragOperation can = d.draggingSourceOperationMask;
    return can & NSDragOperationCopy ? NSDragOperationCopy : can & NSDragOperationGeneric ? NSDragOperationGeneric : can & NSDragOperationLink;
}
- (NSDragOperation)draggingEntered:(id<NSDraggingInfo>)d { return [self draggingUpdated:d]; }
- (void)draggingExited:(id<NSDraggingInfo>)d { kw_carry(own->number, 0, 0, false); }
- (BOOL)performDragOperation:(id<NSDraggingInfo>)d {
    kw_paths all = { 0 };
    for (NSURL* u in [self filesOf:d]) {
        const char* path = kw_path_of(u);
        if (path) kw_add_path(&all, path, strlen(path), false);
    }
    NSPoint p = [self convertPoint:d.draggingLocation fromView:nil];
    if (all.text) kw_drop(own->number, p.x, p.y, all.text); else kw_carry(own->number, 0, 0, false);
    return all.text != NULL;
}
@end

/* For tests: files on their way, as the system would hand them to the window. */
@interface KWCarried : NSObject { @public NSPasteboard* board; NSPoint at; }
@end
@implementation KWCarried
- (NSPasteboard*)draggingPasteboard { return board; }
- (NSPoint)draggingLocation { return at; }
- (NSDragOperation)draggingSourceOperationMask { return NSDragOperationCopy | NSDragOperationGeneric; }
@end
/* `carry x y` drags files there, `carry` away again, and `drop x y /a|/b` drops these two, unless the window does not want them. */
static void kw_play_files(KWView* view, NSString* step) {
    static NSPasteboard* board;
    if (!board) board = [NSPasteboard pasteboardWithUniqueName];
    NSArray<NSString*>* w = [[step stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet] componentsSeparatedByString:@" "];
    KWCarried* c = [KWCarried new];
    c->board = board;
    if (w.count < 3) { [view draggingExited:(id)c]; return; }
    c->at = [view convertPoint:NSMakePoint(w[1].doubleValue, w[2].doubleValue) toView:nil];
    NSMutableArray<NSPasteboardItem*>* files = [NSMutableArray new];
    for (NSString* p in [[[w subarrayWithRange:NSMakeRange(3, w.count - 3)] componentsJoinedByString:@" "] componentsSeparatedByString:@"|"]) {
        if (!p.length) continue;
        NSPasteboardItem* one = [NSPasteboardItem new];
        [one setString:[NSURL fileURLWithPath:p].absoluteString forType:NSPasteboardTypeFileURL];
        [files addObject:one];
    }
    [board clearContents];
    [board writeObjects:files];
    if ([view draggingUpdated:(id)c] == NSDragOperationNone && [w[0] isEqualToString:@"drop"]) { printf("drop: nothing takes it\n"); [view draggingExited:(id)c]; }
    else if ([w[0] isEqualToString:@"drop"]) [view performDragOperation:(id)c];
}

/* ---- What the system and the program say to each other outside of the windows. */
#include <UserNotifications/UserNotifications.h>

@interface KWDelegate (Told) <UNUserNotificationCenterDelegate>
@end
@implementation KWDelegate (Told)
- (void)application:(NSApplication*)a openURLs:(NSArray<NSURL*>*)urls {
    kw_paths all = { 0 };
    for (NSURL* u in urls) {
        const char* path = u.isFileURL ? kw_path_of(u) : u.absoluteString.UTF8String;
        if (path) kw_add_path(&all, path, strlen(path), false);
    }
    kw_opened_with(all.text);
}
/* A window in the Dock comes out of it: that does the system. */
- (BOOL)applicationShouldHandleReopen:(NSApplication*)a hasVisibleWindows:(BOOL)has { kw_reopened(); return YES; }
/* Also while the program is in front. */
- (void)userNotificationCenter:(UNUserNotificationCenter*)c willPresentNotification:(UNNotification*)n withCompletionHandler:(void (^)(UNNotificationPresentationOptions))then { then(UNNotificationPresentationOptionBanner | UNNotificationPresentationOptionList | UNNotificationPresentationOptionSound); }
- (void)userNotificationCenter:(UNUserNotificationCenter*)c didReceiveNotificationResponse:(UNNotificationResponse*)r withCompletionHandler:(void (^)(void))then { kw_reopened(); then(); }
@end

/* Before there is an `NSApp`. What the program was started with is up to `std/ui/app.snru`, as on Linux. */
static void sys_begin(void) { [NSUserDefaults.standardUserDefaults registerDefaults:@{ @"NSTreatUnknownArgumentsAsOpen" : @"NO" }]; }

void kw_quit(void) { kw_later(^{ [NSApp terminate:nil]; }); }
void kw_to_front(void) {
    if (getenv("SAANRU_UI_PLAY")) { printf("to front\n"); return; }
    kw_later(^{
        NSWindow* w = kw_owns[0]->window;
        [NSApp unhide:nil];
        if (w.miniaturized) [w deminiaturize:nil];
        [w makeKeyAndOrderFront:nil];
        [NSApp activateIgnoringOtherApps:YES];
    });
}

/* The system knows whom a notification is from only by a bundle, and stops a program without one. It asks the user the first time. */
bool kw_notify(const char* title, int64_t n, const char* text, int64_t m) {
    if (getenv("SAANRU_UI_PLAY")) { printf("notify: %.*s: %.*s\n", (int)n, title, (int)m, text); return true; }
    @autoreleasepool {
        if (!NSBundle.mainBundle.bundleIdentifier || ![NSBundle.mainBundle.bundlePath.pathExtension isEqualToString:@"app"]) return false;
        /* Loaded with the first one: few programs need it. */
        static UNUserNotificationCenter* center;
        static Class content_of, request_of;
        if (!center) {
            [[NSBundle bundleWithPath:@"/System/Library/Frameworks/UserNotifications.framework"] load];
            content_of = NSClassFromString(@"UNMutableNotificationContent");
            request_of = NSClassFromString(@"UNNotificationRequest");
            center = [NSClassFromString(@"UNUserNotificationCenter") currentNotificationCenter];
            center.delegate = kw_delegate;
        }
        if (!center || !content_of || !request_of) return false;
        UNMutableNotificationContent* c = [content_of new];
        c.title = kw_string(title, n);
        c.body = kw_string(text, m);
        [center requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound completionHandler:^(BOOL is_allowed, NSError* e) {
            if (is_allowed) [center addNotificationRequest:[request_of requestWithIdentifier:NSUUID.UUID.UUIDString content:c trigger:nil] withCompletionHandler:nil];
        }];
        return true;
    }
}

bool kw_badge(int64_t n) {
    if (getenv("SAANRU_UI_PLAY")) { printf("badge: %lld\n", n); return true; }
    kw_later(^{ NSApp.dockTile.badgeLabel = n ? [NSString stringWithFormat:@"%lld", n] : nil; });
    return true;
}

/* The icon beside the clock. Only for the main thread: */
static NSStatusItem* kw_status;
static NSMenu* kw_status_menu;
static KWEntry* kw_status_own;
static NSArray<KWEntry*>* kw_status_entries;    /* in a test, where it is not shown */
@implementation KWDelegate (Tray)
- (void)pressed:(id)button {
    NSEvent* e = NSApp.currentEvent;
    if (e.type == NSEventTypeRightMouseUp || e.modifierFlags & NSEventModifierFlagControl) {
        /* With a menu of its own it would open that for every press. */
        kw_status.menu = kw_status_menu;
        [kw_status.button performClick:nil];
        kw_status.menu = nil;
    } else kw_push((kw_event){ .kind = EV_MENU, .key = kw_status_own->node, .mods = kw_status_own->ident });
}
@end
void kw_tray(int64_t node, int64_t ident, const char* name, int64_t n, int64_t icon, bool is_pressed) {
    @autoreleasepool {
        NSArray<KWEntry*>* all = kw_take_entries();
        KWEntry* own = [KWEntry new];
        own->node = node;
        own->ident = ident;
        own->icon = icon;
        own->checked = is_pressed;
        own->title = kw_string(name, n);
        bool is_play = getenv("SAANRU_UI_PLAY");
        kw_later(^{
            kw_status_own = own;
            kw_status_entries = all;
            if (is_play) return;
            if (!kw_status) kw_status = [NSStatusBar.systemStatusBar statusItemWithLength:NSVariableStatusItemLength];
            NSStatusBarButton* b = kw_status.button;
            b.image = kw_icon_image(icon, 14);
            b.title = b.image ? @"" : own->title;
            b.toolTip = own->title;
            b.accessibilityLabel = own->title;
            kw_status_menu = [NSMenu new];
            kw_add_entries(all, -1, kw_status_menu, nil, -1);
            kw_status.menu = is_pressed ? nil : kw_status_menu;
            b.target = is_pressed ? kw_delegate : nil;
            b.action = is_pressed ? @selector(pressed:) : nil;
            [b sendActionOn:NSEventMaskLeftMouseUp | NSEventMaskRightMouseUp];
        });
    }
}
void kw_no_tray(void) {
    kw_later(^{
        if (kw_status) [NSStatusBar.systemStatusBar removeStatusItem:kw_status];
        kw_status = nil;
        kw_status_menu = nil;
        kw_status_own = nil;
        kw_status_entries = nil;
    });
}
static void sys_play_tray(const char* item, bool is_press) {
    if (!kw_status_own) { printf("tray: there is none\n"); return; }
    KWEntry* found = nil;
    if (is_press) { if (kw_status_own->checked) found = kw_status_own; else printf("tray: a press opens the menu\n"); }
    else if (!*item) {
        printf("tray %s", kw_status_own->title.UTF8String);
        if (kw_status_own->icon >= 0) printf(" (icon %lld)", kw_status_own->icon);
        printf("\n");
        kw_say_entries(kw_status_entries);
    } else {
        for (KWEntry* e in kw_status_entries) if (!found && e->kind == IT_ITEM && !strcmp(e->title.UTF8String, item)) found = e;
        if (!found) printf("tray: no %s\n", item); else if (found->disabled) { printf("tray: disabled\n"); found = nil; }
    }
    if (found) kw_push((kw_event){ .kind = EV_MENU, .key = found->node, .mods = found->ident });
}
