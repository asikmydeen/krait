/* The player: a queue of files that follow one another without a gap, and what of it is heard.

   Three threads have a part. That of the program says what it wants, and never waits for a file. The worker of the
   player reads files, changes their rate and speed, and puts what comes out into a ring. The one that plays takes it
   from there in `au_render`: it takes no lock, allocates nothing and asks the system for nothing but to wake the worker.

   Frames of the ring have numbers that only grow. `marks` say what is heard from which number on. A jump, such as `seek`,
   puts what comes next behind all that is there, and then tells `au_render` to go on from there. */
#define _GNU_SOURCE
#include "audio.h"
#include <saanru_port.h>
#include <errno.h>
#include <math.h>
#include <pthread.h>
#include <stdatomic.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include <unistd.h>

/* ---- A bell: `ring` from any thread, also from that which plays. */
#ifdef __APPLE__
#include <dispatch/dispatch.h>
typedef dispatch_semaphore_t au_bell;
static void au_bell_new(au_bell *b) { *b = dispatch_semaphore_create(0); }
static void au_bell_free(au_bell *b) { dispatch_release(*b); }
static void au_bell_ring(au_bell *b) { dispatch_semaphore_signal(*b); }
static void au_bell_wait(au_bell *b, int64_t ns) { dispatch_semaphore_wait(*b, ns < 0 ? DISPATCH_TIME_FOREVER : dispatch_time(DISPATCH_TIME_NOW, ns)); }
#else
#include <semaphore.h>
typedef sem_t au_bell;
static void au_bell_new(au_bell *b) { sem_init(b, 0, 0); }
static void au_bell_free(au_bell *b) { sem_destroy(b); }
static void au_bell_ring(au_bell *b) { sem_post(b); }
static void au_bell_wait(au_bell *b, int64_t ns) {
    if (ns < 0) { while (sem_wait(b) && errno == EINTR) {} return; }
    struct timespec t;
    clock_gettime(CLOCK_REALTIME, &t);
    ns += t.tv_nsec;
    t.tv_sec += ns / 1000000000;
    t.tv_nsec = ns % 1000000000;
    while (sem_timedwait(b, &t) && errno == EINTR) {}
}
#endif

static int64_t au_now(void) {
    struct timespec t;
    clock_gettime(CLOCK_MONOTONIC, &t);
    return (int64_t)t.tv_sec * 1000000000 + t.tv_nsec;
}

static void *au_need(void *p) {
    if (p) return p;
    fputs("error: out of memory\n", stderr);
    exit(2);
}
/* Room for `count` in a list that only grows. */
#define AU_ROOM(list, room, count) \
    do { if ((count) > (room)) { (room) = (count) * 2; (list) = au_need(realloc((list), (size_t)(room) * sizeof *(list))); } } while (0)

/* Frames in a list, of which the first has the number `from`. */
typedef struct { float *at; int64_t from, count, room; } au_frames;
static float *au_frames_more(au_frames *f, int64_t n) {
    AU_ROOM(f->at, f->room, (f->count + n) * 2);
    return f->at + f->count * 2;
}
/* What is before `number` is not needed any more. */
static void au_frames_drop(au_frames *f, int64_t number) {
    int64_t n = number - f->from;
    if (n < 1) return;
    if (n > f->count) n = f->count;
    memmove(f->at, f->at + n * 2, (size_t)(f->count - n) * 2 * sizeof(float));
    f->from += n;
    f->count -= n;
}

/* ---- Another rate: each new frame is a sum of those around its place, weighted with sin(x)/x, which is cut off below
   half of the lower rate, under a window of Kaiser. The next file goes on in the same sums if its rate is the same. */
enum { AU_PHASES = 512, AU_WIDTH = 48 };
typedef struct {
    int64_t from, to, next;     /* the rates, and the number of the next frame that comes out */
    int half;                   /* so many frames on each side */
    float *weights;             /* for AU_PHASES + 1 places between two frames, 2 * half each */
    au_frames in;
} au_rates;

static double au_bessel(double x) {
    double sum = 1, term = 1;
    for (int k = 1; k < 60; k++) { term *= x / (2 * k) * (x / (2 * k)); sum += term; }
    return sum;
}
static void au_rates_reset(au_rates *r) {
    r->next = 0;
    r->in.from = -r->half;
    r->in.count = 0;
    memset(au_frames_more(&r->in, r->half), 0, (size_t)r->half * 2 * sizeof(float));
    r->in.count = r->half;
}
static void au_rates_set(au_rates *r, int64_t from, int64_t to) {
    if (r->from == from && r->to == to) return;
    r->from = from;
    r->to = to;
    double cut = to < from ? (double)to / (double)from : 1;
    r->half = (int)ceil(AU_WIDTH / cut);
    int n = 2 * r->half;
    free(r->weights);
    r->weights = au_need(malloc((size_t)(AU_PHASES + 1) * (size_t)n * sizeof(float)));
    cut *= 0.95;
    for (int p = 0; p <= AU_PHASES; p++) {
        float *w = r->weights + (size_t)p * (size_t)n;
        double sum = 0;
        for (int side = 0; side < 2; side++) for (int j = 0; j < n; j++) {
            double x = j - (r->half - 1) - (double)p / AU_PHASES, wide = x / r->half;
            double v = fabs(wide) >= 1 ? 0 : (x == 0 ? 1 : sin(M_PI * cut * x) / (M_PI * cut * x)) * au_bessel(9 * sqrt(1 - wide * wide));
            if (side) w[j] = (float)(v / sum); else sum += v;
        }
    }
    au_rates_reset(r);
}
static void au_rates_run(au_rates *r, au_frames *out) {
    int n = 2 * r->half;
    for (;;) {
        int64_t whole = r->next * r->from / r->to, rest = r->next * r->from % r->to;
        if (whole + r->half >= r->in.from + r->in.count) break;
        double at = (double)rest / (double)r->to * AU_PHASES;
        int p = (int)at;
        float part = (float)(at - p), left = 0, right = 0;
        const float *a = r->weights + (size_t)p * (size_t)n, *b = a + n, *in = r->in.at + (whole - r->half + 1 - r->in.from) * 2;
        for (int j = 0; j < n; j++) {
            float w = a[j] + (b[j] - a[j]) * part;
            left += in[2 * j] * w;
            right += in[2 * j + 1] * w;
        }
        float *to = au_frames_more(out, 1);
        to[0] = left;
        to[1] = right;
        out->count++;
        r->next++;
    }
    au_frames_drop(&r->in, r->next * r->from / r->to - r->half + 1);
}

