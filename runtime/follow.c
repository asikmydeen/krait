/* What changes in a folder, for `std::fs::watch`: FSEvents on macOS, inotify on Linux. The system tells a thread of its own
   or of this file, and that sends a text to the port `changes`: a letter for what happened, and the path. Nothing waits for
   the program. If the port is full, `lost` says so, and the program reads the folder again. */
#if defined(__APPLE__)
#include <TargetConditionals.h>
#endif
#if defined(__APPLE__) && TARGET_OS_OSX
#define SAANRU_FOLLOW_MAC 1
#include <dispatch/dispatch.h>
/* What is used of CoreServices. Its header has thousands of names, and a program can have the same ones. */
extern const void* CFStringCreateWithFileSystemRepresentation(const void* how, const char* path);
extern const void* CFArrayCreate(const void* how, const void** values, long count, const void* calls);
extern void CFRelease(const void* x);
extern const struct { long all[5]; } kCFTypeArrayCallBacks;
typedef struct { long version; void* info; const void *retain, *release, *describe; } saanru_follow_context;
typedef void (*saanru_follow_call)(const void* stream, void* info, size_t count, void* paths, const uint32_t* flags, const uint64_t* ids);
extern void* FSEventStreamCreate(const void* how, saanru_follow_call call, saanru_follow_context* context, const void* paths, uint64_t since, double latency, uint32_t flags);
extern void FSEventStreamSetDispatchQueue(void* stream, dispatch_queue_t queue);
extern unsigned char FSEventStreamStart(void* stream);
extern void FSEventStreamStop(void* stream), FSEventStreamInvalidate(void* stream), FSEventStreamRelease(void* stream);
#elif defined(__linux__)
#define SAANRU_FOLLOW_LINUX 1
#include <poll.h>
#include <pthread.h>
#include <sys/eventfd.h>
#include <sys/inotify.h>
#endif
#ifndef __wasi__
#include <limits.h>
#endif

typedef struct {
    saanru_port *changes, *lost, *why;
    char *given, *root;         /* the folder as the program names it, and without links */
    char* problem;              /* why it is not watched, or NULL */
    bool is_over;               /* nothing more is told */
#ifdef SAANRU_FOLLOW_MAC
    void* stream;
    dispatch_queue_t queue;
    dev_t device;
    ino_t number;
#elif defined(SAANRU_FOLLOW_LINUX)
    int fd, bell;               /* of inotify, and what ends the thread */
    int own;                    /* the number that inotify has for `root` */
    char** names;               /* the folder with each number, or NULL */
    size_t room;
    pthread_t thread;
    bool has_thread;
#endif
} saanru_follow;

static void* saanru_follow_memory(void* p) { if (!p) saanru_no_memory(); return p; }
static char* saanru_follow_joined(const char* a, const char* b) {
    size_t n = strlen(a), m = strlen(b);
    bool has_slash = n && a[n - 1] == '/';
    char* out = (char*)saanru_follow_memory(malloc(n + m + 2));
    memcpy(out, a, n);
    if (!has_slash) out[n++] = '/';
    memcpy(out + n, b, m + 1);
    return out;
}
static void saanru_follow_problem(saanru_follow* f, const char* what, int code) {
    char text[300];
    snprintf(text, sizeof text, "%s%s (os error %d)", what, strerror(code), code);
    f->problem = (char*)saanru_follow_memory(strdup(text));
}

