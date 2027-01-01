/* Tasks. Each runs on a stack of its own, and those of a thread take turns: one that has to
   wait gives way to the next that can go on. When none can, the thread sleeps until a
   descriptor is ready, a timer ends or another thread calls. Nothing here is shared between
   threads but `saanru_task_call`, and the list of what `port.c` has rung for. */
#include <fcntl.h>
#include <pthread.h>
#if defined(__wasi__) && !defined(SAANRU_UNWINDS)
/* Nothing catches an error in these programs, so none has to stop in the middle of a stack. */
typedef int jmp_buf[1];
#define _setjmp(b) ((void)(b), 0)
#define _longjmp(b, n) ((void)(b), abort())
typedef int sig_atomic_t;
#elif defined(__wasi__)
/* There a jump is an exception of WebAssembly. What a `SAANRU_OWNER` has is given back where it comes past. */
#include <setjmp.h>
typedef int sig_atomic_t;
#else
#include <setjmp.h>
#include <signal.h>
#include <sys/mman.h>
#endif
#ifdef __wasi__
#elif defined(__linux__)
#include <sys/epoll.h>
#include <sys/eventfd.h>
#else
#include <sys/event.h>
#endif
#if defined(SAANRU_NO_STACK_GUARD) && !defined(__wasi__)
#define SAANRU_FIBERS 1              /* a sanitizer has to be told of each stack */
#include <sanitizer/asan_interface.h>
#ifdef __linux__
/* What a task holds that still waits at the end is not lost. */
void __lsan_register_root_region(const void*, size_t) __attribute__((weak));
void __lsan_unregister_root_region(const void*, size_t) __attribute__((weak));
#define SAANRU_STACK_SEEN(is, t) do { if (__lsan_##is##_root_region) __lsan_##is##_root_region((t)->stack + SAANRU_TASK_GUARD, (t)->size); } while (0)
#else
#define SAANRU_STACK_SEEN(is, t)
#endif
#endif
#if defined(SAANRU_UNWINDS) && !defined(__wasi__)
#define SAANRU_WALKS 1               /* the system leaves one function after the other */
#include <unwind.h>
#endif

#undef SAANRU_THREAD_END
#define SAANRU_THREAD_END() saanru_loop_end()

#ifdef __wasi__
/* Only what has an address is on it: the page keeps the rest. It is part of the memory of the program, but
   what no task ever used of that takes none. Functions look where it ends, but those of the C library do not:
   these have the guard, see `saanru_web_floor`. */
#define SAANRU_TASK_STACK (((size_t)1 << 18) - SAANRU_WEB_MARGIN)
#define SAANRU_TASK_GUARD SAANRU_WEB_MARGIN
#endif
#ifndef SAANRU_TASK_STACK
#define SAANRU_TASK_STACK ((size_t)1 << 20)
#endif
/* Wide, because a large local array can step over a single page. Only pages in use take memory. */
#ifndef SAANRU_TASK_GUARD
#define SAANRU_TASK_GUARD ((size_t)1 << 20)
#endif
#define SAANRU_TASK_SPARE 256

typedef struct { struct saanru_task *first, *last; } saanru_queue;
/* A thread that uses variables of the function that started it. */
typedef struct saanru_lent { struct saanru_lent* next; pthread_t thread; } saanru_lent;
/* A run-time error on its way up the stack: see `saanru_task_stop`. */
typedef struct saanru_leaving saanru_leaving;

typedef struct saanru_task {
    int64_t owners;                 /* handles, and one more until it ends */
    void* sp;                       /* where it goes on */
    char* stack;                    /* NULL for the stack that the thread came with */
    saanru_unit (*run)(void*);
    void* env;
    void (*drop)(void*);
    saanru_queue* in;                /* the one it is in, if any, between these two: */
    struct saanru_task *next, *prev;
    saanru_queue awaiting;           /* the tasks that wait for its end */
    int64_t until;                  /* when it stops waiting, in ns */
    int64_t timer;                  /* its place among the timers, or -1 */
    bool done, late, lends;
    bool reading, input_cancelled;  /* only the addressed task leaves its input wait, and its attempts */
    bool attempt;                   /* the task that started it waits in an `attempt` for its end */
    bool held;                      /* it can go on, but its stack is in use: see `host` */
    bool guarded;                   /* a run-time error ends only this task */
    const char *kind, *fn;          /* and these say which one it was, if `error` is not NULL */
    char* error;
    int at;
    saanru_leaving* leaving;         /* the last one that is not where it goes yet */
    jmp_buf* rescue;                /* where such an error goes that cannot end this stack */
    const char* floor;              /* it leaves what is below this on the stack, */
    saanru_lent *threads, *kept;     /* and these threads use that, down to `kept` */
    void (*failed)(struct saanru_task* t); /* to be told of it before the task ends */
    struct saanru_task *lender;      /* whose variables it may use, */
    struct saanru_task *kids;        /* those that may use its own, linked through: */
    struct saanru_task *older, *younger;
    bool ending;                    /* it failed, and waits for these to stop */
    bool doomed;                    /* its lender failed */
    bool stuck;                     /* no task can go on, and it is the one to say so */
    bool called;                    /* it has left a line because it is its turn */
    struct saanru_task *inner, *outer; /* among the attempts that run: those that began later and before */
    bool away;                      /* something else works for it, and knows its stack */
    unsigned char* bell;            /* the future of Rust that it waits for: see `saanru_rust_rest` */
    size_t size;                    /* of the stack, after its guard */
#ifdef SAANRU_FIBERS
    void* fake;
    const void* bottom;
#endif
} saanru_task;

/* A descriptor that tasks wait for. The system tells once that it became ready. `ready`
   remembers that, until who uses it finds out that it would block again. */
typedef struct saanru_watch {
    int fd;
    int known, ready;               /* bits: 1 to read, 2 to write */
    int registration_error;         /* refused by epoll or kqueue, not a socket's SO_ERROR */
    bool ended;                     /* the other side is gone: reading no longer blocks */
    saanru_queue waiting[2];
    saanru_task* connecting;         /* one task waiting for several private writable sockets */
} saanru_watch;

