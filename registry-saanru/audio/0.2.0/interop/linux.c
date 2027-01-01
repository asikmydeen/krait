/* Sound files and the output of Linux: GStreamer. It is opened when a program first needs it, so nothing of it is needed
   to build one, and what is used of it is written here. */
#define _GNU_SOURCE
#include "audio.h"
#include <dlfcn.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

/* ---- What is used of the libraries. */
typedef struct { uint32_t domain; int code; char *message; } gs_error;
/* The start of all that GStreamer counts the owners of, and what is behind it here. */
typedef struct { size_t type; int owners, lock; unsigned flags; void *copy, *dispose, *free; unsigned kind; void *data; } gs_mini;
typedef struct { gs_mini mini; void *pool; uint64_t pts, dts, duration; } gs_buffer;
typedef struct { gs_mini mini; int type; } gs_message;
typedef struct { int flags; double rate, applied; int format; uint64_t base, offset, start, stop, time, position, duration; } gs_segment;
enum {
    GS_NULL = 1, GS_READY = 2, GS_PAUSED = 3, GS_PLAYING = 4,       /* states */
    GS_FAILURE = 0, GS_TIME = 3, GS_FLUSH = 1, GS_ACCURATE = 2,
    GS_ERROR = 1 << 1, GS_DROP = 0, GS_PASS = 1
};
#define GS_NONE UINT64_MAX
#define GS_SECOND 1000000000

typedef struct gs_list { void *data; struct gs_list *next, *prev; } gs_list;

#define GS_GLIB(F) F(void, g_list_free, (gs_list *)) F(void, g_free, (void *)) F(void, g_error_free, (gs_error *))
#define GS_GOBJECT(F) \
    F(const char *, g_type_name_from_instance, (void *)) \
    F(void, g_object_set, (void *, const char *, ...)) F(void *, g_object_class_find_property, (void *, const char *)) \
    F(unsigned long, g_signal_connect_data, (void *, const char *, void (*)(void), void *, void *, int))
#define GS_CORE(F) \
    F(int, gst_init_check, (int *, char ***, gs_error **)) F(void *, gst_parse_launch, (const char *, gs_error **)) F(void *, gst_bin_get_by_name, (void *, const char *)) \
    F(int, gst_element_set_state, (void *, int)) F(int, gst_element_get_state, (void *, int *, int *, uint64_t)) \
    F(int, gst_element_seek_simple, (void *, int, int, int64_t)) F(int, gst_element_query_duration, (void *, int, int64_t *)) F(int, gst_element_query_position, (void *, int, int64_t *)) \
    F(void *, gst_element_get_bus, (void *)) F(gs_message *, gst_bus_pop_filtered, (void *, int)) F(void, gst_bus_set_sync_handler, (void *, int (*)(void *, gs_message *, void *), void *, void *)) \
    F(void, gst_message_parse_error, (gs_message *, gs_error **, char **)) \
    F(void, gst_object_unref, (void *)) F(void, gst_mini_object_unref, (void *)) \
    F(gs_buffer *, gst_sample_get_buffer, (void *)) F(void *, gst_sample_get_caps, (void *)) F(gs_segment *, gst_sample_get_segment, (void *)) \
    F(void *, gst_caps_get_structure, (void *, unsigned)) F(int, gst_structure_get_int, (void *, const char *, int *)) \
    F(gs_buffer *, gst_buffer_new_allocate, (void *, size_t, void *)) F(size_t, gst_buffer_get_size, (gs_buffer *)) \
    F(size_t, gst_buffer_extract, (gs_buffer *, size_t, void *, size_t)) F(size_t, gst_buffer_fill, (gs_buffer *, size_t, const void *, size_t))
#define GS_DEVICES(F) \
    F(void *, gst_device_monitor_new, (void)) F(unsigned, gst_device_monitor_add_filter, (void *, const char *, void *)) F(int, gst_device_monitor_start, (void *)) F(void, gst_device_monitor_stop, (void *)) \
    F(void *, gst_device_monitor_get_bus, (void *)) F(gs_list *, gst_device_monitor_get_devices, (void *)) F(char *, gst_device_get_display_name, (void *)) F(void *, gst_device_get_properties, (void *)) \
    F(int, gst_structure_get_boolean, (void *, const char *, int *)) F(void, gst_structure_free, (void *))