/* ---- A file. The encoder of an MP3 puts silence around the sound and notes how much, which counts when files follow
   one another. Some decoders cut it off themselves. */
typedef struct { au_source *source; int64_t rate, frames, skip, drop, at; bool cut; } au_file;

static int64_t au_big(const uint8_t *b, int n) { int64_t x = 0; while (n--) x = x << 8 | *b++; return x; }

/* How many frames come before the sound, and are left of `frames` with it. False if the file does not tell. */
static bool au_padding(const char *path, int64_t frames, int64_t *skip, int64_t *count) {
    uint8_t b[4096];
    FILE *f = fopen(path, "rb");
    if (!f) return false;
    size_t n = fread(b, 1, sizeof b, f);
    if (n > 10 && !memcmp(b, "ID3", 3)) {
        long at = 10 + ((b[6] & 127L) << 21 | (b[7] & 127L) << 14 | (b[8] & 127L) << 7 | (b[9] & 127L));
        n = fseek(f, at, SEEK_SET) ? 0 : fread(b, 1, sizeof b, f);
    }
    fclose(f);
    size_t at = 0;
    while (at + 4 < n && !b[at]) at++;
    if (at + 200 > n || b[at] != 0xff || (b[at + 1] & 0xe6) != 0xe2) return false;     /* a frame of layer 3 */
    bool one = (b[at + 1] & 0x18) == 0x18, mono = b[at + 3] >> 6 == 3;
    at += 4 + (one ? (mono ? 17 : 32) : (mono ? 9 : 17));
    if (memcmp(b + at, "Xing", 4) && memcmp(b + at, "Info", 4)) return false;
    int64_t has = au_big(b + at + 4, 4), all = au_big(b + at + 8, 4) * (one ? 1152 : 576);
    at += 8 + (has & 1 ? 4 : 0) + (has & 2 ? 4 : 0) + (has & 4 ? 100 : 0) + (has & 8 ? 4 : 0) + 21;
    if (!(has & 1) || at + 3 > n) return false;
    int64_t before = b[at] << 4 | b[at + 1] >> 4, after = (b[at + 1] & 15) << 8 | b[at + 2];
    int64_t sound = all - before - after;
    if (before + after == 0 || sound <= 0 || frames < sound) return false;
    /* macOS cuts it off for some encoders, but counts the start at rates below 32,000. */
    *skip = frames < all - (before + after) / 2 ? 0 : before + au_mp3_delay;
    *count = sound;
    return true;
}

static bool au_file_open(au_file *f, const char *path, char *why) {
    struct stat about;
    memset(f, 0, sizeof *f);
    if (stat(path, &about) || access(path, R_OK)) snprintf(why, AU_WHY, "%s", strerror(errno));
    else if (!S_ISREG(about.st_mode)) snprintf(why, AU_WHY, "this is no file");
    else f->source = au_source_open(path, &f->rate, &f->frames, why);
    if (!f->source) return false;
    /* A damaged file can claim anything: a rate beyond that of any sound, or a length of a million years. */
    if (f->rate < 1000 || f->rate > 1000000 || f->frames < 0 || f->frames / f->rate > 31536000) {
        snprintf(why, AU_WHY, "the file is damaged");
        au_source_close(f->source);
        f->source = NULL;
        return false;
    }
    f->cut = au_padding(path, f->frames, &f->skip, &f->frames);
    /* These are read, since a seek so near to the start is off by one with GStreamer. */
    f->drop = f->skip;
    return true;
}
static void au_file_close(au_file *f) {
    au_source_close(f->source);
    f->source = NULL;
}
static bool au_file_seek(au_file *f, int64_t frame) {
    if (frame < 0) frame = 0;
    if (f->frames > 0 && frame > f->frames) frame = f->frames;
    f->at = frame;
    f->drop = 0;
    return au_source_seek(f->source, f->skip + frame);
}
static int64_t au_file_read(au_file *f, float *to, int64_t n, char *why) {
    while (f->drop > 0) {
        int64_t dropped = au_source_read(f->source, to, n < f->drop ? n : f->drop, why);
        if (dropped <= 0) return dropped;
        f->drop -= dropped;
    }
    if (f->cut && n > f->frames - f->at) n = f->frames - f->at;
    n = n > 0 ? au_source_read(f->source, to, n, why) : 0;
    /* Floats can be no numbers or far from any sound, and one of them would spoil all that is computed with it. */
    for (int64_t i = 0; i < 2 * n; i++) if (!(to[i] >= -16 && to[i] <= 16)) to[i] = 0;
    if (n > 0) f->at += n;
    return n;
}

/* ---- The player. */
enum {
    AU_RING = 1 << 17,          /* frames */
    AU_HEARD = 1 << 15,
    AU_FADE = 256,              /* from what was heard to what comes after a jump */
    AU_CHUNK = 2048
};
#define AU_NEVER INT64_MAX

typedef struct { int64_t id; char *path; double length; } au_track;
/* From frame `out` of the ring on `track` is heard, at `ms` and `speed` times as fast. No track: all have ended. */
typedef struct { int64_t out, track; double ms, speed; int64_t due; } au_mark;
typedef struct { au_mark *at; int count, room; } au_marks;

struct au_player {
    pthread_t worker;
    int64_t rate;
    bool device, paced;         /* on a device; or as fast as on one, into a file. Neither: only in `kaudio_render` */
    saanru_port *events;
    FILE *file_out;             /* for `paced` */
    int64_t written;
    pthread_t beat;
    atomic_bool beats;

    /* ---- Below the lock: what the program wants, and what it can ask for. */
    pthread_mutex_t lock;
    pthread_cond_t settled;
    int64_t asked, done;        /* the wishes, and up to which one the worker has seen them */
    bool quit;
    au_track *tracks;           /* the first one is heard, or will be */
    int track_count, track_room;
    int64_t last_id;
    bool playing, over;         /* all have ended */
    bool jumps, stays;          /* to `jump_ms` of the first track, or to where it is */
    double jump_ms, speed;
    bool lands;                 /* the worker makes that jump now, and `marks` are still those from before */
    int64_t wanted;             /* the device that the program chose, or 0 for the one of the system */
    au_marks marks;
    int64_t filling;            /* the track that the worker reads */

