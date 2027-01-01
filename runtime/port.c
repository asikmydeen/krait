/* Ports: queues that a thread of the program reads, and into which other threads and C put values.
   `saanru_port.h` comes before this and says what C may call. All that threads share is below the lock of
   the port. A task that waits is woken by its own thread: another one puts the end on the list of its
   loop, and rings that. */

/* So many values one after the other are there at once before the other tasks have a turn. */
#define SAANRU_PORT_STREAK 61

typedef struct saanru_port_end saanru_port_end;
struct saanru_port {
    pthread_mutex_t lock;
    saanru_port_end* ends;           /* one for each thread of the program that has the port, or more */
    int64_t kept;                   /* so many times by C */
    int64_t first, count, room;
    size_t size;                    /* of a value */
    char* values;
    void (*drop)(void* value);      /* NULL if there is nothing in one to give back */
    char kind;                      /* what C may send: `i`, `f`, `t`, or 0 for nothing */
    bool closed;
};
enum { SAANRU_PORT_VALUE, SAANRU_PORT_ROOM };
/* What a thread has: all its handles are this one. */
struct saanru_port_end {
    int64_t owners;                 /* the handles */
    saanru_port* port;               /* NULL once there are none, while it is still on a list */
    saanru_port_end *next, *prev;    /* the others of the port */
    bool guest;                     /* it was made for another thread than the one of the port */
    /* While tasks wait: so many for a value and for room, and the loop that they are in. */
    int64_t wants[2];
    saanru_loop* loop;
    bool rings;                     /* it is on the list of that loop, linked through: */
    saanru_port_end* rung;
    /* Only the thread itself looks at these: the tasks, and the other ends where some wait. */
    saanru_queue waiting[2];
    saanru_port_end *ear_next, *ear_prev;
};