/* `path` is `root`, or in it. The program gets it as it has named the folder. */
static void saanru_follow_tell(saanru_follow* f, char what, const char* path) {
    size_t n = strlen(f->root), g = strlen(f->given);
    const char* rest = "";
    if (strlen(path) > n && !strncmp(path, f->root, n)) rest = path + n;
    while (*rest == '/') rest++;
    char* text = (char*)saanru_follow_memory(malloc(g + strlen(rest) + 3));
    size_t at = 0;
    text[at++] = what;
    memcpy(text + at, f->given, g);
    at += g;
    if (*rest && f->given[g - 1] != '/') text[at++] = '/';
    memcpy(text + at, rest, strlen(rest));
    at += strlen(rest);
    if (!saanru_port_send_text(f->changes, text, (int64_t)at)) saanru_port_send_i64(f->lost, 1);
    free(text);
}
/* Nothing more comes, and this is why. */
static void saanru_follow_over(saanru_follow* f, const char* why) {
    if (f->is_over) return;
    f->is_over = true;
    saanru_port_send_text(f->why, why, -1);
    saanru_port_close(f->changes);
}

#if defined(SAANRU_FOLLOW_MAC) || defined(SAANRU_FOLLOW_LINUX)
#ifdef SAANRU_FOLLOW_LINUX
static int saanru_follow_add(saanru_follow* f, const char* path);
#endif
/* All folders from `path` on, one after the other, so that few files are open. With `tells` the program gets what is in them.
   False if the system watches no more folders. */
static bool saanru_follow_walk(saanru_follow* f, const char* path, bool tells) {
    size_t count = 1, room = 16;
    char** next = (char**)saanru_follow_memory(malloc(room * sizeof *next));
    next[0] = (char*)saanru_follow_memory(strdup(path));
    bool goes = true;
    while (count) {
        char* at = next[--count];
        DIR* d = NULL;
#ifdef SAANRU_FOLLOW_LINUX
        /* First this, and then what is there: so nothing that is made meanwhile is missed. It can come twice. */
        int number = goes ? saanru_follow_add(f, at) : -1;
        if (number == -2) goes = false;
        if (number >= 0) d = opendir(at);
#else
        d = opendir(at);
#endif
        for (struct dirent* e; d && (e = readdir(d));) {
            if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
            char* one = saanru_follow_joined(at, e->d_name);
            struct stat s;
            bool is_there = lstat(one, &s) == 0;
            if (is_there && tells) saanru_follow_tell(f, 'c', one);
            if (!is_there || !S_ISDIR(s.st_mode)) { free(one); continue; }
            if (count == room) next = (char**)saanru_follow_memory(realloc(next, (room *= 2) * sizeof *next));
            next[count++] = one;
        }
        if (d) closedir(d);
        free(at);
    }
    free(next);
    return goes;
}
static const char saanru_follow_gone[] = "the folder is gone";
#endif

#ifdef SAANRU_FOLLOW_MAC
enum { SAANRU_FSE_AGAIN = 0x1, SAANRU_FSE_ROOT = 0x20, SAANRU_FSE_MOUNT = 0xC0, SAANRU_FSE_CREATED = 0x100, SAANRU_FSE_REMOVED = 0x200, SAANRU_FSE_RENAMED = 0x800, SAANRU_FSE_MODIFIED = 0x1000,
    SAANRU_FSE_IS_FOLDER = 0x20000, SAANRU_FSE_CLONED = 0x400000 };
