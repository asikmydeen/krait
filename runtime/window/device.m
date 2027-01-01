/* What a program has of a phone besides its view, which `ios.m` includes: menus, questions, files of the user, notifications, and sheets for its other windows. */

@interface KWSheet : UINavigationController <UIAdaptivePresentationControllerDelegate> { @public KWOwn* own; }
@end

/* ---- Menus. The system opens one at a button, so there is a button that nobody sees. */
/* An icon whose letters are `size` high. The system gives one without colors of its own that of the line. */
static UIImage* kw_icon_image(int64_t icon, double size) {
    if (icon < 0 || icon >= kw_icon_count) return nil;
    const int64_t* v = kw_icon_numbers + kw_icon_at[icon];
    double by = size * 1.2 / (double)MAX(v[0], v[1]), w = (double)v[0] * by, h = (double)v[1] * by;
    UIImage* image = [[[UIGraphicsImageRenderer alloc] initWithSize:CGSizeMake(w, h)] imageWithActions:^(UIGraphicsImageRendererContext* c) { kw_draw_icon(c.CGContext, v, w, h, 0xff); }];
    return [image imageWithRenderingMode:v[2] ? UIImageRenderingModeAlwaysOriginal : UIImageRenderingModeAlwaysTemplate];
}
static void kw_chose(KWEntry* e) { kw_push((kw_event){ .kind = EV_MENU, .window = e->window, .key = e->node, .mods = e->ident }); }
/* What is in `around`. Between two lines there are parts of their own here. */
static NSArray<UIMenuElement*>* kw_lines_of(NSArray<KWEntry*>* all, int64_t around) {
    NSMutableArray<UIMenuElement*>* parts = [NSMutableArray new], *part = [NSMutableArray new];
    bool has_parts = false;
    void (^close)(void) = ^{
        if (part.count) [parts addObject:[UIMenu menuWithTitle:@"" image:nil identifier:nil options:UIMenuOptionsDisplayInline children:[part copy]]];
        [part removeAllObjects];
    };
    for (NSUInteger k = 0; k < all.count; k++) {
        KWEntry* e = all[k];
        if (e->around != around) continue;
        if (e->kind == IT_SEPARATOR) { has_parts = true; close(); continue; }
        if (e->kind == IT_MENU) { [part addObject:[UIMenu menuWithTitle:e->title children:kw_lines_of(all, (int64_t)k)]]; continue; }
        UIAction* a = [UIAction actionWithTitle:e->title image:kw_icon_image(e->icon, 17) identifier:nil handler:^(UIAction* it) { kw_chose(e); }];
        a.state = e->checked ? UIMenuElementStateOn : UIMenuElementStateOff;
        a.attributes = e->disabled ? UIMenuElementAttributesDisabled : 0;
        [part addObject:a];
    }
    if (!has_parts) return part;
    close();
    return parts;
}
@interface KWOpener : UIButton
@end
@implementation KWOpener
- (void)contextMenuInteraction:(UIContextMenuInteraction*)i willEndForConfiguration:(UIContextMenuConfiguration*)c animator:(id<UIContextMenuInteractionAnimating>)a {
    [super contextMenuInteraction:i willEndForConfiguration:c animator:a];
    if (a) [a addCompletion:^{ [self removeFromSuperview]; }]; else [self removeFromSuperview];
}
@end
static NSArray<KWEntry*>* kw_open_menu;         /* in a test, where nothing is shown */
/* Opens a menu with these lines at `x` and `y`. Of a dropdown that is its left edge and its middle, and it is `w` wide. */
void kw_pop(int64_t checked, int64_t x, int64_t y, int64_t w, int64_t size, bool is_select) {
    @autoreleasepool {
        NSArray<KWEntry*>* all = kw_take_entries();
        KWOwn* o = kw_own();
        kw_later(^{
            if (!o->of) return;
            if (kw_is_play) { printf("opens\n"); kw_say_entries(all); kw_open_menu = all; return; }
            double high = is_select ? 36 : 2, wide = is_select ? MAX((double)w / 64, 2) : 2;
            KWOpener* b = [KWOpener buttonWithType:UIButtonTypeCustom];
            b.frame = CGRectMake((double)x / 64 - (is_select ? 0 : 1), (double)y / 64 - high / 2, wide, high);
            b.menu = [UIMenu menuWithChildren:kw_lines_of(all, -1)];
            b.showsMenuAsPrimaryAction = YES;
            b.isAccessibilityElement = NO;
            [o->view addSubview:b];
            [b performPrimaryAction];
        });
    }
}

