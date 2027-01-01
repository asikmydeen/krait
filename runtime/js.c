/* JavaScript in the process of the program. Node.js has to be there first, so the program is
   an addon that `node` loads; what the user starts is the launcher that runs it. `main` and
   the tasks have stacks of their own, and what has to do with an object happens on the stack
   of Node, the one that the thread came with. Every name with `saanru_js_` that takes or gives
   a `void*` is about a value there, a `napi_value`. The others are for everybody else. */
#ifdef __APPLE__
#include <crt_externs.h>
#endif

/* The functions of Node-API and libuv that this needs, whose handles are pointers here. */
int napi_open_handle_scope(void*, void**);
int napi_close_handle_scope(void*, void*);
int napi_async_init(void*, void*, void*, void**);
int napi_open_callback_scope(void*, void*, void*, void**);
int napi_close_callback_scope(void*, void*);
int napi_get_undefined(void*, void**);
int napi_get_null(void*, void**);
int napi_get_boolean(void*, bool, void**);
int napi_create_double(void*, double, void**);
int napi_create_bigint_int64(void*, int64_t, void**);
int napi_create_bigint_uint64(void*, uint64_t, void**);
int napi_create_string_utf8(void*, const char*, size_t, void**);
int napi_create_object(void*, void**);
int napi_create_array_with_length(void*, size_t, void**);
int napi_create_arraybuffer(void*, size_t, void**, void**);
int napi_create_external_arraybuffer(void*, void*, size_t, void (*)(void*, void*, void*), void*, void**);
int napi_create_typedarray(void*, int, size_t, void*, size_t, void**);
int napi_create_function(void*, const char*, size_t, void* (*)(void*, void*), void*, void**);
int napi_create_reference(void*, void*, uint32_t, void**);
int napi_reference_ref(void*, void*, uint32_t*);
int napi_reference_unref(void*, void*, uint32_t*);
int napi_delete_reference(void*, void*);
int napi_get_reference_value(void*, void*, void**);
int napi_create_promise(void*, void**, void**);
int napi_resolve_deferred(void*, void*, void*);
int napi_reject_deferred(void*, void*, void*);
int napi_create_error(void*, void*, void*, void**);
int napi_create_type_error(void*, void*, void*, void**);
int napi_throw(void*, void*);
int napi_is_exception_pending(void*, bool*);
int napi_get_and_clear_last_exception(void*, void**);
int napi_typeof(void*, void*, int*);
int napi_is_array(void*, void*, bool*);
int napi_is_typedarray(void*, void*, bool*);
int napi_is_promise(void*, void*, bool*);
int napi_get_value_double(void*, void*, double*);
int napi_get_value_bool(void*, void*, bool*);
int napi_get_value_bigint_int64(void*, void*, int64_t*, bool*);
int napi_get_value_bigint_uint64(void*, void*, uint64_t*, bool*);
int napi_get_value_string_utf8(void*, void*, char*, size_t, size_t*);
int napi_get_typedarray_info(void*, void*, int*, size_t*, void**, void**, size_t*);
int napi_get_array_length(void*, void*, uint32_t*);
int napi_get_element(void*, void*, uint32_t, void**);
int napi_set_element(void*, void*, uint32_t, void*);
int napi_get_named_property(void*, void*, const char*, void**);
int napi_set_named_property(void*, void*, const char*, void*);
int napi_coerce_to_bool(void*, void*, void**);
int napi_get_cb_info(void*, void*, size_t*, void**, void**, void**);
int napi_add_finalizer(void*, void*, void*, void (*)(void*, void*, void*), void*, void**);
int napi_call_function(void*, void*, void*, size_t, void* const*, void**);
int napi_run_script(void*, void*, void**);
int napi_get_uv_event_loop(void*, void**);
size_t uv_handle_size(int);
int uv_timer_init(void*, void*);
int uv_timer_start(void*, void (*)(void*), uint64_t, uint64_t);
int uv_timer_stop(void*);
int uv_poll_init(void*, void*, int);
int uv_poll_start(void*, int, void (*)(void*, int, int));
void uv_ref(void*);
void uv_unref(void*);
enum { SAANRU_JS_UNDEFINED, SAANRU_JS_NULL, SAANRU_JS_BOOL, SAANRU_JS_NUMBER, SAANRU_JS_STRING, SAANRU_JS_SYMBOL, SAANRU_JS_OBJECT, SAANRU_JS_FUNCTION, SAANRU_JS_EXTERNAL, SAANRU_JS_BIGINT };

/* A value that the program holds. What is no object is there itself; a text is a block with
   its length in front. A symbol or a bigint is in an array, which is an object. */
typedef struct { int64_t kind; union { double number; bool yes; void* text; void* ref; } is; } saanru_js;
#define SAANRU_JS_HELD SAANRU_JS_BIGINT

/* What `js_help.js` gives, in its order. */
enum saanru_js_helper { SAANRU_JS_SITE, SAANRU_JS_WAIT, SAANRU_JS_ITEMS, SAANRU_JS_PAIRS, SAANRU_JS_NUMBERS, SAANRU_JS_LIST, SAANRU_JS_SHOW, SAANRU_JS_EXPLAIN, SAANRU_JS_EXIT, SAANRU_JS_KIND, SAANRU_JS_HELPERS };
static struct {
    void* env;
    pthread_t home;
    void* help[SAANRU_JS_HELPERS];   /* references to functions */
    void *context, *self;           /* for the callbacks of libuv: who runs them */
    void *uv, *timer, *poll;
    bool polling;
    int64_t armed;                  /* what the timer is set to, or 0 */
    saanru_loop* loop;
    bool ended;                     /* `main` has returned */
    int64_t visits;                 /* calls from JavaScript that go on as a Promise */
    struct saanru_js_job* waits;     /* what waits for a Promise */
} js;

/* An operation at one place of the program: a function in JavaScript that does it, which is
   made of its text the first time. `names` lists the modules that the text uses. */
typedef struct { const char *source, *names, *fn; int at; void* made; } saanru_js_site;

/* What a call has put into `v`. A function would not do: C may read one argument before it
   computes the other, and GCC does on x86-64. */
