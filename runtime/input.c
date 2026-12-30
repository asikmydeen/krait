/* What a program reads piece by piece: a file, what comes in on stdin, or a text. `std::io` is
   made of this, and `read_line` and `stdin_read_all` are too: all who read stdin share one
   input, so nobody misses what another one has read ahead.

   One buffer is between the system and the program. What does not fit, such as a long line, is
   put together in the text that the program gets, so the buffer never grows. While an input
   waits for more, other tasks go on. `src/interp/input.rs` does all of this as well. */
#include <poll.h>
#if defined(KRAIT_ATOMIC_RC) || defined(KRAIT_LIBRARY)
#include <pthread.h>
#define KRAIT_INPUT_SHARED 1        /* several threads may read stdin */
static pthread_mutex_t krait_stdin_lock = PTHREAD_MUTEX_INITIALIZER;
#endif

/* The first bytes of the buffer are for a character that does not go to the program yet. */
enum { KRAIT_INPUT_ROOM = 65536, KRAIT_INPUT_BACK = 4 };

#ifdef KRAIT_TASKS
typedef struct {
    krait_watch watch;
    bool busy;                      /* a task is in the middle of reading, */
    krait_line turns;               /* and these want to be next */
} krait_input_tasks;
#endif

typedef struct {
    int64_t owners;
    const char* name;
    int fd;                         /* below 0 when nothing more comes */
    bool slow;                      /* no file on a disk: it may have to wait for more */
    int why;                        /* what went wrong, as in `errno` */
    char* bytes;                    /* those from `at` to `len` were read and not given yet */
    int64_t at, len;
#ifdef KRAIT_TASKS
    krait_input_tasks tasks;
#endif
} krait_input;
static krait_input krait_stdin = { .owners = 1, .name = "stdin", .slow = true };

/* How the last call went: 1 for a text, 0 for the end, -1 for an error. Read right after it. */
static KRAIT_PER_THREAD int krait_input_went;
static int64_t krait_input_gave(void) { return krait_input_went; }

#ifdef KRAIT_TASKS
/* Each thread has tasks of its own. */
static KRAIT_PER_THREAD krait_input_tasks krait_stdin_tasks;
static krait_input_tasks* krait_input_of(krait_input* in) { return in == &krait_stdin ? &krait_stdin_tasks : &in->tasks; }
#endif

/* Nothing more comes, after an error `why`. What is in the buffer stays. */
static void krait_input_over(krait_input* in, int why) {
    in->why = why;
#ifdef KRAIT_TASKS
    krait_watch_close(&krait_input_of(in)->watch);
#endif
    if (in != &krait_stdin && in->fd >= 0) close(in->fd);
    in->fd = -1;
}

/* ---- One at a time: who reads has all of a line before the next one starts. */

/* What there is so far of what somebody reads, and from where. */
typedef struct { krait_input* from; krait_string text; bool locked; } krait_reading;

static bool krait_input_cancelled(void) {
#ifdef KRAIT_TASKS
    return krait_here && krait_here->now->input_cancelled;
#else
    return false;
#endif
}

static krait_input* krait_input_begin(krait_reading* r, void* input) {
    krait_input* in = (krait_input*)input;
#ifdef KRAIT_TASKS
    krait_input_tasks* of = krait_input_of(in);
    krait_loop_get()->now->reading = true;
    while (of->busy && !krait_input_cancelled()) krait_task_line_wait(&of->turns);
    if (krait_input_cancelled()) {
        if (!of->busy) krait_task_line_next(krait_loop_get(), &of->turns);
        return NULL;
    }
    of->busy = true;
#endif
    r->from = in;
#ifdef KRAIT_INPUT_SHARED
    if (in == &krait_stdin) {
#ifdef KRAIT_TASKS
        /* The tasks of this thread go on while another one reads. */
        while (pthread_mutex_trylock(&krait_stdin_lock) != 0) {
            if (krait_input_cancelled()) return NULL;
            krait_task_sleep(1);
        }
#else
        pthread_mutex_lock(&krait_stdin_lock);
#endif
        r->locked = true;
    }
#endif
    return in;
}

/* Gives the text, and lets the next one read. */
static krait_string krait_input_end(krait_reading* r) {
    krait_reading was = *r;
    *r = (krait_reading){ 0 };
#ifdef KRAIT_INPUT_SHARED
    if (was.locked) pthread_mutex_unlock(&krait_stdin_lock);
#endif
#ifdef KRAIT_TASKS
    krait_loop_get()->now->reading = false;
    krait_input_tasks* of = krait_input_of(was.from);
    of->busy = false;
    if (of->turns.waiting.first) krait_task_line_next(krait_loop_get(), &of->turns);
#endif
    return was.text;
}