static saanru_port_end* saanru_port_end_new(saanru_port* p, bool guest) {
    saanru_port_end* e = (saanru_port_end*)calloc(1, sizeof *e);
    if (!e) saanru_no_memory();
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
static void* saanru_port_new(int64_t room, size_t size, char kind, void (*drop)(void*)) {
    saanru_port* p = (saanru_port*)calloc(1, sizeof *p);
    if (p) p->values = (char*)calloc((size_t)room, size);
    if (!p || !p->values) saanru_no_memory();
    pthread_mutex_init(&p->lock, NULL);
    p->room = room;
    p->size = size;
    p->kind = kind;
    p->drop = drop;
    return saanru_port_end_new(p, false);
}
static void saanru_port_free(saanru_port* p) {
    pthread_mutex_destroy(&p->lock);
    free(p->values);
    free(p);
}
static saanru_port* saanru_port_of(void* end) { return ((saanru_port_end*)end)->port; }

/* ---- Who goes on. All of this has the lock. */

/* The first task that waits here for `side` has its turn. This is its thread. */
static void saanru_port_turn(saanru_port_end* e, int side) {
    saanru_loop* l = e->loop;
    saanru_task* t = e->waiting[side].first;
    t->called = true;
    saanru_task_wake(l, t);
    if (l->hosted) saanru_task_bell(l);
}
/* A task of this thread does not wait here any more. */
static void saanru_port_heard(saanru_port_end* e, int side) {
    saanru_loop* l = e->loop;
    e->wants[side]--;
    if (e->wants[0] || e->wants[1]) return;
    e->loop = NULL;
    if (e->ear_prev) e->ear_prev->ear_next = e->ear_next; else l->ears = e->ear_next;
    if (e->ear_next) e->ear_next->ear_prev = e->ear_prev;
    e->ear_next = e->ear_prev = NULL;
}
static void saanru_port_ring(saanru_port_end* e) {
    saanru_loop* l = e->loop;
    e->rings = true;
    pthread_mutex_lock(&l->lock);
    e->rung = l->rung;
    l->rung = e;
    saanru_task_bell(l);
    pthread_mutex_unlock(&l->lock);
}
/* There is a value, or room for one: tells one who waits for that, `own` first. Whoever is on a list already
   finds out by itself. */
static void saanru_port_tell(saanru_port* p, int side, saanru_port_end* own, saanru_port_end* but) {
    if (own && own->waiting[side].first) { saanru_port_turn(own, side); return; }
    for (saanru_port_end* e = p->ends; e; e = e->next) {
        if (!e->wants[side] || e->rings || e == but) continue;
        if (e->loop != saanru_here) { saanru_port_ring(e); return; }
        if (e->waiting[side].first) { saanru_port_turn(e, side); return; }
    }
}
static void saanru_port_tell_all(saanru_port* p) {
    for (saanru_port_end* e = p->ends; e; e = e->next) {
        if (!e->loop) continue;
        if (e->loop != saanru_here) { if (!e->rings) saanru_port_ring(e); continue; }
        for (int side = 1; side >= 0; side--) while (e->waiting[side].first) saanru_port_turn(e, side);
    }
}
/* Whether only one thread can still use the port. */
static bool saanru_port_alone(const saanru_port* p) { return !p->kept && !p->ends->next; }

/* ---- Waiting. */

/* Until this task has its turn, or nobody is left who could give it one: then this is false. */
static bool saanru_port_wait(saanru_loop* l, saanru_port_end* e, int side) {
    saanru_task* me = l->now;
    me->called = false;
    saanru_queue_put(&e->waiting[side], me);
    saanru_task_park(l);
    pthread_mutex_lock(&e->port->lock);
    saanru_port_heard(e, side);
    /* One that has to stop leaves its turn to the next. */
    if (me->called && me->doomed && !me->ending) saanru_port_tell(e->port, side, e, NULL);
    pthread_mutex_unlock(&e->port->lock);
    saanru_task_mind(l);
    return me->called;
}
/* Says so before the lock is given back, or a value could come unnoticed. */
static void saanru_port_want(saanru_loop* l, saanru_port_end* e, int side) {
    e->wants[side]++;
    if (e->loop) return;
    e->loop = l;
    e->ear_next = l->ears;
    if (e->ear_next) e->ear_next->ear_prev = e;
    l->ears = e;
}

/* What the bell of this loop was for. False if that was something else. */
static bool saanru_ports_rung(saanru_loop* l) {
    pthread_mutex_lock(&l->lock);
    saanru_port_end *e = NULL, *last = l->rung;
    l->rung = NULL;
    pthread_mutex_unlock(&l->lock);
    bool any = last != NULL;
    while (last) {
        saanru_port_end* before = last->rung;
        last->rung = e;
        e = last;
        last = before;
    }
    while (e) {
        saanru_port_end* next = e->rung;
        saanru_port* p = e->port;
        if (!p) { free(e); e = next; continue; }
        pthread_mutex_lock(&p->lock);
        e->rings = false;
        for (int side = 0; side < 2; side++) {
            int64_t n = p->closed ? INT64_MAX : side == SAANRU_PORT_VALUE ? p->count : p->room - p->count;
            for (; n > 0 && e->waiting[side].first; n--) saanru_port_turn(e, side);
            if (n > 0) saanru_port_tell(p, side, NULL, e);
        }
        pthread_mutex_unlock(&p->lock);
        e = next;
    }
    return any;
}
/* Whether another thread, or C, can still have a task go on that waits here. */
static bool saanru_ports_hear(saanru_loop* l) {
    bool can = false;
    for (saanru_port_end* e = l->ears; e && !can; e = e->ear_next) {
        pthread_mutex_lock(&e->port->lock);
        can = !saanru_port_alone(e->port);
        pthread_mutex_unlock(&e->port->lock);
    }
    return can;
}
/* No task can go on: 2 if it is worth waiting, 1 if that has changed, and 0 if nothing will. A thread that was
   given a port is done with it when nobody else has it, and that is no deadlock: its tasks go on without a value. */
static int saanru_ports_stir(saanru_loop* l) {
    if (saanru_ports_hear(l)) return 2;
    /* Whoever has let go of a port may have sent something before. */
    if (saanru_ports_rung(l)) return 1;
    for (saanru_port_end* e = l->ears; e; e = e->ear_next) {
        if (!e->guest) continue;
        for (int side = 0; side < 2; side++) saanru_task_wake_all(l, &e->waiting[side]);
    }
    return l->ready.first != NULL;
}
/* The tasks of this loop never go on: its thread ends, or this is the process after a `fork`, which has no other
   thread. */
static void saanru_ports_end(saanru_loop* l, bool forked) {
    for (saanru_port_end *e = l->ears, *next; e; e = next) {
        next = e->ear_next;
        if (!forked) pthread_mutex_lock(&e->port->lock);
        e->wants[0] = e->wants[1] = 0;
        e->loop = NULL;
        e->waiting[0].first = e->waiting[0].last = e->waiting[1].first = e->waiting[1].last = NULL;
        e->ear_next = e->ear_prev = NULL;
        if (!forked) pthread_mutex_unlock(&e->port->lock);
    }
    l->ears = NULL;
    if (forked) for (saanru_port_end* e = l->rung; e; e = e->rung) e->rings = false;
    else saanru_ports_rung(l);
}

/* ---- What a program does with a port. */

static void saanru_port_share(void* end) { __atomic_add_fetch(&((saanru_port_end*)end)->owners, 1, __ATOMIC_RELAXED); }

static void saanru_port_release(void* end) {
    saanru_port_end* e = (saanru_port_end*)end;
    if (__atomic_sub_fetch(&e->owners, 1, __ATOMIC_ACQ_REL)) return;
    saanru_port* p = e->port;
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
    } else if (p->ends->loop && !p->ends->rings && saanru_port_alone(p)) saanru_port_ring(p->ends);
    pthread_mutex_unlock(&p->lock);
    /* Whoever else has the port may give it back from here on, so only who is the last looks at it. */
    if (gone) saanru_port_free(p);
    if (values && drop) for (int64_t i = 0; i < count; i++) drop(values + (size_t)((first + i) % room) * size);
    free(values);
    if (listed) e->port = NULL; else free(e);
}
/* The handle `*end` is for another thread from here on. */
static void saanru_port_move(void** end) {
    saanru_port_end* e = (saanru_port_end*)*end;
    if (!e) return;
    *end = saanru_port_end_new(e->port, true);
    saanru_port_release(e);
}

