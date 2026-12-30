/* Where the files of a bundle are: beside the program, as `krait bundle` puts them. On macOS that is
   `Name.app/Contents/Resources/`, and on Linux `share/ID/` next to `bin/`. Nothing for a program that is not
   in a bundle, and for a page. */
#ifndef __wasi__
#include <limits.h>
#endif
#ifdef __APPLE__
#include <mach-o/dyld.h>
#endif

static krait_string krait_app_folder(krait_str id) {
    (void)id;
#ifndef __wasi__
    char own[PATH_MAX], found[PATH_MAX + 300];
#ifdef __APPLE__
    char given[PATH_MAX];
    uint32_t room = sizeof given;
    if (_NSGetExecutablePath(given, &room) || !realpath(given, own)) return krait_string_new();
#else
    if (!realpath("/proc/self/exe", own)) return krait_string_new();
#endif
    /* The folder of the program, and the one around it. */
    char* end = strrchr(own, '/');
    if (!end) return krait_string_new();
    *end = 0;
    end = strrchr(own, '/');
    if (!end) return krait_string_new();
#ifdef __APPLE__
    if (strcmp(end, "/MacOS") || end - own < 9 || strncmp(end - 9, "/Contents", 9)) return krait_string_new();
    *end = 0;
    int n = snprintf(found, sizeof found, "%s/Resources/", own);
#else
    *end = 0;
    struct stat s;
    if (!id.len || id.len > 255) return krait_string_new();
    int n = snprintf(found, sizeof found, "%s/share/%.*s/", own, (int)id.len, id.ptr);
    if (stat(found, &s) || !S_ISDIR(s.st_mode)) return krait_string_new();
#endif
    return krait_string_from(found, n);
#else
    return krait_string_new();
#endif
}
