// Now Playing of macOS, and its commands: the keys on a keyboard, buttons on headphones, the menu bar, Siri.
#import <AppKit/AppKit.h>
#import <MediaPlayer/MediaPlayer.h>
#include "media.h"

@interface SaanruMedia : NSObject
@property saanru_port *port;
/// What `addTargetWithHandler:` gave for each key, or `NSNull`.
@property NSMutableArray *targets;
/// The keys that this program ever said something about.
@property NSMutableIndexSet *known;
@end
@implementation SaanruMedia
- (void)dealloc { saanru_port_drop(_port); }
@end

// There is one center for a program.
static bool is_open;

static MPRemoteCommand *command_of(int key) {
    MPRemoteCommandCenter *c = MPRemoteCommandCenter.sharedCommandCenter;
    switch (key) {
        case KEY_PLAY: return c.playCommand;
        case KEY_PAUSE: return c.pauseCommand;
        case KEY_TOGGLE: return c.togglePlayPauseCommand;
        case KEY_STOP: return c.stopCommand;
        case KEY_NEXT: return c.nextTrackCommand;
        case KEY_PREVIOUS: return c.previousTrackCommand;
        default: return c.changePlaybackPositionCommand;
    }
}

media *krmedia_open(const char *id, const char *name, saanru_port *to, char *why, int64_t room) {
    (void)id; (void)name;               // the system takes both from the bundle
    if (is_open) { snprintf(why, (size_t)room, "there is a session already; drop it before you open another one"); return NULL; }
    SaanruMedia *m = [SaanruMedia new];
    m.port = saanru_port_keep(to);
    m.targets = [NSMutableArray new];
    m.known = [NSMutableIndexSet new];
    for (int i = 0; i < KEY_COUNT; i++) [m.targets addObject:NSNull.null];
    is_open = true;
    return (media *)CFBridgingRetain(m);
}

void krmedia_take(media *of, int32_t key, bool on) {
    if (!of || key < 0 || key >= KEY_COUNT) return;
    @autoreleasepool {
        SaanruMedia *m = (__bridge SaanruMedia *)(void *)of;
        bool was = m.targets[key] != NSNull.null;
        if (was == on) return;
        MPRemoteCommand *command = command_of(key);
        [m.known addIndex:(NSUInteger)key];
        if (!on) {
            [command removeTarget:m.targets[key]];
            m.targets[key] = NSNull.null;
            command.enabled = NO;
            return;
        }
        // The system may call it on any thread, and once more while the session ends.
        SaanruMedia *__weak weak = m;
        command.enabled = YES;
        m.targets[key] = [command addTargetWithHandler:^(MPRemoteCommandEvent *event) {
            NS_VALID_UNTIL_END_OF_SCOPE SaanruMedia *still = weak;
            if (!still) return MPRemoteCommandHandlerStatusCommandFailed;
            saanru_port *port = still.port;
            bool sent = key == KEY_SEEK ? [event isKindOfClass:MPChangePlaybackPositionCommandEvent.class] && media_seek(port, ((MPChangePlaybackPositionCommandEvent *)event).positionTime)
                                        : media_command(port, key);
            return sent ? MPRemoteCommandHandlerStatusSuccess : MPRemoteCommandHandlerStatusCommandFailed;
        }];
    }
}

static NSString *text(const char *s) {
    char *clean = media_text(s);
    NSString *made = [NSString stringWithUTF8String:clean];
    free(clean);
    return made;
}

bool krmedia_show(media *of, const char *title, const char *artist, const char *album, double length, const void *cover, int64_t size) {
    if (!of) return true;
    @autoreleasepool {
        MPNowPlayingInfoCenter *center = MPNowPlayingInfoCenter.defaultCenter;
        NSMutableDictionary *info = [NSMutableDictionary new];
        info[MPMediaItemPropertyTitle] = text(title);
        if (*artist) info[MPMediaItemPropertyArtist] = text(artist);
        if (*album) info[MPMediaItemPropertyAlbumTitle] = text(album);
        info[MPNowPlayingInfoPropertyMediaType] = @(MPNowPlayingInfoMediaTypeAudio);
        double seconds = media_seconds(length);
        if (seconds > 0) info[MPMediaItemPropertyPlaybackDuration] = @(seconds);
        else info[MPNowPlayingInfoPropertyIsLiveStream] = @YES;
        info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = @0;
        info[MPNowPlayingInfoPropertyPlaybackRate] = center.nowPlayingInfo[MPNowPlayingInfoPropertyPlaybackRate] ?: @0;
        NSImage *image = size > 0 ? [[NSImage alloc] initWithData:[NSData dataWithBytes:cover length:(NSUInteger)size]] : nil;
        if (image.isValid && image.size.width > 0) {
            info[MPMediaItemPropertyArtwork] = [[MPMediaItemArtwork alloc] initWithBoundsSize:image.size requestHandler:^(CGSize wanted) { (void)wanted; return image; }];
        }
        center.nowPlayingInfo = info;
        if (center.playbackState != MPNowPlayingPlaybackStatePlaying) center.playbackState = MPNowPlayingPlaybackStatePaused;
        return size == 0 || info[MPMediaItemPropertyArtwork] != nil;
    }
}

void krmedia_play(media *of, double position, double rate) {
    if (!of) return;
    @autoreleasepool {
        MPNowPlayingInfoCenter *center = MPNowPlayingInfoCenter.defaultCenter;
        NSMutableDictionary *info = [center.nowPlayingInfo mutableCopy];
        if (!info) return;              // nothing to show it for
        info[MPNowPlayingInfoPropertyElapsedPlaybackTime] = @(media_seconds(position));
        info[MPNowPlayingInfoPropertyPlaybackRate] = @(rate);
        center.nowPlayingInfo = info;
        center.playbackState = rate > 0 ? MPNowPlayingPlaybackStatePlaying : MPNowPlayingPlaybackStatePaused;
    }
}

void krmedia_clear(media *of) {
    if (!of) return;
    @autoreleasepool {
        MPNowPlayingInfoCenter.defaultCenter.nowPlayingInfo = nil;
        MPNowPlayingInfoCenter.defaultCenter.playbackState = MPNowPlayingPlaybackStateStopped;
    }
}

bool krmedia_turn(media *of) {
    if (!of || NSApp.isRunning) return false;
    @autoreleasepool { CFRunLoopRunInMode(kCFRunLoopDefaultMode, 0, false); }
    return true;
}

void krmedia_close(media *of) {
    if (!of) return;
    @autoreleasepool {
        SaanruMedia *m = CFBridgingRelease(of);
        for (int key = 0; key < KEY_COUNT; key++) {
            if (![m.known containsIndex:(NSUInteger)key]) continue;
            krmedia_take((__bridge void *)m, key, false);
            command_of(key).enabled = YES;      // as it was before
        }
        krmedia_clear((__bridge void *)m);
    }
    is_open = false;
}