#define saanru_js_value(call, v) ((call) == 0 ? (v) : NULL)
static void* saanru_js_unit(void) { void* v; return saanru_js_value(napi_get_undefined(js.env, &v), v); }
static bool saanru_js_failed(void) { bool yes = false; napi_is_exception_pending(js.env, &yes); return yes; }
static int saanru_js_type(void* o) { int t = SAANRU_JS_UNDEFINED; napi_typeof(js.env, o, &t); return t; }
static bool saanru_js_none(void* o) { return saanru_js_type(o) <= SAANRU_JS_NULL; }
static void* saanru_js_referred(void* ref) { void* v; return saanru_js_value(napi_get_reference_value(js.env, ref, &v), v); }
static void* saanru_js_help(enum saanru_js_helper which, void* const* args, size_t n) {
    void *f = saanru_js_referred(js.help[which]), *r;
    return f ? saanru_js_value(napi_call_function(js.env, saanru_js_unit(), f, n, args, &r), r) : NULL;
}

/* ---- From Saanru to JavaScript. NULL comes with an exception. */
#define SAANRU_JS_EXACT ((int64_t)1 << 53)
static void* saanru_js_float(double x) { void* v; return saanru_js_value(napi_create_double(js.env, x, &v), v); }
static void* saanru_js_int(int64_t x) {
    if (x >= -SAANRU_JS_EXACT && x <= SAANRU_JS_EXACT) return saanru_js_float((double)x);
    void* v;
    return saanru_js_value(napi_create_bigint_int64(js.env, x, &v), v);
}
static void* saanru_js_uint(uint64_t x) {
    if (x <= (uint64_t)SAANRU_JS_EXACT) return saanru_js_float((double)x);
    void* v;
    return saanru_js_value(napi_create_bigint_uint64(js.env, x, &v), v);
}
static void* saanru_js_bool(bool x) { void* v; return saanru_js_value(napi_get_boolean(js.env, x, &v), v); }
static void* saanru_js_text(const char* s, int64_t n) { void* v; return saanru_js_value(napi_create_string_utf8(js.env, n ? s : "", (size_t)n, &v), v); }
static void* saanru_js_name(const char* s) { return saanru_js_text(s, (int64_t)strlen(s)); }

static void* saanru_js_list(int64_t n) { void* v; return saanru_js_value(napi_create_array_with_length(js.env, (size_t)n, &v), v); }
static void* saanru_js_list_put(void* l, int64_t i, void* x) { return l && x && napi_set_element(js.env, l, (uint32_t)i, x) == 0 ? l : NULL; }
static void* saanru_js_tuple(int64_t n) { return saanru_js_list(n); }
static void* saanru_js_tuple_put(void* l, int64_t i, void* x) { return saanru_js_list_put(l, i, x); }
static void* saanru_js_record(void) { void* v; return saanru_js_value(napi_create_object(js.env, &v), v); }
static void* saanru_js_record_put(void* m, void** slot, const char* name, void* x) {
    (void)slot;
    return m && x && napi_set_named_property(js.env, m, name, x) == 0 ? m : NULL;
}
/* A small program in JavaScript that the runtime itself needs. */
static void* saanru_js_small(void** made, const char* source, void* const* args, size_t n) {
    void *text, *f, *r;
    if (!*made) {
        if (!(text = saanru_js_name(source)) || napi_run_script(js.env, text, &f) != 0 || napi_create_reference(js.env, f, 1, made) != 0) return NULL;
    }
    f = saanru_js_referred(*made);
    return f ? saanru_js_value(napi_call_function(js.env, saanru_js_unit(), f, n, args, &r), r) : NULL;
}
/* With texts as keys it is an object like others, else a `Map`. */
static void* saanru_js_map(bool text_keys) { static void* f; return text_keys ? saanru_js_record() : saanru_js_small(&f, "() => new Map()", NULL, 0); }
static void* saanru_js_map_put(void* m, void* k, void* x) {
    static void* f;
    void* args[] = { m, k, x };
    return m && k && x ? saanru_js_small(&f, "(m, k, x) => m instanceof Map ? m.set(k, x) : (Object.defineProperty(m, k, { value: x, configurable: true, enumerable: true, writable: true }), m)", args, 3) : NULL;
}
static void* saanru_js_set(void) { static void* f; return saanru_js_small(&f, "() => new Set()", NULL, 0); }
static void* saanru_js_set_put(void* s, void* x) {
    static void* f;
    void* args[] = { s, x };
    return s && x ? saanru_js_small(&f, "(s, x) => s.add(x)", args, 2) : NULL;
}

/* Arrays of numbers have these numbers in Node-API; one that is clamped counts as `B`. */
static int saanru_js_array_type(char kind) {
    static const char kinds[] = "bBChHiIfdqQ";
    return (int)(strchr(kinds, kind) - kinds);
}
static void* saanru_js_array(void* buffer, char kind, int64_t n) {
    void* v;
    return buffer ? saanru_js_value(napi_create_typedarray(js.env, saanru_js_array_type(kind), (size_t)n, buffer, 0, &v), v) : NULL;
}
static void* saanru_js_numbers(const void* data, int64_t n, char kind) {
    bool plain = n >= 16 && kind != '?';
    for (int64_t i = 0; plain && i < n; i++) {
        if (kind == 'q') plain = ((const int64_t*)data)[i] >= -SAANRU_JS_EXACT && ((const int64_t*)data)[i] <= SAANRU_JS_EXACT;
        else if (kind == 'Q') plain = ((const uint64_t*)data)[i] <= (uint64_t)SAANRU_JS_EXACT;
        else break;
    }
    if (plain) {
        void *to, *buffer;
        if (napi_create_arraybuffer(js.env, (size_t)n * 8, &to, &buffer) != 0) return NULL;
        saanru_copy_numbers(to, 'd', (const char*)data, kind, (int64_t)saanru_number_size(kind), n);
        void* a = saanru_js_array(buffer, 'd', n);
        return a ? saanru_js_help(SAANRU_JS_LIST, &a, 1) : NULL;
    }
    void* l = saanru_js_list(n);
    const char* p = (const char*)data;
    for (int64_t i = 0; l && i < n; i++, p += saanru_number_size(kind)) {
        void* x;
        switch (kind) {
            case 'b': x = saanru_js_float(*(const int8_t*)p); break;
            case 'h': x = saanru_js_float(*(const int16_t*)p); break;
            case 'i': x = saanru_js_float(*(const int32_t*)p); break;
            case 'q': x = saanru_js_int(*(const int64_t*)p); break;
            case 'B': x = saanru_js_float(*(const uint8_t*)p); break;
            case 'H': x = saanru_js_float(*(const uint16_t*)p); break;
            case 'I': x = saanru_js_float(*(const uint32_t*)p); break;
            case 'Q': x = saanru_js_uint(*(const uint64_t*)p); break;
            case 'f': x = saanru_js_float(*(const float*)p); break;
            case '?': x = saanru_js_bool(*(const bool*)p); break;
            default: x = saanru_js_float(*(const double*)p); break;
        }
        l = saanru_js_list_put(l, i, x);
    }
    return l;
}
/* An array that shows the storage of a `Vec` is no owner of it, or the next write would make
   a copy, but the storage stays as long as the array does. Loans count above the owners. */
