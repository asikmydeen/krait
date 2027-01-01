/* What VoiceOver and others that use the program for its user find in the view of a phone, which `ios.m` includes: an element for each `KWItem` that the program hands out. What has others in
   it is only around them, and is read when the user comes in there. */

@interface KWElement : UIAccessibilityElement { @public KWOwn* own; KWItem* item; NSMutableArray* kids; __weak KWElement* around; }
@end

/* The traits of a field of the system, and of one for several lines, which have no names of their own. */
static UIAccessibilityTraits kw_field_traits(bool is_area) {
    static UIView* all[2];
    if (!all[is_area]) all[is_area] = is_area ? [UITextView new] : [UITextField new];
    return all[is_area].accessibilityTraits;
}
/* One more that fields of the system have while somebody types in them. Without it VoiceOver does not say so, and tests find no field that takes what they type. */
static const UIAccessibilityTraits KW_IS_TYPED_IN = 1 << 21;
static NSString* kw_number_said(KWItem* i) {
    double part = i->most > i->least ? (i->now - i->least) / (i->most - i->least) : 0;
    /* A progress is a part of a whole, and a slider says its own number. */
    return i->kind == IT_PROGRESS ? [NSString stringWithFormat:@"%.0f %%", part * 100] : [NSString stringWithFormat:@"%g", i->now];
}

@implementation KWElement
- (void)want:(int)what {
    if (!own || !own->of) return;
    if (what != DO_SHOW) kw_settle(own);
    kw_push((kw_event){ .kind = EV_DO, .window = own->number, .key = item->node, .mods = item->ident, .clicks = what });
}
- (BOOL)isAccessibilityElement { return !kids.count; }
- (NSArray*)accessibilityElements { return kids.count ? kids : nil; }
- (NSInteger)accessibilityElementCount { return (NSInteger)kids.count; }
- (id)accessibilityElementAtIndex:(NSInteger)i { return i >= 0 && i < (NSInteger)kids.count ? kids[(NSUInteger)i] : nil; }
- (NSInteger)indexOfAccessibilityElement:(id)e { return (NSInteger)[kids indexOfObjectIdenticalTo:e]; }
- (UIAccessibilityContainerType)accessibilityContainerType { return !kids.count ? UIAccessibilityContainerTypeNone : item->kind == IT_LIST ? UIAccessibilityContainerTypeList : UIAccessibilityContainerTypeSemanticGroup; }
- (NSString*)accessibilityLabel { return item->texts[0]; }
- (NSString*)accessibilityHint { return item->texts[3].length ? item->texts[3] : nil; }
- (NSString*)accessibilityValue {
    if (item->has_range) return kw_number_said(item);
    if (item->kind == IT_CHECKBOX) return item->checked ? @"1" : @"0";
    if (kw_is_typed_in(item->kind)) return item->texts[1].length ? item->texts[1] : item->texts[2];
    return item->kind == IT_SELECT ? item->texts[1] : nil;
}
- (UIAccessibilityTraits)accessibilityTraits {
    UIAccessibilityTraits t = item->disabled ? UIAccessibilityTraitNotEnabled : UIAccessibilityTraitNone;
    switch (item->kind) {
    case IT_TEXT: return t | UIAccessibilityTraitStaticText;
    case IT_BUTTON: case IT_SELECT: return t | UIAccessibilityTraitButton;
    case IT_TAB: return t | UIAccessibilityTraitButton | (item->checked ? UIAccessibilityTraitSelected : 0);
    case IT_TABS: return t | UIAccessibilityTraitTabBar;
    case IT_CHECKBOX: return t | UIAccessibilityTraitButton | UIAccessibilityTraitToggleButton;
    case IT_INPUT: case IT_AREA: return t | kw_field_traits(item->kind == IT_AREA);
    case IT_IMAGE: return t | UIAccessibilityTraitImage;
    case IT_SLIDER: return t | UIAccessibilityTraitAdjustable;
    case IT_PROGRESS: return t | UIAccessibilityTraitUpdatesFrequently;
    }
    return t;
}
/* It can have moved since somebody asked for it. */
- (CGRect)accessibilityFrame { return own && own->view ? UIAccessibilityConvertFrameToScreenCoordinates(item->box, own->view) : CGRectZero; }
- (BOOL)accessibilityActivate {
    if (item->disabled) return NO;
    if (kw_is_typed_in(item->kind)) { [self want:DO_FOCUS]; return YES; }
    if (item->kind != IT_BUTTON && item->kind != IT_CHECKBOX && item->kind != IT_SELECT && item->kind != IT_TAB) return NO;
    [self want:DO_PRESS];
    return YES;
}
- (void)accessibilityIncrement { [self want:DO_MORE]; }
- (void)accessibilityDecrement { [self want:DO_LESS]; }
- (NSArray<UIAccessibilityCustomAction*>*)accessibilityCustomActions {
    if (!item->has_menu) return nil;
    __weak KWElement* me = self;
    return @[ [[UIAccessibilityCustomAction alloc] initWithName:@"Menu" actionHandler:^BOOL(UIAccessibilityCustomAction* a) { [me want:DO_MENU]; return YES; }] ];
}
/* The user has come to it, so it has to be in sight. */
- (void)accessibilityElementDidBecomeFocused { [self want:DO_SHOW]; }
/* Three fingers go on by a page. The names of the ways are those of what scrolls up and down, and those of the fingers to the sides. */
- (BOOL)accessibilityScroll:(UIAccessibilityScrollDirection)way {
    if (item->kind != IT_SCROLL && item->kind != IT_LIST) return around ? [around accessibilityScroll:way] : NO;
    if (!own || !own->of) return NO;
    bool is_aside = way == UIAccessibilityScrollDirectionLeft || way == UIAccessibilityScrollDirectionRight;
    bool is_on = way == UIAccessibilityScrollDirectionDown || way == UIAccessibilityScrollDirectionNext || way == UIAccessibilityScrollDirectionLeft;
    CGRect seen = CGRectIntersection(item->box, own->view.bounds);
    int64_t by = llround((is_aside ? seen.size.width : seen.size.height) * 0.9 * 64) * (is_on ? 1 : -1);
    kw_push((kw_event){ .kind = EV_SCROLL, .window = own->number, .x = CGRectGetMidX(seen), .y = CGRectGetMidY(seen), .key = is_aside ? by : 0, .mods = is_aside ? 0 : by });
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, NSEC_PER_SEC / 5), dispatch_get_main_queue(), ^{ UIAccessibilityPostNotification(UIAccessibilityPageScrolledNotification, nil); });
    return YES;
}
@end

