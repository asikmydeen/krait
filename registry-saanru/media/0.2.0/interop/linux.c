/* A player for the desktops of Linux: MPRIS 2.2 on the session bus, for `playerctl`, the media keys and the panels of
   GNOME, KDE and others. https://specifications.freedesktop.org/mpris-spec/2.2/

   The bus is spoken with libdbus, which is opened when the program runs: one that has no bus or no such library goes on
   without. One thread answers, also while the program computes. The program changes what is under `lock` and rings. */
#define _GNU_SOURCE
#include <ctype.h>
#include <dlfcn.h>
#include <errno.h>
#include <fcntl.h>
#include <poll.h>
#include <pthread.h>
#include <signal.h>
#include <stdarg.h>
#include <sys/eventfd.h>
#include <time.h>
#include <unistd.h>
#include "media.h"

/* ---- libdbus, without its headers. The two structs are larger than theirs. */
typedef struct { const char *name, *message; void *more[8]; } bus_error;
typedef union { void *align; char room[192]; } bus_iter;
#define DBUS(X) \
    X(void, dbus_error_init, (bus_error *e)) \
    X(void, dbus_error_free, (bus_error *e)) \
    X(void *, dbus_connection_open_private, (const char *address, bus_error *e)) \
    X(uint32_t, dbus_bus_register, (void *c, bus_error *e)) \
    X(int, dbus_bus_request_name, (void *c, const char *name, unsigned flags, bus_error *e)) \
    X(void, dbus_connection_set_exit_on_disconnect, (void *c, uint32_t on)) \
    X(void, dbus_connection_set_change_sigpipe, (uint32_t on)) \
    X(uint32_t, dbus_connection_add_filter, (void *c, int (*f)(void *c, void *message, void *of), void *of, void (*gone)(void *))) \
    X(uint32_t, dbus_connection_get_unix_fd, (void *c, int *fd)) \
    X(uint32_t, dbus_connection_read_write, (void *c, int ms)) \
    X(int, dbus_connection_dispatch, (void *c)) \
    X(uint32_t, dbus_connection_has_messages_to_send, (void *c)) \
    X(uint32_t, dbus_connection_send, (void *c, void *message, uint32_t *serial)) \
    X(void, dbus_connection_close, (void *c)) \
    X(void, dbus_connection_unref, (void *c)) \
    X(void *, dbus_message_new_signal, (const char *path, const char *interface, const char *name)) \
    X(void *, dbus_message_new_method_return, (void *call)) \
    X(void *, dbus_message_new_error, (void *call, const char *name, const char *text)) \
    X(void, dbus_message_unref, (void *m)) \
    X(int, dbus_message_get_type, (void *m)) \
    X(uint32_t, dbus_message_get_no_reply, (void *m)) \
    X(const char *, dbus_message_get_path, (void *m)) \
    X(const char *, dbus_message_get_interface, (void *m)) \
    X(const char *, dbus_message_get_member, (void *m)) \
    X(uint32_t, dbus_message_get_args, (void *m, bus_error *e, int first, ...)) \
    X(void, dbus_message_iter_init_append, (void *m, bus_iter *i)) \
    X(uint32_t, dbus_message_iter_append_basic, (bus_iter *i, int type, const void *value)) \
    X(uint32_t, dbus_message_iter_open_container, (bus_iter *i, int type, const char *inside, bus_iter *in)) \
    X(uint32_t, dbus_message_iter_close_container, (bus_iter *i, bus_iter *in))
#define FIELD(type, name, args) type (*name) args;
static struct { DBUS(FIELD) } d;