/* What an iPad shows above the program, and with the Command key of a keyboard. A phone shows it nowhere. */
static NSArray<KWEntry*>* kw_bar_entries;       /* only on the main thread */
void kw_bar(void) {
    @autoreleasepool {
        NSArray<KWEntry*>* all = kw_take_entries();
        kw_later(^{ kw_bar_entries = all; [UIMenuSystem.mainSystem setNeedsRebuild]; });
    }
}
static void kw_build_bar(id<UIMenuBuilder> to) {
    if (to.system != UIMenuSystem.mainSystem) return;
    NSDictionary<NSString*, UIMenuIdentifier>* known = @{ @"File" : UIMenuFile, @"Edit" : UIMenuEdit, @"View" : UIMenuView, @"Window" : UIMenuWindow, @"Help" : UIMenuHelp, @"Format" : UIMenuFormat };
    for (NSUInteger k = 0; k < kw_bar_entries.count; k++) {
        KWEntry* e = kw_bar_entries[k];
        if (e->around != -1 || e->kind != IT_MENU) continue;
        NSArray<UIMenuElement*>* lines = kw_lines_of(kw_bar_entries, (int64_t)k);
        UIMenuIdentifier own = known[e->title];
        /* To a menu of the system with that name, or as one of its own before that for windows. */
        if (own && [to menuForIdentifier:own]) [to insertChildMenu:[UIMenu menuWithTitle:@"" image:nil identifier:nil options:UIMenuOptionsDisplayInline children:lines] atEndOfMenuForIdentifier:own];
        else {
            UIMenu* one = [UIMenu menuWithTitle:e->title children:lines];
            if ([to menuForIdentifier:UIMenuWindow]) [to insertSiblingMenu:one beforeMenuForIdentifier:UIMenuWindow]; else [to insertChildMenu:one atEndOfMenuForIdentifier:UIMenuRoot];
        }
    }
}