typedef struct saanru_loop {
    /* The stack that the thread came with. Other languages and their event loops know only
       that one, so tasks have things done there: see `saanru_task_on_thread`. What is below
       that on the stack may be waiting itself, so each such job has a name of its own, and
       `host` is the topmost one. The others cannot go on before it is gone. */
    saanru_task main;
    saanru_task* host;
    saanru_task* now;
    saanru_queue ready;              /* those that can go on */
    saanru_task* attempts;           /* the last one that has begun and not ended */
    saanru_task* ended;              /* its stack is free as soon as another one is in use */
    saanru_task** timers;            /* a heap: the first one ends first */
    int64_t timer_count, timer_room;
    char* spare;                    /* stacks without a task */
    int spare_count;
    int turns;
    int64_t watching;               /* tasks that wait for a descriptor */
    int64_t calling;                /* tasks that wait for another thread */
    int64_t asking;                 /* tasks that wait for input: see `saanru_input_rest` */
    int poll, bell;
    void (*job)(void*);             /* to do on the thread's own stack, for the task `for_task` */
    void* job_arg;
    saanru_task* for_task;
    bool hosted;                    /* the thread's own stack belongs to another event loop */
    pthread_mutex_t lock;
    saanru_task* called;             /* by other threads, linked through `next`, the last one first */
    struct saanru_port_end* rung;    /* the same for ports: see `port.c` */
    struct saanru_port_end* ears;    /* the ports where tasks wait */
    int streak;                     /* values out of ports that nobody had to wait for */
#ifdef __wasi__
    double breath;                  /* when the page had its last turn, in ms */
    double looked;                  /* when somebody asked for the time, */
    int turned, unseen;             /* so many turns before the next time, and how many are left */
#endif
#if !defined(__linux__) && !defined(__wasi__)
    struct kevent changes[64];      /* told to the system with the next question */
    int change_count;
#endif
} saanru_loop;
static _Thread_local saanru_loop* saanru_here;
/* For the runtimes of other languages, which come later in the file. */
static void (*saanru_task_forks)(int when);          /* before `fork` 0, after it 1, and 2 in the child */
static volatile sig_atomic_t saanru_task_told;       /* a signal said to end: nothing else keeps the program */

static int64_t saanru_task_now(void) {
#ifdef CLOCK_UPTIME_RAW
    clockid_t clock = CLOCK_UPTIME_RAW;
#else
    clockid_t clock = CLOCK_MONOTONIC;
#endif
    struct timespec ts = { 0, 0 };
    clock_gettime(clock, &ts);
    return (int64_t)ts.tv_sec * 1000000000 + (int64_t)ts.tv_nsec;
}

/* In `ms` from now, or in 285 years if that is earlier. */
static int64_t saanru_task_after(int64_t ms) {
    const int64_t most = INT64_C(9000000000000);
    return saanru_task_now() + (ms < most ? ms : most) * 1000000;
}

/* ---- One stack to another. What a function may expect to find again after a call is kept
   on the stack that is left. */
#define SAANRU_SWITCH SAANRU_TEXT(__USER_LABEL_PREFIX__) "saanru_task_switch"
#ifdef __APPLE__
#define SAANRU_SWITCH_HEAD ".text\n.p2align 4\n.globl " SAANRU_SWITCH "\n.private_extern " SAANRU_SWITCH "\n" SAANRU_SWITCH ":\n"
#else
#define SAANRU_SWITCH_HEAD ".text\n.p2align 4\n.globl " SAANRU_SWITCH "\n.hidden " SAANRU_SWITCH "\n.type " SAANRU_SWITCH ", %function\n" SAANRU_SWITCH ":\n"
#endif
#if defined(__wasi__)
/* The page keeps the stacks: one that calls `saanru_web_switch` goes on when another one names it. Only
   where C has its variables with an address is up to us. The name is twice a number, that of the thread's own
   stack is 0, and one more for a stack that has yet to begin. The page has a table of them, so they are used again. */
__attribute__((import_module("saanru_web"), import_name("switch"))) void saanru_web_switch(uintptr_t from, uintptr_t to);
static uintptr_t saanru_web_next;    /* who goes on after a stack that has ended */
static uintptr_t *saanru_web_names;  /* that nobody has, */
static int saanru_web_unused, saanru_web_named; /* so many, of so many */
/* A stack from `malloc` has its name where it ends. */
static char* saanru_web_stack(size_t size) {
    char* stack = (char*)malloc(size);
    if (!stack) return NULL;
    if (saanru_web_unused) *(uintptr_t*)stack = saanru_web_names[--saanru_web_unused];
    else {
        /* With room for all of them, giving one back cannot fail. */
        if ((saanru_web_named & (saanru_web_named + 1)) == 0) {
            saanru_web_names = (uintptr_t*)realloc(saanru_web_names, (size_t)(2 * saanru_web_named + 1) * sizeof *saanru_web_names);
            if (!saanru_web_names) saanru_no_memory();
        }
        *(uintptr_t*)stack = 2 * (uintptr_t)++saanru_web_named;
    }
    return stack;
}
static void saanru_task_entry(void);
/* A new stack, until it ends. */
__attribute__((noinline)) static void saanru_web_run(void) { saanru_task_entry(); }
#elif defined(__aarch64__)
__asm__(SAANRU_SWITCH_HEAD
    "sub sp, sp, #160\n"
    "stp x19, x20, [sp]\n stp x21, x22, [sp, #16]\n stp x23, x24, [sp, #32]\n"
    "stp x25, x26, [sp, #48]\n stp x27, x28, [sp, #64]\n stp x29, x30, [sp, #80]\n"
    "stp d8, d9, [sp, #96]\n stp d10, d11, [sp, #112]\n stp d12, d13, [sp, #128]\n stp d14, d15, [sp, #144]\n"
    "mov x9, sp\n str x9, [x0]\n mov sp, x1\n"
    "ldp x19, x20, [sp]\n ldp x21, x22, [sp, #16]\n ldp x23, x24, [sp, #32]\n"
    "ldp x25, x26, [sp, #48]\n ldp x27, x28, [sp, #64]\n ldp x29, x30, [sp, #80]\n"
    "ldp d8, d9, [sp, #96]\n ldp d10, d11, [sp, #112]\n ldp d12, d13, [sp, #128]\n ldp d14, d15, [sp, #144]\n"
    "add sp, sp, #160\n ret\n");
static void* saanru_task_fresh(char* top, void (*entry)(void)) {
    void** sp = (void**)(top - 160);
    memset(sp, 0, 160);
    sp[11] = (void*)entry;
    return sp;
}
#elif defined(__x86_64__)
__asm__(SAANRU_SWITCH_HEAD
    "pushq %rbp\n pushq %rbx\n pushq %r12\n pushq %r13\n pushq %r14\n pushq %r15\n"
    "movq %rsp, (%rdi)\n movq %rsi, %rsp\n"
    "popq %r15\n popq %r14\n popq %r13\n popq %r12\n popq %rbx\n popq %rbp\n ret\n");
static void* saanru_task_fresh(char* top, void (*entry)(void)) {
    /* A function finds its return address right below a multiple of 16. */
    void** sp = (void**)(top - 64);
    memset(sp, 0, 64);
    sp[6] = (void*)entry;
    return sp;
}
#else
#error "tasks need an arm64 or x86-64 processor"
#endif
#ifdef __wasi__
/* Not a call: that would take its variables from the other stack, but look where this one ends. */
__attribute__((always_inline)) static inline void saanru_web_begin(void) {
    const saanru_task* t = saanru_here->now;
    if (t->stack) saanru_web_bounds(t->stack + SAANRU_TASK_GUARD, t->size);
    else saanru_web_first();
}
static void saanru_task_switch(void** from, void* to) {
    void* top;
    uintptr_t me = (uintptr_t)*from & ~(uintptr_t)1;
    SAANRU_WEB_TOP(top);
    *from = (void*)me;
    saanru_web_switch(me, (uintptr_t)to);
    saanru_web_begin();
    SAANRU_WEB_SET_TOP(top);
}
__attribute__((export_name("saanru_web_enter"))) uintptr_t saanru_web_enter(void) {
    const saanru_task* t = saanru_here->now;
    saanru_web_begin();
    SAANRU_WEB_SET_TOP(t->stack + SAANRU_TASK_GUARD + t->size);
    saanru_web_run();
    return saanru_web_next;
}
#else
void saanru_task_switch(void** from, void* to) __attribute__((visibility("hidden")));
#endif
static void saanru_stack_back(void* stack, size_t size) {
#ifdef __wasi__
    (void)size;
    saanru_web_names[saanru_web_unused++] = *(uintptr_t*)stack;
    free(stack);
#else
    munmap(stack, size);
#endif
}

