/* Ports: queues that a thread of the program reads, and into which other threads and C put values.
   `krait_port.h` comes before this and says what C may call. All that threads share is below the lock of
   the port. A task that waits is woken by its own thread: another one puts the end on the list of its
   loop, and rings that. */

/* So many values one after the other are there at once before the other tasks have a turn. */
#define KRAIT_PORT_STREAK 61

typedef struct krait_port_end krait_port_end;
struct krait_port {
    pthread_mutex_t lock;
    krait_port_end* ends;           /* one for each thread of the program that has the port, or more */
    int64_t kept;                   /* so many times by C */
    int64_t first, count, room;
    size_t size;                    /* of a value */
    char* values;
    void (*drop)(void* value);      /* NULL if there is nothing in one to give back */
    char kind;                      /* what C may send: `i`, `f`, `t`, or 0 for nothing */
    bool closed;
};
enum { KRAIT_PORT_VALUE, KRAIT_PORT_ROOM };
/* What a thread has: all its handles are this one. */
struct krait_port_end {
    int64_t owners;                 /* the handles */
    krait_port* port;               /* NULL once there are none, while it is still on a list */
    krait_port_end *next, *prev;    /* the others of the port */
    bool guest;                     /* it was made for another thread than the one of the port */
    /* While tasks wait: so many for a value and for room, and the loop that they are in. */
    int64_t wants[2];
    krait_loop* loop;
    bool rings;                     /* it is on the list of that loop, linked through: */
    krait_port_end* rung;
    /* Only the thread itself looks at these: the tasks, and the other ends where some wait. */
    krait_queue waiting[2];
    krait_port_end *ear_next, *ear_prev;
};

static krait_port_end* krait_port_end_new(krait_port* p, bool guest) {
    krait_port_end* e = (krait_port_end*)calloc(1, sizeof *e);
    if (!e) krait_no_memory();
    e->owners = 1;
    e->port = p;
    e->guest = guest;
    pthread_mutex_lock(&p->lock);
    e->next = p->ends;
    if (e->next) e->next->prev = e;
    p->ends = e;
    pthread_mutex_unlock(&p->lock);
    return e;
}
static void* krait_port_new(int64_t room, size_t size, char kind, void (*drop)(void*)) {
    krait_port* p = (krait_port*)calloc(1, sizeof *p);
    if (p) p->values = (char*)calloc((size_t)room, size);
    if (!p || !p->values) krait_no_memory();
    pthread_mutex_init(&p->lock, NULL);
    p->room = room;
    p->size = size;
    p->kind = kind;
    p->drop = drop;
    return krait_port_end_new(p, false);
}
static void krait_port_free(krait_port* p) {
    pthread_mutex_destroy(&p->lock);
    free(p->values);
    free(p);
}
static krait_port* krait_port_of(void* end) { return ((krait_port_end*)end)->port; }

/* ---- Who goes on. All of this has the lock. */

/* The first task that waits here for `side` has its turn. This is its thread. */
static void krait_port_turn(krait_port_end* e, int side) {
    krait_loop* l = e->loop;
    krait_task* t = e->waiting[side].first;
    t->called = true;
    krait_task_wake(l, t);
    if (l->hosted) krait_task_bell(l);
}
/* A task of this thread does not wait here any more. */
static void krait_port_heard(krait_port_end* e, int side) {
    krait_loop* l = e->loop;
    e->wants[side]--;
    if (e->wants[0] || e->wants[1]) return;
    e->loop = NULL;
    if (e->ear_prev) e->ear_prev->ear_next = e->ear_next; else l->ears = e->ear_next;
    if (e->ear_next) e->ear_next->ear_prev = e->ear_prev;
    e->ear_next = e->ear_prev = NULL;
}
static void krait_port_ring(krait_port_end* e) {
    krait_loop* l = e->loop;
    e->rings = true;
    pthread_mutex_lock(&l->lock);
    e->rung = l->rung;
    l->rung = e;
    krait_task_bell(l);
    pthread_mutex_unlock(&l->lock);
}
/* There is a value, or room for one: tells one who waits for that, `own` first. Whoever is on a list already
   finds out by itself. */