/* ---- Questions for the user that the system asks. The answer is an event with the same `number`. */
enum { ASK_OPEN = 1, ASK_FOLDER, ASK_SAVE, ASK_CONFIRM };
@interface KWQuestion : NSObject { @public KWOwn* own; UIViewController* shown; }
@end
@implementation KWQuestion
@end
static NSMutableArray<KWQuestion*>* kw_questions;   /* those that nobody has seen yet */
/* Shows one after the other, over all that is there. The system shows nothing over what comes or goes at the moment, and tells nobody, so a question would never have an answer then. */
static void kw_next_question(void) {
    static bool is_waiting;
    while (kw_questions.count && !is_waiting) {
        KWOwn* o = kw_questions[0]->own;
        UIViewController* top = o->sheet ?: o->page, *shown = kw_questions[0]->shown;
        while ([top.presentedViewController isKindOfClass:KWSheet.class]) top = top.presentedViewController;
        /* If its window is closed it has its answer. */
        if (o->of && (!top.viewIfLoaded.window || top.presentedViewController || top.isBeingPresented || top.isBeingDismissed)) {
            is_waiting = true;
            dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 20), dispatch_get_main_queue(), ^{ is_waiting = false; kw_next_question(); });
            return;
        }
        [kw_questions removeObjectAtIndex:0];
        if (o->of) [top presentViewController:shown animated:YES completion:nil];
    }
}
static void kw_ask_with(KWOwn* o, UIViewController* shown) {
    KWQuestion* q = [KWQuestion new];
    q->own = o;
    q->shown = shown;
    if (!kw_questions) kw_questions = [NSMutableArray new];
    [kw_questions addObject:q];
    kw_next_question();
}
static int64_t kw_open_question = -1;           /* in a test, where nothing is shown */
/* Each question has one answer, also when its window goes. */
static void kw_answer(KWOwn* o, int64_t number, bool is_yes, NSString* text) {
    if (!o || ![o->asks containsObject:@(number)]) return;
    [o->asks removeObject:@(number)];
    kw_push((kw_event){ .kind = EV_ANSWER, .window = o->number, .key = number, .mods = is_yes, .text = strdup(text.UTF8String ?: "") });
}
static KWOwn* kw_asker(int64_t number) {
    for (KWOwn* o in kw_owns) if ([o->asks containsObject:@(number)]) return o;
    return nil;
}
static void kw_play_question(int64_t number, NSString* title) {
    if (!kw_has_done()) { dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ kw_play_question(number, title); }); return; }
    printf("asks %s\n", title.UTF8String);
    kw_open_question = number;
}
/* The path of a file that the user has given to the program. It stays allowed as long as the program runs, which can read or write it at any time. */
static NSString* kw_given(NSURL* u) {
    [u startAccessingSecurityScopedResource];
    return u.path;
}
/* Hears what the user does with a list of files, and lives as long as that. */
@interface KWPicked : NSObject <UIDocumentPickerDelegate, UIAdaptivePresentationControllerDelegate> { @public KWOwn* own; int64_t number; }
@end
@implementation KWPicked
- (void)documentPicker:(UIDocumentPickerViewController*)p didPickDocumentsAtURLs:(NSArray<NSURL*>*)urls { kw_answer(own, number, urls.count > 0, urls.count ? kw_given(urls[0]) : @""); }
- (void)documentPickerWasCancelled:(UIDocumentPickerViewController*)p { kw_answer(own, number, false, @""); }
- (void)presentationControllerDidDismiss:(UIPresentationController*)p { kw_answer(own, number, false, @""); }
@end
/* A file that the user gets a place for: the program writes it then. */
static NSURL* kw_empty_file(NSString* name) {
    NSString* plain = [name.lastPathComponent stringByReplacingOccurrencesOfString:@":" withString:@"-"];
    NSURL* folder = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES] URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
    [NSFileManager.defaultManager createDirectoryAtURL:folder withIntermediateDirectories:YES attributes:nil error:nil];
    NSURL* file = [folder URLByAppendingPathComponent:plain.length ? plain : @"Untitled" isDirectory:NO];
    return [NSData.data writeToURL:file atomically:NO] ? file : nil;
}
/* `text` is a name to start with or an explanation, and `yes` and `no` are buttons. For files `yes` has the endings that they may have, with commas. */
void kw_ask(int64_t number, int64_t kind, const char* const parts[4], const int64_t lengths[4]) {
    @autoreleasepool {
        NSString* title = kw_string(parts[0], lengths[0]), *text = kw_string(parts[1], lengths[1]), *yes = kw_string(parts[2], lengths[2]), *no = kw_string(parts[3], lengths[3]);
        KWOwn* o = kw_own();
        kw_later(^{
            [o->asks addObject:@(number)];
            if (!o->of) { kw_answer(o, number, false, @""); return; }
            if (kw_is_play) { kw_play_question(number, title); return; }
            if (kind == ASK_CONFIRM) {
                UIAlertController* a = [UIAlertController alertControllerWithTitle:title message:text preferredStyle:UIAlertControllerStyleAlert];
                if (no.length) [a addAction:[UIAlertAction actionWithTitle:no style:UIAlertActionStyleCancel handler:^(UIAlertAction* it) { kw_answer(o, number, false, @""); }]];
                UIAlertAction* go = [UIAlertAction actionWithTitle:yes style:UIAlertActionStyleDefault handler:^(UIAlertAction* it) { kw_answer(o, number, true, @""); }];
                [a addAction:go];
                a.preferredAction = go;
                kw_ask_with(o, a);
                return;
            }
            NSMutableArray<UTType*>* types = [NSMutableArray new];
            for (NSString* one in [yes componentsSeparatedByString:@","]) {
                NSString* ending = [one stringByTrimmingCharactersInSet:[NSCharacterSet characterSetWithCharactersInString:@" ."]];
                UTType* t = ending.length ? [UTType typeWithFilenameExtension:ending] : nil;
                if (t) [types addObject:t];
            }
            UIDocumentPickerViewController* p;
            if (kind == ASK_SAVE) {
                NSURL* file = kw_empty_file(text);
                if (!file) { kw_answer(o, number, false, @""); return; }
                p = [[UIDocumentPickerViewController alloc] initForExportingURLs:@[ file ] asCopy:NO];
            } else p = [[UIDocumentPickerViewController alloc] initForOpeningContentTypes:kind == ASK_FOLDER ? @[ UTTypeFolder ] : types.count ? types : @[ UTTypeItem ] asCopy:NO];
            KWPicked* picked = [KWPicked new];
            picked->own = o;
            picked->number = number;
            p.delegate = picked;
            p.presentationController.delegate = picked;
            objc_setAssociatedObject(p, "picked", picked, OBJC_ASSOCIATION_RETAIN);
            kw_ask_with(o, p);
        });
    }
}

/* ---- What the system and the program say to each other outside of the view. */
/* The user opens files with the program, or a link. */
static void kw_opens(NSArray<NSURL*>* urls) {
    kw_paths all = { 0 };
    for (NSURL* u in urls) {
        const char* path = u.isFileURL ? kw_given(u).fileSystemRepresentation : u.absoluteString.UTF8String;
        if (path) kw_add_path(&all, path, strlen(path), false);
    }
    kw_opened_with(all.text);
}
void kw_quit(void) { kw_push((kw_event){ .kind = EV_QUIT }); }
/* A program cannot do that by itself here. */
void kw_to_front(void) { if (kw_is_play) printf("to front\n"); }