/* ---- The loop of a thread. */
#ifndef SAANRU_NO_STACK_GUARD
/* Whether a fault at `at` comes from a task that ran out of stack. */
static bool saanru_task_fault(uintptr_t at) {
    saanru_loop* l = saanru_here;
    uintptr_t stack = l ? (uintptr_t)l->now->stack : 0;
    return stack && at >= stack && at - stack < SAANRU_TASK_GUARD;
}
static bool (*saanru_fault_in_task)(uintptr_t at) = saanru_task_fault;
#endif

#ifdef SAANRU_PORTS
static bool saanru_ports_rung(saanru_loop* l), saanru_ports_hear(saanru_loop* l);
static int saanru_ports_stir(saanru_loop* l);
static void saanru_ports_end(saanru_loop* l, bool forked);
#else
#define saanru_ports_rung(l) false
#define saanru_ports_hear(l) false
#define saanru_ports_stir(l) 0
#define saanru_ports_end(l, forked) ((void)0)
#endif
static void saanru_task_fail(const char* kind, const char* fn, const char* msg, int at);
#ifndef __cplusplus
static void (*saanru_fail_in_task)(const char* kind, const char* fn, const char* msg, int at) = saanru_task_fail;
#endif
static saanru_loop* saanru_loop_get(void) {
    saanru_loop* l = saanru_here;
    if (l) return l;
    l = (saanru_loop*)calloc(1, sizeof *l);
    if (!l) saanru_no_memory();
    l->host = l->now = &l->main;
    l->main.timer = -1;
    l->poll = l->bell = -1;
#ifdef __cplusplus
    saanru_fail_in_task = saanru_task_fail;
#endif
#ifdef __wasi__
    l->breath = l->looked = saanru_web_now();
#endif
    pthread_mutex_init(&l->lock, NULL);
#ifndef SAANRU_NO_STACK_GUARD
    saanru_fault_stack();
#endif
    return saanru_here = l;
}

/* A new process after `fork` has only the task that called it, which cannot use the queue of
   the old one. */
static void saanru_loop_forked(void) {
    saanru_loop* old = saanru_here;
    if (!old) return;
    saanru_here = NULL;
#ifdef __linux__
    if (old->poll >= 0) close(old->poll);
    if (old->bell >= 0) close(old->bell);
#endif
    saanru_ports_end(old, true);
}

/* The end of a thread: what its loop has goes back. */
static void saanru_loop_end(void) {
    saanru_loop* l = saanru_here;
    if (!l) return;
    saanru_ports_end(l, false);
    saanru_here = NULL;
    while (l->spare) {
        char* stack = l->spare;
        l->spare = *(char**)(stack + SAANRU_TASK_GUARD + SAANRU_TASK_STACK - sizeof(char*));
        saanru_stack_back(stack, SAANRU_TASK_GUARD + SAANRU_TASK_STACK);
    }
    if (l->poll >= 0) close(l->poll);
    if (l->bell >= 0) close(l->bell);
    pthread_mutex_destroy(&l->lock);
    free(l->timers);
    free(l);
}

static void saanru_queue_put(saanru_queue* q, saanru_task* t) {
    t->in = q;
    t->next = NULL;
    t->prev = q->last;
    if (q->last) q->last->next = t; else q->first = t;
    q->last = t;
}
static void saanru_queue_put_first(saanru_queue* q, saanru_task* t) {
    t->in = q;
    t->prev = NULL;
    t->next = q->first;
    if (q->first) q->first->prev = t; else q->last = t;
    q->first = t;
}
static void saanru_queue_take(saanru_task* t) {
    if (t->prev) t->prev->next = t->next; else t->in->first = t->next;
    if (t->next) t->next->prev = t->prev; else t->in->last = t->prev;
    t->in = NULL;
}

/* ---- Timers. */
static void saanru_timer_put(saanru_loop* l, int64_t i, saanru_task* t) {
    l->timers[i] = t;
    t->timer = i;
}
static void saanru_timer_sift(saanru_loop* l, int64_t i, saanru_task* t) {
    while (i > 0 && l->timers[(i - 1) / 2]->until > t->until) {
        saanru_timer_put(l, i, l->timers[(i - 1) / 2]);
        i = (i - 1) / 2;
    }
    for (int64_t c; (c = 2 * i + 1) < l->timer_count; i = c) {
        if (c + 1 < l->timer_count && l->timers[c + 1]->until < l->timers[c]->until) c++;
        if (l->timers[c]->until >= t->until) break;
        saanru_timer_put(l, i, l->timers[c]);
    }
    saanru_timer_put(l, i, t);
}
static void saanru_timer_add(saanru_loop* l, saanru_task* t, int64_t until) {
    if (l->timer_count == l->timer_room) {
        l->timer_room = l->timer_room ? 2 * l->timer_room : 16;
        l->timers = (saanru_task**)realloc(l->timers, (size_t)l->timer_room * sizeof *l->timers);
        if (!l->timers) saanru_no_memory();
    }
    t->until = until;
    saanru_timer_sift(l, l->timer_count++, t);
}
static void saanru_timer_drop(saanru_loop* l, saanru_task* t) {
    int64_t i = t->timer;
    saanru_task* moved = l->timers[--l->timer_count];
    t->timer = -1;
    if (moved != t) saanru_timer_sift(l, i, moved);
}

/* `t` need not wait any longer. */
static void saanru_task_wake(saanru_loop* l, saanru_task* t) {
    if (t->in == &l->ready) return;
    if (t->in) saanru_queue_take(t);
    if (t->timer >= 0) saanru_timer_drop(l, t);
    saanru_queue_put(&l->ready, t);
}
static void saanru_task_wake_all(saanru_loop* l, saanru_queue* q) { while (q->first) saanru_task_wake(l, q->first); }

/* ---- What the system says about descriptors. */
static void saanru_poll_open(saanru_loop* l) {
    if (l->poll >= 0) return;
#ifdef __wasi__
    if (false)
#elif defined(__linux__)
    l->poll = epoll_create1(EPOLL_CLOEXEC);
    l->bell = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    struct epoll_event e = { .events = EPOLLIN, .data = { .ptr = NULL } };
    if (l->poll < 0 || l->bell < 0 || epoll_ctl(l->poll, EPOLL_CTL_ADD, l->bell, &e) != 0)
#else
    l->poll = kqueue();
    struct kevent e;
    EV_SET(&e, 0, EVFILT_USER, EV_ADD | EV_CLEAR, 0, 0, NULL);
    if (l->poll >= 0) fcntl(l->poll, F_SETFD, FD_CLOEXEC);
    if (l->poll < 0 || kevent(l->poll, &e, 1, NULL, 0, NULL) != 0)
#endif
        saanru_fail("unsupported", "async", "the system gives no more descriptors to wait with", 0);
}

