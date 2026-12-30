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
        /* The Finder gives numbers of files, and wants no path of them. */
        const char* path = (u.filePathURL ?: u).fileSystemRepresentation;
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
