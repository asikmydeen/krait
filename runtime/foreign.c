/* What the languages whose objects a program can hold have in common. */
#include <pthread.h>

/* What went wrong in an expression that has a `Result`. */
typedef struct { char* text; } saanru_failure;
static void saanru_failure_drop(saanru_failure* f) { free(f->text); f->text = NULL; }
/* Whether the program ends when that is nobody's to have. */
static bool saanru_is_last(const saanru_failure* failure) {
#ifdef SAANRU_LIBRARY
    if (saanru_catch) return false;
#endif
#ifdef SAANRU_TASKS
    if (saanru_here && saanru_here->now->guarded) return false;
#endif
    return !failure;
}

#ifdef SAANRU_TASKS
#define SAANRU_ON_THREAD(f, x) saanru_task_on_thread(f, x)
#else
#define SAANRU_ON_THREAD(f, x) f(x)
#endif

/* An error of Saanru in a function that another language calls, where it does not end the
   program. It cannot jump over what that language has on the stack, so it is an exception
   there, and the error that it was again after the operation that led to it, whatever became
   of the exception. */
typedef struct { const char *kind, *fn; char* text; int at; } saanru_stopped;
/* That of the operation which this thread does, if there is one. While it waits in such a
   function, other tasks have operations of their own. */
static _Thread_local saanru_stopped* saanru_doing;
static void saanru_do(saanru_stopped* stopped, void (*job)(void*), void* arg) {
    saanru_stopped* outer = saanru_doing;
    saanru_doing = stopped;
    SAANRU_ON_THREAD(job, arg);
    saanru_doing = outer;
}
static void saanru_stop(saanru_stopped it) {
    if (!saanru_doing) { free(it.text); return; }
    free(saanru_doing->text);
    *saanru_doing = it;
}
static void saanru_stop_again(saanru_stopped* it) {
#ifdef SAANRU_LIBRARY
    snprintf(saanru_error_text, sizeof saanru_error_text, "%s", it->text);
    free(it->text);
    saanru_failed = 1;
    SAANRU_SETTLE();
    _longjmp(*saanru_catch, 1);
#else
    saanru_fail_with(it->kind, it->fn, it->text, it->at);
#endif
}

/* Code of another language in one file of the program, and the module that it became. */
typedef struct { const char *name, *file, *dir, *code; void* module; } saanru_guest;

/* A value on its way to another language: where it is, what makes an object of it, and the
   name of the argument, if it has one. */
typedef struct { const void* of; void* (*into)(const void* of); const char* name; } saanru_operand;

/* Why an object is not what the program wants, and where in it. */
static _Thread_local char saanru_unfit[400], saanru_unfit_at[200];
static bool saanru_no_fit(const char* want, const char* found) {
    snprintf(saanru_unfit, sizeof saanru_unfit, "expected %s, found %s", want, found);
    saanru_unfit_at[0] = 0;
    return false;
}
static bool saanru_no_fit_in(const char* part) {
    char rest[sizeof saanru_unfit_at];
    memcpy(rest, saanru_unfit_at, sizeof rest);
    if (saanru_unfit[0]) snprintf(saanru_unfit_at, sizeof saanru_unfit_at, "%.90s%.108s", part, rest);
    return false;
}
static bool saanru_no_fit_at(int64_t i) {
    char part[32];
    snprintf(part, sizeof part, "[%lld]", (long long)i);
    return saanru_no_fit_in(part);
}
/* The message about that, which the caller frees, or NULL if there is none. */
static char* saanru_unfit_text(void) {
    if (!saanru_unfit[0]) return NULL;
    size_t room = strlen(saanru_unfit) + strlen(saanru_unfit_at) + 8;
    char* text = (char*)malloc(room);
    if (!text) saanru_no_memory();
    snprintf(text, room, saanru_unfit_at[0] ? "%s at %s" : "%s", saanru_unfit, saanru_unfit_at);
    saanru_unfit[0] = 0;
    return text;
}

/* How numbers are laid out: one of `b h i q` with a sign, `B H I Q` without, `f d ?`. */
static size_t saanru_number_size(char kind) {
    switch (kind) {
        case 'b': case 'B': case '?': return 1;
        case 'h': case 'H': return 2;
        case 'i': case 'I': case 'f': return 4;
        default: return 8;
    }
}
static const char* saanru_number_name(char kind) {
    switch (kind) {
        case 'b': return "i8"; case 'B': return "u8"; case 'h': return "i16"; case 'H': return "u16";
        case 'i': return "i32"; case 'I': return "u32"; case 'q': return "i64"; case 'Q': return "u64";
        case 'f': return "f32"; case 'd': return "f64"; default: return "bool";
    }
}
static bool saanru_is_signed(char kind) { return kind == 'b' || kind == 'h' || kind == 'i' || kind == 'q'; }
static bool saanru_is_float(char kind) { return kind == 'f' || kind == 'd'; }