/* Makes the elements that the others find from what was handed out last, and tells them what is new. */
static void kw_take_items(KWOwn* o) {
    pthread_mutex_lock(&kw_lock);
    NSArray<KWItem*>* items = o->items;
    o->items = nil;
    pthread_mutex_unlock(&kw_lock);
    if (!items || !o->of) return;
    NSMutableDictionary<NSNumber*, KWElement*>* old = o->elements, *all = [NSMutableDictionary dictionaryWithCapacity:items.count];
    NSMutableArray<KWElement*>* list = [NSMutableArray arrayWithCapacity:items.count];
    bool is_new = !old || old.count != items.count;
    o->outer = [NSMutableArray new];
    KWElement* was_first = o->first, *first = nil;
    for (KWItem* i in items) {
        NSNumber* key = @(i->ident);
        KWElement* e = old[key];
        if (!e) { e = [[KWElement alloc] initWithAccessibilityContainer:o->view]; e->own = o; is_new = true; }
        e->item = i;
        e->kids = [NSMutableArray new];
        e->around = i->around < 0 ? nil : list[(NSUInteger)i->around];
        e.accessibilityContainer = e->around ?: (id)o->view;
        /* The field with the focus reads its own text, and where the caret is. */
        KWField* field = o->field && o->field->ident == i->ident ? o->field : nil;
        if (field) { field.accessibilityLabel = i->texts[0]; field.accessibilityHint = i->texts[3].length ? i->texts[3] : nil; }
        [(e->around ? e->around->kids : o->outer) addObject:field ?: (id)e];
        [list addObject:e];
        all[key] = e;
        if (!first) first = e;
    }
    o->elements = all;
    o->first = first;
    if (!old) return;
    /* A dialog, or no more: something else begins. */
    if (first != was_first && first && !old[@(first->item->ident)]) UIAccessibilityPostNotification(UIAccessibilityScreenChangedNotification, nil);
    else if (is_new) UIAccessibilityPostNotification(UIAccessibilityLayoutChangedNotification, nil);
}

@implementation KWView (Voice)
- (BOOL)isAccessibilityElement { return NO; }
- (NSArray*)accessibilityElements { kw_look_again(own); return own ? own->outer : nil; }
- (NSInteger)accessibilityElementCount { return (NSInteger)self.accessibilityElements.count; }
- (id)accessibilityElementAtIndex:(NSInteger)i { NSArray* all = own ? own->outer : nil; return i >= 0 && i < (NSInteger)all.count ? all[(NSUInteger)i] : nil; }
- (NSInteger)indexOfAccessibilityElement:(id)e { return own ? (NSInteger)[own->outer indexOfObjectIdenticalTo:e] : NSNotFound; }
/* Two fingers that write a Z leave something. */
- (BOOL)accessibilityPerformEscape {
    if (!own || !own->of) return NO;
    if (!own->number) [self push:(kw_event){ .kind = EV_KEY, .key = 2, .text = strdup("") }];
    else if (own->of->how.can_close) [self push:(kw_event){ .kind = EV_CLOSE }];
    return YES;
}
/* Somebody reads from now on, or nobody any more. */
- (void)reads:(NSNotification*)n {
    bool is_on = UIAccessibilityIsVoiceOverRunning() || UIAccessibilityIsSwitchControlRunning();
    pthread_mutex_lock(&kw_lock);
    kw_has_reader = is_on;
    pthread_mutex_unlock(&kw_lock);
    if (is_on) [self push:(kw_event){ .kind = EV_READ }];
}
@end
