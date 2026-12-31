/* Sound files and the output of macOS: `AVAudioFile` and `AVAudioEngine`. */
#import <AVFoundation/AVFoundation.h>
#import <AudioToolbox/AudioFile.h>
#import <CoreAudio/CoreAudio.h>
#include "audio.h"

#if !__has_feature(objc_arc)
#error "this file needs -fobjc-arc"
#endif

static void au_say(char *why, NSError *e, const char *what) {
    /* The text of an error of Core Audio is a number, which helps nobody. */
    NSString *text = [e.domain containsString:@"coreaudio"] ? nil : e.localizedDescription;
    snprintf(why, AU_WHY, "%s", text ? text.UTF8String : what);
}

/* ---- Files. */
const int au_mp3_delay = 0;
struct au_source {
    void *file, *read, *mixed, *mixer;  /* objects, which `au_source_close` gives back */
};
enum { AU_PIECE = 4096 };

static int64_t au_threw(NSException *x, char *why);

au_source *au_source_open(const char *path, int64_t *rate, int64_t *frames, char *why) {
    @autoreleasepool { @try {
        NSError *e = nil;
        NSURL *url = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:NO relativeToURL:nil];
        AVAudioFile *file = [[AVAudioFile alloc] initForReading:url commonFormat:AVAudioPCMFormatFloat32 interleaved:NO error:&e];
        AVAudioFormat *format = file.processingFormat;
        if (!file || format.channelCount < 1 || format.sampleRate < 1) {
            au_say(why, e, "this is no sound that macOS can read");
            return NULL;
        }
        AVAudioPCMBuffer *read = [[AVAudioPCMBuffer alloc] initWithPCMFormat:format frameCapacity:AU_PIECE], *mixed = nil;
        AVAudioConverter *mixer = nil;
        if (format.channelCount > 2) {
            /* The system knows which channel is where. */
            AVAudioFormat *two = [[AVAudioFormat alloc] initStandardFormatWithSampleRate:format.sampleRate channels:2];
            mixer = [[AVAudioConverter alloc] initFromFormat:format toFormat:two];
            mixer.downmix = YES;
            mixed = [[AVAudioPCMBuffer alloc] initWithPCMFormat:two frameCapacity:AU_PIECE];
        }
        au_source *s = read && (format.channelCount <= 2 || (mixer && mixed)) ? calloc(1, sizeof *s) : NULL;
        if (!s) {
            snprintf(why, AU_WHY, "%u channels are more than macOS can mix", format.channelCount);
            return NULL;
        }
        s->file = (__bridge_retained void *)file;
        s->read = (__bridge_retained void *)read;
        s->mixer = (__bridge_retained void *)mixer;
        s->mixed = (__bridge_retained void *)mixed;
        *rate = llround(format.sampleRate);
        *frames = file.length;
        return s;
    } @catch (NSException *x) { au_threw(x, why); return NULL; } }
}

/* AVFoundation throws at some damaged files instead of giving an error, which would end the program. */
static int64_t au_threw(NSException *x, char *why) {
    (void)x;
    if (why) snprintf(why, AU_WHY, "the file is damaged");
    return -1;
}

int64_t au_source_read(au_source *s, float *to, int64_t frames, char *why) {
    @autoreleasepool { @try {
        AVAudioFile *file = (__bridge AVAudioFile *)s->file;
        AVAudioPCMBuffer *b = (__bridge AVAudioPCMBuffer *)s->read;
        NSError *e = nil;
        /* At the end there is an error or nothing, as the kind of file is. */
        if (file.framePosition >= file.length && file.length > 0) return 0;
        b.frameLength = 0;
        if (![file readIntoBuffer:b frameCount:(AVAudioFrameCount)MIN(frames, AU_PIECE) error:&e]) {
            /* After a jump the end of an Opus file is an error, and so is that of one that is cut off. */
            if (!e || file.length <= 0 || e.code == kAudioFileEndOfFileError) return 0;
            au_say(why, e, "the file is damaged");
            return -1;
        }
        if (s->mixer && b.frameLength) {
            AVAudioPCMBuffer *mixed = (__bridge AVAudioPCMBuffer *)s->mixed;
            if (![(__bridge AVAudioConverter *)s->mixer convertToBuffer:mixed fromBuffer:b error:&e]) {
                au_say(why, e, "macOS cannot mix its channels");
                return -1;
            }
            b = mixed;
        }
        const float *left = b.floatChannelData[0], *right = b.floatChannelData[b.format.channelCount > 1];
        for (AVAudioFrameCount i = 0; i < b.frameLength; i++) { to[2 * i] = left[i]; to[2 * i + 1] = right[i]; }
        return b.frameLength;
    } @catch (NSException *x) { return au_threw(x, why); } }
}

