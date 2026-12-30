/* POSIX filenames contain every byte except NUL and slash. read_dir separates entries
   with NUL and ends a successful listing with NUL, including the empty listing. */
typedef struct { DIR* dir; char** names; size_t count; } krait_directory;

static void krait_directory_close(krait_directory* d) {
    if (d->dir) closedir(d->dir);
    while (d->count) krait_free(d->names[--d->count]);
    if (d->names) krait_free(d->names);
    d->dir = NULL;
    d->names = NULL;
}

static int krait_directory_compare(const void* a, const void* b) {
    return strcmp(*(const char* const*)a, *(const char* const*)b);
}

static krait_string krait_directory_names(krait_str path, bool packed) {
    if (packed && path.len && memchr(path.ptr, 0, (size_t)path.len)) return krait_string_new();
    char* p = krait_cstr(path);
    krait_directory d KRAIT_OWNER(krait_directory_close) = { opendir(p), NULL, 0 };
    krait_free(p);
    if (!d.dir) return krait_string_new();
    size_t cap = 0;
    bool complete;
    for (;;) {
        errno = 0;
        struct dirent* e = readdir(d.dir);
        if (!e) { complete = errno == 0; break; }
        if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
        if (d.count == cap) {
            if (cap > SIZE_MAX / sizeof(char*) / 2) krait_no_memory();
            cap = cap ? cap * 2 : 16;
            char** more = (char**)krait_malloc(cap * sizeof(char*));
            if (!more) krait_no_memory();
            if (d.names) {
                memcpy(more, d.names, d.count * sizeof(char*));
                krait_free(d.names);
            }
            d.names = more;
        }
        char* name = krait_cstr((krait_str){e->d_name, (int64_t)strlen(e->d_name)});
        d.names[d.count++] = name;
    }
    if (closedir(d.dir) != 0) complete = false;
    d.dir = NULL;
    krait_string out KRAIT_OWNER(krait_drop_string) = krait_string_new();
    if (complete || !packed) {
        if (d.count > 1) qsort(d.names, d.count, sizeof(char*), krait_directory_compare);
        for (size_t i = 0; i < d.count; i++) {
            if (i) krait_string_add(&out, packed ? "" : "\n", 1);
            krait_string_add(&out, d.names[i], (int64_t)strlen(d.names[i]));
        }
        if (packed) krait_string_add(&out, "", 1);
    }
    krait_directory_close(&d);
    krait_string result = out;
    out = krait_string_new();
    return result;
}

static krait_string krait_list_dir(krait_str path) { return krait_directory_names(path, false); }
static krait_string krait_dir_entries(krait_str path) { return krait_directory_names(path, true); }