static void krait_port_tell(krait_port* p, int side, krait_port_end* own, krait_port_end* but) {
    if (own && own->waiting[side].first) { krait_port_turn(own, side); return; }
    for (krait_port_end* e = p->ends; e; e = e->next) {
        if (!e->wants[side] || e->rings || e == but) continue;
        if (e->loop != krait_here) { krait_port_ring(e); return; }
        if (e->waiting[side].first) { krait_port_turn(e, side); return; }
    }
}
static void krait_port_tell_all(krait_port* p) {
    for (krait_port_end* e = p->ends; e; e = e->next) {
        if (!e->loop) continue;
        if (e->loop != krait_here) { if (!e->rings) krait_port_ring(e); continue; }
        for (int side = 1; side >= 0; side--) while (e->waiting[side].first) krait_port_turn(e, side);
    }
}
/* Whether only one thread can still use the port. */
static bool krait_port_alone(const krait_port* p) { return !p->kept && !p->ends->next; }

/* ---- Waiting. */

/* Until this task has its turn, or nobody is left who could give it one: then this is false. */
static bool krait_port_wait(krait_loop* l, krait_port_end* e, int side) {
    krait_task* me = l->now;
    me->called = false;
    krait_queue_put(&e->waiting[side], me);
    krait_task_park(l);
    pthread_mutex_lock(&e->port->lock);
    krait_port_heard(e, side);
    /* One that has to stop leaves its turn to the next. */
    if (me->called && me->doomed && !me->ending) krait_port_tell(e->port, side, e, NULL);
    pthread_mutex_unlock(&e->port->lock);
    krait_task_mind(l);
    return me->called;
}
/* Says so before the lock is given back, or a value could come unnoticed. */
static void krait_port_want(krait_loop* l, krait_port_end* e, int side) {
    e->wants[side]++;
    if (e->loop) return;
    e->loop = l;
    e->ear_next = l->ears;
    if (e->ear_next) e->ear_next->ear_prev = e;
    l->ears = e;
}

/* What the bell of this loop was for. False if that was something else. */
static bool krait_ports_rung(krait_loop* l) {
    pthread_mutex_lock(&l->lock);
    krait_port_end *e = NULL, *last = l->rung;
    l->rung = NULL;
    pthread_mutex_unlock(&l->lock);
    bool any = last != NULL;
    while (last) {
        krait_port_end* before = last->rung;
        last->rung = e;
        e = last;
        last = before;
    }
    while (e) {
        krait_port_end* next = e->rung;
        krait_port* p = e->port;
        if (!p) { free(e); e = next; continue; }
        pthread_mutex_lock(&p->lock);
        e->rings = false;
        for (int side = 0; side < 2; side++) {
            int64_t n = p->closed ? INT64_MAX : side == KRAIT_PORT_VALUE ? p->count : p->room - p->count;
            for (; n > 0 && e->waiting[side].first; n--) krait_port_turn(e, side);
            if (n > 0) krait_port_tell(p, side, NULL, e);
        }
        pthread_mutex_unlock(&p->lock);
        e = next;
    }
    return any;
}
/* Whether another thread, or C, can still have a task go on that waits here. */
static bool krait_ports_hear(krait_loop* l) {
    bool can = false;
    for (krait_port_end* e = l->ears; e && !can; e = e->ear_next) {
        pthread_mutex_lock(&e->port->lock);
        can = !krait_port_alone(e->port);
        pthread_mutex_unlock(&e->port->lock);
    }
    return can;
}
/* No task can go on: 2 if it is worth waiting, 1 if that has changed, and 0 if nothing will. A thread that was
   given a port is done with it when nobody else has it, and that is no deadlock: its tasks go on without a value. */
static int krait_ports_stir(krait_loop* l) {
    if (krait_ports_hear(l)) return 2;
    /* Whoever has let go of a port may have sent something before. */
    if (krait_ports_rung(l)) return 1;
    for (krait_port_end* e = l->ears; e; e = e->ear_next) {
        if (!e->guest) continue;
        for (int side = 0; side < 2; side++) krait_task_wake_all(l, &e->waiting[side]);
    }
    return l->ready.first != NULL;
}
/* The tasks of this loop never go on: its thread ends, or this is the process after a `fork`, which has no other
   thread. */