#define SAANRU_JS_LOAN ((int64_t)1 << 32)
static int64_t saanru_js_loan(void* data, int64_t n) {
    saanru_hdr* h = (saanru_hdr*)data - 1;
#ifdef SAANRU_ATOMIC_RC
    return __atomic_add_fetch(&h->rc, n, __ATOMIC_ACQ_REL);
#else
    return h->rc += n;
#endif
}
static void saanru_js_given_back(void* env, void* data, void* hint) {
    (void)env; (void)hint;
    if (saanru_js_loan(data, -SAANRU_JS_LOAN) <= 0) saanru_free((saanru_hdr*)data - 1);
}
/* The numbers of a `Vec` as an array of JavaScript with the same layout. Nothing there keeps
   such an array from being written to, so it is a copy unless the program allows that. */
static void* saanru_js_lend(const void* data, int64_t n, char kind, bool readonly) {
    void *to, *buffer;
    size_t size = (size_t)n * saanru_number_size(kind);
    if (readonly || !n) {
        if (napi_create_arraybuffer(js.env, size, &to, &buffer) != 0) return NULL;
        saanru_copy(to, data, size);
    } else {
        void* own = (void*)(uintptr_t)data;
        saanru_js_loan(own, SAANRU_JS_LOAN);
        if (napi_create_external_arraybuffer(js.env, own, size, saanru_js_given_back, NULL, &buffer) != 0) { saanru_js_loan(own, -SAANRU_JS_LOAN); return NULL; }
    }
    return saanru_js_array(buffer, kind, n);
}

/* ---- From JavaScript to Saanru. False comes with an exception, or with `saanru_unfit`. */
static bool saanru_js_to_text(void* o, saanru_string* out);
static bool saanru_js_unfit(const char* want, void* o) {
    void* kind = saanru_js_help(SAANRU_JS_KIND, &o, 1);
    char found[200] = "something else";
    size_t n;
    if (kind) napi_get_value_string_utf8(js.env, kind, found, sizeof found, &n);
    return saanru_no_fit(want, found);
}
static bool saanru_js_to_int(void* o, int64_t lo, int64_t hi, const char* want, int64_t* out) {
    double d;
    if (napi_get_value_double(js.env, o, &d) == 0) {
        if (!(d >= -9223372036854775808.0 && d < 9223372036854775808.0) || d != (double)(int64_t)d) return saanru_js_unfit(want, o);
        *out = (int64_t)d;
    } else {
        bool exact = false;
        if (saanru_js_type(o) != SAANRU_JS_BIGINT || napi_get_value_bigint_int64(js.env, o, out, &exact) != 0 || !exact) return saanru_js_unfit(want, o);
    }
    return *out >= lo && *out <= hi ? true : saanru_js_unfit(want, o);
}
static bool saanru_js_to_uint(void* o, uint64_t* out) {
    double d;
    bool exact = false;
    if (napi_get_value_double(js.env, o, &d) == 0) {
        if (!(d >= 0 && d < 18446744073709551616.0) || d != (double)(uint64_t)d) return saanru_js_unfit("u64", o);
        *out = (uint64_t)d;
        return true;
    }
    return saanru_js_type(o) == SAANRU_JS_BIGINT && napi_get_value_bigint_uint64(js.env, o, out, &exact) == 0 && exact ? true : saanru_js_unfit("u64", o);
}
static bool saanru_js_to_float(void* o, double* out) {
    int64_t s;
    uint64_t u;
    bool exact = false;
    if (napi_get_value_double(js.env, o, out) == 0) return true;
    if (saanru_js_type(o) != SAANRU_JS_BIGINT) return saanru_js_unfit("a number", o);
    if (napi_get_value_bigint_int64(js.env, o, &s, &exact) == 0 && exact) *out = (double)s;
    else if (napi_get_value_bigint_uint64(js.env, o, &u, &exact) == 0 && exact) *out = (double)u;
    return exact ? true : saanru_js_unfit("a number", o);
}
static bool saanru_js_to_bool(void* o, bool* out) { return napi_get_value_bool(js.env, o, out) == 0 ? true : saanru_js_unfit("a boolean", o); }
static bool saanru_js_to_text(void* o, saanru_string* out) {
    char few[256];
    size_t n;
    if (napi_get_value_string_utf8(js.env, o, few, sizeof few, &n) == 0) {
        if (n < sizeof few - 4) { *out = saanru_string_from(few, (int64_t)n); return true; }
        napi_get_value_string_utf8(js.env, o, NULL, 0, &n);
        *out = saanru_string_alloc((int64_t)n + 1);
        napi_get_value_string_utf8(js.env, o, out->ptr, n + 1, &n);
        out->len = (int64_t)n;
        return true;
    }
    bool bytes = false;
    int kind;
    void *data, *buffer;
    size_t at;
    if (napi_is_typedarray(js.env, o, &bytes) != 0 || !bytes || napi_get_typedarray_info(js.env, o, &kind, &n, &data, &buffer, &at) != 0 || kind != 1) return saanru_js_unfit("a string", o);
    *out = saanru_string_from((const char*)data, (int64_t)n);
    return true;
}
/* What `if` and `console.log` make of it. */
static bool saanru_js_to_truth(void* o, void* out) {
    void* yes;
    return napi_coerce_to_bool(js.env, o, &yes) == 0 && napi_get_value_bool(js.env, yes, (bool*)out) == 0;
}
static bool saanru_js_to_shown(void* o, void* out) {
    void* text = saanru_js_type(o) == SAANRU_JS_STRING ? o : saanru_js_help(SAANRU_JS_SHOW, &o, 1);
    return text && saanru_js_to_text(text, (saanru_string*)out);
}
static bool saanru_js_to_nothing(void* o, void* out) { (void)o; (void)out; return true; }
static bool saanru_js_to_object(void* o, void* out) {
    saanru_js* v = (saanru_js*)out;
    int type = saanru_js_type(o);
    v->kind = type;
    switch (type) {
        case SAANRU_JS_UNDEFINED: case SAANRU_JS_NULL: return true;
        case SAANRU_JS_BOOL: return napi_get_value_bool(js.env, o, &v->is.yes) == 0;
        case SAANRU_JS_NUMBER: return napi_get_value_double(js.env, o, &v->is.number) == 0;
        case SAANRU_JS_STRING: {
            size_t n = 0;
            napi_get_value_string_utf8(js.env, o, NULL, 0, &n);
            v->is.text = saanru_hdr_alloc((int64_t)(n + sizeof(int64_t) + 1));
            *(int64_t*)v->is.text = (int64_t)n;
            return napi_get_value_string_utf8(js.env, o, (char*)v->is.text + sizeof(int64_t), n + 1, &n) == 0;
        }
        case SAANRU_JS_SYMBOL: case SAANRU_JS_BIGINT:
            v->kind = SAANRU_JS_HELD;
            o = saanru_js_list_put(saanru_js_list(1), 0, o);
            break;
        default: v->kind = SAANRU_JS_OBJECT; break;
    }
    if (o && napi_create_reference(js.env, o, 1, &v->is.ref) == 0) return true;
    v->kind = SAANRU_JS_UNDEFINED;
    return false;
}

