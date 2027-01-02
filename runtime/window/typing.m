/* The text with the focus on a phone; `ios.m` includes this. The keyboard of this system reads what is around the caret and changes it as it likes: it corrects, completes and dictates. Fingers
   choose places in it, with handles, a magnifier and a menu. All of that asks on the main thread, and wants an answer at once. So there is a second copy of the text here. What the keyboard does
   to it is done here first, and then the program hears of it, as an event with a number. The program says how its own text is then (`kw_typing`), with the number of the last event that it knew,
   and if nothing came after that one, what it says counts. Where letters are only the program knows: see WHERE_BOXES in shared.h. */

static UIAccessibilityTraits kw_field_traits(bool is_area);             /* voice.m, and the next one */
static const UIAccessibilityTraits KW_IS_TYPED_IN;
static int64_t kw_edits;                        /* only on the main thread: how many such events there were */
static NSString* kw_pasted;                     /* the same: what the user wants to have in the text, until `kw_paste` takes it. The system asks him about everybody who looks by himself */

/* Places are counted as NSString does it. */
@interface KWPlace : UITextPosition { @public NSUInteger at; }
@end
@implementation KWPlace
- (BOOL)isEqual:(id)o { return [o isKindOfClass:KWPlace.class] && ((KWPlace*)o)->at == at; }
- (NSUInteger)hash { return at; }
@end
static KWPlace* kw_place(NSUInteger at) { KWPlace* p = [KWPlace new]; p->at = at; return p; }

@interface KWRange : UITextRange { @public NSRange is; }
@end
@implementation KWRange
- (UITextPosition*)start { return kw_place(is.location); }
- (UITextPosition*)end { return kw_place(NSMaxRange(is)); }
- (BOOL)isEmpty { return !is.length; }
- (BOOL)isEqual:(id)o { return [o isKindOfClass:KWRange.class] && NSEqualRanges(((KWRange*)o)->is, is); }
- (NSUInteger)hash { return is.location * 31 + is.length; }
@end
static KWRange* kw_range(NSRange is) { KWRange* r = [KWRange new]; r->is = is; return r; }

@interface KWBox : UITextSelectionRect { @public CGRect is; bool is_first, is_last, is_leftward; }
@end
@implementation KWBox
- (CGRect)rect { return is; }
/* On which side of it the handles are. */
- (NSWritingDirection)writingDirection { return is_leftward ? NSWritingDirectionRightToLeft : NSWritingDirectionLeftToRight; }
- (BOOL)containsStart { return is_first; }
- (BOOL)containsEnd { return is_last; }
- (BOOL)isVertical { return NO; }
@end

/* What `kw_typing` says, on its way to the main thread. */
@interface KWTyping : NSObject { @public int64_t node, ident, heard; bool is_area, has_mark; NSString* text; NSRange chosen; CGRect place; }
@end
@implementation KWTyping
@end

/* Shaking the phone and three fingers ask for this. */
@interface KWUndo : NSUndoManager { @public __weak KWField* of; }
@end

/* It lies over the letters that can be seen, and draws nothing but the caret and what is selected, which is done by the system. */
@interface KWField : UIView <UITextInput> { @public
    KWOwn* own;
    int64_t node, ident, heard;                 /* `heard`: the number of the last event from here */
    bool is_area, is_leaving;
    bool is_typed;                              /* what it tells now comes from a key */
    NSMutableString* text;
    NSRange chosen, marked;
    KWUndo* undo;
}
@property(nonatomic, weak) id<UITextInputDelegate> inputDelegate;
@property(nonatomic, readonly) id<UITextInputTokenizer> tokenizer;
@property(nonatomic, copy) NSDictionary<NSAttributedStringKey, id>* markedTextStyle;
/* It types what is on the keys, as everywhere else. */
@property(nonatomic) UITextSmartQuotesType smartQuotesType;
@property(nonatomic) UITextSmartDashesType smartDashesType;
@property(nonatomic) UITextInlinePredictionType inlinePredictionType;
@end