static void saanru_watch_event(saanru_loop* l, saanru_watch* w, int bits, bool ended) {
    if (ended) { w->ended = true; bits |= 1; }
    w->ready |= bits;
    if ((bits & 2) && w->connecting) saanru_task_wake(l, w->connecting);
    for (int i = 0; i < 2; i++) if (bits & (1 << i)) saanru_task_wake_all(l, &w->waiting[i]);
}

/* Asks for at most `wait` ns what is ready; -1 waits as long as it takes. */
static void saanru_poll_ask(saanru_loop* l, int64_t wait) {
#ifdef __wasi__
    fflush(stdout); /* a page may never end */
    saanru_web_wait(wait < 0 ? -1 : (double)wait / 1e6);
    l->breath = l->looked = saanru_web_now();
    l->turned = l->unseen = 0;
    bool rang = l->called != NULL;
#elif defined(__linux__)
    struct epoll_event e[128];
    int ms = wait < 0 ? -1 : wait > (int64_t)86400000 * 1000000 ? 86400000 : (int)((wait + 999999) / 1000000);
    int n = epoll_wait(l->poll, e, 128, ms);
    bool rang = false;
    for (int i = 0; i < n; i++) {
        saanru_watch* w = (saanru_watch*)e[i].data.ptr;
        uint32_t is = e[i].events;
        if (!w) { uint64_t count; rang = true; if (read(l->bell, &count, sizeof count) < 0) {} continue; }
        saanru_watch_event(l, w, (is & (EPOLLIN | EPOLLERR | EPOLLHUP) ? 1 : 0) | (is & (EPOLLOUT | EPOLLERR | EPOLLHUP) ? 2 : 0), is & (EPOLLRDHUP | EPOLLERR | EPOLLHUP));
    }
#else
    struct kevent e[128];
    struct timespec ts = { wait / 1000000000, wait % 1000000000 };
    int changes = l->change_count;
    l->change_count = 0;
    int n = kevent(l->poll, l->changes, changes, e, 128, wait < 0 ? NULL : &ts);
    bool rang = false;
    for (int i = 0; i < n; i++) {
        saanru_watch* w = (saanru_watch*)e[i].udata;
        if (e[i].filter == EVFILT_USER) { rang = true; continue; }
        /* A change that failed: the descriptor says why when it is used. */
        if (e[i].flags & EV_ERROR) { if (w && e[i].data) { w->registration_error = (int)e[i].data; saanru_watch_event(l, w, 3, true); } continue; }
        saanru_watch_event(l, w, e[i].filter == EVFILT_READ ? 1 : 2, e[i].flags & EV_EOF);
    }
#endif
    if (!rang) return;
    /* What a thread sent before its end comes before that. */
    (void)saanru_ports_rung(l);
    pthread_mutex_lock(&l->lock);
    saanru_task *t = NULL, *last = l->called;
    l->called = NULL;
    pthread_mutex_unlock(&l->lock);
    /* They go on in the order in which they were called. */
    while (last) {
        saanru_task* before = last->next;
        last->next = t;
        t = last;
        last = before;
    }
    while (t) {
        saanru_task* next = t->next;
        l->calling--;
        saanru_task_wake(l, t);
        t = next;
    }
}

#define SAANRU_STUCK "deadlock", "async", "every task waits for another one, so none can go on", 0
/* The last attempt gets the error, and those that wait for it may go on. */
static void saanru_task_all_wait(saanru_loop* l) {
    saanru_task* t = l->attempts;
    while (t && (t->stuck || t->ending)) t = t->outer;
    if (!t) {
        l->now->guarded = false;
        saanru_fail(SAANRU_STUCK);
    }
    t->stuck = true;
    saanru_task_wake(l, t);
}

static void saanru_poll(saanru_loop* l, bool block) {
    int64_t wait = 0;
    if (block) {
        wait = -1;
        if (l->timer_count) {
            wait = l->timers[0]->until - saanru_task_now();
            if (wait < 0) wait = 0;
        } else if (!l->watching && !l->calling) {
            int more = l->ears ? saanru_ports_stir(l) : 0;
            if (!more) saanru_task_all_wait(l);
            if (more < 2) return;
        }
    }
#if defined(nanosleep) /* `tests/test_clock.h` has one of its own: nothing else wakes the tasks of those programs */
    bool asks = false;
#elif defined(__wasi__)
    bool asks = wait != 0;
#else
    bool asks = l->poll >= 0;
#endif
    if (asks) {
        saanru_poll_ask(l, wait);
    } else if (wait > 0) {
        struct timespec ts = { wait / 1000000000, wait % 1000000000 };
        nanosleep(&ts, NULL);
    }
    if (!l->timer_count) return;
    int64_t now = saanru_task_now();
    while (l->timer_count && l->timers[0]->until <= now) {
        saanru_task* t = l->timers[0];
        t->late = true;
        saanru_task_wake(l, t);
    }
}

/* ---- Turns. */
static void saanru_task_free(saanru_task* t) {
    if (--t->owners) return;
    free(t->error);
    free(t);
}
/* The same for the handle in a variable. */
static void saanru_task_given(saanru_task** t) {
    if (*t) saanru_task_free(*t);
    *t = NULL;
}

/* After an ended task has left its stack. */
static void saanru_task_tidy(saanru_loop* l) {
    saanru_task* t = l->ended;
    if (!t) return;
    l->ended = NULL;
#ifdef SAANRU_FIBERS
    /* The last functions on it have not returned, so their marks are still there. */
    __asan_unpoison_memory_region(t->stack + SAANRU_TASK_GUARD, t->size);
    SAANRU_STACK_SEEN(unregister, t);
#endif
    if (t->size == SAANRU_TASK_STACK && l->spare_count < SAANRU_TASK_SPARE) {
        *(char**)(t->stack + SAANRU_TASK_GUARD + SAANRU_TASK_STACK - sizeof(char*)) = l->spare;
        l->spare = t->stack;
        l->spare_count++;
    } else {
        saanru_stack_back(t->stack, SAANRU_TASK_GUARD + t->size);
    }
    t->stack = NULL;
    saanru_task_free(t);
}

static void saanru_task_go(saanru_loop* l, saanru_task* to) {
    saanru_task* from = l->now;
#ifdef __wasi__
    /* An ended stack is left through its functions: the page forgets it when the first one returns. */
    if (from == l->ended) {
        l->now = to;
        saanru_web_next = (uintptr_t)to->sp;
        return;
    }
#endif
    for (;;) {
        l->now = to;
#ifdef SAANRU_FIBERS
        __sanitizer_start_switch_fiber(from == l->ended ? NULL : &from->fake, to->bottom, to->size);
#endif
        saanru_task_switch(&from->sp, to->sp);
#ifdef SAANRU_FIBERS
        /* The first time that a thread leaves its own stack, this says where that is. */
        __sanitizer_finish_switch_fiber(from->fake, NULL, NULL);
#endif
        saanru_task_tidy(l);
        if (from->stack || !l->job) return;
        void (*job)(void*) = l->job;
        saanru_task here = { .timer = -1, .size = l->main.size, .guarded = l->for_task->guarded };
#ifdef SAANRU_FIBERS
        here.bottom = l->main.bottom;
#endif
        l->job = NULL;
        to = l->for_task;
        l->host = l->now = &here;
        job(l->job_arg);
        l->host = from;
        if (from->held) {
            from->held = false;
            saanru_queue_put_first(&l->ready, from);
        }
    }
}