/* The parts of an array or anything else that can be gone through. */
typedef struct { void* all; int64_t count; } saanru_js_parts;
static bool saanru_js_open(saanru_js_parts* s, void* o, const char* want) {
    bool array = false;
    uint32_t n = 0;
    napi_is_array(js.env, o, &array);
    s->all = array ? o : saanru_js_help(SAANRU_JS_ITEMS, &o, 1);
    if (!s->all) return false;
    if (napi_get_array_length(js.env, s->all, &n) != 0) return saanru_js_unfit(want, o);
    s->count = n;
    return true;
}
static bool saanru_js_open_pairs(saanru_js_parts* s, void* o) {
    uint32_t n = 0;
    s->all = saanru_js_help(SAANRU_JS_PAIRS, &o, 1);
    if (!s->all) return false;
    if (napi_get_array_length(js.env, s->all, &n) != 0) return saanru_js_unfit("an object", o);
    s->count = n / 2;
    return true;
}
static void* saanru_js_part(saanru_js_parts* s, int64_t i) { void* x; return napi_get_element(js.env, s->all, (uint32_t)i, &x) == 0 ? x : saanru_js_unit(); }
static void* saanru_js_pair_part(saanru_js_parts* s, int64_t i, int which) { return saanru_js_part(s, 2 * i + which); }
static void saanru_js_close(saanru_js_parts* s) { (void)s; }

/* The property `name`. NULL without an exception when there is none and `may_lack`. */
static void* saanru_js_field(void* o, void** slot, const char* name, bool may_lack) {
    (void)slot;
    int type = saanru_js_type(o);
    void* x = NULL;
    if (type == SAANRU_JS_OBJECT || type == SAANRU_JS_FUNCTION) {
        if (napi_get_named_property(js.env, o, name, &x) != 0) return NULL;
        if (saanru_js_type(x) != SAANRU_JS_UNDEFINED) return x;
    }
    if (may_lack && x) return NULL;
    char want[120];
    snprintf(want, sizeof want, "an object with `%.80s`", name);
    saanru_js_unfit(want, o);
    return NULL;
}
static void saanru_js_field_done(void* x) { (void)x; }

/* Numbers out of an array: 1 when that worked, 0 when a look at each will say more. */
static int saanru_js_to_numbers(void* o, char want, void** data, int64_t* count) {
    static const char kinds[] = { 'b', 'B', 'B', 'h', 'H', 'i', 'I', 'f', 'd', 'q', 'Q' };
    bool typed = false, array = false;
    int kind = 8;
    void *from, *buffer;
    size_t n, at;
    if (want == '?' || napi_is_typedarray(js.env, o, &typed) != 0) return 0;
    if (!typed) {
        if (napi_is_array(js.env, o, &array) != 0 || !array || !(o = saanru_js_help(SAANRU_JS_NUMBERS, &o, 1))) return 0;
        if (napi_is_typedarray(js.env, o, &typed) != 0 || !typed) return 0;
    }
    if (napi_get_typedarray_info(js.env, o, &kind, &n, &from, &buffer, &at) != 0 || kind > 10) return 0;
    char is = kinds[kind];
    void* to = n ? saanru_hdr_alloc((int64_t)(saanru_number_size(want) * n)) : NULL;
    if (saanru_is_float(is) && !saanru_is_float(want)) {
        /* Every number is a float there. */
        int64_t lo = want == 'q' ? INT64_MIN : !saanru_is_signed(want) ? 0 : -((int64_t)1 << (8 * saanru_number_size(want) - 1));
        double hi = want == 'q' ? 9223372036854775808.0 : want == 'Q' ? 18446744073709551616.0 : (double)((int64_t)1 << (8 * saanru_number_size(want) - saanru_is_signed(want)));
        for (size_t i = 0; i < n; i++) {
            double x = is == 'f' ? (double)((const float*)from)[i] : ((const double*)from)[i];
            if (!(x >= (double)lo && x < hi) || x != floor(x)) { saanru_hdr_drop(to); return 0; }
            int64_t whole = want == 'Q' ? (int64_t)(uint64_t)x : (int64_t)x;
            saanru_copy((char*)to + i * saanru_number_size(want), &whole, saanru_number_size(want));
        }
    } else if (!saanru_copy_numbers(to, want, (const char*)from, is, (int64_t)saanru_number_size(is), (int64_t)n)) {
        saanru_hdr_drop(to);
        return -1;
    }
    *data = to;
    *count = (int64_t)n;
    return 1;
}

/* ---- Errors and the end. */
/* The message of the exception, which the caller frees. With `last` the program ends with it,
   so it says where in JavaScript that was. */
static char* saanru_js_error(bool last) {
    char* text = saanru_unfit_text();
    void* e = NULL;
    if (saanru_js_failed()) napi_get_and_clear_last_exception(js.env, &e);
    if (text) return text;
    void* args[] = { e, saanru_js_bool(last) };
    void* said = e ? saanru_js_help(SAANRU_JS_EXPLAIN, args, 2) : NULL;
    saanru_string s = saanru_string_new();
    if (!said || !saanru_js_to_text(said, &s)) {
        if (saanru_js_failed()) napi_get_and_clear_last_exception(js.env, &e);
        saanru_unfit[0] = 0;
        s = saanru_string_from("an exception that has no text", 29);
    }
    text = (char*)malloc((size_t)s.len + 1);
    if (!text) saanru_no_memory();
    saanru_copy(text, s.ptr, (size_t)s.len);
    text[s.len] = 0;
    saanru_string_drop(s);
    return text;
}