static void krait_ports_end(krait_loop* l, bool forked) {
    for (krait_port_end *e = l->ears, *next; e; e = next) {
        next = e->ear_next;
        if (!forked) pthread_mutex_lock(&e->port->lock);
        e->wants[0] = e->wants[1] = 0;
        e->loop = NULL;
        e->waiting[0].first = e->waiting[0].last = e->waiting[1].first = e->waiting[1].last = NULL;
        e->ear_next = e->ear_prev = NULL;
        if (!forked) pthread_mutex_unlock(&e->port->lock);
    }
    l->ears = NULL;
    if (forked) for (krait_port_end* e = l->rung; e; e = e->rung) e->rings = false;
    else krait_ports_rung(l);
}

/* ---- What a program does with a port. */

static void krait_port_share(void* end) { __atomic_add_fetch(&((krait_port_end*)end)->owners, 1, __ATOMIC_RELAXED); }

static void krait_port_release(void* end) {
    krait_port_end* e = (krait_port_end*)end;
    if (__atomic_sub_fetch(&e->owners, 1, __ATOMIC_ACQ_REL)) return;
    krait_port* p = e->port;
    pthread_mutex_lock(&p->lock);
    if (e->prev) e->prev->next = e->next; else p->ends = e->next;
    if (e->next) e->next->prev = e->prev;
    bool gone = !p->ends && !p->kept;
    char* values = NULL;
    int64_t first = p->first, count = p->count, room = p->room;
    size_t size = p->size;
    void (*drop)(void*) = p->drop;
    /* The list of the loop still leads to it. That is of this thread, so nobody takes it from there now. */
    bool listed = e->rings;
    if (!p->ends) {
        /* C may still have it, but nobody gets what it sends. */
        p->closed = true;
        p->count = 0;
        values = p->values;
        p->values = NULL;
    } else if (p->ends->loop && !p->ends->rings && krait_port_alone(p)) krait_port_ring(p->ends);
    pthread_mutex_unlock(&p->lock);
    /* Whoever else has the port may give it back from here on, so only who is the last looks at it. */
    if (gone) krait_port_free(p);
    if (values && drop) for (int64_t i = 0; i < count; i++) drop(values + (size_t)((first + i) % room) * size);
    free(values);
    if (listed) e->port = NULL; else free(e);
}
/* The handle `*end` is for another thread from here on. */
static void krait_port_move(void** end) {
    krait_port_end* e = (krait_port_end*)*end;
    if (!e) return;
    *end = krait_port_end_new(e->port, true);
    krait_port_release(e);
}

/* Moves the value at `value` to the end of the queue, and leaves zeros there. False if there is no room, which
   it waits for if it `waits`, or the port is closed. */
static bool krait_port_put(void* end, void* value, bool waits) {
    krait_port_end* e = (krait_port_end*)end;
    krait_port* p = e->port;
    krait_loop* l = waits ? krait_loop_get() : NULL;
    if (l) krait_poll_open(l);
    for (;;) {
        pthread_mutex_lock(&p->lock);
        bool full = p->count == p->room;
        if (!p->closed && !full) {
            memcpy(p->values + (size_t)((p->first + p->count++) % p->room) * p->size, value, p->size);
            krait_port_tell(p, KRAIT_PORT_VALUE, e, NULL);
            pthread_mutex_unlock(&p->lock);
            memset(value, 0, p->size);
            return true;
        }
        bool stays = l && !p->closed;
        if (stays) krait_port_want(l, e, KRAIT_PORT_ROOM);
        pthread_mutex_unlock(&p->lock);
        if (!stays || !krait_port_wait(l, e, KRAIT_PORT_ROOM)) return false;
    }
}