/* The user is asked once what the program may do, with the first of them. */
static void kw_center(void (^then)(UNUserNotificationCenter* center)) {
    UNUserNotificationCenter* c = UNUserNotificationCenter.currentNotificationCenter;
    [c requestAuthorizationWithOptions:UNAuthorizationOptionAlert | UNAuthorizationOptionSound | UNAuthorizationOptionBadge completionHandler:^(BOOL is_allowed, NSError* e) { if (is_allowed) then(c); }];
}
bool kw_notify(const char* title, int64_t n, const char* text, int64_t m) {
    if (kw_is_play) { printf("notify: %.*s: %.*s\n", (int)n, title, (int)m, text); return true; }
    @autoreleasepool {
        UNMutableNotificationContent* c = [UNMutableNotificationContent new];
        c.title = kw_string(title, n);
        c.body = kw_string(text, m);
        c.sound = UNNotificationSound.defaultSound;
        kw_center(^(UNUserNotificationCenter* center) { [center addNotificationRequest:[UNNotificationRequest requestWithIdentifier:NSUUID.UUID.UUIDString content:c trigger:nil] withCompletionHandler:nil]; });
        return true;
    }
}
bool kw_badge(int64_t n) {
    if (kw_is_play) { printf("badge: %lld\n", n); return true; }
    @autoreleasepool { kw_center(^(UNUserNotificationCenter* center) { [center setBadgeCount:n withCompletionHandler:nil]; }); }
    return true;
}
/* There is nothing beside the clock that a program could have. */
void kw_tray(int64_t node, int64_t ident, const char* name, int64_t n, int64_t icon, bool is_pressed) { kw_take_entries(); }
void kw_no_tray(void) {}
static void sys_play_tray(const char* item, bool is_press) { printf("tray: there is none\n"); }

/* ---- Files that the user drags over the view with another finger, which an iPad can do. The system asks again and again, so what the program said last is never old for long. */
static void sys_takes(void) {}
@interface KWView (Files) <UIDropInteractionDelegate>
@end
@implementation KWView (Files)
- (BOOL)dropInteraction:(UIDropInteraction*)i canHandleSession:(id<UIDropSession>)s { return [s hasItemsConformingToTypeIdentifiers:@[ UTTypeItem.identifier ]]; }
- (UIDropProposal*)dropInteraction:(UIDropInteraction*)i sessionDidUpdate:(id<UIDropSession>)s {
    CGPoint p = [s locationInView:self];
    kw_carry(own->number, p.x, p.y, true);
    return [[UIDropProposal alloc] initWithDropOperation:kw_wants(own->number) ? UIDropOperationCopy : UIDropOperationCancel];
}
- (void)dropInteraction:(UIDropInteraction*)i sessionDidExit:(id<UIDropSession>)s { kw_carry(own->number, 0, 0, false); }
- (void)dropInteraction:(UIDropInteraction*)i sessionDidEnd:(id<UIDropSession>)s { kw_carry(own->number, 0, 0, false); }
- (void)dropInteraction:(UIDropInteraction*)i performDrop:(id<UIDropSession>)s {
    CGPoint p = [s locationInView:self];
    int64_t number = own->number;
    NSUInteger count = s.items.count;
    NSMutableArray* found = [NSMutableArray new];
    dispatch_group_t all = dispatch_group_create();
    for (NSUInteger k = 0; k < count; k++) {
        [found addObject:NSNull.null];
        dispatch_group_enter(all);
        NSItemProvider* of = s.items[k].itemProvider;
        NSString* type = of.registeredTypeIdentifiers.firstObject ?: UTTypeItem.identifier;
        [of loadInPlaceFileRepresentationForTypeIdentifier:type completionHandler:^(NSURL* u, BOOL stays, NSError* e) {
            NSString* path = u && stays ? kw_given(u) : nil;
            if (u && !stays) {
                /* It is gone after this. */
                NSURL* copy = [[NSURL fileURLWithPath:NSTemporaryDirectory() isDirectory:YES] URLByAppendingPathComponent:NSUUID.UUID.UUIDString isDirectory:YES];
                [NSFileManager.defaultManager createDirectoryAtURL:copy withIntermediateDirectories:YES attributes:nil error:nil];
                copy = [copy URLByAppendingPathComponent:u.lastPathComponent isDirectory:NO];
                if ([NSFileManager.defaultManager copyItemAtURL:u toURL:copy error:nil]) path = copy.path;
            }
            dispatch_async(dispatch_get_main_queue(), ^{ if (path) found[k] = path; dispatch_group_leave(all); });
        }];
    }
    dispatch_group_notify(all, dispatch_get_main_queue(), ^{
        kw_paths paths = { 0 };
        for (id path in found) if (path != NSNull.null) { const char* one = [path fileSystemRepresentation]; kw_add_path(&paths, one, strlen(one), false); }
        if (paths.text) kw_drop(number, p.x, p.y, paths.text); else kw_carry(number, 0, 0, false);
    });
}
@end

