/* What the user starts of a program that uses JavaScript: it has the program in it, an addon
   for Node.js, and becomes a `node` that loads that. */
#ifndef _GNU_SOURCE
#define _GNU_SOURCE     /* `-std=c11` hides `syscall`, `setenv` and `mkstemps` otherwise */
#endif
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <unistd.h>
#ifdef __linux__
#include <sys/syscall.h>
#else
#include <dirent.h>
#include <sys/mman.h>
#include <sys/stat.h>
#include <sys/time.h>
#include <time.h>
#endif
#ifndef SAANRU_JS_NODE
#define SAANRU_JS_NODE ""
#endif
#ifdef __APPLE__
#define SAANRU_ADDON_IN ".section __TEXT,__const\n"
#define SAANRU_ADDON_NAME(name) "_" name
#else
#define SAANRU_ADDON_IN ".section .rodata\n"
#define SAANRU_ADDON_NAME(name) name
#endif
__asm__(SAANRU_ADDON_IN ".globl " SAANRU_ADDON_NAME("saanru_addon") "\n.p2align 4\n" SAANRU_ADDON_NAME("saanru_addon") ":\n.incbin \"" SAANRU_LAUNCHER "\"\n"
    ".globl " SAANRU_ADDON_NAME("saanru_addon_end") "\n" SAANRU_ADDON_NAME("saanru_addon_end") ":\n.byte 0\n.text\n");
extern const char saanru_addon[], saanru_addon_end[];

__attribute__((noreturn)) static void saanru_launch_failed(const char* what) {
    fprintf(stderr, "error: cannot start the program: %s: %s\n", what, strerror(errno));
    exit(1);
}
static int saanru_launch_write(int fd) {
    for (const char* p = saanru_addon; p < saanru_addon_end;) {
        ssize_t n = write(fd, p, (size_t)(saanru_addon_end - p));
        if (n < 0 && errno == EINTR) continue;
        if (n <= 0) return 0;
        p += n;
    }
    return 1;
}
#ifndef __linux__
/* The system looks at a program for longer than it runs when it sees it for the first time,
   so the addon stays in the cache of the user. False when that cannot be. */
static int saanru_launch_kept(char* path, size_t room) {
    const char *cache = getenv("SAANRU_CACHE"), *home = getenv("HOME");
    char dir[3000], temp[4100];
    size_t size = (size_t)(saanru_addon_end - saanru_addon);
    if (cache && *cache) snprintf(dir, sizeof dir, "%s", cache);
    else if (home && *home) snprintf(dir, sizeof dir, "%s/Library/Caches/saanru", home);
    else return 0;
    mkdir(dir, 0700);
    size_t end = strlen(dir);
    snprintf(dir + end, sizeof dir - end, "/addons");
    mkdir(dir, 0700);
    unsigned long long hash = 14695981039346656037ull, word;
    for (size_t i = 0; i + 8 <= size; i += 8) { memcpy(&word, saanru_addon + i, 8); hash = (hash ^ word) * 1099511628211ull; }
    snprintf(path, room, "%s/%016llx.node", dir, hash);
    int fd = open(path, O_RDONLY | O_CLOEXEC);
    struct stat st;
    if (fd >= 0 && fstat(fd, &st) == 0 && st.st_uid == geteuid() && (size_t)st.st_size == size) {
        void* have = mmap(NULL, size, PROT_READ, MAP_PRIVATE, fd, 0);
        int same = have != MAP_FAILED && memcmp(have, saanru_addon, size) == 0;
        if (have != MAP_FAILED) munmap(have, size);
        if (same) { utimes(path, NULL); close(fd); return 1; }
    }
    if (fd >= 0) close(fd);
    snprintf(temp, sizeof temp, "%s/XXXXXX", dir);
    fd = mkstemp(temp);
    if (fd < 0) return 0;
    int ok = saanru_launch_write(fd) && close(fd) == 0 && rename(temp, path) == 0;
    if (!ok) unlink(temp);
    /* Those that nothing has used for a week go. */
    DIR* all = opendir(dir);
    for (struct dirent* e; all && (e = readdir(all));) {
        char old[4100];
        snprintf(old, sizeof old, "%s/%s", dir, e->d_name);
        if (e->d_name[0] != '.' && stat(old, &st) == 0 && time(NULL) - st.st_mtime > 7 * 86400) unlink(old);
    }
    if (all) closedir(all);
    return ok;
}
#endif
/* A file with the addon, whose name goes to `path`. */
static void saanru_launch_file(char* path, size_t room) {
    int fd = -1;
#ifndef __linux__
    if (saanru_launch_kept(path, room)) return;
#elif defined(SYS_memfd_create)
    /* In memory, since the usual folder may not allow programs. The kernel wants to be told
       that this is one, or does not know the word yet. */
    fd = (int)syscall(SYS_memfd_create, "saanru", 0x10u);
    if (fd < 0) fd = (int)syscall(SYS_memfd_create, "saanru", 0u);
    if (fd >= 0) snprintf(path, room, "/proc/self/fd/%d", fd);
#endif
    if (fd < 0) {
        const char* dir = getenv("TMPDIR");
        snprintf(path, room, "%s/saanru-XXXXXX.node", dir && *dir ? dir : "/tmp");
        fd = mkstemps(path, 5);
        if (fd < 0) saanru_launch_failed("no temporary file");
        fcntl(fd, F_SETFD, FD_CLOEXEC);
        setenv("SAANRU_ADDON_ONCE", "1", 1);
    }
    if (!saanru_launch_write(fd)) saanru_launch_failed(path);
}
__attribute__((noreturn)) static void saanru_launch(int argc, char** argv) {
    char path[4200];
    saanru_launch_file(path, sizeof path);
    setenv("SAANRU_ADDON", path, 1);
    char** args = (char**)calloc((size_t)argc + 5, sizeof(char*));
    if (!args) saanru_launch_failed("no memory");
    int n = 0;
    args[n++] = argc ? argv[0] : "saanru";
    args[n++] = "-e";
    args[n++] = "(m => { process.dlopen(m, process.env.SAANRU_ADDON); m.exports() })({ exports: {} })";
    args[n++] = "--";
    for (int i = 1; i < argc; i++) args[n++] = argv[i];
    const char* node = getenv("SAANRU_NODE");
    if (node && *node) {
        execvp(node, args);
    } else {
        node = SAANRU_JS_NODE;
        if (*node) execv(node, args);
        execvp("node", args);
    }
    int why = errno;
    if (getenv("SAANRU_ADDON_ONCE")) unlink(path);
    fprintf(stderr, "error: cannot start Node.js, which this program needs: %s; install version 20.12 or newer, or set SAANRU_NODE to one\n", strerror(why));
    exit(1);
}