    /* ---- Of the worker. */
    au_output *output;
    bool started;
    int64_t stops_at;
    int64_t begun;              /* the track that has begun to be heard */
    au_file file_in;
    bool empty;                 /* there is nothing more to read */
    bool drained;               /* and all of it is in the ring */
    au_rates rates;
    au_frames in;               /* at the rate of the player, with numbers since the last jump */
    int64_t natural;            /* the frame after the last one that came out */
    double ideal;               /* where it has to be for the speed */
    double now_speed;
    struct { int64_t from, track; double ms; } *begins;     /* where in `in` a file begins */
    int begin_count, begin_room;
    int64_t put;                /* the frames in the ring; `write` is what others know of */
    bool staging;               /* a jump is being made: its marks are in `staged` */
    au_marks staged;
    int64_t device_id, remade;  /* and when the output was made again last */

    /* ---- Between the worker and the thread that plays. */
    au_bell bell;
    atomic_int woken;           /* the bell has rung already */
    atomic_int busy;            /* somebody moves `read` */
    atomic_int changed;         /* the device */
    _Atomic int64_t read, write;
    _Atomic int64_t cut;        /* go on from here if this is ahead */
    _Atomic int64_t crisp;      /* a file begins here: no fading in */
    _Atomic int64_t wake_at;    /* ring the bell once `read` is there */
    atomic_bool sounds;
    _Atomic float volume;
    float ring[AU_RING * 2];

    /* ---- Of the thread that plays. */
    float gain, step;
    int fade, faded;            /* still to go, and what of `old` there is */
    float old[AU_FADE * 2];

    /* What was heard last, before `volume`. */
    _Atomic int64_t heard_count;
    _Atomic float heard[AU_HEARD * 2];  /* left and right in turns */
};

static void au_wake(au_player *p) {
    if (!atomic_exchange(&p->woken, 1)) au_bell_ring(&p->bell);
}

/* ---- What plays. */
void au_render(au_player *p, float *left, float *right, int step, int64_t frames) {
    /* The worker is at it, which it only is while nothing is heard. */
    bool mine = !atomic_exchange_explicit(&p->busy, 1, memory_order_acquire);
    int64_t i = 0, read = 0;
    if (mine) {
        int64_t cut = atomic_load_explicit(&p->cut, memory_order_acquire), write = atomic_load_explicit(&p->write, memory_order_acquire);
        int64_t heard = atomic_load_explicit(&p->heard_count, memory_order_relaxed);
        bool on = atomic_load_explicit(&p->sounds, memory_order_relaxed);
        float goal = on ? atomic_load_explicit(&p->volume, memory_order_relaxed) : 0;
        read = atomic_load_explicit(&p->read, memory_order_relaxed);
        if (cut > read) {
            if (p->gain > 0) {
                p->fade = AU_FADE;
                p->faded = (int)(cut - read < AU_FADE ? cut - read : AU_FADE);
                for (int k = 0; k < p->faded; k++) memcpy(p->old + k * 2, p->ring + (read + k) % AU_RING * 2, 2 * sizeof(float));
            }
            read = cut;
        }
        if (p->gain == 0 && read == atomic_load_explicit(&p->crisp, memory_order_relaxed)) p->gain = goal;
        for (; i < frames && (on || p->gain > 0); i++) {
            float l = 0, r = 0;
            if (read < write) {
                const float *at = p->ring + read % AU_RING * 2;
                l = at[0];
                r = at[1];
                read++;
            }
            if (p->fade > 0) {
                int k = AU_FADE - p->fade--;
                float g = (float)k / AU_FADE;
                l *= g;
                r *= g;
                if (k < p->faded) { l += p->old[k * 2] * (1 - g); r += p->old[k * 2 + 1] * (1 - g); }
            }
            atomic_store_explicit(&p->heard[heard % AU_HEARD * 2], l, memory_order_relaxed);
            atomic_store_explicit(&p->heard[heard++ % AU_HEARD * 2 + 1], r, memory_order_relaxed);
            if (p->gain < goal) p->gain = p->gain + p->step < goal ? p->gain + p->step : goal;
            else if (p->gain > goal) p->gain = p->gain - p->step > goal ? p->gain - p->step : goal;
            left[i * step] = l * p->gain;
            right[i * step] = r * p->gain;
        }
        atomic_store_explicit(&p->heard_count, heard, memory_order_release);
        atomic_store(&p->read, read);
        atomic_store_explicit(&p->busy, 0, memory_order_release);
        if (read >= atomic_load(&p->wake_at)) au_wake(p);
    }
    for (; i < frames; i++) left[i * step] = right[i * step] = 0;
}

void au_device_changed(au_player *p) {
    atomic_store(&p->changed, 1);
    au_wake(p);
}

/* As fast as a device would: 5 ms at a time. */
static void *au_beat(void *arg) {
    au_player *p = arg;
    char why[AU_WHY] = "";
    int64_t block = p->rate / 200, since = au_now(), given = 0;
    float *to = au_need(malloc((size_t)block * 2 * sizeof(float)));
    while (atomic_load(&p->beats)) {
        int64_t due = (int64_t)((double)(au_now() - since) * (double)p->rate / 1e9);
        if (given + block > due) { usleep(2000); continue; }
        if (!au_output_pull(p->output, to, block, why)) break;
        if (p->file_out) p->written += (int64_t)fwrite(to, 2 * sizeof(float), (size_t)block, p->file_out);
        given += block;
    }
    free(to);
    return NULL;
}

/* The start of a WAV file with floats. */
static void au_wav(FILE *f, int64_t rate, int64_t frames) {
    uint32_t bytes = (uint32_t)(frames * 8), head[] = {
        0x46464952, 50 + bytes, 0x45564157,                                 /* RIFF .. WAVE */
        0x20746d66, 18, 3 | 2 << 16, (uint32_t)rate, (uint32_t)rate * 8,    /* fmt: floats, two channels */
        8 | 32 << 16
    };
    rewind(f);
    fwrite(head, sizeof head, 1, f);
    fwrite("\0\0fact\4\0\0\0", 10, 1, f);
    fwrite(&(uint32_t){ (uint32_t)frames }, 4, 1, f);
    fwrite("data", 4, 1, f);
    fwrite(&bytes, 4, 1, f);
}