/* Copies numbers of the kind `is` that are `step` bytes apart to where they are of the kind
   `want`. False when one of them does not fit. */
static bool saanru_copy_numbers(void* to, char want, const char* from, char is, int64_t step, int64_t n) {
    size_t size = saanru_number_size(is), room = saanru_number_size(want);
    if (is == want && step == (int64_t)size) { saanru_copy(to, from, (size_t)n * size); return true; }
    if (saanru_is_float(is) && !saanru_is_float(want)) return saanru_no_fit(want == '?' ? "a bool" : "whole numbers", "floats");
    if ((is == '?') != (want == '?')) return saanru_no_fit(want == '?' ? "a bool" : "numbers", want == '?' ? "numbers" : "bools");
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
        if (saanru_is_float(want)) {
            double x = saanru_is_float(is) ? d : saanru_is_signed(is) ? (double)s : (double)u;
            if (want == 'f') { float y = (float)x; memcpy(out, &y, 4); } else memcpy(out, &x, 8);
            continue;
        }
        bool below = saanru_is_signed(is) && s < 0;
        if (!saanru_is_signed(is)) s = u > INT64_MAX ? INT64_MAX : (int64_t)u;
        else if (!below) u = (uint64_t)s;
        int bits = (int)room * 8 - (saanru_is_signed(want) ? 1 : 0);
        bool fits = below ? saanru_is_signed(want) && (bits > 62 || s >= -((int64_t)1 << bits)) : bits > 63 || u < (uint64_t)1 << bits;
        if (!fits) {
            char found[32];
            if (below) snprintf(found, sizeof found, "%lld", (long long)s); else snprintf(found, sizeof found, "%llu", (unsigned long long)u);
            saanru_no_fit(saanru_number_name(want), found);
            return saanru_no_fit_at(i);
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

/* How another language calls a function of Saanru. The frame has room for the arguments and
   the result. */
typedef struct {
    bool (*take)(void* frame, void* const* args); /* the arguments; false when one does not fit */
    void (*run)(void* of, void* frame);
    void* (*give)(void* frame);                   /* the result, or NULL */
    void (*drop)(void* of);
    int count;                                    /* of the parameters */
    size_t frame;
} saanru_callable_kind;
/* Such a function. What it captured stays until the other language gives it up. */
typedef struct {
    const saanru_callable_kind* kind;
    int64_t owners;
    pthread_t home;                               /* the thread that has it */
    char* failed;                                 /* the `Err` that it returned */
    bool guarded;                                 /* made where an error is not the end */
    int64_t of[];
} saanru_callable;
static saanru_callable* saanru_callable_new(const saanru_callable_kind* kind, const void* of, size_t size) {
    saanru_callable* c = (saanru_callable*)saanru_malloc(sizeof *c + size);
    if (!c) saanru_no_memory();
#ifdef SAANRU_LIBRARY
    ((saanru_block*)c - 1)->lent = SAANRU_LENT_CODE;
#endif
    c->kind = kind;
    c->owners = 1;
    c->home = pthread_self();
    c->failed = NULL;
#ifdef SAANRU_TASKS
    c->guarded = saanru_here && saanru_here->now->guarded;
#else
    c->guarded = false;
#endif
    memcpy(c->of, of, size);
    return c;
}
/* Whether what it captured went with the call of a library that made it, and failed. */
static bool saanru_callable_dead(const saanru_callable* c) {
#ifdef SAANRU_LIBRARY
    return ((const saanru_block*)c - 1)->lent == SAANRU_LENT_DEAD;
#else
    (void)c;
    return false;
#endif
}
static void saanru_callable_free(saanru_callable* c) {
    if (--c->owners) return;
    if (!saanru_callable_dead(c)) c->kind->drop(c->of);
    free(c->failed);
    saanru_free(c);
}
/* The one whose result is asked for: an `Err` goes here. */
static _Thread_local saanru_callable* saanru_calling;
static void* saanru_callable_failed(saanru_str why) {
    char* text = (char*)malloc((size_t)why.len + 1);
    if (!text) saanru_no_memory();
    saanru_copy(text, why.ptr, (size_t)why.len);
    text[why.len] = 0;
    free(saanru_calling->failed);
    saanru_calling->failed = text;
    return NULL;
}
static void* saanru_callable_give(saanru_callable* c, void* frame) {
    saanru_callable* outer = saanru_calling;
    saanru_calling = c;
    void* r = c->kind->give(frame);
    saanru_calling = outer;
    return r;
}