/* A run-time error stops who reads, such as a task that uses variables of one that failed. What it
   has goes back, so that the next one starts where it did. */
static void krait_input_left(krait_reading* r) {
    krait_input* in = r->from;
    if (!in) {
#ifdef KRAIT_TASKS
        krait_loop_get()->now->reading = false;
#endif
        return;
    }
    if (r->text.len) {
        int64_t n = r->text.len, rest = in->len - in->at;
        char* all = (char*)malloc((size_t)(KRAIT_INPUT_BACK + krait_max_i(n + rest, KRAIT_INPUT_ROOM)));
        if (all) {
            krait_copy(all + KRAIT_INPUT_BACK, r->text.ptr, (size_t)n);
            if (rest) krait_copy(all + KRAIT_INPUT_BACK + n, in->bytes + in->at, (size_t)rest);
        }
        free(in->bytes);
        in->bytes = all;
        in->at = KRAIT_INPUT_BACK;
        in->len = in->at + (all ? n + rest : 0);
        /* Nobody goes on behind a gap. */
        if (!all) krait_input_over(in, ENOMEM);
    }
    krait_string text = krait_input_end(r);
    krait_drop_string(&text);
}

static krait_string krait_input_stopped(krait_reading* r) {
    krait_input_left(r);
    krait_input_went = -2;
    return krait_string_new();
}

/* ---- Reading. */

/* Whether `read` has to wait. Of some descriptors the system does not say when that is over. */
enum { KRAIT_INPUT_READY, KRAIT_INPUT_WAITS, KRAIT_INPUT_SILENT };
static int krait_input_look(int fd) {
#if defined(__wasi__) && defined(KRAIT_TASKS)
    (void)fd;
    return KRAIT_INPUT_READY; /* a page has all of it at once */
#elif defined(__wasi__)
    (void)fd;
    return KRAIT_INPUT_WAITS;
#else
    struct pollfd p = { fd, POLLIN, 0 };
    int n = poll(&p, 1, 0);
#ifdef __APPLE__
    /* `poll` and `kqueue` do not see the end of a FIFO with a name, and nothing at all of `/dev/tty`. */
    struct stat st;
    if (n > 0 ? (p.revents & POLLNVAL) != 0 : fstat(fd, &st) == 0 && S_ISFIFO(st.st_mode) && st.st_dev) {
        fd_set set;
        struct timeval now = { 0, 0 };
        /* `select` cannot have more. Then `read` waits, and all tasks do. */
        if (fd >= FD_SETSIZE) return KRAIT_INPUT_READY;
        FD_ZERO(&set);
        FD_SET(fd, &set);
        return select(fd + 1, &set, NULL, NULL, &now) ? KRAIT_INPUT_READY : KRAIT_INPUT_SILENT;
    }
#endif
    return n ? KRAIT_INPUT_READY : KRAIT_INPUT_WAITS;
#endif
}

/* Before a `read` that may have to wait. Whoever looks at the output sees all of it meanwhile, such as a
   question, and other tasks go on. Without tasks `read` waits itself, unless it has `refused` to. */
static void krait_input_rest(krait_input* in, bool refused) {
    int look = krait_input_look(in->fd);
    if (look == KRAIT_INPUT_READY) return;
    fflush(stdout);
    KRAIT_WAITS();
#ifdef KRAIT_TASKS
    krait_loop* l = krait_loop_get();
    krait_watch* w = &krait_input_of(in)->watch;
    if (!w->known) krait_watch_open(w, in->fd);
    /* Other programs may read from the same pipe, so what woke this task can be gone. */
    for (; !w->ended && !krait_input_cancelled() && look != KRAIT_INPUT_READY; look = krait_input_look(in->fd)) {
        l->asking++;
        w->ready &= ~1;
        if (look == KRAIT_INPUT_SILENT) krait_task_nap(20);
        else krait_watch_wait(w, false, 0);
        l->asking--;
        krait_task_mind(l);
    }
#endif
    struct pollfd p = { in->fd, POLLIN, 0 };
    if (refused && look != KRAIT_INPUT_READY) poll(&p, look == KRAIT_INPUT_WAITS, 50);
}

