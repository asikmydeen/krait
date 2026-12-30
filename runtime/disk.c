/* Files and folders as wholes, for `std::fs` and `std::dirs`. `src/interp/disk.rs` takes the same steps, and gives the
   same reasons. What can go wrong gives a text with the reason, which is empty when all went well. */
static krait_string krait_disk_says(const char* why) { return krait_string_from(why, (int64_t)strlen(why)); }
static krait_string krait_disk_failed(int code) {
    char why[256];
    snprintf(why, sizeof why, "%s (os error %d)", strerror(code), code);
    return krait_disk_says(why);
}
static bool krait_disk_is_name(krait_str path) { return !path.len || !memchr(path.ptr, 0, (size_t)path.len); }
static const char krait_disk_no_name[] = "the name has a zero byte in it";

static bool krait_disk_is_mac(void) {
#ifdef __APPLE__
    return true;
#else
    return false;
#endif
}

/* Makes all folders of `path` that are not there. With `is_own` only the user can use those. */
static krait_string krait_disk_create_dirs(krait_str path, bool is_own) {
    if (!krait_disk_is_name(path)) return krait_disk_says(krait_disk_no_name);
    char* p = krait_cstr(path);
    int code = path.len ? 0 : ENOENT;
    for (int64_t i = 1; i <= path.len && !code; i++) {
        if ((i < path.len && p[i] != '/') || p[i - 1] == '/') continue;
        struct stat st;
        char after = p[i];
        p[i] = 0;
        /* Whatever `mkdir` says of one that is there: some systems complain about `/` in other ways. */
        if (mkdir(p, is_own ? 0700 : 0777) != 0) {
            code = errno;
            if (stat(p, &st) == 0) code = S_ISDIR(st.st_mode) ? 0 : ENOTDIR;
        }
        p[i] = after;
    }
    krait_free(p);
    return code ? krait_disk_failed(code) : krait_string_new();
}

static krait_string krait_disk_rename(krait_str from, krait_str to) {
    if (!krait_disk_is_name(from) || !krait_disk_is_name(to)) return krait_disk_says(krait_disk_no_name);
    char *a = krait_cstr(from), *b = krait_cstr(to);
    int code = rename(a, b) == 0 ? 0 : errno;
    krait_free(a);
    krait_free(b);
    return code ? krait_disk_failed(code) : krait_string_new();
}

/* Until it is on the disk itself, not in a memory of the disk. */
static int krait_disk_sync(int fd) {
#ifdef F_FULLFSYNC
    /* Not every disk can do that. */
    if (fcntl(fd, F_FULLFSYNC) == 0) return 0;
#endif
    return fsync(fd);
}

static int krait_disk_write(int fd, const char* p, int64_t n) {
    while (n > 0) {
        ssize_t done = write(fd, p, (size_t)(n < 1 << 30 ? n : 1 << 30));
        if (done < 0 && errno == EINTR) continue;
        if (done < 0) return errno;
        p += done;
        n -= done;
    }
    return 0;
}

static int krait_disk_pour(int from, int to) {
    enum { ROOM = 1 << 18 };
    char* room = (char*)krait_malloc(ROOM);
    if (!room) krait_no_memory();
    int code = 0;
    while (!code) {
        ssize_t n = read(from, room, ROOM);
        if (n < 0 && errno == EINTR) continue;
        if (n < 0) code = errno;
        if (n <= 0) break;
        code = krait_disk_write(to, room, n);
    }
    krait_free(room);
    return code;
}

/* Puts `bytes`, or what is in the open file `from`, into a new file next to `path`, and moves that into its place. So the
   name has either what was there before or all of the new, whatever ends the program. A file that was there keeps its
   rights, and a link still leads to it. A new one has those of `mode`, and with `is_own` it is only for the user. */