static void saanru_follow_event(const void* stream, void* info, size_t count, void* paths, const uint32_t* flags, const uint64_t* ids) {
    saanru_follow* f = (saanru_follow*)info;
    (void)stream, (void)ids;
    for (size_t i = 0; i < count && !f->is_over; i++) {
        char* path = ((char**)paths)[i];
        uint32_t is = flags[i];
        size_t n = strlen(path);
        while (n > 1 && path[n - 1] == '/') path[--n] = 0;
        struct stat s;
        if (is & SAANRU_FSE_ROOT) {
            if (lstat(f->root, &s) == 0 && s.st_dev == f->device && s.st_ino == f->number) continue;
            saanru_follow_tell(f, 'r', f->root);
            saanru_follow_over(f, saanru_follow_gone);
            return;
        }
        if (is & (SAANRU_FSE_AGAIN | SAANRU_FSE_MOUNT)) { saanru_follow_tell(f, 'a', path); continue; }
        /* Its own changes are those of its files. */
        if (!strcmp(path, f->root)) continue;
        /* What happened to a path in a short time comes at once, in no order. So what is there now decides. */
        if (!(is & (SAANRU_FSE_CREATED | SAANRU_FSE_REMOVED | SAANRU_FSE_RENAMED | SAANRU_FSE_MODIFIED | SAANRU_FSE_CLONED))) continue;
        if (lstat(path, &s) != 0) {
            saanru_follow_tell(f, 'r', path);
            continue;
        }
        bool is_new = is & (SAANRU_FSE_CREATED | SAANRU_FSE_REMOVED | SAANRU_FSE_RENAMED | SAANRU_FSE_CLONED);
        if (is_new) saanru_follow_tell(f, 'c', path);
        if (S_ISDIR(s.st_mode)) {
            /* The system says nothing of what came with it. */
            if (is & (SAANRU_FSE_RENAMED | SAANRU_FSE_CLONED)) saanru_follow_walk(f, path, true);
        } else if (is & SAANRU_FSE_MODIFIED) saanru_follow_tell(f, 'm', path);
    }
}
static void saanru_follow_nothing(void* x) { (void)x; }
static void saanru_follow_begin(saanru_follow* f) {
    struct stat s;
    if (stat(f->root, &s) != 0) { saanru_follow_problem(f, "", errno); return; }
    f->device = s.st_dev;
    f->number = s.st_ino;
    f->queue = dispatch_queue_create("saanru.follow", NULL);
    const void* path = CFStringCreateWithFileSystemRepresentation(NULL, f->root);
    const void* all = path ? CFArrayCreate(NULL, &path, 1, &kCFTypeArrayCallBacks) : NULL;
    saanru_follow_context context = { 0, f, NULL, NULL, NULL };
    /* From now on, 50 ms after a change and at once after a pause, each file, and also if the folder itself moves. */
    if (all) f->stream = FSEventStreamCreate(NULL, saanru_follow_event, &context, all, UINT64_MAX, 0.05, 0x2 | 0x4 | 0x10);
    if (all) CFRelease(all);
    if (path) CFRelease(path);
    if (f->stream) {
        FSEventStreamSetDispatchQueue(f->stream, f->queue);
        if (FSEventStreamStart(f->stream)) return;
    }
    f->problem = (char*)saanru_follow_memory(strdup("the system does not watch it"));
}
static void saanru_follow_finish(saanru_follow* f) {
    if (f->stream) {
        FSEventStreamStop(f->stream);
        FSEventStreamInvalidate(f->stream);
        /* One call can still be on its way. */
        dispatch_sync_f(f->queue, NULL, saanru_follow_nothing);
        FSEventStreamRelease(f->stream);
    }
    if (f->queue) dispatch_release(f->queue);
}