/* ---- The worker. */
static void au_tell(au_player *p, char what, int64_t track, const char *more) {
    char text[AU_WHY + 40];
    int n = snprintf(text, sizeof text, "%c%lld %s", what, (long long)track, more);
    saanru_port_send_text(p->events, text, n < (int)sizeof text ? n : (int)sizeof text - 1);
}

static void au_mark_put(au_marks *m, au_mark mark) {
    AU_ROOM(m->at, m->room, m->count + 1);
    m->at[m->count++] = mark;
}
static void au_mark_add(au_player *p, int64_t out, int64_t track, double ms) {
    au_mark mark = { out, track, ms, p->now_speed, 0 };
    if (p->staging) { au_mark_put(&p->staged, mark); return; }
    pthread_mutex_lock(&p->lock);
    au_mark_put(&p->marks, mark);
    pthread_mutex_unlock(&p->lock);
}

/* The place of a track in the list, or -1. With the lock, as the next ones. */
static int au_track_at(const au_player *p, int64_t id) {
    for (int i = 0; i < p->track_count; i++) if (p->tracks[i].id == id) return i;
    return -1;
}
/* Takes `n` tracks from the list, the first one from place `at`. */
static void au_track_take(au_player *p, int at, int n) {
    if (!n) return;
    for (int i = 0; i < n; i++) free(p->tracks[at + i].path);
    memmove(p->tracks + at, p->tracks + at + n, (size_t)(p->track_count - at - n) * sizeof *p->tracks);
    p->track_count -= n;
}
/* Where the first track is, in ms. */
static double au_place(const au_player *p) {
    if (!p->track_count) return 0;
    if ((p->jumps && !p->stays) || p->lands) return p->jump_ms;
    const au_track *t = &p->tracks[0];
    if (p->over) return t->length;
    int64_t read = atomic_load(&p->read);
    double ms = 0;
    for (int i = 0; i < p->marks.count; i++) {
        const au_mark *m = &p->marks.at[i];
        if (m->track != t->id || (i && m->out > read)) continue;
        ms = m->ms + (double)(read > m->out ? read - m->out : 0) * m->speed * 1000 / (double)p->rate;
    }
    return t->length > 0 && ms > t->length ? t->length : ms;
}

/* Opens a file for the worker. Why it cannot goes to the program. */
static bool au_begin(au_player *p, int64_t id, const char *path, double ms) {
    char why[AU_WHY] = "";
    au_file *f = &p->file_in;
    au_file_close(f);
    bool good = au_file_open(f, path, why);
    pthread_mutex_lock(&p->lock);
    p->filling = good ? id : 0;
    int at = au_track_at(p, id);
    if (at >= 0 && good) p->tracks[at].length = (double)f->frames * 1000 / (double)f->rate;
    if (at >= 0 && !good) au_track_take(p, at, 1);
    pthread_mutex_unlock(&p->lock);
    if (!good) au_tell(p, 'f', id, why);
    else if (ms > 0) au_file_seek(f, llround(ms * (double)f->rate / 1000));
    return good;
}

/* So many frames of what was read are still to come out of the change of the rate. */
static int64_t au_rates_left(const au_rates *r) {
    if (r->from == r->to || !r->from) return 0;
    return ((r->in.from + r->in.count) * r->to + r->from - 1) / r->from - r->next;
}
/* The file that is read from now on begins here, at `ms`. */
static void au_begins(au_player *p, int64_t track, double ms) {
    AU_ROOM(p->begins, p->begin_room, p->begin_count + 1);
    p->begins[p->begin_count].from = p->in.from + p->in.count + au_rates_left(&p->rates);
    p->begins[p->begin_count].track = track;
    p->begins[p->begin_count++].ms = ms;
}

/* The last frames wait for others that do not come. */
static void au_rates_end(au_player *p) {
    au_rates *r = &p->rates;
    if (r->from == r->to || !r->from) return;
    int64_t most = p->in.count + au_rates_left(r);
    memset(au_frames_more(&r->in, r->half + 1), 0, (size_t)(r->half + 1) * 2 * sizeof(float));
    r->in.count += r->half + 1;
    au_rates_run(r, &p->in);
    if (p->in.count > most) p->in.count = most;
    au_rates_reset(r);
}

/* Goes on with the track behind the one that was read. False if there is none. */
static bool au_next(au_player *p, int64_t after) {
    for (;;) {
        pthread_mutex_lock(&p->lock);
        int at = au_track_at(p, after) + 1;
        bool more = after && at > 0 && at < p->track_count && !p->over;
        int64_t id = more ? p->tracks[at].id : 0;
        char *path = more ? au_need(strdup(p->tracks[at].path)) : NULL;
        pthread_mutex_unlock(&p->lock);
        if (!more) return false;
        bool good = au_begin(p, id, path, 0);
        free(path);
        if (!good) {
            pthread_mutex_lock(&p->lock);
            p->filling = after;
            pthread_mutex_unlock(&p->lock);
            continue;
        }
        if (p->rates.from != p->file_in.rate) {
            au_rates_end(p);
            au_rates_set(&p->rates, p->file_in.rate, p->rate);
        }
        au_begins(p, id, 0);
        return true;
    }
}

/* Reads a piece more into `in`, or notes that there is none. */
static void au_read(au_player *p) {
    char why[AU_WHY] = "";
    au_rates *r = &p->rates;
    bool same = r->from == r->to;
    au_frames *to = same ? &p->in : &r->in;
    int64_t n = p->file_in.source ? au_file_read(&p->file_in, au_frames_more(to, AU_CHUNK), AU_CHUNK, why) : 0;
    if (n > 0) {
        to->count += n;
        if (!same) au_rates_run(r, &p->in);
        return;
    }
    int64_t ended = p->filling;
    if (n < 0) au_tell(p, 'f', ended, why);
    if (au_next(p, ended)) return;
    au_rates_end(p);
    p->empty = true;
}