@implementation KWField
- (UITextInteractionMode)mode { return UITextInteractionModeEditable; }
- (instancetype)initWith:(KWOwn*)o {
    if (!(self = [super initWithFrame:CGRectZero])) return nil;
    own = o;
    text = [NSMutableString new];
    marked = NSMakeRange(NSNotFound, 0);
    undo = [KWUndo new];
    undo->of = self;
    _tokenizer = [[UITextInputStringTokenizer alloc] initWithTextInput:self];
    _smartQuotesType = UITextSmartQuotesTypeNo;
    _smartDashesType = UITextSmartDashesTypeNo;
    _inlinePredictionType = UITextInlinePredictionTypeNo;
    self.isAccessibilityElement = self.mode == UITextInteractionModeEditable;
    UITextInteraction* hand = [UITextInteraction textInteractionForMode:self.mode];
    hand.textInput = self;
    [self addInteraction:hand];
    return self;
}
/* It has nobody any more once the focus is elsewhere, but the system can still say something to it. */
- (KWView*)host { return own ? own->view : nil; }
- (NSUndoManager*)undoManager { return undo; }
- (BOOL)canBecomeFirstResponder { return own && own->of; }
/* The caret, and what is selected. The system shows them by itself only when a finger has brought the focus. */
- (UITextSelectionDisplayInteraction*)shown {
    for (id i in self.interactions) if ([i isKindOfClass:UITextSelectionDisplayInteraction.class]) return i;
    return nil;
}
- (BOOL)becomeFirstResponder {
    bool is_done = [super becomeFirstResponder];
    if (is_done) [self shown].activated = YES;
    return is_done;
}
/* The user has closed the keyboard, so nobody types any more. */
- (BOOL)resignFirstResponder {
    bool was = self.isFirstResponder, is_done = [super resignFirstResponder];
    if (is_done) [self shown].activated = NO;
    if (was && is_done && !is_leaving) [self.host push:(kw_event){ .kind = EV_DO, .key = node, .mods = ident, .clicks = DO_LEAVE }];
    return is_done;
}

/* ---- What changes the text. The program does the same with its own, if this is still the element with the focus. Who taps a button and types on means the text as it was for the button,
   so the tap goes first: `tapsNow` in ios.m. */
