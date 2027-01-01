/* What a program reads piece by piece: a file, what comes in on stdin, or a text. `std::io` is
   made of this, and `read_line` and `stdin_read_all` are too: all who read stdin share one
   input, so nobody misses what another one has read ahead.

   One buffer is between the system and the program. What does not fit, such as a long line, is
   put together in the text that the program gets, so the buffer never grows. While an input
   waits for more, other tasks go on. `src/interp/input.rs` does all of this as well. */
#include <poll.h>
#if defined(SAANRU_ATOMIC_RC) || defined(SAANRU_LIBRARY)
#include <pthread.h>
#define SAANRU_INPUT_SHARED 1        /* several threads may read stdin */
static pthread_mutex_t saanru_stdin_lock = PTHREAD_MUTEX_INITIALIZER;
#endif

/* The first bytes of the buffer are for a character that does not go to the program yet. */
enum { SAANRU_INPUT_ROOM = 65536, SAANRU_INPUT_BACK = 4 };

#ifdef SAANRU_TASKS
typedef struct {
    saanru_watch watch;
    bool busy;                      /* a task is in the middle of reading, */
    saanru_line turns;               /* and these want to be next */
} saanru_input_tasks;
#endif

typedef struct {
    int64_t owners;
    const char* name;
    int fd;                         /* below 0 when nothing more comes */
    bool slow;                      /* no file on a disk: it may have to wait for more */
    int why;                        /* what went wrong, as in `errno` */
    char* bytes;                    /* those from `at` to `len` were read and not given yet */
    int64_t at, len;
#ifdef SAANRU_TASKS
    saanru_input_tasks tasks;
#endif
} saanru_input;
static saanru_input saanru_stdin = { .owners = 1, .name = "stdin", .slow = true };

/* How the last call went: 1 for a text, 0 for the end, -1 for an error. Read right after it. */
static SAANRU_PER_THREAD int saanru_input_went;
static int64_t saanru_input_gave(void) { return saanru_input_went; }

#ifdef SAANRU_TASKS
/* Each thread has tasks of its own. */
static SAANRU_PER_THREAD saanru_input_tasks saanru_stdin_tasks;
static saanru_input_tasks* saanru_input_of(saanru_input* in) { return in == &saanru_stdin ? &saanru_stdin_tasks : &in->tasks; }
#endif

/* Nothing more comes, after an error `why`. What is in the buffer stays. */
static void saanru_input_over(saanru_input* in, int why) {
    in->why = why;
#ifdef SAANRU_TASKS
    saanru_watch_close(&saanru_input_of(in)->watch);
#endif
    if (in != &saanru_stdin && in->fd >= 0) close(in->fd);
    in->fd = -1;
}

/* ---- One at a time: who reads has all of a line before the next one starts. */

/* What there is so far of what somebody reads, and from where. */
typedef struct { saanru_input* from; saanru_string text; bool locked; } saanru_reading;

static bool saanru_input_cancelled(void) {
#ifdef SAANRU_TASKS
    return saanru_here && saanru_here->now->input_cancelled;
#else
    return false;
#endif
}

static saanru_input* saanru_input_begin(saanru_reading* r, void* input) {
    saanru_input* in = (saanru_input*)input;
#ifdef SAANRU_TASKS
    saanru_input_tasks* of = saanru_input_of(in);
    saanru_loop_get()->now->reading = true;
    while (of->busy && !saanru_input_cancelled()) saanru_task_line_wait(&of->turns);
    if (saanru_input_cancelled()) {
        if (!of->busy) saanru_task_line_next(saanru_loop_get(), &of->turns);
        return NULL;
    }
    of->busy = true;
#endif
    r->from = in;
#ifdef SAANRU_INPUT_SHARED
    if (in == &saanru_stdin) {
#ifdef SAANRU_TASKS
        /* The tasks of this thread go on while another one reads. */
        while (pthread_mutex_trylock(&saanru_stdin_lock) != 0) {
            if (saanru_input_cancelled()) return NULL;
            saanru_task_sleep(1);
        }
#else
        pthread_mutex_lock(&saanru_stdin_lock);
#endif
        r->locked = true;
    }
#endif
    return in;
}

/* Gives the text, and lets the next one read. */
static saanru_string saanru_input_end(saanru_reading* r) {
    saanru_reading was = *r;
    *r = (saanru_reading){ 0 };
#ifdef SAANRU_INPUT_SHARED
    if (was.locked) pthread_mutex_unlock(&saanru_stdin_lock);
#endif
#ifdef SAANRU_TASKS
    saanru_loop_get()->now->reading = false;
    saanru_input_tasks* of = saanru_input_of(was.from);
    of->busy = false;
    if (of->turns.waiting.first) saanru_task_line_next(saanru_loop_get(), &of->turns);
#endif
    return was.text;
}