/* A frame of `in`; there is silence around. */
static const float *au_at(const au_player *p, int64_t number) {
    static const float none[2] = { 0, 0 };
    int64_t i = number - p->in.from;
    return i >= 0 && i < p->in.count ? p->in.at + i * 2 : none;
}

/* Where near `ideal` the sound goes on as it would after `natural`: other places would crackle. */
static int64_t au_alike(const au_player *p, int64_t ideal, int64_t overlap, int64_t reach) {
    int64_t best = 0;
    double most = -1e300;
    for (int round = 0; round < 2; round++) {
        int64_t from = round ? best - 7 : -reach, to = round ? best + 7 : reach;
        for (int64_t o = from; o <= to; o += round ? 1 : 8) {
            double product = 0, power = 1e-9;
            for (int64_t i = 0; i < overlap; i += round ? 1 : 4) {
                const float *a = au_at(p, p->natural + i), *b = au_at(p, ideal + o + i);
                double x = a[0] + a[1], y = b[0] + b[1];
                product += x * y;
                power += y * y;
            }
            double like = product / sqrt(power);
            if (like > most) { most = like; best = o; }
        }
    }
    return ideal + best;
}

/* Puts some frames into the ring, or notes that there are none. */
static void au_step(au_player *p) {
    int64_t reach = p->rate / 100, overlap = p->rate / 100, block = p->rate / 20, n;
    double speed = p->now_speed;
    int64_t needs = p->natural + AU_CHUNK;
    if (speed != 1) needs = (int64_t)p->ideal + reach + overlap + block;
    if (speed != 1 && needs < p->natural + overlap) needs = p->natural + overlap;
    while (!p->empty && p->in.from + p->in.count < needs) au_read(p);

    int64_t end = p->in.from + p->in.count, start = p->natural;
    if (speed == 1) n = end - start < AU_CHUNK ? end - start : AU_CHUNK;
    else {
        double left = ((double)end - p->ideal) / speed;
        n = left < (double)block ? (int64_t)ceil(left) : block;
        /* When it is slow, the last frames are heard more than once. */
        int64_t near = (int64_t)p->ideal < end - n - reach ? (int64_t)p->ideal : end - n - reach;
        if (near < 0) near = 0;
        if (n > 0 && (double)p->natural != p->ideal) start = au_alike(p, near, overlap, reach);
    }
    double upto = p->ideal + (double)(n > 0 ? n : 0) * speed;
    int told = 0;
    for (; told < p->begin_count && (n <= 0 || (double)p->begins[told].from < upto); told++) {
        double ahead = ((double)p->begins[told].from - p->ideal) / speed;
        au_mark_add(p, p->put + (ahead > 0 ? (int64_t)ceil(ahead) : 0), p->begins[told].track, p->begins[told].ms);
    }
    p->begin_count -= told;
    if (told) memmove(p->begins, p->begins + told, (size_t)p->begin_count * sizeof *p->begins);
    if (n <= 0) {
        au_mark_add(p, p->put, 0, 0);
        p->drained = true;
        p->natural = end;
        p->ideal = (double)end;
        return;
    }
    for (int64_t i = 0; i < n; i++) {
        const float *from = au_at(p, start + i);
        float *to = p->ring + (p->put + i) % AU_RING * 2;
        to[0] = from[0];
        to[1] = from[1];
        if (start != p->natural && i < overlap) {
            const float *old = au_at(p, p->natural + i);
            float g = (float)i / (float)overlap;
            to[0] = to[0] * g + old[0] * (1 - g);
            to[1] = to[1] * g + old[1] * (1 - g);
        }
    }
    p->put += n;
    p->natural = start + n;
    p->ideal = speed == 1 ? (double)p->natural : upto;
    int64_t keep = speed == 1 ? p->natural : (int64_t)p->ideal - block - 2 * reach;
    au_frames_drop(&p->in, keep < p->natural ? keep : p->natural);
    if (!p->staging) atomic_store_explicit(&p->write, p->put, memory_order_release);
}

/* Nobody plays, so the worker does what `au_render` would do about a jump. */
static void au_settle(au_player *p) {
    if (atomic_exchange_explicit(&p->busy, 1, memory_order_acquire)) return;
    int64_t cut = atomic_load(&p->cut);
    if (cut > atomic_load(&p->read)) atomic_store(&p->read, cut);
    atomic_store_explicit(&p->busy, 0, memory_order_release);
}

static void au_jump(au_player *p) {
    pthread_mutex_lock(&p->lock);
    if (!p->jumps) { pthread_mutex_unlock(&p->lock); return; }
    double ms = p->stays ? au_place(p) : p->jump_ms;
    int64_t id = p->track_count ? p->tracks[0].id : 0;
    char *path = id ? au_need(strdup(p->tracks[0].path)) : NULL;
    bool same = id && p->file_in.source && p->filling == id;
    p->now_speed = p->speed;
    if (!id) {
        p->marks.count = 0;
        p->playing = false;
        p->filling = 0;
        p->begun = 0;
    }
    p->jumps = p->stays = false;
    p->jump_ms = ms;
    p->lands = id != 0;
    pthread_mutex_unlock(&p->lock);

    int64_t begin = p->put = atomic_load(&p->write);
    p->in.from = p->in.count = 0;
    p->natural = 0;
    p->ideal = 0;
    p->begin_count = 0;
    p->empty = p->drained = false;
    if (!id) {
        au_file_close(&p->file_in);
        p->empty = p->drained = true;
        atomic_store(&p->cut, begin);
        if (!p->started) au_settle(p);
        return;
    }
    if (same) same = au_file_seek(&p->file_in, llround(ms * (double)p->file_in.rate / 1000));
    bool good = same || au_begin(p, id, path, ms);
    free(path);
    if (!good) {
        /* The next one is heard instead. */
        pthread_mutex_lock(&p->lock);
        p->lands = false;
        if (!p->jumps) { p->jumps = true; p->jump_ms = 0; }
        pthread_mutex_unlock(&p->lock);
        p->empty = p->drained = true;
        return;
    }
    au_rates_set(&p->rates, p->file_in.rate, p->rate);
    au_rates_reset(&p->rates);
    au_begins(p, id, ms);
    p->staging = true;
    p->staged.count = 0;
    int64_t most = p->rate / 20 + AU_CHUNK;
    bool runs = p->started && (p->device || p->paced);
    while (!p->drained && p->put < begin + AU_FADE) {
        for (int tries = 0; p->put + most > atomic_load(&p->read) + AU_RING; tries++) {
            if (!runs || tries > 40) au_settle(p); else usleep(500);
        }
        au_step(p);
    }
    p->staging = false;
    pthread_mutex_lock(&p->lock);
    p->lands = false;
    bool late = p->jumps && !p->stays;
    if (!late) {
        au_marks old = p->marks;
        p->marks = p->staged;
        p->staged = old;
        p->over = false;
    }
    pthread_mutex_unlock(&p->lock);
    if (late) return;           /* the program wants to be elsewhere by now */
    if (ms <= 0) atomic_store(&p->crisp, begin);
    atomic_store(&p->write, p->put);
    atomic_store(&p->cut, begin);
    if (!p->started) au_settle(p);
}

