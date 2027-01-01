// What `center_test.snru` sees of the center of macOS, and how it presses keys without a keyboard. The system never hears
// that something plays, so nothing takes the place of a player that the user has open.
#import <AppKit/AppKit.h>
#import <MediaPlayer/MediaPlayer.h>
#import <objc/runtime.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>

typedef MPRemoteCommandHandlerStatus (^handler)(MPRemoteCommandEvent *event);

static double told_rate = -1;
static NSInteger told_state = -1;
static NSMapTable *handlers;            // of each command, as the system would call it
static handler last;                    // stays after its command has none any more

static void swap(Class c, SEL what, id with) {
    Method m = class_getInstanceMethod(c, what);
    if (!m) { fprintf(stderr, "there is no %s\n", sel_getName(what)); exit(3); }
    method_setImplementation(m, imp_implementationWithBlock(with));
}
static IMP before(Class c, SEL what) { return method_getImplementation(class_getInstanceMethod(c, what)); }

void center_watch(void) {
    handlers = [NSMapTable strongToStrongObjectsMapTable];
    Class center = MPNowPlayingInfoCenter.class, command = MPRemoteCommand.class;
    // Playing goes on as a pause, here and in the rate. All else gets there as it is.
    void (*set_state)(id, SEL, NSInteger) = (void *)before(center, @selector(setPlaybackState:));
    swap(center, @selector(setPlaybackState:), ^(id me, NSInteger state) {
        told_state = state;
        set_state(me, @selector(setPlaybackState:), state == MPNowPlayingPlaybackStatePlaying ? MPNowPlayingPlaybackStatePaused : state);
    });
    swap(center, @selector(playbackState), ^NSInteger(id me) { (void)me; return told_state < 0 ? MPNowPlayingPlaybackStateUnknown : told_state; });
    void (*set_info)(id, SEL, NSDictionary *) = (void *)before(center, @selector(setNowPlayingInfo:));
    NSDictionary *(*get_info)(id, SEL) = (void *)before(center, @selector(nowPlayingInfo));
    swap(center, @selector(setNowPlayingInfo:), ^(id me, NSDictionary *info) {
        NSMutableDictionary *quiet = [info mutableCopy];
        told_rate = info ? [info[MPNowPlayingInfoPropertyPlaybackRate] doubleValue] : -1;
        if (quiet) quiet[MPNowPlayingInfoPropertyPlaybackRate] = @0;
        set_info(me, @selector(setNowPlayingInfo:), quiet);
    });
    swap(center, @selector(nowPlayingInfo), ^NSDictionary *(id me) {
        NSMutableDictionary *info = [get_info(me, @selector(nowPlayingInfo)) mutableCopy];
        if (info) info[MPNowPlayingInfoPropertyPlaybackRate] = @(told_rate);
        return info;
    });
    id (*add)(id, SEL, handler) = (void *)before(command, @selector(addTargetWithHandler:));
    swap(command, @selector(addTargetWithHandler:), ^id(id me, handler h) {
        last = h;
        [handlers setObject:h forKey:me];
        return add(me, @selector(addTargetWithHandler:), h);
    });
    void (*take)(id, SEL, id) = (void *)before(command, @selector(removeTarget:));
    swap(command, @selector(removeTarget:), ^(id me, id target) {
        [handlers removeObjectForKey:me];
        take(me, @selector(removeTarget:), target);
    });
}

/// What the center has, as a text: `-` for what is not there.
void center_read(const char *what, char *out, int64_t room) {
    @autoreleasepool {
        NSDictionary *info = MPNowPlayingInfoCenter.defaultCenter.nowPlayingInfo, *names = @{
            @"title": MPMediaItemPropertyTitle, @"artist": MPMediaItemPropertyArtist, @"album": MPMediaItemPropertyAlbumTitle, @"length": MPMediaItemPropertyPlaybackDuration,
            @"position": MPNowPlayingInfoPropertyElapsedPlaybackTime, @"rate": MPNowPlayingInfoPropertyPlaybackRate, @"live": MPNowPlayingInfoPropertyIsLiveStream,
            @"cover": MPMediaItemPropertyArtwork };
        NSString *name = @(what);
        id value = [name isEqual:@"state"] ? @[@"unknown", @"playing", @"paused", @"stopped"][(NSUInteger)MPNowPlayingInfoCenter.defaultCenter.playbackState] : names[name] ? info[names[name]] : nil;
        if ([value isKindOfClass:MPMediaItemArtwork.class]) {
            MPMediaItemArtwork *art = value;
            NSImage *image = [art imageWithSize:art.bounds.size];
            value = [NSString stringWithFormat:@"%gx%g", image.size.width, image.size.height];
        }
        snprintf(out, (size_t)room, "%s", value ? [[value description] UTF8String] : "-");
    }
}

/// The path of a new file, a PNG with one point.
const char *center_picture(void) {
    static char path[1024];
    @autoreleasepool {
        NSData *png = [[NSData alloc] initWithBase64EncodedString:@"iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR4nGM4YWT0HwAFHgIsJUf5cAAAAABJRU5ErkJggg==" options:0];
        NSString *file = [NSTemporaryDirectory() stringByAppendingPathComponent:[NSUUID.UUID.UUIDString stringByAppendingString:@".png"]];
        [png writeToFile:file atomically:NO];
        snprintf(path, sizeof path, "%s", file.fileSystemRepresentation);
    }
    return path;
}

static MPRemoteCommand *command_of(int key) {
    MPRemoteCommandCenter *c = MPRemoteCommandCenter.sharedCommandCenter;
    return @[c.playCommand, c.pauseCommand, c.togglePlayPauseCommand, c.stopCommand, c.nextTrackCommand, c.previousTrackCommand, c.changePlaybackPositionCommand][(NSUInteger)key];
}
bool center_is_enabled(int32_t key) { return command_of(key).enabled; }

@interface Moved : MPChangePlaybackPositionCommandEvent
@end
static double moved_to;
@implementation Moved
- (NSTimeInterval)positionTime { return moved_to; }
@end

static int press(handler h, double position) {
    moved_to = position;
    if (!h) return -1;
    __block int status = -2;
    // The system does not say on which thread it calls.
    dispatch_group_t all = dispatch_group_create();
    dispatch_group_async(all, dispatch_get_global_queue(QOS_CLASS_DEFAULT, 0), ^{ status = (int)h(class_createInstance(Moved.class, 0)); });
    dispatch_group_wait(all, DISPATCH_TIME_FOREVER);
    return status;
}
/// Presses a key the way that the system does it: on the event loop, whenever that runs.
void center_press_soon(int32_t key) {
    handler h = [handlers objectForKey:command_of(key)];
    dispatch_after(dispatch_time(DISPATCH_TIME_NOW, 20 * NSEC_PER_MSEC), dispatch_get_main_queue(), ^{ h(class_createInstance(Moved.class, 0)); });
}
/// What the handler of a key says: 0 if it went well, 200 if not, and -1 without a handler.
int32_t center_press(int32_t key, double position) { return press([handlers objectForKey:command_of(key)], position); }
int32_t center_press_last(void) { return press(last, 1); }