/* A run-time error stops who reads, such as a task that uses variables of one that failed. What it
   has goes back, so that the next one starts where it did. */
static void saanru_input_left(saanru_reading* r) {
    saanru_input* in = r->from;
    if (!in) {
#ifdef SAANRU_TASKS
        saanru_loop_get()->now->reading = false;
#endif
        return;
    }
    if (r->text.len) {
        int64_t n = r->text.len, rest = in->len - in->at;
        char* all = (char*)malloc((size_t)(SAANRU_INPUT_BACK + saanru_max_i(n + rest, SAANRU_INPUT_ROOM)));
        if (all) {
            saanru_copy(all + SAANRU_INPUT_BACK, r->text.ptr, (size_t)n);
            if (rest) saanru_copy(all + SAANRU_INPUT_BACK + n, in->bytes + in->at, (size_t)rest);
        }
        free(in->bytes);
        in->bytes = all;
        in->at = SAANRU_INPUT_BACK;
        in->len = in->at + (all ? n + rest : 0);
        /* Nobody goes on behind a gap. */
        if (!all) saanru_input_over(in, ENOMEM);
    }
    saanru_string text = saanru_input_end(r);
    saanru_drop_string(&text);
}

static saanru_string saanru_input_stopped(saanru_reading* r) {
    saanru_input_left(r);
    saanru_input_went = -2;
    return saanru_string_new();
}

/* ---- Reading. */

/* Whether `read` has to wait. Of some descriptors the system does not say when that is over. */
enum { SAANRU_INPUT_READY, SAANRU_INPUT_WAITS, SAANRU_INPUT_SILENT };
static int saanru_input_look(int fd) {
#if defined(__wasi__) && defined(SAANRU_TASKS)
    (void)fd;
    return SAANRU_INPUT_READY; /* a page has all of it at once */
#elif defined(__wasi__)
    (void)fd;
    return SAANRU_INPUT_WAITS;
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
        if (fd >= FD_SETSIZE) return SAANRU_INPUT_READY;
        FD_ZERO(&set);
        FD_SET(fd, &set);
        return select(fd + 1, &set, NULL, NULL, &now) ? SAANRU_INPUT_READY : SAANRU_INPUT_SILENT;
    }
#endif
    return n ? SAANRU_INPUT_READY : SAANRU_INPUT_WAITS;
#endif
}

/* Before a `read` that may have to wait. Whoever looks at the output sees all of it meanwhile, such as a
   question, and other tasks go on. Without tasks `read` waits itself, unless it has `refused` to. */
static void saanru_input_rest(saanru_input* in, bool refused) {
    int look = saanru_input_look(in->fd);
    if (look == SAANRU_INPUT_READY) return;
    fflush(stdout);
    SAANRU_WAITS();
#ifdef SAANRU_TASKS
    saanru_loop* l = saanru_loop_get();
    saanru_watch* w = &saanru_input_of(in)->watch;
    if (!w->known) saanru_watch_open(w, in->fd);
    /* Other programs may read from the same pipe, so what woke this task can be gone. */
    for (; !w->ended && !saanru_input_cancelled() && look != SAANRU_INPUT_READY; look = saanru_input_look(in->fd)) {
        l->asking++;
        w->ready &= ~1;
        if (look == SAANRU_INPUT_SILENT) saanru_task_nap(20);
        else saanru_watch_wait(w, false, 0);
        l->asking--;
        saanru_task_mind(l);
    }
#endif
    struct pollfd p = { in->fd, POLLIN, 0 };
    if (refused && look != SAANRU_INPUT_READY) poll(&p, look == SAANRU_INPUT_WAITS, 50);
}

/* Up to `most` bytes, or 0 when nothing more comes. */
static int64_t saanru_input_read(saanru_input* in, char* to, int64_t most) {
    bool refused = false;
    while (in->fd >= 0) {
        if (in->slow) saanru_input_rest(in, refused);
        if (saanru_input_cancelled()) return 0;
        ssize_t n = read(in->fd, to, (size_t)(most < 1 << 30 ? most : 1 << 30));
        if (n > 0) return n;
        if (n < 0 && errno == EINTR) continue;
        /* Another program that has the same stdin may have made it one that does not wait. */
        refused = n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK);
        if (refused) { in->slow = true; continue; }
        /* A program without a stdin gets nothing there. */
        saanru_input_over(in, n == 0 || (in == &saanru_stdin && errno == EBADF) ? 0 : errno);
    }
    return 0;
}