/* Fills the ring for half a second. */
static void au_fill(au_player *p) {
    int64_t enough = p->rate / 2 < AU_RING / 4 ? p->rate / 2 : AU_RING / 4;
    for (;;) {
        pthread_mutex_lock(&p->lock);
        bool jumps = p->jumps;
        pthread_mutex_unlock(&p->lock);
        int64_t from = atomic_load(&p->read), cut = atomic_load(&p->cut);
        if (jumps || p->put - (cut > from ? cut : from) >= enough || p->put + p->rate / 20 + AU_CHUNK > from + AU_RING) break;
        if (p->drained) {
            /* A track may have come behind the last one. */
            int64_t last = p->filling;
            if (!last || !au_next(p, last)) break;
            pthread_mutex_lock(&p->lock);
            if (p->marks.count && !p->marks.at[p->marks.count - 1].track) p->marks.count--;
            pthread_mutex_unlock(&p->lock);
            p->empty = p->drained = false;
        }
        au_step(p);
    }
    atomic_store(&p->wake_at, p->drained ? AU_NEVER : p->put - enough / 2);
}

/* Tells the program what is heard now. Gives the time when there will be more to tell, or AU_NEVER. */
static int64_t au_events(au_player *p) {
    int64_t delay = -1;
    for (;;) {
        pthread_mutex_lock(&p->lock);
        /* The first of these is what is heard. */
        int at = p->marks.count && p->marks.at[0].track == p->begun && p->begun ? 1 : 0;
        while (at < p->marks.count && p->marks.at[at].track == p->begun && p->begun) at++;
        if (p->jumps || at >= p->marks.count) { pthread_mutex_unlock(&p->lock); return AU_NEVER; }
        au_mark *m = &p->marks.at[at], mark = *m;
        /* A file has begun once a frame of it is heard, and ended when the last one was. */
        bool natural = at > 0, none = at + 1 < p->marks.count && p->marks.at[at + 1].out == mark.out;
        int64_t out = mark.out + (natural || !mark.track || none ? 0 : 1);
        if (atomic_load(&p->read) < out) {
            /* The bell rings when it is there, unless that was just now. */
            if (out < atomic_load(&p->wake_at)) atomic_store(&p->wake_at, out);
            bool passed = atomic_load(&p->read) >= out;
            pthread_mutex_unlock(&p->lock);
            if (passed) continue;
            return AU_NEVER;
        }
        if (!p->playing) { pthread_mutex_unlock(&p->lock); return AU_NEVER; }
        if (delay < 0) delay = p->device && p->started ? au_output_delay(p->output) * 1000000000 / p->rate : 0;
        int64_t now = au_now();
        if (!m->due) m->due = now + delay;
        if (m->due > now) { int64_t due = m->due; pthread_mutex_unlock(&p->lock); return due; }
        int64_t before = p->begun;
        bool ends = before && (natural || !mark.track);
        if (mark.track) {
            int place = au_track_at(p, mark.track);
            if (place > 0) au_track_take(p, 0, place);
            memmove(p->marks.at, p->marks.at + at, (size_t)(p->marks.count - at) * sizeof *p->marks.at);
            p->marks.count -= at;
        } else {
            p->marks.count = 0;
            /* A track that came just now is still heard. */
            if (p->track_count < 2) { p->over = true; p->playing = false; }
        }
        p->begun = mark.track;
        pthread_mutex_unlock(&p->lock);
        if (ends) au_tell(p, 'e', before, "");
        if (mark.track) au_tell(p, 's', mark.track, "");
    }
}

static bool au_start(au_player *p, char *why) {
    if (!au_output_start(p->output, why)) return false;
    p->started = true;
    if (p->paced) {
        atomic_store(&p->beats, true);
        pthread_create(&p->beat, NULL, au_beat, p);
    }
    return true;
}
static void au_stop(au_player *p) {
    if (!p->started) return;
    if (p->paced) {
        atomic_store(&p->beats, false);
        pthread_join(p->beat, NULL);
    }
    au_output_stop(p->output);
    p->started = false;
}

static void au_fails(au_player *p, int64_t track, const char *why) {
    pthread_mutex_lock(&p->lock);
    p->playing = false;
    pthread_mutex_unlock(&p->lock);
    atomic_store(&p->sounds, false);
    au_tell(p, 'f', track, why);
}