#elif defined(SAANRU_FOLLOW_LINUX)
/* Its number; -1 if it is not there or not for this user, and -2 if the system watches no more. */
static int saanru_follow_add(saanru_follow* f, const char* path) {
    int n = inotify_add_watch(f->fd, path, IN_CREATE | IN_DELETE | IN_MOVED_FROM | IN_MOVED_TO | IN_CLOSE_WRITE | IN_DELETE_SELF | IN_MOVE_SELF | IN_ONLYDIR | IN_DONT_FOLLOW | IN_EXCL_UNLINK);
    if (n < 0) return errno == ENOSPC || errno == ENOMEM ? -2 : -1;
    if ((size_t)n >= f->room) {
        size_t room = f->room ? f->room : 64;
        while (room <= (size_t)n) room *= 2;
        f->names = (char**)saanru_follow_memory(realloc(f->names, room * sizeof *f->names));
        memset(f->names + f->room, 0, (room - f->room) * sizeof *f->names);
        f->room = room;
    }
    free(f->names[n]);
    f->names[n] = (char*)saanru_follow_memory(strdup(path));
    return n;
}
/* The folder went elsewhere, with all that is in it. */
static void saanru_follow_forget(saanru_follow* f, const char* path) {
    size_t n = strlen(path);
    for (size_t i = 0; i < f->room; i++) {
        char* name = f->names[i];
        if (!name || strncmp(name, path, n) || (name[n] && name[n] != '/')) continue;
        inotify_rm_watch(f->fd, (int)i);
        free(name);
        f->names[i] = NULL;
    }
}
/* Watches all folders, as they are now. */
static bool saanru_follow_all(saanru_follow* f) {
    if (f->fd >= 0) close(f->fd);
    for (size_t i = 0; i < f->room; i++) { free(f->names[i]); f->names[i] = NULL; }
    f->fd = inotify_init1(IN_NONBLOCK | IN_CLOEXEC);
    if (f->fd < 0) return false;
    errno = 0;
    f->own = saanru_follow_add(f, f->root);
    if (f->own < 0) return false;
    if (saanru_follow_walk(f, f->root, false)) return true;
    errno = ENOSPC;
    return false;
}
static const char saanru_follow_full[] = "the system watches no more folders: ";
static void saanru_follow_stop(saanru_follow* f, int code) {
    char text[300];
    snprintf(text, sizeof text, "%s%s (os error %d)", code == ENOSPC || code == ENOMEM ? saanru_follow_full : "", strerror(code), code);
    saanru_follow_over(f, text);
}
/* False if the numbers of the events after this one are old. */
static bool saanru_follow_event(saanru_follow* f, const struct inotify_event* e) {
    if (e->mask & IN_Q_OVERFLOW) {
        /* A new folder can be among what is lost. First that, and then the program reads all. */
        if (saanru_follow_all(f)) saanru_follow_tell(f, 'a', f->root);
        else if (errno == ENOENT || errno == ENOTDIR) { saanru_follow_tell(f, 'r', f->root); saanru_follow_over(f, saanru_follow_gone); }
        else saanru_follow_stop(f, errno);
        return false;
    }
    char* folder = e->wd >= 0 && (size_t)e->wd < f->room ? f->names[e->wd] : NULL;
    if (!folder) return true;
    if (e->mask & (IN_DELETE_SELF | IN_MOVE_SELF | IN_UNMOUNT)) {
        if (e->wd != f->own) return true;
        saanru_follow_tell(f, 'r', f->root);
        saanru_follow_over(f, saanru_follow_gone);
        return true;
    }
    if (e->mask & IN_IGNORED) { free(folder); f->names[e->wd] = NULL; return true; }
    if (!e->len) return true;
    char* path = saanru_follow_joined(folder, e->name);
    bool is_folder = e->mask & IN_ISDIR;
    if (e->mask & (IN_CREATE | IN_MOVED_TO)) {
        saanru_follow_tell(f, 'c', path);
        if (is_folder && !saanru_follow_walk(f, path, true)) saanru_follow_stop(f, ENOSPC);
    } else if (e->mask & (IN_DELETE | IN_MOVED_FROM)) {
        saanru_follow_tell(f, 'r', path);
        if (is_folder) saanru_follow_forget(f, path);
    } else if (e->mask & IN_CLOSE_WRITE) saanru_follow_tell(f, 'm', path);
    free(path);
    return true;
}
static void* saanru_follow_thread(void* of) {
    saanru_follow* f = (saanru_follow*)of;
    static const size_t size = 1 << 16;
    char* events = (char*)saanru_follow_memory(malloc(size));
    while (!f->is_over) {
        struct pollfd on[2] = { { .fd = f->fd, .events = POLLIN }, { .fd = f->bell, .events = POLLIN } };
        if (poll(on, 2, -1) < 0 && errno != EINTR) { saanru_follow_stop(f, errno); break; }
        if (on[1].revents) break;
        ssize_t n = read(f->fd, events, size);
        for (ssize_t at = 0; at < n && !f->is_over;) {
            const struct inotify_event* e = (const struct inotify_event*)(events + at);
            at += (ssize_t)(sizeof *e + e->len);
            if (!saanru_follow_event(f, e)) break;
        }
    }
    free(events);
    return NULL;
}
static void saanru_follow_begin(saanru_follow* f) {
    if (!saanru_follow_all(f)) { saanru_follow_problem(f, errno == ENOSPC || errno == ENOMEM ? saanru_follow_full : "", errno); return; }
    f->bell = eventfd(0, EFD_CLOEXEC);
    if (f->bell < 0) { saanru_follow_problem(f, "", errno); return; }
    /* A signal is for the threads of the program. */
    sigset_t all, before;
    sigfillset(&all);
    pthread_sigmask(SIG_SETMASK, &all, &before);
    int code = pthread_create(&f->thread, NULL, saanru_follow_thread, f);
    pthread_sigmask(SIG_SETMASK, &before, NULL);
    if (code) saanru_follow_problem(f, "", code); else f->has_thread = true;
}
static void saanru_follow_finish(saanru_follow* f) {
    if (f->has_thread) {
        uint64_t one = 1;
        while (write(f->bell, &one, sizeof one) < 0 && errno == EINTR) {}
        pthread_join(f->thread, NULL);
    }
    if (f->bell >= 0) close(f->bell);
    if (f->fd >= 0) close(f->fd);
    for (size_t i = 0; i < f->room; i++) free(f->names[i]);
    free(f->names);
}
#endif