/* The first task that can go on, or NULL. */
static saanru_task* saanru_task_first(saanru_loop* l) {
    saanru_task* t;
    while ((t = l->ready.first)) {
        saanru_queue_take(t);
        if (t->stack || t == l->host) break;
        t->held = true;
    }
    return t;
}

/* The next one. Now and then the others are asked for as well, so that tasks which never
   wait do not keep them out. */
static saanru_task* saanru_task_next(saanru_loop* l) {
#ifdef __wasi__
    /* Nor may they keep out the page, which shows nothing and hears of no event meanwhile. This changes nobody's
       turn. A look at the clock takes a quarter of a switch, so there are turns without one while they are short. */
    if (--l->unseen < 0) {
        double now = saanru_web_now();
        l->unseen = l->turned = now - l->looked >= 1 ? 0 : l->turned < 15 ? 2 * l->turned + 1 : 15;
        l->looked = now;
        if (l->ready.first && now - l->breath > 8) saanru_poll_ask(l, 0);
    }
#endif
    if (++l->turns >= 61) {
        l->turns = 0;
        if (l->hosted) return NULL;
        if (l->ready.first && (l->poll >= 0 || l->timer_count)) saanru_poll(l, false);
    }
    return saanru_task_first(l);
}

static saanru_task* saanru_task_other(saanru_loop* l) {
    saanru_task* t;
    while (!(t = saanru_task_next(l))) {
        /* Whoever gives the input may want to see first what the others have printed. */
        if (l->asking) fflush(stdout);
        if (l->hosted) {
            /* The other event loop has its turn. It may be in the queue as a starter. */
            if (l->host->in) saanru_queue_take(l->host);
            return l->host;
        }
        saanru_poll(l, true);
    }
    return t;
}

/* Until `saanru_task_wake`. */
static void saanru_task_park(saanru_loop* l) {
    if (l->hosted && l->now == l->host) saanru_fail("unsupported", "await", "a function that Python calls cannot wait in a program that uses JavaScript as well", 0);
    /* One that has to stop does not wait for anything new. */
    if (l->now->doomed && !l->now->ending && !l->now->away) saanru_task_wake(l, l->now);
    saanru_task* t = saanru_task_other(l);
    if (t != l->now) saanru_task_go(l, t);
}

/* Those that use the variables of `t` belong to `to` from now on. */
static void saanru_task_lent(saanru_task* t, saanru_task* to) {
    t->lender = to;
    if (!to) return;
    t->younger = NULL;
    t->older = to->kids;
    if (to->kids) to->kids->younger = t;
    to->kids = t;
}

static void saanru_task_end(saanru_loop* l, saanru_task* t) {
    saanru_task* from = t->lender;
    if (from) {
        if (t->younger) t->younger->older = t->older; else from->kids = t->older;
        if (t->older) t->older->younger = t->younger;
    }
    /* What they borrow is older than `t` when they outlive it. */
    for (saanru_task *k = t->kids, *next; k; k = next) {
        next = k->older;
        saanru_task_lent(k, from);
    }
    if (from && from->ending) saanru_task_wake(l, from);
    if (t->inner) t->inner->outer = t->outer; else if (l->attempts == t) l->attempts = t->outer;
    if (t->outer) t->outer->inner = t->inner;
    t->done = true;
    saanru_task_wake_all(l, &t->awaiting);
    saanru_task* to = saanru_task_other(l);
    l->ended = t;
    saanru_task_go(l, to);
}

/* Gives up what the task was started with. */
static void saanru_task_leave(saanru_task* t) {
    void* env = t->env;
    t->env = NULL;
    if (env && SAANRU_RC_DEC((saanru_hdr*)env)) t->drop(env);
}

/* A run-time error in `run` leaves everything that this function calls. */
__attribute__((noinline)) static void saanru_task_below(saanru_task* t, void (*run)(void*, void*), void* of, void* frame) {
    t->floor = (const char*)__builtin_frame_address(0);
    run(of, frame);
    __asm__ volatile("" : : : "memory"); /* The call is no jump, which would leave no frame. */
}
static void saanru_task_work(void* of, void* frame) {
    saanru_task* t = (saanru_task*)of;
    (void)frame;
    t->run(t->env);
}

struct saanru_leaving {
#ifdef SAANRU_WALKS
    struct _Unwind_Exception exception;
#endif
    saanru_task* task;
    saanru_leaving* outer;           /* one that waits until what caught this one goes on */
    const char *kind, *fn, *floor;
    char* error;
    int at;
    bool ending;                    /* what that was before */
};

/* The last error of `t` that has left all it had to is what the task fails with. Gives what `ending` was
   before. */
static bool saanru_task_take_error(saanru_task* t) {
    saanru_leaving* e = t->leaving;
    bool ending = e->ending;
    free(t->error);
    t->kind = e->kind;
    t->fn = e->fn;
    t->error = e->error;
    t->at = e->at;
    t->leaving = e->outer;
    free(e);
    return ending;
}

static void saanru_task_entry(void) {
    saanru_loop* l = saanru_here;
    saanru_task* t = l->now;
#ifdef SAANRU_FIBERS
    __sanitizer_finish_switch_fiber(NULL, l->main.bottom ? NULL : &l->main.bottom, l->main.bottom ? NULL : &l->main.size);
#endif
    saanru_task_tidy(l);
#if defined(__wasi__) && defined(SAANRU_UNWINDS)
    jmp_buf here;
    t->rescue = &here;
    if (_setjmp(here) == 0) saanru_task_below(t, saanru_task_work, t, NULL);
    else {
        saanru_task_take_error(t);
        if (t->failed) t->failed(t);
    }
#else
    saanru_task_below(t, saanru_task_work, t, NULL);
#endif
    saanru_task_leave(t);
    saanru_task_end(l, t);
}

/* What the state of a future is. */
enum { SAANRU_BELL_POLLED, SAANRU_BELL_CALLED, SAANRU_BELL_WAITS };

/* Whether `k` can be woken from here. Something that works for it does so itself, but the
   waker of a future can be told that nobody waits any more, if it has not called yet. */
static bool saanru_task_within_reach(saanru_loop* l, saanru_task* k) {
    if (!k->away) return true;
    unsigned char waits = SAANRU_BELL_WAITS;
    if (!k->bell || !__atomic_compare_exchange_n(k->bell, &waits, SAANRU_BELL_POLLED, false, __ATOMIC_ACQ_REL, __ATOMIC_ACQUIRE)) return false;
    l->calling--;
    return true;
}

/* Whether an error that comes up now ends only the task. */
static bool saanru_task_guarded(void) { return saanru_here && saanru_here->now->guarded; }

