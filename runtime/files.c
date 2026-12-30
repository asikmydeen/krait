/* Files in pieces, for `file_read(path, from, size, end)`.

   To find a file and open it can take longer than to read a piece of it. So the last few that
   were not read to their end stay open, with the place where the next piece begins. Who goes on
   there gets it from the same file, even if the name belongs to another one by then. A thread
   takes a file out of the table while it reads. `Interp::read_part` does all of this as well. */
enum { KRAIT_OPEN_FILES = 8 };
typedef struct {
    int fd;
    int64_t next, size;             /* what the size was when it was opened */
    char path[];
} krait_open_file;
static krait_open_file* krait_open_files[KRAIT_OPEN_FILES];
static uint32_t krait_open_turn;

static void krait_file_end(krait_open_file* f) {
    close(f->fd);
    free(f);
}

/* Puts `f` where nothing is, or in the place of the others in turn. */
static void krait_file_keep(krait_open_file* f) {
    for (int i = 0; i < KRAIT_OPEN_FILES; i++) {
        krait_open_file* none = NULL;
        if (__atomic_compare_exchange_n(&krait_open_files[i], &none, f, false, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED)) return;
    }
    uint32_t i = __atomic_fetch_add(&krait_open_turn, 1, __ATOMIC_RELAXED) % KRAIT_OPEN_FILES;
    f = __atomic_exchange_n(&krait_open_files[i], f, __ATOMIC_ACQ_REL);
    if (f) krait_file_end(f);
}

/* Takes out the file with this name whose next piece begins at `next`, or the first with this
   name if that is negative. NULL if there is none. */
static krait_open_file* krait_file_take(const char* path, int64_t next) {
    for (int i = 0; i < KRAIT_OPEN_FILES; i++) {
        krait_open_file* f = __atomic_exchange_n(&krait_open_files[i], NULL, __ATOMIC_ACQ_REL);
        if (f && (next < 0 || f->next == next) && strcmp(f->path, path) == 0) return f;
        if (f) krait_file_keep(f);
    }
    return NULL;
}

/* An error of the system, with the file and its name `p`, which may be gone. */
__attribute__((noreturn, noinline, cold)) static void krait_file_failed(krait_open_file* f, char* p, krait_str path, const char* fn, int line) {
    int why = errno;
    if (p) krait_free(p);
    if (f->fd >= 0) close(f->fd);
    free(f);
    errno = why;
    krait_file_fail(path, fn, line);
}

/* From byte `from` on `size` bytes, and then on to the next `end`. If that is empty, to the end
   of the character. */
static krait_string krait_file_part(krait_str path, int64_t from, int64_t size, krait_str end, const char* fn, int line) {
    char* p = krait_cstr(path);
    if (from < 0) from = 0;
    if (size < 1) size = 1;
    krait_open_file* f = from > 0 ? krait_file_take(p, from) : NULL;
    int64_t left = f && f->size > from ? f->size - from : 0;
    bool stays = f != NULL;
    if (!f) {
        struct stat st;
        f = (krait_open_file*)malloc(sizeof *f + (size_t)path.len + 1);
        if (!f) krait_no_memory();
        memcpy(f->path, p, (size_t)path.len + 1);
        f->fd = open(p, O_RDONLY | O_CLOEXEC);
        if (f->fd < 0 || fstat(f->fd, &st) != 0) krait_file_failed(f, p, path, fn, line);
        stays = S_ISREG(st.st_mode);
        f->size = stays ? (int64_t)st.st_size : 0;
        left = !stays ? 65536 : f->size > from ? f->size - from : 0;
    }
    krait_free(p);
    p = NULL;
    int64_t cap = krait_string_cap((size < left ? size : left) + 512);
    krait_string s = krait_string_alloc(cap);
    int64_t at = size > end.len ? size - end.len : 0; /* where an `end` may begin that ends the text */
    for (;;) {
        int64_t room = cap - s.len, stop = -1;
        ssize_t n = pread(f->fd, s.ptr + s.len, (size_t)(room < 1 << 30 ? room : 1 << 30), (off_t)(from + s.len));
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) krait_file_failed(f, p, path, fn, line);
        if (n == 0) { stays = false; break; }
        s.len += n;
        if (end.len) stop = krait_string_find(krait_text(&s), end, at);
        else {
            /* The rest of a character may not be here yet. */
            while (at < s.len && krait_continues(krait_text(&s), at)) at++;
            if (at < s.len) stop = at;
        }
        if (stop >= 0) { s.len = stop + end.len; break; }
        if (end.len) at = krait_max_i(at, s.len - end.len + 1);
        if (s.len == cap) s.ptr = krait_string_moved(s.ptr, s.len, cap = krait_string_cap(2 * cap));
    }
    f->next = from + s.len;
    if (!stays) { krait_file_end(f); return s; }
    /* If somebody began anew meanwhile with another file of that name, only this one counts. */
    krait_open_file* other = krait_file_take(f->path, f->next);
    if (other) krait_file_end(other);
    krait_file_keep(f);
    return s;
}

static bool krait_remove_file(krait_str path) {
    char* p = krait_cstr(path);
    /* A file that is open keeps its place on the disk. */
    for (krait_open_file* f; (f = krait_file_take(p, -1));) krait_file_end(f);
    int rc = remove(p);
    krait_free(p);
    return rc == 0;
}