/* Moves the first value to `to`. False if there is none, and with `waits` only once none can come. */
static bool krait_port_get(void* end, void* to, bool waits) {
    krait_port_end* e = (krait_port_end*)end;
    krait_port* p = e->port;
    krait_loop* l = waits ? krait_loop_get() : NULL;
    if (l) {
        krait_poll_open(l);
        /* Threads can send faster than this takes. The other tasks go on all the same. */
        if (l->streak >= KRAIT_PORT_STREAK) { l->streak = 0; krait_task_pause(); }
    }
    for (;;) {
        pthread_mutex_lock(&p->lock);
        if (p->count) {
            memcpy(to, p->values + (size_t)p->first * p->size, p->size);
            p->first = (p->first + 1) % p->room;
            p->count--;
            krait_port_tell(p, KRAIT_PORT_ROOM, e, NULL);
            pthread_mutex_unlock(&p->lock);
            if (l) l->streak++;
            return true;
        }
        bool stays = l && !p->closed;
        if (stays) krait_port_want(l, e, KRAIT_PORT_VALUE);
        pthread_mutex_unlock(&p->lock);
        if (!stays) return false;
        l->streak = 0;
        if (!krait_port_wait(l, e, KRAIT_PORT_VALUE)) return false;
    }
}

static int64_t krait_port_len(void* end) {
    krait_port* p = krait_port_of(end);
    pthread_mutex_lock(&p->lock);
    int64_t n = p->count;
    pthread_mutex_unlock(&p->lock);
    return n;
}
static bool krait_port_is_shut(void* end) { return krait_port_is_closed(krait_port_of(end)); }
static void krait_port_shut(void* end) { krait_port_close(krait_port_of(end)); }

/* ---- What C does with one, from any thread. */
#ifdef __cplusplus
extern "C" {
#endif
krait_port* krait_port_keep(krait_port* p) {
    pthread_mutex_lock(&p->lock);
    p->kept++;
    pthread_mutex_unlock(&p->lock);
    return p;
}
void krait_port_drop(krait_port* p) {
    pthread_mutex_lock(&p->lock);
    bool gone = --p->kept == 0 && !p->ends;
    if (!p->kept && p->ends && p->ends->loop && !p->ends->rings && krait_port_alone(p)) krait_port_ring(p->ends);
    pthread_mutex_unlock(&p->lock);
    if (gone) krait_port_free(p);
}
void krait_port_close(krait_port* p) {
    pthread_mutex_lock(&p->lock);
    if (!p->closed) {
        p->closed = true;
        krait_port_tell_all(p);
    }
    pthread_mutex_unlock(&p->lock);
}
bool krait_port_is_closed(krait_port* p) {
    pthread_mutex_lock(&p->lock);
    bool is = p->closed;
    pthread_mutex_unlock(&p->lock);
    return is;
}
static bool krait_port_take_from_c(krait_port* p, char kind, const void* value) {
    if (p->kind != kind) {
        char text[120];
        const char *sent = kind == 'i' ? "i64" : kind == 'f' ? "f64" : "text", *has = p->kind == 'i' ? "i64" : p->kind == 'f' ? "f64" : "String";
        snprintf(text, sizeof text, "C called `krait_port_send_%s` for a `Port<%s>`", sent, has);
        krait_fail("type", NULL, text, 0);
    }
    pthread_mutex_lock(&p->lock);
    bool fits = !p->closed && p->count < p->room;
    if (fits) {
        memcpy(p->values + (size_t)((p->first + p->count++) % p->room) * p->size, value, p->size);
        krait_port_tell(p, KRAIT_PORT_VALUE, NULL, NULL);
    }
    pthread_mutex_unlock(&p->lock);
    return fits;
}
bool krait_port_send_i64(krait_port* p, int64_t value) { return krait_port_take_from_c(p, 'i', &value); }
bool krait_port_send_f64(krait_port* p, double value) { return krait_port_take_from_c(p, 'f', &value); }
bool krait_port_send_text(krait_port* p, const char* text, int64_t length) {
    krait_string s = krait_string_from(text, length < 0 ? (int64_t)strlen(text) : length);
    bool sent = krait_port_take_from_c(p, 't', &s);
    if (!sent) krait_string_drop(s);
    return sent;
}
#ifdef __cplusplus
}
#endif