/* Up to `most` bytes, or 0 when nothing more comes. */
static int64_t krait_input_read(krait_input* in, char* to, int64_t most) {
    bool refused = false;
    while (in->fd >= 0) {
        if (in->slow) krait_input_rest(in, refused);
        if (krait_input_cancelled()) return 0;
        ssize_t n = read(in->fd, to, (size_t)(most < 1 << 30 ? most : 1 << 30));
        if (n > 0) return n;
        if (n < 0 && errno == EINTR) continue;
        /* Another program that has the same stdin may have made it one that does not wait. */
        refused = n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK);
        if (refused) { in->slow = true; continue; }
        /* A program without a stdin gets nothing there. */
        krait_input_over(in, n == 0 || (in == &krait_stdin && errno == EBADF) ? 0 : errno);
    }
    return 0;
}

/* Whether there is something in the buffer, which it fills when it is empty. */
static bool krait_input_more(krait_input* in) {
    if (in->at < in->len) return true;
    /* A larger one has what somebody gave back. */
    if (in->len > KRAIT_INPUT_BACK + KRAIT_INPUT_ROOM) { free(in->bytes); in->bytes = NULL; }
    in->at = in->len = KRAIT_INPUT_BACK;
    if (in->fd >= 0) {
        if (!in->bytes && !(in->bytes = (char*)malloc(KRAIT_INPUT_BACK + KRAIT_INPUT_ROOM))) krait_no_memory();
        /* Who waits here may have to stop, and then the buffer is empty. */
        in->len += krait_input_read(in, in->bytes + in->at, KRAIT_INPUT_ROOM);
        if (in->at < in->len) return true;
    }
    free(in->bytes);
    in->bytes = NULL;
    return false;
}

/* The next `n` bytes of the buffer go to who reads. */
static void krait_input_take(krait_reading* r, int64_t n) {
    krait_input* in = r->from;
    const char* from = in->bytes + in->at;
    if (n) r->text = r->text.ptr ? krait_string_push(r->text, from, n) : krait_string_from(from, n);
    in->at += n;
}

/* The text up to the next `\n` without that and a `\r` before it. */
static krait_string krait_input_line(void* input) {
    krait_reading r KRAIT_OWNER(krait_input_left) = { 0 };
    krait_input* in = krait_input_begin(&r, input);
    if (!in) return krait_input_stopped(&r);
    const char* end = NULL;
    while (!end && krait_input_more(in)) {
        const char* from = in->bytes + in->at;
        end = (const char*)memchr(from, '\n', (size_t)(in->len - in->at));
        krait_input_take(&r, end ? end - from : in->len - in->at);
    }
    if (krait_input_cancelled()) return krait_input_stopped(&r);
    if (end) {
        in->at++;
        if (r.text.len && r.text.ptr[r.text.len - 1] == '\r') r.text.len--;
    }
    /* What an error cut off is no line. */
    if (!end && in->why) krait_drop_string(&r.text);
    int went = end || r.text.len ? 1 : in->why ? -1 : 0;
    krait_string line = krait_input_end(&r);
    krait_input_went = went;
    return line;
}

/* How many of the last bytes begin a character that goes on after them. */
static int64_t krait_input_cut(const char* p, int64_t n) {
    for (int64_t k = 1; k <= 3 && k <= n; k++) {
        unsigned char c = (unsigned char)p[n - k];
        if ((c & 0xC0) == 0x80) continue;
        return (c >= 0xF8 ? 1 : c >= 0xF0 ? 4 : c >= 0xE0 ? 3 : c >= 0xC0 ? 2 : 1) > k ? k : 0;
    }
    return 0;
}

/* The next `most` bytes, or less at the end and where a character would be cut. */
static krait_string krait_input_chunk(void* input, int64_t most) {
    krait_reading r KRAIT_OWNER(krait_input_left) = { 0 };
    krait_input* in = krait_input_begin(&r, input);
    if (!in) return krait_input_stopped(&r);
    if (most < 1) most = 1;
    while (r.text.len < most && krait_input_more(in)) {
        krait_input_take(&r, krait_min_i(in->len - in->at, most - r.text.len));
        if (r.text.len < most) continue;
        int64_t cut = krait_input_cut(r.text.ptr, r.text.len);
        /* One character that is longer than `most`: all of it. */
        if (cut == r.text.len) { most++; continue; }
        /* The rest of the character may be in the buffer already, and this part was in the last. */
        in->at -= cut;
        r.text.len -= cut;
        krait_copy(in->bytes + in->at, r.text.ptr + r.text.len, (size_t)cut);
        break;
    }
    if (krait_input_cancelled()) return krait_input_stopped(&r);
    int went = r.text.len ? 1 : in->why ? -1 : 0;
    krait_string chunk = krait_input_end(&r);
    krait_input_went = went;
    return chunk;
}

/* ---- The handle. */
static void* krait_input_stdin(void) { return &krait_stdin; }