/* Whether there is something in the buffer, which it fills when it is empty. */
static bool saanru_input_more(saanru_input* in) {
    if (in->at < in->len) return true;
    /* A larger one has what somebody gave back. */
    if (in->len > SAANRU_INPUT_BACK + SAANRU_INPUT_ROOM) { free(in->bytes); in->bytes = NULL; }
    in->at = in->len = SAANRU_INPUT_BACK;
    if (in->fd >= 0) {
        if (!in->bytes && !(in->bytes = (char*)malloc(SAANRU_INPUT_BACK + SAANRU_INPUT_ROOM))) saanru_no_memory();
        /* Who waits here may have to stop, and then the buffer is empty. */
        in->len += saanru_input_read(in, in->bytes + in->at, SAANRU_INPUT_ROOM);
        if (in->at < in->len) return true;
    }
    free(in->bytes);
    in->bytes = NULL;
    return false;
}

/* The next `n` bytes of the buffer go to who reads. */
static void saanru_input_take(saanru_reading* r, int64_t n) {
    saanru_input* in = r->from;
    const char* from = in->bytes + in->at;
    if (n) r->text = r->text.ptr ? saanru_string_push(r->text, from, n) : saanru_string_from(from, n);
    in->at += n;
}

/* The text up to the next `\n` without that and a `\r` before it. */
static saanru_string saanru_input_line(void* input) {
    saanru_reading r SAANRU_OWNER(saanru_input_left) = { 0 };
    saanru_input* in = saanru_input_begin(&r, input);
    if (!in) return saanru_input_stopped(&r);
    const char* end = NULL;
    while (!end && saanru_input_more(in)) {
        const char* from = in->bytes + in->at;
        end = (const char*)memchr(from, '\n', (size_t)(in->len - in->at));
        saanru_input_take(&r, end ? end - from : in->len - in->at);
    }
    if (saanru_input_cancelled()) return saanru_input_stopped(&r);
    if (end) {
        in->at++;
        if (r.text.len && r.text.ptr[r.text.len - 1] == '\r') r.text.len--;
    }
    /* What an error cut off is no line. */
    if (!end && in->why) saanru_drop_string(&r.text);
    int went = end || r.text.len ? 1 : in->why ? -1 : 0;
    saanru_string line = saanru_input_end(&r);
    saanru_input_went = went;
    return line;
}

/* How many of the last bytes begin a character that goes on after them. */
static int64_t saanru_input_cut(const char* p, int64_t n) {
    for (int64_t k = 1; k <= 3 && k <= n; k++) {
        unsigned char c = (unsigned char)p[n - k];
        if ((c & 0xC0) == 0x80) continue;
        return (c >= 0xF8 ? 1 : c >= 0xF0 ? 4 : c >= 0xE0 ? 3 : c >= 0xC0 ? 2 : 1) > k ? k : 0;
    }
    return 0;
}

/* The next `most` bytes, or less at the end and where a character would be cut. */
static saanru_string saanru_input_chunk(void* input, int64_t most) {
    saanru_reading r SAANRU_OWNER(saanru_input_left) = { 0 };
    saanru_input* in = saanru_input_begin(&r, input);
    if (!in) return saanru_input_stopped(&r);
    if (most < 1) most = 1;
    while (r.text.len < most && saanru_input_more(in)) {
        saanru_input_take(&r, saanru_min_i(in->len - in->at, most - r.text.len));
        if (r.text.len < most) continue;
        int64_t cut = saanru_input_cut(r.text.ptr, r.text.len);
        /* One character that is longer than `most`: all of it. */
        if (cut == r.text.len) { most++; continue; }
        /* The rest of the character may be in the buffer already, and this part was in the last. */
        in->at -= cut;
        r.text.len -= cut;
        saanru_copy(in->bytes + in->at, r.text.ptr + r.text.len, (size_t)cut);
        break;
    }
    if (saanru_input_cancelled()) return saanru_input_stopped(&r);
    int went = r.text.len ? 1 : in->why ? -1 : 0;
    saanru_string chunk = saanru_input_end(&r);
    saanru_input_went = went;
    return chunk;
}

/* ---- The handle. */
static void* saanru_input_stdin(void) { return &saanru_stdin; }

static saanru_input* saanru_input_new(saanru_str name) {
    saanru_input* in = (saanru_input*)calloc(1, sizeof *in + (size_t)name.len + 1);
    if (!in) saanru_no_memory();
    char* copy = (char*)(in + 1);
    saanru_copy(copy, name.ptr, (size_t)name.len);
    in->owners = 1;
    in->name = copy;
    in->fd = -1;
    return in;
}