#define GS_APP(F) \
    F(void *, gst_app_sink_try_pull_preroll, (void *, uint64_t)) F(void *, gst_app_sink_try_pull_sample, (void *, uint64_t)) F(int, gst_app_sink_is_eos, (void *)) \
    F(int, gst_app_src_push_buffer, (void *, gs_buffer *))
#define GS_FIELD(ret, name, args) ret (*name) args;
static struct { GS_GLIB(GS_FIELD) GS_GOBJECT(GS_FIELD) GS_CORE(GS_FIELD) GS_DEVICES(GS_FIELD) GS_APP(GS_FIELD) } gs;

static char gs_missing[AU_WHY];
static void *gs_library(const char *file) {
    void *lib = gs_missing[0] ? NULL : dlopen(file, RTLD_NOW | RTLD_LOCAL);
    if (!lib && !gs_missing[0]) snprintf(gs_missing, AU_WHY, "sound needs GStreamer (%s), which this computer does not have: `apt install gstreamer1.0-plugins-good` adds it", file);
    return lib;
}
static void gs_open(void) {
    void *lib;
#define GS_FIND(ret, name, args) \
    if (lib && !(*(void **)&gs.name = dlsym(lib, #name)) && !gs_missing[0]) snprintf(gs_missing, AU_WHY, "the GStreamer of this computer is too old for sound: it has no `%s`", #name);
    lib = gs_library("libglib-2.0.so.0");
    GS_GLIB(GS_FIND)
    lib = gs_library("libgobject-2.0.so.0");
    GS_GOBJECT(GS_FIND)
    lib = gs_library("libgstreamer-1.0.so.0");
    GS_CORE(GS_FIND)
    GS_DEVICES(GS_FIND)
    lib = gs_library("libgstapp-1.0.so.0");
    GS_APP(GS_FIND)
    if (gs_missing[0]) return;
    gs_error *e = NULL;
    if (gs.gst_init_check(NULL, NULL, &e)) return;
    snprintf(gs_missing, AU_WHY, "GStreamer does not start: %.300s", e ? e->message : "it does not say why");
    if (e) gs.g_error_free(e);
}
static bool gs_ready(char *why) {
    static pthread_once_t once = PTHREAD_ONCE_INIT;
    pthread_once(&once, gs_open);
    if (gs_missing[0]) snprintf(why, AU_WHY, "%s", gs_missing);
    return !gs_missing[0];
}

/* The first error that a pipeline has told, if there is one. */
static bool gs_failed(void *pipeline, char *why) {
    void *bus = gs.gst_element_get_bus(pipeline);
    gs_message *m = gs.gst_bus_pop_filtered(bus, GS_ERROR);
    gs.gst_object_unref(bus);
    if (!m) return false;
    gs_error *e = NULL;
    char *more = NULL;
    gs.gst_message_parse_error(m, &e, &more);
    snprintf(why, AU_WHY, "%s", e ? e->message : "GStreamer does not say why");
    if (e) gs.g_error_free(e);
    gs.g_free(more);
    gs.gst_mini_object_unref(m);
    return true;
}
/* Gives back a pipeline with its parts. */
static void gs_end(void *pipeline, void *part) {
    if (part) gs.gst_object_unref(part);
    if (!pipeline) return;
    gs.gst_element_set_state(pipeline, GS_NULL);
    gs.gst_object_unref(pipeline);
}

/* ---- Files. */
const int au_mp3_delay = 529;
struct au_source {
    void *pipeline, *sink;
    void *sample;               /* what is read now: frames from `at` up to `end` of its buffer */
    int64_t at, end;
    int64_t rate;
};

static void au_drop(au_source *s) {
    if (s->sample) gs.gst_mini_object_unref(s->sample);
    s->sample = NULL;
}

au_source *au_source_open(const char *path, int64_t *rate, int64_t *frames, char *why) {
    if (!gs_ready(why)) return NULL;
    gs_error *e = NULL;
    void *pipeline = gs.gst_parse_launch("filesrc name=file ! decodebin ! audioconvert ! audio/x-raw,format=F32LE,channels=2,layout=interleaved"
        " ! appsink name=sink sync=false max-buffers=4", &e);
    if (e) {
        snprintf(why, AU_WHY, "%s", e->message);
        gs.g_error_free(e);
        gs_end(pipeline, NULL);
        return NULL;
    }
    void *file = gs.gst_bin_get_by_name(pipeline, "file"), *sink = gs.gst_bin_get_by_name(pipeline, "sink");
    gs.g_object_set(file, "location", path, NULL);
    gs.gst_object_unref(file);
    snprintf(why, AU_WHY, "this is no sound that GStreamer can read");
    int state = 0, hz = 0;
    bool good = gs.gst_element_set_state(pipeline, GS_PAUSED) != GS_FAILURE && gs.gst_element_get_state(pipeline, &state, NULL, 20ull * GS_SECOND) != GS_FAILURE && state == GS_PAUSED;
    void *first = good ? gs.gst_app_sink_try_pull_preroll(sink, GS_SECOND) : NULL;
    if (first) {
        void *caps = gs.gst_sample_get_caps(first);
        if (caps) gs.gst_structure_get_int(gs.gst_caps_get_structure(caps, 0), "rate", &hz);
        gs.gst_mini_object_unref(first);
    }
    au_source *s = hz > 0 ? calloc(1, sizeof *s) : NULL;
    if (!s) {
        gs_failed(pipeline, why);
        gs_end(pipeline, sink);
        return NULL;
    }
    int64_t ns = 0;
    *frames = gs.gst_element_query_duration(pipeline, GS_TIME, &ns) && ns > 0 ? (int64_t)((double)ns * hz / GS_SECOND + 0.5) : 0;
    *rate = s->rate = hz;
    s->pipeline = pipeline;
    s->sink = sink;
    gs.gst_element_set_state(pipeline, GS_PLAYING);
    return s;
}

/* The next piece of the file. 0 at the end, and -1 if there is none. */
static int au_piece(au_source *s, char *why) {
    au_drop(s);
    for (int tries = 0; tries < 200; tries++) {
        s->sample = gs.gst_app_sink_try_pull_sample(s->sink, GS_SECOND / 10);
        if (!s->sample) {
            if (gs_failed(s->pipeline, why)) return -1;
            if (gs.gst_app_sink_is_eos(s->sink)) return 0;
            continue;
        }
        gs_buffer *b = gs.gst_sample_get_buffer(s->sample);
        gs_segment *part = gs.gst_sample_get_segment(s->sample);
        s->at = 0;
        s->end = (int64_t)(gs.gst_buffer_get_size(b) / (2 * sizeof(float)));
        /* What an encoder put around the sound, and what comes before the place of a seek, is outside of this. */
        if (b->pts != GS_NONE && part && part->format == GS_TIME) {
            double each = (double)s->rate / GS_SECOND;
            if (b->pts < part->start) s->at = (int64_t)((double)(part->start - b->pts) * each + 0.5);
            /* Where GStreamer cuts itself, rounding can leave one frame that lasts no time. */
            if (b->duration != GS_NONE && (double)b->duration * each < 0.5) s->at = s->end;
            if (part->stop != GS_NONE) {
                int64_t most = part->stop > b->pts ? (int64_t)((double)(part->stop - b->pts) * each + 0.5) : 0;
                if (s->end > most) s->end = most;
            }
        }
        if (s->at < s->end) return 1;
        au_drop(s);
    }
    snprintf(why, AU_WHY, "nothing comes from the file");
    return -1;
}

int64_t au_source_read(au_source *s, float *to, int64_t frames, char *why) {
    if (!s->sample || s->at >= s->end) {
        int more = au_piece(s, why);
        if (more <= 0) return more;
    }
    int64_t n = s->end - s->at < frames ? s->end - s->at : frames;
    size_t frame = 2 * sizeof(float);
    gs.gst_buffer_extract(gs.gst_sample_get_buffer(s->sample), (size_t)s->at * frame, to, (size_t)n * frame);
    s->at += n;
    return n;
}

bool au_source_seek(au_source *s, int64_t frame) {
    au_drop(s);
    return gs.gst_element_seek_simple(s->pipeline, GS_TIME, GS_FLUSH | GS_ACCURATE, (int64_t)((double)frame * GS_SECOND / (double)s->rate + 0.5));
}

void au_source_close(au_source *s) {
    if (!s) return;
    au_drop(s);
    gs_end(s->pipeline, s->sink);
    free(s);
}

/* ---- The device: the one that the user has chosen for PipeWire or PulseAudio, which move the sound themselves. */
const bool au_device_moves = true;
int64_t au_device_rate(void) { return 48000; }

struct au_output {
    au_player *player;
    void *pipeline, *source;    /* NULL without a device */
    int64_t rate;
    _Atomic int64_t given;      /* frames since it was started */
    atomic_bool stopped;
    void *devices;              /* tells which there are */
    atomic_bool fake;           /* there is none, and GStreamer plays to nobody */
};

/* GStreamer wants the next piece: 10 ms. */
static void au_needed(void *source, unsigned size, void *of) {
    (void)size;
    au_output *o = of;
    float frames[2 * 512];
    int64_t n = o->rate / 100 < 512 ? o->rate / 100 : 512, given = atomic_load(&o->given);
    /* PulseAudio loses some 10 ms when it starts, which would be the first beat. */
    if (given < o->rate / 33) memset(frames, 0, sizeof frames); else au_render(o->player, frames, frames + 1, 2, n);
    gs_buffer *b = gs.gst_buffer_new_allocate(NULL, (size_t)n * 2 * sizeof(float), NULL);
    if (!b) return;
    gs.gst_buffer_fill(b, 0, frames, (size_t)n * 2 * sizeof(float));
    b->pts = (uint64_t)(given * GS_SECOND / o->rate);
    b->duration = (uint64_t)((given + n) * GS_SECOND / o->rate) - b->pts;
    atomic_store(&o->given, given + n);
    gs.gst_app_src_push_buffer(source, b);
}

/* An output keeps 200 ms, so that long a pause would not be heard. */
static void au_added(void *pipeline, void *bin, void *part, void *of) {
    (void)pipeline; (void)bin;
    void *kind = *(void **)part;
    if (!strcmp(gs.g_type_name_from_instance(part), "GstFakeSink")) atomic_store(&((au_output *)of)->fake, true);
    if (gs.g_object_class_find_property(kind, "buffer-time") && gs.g_object_class_find_property(kind, "latency-time"))
        gs.g_object_set(part, "buffer-time", (int64_t)40000, "latency-time", (int64_t)10000, NULL);
}

static int au_said(void *bus, gs_message *m, void *of) {
    (void)bus;
    au_output *o = of;
    if (m->type == GS_ERROR && !atomic_exchange(&o->stopped, true)) au_device_changed(o->player);
    return GS_PASS;
}

static int au_other(void *bus, gs_message *m, void *of) {
    (void)bus; (void)m;
    au_device_changed(((au_output *)of)->player);
    return GS_DROP;
}

/* The system moves the sound to another device itself here, so a program cannot choose one, and none are listed. */
int64_t au_devices_list(au_device_info *to, int64_t room, int64_t chosen) { (void)to; (void)room; (void)chosen; return 0; }
bool au_device_alive(int64_t id) { return id == 0; }
int64_t au_device_of(const char *uid) { (void)uid; return 0; }
int64_t au_device_name(int64_t id, char *to, size_t room) { (void)id; if (room) to[0] = 0; return 0; }

au_output *au_output_new(au_player *p, bool device, int64_t rate, int64_t chosen, char *why) {
    (void)chosen;
    au_output *o = calloc(1, sizeof *o);
    if (!o) return NULL;
    o->player = p;
    o->rate = rate;
    atomic_init(&o->stopped, true);
    if (!device) return o;
    if (!gs_ready(why)) { free(o); return NULL; }
    char text[300];
    snprintf(text, sizeof text, "appsrc name=source format=time max-bytes=1 caps=audio/x-raw,format=F32LE,channels=2,layout=interleaved,rate=%lld"
        " ! audioconvert ! audioresample ! autoaudiosink name=sink", (long long)rate);
    gs_error *e = NULL;
    o->pipeline = gs.gst_parse_launch(text, &e);
    if (e) {
        snprintf(why, AU_WHY, "%s", e->message);
        gs.g_error_free(e);
        gs_end(o->pipeline, NULL);
        free(o);
        return NULL;
    }
    o->source = gs.gst_bin_get_by_name(o->pipeline, "source");
    gs.g_signal_connect_data(o->source, "need-data", (void (*)(void))au_needed, o, NULL, 0);
    gs.g_signal_connect_data(o->pipeline, "deep-element-added", (void (*)(void))au_added, o, NULL, 0);
    void *bus = gs.gst_element_get_bus(o->pipeline);
    gs.gst_bus_set_sync_handler(bus, au_said, o, NULL);
    gs.gst_object_unref(bus);
    o->devices = gs.gst_device_monitor_new();
    gs.gst_device_monitor_add_filter(o->devices, "Audio/Sink", NULL);
    bus = gs.gst_device_monitor_get_bus(o->devices);
    gs.gst_bus_set_sync_handler(bus, au_other, o, NULL);
    gs.gst_object_unref(bus);
    gs.gst_device_monitor_start(o->devices);
    return o;
}

bool au_output_start(au_output *o, char *why) {
    atomic_store(&o->given, 0);
    if (o->pipeline) {
        int state = 0;
        snprintf(why, AU_WHY, "this computer has nothing to play sound on");
        /* An error while it starts is told here, and not again. */
        atomic_store(&o->stopped, true);
        atomic_store(&o->fake, false);
        bool good = gs.gst_element_set_state(o->pipeline, GS_PLAYING) != GS_FAILURE && gs.gst_element_get_state(o->pipeline, &state, NULL, 10ull * GS_SECOND) != GS_FAILURE && state == GS_PLAYING && !atomic_load(&o->fake);
        if (!good || gs_failed(o->pipeline, why)) {
            gs_failed(o->pipeline, why);
            gs.gst_element_set_state(o->pipeline, GS_NULL);
            return false;
        }
    }
    atomic_store(&o->stopped, false);
    return true;
}

void au_output_stop(au_output *o) {
    atomic_store(&o->stopped, true);
    if (o->pipeline) gs.gst_element_set_state(o->pipeline, GS_NULL);
}

bool au_output_runs(au_output *o) { return !atomic_load(&o->stopped); }

void au_output_free(au_output *o) {
    if (!o) return;
    gs_end(o->pipeline, o->source);
    if (o->devices) {
        gs.gst_device_monitor_stop(o->devices);
        gs.gst_object_unref(o->devices);
    }
    free(o);
}

int64_t au_output_device(au_output *o, char *to, size_t room) {
    int64_t id = 0;
    to[0] = 0;
    gs_list *all = o->devices ? gs.gst_device_monitor_get_devices(o->devices) : NULL;
    for (gs_list *l = all; l; l = l->next) {
        int is = 0;
        void *about = gs.gst_device_get_properties(l->data);
        if (about) {
            gs.gst_structure_get_boolean(about, "is-default", &is);
            gs.gst_structure_free(about);
        }
        if (is) {
            char *name = gs.gst_device_get_display_name(l->data);
            snprintf(to, room, "%s", name ? name : "");
            gs.g_free(name);
            for (const char *c = to; *c; c++) id = (id * 31 + *c) % 1000000007;
        }
        gs.gst_object_unref(l->data);
    }
    gs.g_list_free(all);
    return id;
}

int64_t au_output_delay(au_output *o) {
    int64_t ns = 0;
    if (!o->pipeline || !gs.gst_element_query_position(o->pipeline, GS_TIME, &ns)) return 0;
    int64_t left = atomic_load(&o->given) - (int64_t)((double)ns * (double)o->rate / GS_SECOND);
    return left < 0 ? 0 : left > o->rate ? o->rate : left;
}

bool au_output_pull(au_output *o, float *to, int64_t frames, char *why) {
    (void)why;
    au_render(o->player, to, to + 1, 2, frames);
    return true;
}