/* ---- Other windows are sheets, each over the one before. Only one of them can be on its way at a time. */
@implementation KWSheet
- (void)close { [own->view push:(kw_event){ .kind = EV_CLOSE }]; }
/* The program decides. If it closes the window, the sheet goes. */
- (BOOL)presentationControllerShouldDismiss:(UIPresentationController*)p { return NO; }
- (void)presentationControllerDidAttemptToDismiss:(UIPresentationController*)p { if (own->of && own->of->how.can_close) [self close]; }
@end
static KWSheet* kw_sheet_for(KWOwn* o, double wide, double high) {
    KWSheet* s = [[KWSheet alloc] initWithRootViewController:o->page];
    kw_options_of how = o->of->how;
    s->own = o;
    s.navigationBarHidden = !how.has_bar;
    o->page.title = o->title;
    o->page.edgesForExtendedLayout = UIRectEdgeNone;
    if (how.can_close) o->page.navigationItem.rightBarButtonItem = [[UIBarButtonItem alloc] initWithBarButtonSystemItem:UIBarButtonSystemItemClose target:s action:@selector(close)];
    s.modalPresentationStyle = UIModalPresentationFormSheet;
    s.preferredContentSize = CGSizeMake(wide, high + (how.has_bar ? 54 : 0));
    UISheetPresentationController* p = s.sheetPresentationController;
    double most = s.preferredContentSize.height;
    UISheetPresentationControllerDetent* fits = [UISheetPresentationControllerDetent customDetentWithIdentifier:@"fits" resolver:^CGFloat(id<UISheetPresentationControllerDetentResolutionContext> c) { return MIN(most, c.maximumDetentValue); }];
    p.detents = how.can_resize ? @[ fits, UISheetPresentationControllerDetent.largeDetent ] : @[ fits ];
    p.prefersScrollingExpandsWhenScrolledToEdge = NO;
    s.presentationController.delegate = s;
    return s;
}
/* Shows what is missing and takes away what is over, one after the other. */
static bool kw_is_stacking;
static void kw_stack(void) {
    /* Without a screen nothing can come up. The next one asks again. */
    if (kw_is_stacking || !kw_owns[0]->page.viewIfLoaded.window) return;
    void (^then)(void) = ^{ kw_is_stacking = false; kw_stack(); };
    UIViewController* at = kw_owns[0]->page;
    for (NSUInteger i = 1; i <= kw_owns.count; i++) {
        KWOwn* o = i < kw_owns.count ? kw_owns[i] : nil;
        if (o && !o->sheet) continue;
        UIViewController* next = at.presentedViewController;
        if (o && next == o->sheet) { at = next; continue; }
        if (next && ![next isKindOfClass:KWSheet.class]) {
            /* A question. It waits for its answer first. */
            if (o) dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 4), dispatch_get_main_queue(), ^{ kw_stack(); });
            return;
        }
        if (!next && !o) return;
        kw_is_stacking = true;
        if (next) { [at dismissViewControllerAnimated:YES completion:then]; return; }
        [at presentViewController:o->sheet animated:YES completion:then];
        for (KWOwn* one in kw_owns) [one->view push:(kw_event){ .kind = EV_FOCUS, .key = one == o }];
        if (!o->field) [o->view becomeFirstResponder];
        return;
    }
}
/* The screen that all of this was on is gone. On the next one the sheets come again, but no question does, so that is a no. */
static void kw_unstack(void) {
    for (KWOwn* o in kw_owns) for (NSNumber* n in [o->asks copy]) kw_answer(o, n.longLongValue, false, @"");
    [kw_questions removeAllObjects];
    kw_is_stacking = false;
    KWPage* page = kw_owns[0]->page;
    if (page.presentedViewController) [page dismissViewControllerAnimated:NO completion:^{ kw_stack(); }];
}