static bool load(char *why, size_t room) {
    static bool is_there;
    if (is_there) return true;
    void *lib = dlopen("libdbus-1.so.3", RTLD_NOW | RTLD_LOCAL);
    if (!lib) {
        snprintf(why, room, "there is no `libdbus-1.so.3`, which speaks to the desktop; on Debian and Ubuntu it is in the package `libdbus-1-3`");
        return false;
    }
#define LOAD(type, name, args) \
    if (!(*(void **)&d.name = dlsym(lib, #name))) { snprintf(why, room, "`libdbus-1.so.3` has no `" #name "`"); dlclose(lib); return false; }
    DBUS(LOAD)
    /* It would tell the whole program to ignore SIGPIPE. */
    d.dbus_connection_set_change_sigpipe(0);
    return is_there = true;
}

/* ---- The player. */
#define PATH "/org/mpris/MediaPlayer2"
#define ROOT "org.mpris.MediaPlayer2"
#define PLAYER ROOT ".Player"
#define PROPERTIES "org.freedesktop.DBus.Properties"
#define NO_TRACK PATH "/TrackList/NoTrack"
/* A jump that others hear of: more than the clocks of a player and of this file are apart. */
#define JUMP 0.2

enum { NEW_STATUS = 1, NEW_RATE = 2, NEW_TRACK = 4, NEW_KEYS = 8 };

struct media {
    saanru_port *port;
    char *id, *name;
    void *bus;
    pthread_t thread;
    int bell;
    /* All below is under it. */
    pthread_mutex_t lock;
    bool is_done, taken[KEY_COUNT];
    bool has_track, is_playing;
    char *title, *artist, *album;
    int64_t track;                  /* its number */
    double length, position, rate, since;
    char *cover, *old_cover;        /* files */
    unsigned news;
    bool has_jumped;
};

static double seconds_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (double)t.tv_sec + (double)t.tv_nsec / 1e9;
}
static double position_of(const media *m) {
    double p = m->position + (m->is_playing ? (seconds_now() - m->since) * m->rate : 0);
    return m->length > 0 && p > m->length ? m->length : p;
}
static int64_t micros(double seconds) { return llround(seconds * 1e6); }
static void ring(media *m) {
    uint64_t one = 1;
    while (write(m->bell, &one, sizeof one) < 0 && errno == EINTR) {}
}
static char *copy(const char *s) {
    char *c = strdup(s);
    if (!c) abort();
    return c;
}

/* ---- Values. A property is a variant, and so is each value of a dictionary. */
static void put(bus_iter *to, int type, const void *value) {
    char signature[2] = { (char)type, 0 };
    bus_iter in;
    d.dbus_message_iter_open_container(to, 'v', signature, &in);
    d.dbus_message_iter_append_basic(&in, type, value);
    d.dbus_message_iter_close_container(to, &in);
}
static void put_text(bus_iter *to, const char *s) { put(to, 's', &s); }
static void put_bool(bus_iter *to, bool on) { uint32_t b = on; put(to, 'b', &b); }
static void put_double(bus_iter *to, double x) { put(to, 'd', &x); }
static void put_texts(bus_iter *to, const char *one) {
    bus_iter in, list;
    d.dbus_message_iter_open_container(to, 'v', "as", &in);
    d.dbus_message_iter_open_container(&in, 'a', "s", &list);
    if (one) d.dbus_message_iter_append_basic(&list, 's', &one);
    d.dbus_message_iter_close_container(&in, &list);
    d.dbus_message_iter_close_container(to, &in);
}
/* `{ name: ` of a dictionary. The value goes into `e`. */
static void entry(bus_iter *dict, bus_iter *e, const char *name) {
    d.dbus_message_iter_open_container(dict, 'e', NULL, e);
    d.dbus_message_iter_append_basic(e, 's', &name);
}

static void put_track(const media *m, bus_iter *to) {
    bus_iter in, dict, e;
    char path[64];
    const char *id = NO_TRACK;
    d.dbus_message_iter_open_container(to, 'v', "a{sv}", &in);
    d.dbus_message_iter_open_container(&in, 'a', "{sv}", &dict);
#define ENTRY(name, value) (entry(&dict, &e, name), value, (void)d.dbus_message_iter_close_container(&dict, &e))
    if (m->has_track) {
        snprintf(path, sizeof path, "/org/saanru/media/track/%lld", (long long)m->track);
        id = path;
    }
    ENTRY("mpris:trackid", put(&e, 'o', &id));
    if (m->has_track) {
        int64_t length = micros(m->length);
        ENTRY("xesam:title", put_text(&e, m->title));
        if (*m->artist) ENTRY("xesam:artist", put_texts(&e, m->artist));
        if (*m->album) ENTRY("xesam:album", put_text(&e, m->album));
        if (length) ENTRY("mpris:length", put(&e, 'x', &length));
        if (m->cover) {
            /* The path as a URI. */
            char *uri = malloc(strlen(m->cover) * 3 + 8), *end = uri;
            if (!uri) abort();
            end += sprintf(end, "file://");
            for (const unsigned char *s = (const unsigned char *)m->cover; *s; s++) {
                if (*s < 0x80 && (strchr("/-_.~", *s) || isalnum(*s))) *end++ = (char)*s;
                else end += sprintf(end, "%%%02X", *s);
            }
            *end = 0;
            ENTRY("mpris:artUrl", put_text(&e, uri));
            free(uri);
        }
    }
#undef ENTRY
    d.dbus_message_iter_close_container(&in, &dict);
    d.dbus_message_iter_close_container(to, &in);
}

/* What a call becomes for a program that takes only some keys, or -1. */
static int key_for(const media *m, int key) {
    if (key == KEY_STOP && !m->taken[KEY_STOP]) key = KEY_PAUSE;
    if (key == KEY_TOGGLE && !m->taken[KEY_TOGGLE]) key = m->is_playing ? KEY_PAUSE : KEY_PLAY;
    if (m->taken[key]) return key;
    return m->taken[KEY_TOGGLE] && ((key == KEY_PLAY && !m->is_playing) || (key == KEY_PAUSE && m->is_playing)) ? KEY_TOGGLE : -1;
}

static const char *const root_names[] = { "CanQuit", "CanRaise", "HasTrackList", "Identity", "DesktopEntry", "SupportedUriSchemes", "SupportedMimeTypes", NULL };
static const char *const player_names[] = { "PlaybackStatus", "Rate", "MinimumRate", "MaximumRate", "Metadata", "Volume", "Position", "CanGoNext", "CanGoPrevious", "CanPlay", "CanPause",
    "CanSeek", "CanControl", NULL };

static const char *const *names_of(const char *interface) {
    return !strcmp(interface, ROOT) ? root_names : !strcmp(interface, PLAYER) ? player_names : NULL;
}
static bool has(const char *const *names, const char *name) {
    for (; names && *names; names++) if (!strcmp(*names, name)) return true;
    return false;
}
/* The value of a property that is there. With the lock. */
static void put_property(const media *m, const char *name, bus_iter *to) {
#define IS(what) !strcmp(name, what)
    if (IS("Identity")) put_text(to, m->name);
    else if (IS("DesktopEntry")) put_text(to, m->id);
    else if (IS("SupportedUriSchemes") || IS("SupportedMimeTypes")) put_texts(to, NULL);
    else if (IS("PlaybackStatus")) put_text(to, !m->has_track ? "Stopped" : m->is_playing ? "Playing" : "Paused");
    else if (IS("Rate")) put_double(to, m->rate);
    else if (IS("MinimumRate")) put_double(to, fmin(m->rate, 1));
    else if (IS("MaximumRate")) put_double(to, fmax(m->rate, 1));
    else if (IS("Metadata")) put_track(m, to);
    else if (IS("Volume")) put_double(to, 1);
    else if (IS("Position")) { int64_t p = micros(position_of(m)); put(to, 'x', &p); }
    else put_bool(to, IS("CanControl") || (IS("CanGoNext") && m->taken[KEY_NEXT]) || (IS("CanGoPrevious") && m->taken[KEY_PREVIOUS])
        || (IS("CanPlay") && (m->taken[KEY_PLAY] || m->taken[KEY_TOGGLE])) || (IS("CanPause") && (m->taken[KEY_PAUSE] || m->taken[KEY_TOGGLE]))
        || (IS("CanSeek") && m->taken[KEY_SEEK] && m->has_track));
#undef IS
}

/* ---- What others ask. */
static const char about[] =
    "<!DOCTYPE node PUBLIC \"-//freedesktop//DTD D-BUS Object Introspection 1.0//EN\" \"http://www.freedesktop.org/standards/dbus/1.0/introspect.dtd\">\n<node>"
    "<interface name='org.freedesktop.DBus.Introspectable'><method name='Introspect'><arg name='xml' type='s' direction='out'/></method></interface>"
    "<interface name='" PROPERTIES "'>"
    "<method name='Get'><arg name='interface' type='s' direction='in'/><arg name='name' type='s' direction='in'/><arg name='value' type='v' direction='out'/></method>"
    "<method name='GetAll'><arg name='interface' type='s' direction='in'/><arg name='all' type='a{sv}' direction='out'/></method>"
    "<method name='Set'><arg name='interface' type='s' direction='in'/><arg name='name' type='s' direction='in'/><arg name='value' type='v' direction='in'/></method>"
    "<signal name='PropertiesChanged'><arg name='interface' type='s'/><arg name='changed' type='a{sv}'/><arg name='gone' type='as'/></signal></interface>"
#define P(name, type) "<property name='" name "' type='" type "' access='read'/>"
#define QUIET(name, type) "<property name='" name "' type='" type "' access='read'><annotation name='org.freedesktop.DBus.Property.EmitsChangedSignal' value='false'/></property>"
#define M(name) "<method name='" name "'/>"
    "<interface name='" ROOT "'>" M("Raise") M("Quit") P("CanQuit", "b") P("CanRaise", "b") P("HasTrackList", "b") P("Identity", "s") P("DesktopEntry", "s")
    P("SupportedUriSchemes", "as") P("SupportedMimeTypes", "as") "</interface>"
    "<interface name='" PLAYER "'>" M("Next") M("Previous") M("Pause") M("PlayPause") M("Stop") M("Play")
    "<method name='Seek'><arg name='offset' type='x' direction='in'/></method>"
    "<method name='SetPosition'><arg name='track' type='o' direction='in'/><arg name='position' type='x' direction='in'/></method>"
    "<method name='OpenUri'><arg name='uri' type='s' direction='in'/></method><signal name='Seeked'><arg name='position' type='x'/></signal>"
    P("PlaybackStatus", "s") P("Rate", "d") P("MinimumRate", "d") P("MaximumRate", "d") P("Metadata", "a{sv}") P("Volume", "d") QUIET("Position", "x")
    P("CanGoNext", "b") P("CanGoPrevious", "b") P("CanPlay", "b") P("CanPause", "b") P("CanSeek", "b") QUIET("CanControl", "b") "</interface></node>\n";
#undef M
#undef QUIET
#undef P

static int answer(void *bus, void *reply, bool is_wanted) {
    if (!reply) abort();
    if (is_wanted) d.dbus_connection_send(bus, reply, NULL);
    d.dbus_message_unref(reply);
    return 0;                       /* handled */
}

/* A method of the player. With the lock. False if there is none of this name. */
static bool command(media *m, const char *name, void *call, bus_error *e) {
    static const struct { const char *name; int key; } keys[] = {
        { "Play", KEY_PLAY }, { "Pause", KEY_PAUSE }, { "PlayPause", KEY_TOGGLE }, { "Stop", KEY_STOP }, { "Next", KEY_NEXT }, { "Previous", KEY_PREVIOUS },
    };
    for (size_t i = 0; i < sizeof keys / sizeof *keys; i++) {
        if (strcmp(name, keys[i].name)) continue;
        int key = key_for(m, keys[i].key);
        if (key >= 0) media_command(m->port, key);
        return true;
    }
    bool can_seek = m->taken[KEY_SEEK] && m->has_track;
    int64_t x = 0;
    if (!strcmp(name, "Seek")) {
        if (!d.dbus_message_get_args(call, e, 'x', &x, 0) || !can_seek) return true;
        double to = position_of(m) + (double)x / 1e6;
        /* Beyond the end is the next track, says the specification. */
        if (m->length <= 0 || to <= m->length) media_seek(m->port, to);
        else if (m->taken[KEY_NEXT]) media_command(m->port, KEY_NEXT);
        return true;
    }
    if (!strcmp(name, "SetPosition")) {
        const char *track = NULL;
        long long number = -1;
        if (!d.dbus_message_get_args(call, e, 'o', &track, 'x', &x, 0) || !can_seek) return true;
        /* It may be about the track before this one. */
        if (sscanf(track, "/org/saanru/media/track/%lld", &number) != 1 || number != m->track) return true;
        if (x >= 0 && (m->length <= 0 || x <= micros(m->length))) media_seek(m->port, (double)x / 1e6);
        return true;
    }
    return !strcmp(name, "OpenUri");
}

static int asked(void *bus, void *call, void *of) {
    media *m = of;
    const char *path = d.dbus_message_get_path(call), *interface = d.dbus_message_get_interface(call), *name = d.dbus_message_get_member(call);
    if (d.dbus_message_get_type(call) != 1 || !path || !name) return 1;         /* no call */
    if (!interface) interface = "";
    bool is_wanted = !d.dbus_message_get_no_reply(call);
    if (!strcmp(interface, "org.freedesktop.DBus.Introspectable") && !strcmp(name, "Introspect")) {
        const char *xml = !strcmp(path, PATH) ? about : !strcmp(path, "/") ? "<node><node name='org'/></node>" : !strcmp(path, "/org") ? "<node><node name='mpris'/></node>"
            : !strcmp(path, "/org/mpris") ? "<node><node name='MediaPlayer2'/></node>" : NULL;
        if (!xml) return 1;
        void *reply = d.dbus_message_new_method_return(call);
        bus_iter to;
        d.dbus_message_iter_init_append(reply, &to);
        d.dbus_message_iter_append_basic(&to, 's', &xml);
        return answer(bus, reply, is_wanted);
    }
    if (strcmp(path, PATH)) return 1;

    bus_error e;
    d.dbus_error_init(&e);
    void *reply = NULL;
    pthread_mutex_lock(&m->lock);
    if (!strcmp(interface, PROPERTIES)) {
        const char *of_what = NULL, *what = NULL;
        bus_iter to, dict, one;
        if (!strcmp(name, "GetAll")) {
            if (d.dbus_message_get_args(call, &e, 's', &of_what, 0)) {
                reply = d.dbus_message_new_method_return(call);
                d.dbus_message_iter_init_append(reply, &to);
                d.dbus_message_iter_open_container(&to, 'a', "{sv}", &dict);
                for (const char *const *n = names_of(of_what); n && *n; n++) {
                    entry(&dict, &one, *n);
                    put_property(m, *n, &one);
                    d.dbus_message_iter_close_container(&dict, &one);
                }
                d.dbus_message_iter_close_container(&to, &dict);
            }
        } else if (!strcmp(name, "Get")) {
            if (d.dbus_message_get_args(call, &e, 's', &of_what, 's', &what, 0)) {
                if (has(names_of(of_what), what)) {
                    reply = d.dbus_message_new_method_return(call);
                    d.dbus_message_iter_init_append(reply, &to);
                    put_property(m, what, &to);
                } else reply = d.dbus_message_new_error(call, "org.freedesktop.DBus.Error.UnknownProperty", "there is no such property");
            }
        } else if (!strcmp(name, "Set")) {
            reply = d.dbus_message_new_error(call, "org.freedesktop.DBus.Error.PropertyReadOnly", "this player has nothing to set");
        }
    } else if ((!strcmp(interface, ROOT) && (!strcmp(name, "Raise") || !strcmp(name, "Quit")))
        || ((!strcmp(interface, PLAYER) || !*interface) && command(m, name, call, &e))) {
        if (!e.name) reply = d.dbus_message_new_method_return(call);
    }
    pthread_mutex_unlock(&m->lock);
    if (e.name) reply = d.dbus_message_new_error(call, e.name, e.message);
    d.dbus_error_free(&e);
    return reply ? answer(bus, reply, is_wanted) : 1;
}

/* ---- What others hear. */
static void tell(media *m) {
    static const struct { unsigned news; const char *names[7]; } parts[] = {
        { NEW_STATUS, { "PlaybackStatus" } }, { NEW_RATE, { "Rate", "MinimumRate", "MaximumRate" } }, { NEW_TRACK, { "Metadata" } },
        { NEW_KEYS, { "CanGoNext", "CanGoPrevious", "CanPlay", "CanPause", "CanSeek" } },
    };
    void *changed = NULL, *seeked = NULL;
    pthread_mutex_lock(&m->lock);
    bus_iter to, dict, one;
    if (m->news) {
        const char *interface = PLAYER;
        changed = d.dbus_message_new_signal(PATH, PROPERTIES, "PropertiesChanged");
        if (!changed) abort();
        d.dbus_message_iter_init_append(changed, &to);
        d.dbus_message_iter_append_basic(&to, 's', &interface);
        d.dbus_message_iter_open_container(&to, 'a', "{sv}", &dict);
        for (size_t i = 0; i < sizeof parts / sizeof *parts; i++) {
            for (const char *const *n = parts[i].names; (m->news & parts[i].news) && *n; n++) {
                entry(&dict, &one, *n);
                put_property(m, *n, &one);
                d.dbus_message_iter_close_container(&dict, &one);
            }
        }
        d.dbus_message_iter_close_container(&to, &dict);
        d.dbus_message_iter_open_container(&to, 'a', "s", &dict);
        d.dbus_message_iter_close_container(&to, &dict);
    }
    if (m->has_jumped && m->has_track) {
        int64_t p = micros(position_of(m));
        seeked = d.dbus_message_new_signal(PATH, PLAYER, "Seeked");
        if (!seeked) abort();
        d.dbus_message_iter_init_append(seeked, &to);
        d.dbus_message_iter_append_basic(&to, 'x', &p);
    }
    char *old = m->old_cover;
    m->old_cover = NULL;
    m->news = 0;
    m->has_jumped = false;
    pthread_mutex_unlock(&m->lock);
    if (changed) answer(m->bus, changed, true);
    if (seeked) answer(m->bus, seeked, true);
    if (old) { unlink(old); free(old); }
}

static void *serve(void *of) {
    media *m = of;
    for (;;) {
        pthread_mutex_lock(&m->lock);
        bool is_done = m->is_done;
        pthread_mutex_unlock(&m->lock);
        if (is_done) break;
        tell(m);
        /* It sends what is waiting and reads what is there. Without a bus any more it only waits for the end. */
        bool is_there = d.dbus_connection_read_write(m->bus, 0);
        while (is_there && d.dbus_connection_dispatch(m->bus) == 0) {}
        int fd = -1;
        if (!is_there || !d.dbus_connection_get_unix_fd(m->bus, &fd)) fd = -1;
        struct pollfd f[2] = { { .fd = m->bell, .events = POLLIN }, { .fd = fd, .events = POLLIN } };
        if (fd >= 0 && d.dbus_connection_has_messages_to_send(m->bus)) f[1].events |= POLLOUT;
        poll(f, 2, -1);
        uint64_t rung;
        if (f[0].revents && read(m->bell, &rung, sizeof rung) < 0 && errno != EINTR) break;
    }
    /* The bus gives the name back when the connection ends. */
    d.dbus_connection_close(m->bus);
    return NULL;
}

/* ---- What the program says. */
static bool is_open;

static void let_go(media *m) {
    if (m->bus) d.dbus_connection_unref(m->bus);
    if (m->bell >= 0) close(m->bell);
    if (m->cover) unlink(m->cover);
    if (m->old_cover) unlink(m->old_cover);
    if (m->port) saanru_port_drop(m->port);
    pthread_mutex_destroy(&m->lock);
    free(m->id); free(m->name); free(m->title); free(m->artist); free(m->album); free(m->cover); free(m->old_cover);
    free(m);
    is_open = false;
}

/* The connection with its name, or false and the reason. */
static bool join_bus(media *m, char *why, size_t room) {
    const char *set = getenv("DBUS_SESSION_BUS_ADDRESS"), *home = getenv("XDG_RUNTIME_DIR");
    char address[512] = "", name[300];
    if (set && *set) snprintf(address, sizeof address, "%s", set);
    else if (home && *home) {
        snprintf(address, sizeof address, "unix:path=%s/bus", home);
        if (access(address + 10, F_OK)) *address = 0;
    }
    if (!*address) { snprintf(why, room, "there is no session bus, which a desktop has: `DBUS_SESSION_BUS_ADDRESS` is not set"); return false; }
    bus_error e;
    d.dbus_error_init(&e);
    m->bus = d.dbus_connection_open_private(address, &e);
    if (m->bus) d.dbus_connection_set_exit_on_disconnect(m->bus, 0);
    bool is_there = m->bus && d.dbus_bus_register(m->bus, &e);
    if (is_there) {
        /* Another program of this name is told apart by its number, as the specification says. */
        d.dbus_connection_set_exit_on_disconnect(m->bus, 0);
        snprintf(name, sizeof name, ROOT ".%s", m->id);
        int got = d.dbus_bus_request_name(m->bus, name, 4, &e);
        if (got > 0 && got != 1) {
            snprintf(name, sizeof name, ROOT ".%s.instance%ld", m->id, (long)getpid());
            got = d.dbus_bus_request_name(m->bus, name, 4, &e);
        }
        is_there = got == 1;
    }
    if (!is_there) {
        snprintf(why, room, "cannot join the session bus: %s", e.message ? e.message : "it gives no name");
        if (m->bus) d.dbus_connection_close(m->bus);
    }
    d.dbus_error_free(&e);
    return is_there;
}

media *krmedia_open(const char *id, const char *name, saanru_port *to, char *why, int64_t room) {
    if (is_open) { snprintf(why, (size_t)room, "there is a session already; drop it before you open another one"); return NULL; }
    if (!load(why, (size_t)room)) return NULL;
    media *m = calloc(1, sizeof *m);
    if (!m) abort();
    is_open = true;
    pthread_mutex_init(&m->lock, NULL);
    m->port = saanru_port_keep(to);
    m->id = copy(id);
    m->name = media_text(name);
    m->title = copy("");
    m->artist = copy("");
    m->album = copy("");
    m->rate = 1;
    m->bell = eventfd(0, EFD_CLOEXEC);
    if (m->bell < 0) { snprintf(why, (size_t)room, "cannot open another file: %s", strerror(errno)); let_go(m); return NULL; }
    if (!join_bus(m, why, (size_t)room)) { let_go(m); return NULL; }
    /* Signals are for the threads of the program. */
    sigset_t all, before;
    sigfillset(&all);
    pthread_sigmask(SIG_SETMASK, &all, &before);
    int failed = !d.dbus_connection_add_filter(m->bus, asked, m, NULL) ? ENOMEM : pthread_create(&m->thread, NULL, serve, m);
    pthread_sigmask(SIG_SETMASK, &before, NULL);
    if (failed) {
        snprintf(why, (size_t)room, "cannot start a thread: %s", strerror(failed));
        d.dbus_connection_close(m->bus);
        let_go(m);
        return NULL;
    }
    return m;
}

void krmedia_close(media *m) {
    if (!m) return;
    pthread_mutex_lock(&m->lock);
    m->is_done = true;
    pthread_mutex_unlock(&m->lock);
    ring(m);
    pthread_join(m->thread, NULL);
    let_go(m);
}

void krmedia_take(media *m, int32_t key, bool on) {
    if (!m || key < 0 || key >= KEY_COUNT) return;
    pthread_mutex_lock(&m->lock);
    bool is_new = m->taken[key] != on;
    m->taken[key] = on;
    if (is_new) m->news |= NEW_KEYS;
    pthread_mutex_unlock(&m->lock);
    if (is_new) ring(m);
}

/* Others read a cover from a file. This one is for the user alone, and goes with the track. */
static char *write_cover(const void *data, size_t size) {
    const char *home = getenv("XDG_RUNTIME_DIR");
    char *path = NULL;
    if (!home || *home != '/') home = "/tmp";
    if (asprintf(&path, "%s/saanru-cover-XXXXXX.%s", home, *(const unsigned char *)data == 0xFF ? "jpg" : "png") < 0) abort();
    int file = mkostemps(path, 4, O_CLOEXEC);
    if (file < 0) { free(path); return NULL; }
    size_t done = 0;
    while (done < size) {
        ssize_t n = write(file, (const char *)data + done, size - done);
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) break;
        done += (size_t)n;
    }
    if (close(file) || done < size) { unlink(path); free(path); return NULL; }
    return path;
}

/* The file that is no longer shown goes after others have heard of the new one. With the lock. */
static void change_cover(media *m, char *path) {
    if (m->old_cover) { unlink(m->old_cover); free(m->old_cover); }
    m->old_cover = m->cover;
    m->cover = path;
}

bool krmedia_show(media *m, const char *title, const char *artist, const char *album, double length, const void *cover, int64_t size) {
    if (!m) return true;
    char *texts[] = { media_text(title), media_text(artist), media_text(album) };
    char *path = size > 0 ? write_cover(cover, (size_t)size) : NULL;
    pthread_mutex_lock(&m->lock);
    free(m->title); free(m->artist); free(m->album);
    m->title = texts[0];
    m->artist = texts[1];
    m->album = texts[2];
    change_cover(m, path);
    m->length = media_seconds(length);
    m->position = 0;
    m->since = seconds_now();
    m->track++;
    m->news |= NEW_TRACK | (m->has_track ? 0 : NEW_STATUS | NEW_KEYS);
    m->has_track = true;
    m->has_jumped = false;
    pthread_mutex_unlock(&m->lock);
    ring(m);
    return size <= 0 || path;
}

void krmedia_play(media *m, double position, double rate) {
    if (!m) return;
    pthread_mutex_lock(&m->lock);
    bool counts = m->has_track;
    if (counts) {
        double before = position_of(m), now = media_seconds(position);
        if (m->is_playing != (rate > 0)) m->news |= NEW_STATUS;
        if (rate > 0 && rate != m->rate) m->news |= NEW_RATE;
        if (fabs(now - before) > JUMP) m->has_jumped = true;
        m->is_playing = rate > 0;
        if (rate > 0) m->rate = rate;
        m->position = now;
        m->since = seconds_now();
    }
    pthread_mutex_unlock(&m->lock);
    if (counts) ring(m);
}

bool krmedia_turn(media *m) { (void)m; return false; }

void krmedia_clear(media *m) {
    if (!m) return;
    pthread_mutex_lock(&m->lock);
    bool counts = m->has_track;
    if (counts) m->news |= NEW_TRACK | NEW_STATUS | NEW_KEYS;
    m->has_track = m->is_playing = m->has_jumped = false;
    m->position = m->length = 0;
    change_cover(m, NULL);
    pthread_mutex_unlock(&m->lock);
    if (counts) ring(m);
}