- (void)tell:(kw_event)e {
    e.edit = heard = ++kw_edits;
    /* Which text it is for, as the focus can be elsewhere by then. Who types means the one that has it then, so that is below 0. */
    if (e.kind == EV_DO) { e.key = node; e.mods = ident; } else e.clicks = is_typed ? -ident : ident;
    [self.host push:e];
}
- (void)press:(int64_t)key { [self tell:(kw_event){ .kind = EV_KEY, .key = key, .text = strdup("") }]; }
- (void)press:(const char*)sign with:(int64_t)mods { [self tell:(kw_event){ .kind = EV_KEY, .mods = mods, .text = strdup(sign) }]; }
- (NSRange)fitting:(NSRange)r {
    NSUInteger from = MIN(r.location, text.length);
    return NSMakeRange(from, MIN(r.length, text.length - from));
}
- (NSRange)of:(UITextRange*)r { return [r isKindOfClass:KWRange.class] ? [self fitting:((KWRange*)r)->is] : chosen; }
- (NSUInteger)at:(UITextPosition*)p { return [p isKindOfClass:KWPlace.class] ? MIN(((KWPlace*)p)->at, text.length) : 0; }
- (void)put:(NSString*)t in:(NSRange)r {
    [text replaceCharactersInRange:r withString:t];
    chosen = NSMakeRange(r.location + t.length, 0);
    marked = NSMakeRange(NSNotFound, 0);
}
- (void)write:(NSString*)t {
    [self put:t in:marked.length ? marked : chosen];
    [self tell:(kw_event){ .kind = EV_TEXT, .text = strdup(t.UTF8String ?: "") }];
}
- (void)choose:(NSRange)r {
    chosen = r;
    [self tell:(kw_event){ .kind = EV_DO, .clicks = DO_SELECT, .x = (double)kw_bytes(text, r.location) / 64, .y = (double)kw_bytes(text, NSMaxRange(r)) / 64 }];
}
- (BOOL)hasText { return text.length > 0; }
- (void)insertText:(NSString*)t {
    [self.host tapsNow];
    bool is_return = [t isEqualToString:@"\n"] || [t isEqualToString:@"\r"];
    if (is_return && marked.length) { [self unmarkText]; return; }
    is_typed = true;
    if (is_return) {
        if (is_area) [self put:@"\n" in:chosen];
        [self press:1];
    } else if ([t isEqualToString:@"\t"]) [self press:3];
    else [self write:t];
    is_typed = false;
}
- (void)deleteBackward {
    [self.host tapsNow];
    if (marked.length) { [self setMarkedText:@"" selectedRange:NSMakeRange(0, 0)]; return; }
    NSRange r = chosen;
    if (!r.length && r.location) r = [text rangeOfComposedCharacterSequenceAtIndex:r.location - 1];
    if (r.length) [self put:@"" in:r];
    is_typed = true;
    [self press:4];
    is_typed = false;
}
- (void)replaceRange:(UITextRange*)range withText:(NSString*)t {
    [self.host tapsNow];
    NSRange r = [self of:range];
    if (marked.length) [self unmarkText];
    r = [self fitting:r];
    if (!NSEqualRanges(r, chosen)) [self choose:r];
    [self write:t];
}
- (void)setMarkedText:(NSString*)t selectedRange:(NSRange)r {
    [self.host tapsNow];
    t = t ?: @"";
    if (!marked.length && !t.length) return;
    /* What is selected gives way first. */
    if (!marked.length && chosen.length) [self write:@""];
    NSRange old = marked.length ? marked : chosen;
    [text replaceCharactersInRange:old withString:t];
    marked = t.length ? NSMakeRange(old.location, t.length) : NSMakeRange(NSNotFound, 0);
    NSUInteger from = MIN(r.location, t.length);
    chosen = NSMakeRange(old.location + from, MIN(r.length, t.length - from));
    [self tell:(kw_event){ .kind = EV_MARK, .text = strdup(t.UTF8String ?: "") }];
}
- (void)unmarkText { if (marked.length) [self write:[text substringWithRange:marked]]; }
/* Something else happens now, so a word that is still being put together is there as it is. */
- (void)settle {
    if (!marked.length) return;
    [self.inputDelegate textWillChange:self];
    [self.inputDelegate selectionWillChange:self];
    [self unmarkText];
    [self.inputDelegate selectionDidChange:self];
    [self.inputDelegate textDidChange:self];
}
- (UITextRange*)markedTextRange { return marked.length ? kw_range(marked) : nil; }
- (UITextRange*)selectedTextRange { return kw_range(chosen); }
/* A finger has chosen something else, or the keyboard has. It has to hear of that, or it would correct a word where the caret is now. */
- (void)setSelectedTextRange:(UITextRange*)range {
    NSRange r = range ? [self of:range] : NSMakeRange(NSMaxRange(chosen), 0);
    if (marked.length) {
        if (r.location >= marked.location && NSMaxRange(r) <= NSMaxRange(marked)) { chosen = r; return; }
        [self unmarkText];
    }
    if (NSEqualRanges(r, chosen)) return;
    [self.inputDelegate selectionWillChange:self];
    [self choose:[self fitting:r]];
    [self.inputDelegate selectionDidChange:self];
}