static void saanru_js_exit_run(void* code) {
    void *scope, *x;
    napi_open_handle_scope(js.env, &scope);
    if (saanru_js_failed()) napi_get_and_clear_last_exception(js.env, &x);
    x = saanru_js_float(*(int*)code);
    saanru_js_help(SAANRU_JS_EXIT, &x, 1);
}
/* As `process.exit`, so that what waits for the end in JavaScript hears of it. */
static void saanru_js_exit(int code) {
    fflush(stdout);
    if (js.help[SAANRU_JS_EXIT] && pthread_equal(js.home, pthread_self())) saanru_task_on_thread(saanru_js_exit_run, &code);
    fflush(NULL);
    _exit(code);
}

/* ---- Operations. */
typedef struct saanru_js_job {
    saanru_js_site* site;
    const saanru_operand* args;
    int n;
    void* out;
    bool (*to)(void*, void*);
    bool last, done;
    char* error;
    saanru_task* task;               /* that waits for the Promise */
    struct saanru_js_job **in, *next;
    saanru_stopped stopped;
} saanru_js_job;

static void* saanru_js_result(saanru_js_job* j) {
    void* few[8];
    void** a = j->n <= 8 ? few : (void**)malloc((size_t)j->n * sizeof(void*));
    if (!a) saanru_no_memory();
    int made = 0;
    while (made < j->n && (a[made] = j->args[made].into(j->args[made].of))) made++;
    void *r = NULL, *f;
    if (made == j->n) {
        if (!j->site->source) r = a[0];
        else if ((f = saanru_js_referred(j->site->made)) && napi_call_function(js.env, saanru_js_unit(), f, (size_t)j->n, a, &r) != 0) r = NULL;
    }
    if (a != few) free(a);
    return r;
}
static void saanru_js_job_run(void* p) {
    saanru_js_job* j = (saanru_js_job*)p;
    void* scope;
    napi_open_handle_scope(js.env, &scope);
    void* r = saanru_js_result(j);
    if (!r || !j->to(r, j->out)) j->error = saanru_js_error(j->last);
    napi_close_handle_scope(js.env, scope);
}

/* Has `saanru_js_settled` finish the job when the Promise in `r` is settled. */
static void saanru_js_job_wait(saanru_js_job* j, void* r) {
    bool waits = false;
    void* args[] = { r, saanru_js_float((double)(uintptr_t)j) };
    void* yes = r ? saanru_js_help(SAANRU_JS_WAIT, args, 2) : NULL;
    if (yes) napi_get_value_bool(js.env, yes, &waits);
    if (waits) return;
    j->done = true;
    if (!yes || !j->to(r, j->out)) j->error = saanru_js_error(j->last);
}
static void saanru_js_wait_run(void* p) {
    void* scope;
    napi_open_handle_scope(js.env, &scope);
    saanru_js_job_wait((saanru_js_job*)p, saanru_js_result((saanru_js_job*)p));
    napi_close_handle_scope(js.env, scope);
}

/* The function of a site. A module that only `import` can load comes later: then this waits. */
static bool saanru_js_to_made(void* o, void* out) { return napi_create_reference(js.env, o, 1, (void**)out) == 0; }
static void saanru_js_make_run(void* p) {
    saanru_js_job* j = (saanru_js_job*)p;
    saanru_js_site* s = j->site;
    saanru_site at = SAANRU_SITE(s->at);
    void* scope;
    napi_open_handle_scope(js.env, &scope);
    void* args[] = { saanru_js_name(s->source), saanru_js_name(s->names), saanru_js_name(saanru_files[at.file]), saanru_js_float(at.line), saanru_js_float(at.col) };
    void* f = saanru_js_help(SAANRU_JS_SITE, args, 5);
    if (f && saanru_js_type(f) == SAANRU_JS_FUNCTION) {
        j->done = saanru_js_to_made(f, &s->made);
    } else {
        saanru_js_job_wait(j, f);
    }
    napi_close_handle_scope(js.env, scope);
}
static void saanru_js_park(saanru_js_job* j) {
    j->task = js.loop->now;
    j->in = &js.waits;
    if ((j->next = js.waits)) j->next->in = &j->next;
    js.waits = j;
    /* The Promise writes to `j` when it settles, so this stack has to stay until then. */
    j->task->away = true;
    saanru_task_park(js.loop);
    j->task->away = false;
}
static void saanru_js_job_wake(saanru_js_job* j) {
    *j->in = j->next;
    if (j->next) j->next->in = j->in;
    saanru_task_wake(js.loop, j->task);
}

/* Whether the operation can go on; what went wrong goes to `failure` if there is one. */
static bool saanru_js_went(saanru_js_job* j, saanru_failure* failure) {
    if (__builtin_expect(j->stopped.text != NULL, 0)) { free(j->error); saanru_stop_again(&j->stopped); }
    if (__builtin_expect(j->error == NULL, 1)) return true;
    if (!failure) saanru_fail_with("javascript", j->site->fn, j->error, j->site->at);
    failure->text = j->error;
    return false;
}
static bool saanru_js_ready(saanru_js_site* site, saanru_failure* failure) {
    if (failure && failure->text) return false;
    if (!pthread_equal(js.home, pthread_self())) saanru_fail("javascript", site->fn, "only the thread that `main` runs on can use JavaScript", site->at);
    if (site->made || !site->source) return true;
    saanru_js_job j = { site, NULL, 0, &site->made, saanru_js_to_made, saanru_is_last(failure), false, NULL, NULL, NULL, NULL };
    saanru_do(&j.stopped, saanru_js_make_run, &j);
    if (!j.done) saanru_js_park(&j);
    return saanru_js_went(&j, failure);
}
static void saanru_js_run(saanru_js_site* site, const saanru_operand* args, int n, void* out, bool (*to)(void*, void*), saanru_failure* failure) {
    if (__builtin_expect(!saanru_js_ready(site, failure), 0)) return;
    saanru_js_job j = { site, args, n, out, to, saanru_is_last(failure), false, NULL, NULL, NULL, NULL };
    saanru_do(&j.stopped, saanru_js_job_run, &j);
    saanru_js_went(&j, failure);
}
/* `x.await`, where the site gives the Promise. */
static void saanru_js_await(saanru_js_site* site, const saanru_operand* args, int n, void* out, bool (*to)(void*, void*), saanru_failure* failure) {
    if (!saanru_js_ready(site, failure)) return;
    saanru_js_job j = { site, args, n, out, to, saanru_is_last(failure), false, NULL, NULL, NULL, NULL };
    saanru_do(&j.stopped, saanru_js_wait_run, &j);
    if (!j.done) saanru_js_park(&j);
    if (saanru_js_went(&j, failure)) saanru_task_mind(js.loop);
}