static krait_input* krait_input_new(krait_str name) {
    krait_input* in = (krait_input*)calloc(1, sizeof *in + (size_t)name.len + 1);
    if (!in) krait_no_memory();
    char* copy = (char*)(in + 1);
    krait_copy(copy, name.ptr, (size_t)name.len);
    in->owners = 1;
    in->name = copy;
    in->fd = -1;
    return in;
}

static void* krait_input_open(krait_str path) {
    krait_input* in = krait_input_new(path);
    struct stat st;
    in->fd = open(in->name, O_RDONLY | O_CLOEXEC);
#ifndef __wasi__
    /* In a program without a stdin, this would be it. */
    if (in->fd == 0) {
        in->fd = fcntl(0, F_DUPFD_CLOEXEC, 3);
        close(0);
    }
#endif
    if (in->fd < 0 || fstat(in->fd, &st) != 0) krait_input_over(in, errno);
    else if (S_ISDIR(st.st_mode)) krait_input_over(in, EISDIR);
    else in->slow = !S_ISREG(st.st_mode);
    return in;
}

static void* krait_input_text(krait_str text) {
    krait_input* in = krait_input_new((krait_str){ "text", 4 });
    in->bytes = (char*)malloc((size_t)(KRAIT_INPUT_BACK + text.len));
    if (!in->bytes) krait_no_memory();
    in->at = KRAIT_INPUT_BACK;
    in->len = in->at + text.len;
    krait_copy(in->bytes + in->at, text.ptr, (size_t)text.len);
    return in;
}

static void krait_input_share(void* input) { if (input != &krait_stdin) ((krait_input*)input)->owners++; }
static void krait_input_free(void* input) {
    krait_input* in = (krait_input*)input;
    if (in == &krait_stdin || --in->owners) return;
    krait_input_over(in, 0);
    free(in->bytes);
    free(in);
}

/* What went wrong, or an empty text. */
static krait_string krait_input_why(void* input) {
    krait_input* in = (krait_input*)input;
    if (!in->why) return krait_string_new();
    char why[256];
    int n = snprintf(why, sizeof why, ": %s (os error %d)", strerror(in->why), in->why);
    krait_string said = krait_string_push(krait_string_from("cannot read ", 12), in->name, (int64_t)strlen(in->name));
    return krait_string_push(said, why, krait_min_i(n, (int64_t)sizeof why - 1));
}

/* ---- `read_line` and `stdin_read_all`, which stop the program when stdin cannot be read. */
static void krait_stdin_fail(const char* fn, int line) {
    errno = krait_stdin.why;
    krait_file_fail((krait_str){ krait_stdin.name, 5 }, fn, line);
}

static krait_string krait_read_line(const char* fn, int line) {
    krait_string s = krait_input_line(&krait_stdin);
    if (krait_input_went == -2) krait_fail("unsupported", fn, "input cancelled", line);
    if (krait_input_went < 0) krait_stdin_fail(fn, line);
    while (s.len && s.ptr[s.len - 1] == '\r') s.len--;
    return s;
}

static krait_string krait_stdin_read_all(const char* fn, int line) {
    krait_reading r KRAIT_OWNER(krait_input_left) = { 0 };
    krait_input* in = krait_input_begin(&r, &krait_stdin);
    if (!in) {
        krait_input_stopped(&r);
        krait_fail("unsupported", fn, "input cancelled", line);
    }
    struct stat st;
    /* A file is as large as the system says, and one byte more shows that it ends there. */
    bool known = in->fd >= 0 && fstat(in->fd, &st) == 0 && S_ISREG(st.st_mode) && st.st_size > 0;
    int64_t cap = krait_string_cap(known ? (int64_t)st.st_size + 1 : 65536);
    r.text = krait_string_alloc(cap);
    if (in->at < in->len) {
        krait_input_take(&r, in->len - in->at);
        cap = krait_max_i(cap, krait_string_own(r.text.ptr));
    }
    for (int64_t n = 1; n > 0; r.text.len += n) {
        if (r.text.len == cap) r.text.ptr = krait_string_moved(r.text.ptr, r.text.len, cap = krait_string_cap(2 * cap));
        n = krait_input_read(in, r.text.ptr + r.text.len, cap - r.text.len);
    }
    if (krait_input_cancelled()) {
        krait_input_stopped(&r);
        krait_fail("unsupported", fn, "input cancelled", line);
    }
    bool failed = in->why != 0;
    if (failed) krait_drop_string(&r.text);
    krait_string all = krait_input_end(&r);
    if (failed) krait_stdin_fail(fn, line);
    return all;
}