/* The program says how its text is. */
- (void)takes:(KWTyping*)t isNew:(bool)is_new {
    bool was_area = is_area, is_still = CGSizeEqualToSize(self.frame.size, t->place.size);
    node = t->node;
    ident = t->ident;
    is_area = t->is_area;
    if (!CGRectEqualToRect(self.frame, t->place)) self.frame = t->place;
    if (is_new) heard = 0;
    /* More has happened here since. */
    if (t->heard < heard) return;
    /* While something is marked, where the caret is in it only matters here. */
    bool is_marked = marked.length && t->has_mark, is_text = ![text isEqualToString:t->text], is_other = is_text || (!is_marked && !NSEqualRanges(t->chosen, chosen));
    NSUInteger end = NSMaxRange(t->chosen), from = end - MIN(end, marked.length);
    if (!is_new && is_marked && is_text && [[t->text substringWithRange:NSMakeRange(from, end - from)] isEqualToString:[text substringWithRange:marked]]) {
        /* The program has the same word, which is still being put together, but something else before it: it was busy, and what was typed into this field came after the word had begun here. */
        chosen.location = from + (chosen.location - marked.location);
        marked.location = from;
        [text setString:t->text];
    } else if (is_new || is_other) {
        [self.inputDelegate textWillChange:self];
        [self.inputDelegate selectionWillChange:self];
        [text setString:t->text];
        chosen = [self fitting:t->chosen];
        marked = NSMakeRange(NSNotFound, 0);
        [self.inputDelegate selectionDidChange:self];
        [self.inputDelegate textDidChange:self];
    }
    if (is_new && was_area != is_area) [self reloadInputViews];
    if (is_new && self.isFirstResponder) [self shown].activated = YES;
    if (is_new || is_other || !is_still || is_area) [self places];
}
/* The letters are somewhere else, so the caret and what is selected go there. */
- (void)places { [[self shown] setNeedsSelectionUpdate]; }

/* ---- What is where in the text. */
- (NSString*)textInRange:(UITextRange*)r { return [text substringWithRange:[self of:r]]; }
- (UITextPosition*)beginningOfDocument { return kw_place(0); }
- (UITextPosition*)endOfDocument { return kw_place(text.length); }
- (UITextRange*)textRangeFromPosition:(UITextPosition*)a toPosition:(UITextPosition*)b {
    NSUInteger x = [self at:a], y = [self at:b];
    return kw_range(NSMakeRange(MIN(x, y), MAX(x, y) - MIN(x, y)));
}
- (UITextPosition*)positionFromPosition:(UITextPosition*)p offset:(NSInteger)by {
    NSInteger to = (NSInteger)[self at:p] + by;
    return to < 0 || to > (NSInteger)text.length ? nil : kw_place((NSUInteger)to);
}
- (UITextPosition*)positionFromPosition:(UITextPosition*)p inDirection:(UITextLayoutDirection)way offset:(NSInteger)by {
    if (way == UITextLayoutDirectionUp || way == UITextLayoutDirectionDown) {
        CGRect c = [self caretRectForPosition:p];
        if (CGRectIsEmpty(c)) return p;
        double far = (way == UITextLayoutDirectionUp ? -1.0 : 1.0) * (double)by * c.size.height;
        if (!is_area) return far < 0 ? kw_place(0) : kw_place(text.length);
        return [self closestPositionToPoint:CGPointMake(CGRectGetMidX(c), CGRectGetMidY(c) + far)];
    }
    NSUInteger at = [self at:p];
    for (NSInteger i = 0; i < labs(by); i++) {
        bool is_on = (way == UITextLayoutDirectionRight) == (by > 0);
        if (is_on ? at >= text.length : !at) break;
        NSRange r = [text rangeOfComposedCharacterSequenceAtIndex:is_on ? at : at - 1];
        at = is_on ? NSMaxRange(r) : r.location;
    }
    return kw_place(at);
}
- (NSComparisonResult)comparePosition:(UITextPosition*)a toPosition:(UITextPosition*)b {
    NSUInteger x = [self at:a], y = [self at:b];
    return x < y ? NSOrderedAscending : x > y ? NSOrderedDescending : NSOrderedSame;
}
- (NSInteger)offsetFromPosition:(UITextPosition*)a toPosition:(UITextPosition*)b { return (NSInteger)[self at:b] - (NSInteger)[self at:a]; }
- (UITextPosition*)positionWithinRange:(UITextRange*)r farthestInDirection:(UITextLayoutDirection)way {
    NSRange is = [self of:r];
    return kw_place(way == UITextLayoutDirectionLeft || way == UITextLayoutDirectionUp ? is.location : NSMaxRange(is));
}
- (UITextRange*)characterRangeByExtendingPosition:(UITextPosition*)p inDirection:(UITextLayoutDirection)way {
    UITextPosition* to = [self positionFromPosition:p inDirection:way offset:1];
    return to ? [self textRangeFromPosition:p toPosition:to] : nil;
}
- (NSWritingDirection)baseWritingDirectionForPosition:(UITextPosition*)p inDirection:(UITextStorageDirection)way { return NSWritingDirectionNatural; }
- (void)setBaseWritingDirection:(NSWritingDirection)way forRange:(UITextRange*)r {}