/* ---- Turns. The loop of Node goes around ours: when no task can go on, control goes back
   to Node, which comes again when a timer ends, a descriptor is ready or a Promise settles. */
static void saanru_js_arm(void);
static void saanru_js_pump(void) {
    js.loop->turns = 0;
    saanru_task* t = saanru_task_first(js.loop);
    if (t && t != js.loop->host) saanru_task_go(js.loop, t);
    saanru_js_arm();
}
/* For a callback of libuv: what JavaScript has to do after it is done when this is over. */
static void saanru_js_turn(void) {
    void *scope, *turn;
    napi_open_handle_scope(js.env, &scope);
    napi_open_callback_scope(js.env, saanru_js_referred(js.self), js.context, &turn);
    saanru_poll(js.loop, false);
    saanru_js_pump();
    napi_close_callback_scope(js.env, turn);
    napi_close_handle_scope(js.env, scope);
}
static void saanru_js_tick(void* timer) { (void)timer; js.armed = 0; saanru_js_turn(); }
static void saanru_js_polled(void* poll, int status, int events) { (void)poll; (void)status; (void)events; saanru_js_turn(); }
/* Has Node come again for whatever the tasks wait for. It need not stay for that when `main`
   has returned, unless somebody in JavaScript waits for a task. */
static void saanru_js_arm(void) {
    saanru_loop* l = js.loop;
    bool keep = !js.ended || js.visits;
#ifndef __linux__
    if (l->change_count) saanru_poll_ask(l, 0);
#endif
    SAANRU_WAITS();
    int64_t next = l->ready.first ? 1 : l->timer_count ? l->timers[0]->until : 0;
    if (next && next != js.armed) {
        int64_t wait = next == 1 ? 0 : next - saanru_task_now();
        uv_timer_start(js.timer, saanru_js_tick, wait > 0 ? (uint64_t)(wait + 999999) / 1000000 : 0, 0);
    } else if (!next && js.armed) {
        uv_timer_stop(js.timer);
    }
    js.armed = next;
    if (keep) uv_ref(js.timer); else uv_unref(js.timer);
    if (l->poll < 0) return;
    if (!js.polling) {
        js.poll = calloc(1, uv_handle_size(8 /* UV_POLL */));
        if (!js.poll) saanru_no_memory();
        if (uv_poll_init(js.uv, js.poll, l->poll) != 0 || uv_poll_start(js.poll, 1 /* UV_READABLE */, saanru_js_polled) != 0) saanru_fail("unsupported", "async", "Node.js cannot wait for what the tasks wait for", 0);
        js.polling = true;
    }
    if (keep && (l->watching || l->calling || saanru_ports_hear(l))) uv_ref(js.poll); else uv_unref(js.poll);
}

/* The arguments of a function that JavaScript calls, at most `room`. */
static void* saanru_js_arguments(void* info, size_t room, void** a) {
    void* data = NULL;
    size_t n = room;
    napi_get_cb_info(js.env, info, &n, a, NULL, &data);
    return data;
}
/* (job, value, bad): a Promise is settled. */
static void* saanru_js_settled(void* env, void* info) {
    (void)env;
    void* a[3];
    double at = 0;
    bool bad = false;
    saanru_js_arguments(info, 3, a);
    napi_get_value_double(js.env, a[0], &at);
    napi_get_value_bool(js.env, a[2], &bad);
    saanru_js_job* j = (saanru_js_job*)(uintptr_t)at;
    if (bad) napi_throw(js.env, a[1]);
    if (bad || !j->to(a[1], j->out)) j->error = saanru_js_error(j->last);
    saanru_js_job_wake(j);
    /* This is the turn of whoever waited, unless another task has one: it is next then. */
    saanru_js_pump();
    return saanru_js_unit();
}
/* (descriptor, bytes): writes them after what is there already, or just that. */
static void* saanru_js_written(void* env, void* info) {
    (void)env;
    void *a[2], *data, *buffer;
    double fd = 1;
    int kind;
    size_t n, at;
    saanru_js_arguments(info, 2, a);
    napi_get_value_double(js.env, a[0], &fd);
    FILE* f = fd == 1 ? stdout : stderr;
    if (saanru_js_type(a[1]) == SAANRU_JS_UNDEFINED) fflush(f);
    else if (napi_get_typedarray_info(js.env, a[1], &kind, &n, &data, &buffer, &at) == 0) saanru_write(data, 1, n, f);
    return saanru_js_unit();
}
/* Node has nothing to do any more. A Promise that somebody still waits for has failed. */
static void* saanru_js_idle(void* env, void* info) {
    (void)env; (void)info;
    if (js.ended) return saanru_js_unit();
    if (!js.waits && !(js.loop->ears && saanru_ports_stir(js.loop))) saanru_task_all_wait(js.loop);
    while (js.waits) {
        js.waits->error = strdup("the Promise never settles: JavaScript has nothing left to do");
        saanru_js_job_wake(js.waits);
    }
    saanru_js_pump();
    /* What goes on now may wait in vain as well. Node only asks again after another turn. */
    if (!js.ended && !js.armed) {
        uv_timer_start(js.timer, saanru_js_tick, 0, 0);
        js.armed = 1;
    }
    return saanru_js_unit();
}

/* ---- Functions of Saanru for JavaScript. Each call is a task: one that has to wait goes on
   later, and what the caller gets is a Promise. */