/* A thread uses variables of the function that is running, until it is joined. */
static void saanru_task_lend_thread(pthread_t thread) {
    if (!saanru_task_guarded()) return;
    saanru_lent* x = (saanru_lent*)malloc(sizeof *x);
    if (!x) saanru_no_memory();
    x->thread = thread;
    x->next = saanru_here->now->threads;
    saanru_here->now->threads = x;
}
static void saanru_task_thread_back(pthread_t thread) {
    if (!saanru_task_guarded()) return;
    for (saanru_lent** at = &saanru_here->now->threads; *at; at = &(*at)->next) {
        saanru_lent* x = *at;
        if (!pthread_equal(x->thread, thread)) continue;
        *at = x->next;
        free(x);
        return;
    }
}

/* The error has left everything that it had to leave. */
__attribute__((noreturn)) static void saanru_task_left(saanru_task* t) {
#ifndef __wasi__
    bool ending = saanru_task_take_error(t);
    if (t->rescue) {
        t->ending = ending;
        _longjmp(*t->rescue, 1);
    }
    if (t->failed) t->failed(t);
    saanru_task_leave(t);
    saanru_task_end(saanru_here, t);
    __builtin_unreachable();
#else
    /* It leaves on the way there. */
    _longjmp(*t->rescue, 1);
#endif
}
#ifdef SAANRU_WALKS
/* Asked before each function whose variables are given back. */
static _Unwind_Reason_Code saanru_task_leaves(int version, _Unwind_Action what, _Unwind_Exception_Class kind, struct _Unwind_Exception* exception, struct _Unwind_Context* where, void* of) {
    saanru_leaving* e = (saanru_leaving*)of;
    (void)version; (void)kind; (void)exception;
    if (!(what & _UA_END_OF_STACK) && (uintptr_t)_Unwind_GetCFA(where) <= (uintptr_t)e->floor) return _URC_NO_REASON;
    saanru_task_left(e->task);
}
#endif

/* Ends a guarded task with an error. Tasks and threads that use its variables have to stop
   before: a task does where it waits next. Then the functions on its stack are left one after
   the other, the last one first, and what a `SAANRU_OWNER` has is given back on the way. */
static void saanru_task_stop(saanru_loop* l, const char* kind, const char* fn, const char* msg, int at) {
    saanru_task* t = l->now;
    saanru_leaving* e = t->leaving;
    /* One in what gives something back is forgotten for the first one: see `saanru_task_undo`. */
    if (!e || e->floor != t->floor) {
        e = (saanru_leaving*)calloc(1, sizeof *e);
        if (!e) saanru_no_memory();
        e->task = t;
        e->outer = t->leaving;
        e->kind = kind;
        e->fn = fn;
        e->floor = t->floor;
        e->error = strdup(msg);
        e->at = at;
        e->ending = t->ending;
        if (!e->error) saanru_no_memory();
        t->leaving = e;
    }
    t->ending = true;
    while (t->kids) {
        for (saanru_task* k = t->kids; k; k = k->older) {
            if (k->doomed) continue;
            k->doomed = true;
            if (saanru_task_within_reach(l, k)) saanru_task_wake(l, k);
        }
        if (!l->hosted || t != l->host) { saanru_task_park(l); continue; }
        /* This stack cannot wait before the other event loop has its turn. But those that are
           ready can go on, as when it starts a task, and that is enough unless one of them
           waits for that loop. */
        saanru_task* next = saanru_task_first(l);
        if (!next) {
            char text[600];
            snprintf(text, sizeof text, "%.400s; `attempt` cannot catch this while a task that uses variables of the function waits for JavaScript", e->error);
            t->guarded = false;
            saanru_fail(e->kind, e->fn, text, e->at);
        }
        saanru_queue_put_first(&l->ready, t);
        saanru_task_go(l, next);
    }
    while (t->threads != t->kept) {
        saanru_lent* x = t->threads;
        t->threads = x->next;
        pthread_join(x->thread, NULL);
        free(x);
    }
#ifdef SAANRU_WALKS
    memset(&e->exception, 0, sizeof e->exception);
#ifdef SAANRU_FIBERS
    /* What is left does not return, so nothing else would take back its marks. */
    __asan_handle_no_return();
#endif
    _Unwind_ForcedUnwind(&e->exception, saanru_task_leaves, e);
#endif
    /* Only here if the system does not find its way up. Then the rest stays as it is. */
    saanru_task_left(t);
}

/* Runs `run(of, frame)` in a function that another language calls. A run-time error must not
   jump over what that has on the stack: then this gives false, and `t->error` says why. */
static bool saanru_task_visit(saanru_task* t, void (*run)(void*, void*), void* of, void* frame) {
    jmp_buf here, *rescue = t->rescue;
    const char* floor = t->floor;
    saanru_lent* kept = t->kept;
    if (_setjmp(here) == 0) {
        t->rescue = &here;
        t->kept = t->threads;
        saanru_task_below(t, run, of, frame);
        t->rescue = rescue;
        t->floor = floor;
        t->kept = kept;
        return true;
    }
    t->rescue = rescue;
    t->floor = floor;
    t->kept = kept;
#ifdef __wasi__
    t->ending = saanru_task_take_error(t);
#endif
    return false;
}

/* Does something while an error leaves this task. Another one ends only that: what a C
   compiler calls on the way up must not be left by an error, clang ends the program then. */
static void saanru_task_undo(void (*run)(void*, void*), void* of, void* with) {
    saanru_task* t = saanru_here->now;
    if (saanru_task_visit(t, run, of, with)) return;
    free(t->error);
    t->error = NULL;
}

/* Goes no further with a task whose lender failed, or that nothing will ever wake. Whoever
   waited calls this, as soon as nothing is left half done. */
static void saanru_task_mind(saanru_loop* l) {
    if (l->now->ending) return;
    if (l->now->doomed) saanru_task_stop(l, "task", NULL, "the task whose variables it uses failed", 0);
    if (l->now->stuck) {
        l->now->stuck = false;
        saanru_task_stop(l, SAANRU_STUCK);
    }
}
static void saanru_task_fail(const char* kind, const char* fn, const char* msg, int at) {
    saanru_loop* l = saanru_here;
    saanru_task* t = l ? l->now : NULL;
    if (!t || !t->guarded || (!t->stack && !t->rescue)) return;
    saanru_task_stop(l, kind, fn, msg, at);
}

/* Runs `run(env)` until it waits for the first time or ends, and gives a handle. With `guard`
   it is an attempt: a run-time error ends only this task and those that it starts. One that
   `lends` uses variables of its starter, so the last handle does not go before it ends. No other
   task may keep its starter: that can be a job on the thread's own stack, as in `saanru_task_go`,
   which is gone as soon as it returns. */