/* ---- Where letters are, from the upper left corner of this view on. */
- (UIView*)textInputView { return self; }
- (bool)ask:(int)what of:(int64_t)a and:(int64_t)b is:(int64_t*)out { return own && own->of && ident >= 0 && kw_ask_where(own->number, node, ident, what, a, b, out); }
- (CGRect)here:(const int64_t*)o {
    CGPoint c = self.frame.origin;
    return CGRectMake((double)o[0] / 64 - c.x, (double)o[1] / 64 - c.y, (double)o[2] / 64, (double)o[3] / 64);
}
- (CGRect)caretRectForPosition:(UITextPosition*)p {
    int64_t o[4];
    if (![self ask:WHERE_CARET of:kw_bytes(text, [self at:p]) and:0 is:o]) return CGRectZero;
    CGRect c = [self here:o];
    return CGRectMake(c.origin.x, c.origin.y, 2, c.size.height);
}
/* Whether a handle at this place can be seen, and then at which side of its box that is. */
- (bool)sees:(NSUInteger)at in:(KWBox*)b isLast:(bool)is_last {
    int64_t o[4];
    if (![self ask:WHERE_CARET of:kw_bytes(text, at) and:0 is:o]) return false;
    CGRect c = [self here:o];
    if (!CGRectIntersectsRect(c, CGRectInset(self.bounds, -2, 0))) return false;
    b->is_leftward = (CGRectGetMinX(c) > CGRectGetMidX(b->is)) != is_last;
    return true;
}
- (NSArray<UITextSelectionRect*>*)selectionRectsForRange:(UITextRange*)r {
    NSRange is = [self of:r];
    NSMutableArray<KWBox*>* all = [NSMutableArray new];
    int64_t o[4];
    if (!is.length || marked.length || ![self ask:WHERE_BOXES of:kw_bytes(text, is.location) and:kw_bytes(text, NSMaxRange(is)) is:o]) return all;
    pthread_mutex_lock(&kw_lock);
    for (size_t i = 0; i < MAX(kw_where_boxes.count, o[2] > 0 ? 1 : 0); i++) {
        CGRect c = CGRectIntersection([self here:i < kw_where_boxes.count ? kw_where_boxes.all[i] : o], self.bounds);
        if (CGRectIsEmpty(c)) continue;
        KWBox* b = [KWBox new];
        b->is = c;
        [all addObject:b];
    }
    pthread_mutex_unlock(&kw_lock);
    /* The handles are where it begins and ends, if that can be seen. */
    if (all.count) { all.firstObject->is_first = [self sees:is.location in:all.firstObject isLast:false]; all.lastObject->is_last = [self sees:NSMaxRange(is) in:all.lastObject isLast:true]; }
    return all;
}
- (CGRect)firstRectForRange:(UITextRange*)r {
    NSArray<UITextSelectionRect*>* all = [self selectionRectsForRange:r];
    return all.count ? all[0].rect : [self caretRectForPosition:r.start];
}
- (NSUInteger)near:(CGPoint)p {
    CGPoint c = self.frame.origin;
    int64_t o[4];
    return [self ask:WHERE_NEAR of:llround((p.x + c.x) * 64) and:llround((p.y + c.y) * 64) is:o] ? MIN(kw_chars(text, o[0]), text.length) : chosen.location;
}
- (UITextPosition*)closestPositionToPoint:(CGPoint)p { return kw_place([self near:p]); }
- (UITextPosition*)closestPositionToPoint:(CGPoint)p withinRange:(UITextRange*)r {
    NSRange is = [self of:r];
    return kw_place(MIN(MAX([self near:p], is.location), NSMaxRange(is)));
}
- (UITextRange*)characterRangeAtPoint:(CGPoint)p {
    NSUInteger at = [self near:p];
    if (!text.length) return nil;
    return kw_range([text rangeOfComposedCharacterSequenceAtIndex:MIN(at, text.length - 1)]);
}