/* Opens and stops what plays, as the program wants. Gives the time to come again, or AU_NEVER. */
static int64_t au_outputs(au_player *p) {
    char why[AU_WHY] = "";
    bool changed = atomic_exchange(&p->changed, 0);
    pthread_mutex_lock(&p->lock);
    bool on = p->playing && p->track_count;
    int64_t track = on ? p->tracks[0].id : 0;
    int64_t wanted = p->wanted;
    pthread_mutex_unlock(&p->lock);
    atomic_store(&p->sounds, on);
    if (changed && p->output && (p->device || p->paced)) {
        char name[200];
        int64_t now = au_now();
        /* The device that should play now: the one the program chose while it is there, and else the one of the system. */
        int64_t id = au_output_device(p->output, name, sizeof name);
        if (wanted > 0 && au_device_alive(wanted)) id = au_device_name(wanted, name, sizeof name);
        else if (wanted == 0 && id > 0) {
            int64_t system = au_device_name(0, name, sizeof name);
            if (system > 0) id = system;
        }
        if (wanted > 0 && id != wanted) {
            /* It is gone, and the wish with it. */
            pthread_mutex_lock(&p->lock);
            p->wanted = 0;
            pthread_mutex_unlock(&p->lock);
            wanted = 0;
        }
        bool other = id != p->device_id, broken = p->started && !au_output_runs(p->output);
        if (broken || (other && !au_device_moves)) {
            au_stop(p);
            au_output_free(p->output);
            p->output = NULL;
            /* Once more can help, and more often would never end. */
            if (!other && on && now - p->remade < 2000000000) {
                au_fails(p, track, "the device stops again and again");
                on = false;
            }
            p->remade = now;
        }
        p->device_id = id;
        if (other) au_tell(p, 'd', 0, name);
    }
    if (on) p->stops_at = 0;
    if (on && !p->started) {
        if (!p->output) {
            char name[200];
            p->output = au_output_new(p, p->device, p->rate, wanted, why);
            if (p->output) p->device_id = au_output_device(p->output, name, sizeof name);
        }
        if (!p->output || !au_start(p, why)) au_fails(p, track, why);
    }
    if (on || !p->started || (!p->device && !p->paced)) return AU_NEVER;
    /* It fades out, and may be wanted again soon. */
    if (!p->stops_at) p->stops_at = au_now() + 500000000;
    if (au_now() < p->stops_at) return p->stops_at;
    p->stops_at = 0;
    au_stop(p);
    return AU_NEVER;
}

static void *au_work(void *arg) {
    au_player *p = arg;
#ifdef __APPLE__
    pthread_setname_np("audio");
    pthread_set_qos_class_self_np(QOS_CLASS_USER_INTERACTIVE, 0);
#else
    pthread_setname_np(pthread_self(), "audio");
#endif
    for (;;) {
        atomic_store(&p->woken, 0);
        pthread_mutex_lock(&p->lock);
        int64_t asked = p->asked;
        bool quit = p->quit;
        pthread_mutex_unlock(&p->lock);
        if (quit) break;
        au_jump(p);
        au_fill(p);
        int64_t told = au_events(p), next = au_outputs(p);
        if (told < next) next = told;
        pthread_mutex_lock(&p->lock);
        bool again = p->jumps || p->asked != asked;
        if (!again) { p->done = asked; pthread_cond_broadcast(&p->settled); }
        pthread_mutex_unlock(&p->lock);
        if (again) continue;
        int64_t wait = next == AU_NEVER ? -1 : next - au_now();
        if (next == AU_NEVER || wait > 0) au_bell_wait(&p->bell, wait);
    }
    return NULL;
}

/* ---- What a program calls. */
static void au_unlock(au_player *p) {
    p->asked++;
    pthread_mutex_unlock(&p->lock);
    au_wake(p);
}

/* `kind` 0 plays on the device, 1 goes into the file `path` as fast as on one, and 2 is only for `kaudio_render`. */
au_player *kaudio_new(int64_t kind, const char *path, int64_t rate, saanru_port *events, char *why) {
    if (kind == 0) rate = au_device_rate();
    if (rate < 8000 || rate > 384000) {
        if (kind) { snprintf(why, AU_WHY, "%lld frames in a second are none that sound can have", (long long)rate); return NULL; }
        rate = 48000;
    }
    FILE *file = NULL;
    if (kind == 1 && path[0]) {
        file = fopen(path, "wb");
        if (!file) { snprintf(why, AU_WHY, "cannot write %.300s: %s", path, strerror(errno)); return NULL; }
        au_wav(file, rate, 0);
    }
    au_player *p = au_need(calloc(1, sizeof *p));
    p->rate = rate;
    p->device = kind == 0;
    p->paced = kind == 1;
    p->file_out = file;
    p->step = 100 / (float)rate;
    p->speed = p->now_speed = 1;
    p->empty = p->drained = true;
    atomic_init(&p->volume, 1);
    atomic_init(&p->crisp, -1);
    atomic_init(&p->wake_at, AU_NEVER);
    pthread_mutex_init(&p->lock, NULL);
    pthread_cond_init(&p->settled, NULL);
    au_bell_new(&p->bell);
    p->events = saanru_port_keep(events);
    if (kind == 2) {
        p->output = au_output_new(p, false, rate, 0, why);
        p->started = p->output && au_output_start(p->output, why);
        if (!p->started) goto fails;
    }
    if (pthread_create(&p->worker, NULL, au_work, p) == 0) return p;
    snprintf(why, AU_WHY, "the system starts no thread more");
fails:
    au_output_free(p->output);
    saanru_port_drop(p->events);
    au_bell_free(&p->bell);
    free(p);
    return NULL;
}

void kaudio_free(au_player *p) {
    pthread_mutex_lock(&p->lock);
    p->quit = true;
    au_unlock(p);
    pthread_join(p->worker, NULL);
    au_stop(p);
    au_output_free(p->output);
    if (p->file_out) {
        au_wav(p->file_out, p->rate, p->written);
        fclose(p->file_out);
    }
    saanru_port_close(p->events);
    saanru_port_drop(p->events);
    au_file_close(&p->file_in);
    au_track_take(p, 0, p->track_count);
    free(p->tracks);
    free(p->marks.at);
    free(p->staged.at);
    free(p->begins);
    free(p->in.at);
    free(p->rates.in.at);
    free(p->rates.weights);
    au_bell_free(&p->bell);
    pthread_cond_destroy(&p->settled);
    pthread_mutex_destroy(&p->lock);
    free(p);
}

/* Puts a file behind the others, or in the place of all. Gives its number. */
int64_t kaudio_add(au_player *p, const char *path, bool instead) {
    pthread_mutex_lock(&p->lock);
    if (instead) au_track_take(p, 0, p->track_count);
    AU_ROOM(p->tracks, p->track_room, p->track_count + 1);
    int64_t id = ++p->last_id;
    p->tracks[p->track_count++] = (au_track){ id, au_need(strdup(path)), 0 };
    if (p->track_count == 1) {
        p->jumps = true;
        p->stays = p->over = false;
        p->jump_ms = 0;
    }
    au_unlock(p);
    return id;
}