static void* saanru_input_open(saanru_str path) {
    saanru_input* in = saanru_input_new(path);
    struct stat st;
    in->fd = open(in->name, O_RDONLY | O_CLOEXEC);
#ifndef __wasi__
    /* In a program without a stdin, this would be it. */
    if (in->fd == 0) {
        in->fd = fcntl(0, F_DUPFD_CLOEXEC, 3);
        close(0);
    }
#endif
    if (in->fd < 0 || fstat(in->fd, &st) != 0) saanru_input_over(in, errno);
    else if (S_ISDIR(st.st_mode)) saanru_input_over(in, EISDIR);
    else in->slow = !S_ISREG(st.st_mode);
    return in;
}

static void* saanru_input_text(saanru_str text) {
    saanru_input* in = saanru_input_new((saanru_str){ "text", 4 });
    in->bytes = (char*)malloc((size_t)(SAANRU_INPUT_BACK + text.len));
    if (!in->bytes) saanru_no_memory();
    in->at = SAANRU_INPUT_BACK;
    in->len = in->at + text.len;
    saanru_copy(in->bytes + in->at, text.ptr, (size_t)text.len);
    return in;
}

static void saanru_input_share(void* input) { if (input != &saanru_stdin) ((saanru_input*)input)->owners++; }
static void saanru_input_free(void* input) {
    saanru_input* in = (saanru_input*)input;
    if (in == &saanru_stdin || --in->owners) return;
    saanru_input_over(in, 0);
    free(in->bytes);
    free(in);
}

/* What went wrong, or an empty text. */
static saanru_string saanru_input_why(void* input) {
    saanru_input* in = (saanru_input*)input;
    if (!in->why) return saanru_string_new();
    char why[256];
    int n = snprintf(why, sizeof why, ": %s (os error %d)", strerror(in->why), in->why);
    saanru_string said = saanru_string_push(saanru_string_from("cannot read ", 12), in->name, (int64_t)strlen(in->name));
    return saanru_string_push(said, why, saanru_min_i(n, (int64_t)sizeof why - 1));
}

/* ---- `read_line` and `stdin_read_all`, which stop the program when stdin cannot be read. */
static void saanru_stdin_fail(const char* fn, int line) {
    errno = saanru_stdin.why;
    saanru_file_fail((saanru_str){ saanru_stdin.name, 5 }, fn, line);
}

static saanru_string saanru_read_line(const char* fn, int line) {
    saanru_string s = saanru_input_line(&saanru_stdin);
    if (saanru_input_went == -2) saanru_fail("unsupported", fn, "input cancelled", line);
    if (saanru_input_went < 0) saanru_stdin_fail(fn, line);
    while (s.len && s.ptr[s.len - 1] == '\r') s.len--;
    return s;
}

static saanru_string saanru_stdin_read_all(const char* fn, int line) {
    saanru_reading r SAANRU_OWNER(saanru_input_left) = { 0 };
    saanru_input* in = saanru_input_begin(&r, &saanru_stdin);
    if (!in) {
        saanru_input_stopped(&r);
        saanru_fail("unsupported", fn, "input cancelled", line);
    }
    struct stat st;
    /* A file is as large as the system says, and one byte more shows that it ends there. */
    bool known = in->fd >= 0 && fstat(in->fd, &st) == 0 && S_ISREG(st.st_mode) && st.st_size > 0;
    int64_t cap = saanru_string_cap(known ? (int64_t)st.st_size + 1 : 65536);
    r.text = saanru_string_alloc(cap);
    if (in->at < in->len) {
        saanru_input_take(&r, in->len - in->at);
        cap = saanru_max_i(cap, saanru_string_own(r.text.ptr));
    }
    for (int64_t n = 1; n > 0; r.text.len += n) {
        if (r.text.len == cap) r.text.ptr = saanru_string_moved(r.text.ptr, r.text.len, cap = saanru_string_cap(2 * cap));
        n = saanru_input_read(in, r.text.ptr + r.text.len, cap - r.text.len);
    }
    if (saanru_input_cancelled()) {
        saanru_input_stopped(&r);
        saanru_fail("unsupported", fn, "input cancelled", line);
    }
    bool failed = in->why != 0;
    if (failed) saanru_drop_string(&r.text);
    saanru_string all = saanru_input_end(&r);
    if (failed) saanru_stdin_fail(fn, line);
    return all;
}