/* ---- For VoiceOver this is the field. */
- (NSString*)accessibilityValue { return text; }
- (UIAccessibilityTraits)accessibilityTraits { return kw_field_traits(is_area) | (self.isFirstResponder ? KW_IS_TYPED_IN : 0); }
- (CGRect)accessibilityFrame { return UIAccessibilityConvertFrameToScreenCoordinates(self.bounds, self); }

/* ---- Fingers. Those of the system for texts come first; what scrolls wants to know of all. */
- (BOOL)pointInside:(CGPoint)p withEvent:(UIEvent*)e {
    /* The knobs of the handles are outside. */
    if (!CGRectContainsPoint(chosen.length ? CGRectInset(self.bounds, -16, -16) : self.bounds, p)) return NO;
    CGPoint c = self.frame.origin;
    int64_t o[4];
    return !CGRectContainsPoint(self.bounds, p) || [self ask:WHERE_MINE of:llround((p.x + c.x) * 64) and:llround((p.y + c.y) * 64) is:o];
}
- (void)touchesBegan:(NSSet<UITouch*>*)all withEvent:(UIEvent*)e { [self.host touchesBegan:all withEvent:e]; if ([self.host counts:all]) self.host->is_over_text = true; }
- (void)touchesMoved:(NSSet<UITouch*>*)all withEvent:(UIEvent*)e { [self.host touchesMoved:all withEvent:e]; }
- (void)touchesEnded:(NSSet<UITouch*>*)all withEvent:(UIEvent*)e { [self.host touchesEnded:all withEvent:e]; }
- (void)touchesCancelled:(NSSet<UITouch*>*)all withEvent:(UIEvent*)e { [self.host touchesCancelled:all withEvent:e]; }

/* ---- The menu at what is selected. */
- (BOOL)canPerformAction:(SEL)a withSender:(id)s {
    if (a == @selector(cut:) || a == @selector(copy:)) return chosen.length > 0;
    if (a == @selector(paste:)) return kw_board().hasStrings;
    if (a == @selector(select:)) return !chosen.length && text.length > 0;
    if (a == @selector(selectAll:)) return chosen.length < text.length;
    if (a == @selector(delete:)) return NO;
    return [super canPerformAction:a withSender:s];
}
- (void)cut:(id)s { [self press:"x" with:8]; }
- (void)copy:(id)s { [self press:"c" with:8]; }
- (void)paste:(id)s { kw_pasted = kw_board().string; if (kw_pasted.length) [self press:"v" with:8]; }
- (void)select:(id)s {
    UITextPosition* at = kw_place(chosen.location);
    UITextRange* word = [self.tokenizer rangeEnclosingPosition:at withGranularity:UITextGranularityWord inDirection:UITextStorageDirectionBackward] ?: [self.tokenizer rangeEnclosingPosition:at withGranularity:UITextGranularityWord inDirection:UITextStorageDirectionForward];
    self.selectedTextRange = word ?: kw_range(NSMakeRange(0, text.length));
}
- (void)selectAll:(id)s { self.selectedTextRange = kw_range(NSMakeRange(0, text.length)); }
/* While a word is being put together all keys are for that. */
- (void)pressesBegan:(NSSet<UIPress*>*)all withEvent:(UIPressesEvent*)e { if (marked.length || ![self.host keys:all isText:true]) [super pressesBegan:all withEvent:e]; }
- (void)pressesEnded:(NSSet<UIPress*>*)all withEvent:(UIPressesEvent*)e { [self.host endKeys]; [super pressesEnded:all withEvent:e]; }
- (void)pressesCancelled:(NSSet<UIPress*>*)all withEvent:(UIPressesEvent*)e { [self.host endKeys]; [super pressesCancelled:all withEvent:e]; }
@end

