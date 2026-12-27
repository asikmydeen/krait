/* What the languages whose objects a program can hold have in common. */
#include <pthread.h>

/* What went wrong in an expression that has a `Result`. */
typedef struct { char* text; } krait_failure;
static void krait_failure_drop(krait_failure* f) { free(f->text); f->text = NULL; }
/* Whether the program ends when that is nobody's to have. */
static bool krait_is_last(const krait_failure* failure) {
#ifdef KRAIT_LIBRARY
    if (krait_catch) return false;
#endif
#ifdef KRAIT_TASKS
    if (krait_here && krait_here->now->guarded) return false;
#endif
    return !failure;
}

#ifdef KRAIT_TASKS
#define KRAIT_ON_THREAD(f, x) krait_task_on_thread(f, x)
#else
#define KRAIT_ON_THREAD(f, x) f(x)
#endif

/* An error of Krait in a function that another language calls, where it does not end the
   program. It cannot jump over what that language has on the stack, so it is an exception
   there, and the error that it was again after the operation that led to it, whatever became
   of the exception. */
typedef struct { const char *kind, *fn; char* text; int at; } krait_stopped;
/* That of the operation which this thread does, if there is one. While it waits in such a
   function, other tasks have operations of their own. */
static _Thread_local krait_stopped* krait_doing;
static void krait_do(krait_stopped* stopped, void (*job)(void*), void* arg) {
    krait_stopped* outer = krait_doing;
    krait_doing = stopped;
    KRAIT_ON_THREAD(job, arg);
    krait_doing = outer;
}
static void krait_stop(krait_stopped it) {
    if (!krait_doing) { free(it.text); return; }
    free(krait_doing->text);
    *krait_doing = it;
}
static void krait_stop_again(krait_stopped* it) {
#ifdef KRAIT_LIBRARY
    snprintf(krait_error_text, sizeof krait_error_text, "%s", it->text);
    free(it->text);
    krait_failed = 1;
    KRAIT_SETTLE();
    _longjmp(*krait_catch, 1);
#else
    krait_fail_with(it->kind, it->fn, it->text, it->at);
#endif
}

/* Code of another language in one file of the program, and the module that it became. */
typedef struct { const char *name, *file, *dir, *code; void* module; } krait_guest;

/* A value on its way to another language: where it is, what makes an object of it, and the
   name of the argument, if it has one. */
typedef struct { const void* of; void* (*into)(const void* of); const char* name; } krait_operand;

/* Why an object is not what the program wants, and where in it. */
static _Thread_local char krait_unfit[400], krait_unfit_at[200];
static bool krait_no_fit(const char* want, const char* found) {
    snprintf(krait_unfit, sizeof krait_unfit, "expected %s, found %s", want, found);
    krait_unfit_at[0] = 0;
    return false;
}
static bool krait_no_fit_in(const char* part) {
    char rest[sizeof krait_unfit_at];
    memcpy(rest, krait_unfit_at, sizeof rest);
    if (krait_unfit[0]) snprintf(krait_unfit_at, sizeof krait_unfit_at, "%.90s%.108s", part, rest);
    return false;
}
static bool krait_no_fit_at(int64_t i) {
    char part[32];
    snprintf(part, sizeof part, "[%lld]", (long long)i);
    return krait_no_fit_in(part);
}
/* The message about that, which the caller frees, or NULL if there is none. */
static char* krait_unfit_text(void) {
    if (!krait_unfit[0]) return NULL;
    size_t room = strlen(krait_unfit) + strlen(krait_unfit_at) + 8;
    char* text = (char*)malloc(room);
    if (!text) krait_no_memory();
    snprintf(text, room, krait_unfit_at[0] ? "%s at %s" : "%s", krait_unfit, krait_unfit_at);
    krait_unfit[0] = 0;
    return text;
}

/* How numbers are laid out: one of `b h i q` with a sign, `B H I Q` without, `f d ?`. */
static size_t krait_number_size(char kind) {
    switch (kind) {
        case 'b': case 'B': case '?': return 1;
        case 'h': case 'H': return 2;
        case 'i': case 'I': case 'f': return 4;
        default: return 8;
    }
}
static const char* krait_number_name(char kind) {
    switch (kind) {
        case 'b': return "i8"; case 'B': return "u8"; case 'h': return "i16"; case 'H': return "u16";
        case 'i': return "i32"; case 'I': return "u32"; case 'q': return "i64"; case 'Q': return "u64";
        case 'f': return "f32"; case 'd': return "f64"; default: return "bool";
    }
}
static bool krait_is_signed(char kind) { return kind == 'b' || kind == 'h' || kind == 'i' || kind == 'q'; }
static bool krait_is_float(char kind) { return kind == 'f' || kind == 'd'; }

/* Copies numbers of the kind `is` that are `step` bytes apart to where they are of the kind
   `want`. False when one of them does not fit. */
