/* POSIX filenames contain every byte except NUL and slash. read_dir separates entries
   with NUL and ends a successful listing with NUL, including the empty listing. */
typedef struct { DIR* dir; char** names; size_t count; } saanru_directory;

static void saanru_directory_close(saanru_directory* d) {
    if (d->dir) closedir(d->dir);
    while (d->count) saanru_free(d->names[--d->count]);
    if (d->names) saanru_free(d->names);
    d->dir = NULL;
    d->names = NULL;
}

static int saanru_directory_compare(const void* a, const void* b) {
    return strcmp(*(const char* const*)a, *(const char* const*)b);
}

static saanru_string saanru_directory_names(saanru_str path, bool packed) {
    if (packed && path.len && memchr(path.ptr, 0, (size_t)path.len)) return saanru_string_new();
    char* p = saanru_cstr(path);
    saanru_directory d SAANRU_OWNER(saanru_directory_close) = { opendir(p), NULL, 0 };
    saanru_free(p);
    if (!d.dir) return saanru_string_new();
    size_t cap = 0;
    bool complete;
    for (;;) {
        errno = 0;
        struct dirent* e = readdir(d.dir);
        if (!e) { complete = errno == 0; break; }
        if (!strcmp(e->d_name, ".") || !strcmp(e->d_name, "..")) continue;
        if (d.count == cap) {
            if (cap > SIZE_MAX / sizeof(char*) / 2) saanru_no_memory();
            cap = cap ? cap * 2 : 16;
            char** more = (char**)saanru_malloc(cap * sizeof(char*));
            if (!more) saanru_no_memory();
            if (d.names) {
                memcpy(more, d.names, d.count * sizeof(char*));
                saanru_free(d.names);
            }
            d.names = more;
        }
        char* name = saanru_cstr((saanru_str){e->d_name, (int64_t)strlen(e->d_name)});
        d.names[d.count++] = name;
    }
    if (closedir(d.dir) != 0) complete = false;
    d.dir = NULL;
    saanru_string out SAANRU_OWNER(saanru_drop_string) = saanru_string_new();
    if (complete || !packed) {
        if (d.count > 1) qsort(d.names, d.count, sizeof(char*), saanru_directory_compare);
        for (size_t i = 0; i < d.count; i++) {
            if (i) saanru_string_add(&out, packed ? "" : "\n", 1);
            saanru_string_add(&out, d.names[i], (int64_t)strlen(d.names[i]));
        }
        if (packed) saanru_string_add(&out, "", 1);
    }
    saanru_directory_close(&d);
    saanru_string result = out;
    out = saanru_string_new();
    return result;
}

static saanru_string saanru_list_dir(saanru_str path) { return saanru_directory_names(path, false); }
static saanru_string saanru_dir_entries(saanru_str path) { return saanru_directory_names(path, true); }