static void* saanru_follow_start(saanru_str path, saanru_port* changes, saanru_port* lost, saanru_port* why) {
    saanru_follow* f = (saanru_follow*)saanru_follow_memory(calloc(1, sizeof *f));
    f->changes = saanru_port_keep(changes);
    f->lost = saanru_port_keep(lost);
    f->why = saanru_port_keep(why);
    f->given = saanru_cstr(path);
#if defined(SAANRU_FOLLOW_MAC) || defined(SAANRU_FOLLOW_LINUX)
#ifdef SAANRU_FOLLOW_LINUX
    f->fd = f->bell = -1;
#endif
    struct stat s;
    if (path.len && memchr(path.ptr, 0, (size_t)path.len)) f->problem = (char*)saanru_follow_memory(strdup("the name has a zero byte in it"));
    else if (!(f->root = realpath(f->given, NULL)) || stat(f->root, &s) != 0) saanru_follow_problem(f, "", errno);
    else if (!S_ISDIR(s.st_mode)) saanru_follow_problem(f, "", ENOTDIR);
    else {
#ifdef SAANRU_FOLLOW_MAC
        /* As the system writes it, which matters where `a` and `A` are the same. */
        char name[PATH_MAX];
        int fd = open(f->root, O_RDONLY | O_CLOEXEC);
        if (fd >= 0 && fcntl(fd, F_GETPATH, name) == 0) { free(f->root); f->root = (char*)saanru_follow_memory(strdup(name)); }
        if (fd >= 0) close(fd);
#endif
        saanru_follow_begin(f);
    }
#else
    f->problem = (char*)saanru_follow_memory(strdup("this system does not tell what changes"));
#endif
    return f;
}
static saanru_string saanru_follow_why(void* of) {
    const char* why = ((saanru_follow*)of)->problem;
    return why ? saanru_string_from(why, (int64_t)strlen(why)) : saanru_string_new();
}
/* Before a program waits, perhaps for ever: what it has printed is to be seen. */
static void saanru_follow_rest(void) { fflush(stdout); }
static void saanru_follow_end(void* of) {
    saanru_follow* f = (saanru_follow*)of;
#if defined(SAANRU_FOLLOW_MAC) || defined(SAANRU_FOLLOW_LINUX)
    saanru_follow_finish(f);
#endif
    saanru_follow_over(f, "nobody has the watcher any more");
    saanru_port_drop(f->changes);
    saanru_port_drop(f->lost);
    saanru_port_drop(f->why);
    saanru_free(f->given);
    free(f->root);
    free(f->problem);
    free(f);
}