/* Moves the value at `value` to the end of the queue, and leaves zeros there. False if there is no room, which
   it waits for if it `waits`, or the port is closed. */
static bool saanru_port_put(void* end, void* value, bool waits) {
    saanru_port_end* e = (saanru_port_end*)end;
    saanru_port* p = e->port;
    saanru_loop* l = waits ? saanru_loop_get() : NULL;
    if (l) saanru_poll_open(l);
    for (;;) {
        pthread_mutex_lock(&p->lock);
        bool full = p->count == p->room;
        if (!p->closed && !full) {
            memcpy(p->values + (size_t)((p->first + p->count++) % p->room) * p->size, value, p->size);
            saanru_port_tell(p, SAANRU_PORT_VALUE, e, NULL);
            pthread_mutex_unlock(&p->lock);
            memset(value, 0, p->size);
            return true;
        }
        bool stays = l && !p->closed;
        if (stays) saanru_port_want(l, e, SAANRU_PORT_ROOM);
        pthread_mutex_unlock(&p->lock);
        if (!stays || !saanru_port_wait(l, e, SAANRU_PORT_ROOM)) return false;
    }
}

/* Moves the first value to `to`. False if there is none, and with `waits` only once none can come. */
static bool saanru_port_get(void* end, void* to, bool waits) {
    saanru_port_end* e = (saanru_port_end*)end;
    saanru_port* p = e->port;
    saanru_loop* l = waits ? saanru_loop_get() : NULL;
    if (l) {
        saanru_poll_open(l);
        /* Threads can send faster than this takes. The other tasks go on all the same. */
        if (l->streak >= SAANRU_PORT_STREAK) { l->streak = 0; saanru_task_pause(); }
    }
    for (;;) {
        pthread_mutex_lock(&p->lock);
        if (p->count) {
            memcpy(to, p->values + (size_t)p->first * p->size, p->size);
            p->first = (p->first + 1) % p->room;
            p->count--;
            saanru_port_tell(p, SAANRU_PORT_ROOM, e, NULL);
            pthread_mutex_unlock(&p->lock);
            if (l) l->streak++;
            return true;
        }
        bool stays = l && !p->closed;
        if (stays) saanru_port_want(l, e, SAANRU_PORT_VALUE);
        pthread_mutex_unlock(&p->lock);
        if (!stays) return false;
        l->streak = 0;
        if (!saanru_port_wait(l, e, SAANRU_PORT_VALUE)) return false;
    }
}

