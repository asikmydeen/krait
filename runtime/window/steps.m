/* What a test or a coding agent does in place of a user, which `ios.m` includes: the steps of SAANRU_UI_PLAY, with the names and the meaning that they have on a Mac (`kw_play` in
   window.m). Nobody can touch a phone from outside. So there is a mouse, and the window has the size that the program wants: then what is drawn and what the program hears is the same as
   there. A step for something that a phone does not have says so. */
static NSMutableArray<NSString*>* kw_steps;     /* those that are left. All of this is for the main thread */
static bool kw_is_playing;
static KWOwn* kw_chosen, *kw_front;             /* the window that steps are about, and the one that has the focus */

static void kw_play_focus(KWOwn* o) {
    if (o == kw_front) return;
    if (kw_front && kw_front->of) kw_push((kw_event){ .kind = EV_FOCUS, .window = kw_front->number });
    kw_front = o;
    kw_push((kw_event){ .kind = EV_FOCUS, .window = o->number, .key = 1 });
}
/* `menu Undo`: chooses it, or says that it cannot be chosen. A phone shows no menu bar, but an iPad and a keyboard have what is in it. */
static void kw_play_menu(KWOwn* o, NSString* title) {
    for (KWEntry* e in kw_bar_entries) {
        if (e->kind != IT_ITEM || ![e->title isEqualToString:title]) continue;
        if (e->disabled) printf("menu: disabled\n"); else kw_chose(e);
        return;
    }
    static const struct { const char* title, *key; int64_t mods, needs; } edit[] = { { "Undo", "z", 8, 1 }, { "Redo", "z", 9, 2 }, { "Cut", "x", 8, 4 }, { "Copy", "c", 8, 4 | 16 }, { "Paste", "v", 8, 8 }, { "Select All", "a", 8, 8 | 32 } };
    pthread_mutex_lock(&kw_lock);
    int64_t can = o->of->can_do;
    pthread_mutex_unlock(&kw_lock);
    for (size_t i = 0; i < sizeof edit / sizeof *edit; i++) {
        if (strcmp(edit[i].title, title.UTF8String)) continue;
        bool is_empty = edit[i].needs == 8 && !kw_board().hasStrings;
        if (!(can & edit[i].needs) || is_empty) printf("menu: disabled\n"); else kw_push((kw_event){ .kind = EV_KEY, .window = o->number, .mods = edit[i].mods, .text = strdup(edit[i].key) });
        return;
    }
    printf("menu: no %s\n", title.UTF8String);
}
static void kw_play(void);
static void kw_play_after(double seconds) { dispatch_after(dispatch_time(DISPATCH_TIME_NOW, (int64_t)(seconds * NSEC_PER_SEC)), dispatch_get_main_queue(), ^{ kw_play(); }); }
static void kw_play(void) {
    static int64_t glides, button;
    static double since;
    kw_is_playing = kw_steps.count > 0;
    if (!kw_is_playing) return;
    /* A slow computer does first what came before. */
    if (!kw_has_done() && !glides && kw_real_clock() - since < 10) { kw_play_after(0.002); return; }
    NSString* whole = [kw_steps[0] stringByTrimmingCharactersInSet:NSCharacterSet.whitespaceCharacterSet];
    NSArray<NSString*>* w = [whole componentsSeparatedByString:@" "];
    NSString* rest = w.count > 1 ? [whole substringFromIndex:w[0].length + 1] : @"", *what = w[0];
    if (!kw_chosen->of) kw_chosen = kw_owns[0];
    KWOwn* o = kw_chosen;
    double x = w.count > 1 ? w[1].doubleValue : 0, y = w.count > 2 ? w[2].doubleValue : 0, wait = 0.03;
    bool (^is)(NSString*) = ^bool(NSString* name) { return [what isEqualToString:name]; };
    void (^push)(kw_event) = ^(kw_event e) { e.window = o->number; kw_push(e); };
    if ([@[ @"click", @"clicks", @"down", @"right", @"middle", @"type", @"mark", @"key", @"stroke" ] containsObject:what]) kw_play_focus(o);
    if (kw_play_app(whole.UTF8String) || kw_play_look(whole.UTF8String, o->number)) {
    } else if ([@[ @"click", @"clicks", @"down", @"drag", @"up", @"move" ] containsObject:what]) {
        /* `clicks x y 2` is a double one, and `up` is for the button that went down last. */
        bool is_click = is(@"click") || is(@"clicks");
        int64_t shift = w.count > 3 && !is(@"clicks"), times = is(@"clicks") && w.count > 3 ? w[3].longLongValue : 1;
        if (is_click && !kw_is_desk) {
            o->view->taps = (int)times;
            o->view->is_pressed = false;
            [o->view tapsAt:CGPointMake(x, y)];
            is_click = false;
        }
        if (is_click || is(@"move")) push((kw_event){ .kind = EV_MOVE, .x = x, .y = y });
        if (is(@"drag")) push((kw_event){ .kind = EV_MOVE, .x = x, .y = y, .mods = shift });
        if (is_click || is(@"down")) { button = 0; push((kw_event){ .kind = EV_DOWN, .x = x, .y = y, .mods = shift, .clicks = times }); }
        if (is_click || is(@"up")) push((kw_event){ .kind = EV_UP, .x = x, .y = y, .mods = shift, .key = button });
    } else if (is(@"right") || is(@"middle")) { button = is(@"right") ? 1 : 2; push((kw_event){ .kind = EV_DOWN, .x = x, .y = y, .key = button, .clicks = 1 });
    } else if (is(@"scroll")) { push((kw_event){ .kind = EV_SCROLL, .x = x, .y = y, .key = w.count > 4 ? (int64_t)(w[4].doubleValue * 64) : 0, .mods = w.count > 3 ? (int64_t)(w[3].doubleValue * 64) : 0 });
    } else if (is(@"glide")) {
        /* `glide x y by times`, 120 in a second. */
        if (!glides) glides = w.count > 4 ? w[4].longLongValue : 1;
        push((kw_event){ .kind = EV_SCROLL, .x = x, .y = y, .mods = w.count > 3 ? (int64_t)(w[3].doubleValue * 64) : 0 });
        if (--glides > 0) { kw_play_after(1.0 / 120); return; }
    } else if (is(@"type")) { push((kw_event){ .kind = EV_TEXT, .text = strdup(w.count > 1 ? rest.UTF8String : " ") });
    } else if (is(@"mark")) { push((kw_event){ .kind = EV_MARK, .text = strdup(rest.UTF8String) });
    } else if (is(@"cancelmark")) {
        push((kw_event){ .kind = EV_MARK, .text = strdup("") });
        push((kw_event){ .kind = EV_KEY, .key = (int64_t)x });
    } else if (is(@"key")) { push((kw_event){ .kind = EV_KEY, .key = (int64_t)x, .mods = (int64_t)y, .text = strdup(w.count > 3 ? w[3].UTF8String : "") });
    } else if (is(@"stroke") && w.count > 2) {
        /* `stroke 8 n`, or `stroke 4 #6` for a key with a number: what is in the menu bar gets it first. */
        int64_t held = (int64_t)x, code = [w[2] hasPrefix:@"#"] ? [w[2] substringFromIndex:1].longLongValue : 0, sign = code ? code : 1000 + [w[2] characterAtIndex:0];
        KWEntry* found = nil;
        for (KWEntry* e in kw_bar_entries) if (!found && e->kind == IT_ITEM && e->key == sign && e->held == held) found = e;
        if (!found) push((kw_event){ .kind = code || held & (2 | 8) ? EV_KEY : EV_TEXT, .key = code, .mods = held, .text = strdup(code ? "" : w[2].UTF8String) });
        else if (!found->disabled) kw_chose(found);
    } else if (is(@"size")) { o->view.frame = CGRectMake(0, 0, x, y); [o->view measure];
    } else if (is(@"dark") || is(@"light")) { o->view.window.overrideUserInterfaceStyle = is(@"dark") ? UIUserInterfaceStyleDark : UIUserInterfaceStyleLight; [o->view.window layoutIfNeeded]; [kw_owns[0]->view look];
    } else if (is(@"calm")) {
        pthread_mutex_lock(&kw_lock);
        kw_less_motion = true;
        pthread_mutex_unlock(&kw_lock);
        kw_push((kw_event){ .kind = EV_LOOK });
    } else if (is(@"stop") || is(@"pass")) {
        /* `stop`: the time stands still. `pass 100`: so many milliseconds go by at once. */
        kw_stop_clock(kw_clock() + x / 1000);
        for (KWOwn* one in kw_owns) kw_push((kw_event){ .kind = EV_TICK, .window = one->number });
    } else if (is(@"answer")) {
        /* `answer /a/path` or `answer yes`, and `answer` alone for no. */
        if (kw_open_question >= 0) kw_answer(kw_asker(kw_open_question), kw_open_question, w.count > 1, rest);
        kw_open_question = -1;
    } else if (is(@"menu") && rest.length) { kw_play_menu(o, rest);
    } else if (is(@"pick")) {
        /* `pick Large`: chooses it in the menu that is open, and `pick` alone closes that. */
        KWEntry* found = nil;
        for (KWEntry* e in kw_open_menu) if (!found && e->kind == IT_ITEM && [e->title isEqualToString:rest]) found = e;
        if (!kw_open_menu) printf("pick: no menu is open\n");
        else if (found && !found->disabled) kw_chose(found);
        else if (rest.length) printf(found ? "pick: disabled\n" : "pick: no %s\n", rest.UTF8String);
        kw_open_menu = nil;
    } else if (is(@"window")) { if (x < kw_owns.count) kw_chosen = kw_owns[(NSUInteger)x]; else printf("window: there is no %.0f\n", x);
    } else if (is(@"windows")) {
        for (NSUInteger k = 0; k < kw_owns.count; k++) { CGSize s = kw_owns[k]->view.bounds.size; printf("window %lu %s, %g x %g%s\n", (unsigned long)k, kw_owns[k]->title.UTF8String, s.width, s.height, kw_owns[k] == kw_front ? ", has the focus" : ""); }
    } else if (is(@"close")) { if (o->of->how.can_close) push((kw_event){ .kind = EV_CLOSE }); else printf("close: it has no button for that\n");
    } else if (is(@"copied")) { printf("copied %s\n", (kw_board().string ?: @"").UTF8String);
    } else if (is(@"blink")) { kw_can_blink = true;
    } else if (is(@"wait")) { wait = x / 1000;
    } else if (is(@"hang")) { usleep((useconds_t)(x * 1000));
    } else if (is(@"settle")) { if (!kw_is_settled()) { kw_play_after(0.02); return; }
    } else if (is(@"shot")) {
        /* A program in the simulator is in no folder that somebody knows, but `saanru run` says where it was called. */
        NSString* folder = @(getenv("SAANRU_UI_FOLDER") ?: "");
        if (!folder.length && !rest.isAbsolutePath) printf("shot: a phone cannot write to your Mac; `xcrun devicectl device capture screenshot` makes a picture there\n");
        else push((kw_event){ .kind = EV_SHOT, .text = strdup((rest.isAbsolutePath ? rest : [folder stringByAppendingPathComponent:rest]).fileSystemRepresentation ?: "") });
        wait = 0.2;
    } else if (is(@"quit")) { kw_push((kw_event){ .kind = EV_QUIT });
    } else printf("%s: a phone has no such thing\n", what.UTF8String);
    [kw_steps removeObjectAtIndex:0];
    since = kw_real_clock() + wait;
    kw_play_after(wait);
}
static void sys_play(char* step) {
    NSString* one = @(step);
    free(step);
    kw_later(^{
        if (!one || !kw_owns.count) return;
        if (!kw_steps) kw_steps = [NSMutableArray new];
        if (!kw_chosen) kw_chosen = kw_front = kw_owns[0];
        [kw_steps addObject:one];
        if (!kw_is_playing) kw_play();
    });
}
/* After the first frame of a window. */
static void kw_play_shown(KWOwn* o) {
    kw_later(^{
        if (!o->of) return;
        if (o->number) { kw_play_focus(o); return; }
        kw_can_blink = false;
        kw_chosen = kw_front = o;
        kw_steps = [[@(getenv("SAANRU_UI_PLAY")) componentsSeparatedByString:@";"] mutableCopy];
        kw_play();
    });
}