static saanru_task* saanru_task_new_on(size_t size, saanru_unit (*run)(void*), void* env, void (*drop)(void*), bool lends, bool guard) {
    saanru_loop* l = saanru_loop_get();
    saanru_task* t = (saanru_task*)calloc(1, sizeof *t);
    if (!t) saanru_no_memory();
    char* stack = size == SAANRU_TASK_STACK ? l->spare : NULL;
    if (stack) {
        l->spare = *(char**)(stack + SAANRU_TASK_GUARD + SAANRU_TASK_STACK - sizeof(char*));
        l->spare_count--;
    } else {
#ifdef __wasi__
        stack = saanru_web_stack(SAANRU_TASK_GUARD + size);
        if (!stack) {
            free(t);
            if (env && SAANRU_RC_DEC((saanru_hdr*)env)) drop(env);
            saanru_fail("unsupported", "async", "the system gives no more memory for the stacks of tasks", 0);
        }
#else
        int flags = MAP_PRIVATE | MAP_ANON | MAP_NORESERVE;
#ifdef MAP_STACK
        flags |= MAP_STACK;
#endif
        stack = (char*)mmap(NULL, SAANRU_TASK_GUARD + size, PROT_READ | PROT_WRITE, flags, -1, 0);
        if (stack == MAP_FAILED || mprotect(stack, SAANRU_TASK_GUARD, PROT_NONE) != 0) {
            if (stack != MAP_FAILED) munmap(stack, SAANRU_TASK_GUARD + size);
            free(t);
            if (env && SAANRU_RC_DEC((saanru_hdr*)env)) drop(env);
            saanru_fail("unsupported", "async", "the system gives no more memory for the stacks of tasks", 0);
        }
#endif
    }
    t->owners = 2;
    t->stack = stack;
    t->run = run;
    t->env = env;
    t->drop = drop;
    t->lends = lends;
    t->guarded = guard || l->now->guarded;
    t->attempt = guard;
    t->input_cancelled = guard && l->now->input_cancelled;
    t->timer = -1;
    t->size = size;
#ifdef __wasi__
    t->sp = (void*)(*(uintptr_t*)stack + 1);
#else
    t->sp = saanru_task_fresh(stack + SAANRU_TASK_GUARD + size, saanru_task_entry);
#endif
#ifdef SAANRU_FIBERS
    t->bottom = stack + SAANRU_TASK_GUARD;
    SAANRU_STACK_SEEN(register, t);
#endif
    if (lends) saanru_task_lent(t, l->now);
    if (guard) {
        t->outer = l->attempts;
        if (t->outer) t->outer->inner = t;
        l->attempts = t;
    }
    /* The starter is the first to go on. */
    saanru_queue_put_first(&l->ready, l->now);
    saanru_task_go(l, t);
    return t;
}
static saanru_task* saanru_task_new(saanru_unit (*run)(void*), void* env, void (*drop)(void*), bool lends, bool guard) {
    return saanru_task_new_on(SAANRU_TASK_STACK, run, env, drop, lends, guard);
}
static void* saanru_task_start(saanru_unit (*run)(void*), void* env, void (*drop)(void*), bool lends) {
    return saanru_task_new(run, env, drop, lends, false);
}

static void saanru_task_share(void* task) { ((saanru_task*)task)->owners++; }

/* Waits for the end of a task, at most `ms` unless that is negative, and says whether it
   came. */
static bool saanru_task_join(void* task, int64_t ms) {
    saanru_task* t = (saanru_task*)task;
    saanru_loop* l = saanru_loop_get();
    saanru_task* me = l->now;
    int64_t until = ms < 0 || t->done ? 0 : saanru_task_after(ms);
    while (!t->done) {
        saanru_queue_put(&t->awaiting, me);
        me->late = false;
        if (until) saanru_timer_add(l, me, until);
        saanru_task_park(l);
        saanru_task_mind(l);
        if (me->late) return t->done;
    }
    return true;
}

/* The same with a name of its own, because `audit.rs` reads from it that this looks at the clock. */
static bool saanru_task_join_for(void* task, int64_t ms) { return saanru_task_join(task, ms); }

static bool saanru_task_done(void* task) { return ((saanru_task*)task)->done; }

/* It reads nothing more, and neither does what it runs in an `attempt`, which is a task of its own. */
static void saanru_task_cancel_input(void* task) {
    saanru_task* t = (saanru_task*)task;
    t->input_cancelled = true;
    if (t->reading && !t->done) saanru_task_wake(saanru_loop_get(), t);
    for (saanru_task* k = t->kids; k; k = k->older) if (k->attempt) saanru_task_cancel_input(k);
}

/* Whoever wants the value of a task that failed fails in the same way. */
static void saanru_task_check(void* task) {
    saanru_task* t = (saanru_task*)task;
    if (t->error) saanru_fail(t->kind, t->fn, t->error, t->at);
}

/* Runs something to its end, and gives the run-time error that stopped it, or no text. */
static saanru_string saanru_task_attempt(saanru_unit (*run)(void*), void* env, void (*drop)(void*)) {
    saanru_task* t SAANRU_OWNER(saanru_task_given) = saanru_task_new(run, env, drop, true, true);
    saanru_task_join(t, -1);
    saanru_string text = saanru_string_new();
    if (t->error) {
        saanru_site site = SAANRU_SITE(t->at);
        const char *form = t->fn ? "%s in `%s`: %s" : "%s%s: %s", *fn = t->fn ? t->fn : "", *file = saanru_files[site.file];
        int64_t room = (int64_t)(strlen(t->kind) + strlen(fn) + strlen(t->error) + strlen(file)) + 40;
        text = saanru_string_alloc(room);
        text.len = snprintf(text.ptr, (size_t)room, form, t->kind, fn, t->error);
        if (t->at) text.len += snprintf(text.ptr + text.len, (size_t)(room - text.len), " (%s:%d)", file, site.line);
    }
    saanru_task_given(&t);
    return text;
}

static void saanru_task_release(void* task) {
    saanru_task* t = (saanru_task*)task;
    if (t->lends && t->owners == 2 && !t->done) saanru_task_join(t, -1);
    saanru_task_free(t);
}

/* Lets the others go on first. */
static void saanru_task_pause(void) {
    saanru_loop* l = saanru_loop_get();
    saanru_queue_put(&l->ready, l->now);
    saanru_task_park(l);
    saanru_task_mind(l);
}

static void saanru_task_nap(int64_t ms) {
    saanru_loop* l = saanru_loop_get();
    saanru_timer_add(l, l->now, saanru_task_after(ms));
    saanru_task_park(l);
}
static void saanru_task_sleep(int64_t ms) {
#ifdef __wasi__
    /* Heavy work says with 0 ms that the page can have its turn, also without another task. */
    saanru_loop_get()->unseen = 0;
#endif
    if (ms <= 0) { if (saanru_here) saanru_task_pause(); return; }
    saanru_task_nap(ms);
    saanru_task_mind(saanru_here);
}