static bool krait_copy_numbers(void* to, char want, const char* from, char is, int64_t step, int64_t n) {
    size_t size = krait_number_size(is), room = krait_number_size(want);
    if (is == want && step == (int64_t)size) { krait_copy(to, from, (size_t)n * size); return true; }
    if (krait_is_float(is) && !krait_is_float(want)) return krait_no_fit(want == '?' ? "a bool" : "whole numbers", "floats");
    if ((is == '?') != (want == '?')) return krait_no_fit(want == '?' ? "a bool" : "numbers", want == '?' ? "numbers" : "bools");
    for (int64_t i = 0; i < n; i++, from += step) {
        char* out = (char*)to + (size_t)i * room;
        int64_t s = 0; uint64_t u = 0; double d = 0;
        switch (is) {
            case 'b': s = *(const int8_t*)from; break;
            case 'h': { int16_t x; memcpy(&x, from, 2); s = x; break; }
            case 'i': { int32_t x; memcpy(&x, from, 4); s = x; break; }
            case 'q': memcpy(&s, from, 8); break;
            case 'B': case '?': u = *(const uint8_t*)from; break;
            case 'H': { uint16_t x; memcpy(&x, from, 2); u = x; break; }
            case 'I': { uint32_t x; memcpy(&x, from, 4); u = x; break; }
            case 'Q': memcpy(&u, from, 8); break;
            case 'f': { float x; memcpy(&x, from, 4); d = x; break; }
            default: memcpy(&d, from, 8); break;
        }
        if (krait_is_float(want)) {
            double x = krait_is_float(is) ? d : krait_is_signed(is) ? (double)s : (double)u;
            if (want == 'f') { float y = (float)x; memcpy(out, &y, 4); } else memcpy(out, &x, 8);
            continue;
        }
        bool below = krait_is_signed(is) && s < 0;
        if (!krait_is_signed(is)) s = u > INT64_MAX ? INT64_MAX : (int64_t)u;
        else if (!below) u = (uint64_t)s;
        int bits = (int)room * 8 - (krait_is_signed(want) ? 1 : 0);
        bool fits = below ? krait_is_signed(want) && (bits > 62 || s >= -((int64_t)1 << bits)) : bits > 63 || u < (uint64_t)1 << bits;
        if (!fits) {
            char found[32];
            if (below) snprintf(found, sizeof found, "%lld", (long long)s); else snprintf(found, sizeof found, "%llu", (unsigned long long)u);
            krait_no_fit(krait_number_name(want), found);
            return krait_no_fit_at(i);
        }
        switch (room) {
            case 1: { uint8_t x = (uint8_t)(below ? (uint64_t)s : u); memcpy(out, &x, 1); break; }
            case 2: { uint16_t x = (uint16_t)(below ? (uint64_t)s : u); memcpy(out, &x, 2); break; }
            case 4: { uint32_t x = (uint32_t)(below ? (uint64_t)s : u); memcpy(out, &x, 4); break; }
            default: { uint64_t x = below ? (uint64_t)s : u; memcpy(out, &x, 8); break; }
        }
    }
    return true;
}

/* How another language calls a function of Krait. The frame has room for the arguments and
   the result. */
typedef struct {
    bool (*take)(void* frame, void* const* args); /* the arguments; false when one does not fit */
    void (*run)(void* of, void* frame);
    void* (*give)(void* frame);                   /* the result, or NULL */
    void (*drop)(void* of);
    int count;                                    /* of the parameters */
    size_t frame;
} krait_callable_kind;
/* Such a function. What it captured stays until the other language gives it up. */
typedef struct {
    const krait_callable_kind* kind;
    int64_t owners;
    pthread_t home;                               /* the thread that has it */
    char* failed;                                 /* the `Err` that it returned */
    bool guarded;                                 /* made where an error is not the end */
    int64_t of[];
} krait_callable;
static krait_callable* krait_callable_new(const krait_callable_kind* kind, const void* of, size_t size) {
    krait_callable* c = (krait_callable*)krait_malloc(sizeof *c + size);
    if (!c) krait_no_memory();
#ifdef KRAIT_LIBRARY
    ((krait_block*)c - 1)->lent = KRAIT_LENT_CODE;
#endif
    c->kind = kind;
    c->owners = 1;
    c->home = pthread_self();
    c->failed = NULL;
#ifdef KRAIT_TASKS
    c->guarded = krait_here && krait_here->now->guarded;
#else
    c->guarded = false;
#endif
    memcpy(c->of, of, size);
    return c;
}
/* Whether what it captured went with the call of a library that made it, and failed. */
static bool krait_callable_dead(const krait_callable* c) {
#ifdef KRAIT_LIBRARY
    return ((const krait_block*)c - 1)->lent == KRAIT_LENT_DEAD;
#else
    (void)c;
    return false;
#endif
}
static void krait_callable_free(krait_callable* c) {
    if (--c->owners) return;
    if (!krait_callable_dead(c)) c->kind->drop(c->of);
    free(c->failed);
    krait_free(c);
}
/* The one whose result is asked for: an `Err` goes here. */
static _Thread_local krait_callable* krait_calling;
static void* krait_callable_failed(krait_str why) {
    char* text = (char*)malloc((size_t)why.len + 1);
    if (!text) krait_no_memory();
    krait_copy(text, why.ptr, (size_t)why.len);
    text[why.len] = 0;
    free(krait_calling->failed);
    krait_calling->failed = text;
    return NULL;
}
static void* krait_callable_give(krait_callable* c, void* frame) {
    krait_callable* outer = krait_calling;
    krait_calling = c;
    void* r = c->kind->give(frame);
    krait_calling = outer;
    return r;
}