static krait_string krait_disk_put(krait_str path, int from, krait_str bytes, int mode, bool is_own) {
    char *p = krait_cstr(path), *real = realpath(p, NULL);
    const char* at = real ? real : p;
    struct stat st;
    bool is_there = stat(at, &st) == 0;
    const char* why = is_there && !S_ISREG(st.st_mode) && !S_ISDIR(st.st_mode) ? "it is no file on a disk" : NULL;
    int code = is_there && S_ISDIR(st.st_mode) ? EISDIR : 0, fd = -1;
    const char* slash = strrchr(at, '/');
    int64_t folder = slash ? slash - at + 1 : 0;
    char* fresh = (char*)krait_malloc((size_t)folder + 64);
    if (!fresh) krait_no_memory();
    krait_copy(fresh, at, (size_t)folder);
    if (is_own) mode = 0600;
    else if (is_there) mode = (int)(st.st_mode & 0777);
    for (int i = 0; fd < 0 && !code && !why; i++) {
        snprintf(fresh + folder, 64, ".krait-%lld-%d", (long long)getpid(), i);
        fd = open(fresh, O_WRONLY | O_CREAT | O_EXCL | O_CLOEXEC, is_there ? 0600 : mode);
        if (fd < 0 && errno != EEXIST) code = errno;
    }
    if (fd >= 0) {
        code = from >= 0 ? krait_disk_pour(from, fd) : krait_disk_write(fd, bytes.ptr, bytes.len);
#ifndef __wasi__
        if (!code && is_there && fchmod(fd, (mode_t)mode) != 0) code = errno;
#endif
        /* A copy can be made again. */
        if (!code && from < 0 && krait_disk_sync(fd) != 0) code = errno;
        if (close(fd) != 0 && !code) code = errno;
        if (!code && rename(fresh, at) != 0) code = errno;
        if (code) unlink(fresh);
    }
    if (fd >= 0 && !code && from < 0) {
        /* The new name is in the folder. Where a folder cannot be opened, the system does it when it likes. */
        fresh[folder ? folder : 1] = 0;
        if (!folder) fresh[0] = '.';
        int dir = open(fresh, O_RDONLY | O_CLOEXEC);
        if (dir >= 0) { krait_disk_sync(dir); close(dir); }
    }
    krait_free(fresh);
    krait_free(p);
    free(real);
    return why ? krait_disk_says(why) : code ? krait_disk_failed(code) : krait_string_new();
}

static krait_string krait_disk_replace(krait_str path, krait_str bytes, bool is_own) {
    if (!krait_disk_is_name(path)) return krait_disk_says(krait_disk_no_name);
    return krait_disk_put(path, -1, bytes, 0666, is_own);
}

static krait_string krait_disk_copy(krait_str from, krait_str to) {
    if (!krait_disk_is_name(from) || !krait_disk_is_name(to)) return krait_disk_says(krait_disk_no_name);
    char* p = krait_cstr(from);
    int fd = open(p, O_RDONLY | O_CLOEXEC);
    int code = fd < 0 ? errno : 0;
    krait_free(p);
    if (fd < 0) return krait_disk_failed(code);
    struct stat st;
    krait_str none = { "", 0 };
    krait_string why = fstat(fd, &st) != 0 ? krait_disk_failed(errno) : S_ISDIR(st.st_mode) ? krait_disk_failed(EISDIR) : krait_disk_put(to, fd, none, (int)(st.st_mode & 0777), false);
    close(fd);
    return why;
}

/* In ms since 1970, or -1 for what is not there. */
static int64_t krait_disk_modified(krait_str path) {
    if (!krait_disk_is_name(path)) return -1;
    char* p = krait_cstr(path);
    struct stat st;
    int rc = stat(p, &st);
    krait_free(p);
    if (rc != 0) return -1;
#ifdef __APPLE__
    struct timespec t = st.st_mtimespec;
#else
    struct timespec t = st.st_mtim;
#endif
    return (int64_t)t.tv_sec * 1000 + t.tv_nsec / 1000000;
}

/* All of a file. `krait_disk_why` says at once whether that went well: another task cannot come in between. */
static KRAIT_PER_THREAD int krait_disk_code;
static krait_string krait_disk_why(void) { return krait_disk_code ? krait_disk_failed(krait_disk_code) : krait_string_new(); }
static krait_string krait_disk_read(krait_str path) {
    krait_disk_code = krait_disk_is_name(path) ? 0 : EINVAL;
    if (krait_disk_code) return krait_string_new();
    char* p = krait_cstr(path);
    FILE* f = fopen(p, "rb");
    if (!f) krait_disk_code = errno;
    krait_free(p);
    if (!f) return krait_string_new();
    setvbuf(f, NULL, _IONBF, 0);
    krait_string s = krait_read_all(f);
    if (ferror(f)) { krait_disk_code = errno; krait_string_drop(s); s = krait_string_new(); }
    fclose(f);
    return s;
}