/* ---- Lines: tasks that wait for a word of another one. */
typedef struct { int64_t owners; saanru_queue waiting; } saanru_line;
static void* saanru_task_line_new(void) {
    saanru_line* q = (saanru_line*)calloc(1, sizeof *q);
    if (!q) saanru_no_memory();
    q->owners = 1;
    return q;
}
static void saanru_task_line_share(void* line) { ((saanru_line*)line)->owners++; }
static void saanru_task_line_free(void* line) { if (--((saanru_line*)line)->owners == 0) free(line); }
static void saanru_task_line_next(saanru_loop* l, saanru_line* q) {
    saanru_task* t = q->waiting.first;
    if (!t) return;
    t->called = true;
    saanru_task_wake(l, t);
}
/* Waits until it is this task's turn. One that has to stop leaves its turn to the next. */
static void saanru_task_line_wait(void* line) {
    saanru_loop* l = saanru_loop_get();
    saanru_task* me = l->now;
    me->called = false;
    saanru_queue_put(&((saanru_line*)line)->waiting, me);
    saanru_task_park(l);
    if (me->called && me->doomed && !me->ending) saanru_task_line_next(l, (saanru_line*)line);
    saanru_task_mind(l);
}
/* Calls the first one in the line, or everybody. */
static void saanru_task_line_call(void* line, bool all) {
    saanru_line* q = (saanru_line*)line;
    saanru_loop* l = saanru_loop_get();
    if (all) saanru_task_wake_all(l, &q->waiting);
    else saanru_task_line_next(l, q);
}

/* ---- Descriptors. They have to be non-blocking. */
static void saanru_watch_open(saanru_watch* w, int fd) {
    memset(w, 0, sizeof *w);
    w->fd = fd;
}

/* Register without parking. A connect can watch several candidate sockets in the same loop. */
static void saanru_watch_register(saanru_loop* l, saanru_watch* w, bool write) {
    int bit = write ? 2 : 1;
    if (!(w->known & bit)) {
        saanru_poll_open(l);
#ifdef __wasi__
        /* Nothing there tells of a descriptor, and to use one does not wait. */
        w->known = w->ready = 3;
        return;
#elif defined(__linux__)
        struct epoll_event e = { .events = EPOLLIN | EPOLLOUT | EPOLLRDHUP | EPOLLET, .data = { .ptr = w } };
        w->known = 3;
        if (epoll_ctl(l->poll, EPOLL_CTL_ADD, w->fd, &e) != 0) { w->registration_error = errno; w->ready |= 3; w->ended = true; return; }
#else
        if (l->change_count == (int)(sizeof l->changes / sizeof *l->changes)) saanru_poll_ask(l, 0);
        EV_SET(&l->changes[l->change_count++], w->fd, write ? EVFILT_WRITE : EVFILT_READ, EV_ADD | EV_CLEAR, 0, 0, w);
        w->known |= bit;
#endif
        w->ready &= ~bit;
    }
}

/* Waits until `w` can be read, or written if `write`; false after `until`, if that is not 0,
   and when the task has to stop: call `saanru_task_mind` when that is possible.
   Whoever a system call told that it would block has taken that bit out of `ready`. */
static bool saanru_watch_wait(saanru_watch* w, bool write, int64_t until) {
    saanru_loop* l = saanru_loop_get();
    int bit = write ? 2 : 1;
    saanru_watch_register(l, w, write);
    saanru_task* me = l->now;
    while (!(w->ready & bit)) {
        /* What runs while an error leaves the task may wait. */
        if ((me->doomed && !me->ending) || (me->reading && me->input_cancelled)) return false;
        if (w->waiting[write].first) saanru_fail("unsupported", "async", write ? "two tasks write to one connection" : "two tasks read from one connection", 0);
        me->late = false;
        saanru_queue_put(&w->waiting[write], me);
        if (until) saanru_timer_add(l, me, until);
        l->watching++;
        saanru_task_park(l);
        l->watching--;
        if (me->late) return false;
    }
    return true;
}

/* Before the descriptor is closed: its number may come back for something else. */
static void saanru_watch_close(saanru_watch* w) {
    saanru_loop* l = saanru_here;
    if (!l || !w->known) return;
#ifdef __wasi__
#elif defined(__linux__)
    epoll_ctl(l->poll, EPOLL_CTL_DEL, w->fd, NULL);
#else
    int kept = 0;
    for (int i = 0; i < l->change_count; i++) if (l->changes[i].udata != (void*)w) l->changes[kept++] = l->changes[i];
    l->change_count = kept;
#endif
    w->known = 0;
    w->ended = true;
    saanru_watch_event(l, w, 3, true);
}

/* ---- Other stacks and threads. */

/* Does `job` on the stack that the thread came with. Some runtimes know only that one. */
static void saanru_task_on_thread(void (*job)(void*), void* arg) {
    saanru_loop* l = saanru_here;
    if (!l || l->now == l->host) { job(arg); return; }
    saanru_task* me = l->now;
    bool was = me->away;
    l->job = job;
    l->job_arg = arg;
    l->for_task = me;
    /* The job may let other tasks go on. None of them may wake this one. */
    me->away = true;
    saanru_task_go(l, l->host);
    me->away = was;
}

/* From any thread: the loop has to look at what is new. Another thread needs the lock, or the loop may be gone. */
static void saanru_task_bell(saanru_loop* l) {
#ifdef __wasi__
    (void)l;
#elif defined(__linux__)
    uint64_t one = 1;
    if (write(l->bell, &one, sizeof one) < 0) {}
#else
    struct kevent e;
    EV_SET(&e, 0, EVFILT_USER, 0, NOTE_TRIGGER, 0, NULL);
    kevent(l->poll, &e, 1, NULL, 0, NULL);
#endif
}
/* From any thread: `t`, which waits in `saanru_task_answer`, can go on. */
static void saanru_task_call(saanru_loop* l, saanru_task* t) {
    pthread_mutex_lock(&l->lock);
    t->next = l->called;
    l->called = t;
    saanru_task_bell(l);
    pthread_mutex_unlock(&l->lock);
}
static void saanru_task_answer(saanru_loop* l) {
    l->calling++;
    l->now->away = true;
    saanru_task_park(l);
    l->now->away = false;
}

typedef struct { void (*job)(void*); void* arg; saanru_loop* loop; saanru_task* task; pthread_t thread; bool begun; } saanru_errand;
static void* saanru_errand_run(void* p) {
    saanru_errand* e = (saanru_errand*)p;
    e->job(e->arg);
    saanru_task_call(e->loop, e->task);
    return NULL;
}
/* The thread has called back, so this does not wait. Also when an error has stopped the task meanwhile. */
__attribute__((unused)) static void saanru_errand_over(saanru_errand* e) {
#ifndef __wasi__
    if (e->begun) pthread_join(e->thread, NULL);
#endif
    e->begun = false;
}
/* Does something that blocks, while the other tasks go on. */
static void saanru_task_errand(void (*job)(void*), void* arg) {
#ifndef __wasi__
    saanru_loop* l = saanru_loop_get();
    bool alone = l->now == &l->main && !l->hosted && !l->ready.first && !l->timer_count && !l->watching && !l->calling && !l->ears;
    if (!alone) {
        saanru_poll_open(l);
        saanru_errand e SAANRU_OWNER(saanru_errand_over) = { .job = job, .arg = arg, .loop = l, .task = l->now };
        e.begun = pthread_create(&e.thread, NULL, saanru_errand_run, &e) == 0;
        if (e.begun) {
            saanru_task_answer(l);
            saanru_errand_over(&e);
            return;
        }
    }
#endif
    job(arg);
}