static int64_t saanru_port_len(void* end) {
    saanru_port* p = saanru_port_of(end);
    pthread_mutex_lock(&p->lock);
    int64_t n = p->count;
    pthread_mutex_unlock(&p->lock);
    return n;
}
static bool saanru_port_is_shut(void* end) { return saanru_port_is_closed(saanru_port_of(end)); }
static void saanru_port_shut(void* end) { saanru_port_close(saanru_port_of(end)); }

/* ---- What C does with one, from any thread. */
#ifdef __cplusplus
extern "C" {
#endif
saanru_port* saanru_port_keep(saanru_port* p) {
    pthread_mutex_lock(&p->lock);
    p->kept++;
    pthread_mutex_unlock(&p->lock);
    return p;
}
void saanru_port_drop(saanru_port* p) {
    pthread_mutex_lock(&p->lock);
    bool gone = --p->kept == 0 && !p->ends;
    if (!p->kept && p->ends && p->ends->loop && !p->ends->rings && saanru_port_alone(p)) saanru_port_ring(p->ends);
    pthread_mutex_unlock(&p->lock);
    if (gone) saanru_port_free(p);
}
void saanru_port_close(saanru_port* p) {
    pthread_mutex_lock(&p->lock);
    if (!p->closed) {
        p->closed = true;
        saanru_port_tell_all(p);
    }
    pthread_mutex_unlock(&p->lock);
}
bool saanru_port_is_closed(saanru_port* p) {
    pthread_mutex_lock(&p->lock);
    bool is = p->closed;
    pthread_mutex_unlock(&p->lock);
    return is;
}
static bool saanru_port_take_from_c(saanru_port* p, char kind, const void* value) {
    if (p->kind != kind) {
        char text[120];
        const char *sent = kind == 'i' ? "i64" : kind == 'f' ? "f64" : "text", *has = p->kind == 'i' ? "i64" : p->kind == 'f' ? "f64" : "String";
        snprintf(text, sizeof text, "C called `saanru_port_send_%s` for a `Port<%s>`", sent, has);
        saanru_fail("type", NULL, text, 0);
    }
    pthread_mutex_lock(&p->lock);
    bool fits = !p->closed && p->count < p->room;
    if (fits) {
        memcpy(p->values + (size_t)((p->first + p->count++) % p->room) * p->size, value, p->size);
        saanru_port_tell(p, SAANRU_PORT_VALUE, NULL, NULL);
    }
    pthread_mutex_unlock(&p->lock);
    return fits;
}
bool saanru_port_send_i64(saanru_port* p, int64_t value) { return saanru_port_take_from_c(p, 'i', &value); }
bool saanru_port_send_f64(saanru_port* p, double value) { return saanru_port_take_from_c(p, 'f', &value); }
bool saanru_port_send_text(saanru_port* p, const char* text, int64_t length) {
    saanru_string s = saanru_string_from(text, length < 0 ? (int64_t)strlen(text) : length);
    bool sent = saanru_port_take_from_c(p, 't', &s);
    if (!sent) saanru_string_drop(s);
    return sent;
}
#ifdef __cplusplus
}
#endif
