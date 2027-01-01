/* A child in its own session. posix_spawn is safe to call in a threaded GUI. */
#define _GNU_SOURCE
#define _DARWIN_C_SOURCE
#include <errno.h>
#include <fcntl.h>
#include <limits.h>
#include <signal.h>
#include <spawn.h>
#include <stdbool.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/ioctl.h>
#include <sys/wait.h>
#include <time.h>
#include <unistd.h>
#ifdef __APPLE__
#include <util.h>
#include <crt_externs.h>
#define CHILD_ENV (*_NSGetEnviron())
#else
#include <pty.h>
extern char **environ;
#define CHILD_ENV environ
#endif

typedef struct { char **argv; size_t count; } Command;
typedef struct { int master, code; pid_t pid; bool eof; } Child;
void *kp_command(void) { return calloc(1, sizeof(Command)); }
void kp_free_command(void *p) {
    Command *cmd = p;
    if (!cmd) return;
    for (size_t i = 0; i < cmd->count; i++) free(cmd->argv[i]);
    free(cmd->argv);
    free(cmd);
}
bool kp_arg(void *p, const char *arg, int64_t size) {
    Command *cmd = p;
    if (!cmd || size < 0 || (size_t)size != strlen(arg)) return false;
    char **next = realloc(cmd->argv, (cmd->count + 2) * sizeof(*next));
    if (!next) return false;
    cmd->argv = next;
    if (!(next[cmd->count] = strdup(arg))) return false;
    next[++cmd->count] = NULL;
    return true;
}
static bool above_stdio(int *fd) {
    if (*fd > 2) return true;
    int next=fcntl(*fd,F_DUPFD_CLOEXEC,3);
    if (next < 0) return false;
    close(*fd);
    *fd=next;
    return true;
}
static bool dimensions(int64_t rows, int64_t cols) {
    return rows >= 1 && rows <= USHRT_MAX && cols >= 1 && cols <= USHRT_MAX;
}
static char **environment(void) {
    char **src = CHILD_ENV;
    size_t count = 0;
    while (src[count]) ++count;
    char **env = calloc(count + 2, sizeof(*env));
    if (!env) return NULL;
    size_t i = 0;
    for (size_t j = 0; j < count; ++j)
        if (strncmp(src[j], "TERM=", 5)) env[i++] = src[j];
    env[i] = (char *)"TERM=xterm-256color";
    return env;
}
void *kp_start(void *command, int64_t rows, int64_t cols, void *why) {
    Command *cmd = command;
    int master = -1, slave = -1, err = EINVAL;
    Child *child = NULL;
    char name[PATH_MAX];
    posix_spawnattr_t attr;
    posix_spawn_file_actions_t actions;
    bool attributes = false, files = false;
    char **env = NULL;
    if (!cmd || !cmd->count || !dimensions(rows,cols)) goto failed;
    struct winsize size = { .ws_row=(unsigned short)rows, .ws_col=(unsigned short)cols };
    if (openpty(&master,&slave,NULL,NULL,&size) < 0) { err=errno; goto failed; }
    if ((err = ttyname_r(slave,name,sizeof(name))) != 0) goto failed;
    /* Avoid collisions with a caller that has closed a standard descriptor. */
    if (!above_stdio(&master) || !above_stdio(&slave)) { err=errno; goto failed; }
    if (fcntl(master,F_SETFD,FD_CLOEXEC) < 0 || fcntl(slave,F_SETFD,FD_CLOEXEC) < 0 ||
        fcntl(master,F_SETFL,O_NONBLOCK) < 0) { err=errno; goto failed; }
    if ((err=posix_spawnattr_init(&attr))) goto failed;
    attributes = true;
    if ((err=posix_spawn_file_actions_init(&actions))) goto failed;
    files = true;
    sigset_t defaults, empty;
    sigemptyset(&empty);
    sigfillset(&defaults);
    short flags = POSIX_SPAWN_SETSID | POSIX_SPAWN_SETSIGDEF | POSIX_SPAWN_SETSIGMASK;
#ifdef __APPLE__
    flags |= POSIX_SPAWN_CLOEXEC_DEFAULT;
#endif
    if ((err=posix_spawnattr_setflags(&attr, flags)) ||
        (err=posix_spawnattr_setsigdefault(&attr, &defaults)) ||
        (err=posix_spawnattr_setsigmask(&attr, &empty)) ||
        (err=posix_spawn_file_actions_addopen(&actions,0,name,O_RDWR,0)) ||
        (err=posix_spawn_file_actions_adddup2(&actions,0,1)) ||
        (err=posix_spawn_file_actions_adddup2(&actions,0,2))) goto failed;
#ifdef __GLIBC__
#if __GLIBC_PREREQ(2,34)
    if ((err=posix_spawn_file_actions_addclosefrom_np(&actions,3))) goto failed;
#endif
#endif
    child = calloc(1,sizeof(*child));
    env = environment();
    if (!child || !env) { err=ENOMEM; goto failed; }
    err=posix_spawnp(&child->pid,cmd->argv[0],&actions,&attr,cmd->argv,env);
    if (err) goto failed;
    child->master = master;
    child->code = -1;
    master = -1;
failed:
    if (files) posix_spawn_file_actions_destroy(&actions);
    if (attributes) posix_spawnattr_destroy(&attr);
    free(env);
    if (master >= 0) close(master);
    if (slave >= 0) close(slave);
    if (err) { snprintf(why,256,"%s",strerror(err)); free(child); return NULL; }
    return child;
}
int64_t kp_read(void *p, void *buf, int64_t cap) {
    Child *c = p;
    if (c->eof || cap < 1) return 0;
    ssize_t n;
    do n=read(c->master,buf,(size_t)cap); while (n < 0 && errno == EINTR);
    if (n > 0) return n;
    if (n < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) return 0;
    c->eof = true;
    return n < 0 && errno != EIO ? -1 : 0;
}
int64_t kp_write(void *p,const char *text,int64_t n) {
    Child *c=p;
    if (n < 0 || c->eof) return -1;
    ssize_t written;
    do written=write(c->master,text,(size_t)n); while (written < 0 && errno == EINTR);
    if (written < 0 && (errno == EAGAIN || errno == EWOULDBLOCK)) return 0;
    return written;
}
bool kp_resize(void *p,int64_t rows,int64_t cols) {
    Child *c=p;
    if (!dimensions(rows,cols)) return false;
    struct winsize w={.ws_row=(unsigned short)rows,.ws_col=(unsigned short)cols};
    return ioctl(c->master,TIOCSWINSZ,&w) == 0;
}
static void reaped(Child *c,int stat) {
    c->code = WIFEXITED(stat) ? WEXITSTATUS(stat) : 128 + WTERMSIG(stat);
    c->pid = 0;
}
int64_t kp_status(void *p) {
    Child *c=p;
    if (c->pid) {
        int stat;
        pid_t got;
        do got=waitpid(c->pid,&stat,WNOHANG); while (got < 0 && errno == EINTR);
        if (got > 0) reaped(c,stat);
        if (got < 0 && errno == ECHILD) { c->pid = 0; c->code = 255; }
    }
    return c->code;
}
bool kp_eof(void *p) { return ((Child*)p)->eof; }
void kp_drop(void *p) {
    Child *c=p;
    if (!c) return;
    if (kp_status(c) < 0) {
        /* Closing the master hangs up the foreground job. Reap the direct
           child even when it ignores the hangup. Never signal a reaped pid. */
        kill(-c->pid,SIGHUP);
        close(c->master);
        c->master = -1;
        struct timespec pause={ .tv_nsec=5000000 };
        for (int i=0; i<20 && kp_status(c)<0; ++i) nanosleep(&pause,NULL);
        if (c->pid) {
            kill(-c->pid,SIGKILL);
            int status;
            while (waitpid(c->pid,&status,0) < 0 && errno == EINTR) {}
        }
    }
    if (c->master >= 0) close(c->master);
    free(c);
}