@implementation KWUndo
- (int64_t)can {
    KWOwn* o = of ? of->own : nil;
    pthread_mutex_lock(&kw_lock);
    int64_t can = o && o->of ? o->of->can_do : 0;
    pthread_mutex_unlock(&kw_lock);
    return can;
}
- (BOOL)canUndo { return [self can] & 1; }
- (BOOL)canRedo { return [self can] & 2; }
- (void)undo { [of press:"z" with:8]; }
- (void)redo { [of press:"z" with:9]; }
@end

/* ---- A `text` of the program of which the user selects some words. It is the same but for what changes the text: nobody types in it, so there is no keyboard, and what is selected is only known here.
   It is there from when a finger rests on a word until one taps somewhere else. */
@interface KWReader : KWField <UIEditMenuInteractionDelegate> { @public UIEditMenuInteraction* menu; }
- (void)shows;
@end
@implementation KWReader
- (UITextInteractionMode)mode { return UITextInteractionModeNonEditable; }
/* In place of the keyboard, which would come up otherwise. */
- (UIView*)inputView { static UIView* none; if (!none) none = [[UIView alloc] initWithFrame:CGRectZero]; return none; }
- (void)insertText:(NSString*)t {}
- (void)deleteBackward {}
- (void)replaceRange:(UITextRange*)range withText:(NSString*)t {}
- (void)setMarkedText:(NSString*)t selectedRange:(NSRange)r {}
- (void)unmarkText {}
- (void)choose:(NSRange)r { chosen = r; if (!r.length) kw_later(^{ if (!self->chosen.length) kw_reads_no_more(self->own); }); }
- (BOOL)resignFirstResponder {
    bool is_done = [super resignFirstResponder];
    if (is_done && !is_leaving) kw_later(^{ kw_reads_no_more(self->own); });
    return is_done;
}
- (BOOL)canPerformAction:(SEL)a withSender:(id)s {
    if (a == @selector(cut:) || a == @selector(paste:) || a == @selector(select:) || a == @selector(delete:)) return NO;
    return [super canPerformAction:a withSender:s];
}
- (void)copy:(id)s { kw_board().string = [text substringWithRange:chosen]; }
/* Who takes all of it wants to do something with that, so the menu comes again. */
- (void)selectAll:(id)s { [super selectAll:s]; kw_later(^{ [self shows]; }); }
/* Copying by a key comes from the system. */
- (void)pressesBegan:(NSSet<UIPress*>*)all withEvent:(UIPressesEvent*)e { if (![self.host keys:all isText:false]) [super pressesBegan:all withEvent:e]; }
- (NSArray<UIKeyCommand*>*)keyCommands {
    return @[ [UIKeyCommand keyCommandWithInput:@"c" modifierFlags:UIKeyModifierCommand action:@selector(copy:)], [UIKeyCommand keyCommandWithInput:@"a" modifierFlags:UIKeyModifierCommand action:@selector(selectAll:)] ];
}
/* The finger that has chosen the word was down before this was there, so the system does not show the menu by itself. */
- (void)shows {
    if (!menu) { menu = [[UIEditMenuInteraction alloc] initWithDelegate:self]; [self addInteraction:menu]; }
    CGRect r = [self firstRectForRange:kw_range(chosen)];
    [menu presentEditMenuWithConfiguration:[UIEditMenuConfiguration configurationWithIdentifier:nil sourcePoint:CGPointMake(CGRectGetMidX(r), CGRectGetMinY(r))]];
}
- (CGRect)editMenuInteraction:(UIEditMenuInteraction*)i targetRectForConfiguration:(UIEditMenuConfiguration*)c {
    CGRect all = CGRectNull;
    for (UITextSelectionRect* r in [self selectionRectsForRange:kw_range(chosen)]) all = CGRectUnion(all, r.rect);
    return CGRectIsNull(all) ? self.bounds : all;
}
@end

