/* Files in pieces, for `file_read(path, from, size, end)`.

   To find a file and open it can take longer than to read a piece of it. So the last few that
   were not read to their end stay open, with the place where the next piece begins. Who goes on
   there gets it from the same file, even if the name belongs to another one by then. A thread
   takes a file out of the table while it reads. `Interp::read_part` does all of this as well. */
enum { SAANRU_OPEN_FILES = 8 };
typedef struct {
    int fd;
    int64_t next, size;             /* what the size was when it was opened */
    char path[];
} saanru_open_file;
static saanru_open_file* saanru_open_files[SAANRU_OPEN_FILES];
static uint32_t saanru_open_turn;

static void saanru_file_end(saanru_open_file* f) {
    close(f->fd);
    free(f);
}

/* Puts `f` where nothing is, or in the place of the others in turn. */
static void saanru_file_keep(saanru_open_file* f) {
    for (int i = 0; i < SAANRU_OPEN_FILES; i++) {
        saanru_open_file* none = NULL;
        if (__atomic_compare_exchange_n(&saanru_open_files[i], &none, f, false, __ATOMIC_ACQ_REL, __ATOMIC_RELAXED)) return;
    }
    uint32_t i = __atomic_fetch_add(&saanru_open_turn, 1, __ATOMIC_RELAXED) % SAANRU_OPEN_FILES;
    f = __atomic_exchange_n(&saanru_open_files[i], f, __ATOMIC_ACQ_REL);
    if (f) saanru_file_end(f);
}

/* Takes out the file with this name whose next piece begins at `next`, or the first with this
   name if that is negative. NULL if there is none. */
static saanru_open_file* saanru_file_take(const char* path, int64_t next) {
    for (int i = 0; i < SAANRU_OPEN_FILES; i++) {
        saanru_open_file* f = __atomic_exchange_n(&saanru_open_files[i], NULL, __ATOMIC_ACQ_REL);
        if (f && (next < 0 || f->next == next) && strcmp(f->path, path) == 0) return f;
        if (f) saanru_file_keep(f);
    }
    return NULL;
}

/* An error of the system, with the file and its name `p`, which may be gone. */
__attribute__((noreturn, noinline, cold)) static void saanru_file_failed(saanru_open_file* f, char* p, saanru_str path, const char* fn, int line) {
    int why = errno;
    if (p) saanru_free(p);
    if (f->fd >= 0) close(f->fd);
    free(f);
    errno = why;
    saanru_file_fail(path, fn, line);
}

/* From byte `from` on `size` bytes, and then on to the next `end`. If that is empty, to the end
   of the character. */
static saanru_string saanru_file_part(saanru_str path, int64_t from, int64_t size, saanru_str end, const char* fn, int line) {
    char* p = saanru_cstr(path);
    if (from < 0) from = 0;
    if (size < 1) size = 1;
    saanru_open_file* f = from > 0 ? saanru_file_take(p, from) : NULL;
    int64_t left = f && f->size > from ? f->size - from : 0;
    bool stays = f != NULL;
    if (!f) {
        struct stat st;
        f = (saanru_open_file*)malloc(sizeof *f + (size_t)path.len + 1);
        if (!f) saanru_no_memory();
        memcpy(f->path, p, (size_t)path.len + 1);
        f->fd = open(p, O_RDONLY | O_CLOEXEC);
        if (f->fd < 0 || fstat(f->fd, &st) != 0) saanru_file_failed(f, p, path, fn, line);
        stays = S_ISREG(st.st_mode);
        f->size = stays ? (int64_t)st.st_size : 0;
        left = !stays ? 65536 : f->size > from ? f->size - from : 0;
    }
    saanru_free(p);
    p = NULL;
    int64_t cap = saanru_string_cap((size < left ? size : left) + 512);
    saanru_string s = saanru_string_alloc(cap);
    int64_t at = size > end.len ? size - end.len : 0; /* where an `end` may begin that ends the text */
    for (;;) {
        int64_t room = cap - s.len, stop = -1;
        ssize_t n = pread(f->fd, s.ptr + s.len, (size_t)(room < 1 << 30 ? room : 1 << 30), (off_t)(from + s.len));
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) saanru_file_failed(f, p, path, fn, line);
        if (n == 0) { stays = false; break; }
        s.len += n;
        if (end.len) stop = saanru_string_find(saanru_text(&s), end, at);
        else {
            /* The rest of a character may not be here yet. */
            while (at < s.len && saanru_continues(saanru_text(&s), at)) at++;
            if (at < s.len) stop = at;
        }
        if (stop >= 0) { s.len = stop + end.len; break; }
        if (end.len) at = saanru_max_i(at, s.len - end.len + 1);
        if (s.len == cap) s.ptr = saanru_string_moved(s.ptr, s.len, cap = saanru_string_cap(2 * cap));
    }
    f->next = from + s.len;
    if (!stays) { saanru_file_end(f); return s; }
    /* If somebody began anew meanwhile with another file of that name, only this one counts. */
    saanru_open_file* other = saanru_file_take(f->path, f->next);
    if (other) saanru_file_end(other);
    saanru_file_keep(f);
    return s;
}

static bool saanru_remove_file(saanru_str path) {
    char* p = saanru_cstr(path);
    /* A file that is open keeps its place on the disk. */
    for (saanru_open_file* f; (f = saanru_file_take(p, -1));) saanru_file_end(f);
    int rc = remove(p);
    saanru_free(p);
    return rc == 0;
}