bool au_source_seek(au_source *s, int64_t frame) {
    @autoreleasepool { @try {
        ((__bridge AVAudioFile *)s->file).framePosition = frame;
        [(__bridge AVAudioConverter *)s->mixer reset];
        return true;
    } @catch (NSException *x) { return au_threw(x, NULL) == 0; } }
}

void au_source_close(au_source *s) {
    if (!s) return;
    @autoreleasepool {
        for (int i = 0; i < 4; i++) {
            void *object = (void *[]){ s->file, s->read, s->mixed, s->mixer }[i];
            if (object) CFRelease(object);
        }
    }
    free(s);
}

/* ---- The device. */
const bool au_device_moves = false;

static AudioObjectID au_device(void) {
    AudioObjectID id = kAudioObjectUnknown;
    UInt32 size = sizeof id;
    AudioObjectPropertyAddress what = { kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    AudioObjectGetPropertyData(kAudioObjectSystemObject, &what, 0, NULL, &size, &id);
    return id;
}

int64_t au_device_rate(void) {
    AudioObjectID id = au_device();
    Float64 rate = 0;
    UInt32 size = sizeof rate;
    AudioObjectPropertyAddress what = { kAudioDevicePropertyNominalSampleRate, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    if (id == kAudioObjectUnknown || AudioObjectGetPropertyData(id, &what, 0, NULL, &size, &rate) != noErr) return 0;
    return llround(rate);
}

/* A text that a device says of itself, and whether it says it. The caller releases the text. */
static CFStringRef au_device_text(AudioObjectID id, AudioObjectPropertySelector which, bool *there) {
    CFStringRef text = NULL;
    UInt32 size = sizeof text;
    AudioObjectPropertyAddress what = { which, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    *there = id != kAudioObjectUnknown && AudioObjectGetPropertyData(id, &what, 0, NULL, &size, &text) == noErr && text != NULL;
    return text;
}

bool au_device_alive(int64_t id) {
    if (id <= 0) return false;
    UInt32 alive = 0;
    UInt32 size = sizeof alive;
    AudioObjectPropertyAddress what = { kAudioDevicePropertyDeviceIsAlive, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    return AudioObjectGetPropertyData((AudioObjectID)id, &what, 0, NULL, &size, &alive) == noErr && alive != 0;
}

int64_t au_device_of(const char *uid) {
    if (!uid[0]) return 0;
    CFStringRef text = CFStringCreateWithCString(NULL, uid, kCFStringEncodingUTF8);
    if (!text) return 0;
    AudioObjectID id = kAudioObjectUnknown;
    UInt32 size = sizeof id;
    AudioObjectPropertyAddress what = { kAudioHardwarePropertyTranslateUIDToDevice, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    OSStatus status = AudioObjectGetPropertyData(kAudioObjectSystemObject, &what, sizeof text, &text, &size, &id);
    CFRelease(text);
    return status == noErr && id != kAudioObjectUnknown ? id : 0;
}

int64_t au_device_name(int64_t id, char *to, size_t room) {
    bool there = false;
    to[0] = 0;
    CFStringRef text = au_device_text(id > 0 ? (AudioObjectID)id : au_device(), kAudioObjectPropertyName, &there);
    if (!there) return 0;
    CFStringGetCString(text, to, (CFIndex)room, kCFStringEncodingUTF8);
    CFRelease(text);
    return id > 0 ? id : au_device();
}

static int64_t au_kind(AudioObjectID id) {
    UInt32 transport = 0;
    UInt32 size = sizeof transport;
    AudioObjectPropertyAddress what = { kAudioDevicePropertyTransportType, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    if (AudioObjectGetPropertyData(id, &what, 0, NULL, &size, &transport) != noErr) return AU_OTHER;
    switch (transport) {
        case kAudioDeviceTransportTypeBuiltIn: return AU_BUILTIN;
        case kAudioDeviceTransportTypeUSB: return AU_USB;
        case kAudioDeviceTransportTypeBluetooth: case kAudioDeviceTransportTypeBluetoothLE: return AU_BLUETOOTH;
        case kAudioDeviceTransportTypeAirPlay: return AU_AIRPLAY;
        case kAudioDeviceTransportTypeDisplayPort: case kAudioDeviceTransportTypeHDMI: case kAudioDeviceTransportTypeThunderbolt: return AU_DISPLAY;
        case kAudioDeviceTransportTypeVirtual: case kAudioDeviceTransportTypeAggregate: case kAudioDeviceTransportTypeAutoAggregate: return AU_VIRTUAL;
        default: return AU_OTHER;
    }
}

/* The chosen one first, then the one of the system, then the others as the system lists them. */
static int au_rank(const au_device_info *d) { return d->chosen ? 0 : d->is_default ? 1 : 2; }

int64_t au_devices_list(au_device_info *to, int64_t room, int64_t chosen) {
    AudioObjectID ids[64];
    UInt32 size = sizeof ids;
    AudioObjectPropertyAddress what = { kAudioHardwarePropertyDevices, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };
    if (AudioObjectGetPropertyData(kAudioObjectSystemObject, &what, 0, NULL, &size, ids) != noErr) return 0;
    AudioObjectID preferred = au_device();
    int64_t count = 0;
    for (UInt32 i = 0; i < size / sizeof ids[0] && count < room; i++) {
        /* Only what can play: it has a stream that goes out. */
        UInt32 streams = 0, bytes = sizeof streams;
        AudioObjectPropertyAddress out = { kAudioDevicePropertyStreams, kAudioDevicePropertyScopeOutput, kAudioObjectPropertyElementMain };
        if (!au_device_alive(ids[i]) || AudioObjectGetPropertyData(ids[i], &out, 0, NULL, &bytes, &streams) != noErr || streams == 0) continue;
        bool there = false;
        CFStringRef uid = au_device_text(ids[i], kAudioDevicePropertyDeviceUID, &there);
        if (!there) continue;
        au_device_info *d = &to[count];
        memset(d, 0, sizeof *d);
        CFStringGetCString(uid, d->uid, sizeof d->uid, kCFStringEncodingUTF8);
        CFRelease(uid);
        /* The system makes an aggregate of the device of the system for its own routing, under a name of its own. It is no
           device of the user, and comes and goes. */
        if (strncmp(d->uid, "CADefaultDevice", 15) == 0) continue;
        CFStringRef name = au_device_text(ids[i], kAudioObjectPropertyName, &there);
        if (there) { CFStringGetCString(name, d->name, sizeof d->name, kCFStringEncodingUTF8); CFRelease(name); }
        if (strncmp(d->name, "CADefaultDevice", 15) == 0) continue;
        d->kind = au_kind(ids[i]);
        d->is_default = ids[i] == preferred;
        d->chosen = chosen > 0 && (AudioObjectID)chosen == ids[i];
        count++;
    }
    for (int64_t i = 1; i < count; i++) {
        au_device_info d = to[i];
        int64_t j = i;
        while (j > 0 && au_rank(&to[j - 1]) > au_rank(&d)) { to[j] = to[j - 1]; j--; }
        to[j] = d;
    }
    return count;
}

/* The system may be about to say something while the player goes. */
@interface AUWatch : NSObject { @public au_player *player; }
- (void)changed;
- (void)ends;
@end
@implementation AUWatch
- (void)changed { @synchronized (self) { if (player) au_device_changed(player); } }
- (void)ends { @synchronized (self) { player = NULL; } }
@end

struct au_output {
    void *engine, *node, *pulled, *watch, *noted, *listens;     /* objects */
    bool device;
    int64_t chosen;     /* the device the program asked for, or 0 for the one of the system */
    double rate;
};

static const AudioObjectPropertyAddress au_which = { kAudioHardwarePropertyDefaultOutputDevice, kAudioObjectPropertyScopeGlobal, kAudioObjectPropertyElementMain };

au_output *au_output_new(au_player *p, bool device, int64_t rate, int64_t chosen, char *why) {
    @autoreleasepool {
        /* The engine throws what it does not like. */
        @try {
            AVAudioEngine *engine = [[AVAudioEngine alloc] init];
            AVAudioFormat *format = [[AVAudioFormat alloc] initStandardFormatWithSampleRate:rate channels:2];
            NSError *e = nil;
            if (!device && ![engine enableManualRenderingMode:AVAudioEngineManualRenderingModeOffline format:format maximumFrameCount:AU_PIECE error:&e]) {
                au_say(why, e, "macOS cannot render sound");
                return NULL;
            }
            /* The program chose a device. The output unit is told before the engine starts, and the sound stays there
               when the device of the system changes. */
            AudioObjectID wanted = kAudioObjectUnknown;
            if (device && chosen > 0 && au_device_alive(chosen)) {
                wanted = (AudioObjectID)chosen;
                OSStatus status = AudioUnitSetProperty(engine.outputNode.audioUnit, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &wanted, sizeof wanted);
                if (status != noErr) {
                    snprintf(why, AU_WHY, "macOS cannot play on that device");
                    return NULL;
                }
            }
            if (device && [engine.outputNode outputFormatForBus:0].channelCount == 0) {
                snprintf(why, AU_WHY, "this computer has nothing to play sound on");
                return NULL;
            }
            AVAudioSourceNode *node = [[AVAudioSourceNode alloc] initWithFormat:format renderBlock:
                ^OSStatus(BOOL *silent, const AudioTimeStamp *when, AVAudioFrameCount frames, AudioBufferList *to) {
                    (void)silent; (void)when;
                    au_render(p, to->mBuffers[0].mData, to->mBuffers[1].mData, 1, frames);
                    return noErr;
                }];
            [engine attachNode:node];
            [engine connect:node to:engine.mainMixerNode format:format];
            if (!device) [engine connect:engine.mainMixerNode to:engine.outputNode format:format];
            au_output *o = calloc(1, sizeof *o);
            if (!o) return NULL;
            o->device = device;
            o->chosen = wanted == kAudioObjectUnknown ? 0 : wanted;
            o->rate = rate;
            o->engine = (__bridge_retained void *)engine;
            o->node = (__bridge_retained void *)node;
            if (!device) {
                o->pulled = (__bridge_retained void *)[[AVAudioPCMBuffer alloc] initWithPCMFormat:format frameCapacity:AU_PIECE];
                return o;
            }
            AUWatch *watch = [[AUWatch alloc] init];
            watch->player = p;
            o->watch = (__bridge_retained void *)watch;
            id noted = [NSNotificationCenter.defaultCenter addObserverForName:AVAudioEngineConfigurationChangeNotification object:engine queue:nil
                usingBlock:^(NSNotification *n) { (void)n; [watch changed]; }];
            o->noted = (__bridge_retained void *)noted;
            AudioObjectPropertyListenerBlock listens = ^(UInt32 n, const AudioObjectPropertyAddress *what) { (void)n; (void)what; [watch changed]; };
            o->listens = (__bridge_retained void *)listens;
            AudioObjectAddPropertyListenerBlock(kAudioObjectSystemObject, &au_which, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), listens);
            return o;
        } @catch (NSException *x) {
            snprintf(why, AU_WHY, "%s", x.reason.UTF8String);
            return NULL;
        }
    }
}

bool au_output_start(au_output *o, char *why) {
    @autoreleasepool {
        @try {
            NSError *e = nil;
            if ([(__bridge AVAudioEngine *)o->engine startAndReturnError:&e]) return true;
            au_say(why, e, "macOS does not open the device for sound");
        } @catch (NSException *x) {
            snprintf(why, AU_WHY, "%s", x.reason.UTF8String);
        }
        return false;
    }
}

void au_output_stop(au_output *o) {
    @autoreleasepool { [(__bridge AVAudioEngine *)o->engine stop]; }
}

bool au_output_runs(au_output *o) {
    @autoreleasepool { return ((__bridge AVAudioEngine *)o->engine).isRunning; }
}

void au_output_free(au_output *o) {
    if (!o) return;
    @autoreleasepool {
        if (o->device) {
            [(__bridge AUWatch *)o->watch ends];
            [NSNotificationCenter.defaultCenter removeObserver:(__bridge id)o->noted];
            AudioObjectRemovePropertyListenerBlock(kAudioObjectSystemObject, &au_which, dispatch_get_global_queue(QOS_CLASS_USER_INITIATED, 0), (__bridge AudioObjectPropertyListenerBlock)o->listens);
        }
        [(__bridge AVAudioEngine *)o->engine stop];
        void *objects[] = { o->node, o->engine, o->pulled, o->watch, o->noted, o->listens };
        for (int i = 0; i < 6; i++) if (objects[i]) CFRelease(objects[i]);
    }
    free(o);
}

int64_t au_output_device(au_output *o, char *to, size_t room) {
    /* What was chosen plays as long as it is there. */
    bool there = au_device_alive(o->chosen);
    return au_device_name(there ? o->chosen : 0, to, room);
}

int64_t au_output_delay(au_output *o) {
    if (!o->device) return 0;
    @autoreleasepool {
        AVAudioOutputNode *out = ((__bridge AVAudioEngine *)o->engine).outputNode;
        return llround(out.presentationLatency * o->rate);
    }
}

bool au_output_pull(au_output *o, float *to, int64_t frames, char *why) {
    @autoreleasepool {
        AVAudioPCMBuffer *b = (__bridge AVAudioPCMBuffer *)o->pulled;
        for (int64_t done = 0; done < frames;) {
            NSError *e = nil;
            AVAudioFrameCount n = (AVAudioFrameCount)MIN(frames - done, AU_PIECE);
            if ([(__bridge AVAudioEngine *)o->engine renderOffline:n toBuffer:b error:&e] != AVAudioEngineManualRenderingStatusSuccess || b.frameLength != n) {
                au_say(why, e, "macOS stopped rendering sound");
                return false;
            }
            const float *left = b.floatChannelData[0], *right = b.floatChannelData[1];
            for (AVAudioFrameCount i = 0; i < n; i++) { to[2 * (done + i)] = left[i]; to[2 * (done + i) + 1] = right[i]; }
            done += n;
        }
        return true;
    }
}