typedef struct { saanru_hdr owners; saanru_callable* c; void* deferred; bool done; int64_t frame[]; } saanru_js_visit;
static void saanru_js_visit_drop(void* v) { free(v); }
/* The value or the exception that the call ends with. */
static void* saanru_js_visit_end(saanru_js_visit* v, bool* good) {
    saanru_callable* c = v->c;
    void *r = saanru_callable_give(c, v->frame), *e = NULL;
    *good = r != NULL;
    if (!r) {
        char* why = saanru_unfit_text();
        if (saanru_js_failed()) napi_get_and_clear_last_exception(js.env, &e);
        else if (why) napi_create_type_error(js.env, NULL, saanru_js_name(why), &e);
        else napi_create_error(js.env, NULL, saanru_js_name(c->failed ? c->failed : "a function of Saanru failed"), &e);
        free(why);
        free(c->failed);
        c->failed = NULL;
    }
    saanru_callable_free(c);
    return good[0] ? r : e;
}
static void saanru_js_visit_settle(void* p) {
    saanru_js_visit* v = (saanru_js_visit*)p;
    void* scope;
    bool good;
    napi_open_handle_scope(js.env, &scope);
    void* r = saanru_js_visit_end(v, &good);
    if (good) napi_resolve_deferred(js.env, v->deferred, r); else napi_reject_deferred(js.env, v->deferred, r);
    napi_close_handle_scope(js.env, scope);
    js.visits--;
}
/* An error of Saanru ends a call that JavaScript waits for: its Promise is rejected. */
static void* saanru_js_stopped(const char* text) { void* e; return saanru_js_value(napi_create_error(js.env, NULL, saanru_js_name(text), &e), e); }
static void saanru_js_visit_reject(void* p) {
    saanru_task* t = (saanru_task*)p;
    saanru_js_visit* v = (saanru_js_visit*)t->env;
    void* scope;
    napi_open_handle_scope(js.env, &scope);
    napi_reject_deferred(js.env, v->deferred, saanru_js_stopped(t->error));
    napi_close_handle_scope(js.env, scope);
    saanru_callable_free(v->c);
    js.visits--;
}
/* The task gives up what it was started with by itself. */
static void saanru_js_visit_failed(saanru_task* t) { saanru_task_on_thread(saanru_js_visit_reject, t); }
static saanru_unit saanru_js_visit_run(void* p) {
    saanru_js_visit* v = (saanru_js_visit*)p;
    v->c->kind->run(v->c->of, v->frame);
    v->done = true;
    if (v->deferred) saanru_task_on_thread(saanru_js_visit_settle, v);
    return 0;
}
static void* saanru_js_called(void* env, void* info) {
    (void)env;
    void *few[8], **a = few, *e = NULL, *r;
    saanru_callable* c = (saanru_callable*)saanru_js_arguments(info, 8, few);
    if (c->kind->count > 8) {
        a = (void**)malloc((size_t)c->kind->count * sizeof(void*));
        if (!a) saanru_no_memory();
        saanru_js_arguments(info, (size_t)c->kind->count, a);
    }
    saanru_js_visit* v = (saanru_js_visit*)malloc(sizeof *v + c->kind->frame);
    if (!v) saanru_no_memory();
    v->owners.rc = 2;
    v->c = c;
    v->deferred = NULL;
    v->done = false;
    bool fits = c->kind->take(v->frame, a);
    if (a != few) free(a);
    if (!fits) {
        char* why = saanru_unfit_text();
        if (why) { napi_create_type_error(js.env, NULL, saanru_js_name(why), &e); napi_throw(js.env, e); }
        free(why);
        free(v);
        return NULL;
    }
    c->owners++;
    saanru_task* t = saanru_task_new(saanru_js_visit_run, v, saanru_js_visit_drop, false, c->guarded);
    if (t->error) {
        napi_throw(js.env, saanru_js_stopped(t->error));
        saanru_stop((saanru_stopped){ t->kind, t->fn, t->error, t->at });
        t->error = NULL;
        saanru_task_free(t);
        saanru_callable_free(c);
        saanru_js_visit_drop(v);
        return NULL;
    }
    if (!v->done) t->failed = saanru_js_visit_failed;
    saanru_task_free(t);
    if (v->done) {
        bool good;
        r = saanru_js_visit_end(v, &good);
        if (!good) { napi_throw(js.env, r); r = NULL; }
        /* A call that has let others go on has to leave this stack first. */
        if (js.loop->ready.first) saanru_js_arm();
    } else {
        js.visits++;
        if (napi_create_promise(js.env, &v->deferred, &r) != 0) r = NULL;
        saanru_js_arm();
    }
    if (SAANRU_RC_DEC(&v->owners)) saanru_js_visit_drop(v);
    return r;
}
static void saanru_js_forget(void* env, void* c, void* hint) { (void)env; (void)hint; saanru_callable_free((saanru_callable*)c); }
static void* saanru_js_function(saanru_callable* c) {
    void* f;
    if (napi_create_function(js.env, "saanru", 5, saanru_js_called, c, &f) != 0) return NULL;
    return napi_add_finalizer(js.env, f, c, saanru_js_forget, NULL, NULL) == 0 ? f : NULL;
}

/* ---- Values that the program holds. */
/* A text that is written in the program. */
typedef struct { const char* text; int64_t len; } saanru_js_literal;
static void* saanru_js_into_literal(const void* v) { const saanru_js_literal* t = (const saanru_js_literal*)v; return saanru_js_text(t->text, t->len); }
static void* saanru_js_into_object(const void* of) {
    const saanru_js* v = (const saanru_js*)of;
    void* x;
    switch (v->kind) {
        case SAANRU_JS_UNDEFINED: return saanru_js_unit();
        case SAANRU_JS_NULL: return saanru_js_value(napi_get_null(js.env, &x), x);
        case SAANRU_JS_BOOL: return saanru_js_bool(v->is.yes);
        case SAANRU_JS_NUMBER: return saanru_js_float(v->is.number);
        case SAANRU_JS_STRING: return saanru_js_text((const char*)v->is.text + sizeof(int64_t), *(const int64_t*)v->is.text);
        case SAANRU_JS_HELD: x = saanru_js_referred(v->is.ref); return x ? saanru_js_value(napi_get_element(js.env, x, 0, &x), x) : NULL;
        default: return saanru_js_referred(v->is.ref);
    }
}
static saanru_js saanru_js_clone(saanru_js v) {
    uint32_t n;
    if (v.kind == SAANRU_JS_STRING) saanru_hdr_clone(v.is.text);
    else if (v.kind >= SAANRU_JS_OBJECT) napi_reference_ref(js.env, v.is.ref, &n);
    return v;
}
static void saanru_js_drop(saanru_js* v) {
    uint32_t n;
    if (v->kind == SAANRU_JS_STRING) saanru_hdr_drop(v->is.text);
    /* Another thread cannot give an object back. */
    else if (v->kind >= SAANRU_JS_OBJECT && pthread_equal(js.home, pthread_self()) && napi_reference_unref(js.env, v->is.ref, &n) == 0 && n == 0) napi_delete_reference(js.env, v->is.ref);
    v->kind = SAANRU_JS_UNDEFINED;
}
/* A loop that is left before the end of its iterator says so. */
static void saanru_js_loop_end(saanru_js* v) {
    static saanru_js_site s = { "() => s => { const i = s[0]; s[0] = 0; if (i) i.return?.(); }", "[]", "for", 0, NULL };
    saanru_operand a = { v, saanru_js_into_object, NULL };
    if (v->kind == SAANRU_JS_OBJECT) saanru_js_run(&s, &a, 1, NULL, saanru_js_to_nothing, NULL);
}
#ifdef SAANRU_UNWINDS
/* The same when an error leaves the loop. */
static void saanru_js_loop_last(void* v, void* none) { (void)none; saanru_js_loop_end((saanru_js*)v); }
static void saanru_js_loop_undo(saanru_js* v) {
    if (v->kind == SAANRU_JS_OBJECT) saanru_task_undo(saanru_js_loop_last, v, NULL);
    saanru_js_drop(v);
}
#endif
/* As part of a struct that is printed or compared. */
static void saanru_js_put(saanru_js v) {
    static saanru_js_site s = { NULL, NULL, "println", 0, NULL };
    saanru_operand a = { &v, saanru_js_into_object, NULL };
    saanru_string text = saanru_string_new();
    saanru_js_run(&s, &a, 1, &text, saanru_js_to_shown, NULL);
    saanru_write(text.ptr, 1, (size_t)text.len, stdout);
    saanru_string_drop(text);
}
static bool saanru_js_same(saanru_js x, saanru_js y) {
    static saanru_js_site s = { "() => (a, b) => a === b", "[]", "==", 0, NULL };
    saanru_operand a[] = { { &x, saanru_js_into_object, NULL }, { &y, saanru_js_into_object, NULL } };
    bool same = false;
    saanru_js_run(&s, a, 2, &same, saanru_js_to_truth, NULL);
    return same;
}

