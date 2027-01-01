/* Where the files of a bundle are: beside the program, as `saanru bundle` puts them. On macOS that is
   `Name.app/Contents/Resources/`, on iOS `Name.app/files/`, and on Linux `share/ID/` next to `bin/`. Nothing for a
   program that is not in a bundle, and for a page. */
#ifndef __wasi__
#include <limits.h>
#endif
#ifdef __APPLE__
#include <TargetConditionals.h>
#include <mach-o/dyld.h>
#endif

#ifndef __wasi__
/* `Name.app/Contents` on macOS, `Name.app` on iOS, and on Linux the folder with `bin/` and `share/`. */
static bool saanru_app_around(char own[PATH_MAX]) {
#ifdef __APPLE__
    char given[PATH_MAX];
    uint32_t room = sizeof given;
    if (_NSGetExecutablePath(given, &room) || !realpath(given, own)) return false;
#else
    if (!realpath("/proc/self/exe", own)) return false;
#endif
    /* The folder of the program, and the one around it. */
    char* end = strrchr(own, '/');
    if (!end) return false;
    *end = 0;
#if defined(__APPLE__) && TARGET_OS_IPHONE
    return end - own > 4 && !strcmp(end - 4, ".app");
#endif
    end = strrchr(own, '/');
    if (!end) return false;
#ifdef __APPLE__
    if (strcmp(end, "/MacOS") || end - own < 9 || strncmp(end - 9, "/Contents", 9)) return false;
#endif
    *end = 0;
    return true;
}
#endif

static saanru_string saanru_app_folder(saanru_str id) {
    (void)id;
#ifndef __wasi__
    char own[PATH_MAX], found[PATH_MAX + 300];
    if (!saanru_app_around(own)) return saanru_string_new();
#ifdef __APPLE__
    int n = snprintf(found, sizeof found, TARGET_OS_IPHONE ? "%s/files/" : "%s/Resources/", own);
#else
    struct stat s;
    if (!id.len || id.len > 255) return saanru_string_new();
    int n = snprintf(found, sizeof found, "%s/share/%.*s/", own, (int)id.len, id.ptr);
    if (stat(found, &s) || !S_ISDIR(s.st_mode)) return saanru_string_new();
#endif
    return saanru_string_from(found, n);
#else
    return saanru_string_new();
#endif
}

/* Whether `saanru bundle` has put it here. On Linux the desktop has a file about it then. */
static bool saanru_app_is_bundled(saanru_str id) {
    (void)id;
#ifndef __wasi__
    char own[PATH_MAX];
    if (!saanru_app_around(own)) return false;
#ifdef __APPLE__
    return true;
#else
    char found[PATH_MAX + 300];
    struct stat s;
    if (!id.len || id.len > 255) return false;
    snprintf(found, sizeof found, "%s/share/applications/%.*s.desktop", own, (int)id.len, id.ptr);
    return stat(found, &s) == 0;
#endif
#else
    return false;
#endif
}

static bool saanru_app_is_told(void) { return true; }

/* The path from the root on of what is there, or nothing. Links in it stay. */
static saanru_string saanru_app_place(saanru_str path) {
#ifndef __wasi__
    char around[PATH_MAX] = "";
    struct stat s;
    if (!path.len || memchr(path.ptr, 0, (size_t)path.len)) return saanru_string_new();
    char* p = saanru_cstr(path);
    bool is_there = stat(p, &s) == 0 && (*p == '/' || getcwd(around, sizeof around));
    saanru_string all = saanru_string_new();
    if (is_there) {
        size_t n = *p == '/' ? 0 : strlen(around);
        const char* rest = n && !strncmp(p, "./", 2) ? p + 2 : p;
        size_t m = strlen(rest);
        char* whole = (char*)malloc(n + m + 2);
        if (!whole) saanru_no_memory();
        memcpy(whole, around, n);
        if (n) whole[n++] = '/';
        memcpy(whole + n, rest, m);
        all = saanru_string_from(whole, (int64_t)(n + m));
        free(whole);
    }
    saanru_free(p);
    return all;
#else
    (void)path;
    return saanru_string_new();
#endif
}