/* The next track instead of this one. False if there is none; then this one has ended. */
static bool au_leave(au_player *p) {
    if (p->track_count) au_track_take(p, 0, 1);
    p->jumps = true;
    p->stays = p->over = false;
    p->jump_ms = 0;
    return p->track_count > 0;
}
bool kaudio_skip(au_player *p) {
    pthread_mutex_lock(&p->lock);
    bool more = au_leave(p);
    au_unlock(p);
    return more;
}

/* What was put behind the first track goes. */
void kaudio_clear(au_player *p) {
    pthread_mutex_lock(&p->lock);
    if (p->track_count > 1) {
        bool begun = p->filling && p->filling != p->tracks[0].id;
        au_track_take(p, 1, p->track_count - 1);
        if (begun && !p->jumps && !p->over) p->jumps = p->stays = true;
    }
    au_unlock(p);
}

void kaudio_play(au_player *p, bool on) {
    pthread_mutex_lock(&p->lock);
    if (on && p->over) {
        /* All was heard: what came since, or the last one again. */
        if (p->track_count > 1) au_track_take(p, 0, 1);
        p->jumps = true;
        p->stays = p->over = false;
        p->jump_ms = 0;
    }
    p->playing = on && p->track_count > 0;
    au_unlock(p);
}

void kaudio_seek(au_player *p, int64_t ms) {
    pthread_mutex_lock(&p->lock);
    if (p->track_count) {
        double most = p->tracks[0].length;
        p->jumps = true;
        p->stays = p->over = false;
        p->jump_ms = ms < 0 ? 0 : most > 0 && (double)ms > most ? most : (double)ms;
    }
    au_unlock(p);
}

void kaudio_volume(au_player *p, double volume) { atomic_store(&p->volume, (float)volume); }

void kaudio_speed(au_player *p, double speed) {
    pthread_mutex_lock(&p->lock);
    if (speed != p->speed && p->track_count && !p->jumps && !p->over) p->jumps = p->stays = true;
    p->speed = speed;
    au_unlock(p);
}

/* 0 is the place in ms, 1 the length, 2 the number of the track, 3 whether it plays, and 4 the frames in a second. */
int64_t kaudio_state(au_player *p, int64_t what) {
    pthread_mutex_lock(&p->lock);
    int64_t n = what == 0 ? llround(au_place(p)) : what == 1 ? (p->track_count ? llround(p->tracks[0].length) : 0)
        : what == 2 ? (p->track_count ? p->tracks[0].id : 0) : what == 3 ? p->playing : p->rate;
    pthread_mutex_unlock(&p->lock);
    return n;
}

/* The last `n` frames that were heard, both ears in one, or `both` in turns. */
void kaudio_heard(au_player *p, double *to, int64_t n, bool both) {
    int64_t end;
    do {
        end = atomic_load_explicit(&p->heard_count, memory_order_acquire);
        bool on = atomic_load(&p->sounds);
        for (int64_t i = 0; i < n; i++) {
            int64_t at = end - n + i;
            bool there = on && at >= 0 && n - i <= AU_HEARD / 2;
            double l = there ? (double)atomic_load_explicit(&p->heard[at % AU_HEARD * 2], memory_order_relaxed) : 0;
            double r = there ? (double)atomic_load_explicit(&p->heard[at % AU_HEARD * 2 + 1], memory_order_relaxed) : 0;
            if (both) { to[2 * i] = l; to[2 * i + 1] = r; } else to[i] = (l + r) / 2;
        }
        atomic_thread_fence(memory_order_acquire);
    } while (atomic_load_explicit(&p->heard_count, memory_order_relaxed) - end > AU_HEARD / 4);
}

/* Until the worker has done all that it was asked for. */
static void au_sync(au_player *p) {
    pthread_mutex_lock(&p->lock);
    int64_t asked = ++p->asked;
    au_wake(p);
    while (p->done < asked) pthread_cond_wait(&p->settled, &p->lock);
    pthread_mutex_unlock(&p->lock);
}
bool kaudio_render(au_player *p, float *to, int64_t frames, char *why) {
    int64_t piece = p->rate / 8 < 4096 ? p->rate / 8 : 4096;
    bool good = true;
    for (int64_t done = 0; done < frames && good; done += piece) {
        au_sync(p);
        good = au_output_pull(p->output, to + done * 2, frames - done < piece ? frames - done : piece, why);
    }
    au_sync(p);
    return good;
}

/* ---- The devices. */
/* The device number `index` of those that can play now, the chosen one first and then the one of the system: its `uid`, its
   `name` and its kind. `flags` has 1 when it is the one of the system and 2 when it is chosen. -1 when there is no such one. */
int64_t kaudio_device(au_player *p, int64_t index, char *uid, char *name, int64_t *flags) {
    pthread_mutex_lock(&p->lock);
    int64_t chosen = p->wanted;
    pthread_mutex_unlock(&p->lock);
    au_device_info all[32];
    int64_t count = au_devices_list(all, 32, chosen);
    uid[0] = name[0] = 0;
    *flags = 0;
    if (index < 0 || index >= count) return -1;
    snprintf(uid, sizeof all[index].uid, "%s", all[index].uid);
    snprintf(name, sizeof all[index].name, "%s", all[index].name);
    *flags = (all[index].is_default ? 1 : 0) | (all[index].chosen ? 2 : 0);
    return all[index].kind;
}

/* The sound goes to the device with this `uid`, or to the one of the system for "". What plays is made again for it,
   and goes on where it was. */
bool kaudio_device_choose(au_player *p, const char *uid, char *why) {
    if (!p->device) { snprintf(why, AU_WHY, "this player does not play on a device"); return false; }
    int64_t id = uid[0] ? au_device_of(uid) : 0;
    if (uid[0] && !au_device_alive(id)) { snprintf(why, AU_WHY, "there is no such device now"); return false; }
    pthread_mutex_lock(&p->lock);
    p->wanted = id;
    pthread_mutex_unlock(&p->lock);
    au_device_changed(p);
    return true;
}

/* The length of a file in ms, or -1. */
int64_t kaudio_length(const char *path, char *why) {
    au_file f;
    if (!au_file_open(&f, path, why)) return -1;
    au_file_close(&f);
    return llround((double)f.frames * 1000 / (double)f.rate);
}

/* `bytes` as a text of Saanru, whatever they are. */
void kaudio_text(saanru_port *to, const void *bytes, int64_t n) { saanru_port_send_text(to, bytes, n); }
