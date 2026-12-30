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