static void kw_settle(KWOwn* o) { [o->field settle]; }
/* What is down on a view that goes now would never come up. */
static void kw_lets_go(KWOwn* o) {
    [o->view endKeys];
    if (o->view->is_over_text) [o->view lost];
}
static void kw_reads_no_more(KWOwn* o) {
    KWReader* r = o ? o->reader : nil;
    if (!r) return;
    o->reader = nil;
    if (o->of) kw_lets_go(o);
    r->is_leaving = true;
    [r->menu dismissMenu];
    if (r.isFirstResponder) { if (o->field) [o->field becomeFirstResponder]; else [o->view becomeFirstResponder]; }
    [r removeFromSuperview];
    r->own = nil;
    if (o->of) [o->view push:(kw_event){ .kind = EV_HELD, .key = 1, .mods = r->ident }];
}
/* Another text begins with the word at `at`, or with all of it for -2. With -1 it is only somewhere else, and without a node it has gone. */
void kw_reading(int64_t node, int64_t ident, const char* p, int64_t n, int64_t at, const int64_t box[4]) {
    @autoreleasepool {
        KWOwn* o = kw_own();
        NSString* text = kw_string(p, n);
        CGRect place = CGRectMake((double)box[0] / 64, (double)box[1] / 64, (double)box[2] / 64, (double)box[3] / 64);
        kw_later(^{
            if (!o->of || node < 0) { kw_reads_no_more(o); return; }
            if (at != -1) kw_reads_no_more(o);
            KWReader* r = o->reader;
            if (!r && at == -1) return;
            if (!r) { r = o->reader = [[KWReader alloc] initWith:o]; [o->view addSubview:r]; }
            r->node = node;
            r->ident = ident;
            r.frame = place;
            if (at == -1) { [r places]; return; }
            r->is_area = true;
            [r->text setString:text];
            NSUInteger i = at < 0 ? 0 : MIN(kw_chars(text, at), text.length ? text.length - 1 : 0);
            __block NSRange word = text.length ? [text rangeOfComposedCharacterSequenceAtIndex:i] : NSMakeRange(0, 0);
            [text enumerateSubstringsInRange:NSMakeRange(0, text.length) options:NSStringEnumerationByWords | NSStringEnumerationSubstringNotRequired usingBlock:^(NSString* w, NSRange is, NSRange around, BOOL* stop) {
                if (NSLocationInRange(i, is)) { word = is; *stop = YES; } else if (is.location > i) *stop = YES;
            }];
            r->chosen = at < 0 ? NSMakeRange(0, text.length) : word;
            [r becomeFirstResponder];
            [r places];
            [r shows];
        });
    }
}

/* A text gets the focus, or is another one, or none has it any more. */
static void kw_types(KWOwn* o, KWTyping* t) {
    if (!o->of) return;
    KWField* f = o->field;
    if (t->node < 0) {
        if (!f) return;
        o->field = nil;
        kw_lets_go(o);
        f->is_leaving = true;
        /* Keys go to the view then. The keyboard leaves with that. */
        if (f.isFirstResponder) [o->view becomeFirstResponder];
        [f removeFromSuperview];
        f->own = nil;
        return;
    }
    bool is_new = !f || f->ident != t->ident;
    if (!f) {
        f = o->field = [[KWField alloc] initWith:o];
        [o->view addSubview:f];
    }
    [f takes:t isNew:is_new];
    if (is_new && !f.isFirstResponder) [f becomeFirstResponder];
}
void kw_typing(int64_t node, int64_t ident, int64_t how, const char* p, int64_t n, int64_t anchor, int64_t caret, const int64_t box[4]) {
    @autoreleasepool {
        KWOwn* o = kw_own();
        KWTyping* t = [KWTyping new];
        t->node = node;
        t->ident = ident;
        t->heard = kw_last_edit;
        t->is_area = how & 1;
        t->has_mark = how & 2;
        t->text = kw_string(p, n);
        NSUInteger a = kw_chars(t->text, anchor), c = kw_chars(t->text, caret);
        t->chosen = NSMakeRange(MIN(a, c), MAX(a, c) - MIN(a, c));
        t->place = CGRectMake((double)box[0] / 64, (double)box[1] / 64, (double)box[2] / 64, (double)box[3] / 64);
        kw_later(^{ kw_types(o, t); });
    }
}