/* ---- The start. */
#ifndef SAANRU_JS_ROOT
#define SAANRU_JS_ROOT "."
#endif
static int saanru_main(void);
static saanru_unit saanru_js_main(void* env) {
    (void)env;
    int code = saanru_main();
#ifdef SAANRU_TEST
    saanru_test_result(code ? NULL : "returned false");
    saanru_js_exit(code ? SAANRU_TEST_OK : SAANRU_TEST_FAILED);
#endif
    if (code || saanru_task_told) saanru_js_exit(code);
    fflush(stdout);
    js.ended = true;
    return 0;
}
/* The arguments of the program come after `node -e CODE --`. */
static void saanru_js_read_args(void) {
#ifdef __APPLE__
    saanru_argc = *_NSGetArgc();
    saanru_argv = *_NSGetArgv();
#else
    static char* none[] = { "", NULL };
    size_t room = 4096, n = 0, got;
    char* text = (char*)malloc(room);
    FILE* f = fopen("/proc/self/cmdline", "rb");
    while (text && f && (got = fread(text + n, 1, room - n, f)) > 0) {
        n += got;
        if (n == room && !(text = (char*)realloc(text, room *= 2))) break;
    }
    if (f) fclose(f);
    if (!text) saanru_no_memory();
    saanru_argc = 0;
    for (size_t i = 0; i < n; i++) saanru_argc += text[i] == 0;
    saanru_argv = saanru_argc ? (char**)calloc((size_t)saanru_argc + 1, sizeof(char*)) : none;
    char* at = text;
    for (int i = 0; i < saanru_argc; i++, at += strlen(at) + 1) saanru_argv[i] = at;
#endif
    if (saanru_argc < 4) return;
    char* name = saanru_argv[0];
    saanru_argc -= 3;
    saanru_argv += 3;
    saanru_argv[0] = name;
}
static void* saanru_js_native(void* (*f)(void*, void*)) { void* v; return saanru_js_value(napi_create_function(js.env, NULL, 0, f, NULL, &v), v); }
static void* saanru_js_begin(void* env, void* info) {
    void *f, *r, *text;
    (void)info;
    js.home = pthread_self();
    saanru_js_read_args();
    const char* file = getenv("SAANRU_ADDON");
    int fd;
    if (file && sscanf(file, "/proc/self/fd/%d", &fd) == 1) close(fd);
    if (file && getenv("SAANRU_ADDON_ONCE")) unlink(file);
    unsetenv("SAANRU_ADDON");
    unsetenv("SAANRU_ADDON_ONCE");
    void* guests = saanru_js_list(0);
    for (int i = 0; saanru_js_guests[i].name; i++) {
        const saanru_guest* g = &saanru_js_guests[i];
        void* o = saanru_js_record_put(saanru_js_record(), NULL, "file", saanru_js_name(g->file));
        o = saanru_js_record_put(saanru_js_record_put(o, NULL, "dir", saanru_js_name(g->dir)), NULL, "code", saanru_js_name(g->code));
        saanru_js_list_put(guests, i, o);
    }
    void* args[] = { saanru_js_native(saanru_js_settled), saanru_js_native(saanru_js_written), saanru_js_native(saanru_js_idle), saanru_js_name(SAANRU_JS_ROOT), guests, saanru_js_name(saanru_argv[0]) };
    bool ok = (text = saanru_js_name(saanru_js_help_code)) && napi_run_script(env, text, &f) == 0 && napi_call_function(env, saanru_js_unit(), f, 6, args, &r) == 0;
    for (uint32_t i = 0; ok && i < SAANRU_JS_HELPERS; i++) ok = napi_get_element(env, r, i, &f) == 0 && napi_create_reference(env, f, 1, &js.help[i]) == 0;
    if (!ok) {
        char why[400] = "";
        size_t n;
        if (saanru_js_failed() && napi_get_and_clear_last_exception(env, &f) == 0 && napi_get_named_property(env, f, "message", &r) == 0) napi_get_value_string_utf8(env, r, why, sizeof why, &n);
        fprintf(stderr, "error: this Node.js cannot run the program, which needs version 20.12 or newer: %s\n", why);
        _exit(1);
    }
    r = saanru_js_record();
    napi_create_reference(env, r, 1, &js.self);
    napi_async_init(env, r, saanru_js_name("saanru"), &js.context);
    napi_get_uv_event_loop(env, &js.uv);
    js.timer = calloc(1, uv_handle_size(13 /* UV_TIMER */));
    if (!js.timer) saanru_no_memory();
    uv_timer_init(js.uv, js.timer);
    js.loop = saanru_loop_get();
    js.loop->hosted = true;
#ifdef SAANRU_TEST
    if (getenv("SAANRU_TEST")) saanru_test = atoi(getenv("SAANRU_TEST"));
    unsetenv("SAANRU_TEST");
#endif
#ifndef SAANRU_RUN_STACK
#define SAANRU_RUN_STACK ((size_t)256 << 20)
#endif
    saanru_task_free(saanru_task_new_on(SAANRU_RUN_STACK, saanru_js_main, NULL, NULL, false, false));
    saanru_js_arm();
    return saanru_js_unit();
}
/* Gives what starts the program. While this runs the program could not end. */
__attribute__((visibility("default"))) void* napi_register_module_v1(void* env, void* exports) {
    (void)exports;
    js.env = env;
    return saanru_js_native(saanru_js_begin);
}
