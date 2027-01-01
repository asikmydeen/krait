/* Python in the process of the program. libpython is opened when the first module is used, so
   the program needs nothing of it to be built. Every name with `saanru_py_` that takes or
   gives a `void*` is about an object and runs with the interpreter's lock; `saanru_py_run` and
   `saanru_py_drop` are for everybody else. */
#include <dlfcn.h>

#define SAANRU_PY_FUNCTIONS(F) \
    F(void, Py_InitializeEx, (int)) F(int, Py_IsInitialized, (void)) F(void, Py_IncRef, (void*)) F(void, Py_DecRef, (void*)) \
    F(void*, PyEval_SaveThread, (void)) F(void, PyEval_RestoreThread, (void*)) F(int, PyGILState_Ensure, (void)) F(void, PyGILState_Release, (int)) \
    F(void*, PyInterpreterState_Main, (void)) F(void*, PyInterpreterState_ThreadHead, (void*)) F(void*, PyThreadState_Next, (void*)) \
    F(void*, Py_CompileString, (const char*, const char*, int)) F(void*, PyImport_ExecCodeModule, (const char*, void*)) F(void*, PyImport_AddModule, (const char*)) F(void*, PyModule_GetDict, (void*)) \
    F(void*, PyObject_GetAttr, (void*, void*)) F(void*, PyObject_GetAttrString, (void*, const char*)) F(int, PyObject_SetAttr, (void*, void*, void*)) \
    F(void*, PyObject_Vectorcall, (void*, void* const*, size_t, void*)) F(void*, PyObject_VectorcallMethod, (void*, void* const*, size_t, void*)) \
    F(void*, PyObject_GetItem, (void*, void*)) F(int, PyObject_SetItem, (void*, void*, void*)) F(intptr_t, PyObject_Size, (void*)) \
    F(void*, PyObject_Str, (void*)) F(int, PyObject_IsTrue, (void*)) F(void*, PyObject_RichCompare, (void*, void*, int)) F(int, PyCallable_Check, (void*)) \
    F(void*, PyObject_GetIter, (void*)) F(void*, PyIter_Next, (void*)) F(int, PyObject_CheckBuffer, (void*)) F(int, PyObject_GetBuffer, (void*, void*, int)) F(void, PyBuffer_Release, (void*)) \
    F(void*, PyNumber_Add, (void*, void*)) F(void*, PyNumber_Subtract, (void*, void*)) F(void*, PyNumber_Multiply, (void*, void*)) F(void*, PyNumber_TrueDivide, (void*, void*)) \
    F(void*, PyNumber_Remainder, (void*, void*)) F(void*, PyNumber_And, (void*, void*)) F(void*, PyNumber_Or, (void*, void*)) F(void*, PyNumber_Xor, (void*, void*)) \
    F(void*, PyNumber_Lshift, (void*, void*)) F(void*, PyNumber_Rshift, (void*, void*)) F(void*, PyNumber_Negative, (void*)) F(void*, PyNumber_Index, (void*)) \
    F(void*, PyLong_FromLongLong, (long long)) F(void*, PyLong_FromUnsignedLongLong, (unsigned long long)) F(long long, PyLong_AsLongLongAndOverflow, (void*, int*)) F(unsigned long long, PyLong_AsUnsignedLongLong, (void*)) \
    F(void*, PyFloat_FromDouble, (double)) F(double, PyFloat_AsDouble, (void*)) F(void*, PyBool_FromLong, (long)) \
    F(void*, PyUnicode_DecodeUTF8, (const char*, intptr_t, const char*)) F(const char*, PyUnicode_AsUTF8AndSize, (void*, intptr_t*)) F(void*, PyUnicode_AsEncodedString, (void*, const char*, const char*)) F(void*, PyUnicode_InternFromString, (const char*)) \
    F(int, PyBytes_AsStringAndSize, (void*, char**, intptr_t*)) F(char*, PyByteArray_AsString, (void*)) F(intptr_t, PyByteArray_Size, (void*)) \
    F(void*, PyList_New, (intptr_t)) F(int, PyList_SetItem, (void*, intptr_t, void*)) F(void*, PyList_GetItem, (void*, intptr_t)) \
    F(void*, PyTuple_New, (intptr_t)) F(int, PyTuple_SetItem, (void*, intptr_t, void*)) F(void*, PyTuple_GetItem, (void*, intptr_t)) F(void*, PySequence_Fast, (void*, const char*)) \
    F(void*, PyDict_New, (void)) F(int, PyDict_SetItem, (void*, void*, void*)) F(void*, PyDict_GetItemWithError, (void*, void*)) F(void*, PyMapping_Items, (void*)) \
    F(void*, PySet_New, (void*)) F(int, PySet_Add, (void*, void*)) F(void*, PyCFunction_NewEx, (void*, void*, void*)) \
    F(void*, PyCapsule_New, (void*, const char*, void (*)(void*))) F(void*, PyCapsule_GetPointer, (void*, const char*)) \
    F(void*, PyType_FromSpec, (void*)) F(void*, PyType_GenericNew, (void*, void*, void*)) F(void*, PyType_GetSlot, (void*, int)) F(void*, PyMemoryView_FromObject, (void*)) \
    F(void*, PyErr_Occurred, (void)) F(void, PyErr_Clear, (void)) F(void, PyErr_SetString, (void*, const char*)) F(int, PyErr_ExceptionMatches, (void*)) \
    F(void, PyErr_Fetch, (void**, void**, void**)) F(void, PyErr_NormalizeException, (void**, void**, void**)) F(int, PyException_SetTraceback, (void*, void*)) \
    F(void, PyOS_BeforeFork, (void)) F(void, PyOS_AfterFork_Parent, (void)) F(void, PyOS_AfterFork_Child, (void))
#define SAANRU_PY_OBJECTS(F) F(_Py_NoneStruct) F(PyBool_Type) F(PyLong_Type) F(PyFloat_Type) F(PyUnicode_Type) F(PyBytes_Type) F(PyByteArray_Type) F(PyList_Type) F(PyTuple_Type) F(PyDict_Type) F(PyModule_Type)
#define SAANRU_PY_ERRORS(F) F(PyExc_TypeError) F(PyExc_AttributeError) F(PyExc_RuntimeError) F(PyExc_BufferError)
static struct {
#define SAANRU_PY_FIELD(ret, name, args) ret (*name) args;
    SAANRU_PY_FUNCTIONS(SAANRU_PY_FIELD)
#define SAANRU_PY_OBJECT(name) void* name;
    SAANRU_PY_OBJECTS(SAANRU_PY_OBJECT)
    SAANRU_PY_ERRORS(SAANRU_PY_OBJECT)
    int type_at;           /* where an object has its type, in words */
    void *view, *help;     /* the type of `saanru_py_view`, and the module below */
    void *builtins, *eval, *exec, *names;
} py;

typedef struct { void* o; } saanru_py;

/* An operation at one place of the program, with what it finds out the first time. */
enum { SAANRU_PY_VALUE, SAANRU_PY_MODULE, SAANRU_PY_GET, SAANRU_PY_SET, SAANRU_PY_CALL, SAANRU_PY_METHOD, SAANRU_PY_ITEM, SAANRU_PY_SET_ITEM, SAANRU_PY_NEGATIVE, SAANRU_PY_LEN, SAANRU_PY_ITER, SAANRU_PY_MORE, SAANRU_PY_NEXT, SAANRU_PY_AWAIT, SAANRU_PY_BINARY, SAANRU_PY_OWN = SAANRU_PY_BINARY + 16 };
typedef struct { int op; const char* name; const char* fn; int at; void *word, *found, *names; } saanru_py_site;

/* The part of the runtime that is easier said in Python. */
static const char saanru_py_help[] =
    "import _thread, builtins, importlib, os, sys, types\n"
    "once = _thread.RLock()\n" /* what several threads may want first at the same time */
    "os.environ.pop('PYTHONHOME', None)\n"
    "def begin(write, flush, home, argv, exe, paths, sites):\n"
    /* Older CPython versions identify the main thread on the first import of threading. */
    "    import io, site, threading\n"
    "    if home: os.environ['PYTHONHOME'] = home\n"
    "    class Out(io.RawIOBase):\n"
    "        def writable(self): return True\n"
    "        def fileno(self): return 1\n"
    "        def isatty(self): return os.isatty(1)\n"
    "        def write(self, b): return write(bytes(b))\n"
    "        def flush(self): flush()\n"
    "    sys.stdout = sys.__stdout__ = io.TextIOWrapper(Out(), encoding='utf-8', errors='surrogateescape', newline='\\n', write_through=True)\n"
    "    sys.argv = argv\n"
    "    if exe: sys.executable = exe\n"
    "    for p in sites.split(os.pathsep):\n"
    "        if p and p not in sys.path: site.addsitedir(p)\n"
    "    sys.path[:] = [p for p in dict.fromkeys(paths.split(os.pathsep) + sys.path) if p]\n"
    "def module(path):\n"
    "    name, *rest = path.split('.')\n"
    "    try: x = importlib.import_module(name)\n"
    "    except ModuleNotFoundError as e:\n"
    "        if e.name != name or not hasattr(builtins, name): raise\n"
    "        x = getattr(builtins, name)\n"
    "    for part in rest:\n"
    "        name += '.' + part\n"
    "        try: x = getattr(x, part)\n"
    "        except AttributeError:\n"
    "            if not isinstance(x, types.ModuleType): raise\n"
    "            try: x = importlib.import_module(name)\n"
    "            except ModuleNotFoundError as e:\n"
    "                if e.name != name: raise\n"
    "                raise AttributeError(f\"module '{x.__name__}' has no attribute '{part}'\") from None\n"
    "    return x\n"
    "def own(name, file, code):\n"
    "    with once:\n"
    "        m = sys.modules.get('_saanru.' + name)\n"
    "        if m is None:\n"
    "            m = types.ModuleType('_saanru.' + name)\n"
    "            m.__file__ = file\n"
    "            exec(compile(code, file, 'exec', dont_inherit=True), m.__dict__)\n"
    "            sys.modules[m.__name__] = m\n"
    "        return m\n"
    "def explain(e, show):\n"
    "    if show and isinstance(e, SystemExit):\n"
    "        if e.code is None: return 0\n"
    "        if isinstance(e.code, int): return e.code & 255\n"
    "    if show and e.__traceback__:\n"
    "        import traceback\n"
    "        flush = getattr(sys.stdout, 'flush', None)\n"
    "        if flush: flush()\n"
    "        traceback.print_exception(type(e), e, e.__traceback__)\n"
    "    t = type(e)\n"
    "    name = t.__qualname__ if t.__module__ in ('builtins', '__main__') else t.__module__ + '.' + t.__qualname__\n"
    "    text = str(e).replace('\\0', '\\\\0')\n"
    "    if isinstance(e, ModuleNotFoundError) and e.name:\n"
    "        text += f'; `saanru install pypi {e.name.split(\".\")[0]}` adds a package'\n"
    "    return name + ': ' + text if text else name\n"
    "loop = None\n"
    "def alone():\n"
    "    global loop\n"
    "    loop = None\n"
    "if hasattr(os, 'register_at_fork'): os.register_at_fork(after_in_child=alone)\n"
    "def wait(x, done):\n"
    "    global loop\n"
    "    import asyncio\n"
    "    with once:\n"
    "        if loop is None:\n"
    "            import threading\n"
    "            loop = asyncio.new_event_loop()\n"
    "            threading.Thread(target=loop.run_forever, name='saanru', daemon=True).start()\n"
    "    async def own(): return await x\n"
    "    f = asyncio.run_coroutine_threadsafe(own(), loop)\n"
    "    if done: f.add_done_callback(done)\n"
    "    return f\n"
    "def end():\n"
    "    import atexit, threading\n"
    "    try: threading._shutdown()\n"
    "    finally: atexit._run_exitfuncs()\n"
    "    for f in (sys.stdout, sys.stderr):\n"
    "        try: f.flush()\n"
    "        except Exception: pass\n";

static void* saanru_py_type(void* o) { return ((void**)o)[py.type_at]; }
static void* saanru_py_kept(void* o) { py.Py_IncRef(o); return o; }
static bool saanru_py_is(void* o, void* type) { return saanru_py_type(o) == type; }
static bool saanru_py_none(void* o) { return o == py._Py_NoneStruct; }
static bool saanru_py_failed(void) { return py.PyErr_Occurred() != NULL; }

/* ---- From Saanru to Python. NULL comes with an exception. */
static void* saanru_py_int(int64_t x) { return py.PyLong_FromLongLong(x); }
static void* saanru_py_uint(uint64_t x) { return py.PyLong_FromUnsignedLongLong(x); }
static void* saanru_py_float(double x) { return py.PyFloat_FromDouble(x); }
static void* saanru_py_bool(bool x) { return py.PyBool_FromLong(x); }
static void* saanru_py_unit(void) { return saanru_py_kept(py._Py_NoneStruct); }
static void* saanru_py_text(const char* s, int64_t n) { return py.PyUnicode_DecodeUTF8(n ? s : "", (intptr_t)n, "surrogateescape"); }
/* A name or a text of the program is made once. */
static void* saanru_py_word(void** slot, const char* s) {
    if (!*slot) *slot = py.PyUnicode_InternFromString(s);
    return *slot;
}

static void* saanru_py_list(int64_t n) { return py.PyList_New((intptr_t)n); }
static void* saanru_py_list_put(void* l, int64_t i, void* x) {
    if (l && x && py.PyList_SetItem(l, (intptr_t)i, x) == 0) return l;
    if (l) py.Py_DecRef(l);
    return NULL;
}
static void* saanru_py_tuple(int64_t n) { return py.PyTuple_New((intptr_t)n); }
static void* saanru_py_tuple_put(void* l, int64_t i, void* x) {
    if (l && x && py.PyTuple_SetItem(l, (intptr_t)i, x) == 0) return l;
    if (l) py.Py_DecRef(l);
    return NULL;
}
static void* saanru_py_map(bool text_keys) { (void)text_keys; return py.PyDict_New(); }
static void* saanru_py_map_put(void* m, void* k, void* x) {
    bool ok = m && k && x && py.PyDict_SetItem(m, k, x) == 0;
    if (k) py.Py_DecRef(k);
    if (x) py.Py_DecRef(x);
    if (ok) return m;
    if (m) py.Py_DecRef(m);
    return NULL;
}
static void* saanru_py_record(void) { return py.PyDict_New(); }
static void* saanru_py_record_put(void* m, void** slot, const char* name, void* x) {
    void* k = saanru_py_word(slot, name);
    return saanru_py_map_put(m, k ? saanru_py_kept(k) : NULL, x);
}
static void* saanru_py_set(void) { return py.PySet_New(NULL); }
static void* saanru_py_set_put(void* s, void* x) {
    bool ok = s && x && py.PySet_Add(s, x) == 0;
    if (x) py.Py_DecRef(x);
    if (ok) return s;
    if (s) py.Py_DecRef(s);
    return NULL;
}
static void* saanru_py_numbers(const void* data, int64_t n, char kind) {
    void* l = saanru_py_list(n);
    const char* p = (const char*)data;
    size_t size = saanru_number_size(kind);
    for (int64_t i = 0; l && i < n; i++, p += size) {
        void* x;
        switch (kind) {
            case 'b': x = saanru_py_int(*(const int8_t*)p); break;
            case 'h': x = saanru_py_int(*(const int16_t*)p); break;
            case 'i': x = saanru_py_int(*(const int32_t*)p); break;
            case 'q': x = saanru_py_int(*(const int64_t*)p); break;
            case 'B': x = saanru_py_uint(*(const uint8_t*)p); break;
            case 'H': x = saanru_py_uint(*(const uint16_t*)p); break;
            case 'I': x = saanru_py_uint(*(const uint32_t*)p); break;
            case 'Q': x = saanru_py_uint(*(const uint64_t*)p); break;
            case 'f': x = saanru_py_float(*(const float*)p); break;
            case '?': x = saanru_py_bool(*(const bool*)p); break;
            default: x = saanru_py_float(*(const double*)p); break;
        }
        l = saanru_py_list_put(l, i, x);
    }
    return l;
}

/* The numbers of a `Vec`, where they are. The object is one of the owners of the storage. */
typedef struct { void* data; intptr_t count, size; char kind[2]; bool readonly; } saanru_py_view;
typedef struct { void* buf; void* obj; intptr_t len, itemsize; int readonly, ndim; char* format; intptr_t *shape, *strides, *suboffsets; void* internal; } saanru_py_buffer;
enum { SAANRU_PY_WRITABLE = 1, SAANRU_PY_FORMAT = 4, SAANRU_PY_ND = 8, SAANRU_PY_STRIDES = 24 };
static saanru_py_view* saanru_py_view_of(void* o) { return (saanru_py_view*)((void**)o + py.type_at + 1); }
static int saanru_py_view_get(void* o, saanru_py_buffer* b, int flags) {
    saanru_py_view* v = saanru_py_view_of(o);
    if (v->readonly && (flags & SAANRU_PY_WRITABLE)) {
        py.PyErr_SetString(py.PyExc_BufferError, "these numbers are lent to be read; `&mut` lends them to be changed as well");
        b->obj = NULL;
        return -1;
    }
    b->buf = v->data ? v->data : (void*)v;
    b->obj = saanru_py_kept(o);
    b->len = v->count * v->size;
    b->itemsize = v->size;
    b->readonly = v->readonly;
    b->ndim = 1;
    b->format = flags & SAANRU_PY_FORMAT ? v->kind : NULL;
    b->shape = flags & SAANRU_PY_ND ? &v->count : NULL;
    b->strides = (flags & SAANRU_PY_STRIDES) == SAANRU_PY_STRIDES ? &v->size : NULL;
    b->suboffsets = NULL;
    b->internal = NULL;
    return 0;
}
/* In a library the block knows of this owner, which may be there after a call that failed. */
static void* saanru_py_owned(void* data) {
#ifdef SAANRU_LIBRARY
    if (data) {
        SAANRU_LENT_LOCK();
        ((saanru_block*)((saanru_hdr*)data - 1) - 1)->lent++;
        SAANRU_LENT_UNLOCK();
    }
#endif
    return saanru_hdr_clone(data);
}
static void saanru_py_disown(void* data) {
#ifdef SAANRU_LIBRARY
    SAANRU_LENT_LOCK();
    if (data) ((saanru_block*)((saanru_hdr*)data - 1) - 1)->lent--;
    saanru_hdr_drop(data);
    SAANRU_LENT_UNLOCK();
#else
    saanru_hdr_drop(data);
#endif
}
static void saanru_py_view_free(void* o) {
    void* type = saanru_py_type(o);
    saanru_py_disown(saanru_py_view_of(o)->data);
    ((void (*)(void*))py.PyType_GetSlot(type, 74 /* tp_free */))(o);
    py.Py_DecRef(type);
}
static void* saanru_py_lend(const void* data, int64_t n, char kind, bool readonly) {
    void* o = py.PyType_GenericNew(py.view, NULL, NULL);
    if (!o) return NULL;
    saanru_py_view* v = saanru_py_view_of(o);
    v->data = saanru_py_owned((void*)(uintptr_t)data);
    v->count = (intptr_t)n;
    v->size = (intptr_t)saanru_number_size(kind);
    v->kind[0] = kind;
    v->readonly = readonly;
    void* view = py.PyMemoryView_FromObject(o);
    py.Py_DecRef(o);
    return view;
}

/* ---- From Python to Saanru. False comes with an exception, or with `saanru_unfit`. */
static bool saanru_py_unfit(const char* want, void* o) {
    void* name = saanru_py_none(o) ? NULL : py.PyObject_GetAttrString(saanru_py_type(o), "__name__");
    const char* text = name ? py.PyUnicode_AsUTF8AndSize(name, NULL) : NULL;
    py.PyErr_Clear();
    saanru_no_fit(want, saanru_py_none(o) ? "None" : text ? text : "something else");
    if (name) py.Py_DecRef(name);
    return false;
}
static bool saanru_py_to_int(void* o, int64_t lo, int64_t hi, const char* want, int64_t* out) {
    void* own = saanru_py_is(o, py.PyLong_Type) ? NULL : py.PyNumber_Index(o);
    if (!own && !saanru_py_is(o, py.PyLong_Type)) return saanru_py_unfit(want, o);
    int over = 0;
    int64_t x = py.PyLong_AsLongLongAndOverflow(own ? own : o, &over);
    if (own) py.Py_DecRef(own);
    if (over || x < lo || x > hi) {
        void* text = py.PyObject_Str(o);
        const char* s = text ? py.PyUnicode_AsUTF8AndSize(text, NULL) : NULL;
        saanru_no_fit(want, s ? s : "a larger number");
        py.PyErr_Clear();
        if (text) py.Py_DecRef(text);
        return false;
    }
    *out = x;
    return true;
}
static bool saanru_py_to_uint(void* o, uint64_t* out) {
    int64_t small = 0;
    if (saanru_py_to_int(o, 0, INT64_MAX, "u64", &small)) { *out = (uint64_t)small; return true; }
    void* n = py.PyNumber_Index(o);
    if (!n) { py.PyErr_Clear(); return false; }
    *out = py.PyLong_AsUnsignedLongLong(n);
    py.Py_DecRef(n);
    if (py.PyErr_Occurred()) { py.PyErr_Clear(); return false; }
    saanru_unfit[0] = 0;
    return true;
}
static bool saanru_py_to_float(void* o, double* out) {
    *out = py.PyFloat_AsDouble(o);
    if (*out == -1.0 && py.PyErr_Occurred()) return saanru_py_unfit("a float", o);
    return true;
}
static bool saanru_py_to_bool(void* o, bool* out) {
    if (!saanru_py_is(o, py.PyBool_Type)) {
        /* That of numpy has a type of its own. */
        void* name = py.PyObject_GetAttrString(saanru_py_type(o), "__name__");
        const char* text = name ? py.PyUnicode_AsUTF8AndSize(name, NULL) : NULL;
        bool other = text && (strcmp(text, "bool") == 0 || strcmp(text, "bool_") == 0);
        py.PyErr_Clear();
        if (name) py.Py_DecRef(name);
        if (!other) return saanru_py_unfit("a bool", o);
    }
    int yes = py.PyObject_IsTrue(o);
    *out = yes > 0;
    return yes >= 0;
}
static bool saanru_py_to_text(void* o, saanru_string* out) {
    intptr_t n = 0;
    const char* s = NULL;
    void* own = NULL;
    if (saanru_py_is(o, py.PyBytes_Type)) {
        char* b = NULL;
        if (py.PyBytes_AsStringAndSize(o, &b, &n) == 0) s = b;
    } else if (saanru_py_is(o, py.PyByteArray_Type)) {
        s = py.PyByteArray_AsString(o);
        n = py.PyByteArray_Size(o);
    } else {
        s = py.PyUnicode_AsUTF8AndSize(o, &n);
        if (!s) {
            /* Half a surrogate pair has no UTF-8, and a byte that was none before goes back. */
            py.PyErr_Clear();
            own = py.PyUnicode_AsEncodedString(o, "utf-8", "surrogateescape");
            if (!own) { py.PyErr_Clear(); own = py.PyUnicode_AsEncodedString(o, "utf-8", "surrogatepass"); }
            char* b = NULL;
            if (own && py.PyBytes_AsStringAndSize(own, &b, &n) == 0) s = b;
        }
    }
    if (!s) return saanru_py_unfit("a str", o);
    *out = saanru_string_from(s, (int64_t)n);
    if (own) py.Py_DecRef(own);
    return true;
}
/* What `if` and `print` of Python make of it. */
static bool saanru_py_to_truth(void* o, void* out) {
    int yes = py.PyObject_IsTrue(o);
    *(bool*)out = yes > 0;
    return yes >= 0;
}
static bool saanru_py_to_shown(void* o, void* out) {
    void* text = py.PyObject_Str(o);
    bool ok = text && saanru_py_to_text(text, (saanru_string*)out);
    if (text) py.Py_DecRef(text);
    return ok;
}
static bool saanru_py_to_object(void* o, void* out) { ((saanru_py*)out)->o = saanru_py_kept(o); return true; }
static bool saanru_py_to_nothing(void* o, void* out) { (void)o; (void)out; return true; }

/* The parts of a list or anything else that can be gone through. Code that runs for one of
   them can change a list, so that one is kept until the next. */
typedef struct { void *all, *part; int64_t count; bool tuple; } saanru_py_parts;
static bool saanru_py_open(saanru_py_parts* s, void* o, const char* want) {
    if (saanru_py_is(o, py.PyUnicode_Type) || saanru_py_is(o, py.PyBytes_Type) || saanru_py_is(o, py.PyDict_Type)) return saanru_py_unfit(want, o);
    s->part = NULL;
    s->all = py.PySequence_Fast(o, "");
    if (!s->all) return py.PyErr_ExceptionMatches(py.PyExc_TypeError) ? saanru_py_unfit(want, o) : false;
    s->tuple = !saanru_py_is(s->all, py.PyList_Type);
    s->count = (int64_t)py.PyObject_Size(s->all);
    return true;
}
static bool saanru_py_open_pairs(saanru_py_parts* s, void* o) {
    s->part = NULL;
    s->all = py.PyMapping_Items(o);
    if (!s->all) return saanru_py_unfit("a dict", o);
    s->tuple = false;
    s->count = (int64_t)py.PyObject_Size(s->all);
    return true;
}
static void* saanru_py_part(saanru_py_parts* s, int64_t i) {
    if (s->tuple) return py.PyTuple_GetItem(s->all, (intptr_t)i);
    void *x = py.PyList_GetItem(s->all, (intptr_t)i), *old = s->part;
    if (!x) { py.PyErr_Clear(); x = py._Py_NoneStruct; }
    s->part = saanru_py_kept(x);
    if (old) py.Py_DecRef(old);
    return x;
}
static void* saanru_py_pair_part(saanru_py_parts* s, int64_t i, int which) { return py.PyTuple_GetItem(py.PyList_GetItem(s->all, (intptr_t)i), which); }
static void saanru_py_close(saanru_py_parts* s) {
    if (s->part) py.Py_DecRef(s->part);
    py.Py_DecRef(s->all);
}

/* The field `name` of a dict or of any other object. NULL without an exception when there is
   none and `may_lack`. The caller owns it. */
static void* saanru_py_field(void* o, void** slot, const char* name, bool may_lack) {
    void* k = saanru_py_word(slot, name);
    if (!k) return NULL;
    void* x;
    if (saanru_py_is(o, py.PyDict_Type)) {
        x = py.PyDict_GetItemWithError(o, k);
        if (x) return saanru_py_kept(x);
    } else {
        x = py.PyObject_GetAttr(o, k);
        if (x) return x;
        if (py.PyErr_ExceptionMatches(py.PyExc_AttributeError)) py.PyErr_Clear();
    }
    if (may_lack || py.PyErr_Occurred()) return NULL;
    char want[120];
    snprintf(want, sizeof want, "something with `%.80s`", name);
    saanru_py_unfit(want, o);
    return NULL;
}
static void saanru_py_field_done(void* x) { if (x) py.Py_DecRef(x); }

/* Numbers out of memory that the object shows, as arrays of numpy do: 1 when that worked, 0
   when there is no such memory. */
static int saanru_py_to_numbers(void* o, char want, void** data, int64_t* count) {
    if (saanru_py_is(o, py.PyList_Type) || saanru_py_is(o, py.PyTuple_Type) || !py.PyObject_CheckBuffer(o)) return 0;
    saanru_py_buffer b;
    if (py.PyObject_GetBuffer(o, &b, SAANRU_PY_STRIDES | SAANRU_PY_FORMAT) != 0) { py.PyErr_Clear(); return 0; }
    const char* f = b.format ? b.format : "B";
    if (*f == '@' || *f == '=' || *f == '<') f++;
    char is = 0;
    if (f[0] && !f[1] && b.ndim == 1) {
        if (strchr("bhilqn", f[0])) is = b.itemsize == 1 ? 'b' : b.itemsize == 2 ? 'h' : b.itemsize == 4 ? 'i' : 'q';
        if (strchr("BHILQN", f[0])) is = b.itemsize == 1 ? 'B' : b.itemsize == 2 ? 'H' : b.itemsize == 4 ? 'I' : 'Q';
        if (strchr("fd?", f[0])) is = f[0];
    }
    if (!is) { py.PyBuffer_Release(&b); return 0; }
    int64_t n = b.itemsize ? (int64_t)(b.len / b.itemsize) : 0;
    void* to = n ? saanru_hdr_alloc((int64_t)saanru_number_size(want) * n) : NULL;
    bool ok = saanru_copy_numbers(to, want, (const char*)b.buf, is, b.strides ? (int64_t)b.strides[0] : (int64_t)b.itemsize, n);
    py.PyBuffer_Release(&b);
    if (!ok) { saanru_hdr_drop(to); return -1; }
    *data = to;
    *count = n;
    return 1;
}

/* ---- Functions of Saanru for Python. */
static void saanru_py_again(void);
#ifdef SAANRU_LIBRARY
static _Thread_local int saanru_py_depth;
#endif
/* False when an error stopped it, which is in `why` then. */
static bool saanru_py_visit(saanru_callable* c, void* frame, saanru_stopped* why) {
#ifdef SAANRU_LIBRARY
    jmp_buf here;
    jmp_buf* outer = saanru_catch;
    int depth = saanru_py_depth;
    if (_setjmp(here) == 0) {
        saanru_catch = &here;
        c->kind->run(c->of, frame);
        saanru_catch = outer;
        return true;
    }
    saanru_catch = outer;
    saanru_py_depth = depth;
    *why = (saanru_stopped){ NULL, NULL, strdup(saanru_error_text), 0 };
    return false;
#else
    (void)why;
#ifdef SAANRU_TASKS
    saanru_task* t = saanru_here ? saanru_here->now : NULL;
    if (t && t->guarded) {
        if (saanru_task_visit(t, c->kind->run, c->of, frame)) return true;
        *why = (saanru_stopped){ t->kind, t->fn, t->error, t->at };
        t->error = NULL;
        return false;
    }
#endif
    c->kind->run(c->of, frame);
    return true;
#endif
}
static void saanru_py_forget(void* capsule) {
    saanru_callable* c = (saanru_callable*)py.PyCapsule_GetPointer(capsule, NULL);
    /* What it captured belongs to one thread. */
    if (pthread_equal(c->home, pthread_self())) saanru_callable_free(c);
}
static void* saanru_py_called(void* capsule, void* const* args, intptr_t n) {
    saanru_callable* c = (saanru_callable*)py.PyCapsule_GetPointer(capsule, NULL);
    char text[160];
    if (!pthread_equal(c->home, pthread_self())) {
        py.PyErr_SetString(py.PyExc_RuntimeError, "a function of Saanru can only be called on the thread that made it");
        return NULL;
    }
    if (saanru_callable_dead(c)) {
        py.PyErr_SetString(py.PyExc_RuntimeError, "this function of Saanru went with the call that made it, which failed");
        return NULL;
    }
    if (n != c->kind->count) {
        snprintf(text, sizeof text, "the function of Saanru expects %d argument(s), found %lld", c->kind->count, (long long)n);
        py.PyErr_SetString(py.PyExc_TypeError, text);
        return NULL;
    }
    int64_t few[32];
    void* frame = c->kind->frame <= sizeof few ? few : malloc(c->kind->frame);
    if (!frame) saanru_no_memory();
    void* r = NULL;
    if (c->kind->take(frame, args)) {
        saanru_stopped why;
        bool went = saanru_py_visit(c, frame, &why);
        saanru_py_again();
        if (went) {
            r = saanru_callable_give(c, frame);
        } else {
            py.PyErr_SetString(py.PyExc_RuntimeError, why.text ? why.text : "");
            saanru_stop(why);
        }
    }
    if (frame != few) free(frame);
    if (r) return r;
    char* why = saanru_unfit_text();
    if (why) py.PyErr_SetString(py.PyExc_TypeError, why);
    else if (c->failed) py.PyErr_SetString(py.PyExc_RuntimeError, c->failed);
    free(why);
    free(c->failed);
    c->failed = NULL;
    return NULL;
}
static void* saanru_py_function(saanru_callable* c) {
    static struct { const char* name; void* f; int flags; const char* doc; } method = { "saanru", NULL, 0x80 /* METH_FASTCALL */, NULL };
    method.f = (void*)saanru_py_called;
    void* capsule = py.PyCapsule_New(c, NULL, saanru_py_forget);
    if (!capsule) return NULL;
    void* f = py.PyCFunction_NewEx(&method, capsule, NULL);
    py.Py_DecRef(capsule);
    return f;
}

/* ---- The interpreter and its lock. */
#ifndef SAANRU_PY_LIBRARY
#define SAANRU_PY_LIBRARY ""
#define SAANRU_PY_HOME ""
#define SAANRU_PY_EXE ""
#define SAANRU_PY_SITE ""
#define SAANRU_PY_MODULES ""
#endif
__attribute__((noreturn)) static void saanru_py_missing(const char* why) {
    char text[600];
    snprintf(text, sizeof text, "cannot start Python: %.500s", why);
    saanru_fail("python", NULL, text, 0);
}
static void* saanru_py_write(void* self, void* const* args, intptr_t n) {
    (void)self;
    char* b = NULL;
    intptr_t size = 0;
    if (n != 1 || py.PyBytes_AsStringAndSize(args[0], &b, &size) != 0) return NULL;
    saanru_write(b, 1, (size_t)size, stdout);
    return saanru_py_int((int64_t)size);
}
static void* saanru_py_flush(void* self, void* const* args, intptr_t n) { (void)self; (void)args; (void)n; fflush(stdout); return saanru_py_unit(); }
static void* saanru_py_own_function(void* def) { return py.PyCFunction_NewEx(def, NULL, NULL); }

/* In 3.9 this is only in the headers, for calls without names. */
static void* (*saanru_py_call_with)(void*, void* const*, size_t, void*);
static void* saanru_py_call_old(void* f, void* const* args, size_t n, void* names) {
    if (!names) return saanru_py_call_with(f, args, n, NULL);
    void* named = py.PyDict_New();
    size_t before = n & ~((size_t)1 << (8 * sizeof(size_t) - 1));
    intptr_t count = py.PyObject_Size(names);
    for (intptr_t i = 0; named && i < count; i++) if (py.PyDict_SetItem(named, py.PyTuple_GetItem(names, i), args[before + (size_t)i]) != 0) { py.Py_DecRef(named); named = NULL; }
    void* r = named ? saanru_py_call_with(f, args, n, named) : NULL;
    if (named) py.Py_DecRef(named);
    return r;
}
static void* saanru_py_symbol(void* lib, const char* name) {
    void* f = dlsym(lib, name);
    if (f || strcmp(name, "PyObject_Vectorcall") != 0) return f;
    saanru_py_call_with = (void* (*)(void*, void* const*, size_t, void*))dlsym(lib, "PyObject_VectorcallDict");
    return saanru_py_call_with ? (void*)saanru_py_call_old : NULL;
}

static bool saanru_py_ours; /* whether the interpreter is there for this program alone */
static int saanru_py_host;  /* else what gives the lock back to the host */
static pthread_t saanru_py_first;
static void saanru_py_end(void);
#if defined(SAANRU_TASKS) && !defined(SAANRU_LIBRARY)
static void saanru_py_fork(int when);
#endif
static void saanru_py_begin(void) {
    void* lib = dlsym(RTLD_DEFAULT, "Py_IsInitialized") ? dlopen(NULL, RTLD_NOW) : NULL; /* a host that is Python itself */
    if (!lib) {
        const char* path = getenv("SAANRU_LIBPYTHON");
        if (!path || !*path) path = SAANRU_PY_LIBRARY;
        if (!*path) saanru_py_missing("the program was built where there is none; set SAANRU_LIBPYTHON to a libpython, or build it again");
        lib = dlopen(path, RTLD_NOW | RTLD_GLOBAL);
        if (!lib) saanru_py_missing(dlerror());
    }
    const char* lack = NULL;
#define SAANRU_PY_FIND(name) if (!(*(void**)&py.name = saanru_py_symbol(lib, #name))) lack = #name;
#define SAANRU_PY_FIND_FUNCTION(ret, name, args) SAANRU_PY_FIND(name)
    SAANRU_PY_FUNCTIONS(SAANRU_PY_FIND_FUNCTION)
    SAANRU_PY_OBJECTS(SAANRU_PY_FIND)
    SAANRU_PY_ERRORS(SAANRU_PY_FIND)
    if (lack) {
        char text[200];
        snprintf(text, sizeof text, "it is too old, because it has no `%s`; Saanru needs CPython 3.9 or newer", lack);
        saanru_py_missing(text);
    }
    bool ours = saanru_py_ours = !py.Py_IsInitialized();
    saanru_py_first = pthread_self();
    const char* old = getenv("PYTHONHOME");
    char* home = old ? strdup(old) : NULL;
    if (ours) {
        const char* base = SAANRU_PY_HOME;
        if (!old && *base) setenv("PYTHONHOME", base, 1);
        py.Py_InitializeEx(0);
        if (home) setenv("PYTHONHOME", home, 1); else unsetenv("PYTHONHOME");
    } else {
        saanru_py_host = py.PyGILState_Ensure();
    }
#define SAANRU_PY_VALUE_OF(name) py.name = *(void**)py.name;
    SAANRU_PY_ERRORS(SAANRU_PY_VALUE_OF)
    void* one = py.PyLong_FromLongLong(1);
    while (py.type_at < 8 && ((void**)one)[py.type_at] != py.PyLong_Type) py.type_at++;
    static struct { int slot; void* f; } slots[] = { { 1 /* bf_getbuffer */, NULL }, { 52 /* tp_dealloc */, NULL }, { 0, NULL } };
    static struct { const char* name; int size, item; unsigned flags; void* slots; } spec = { "saanru.Numbers", 0, 0, 0, slots };
    slots[0].f = (void*)saanru_py_view_get;
    slots[1].f = (void*)saanru_py_view_free;
    spec.size = (int)((size_t)(py.type_at + 1) * sizeof(void*) + sizeof(saanru_py_view));
    py.view = py.PyType_FromSpec(&spec);
    void* code = py.Py_CompileString(saanru_py_help, "<saanru>", 257 /* a file */);
    py.help = code ? py.PyImport_ExecCodeModule("_saanru", code) : NULL;
    py.builtins = py.PyImport_AddModule("builtins");
    py.eval = py.PyObject_GetAttrString(py.builtins, "eval");
    py.exec = py.PyObject_GetAttrString(py.builtins, "exec");
    py.names = py.PyModule_GetDict(py.PyImport_AddModule("__main__"));
    static struct { const char* name; void* f; int flags; const char* doc; } write = { "write", NULL, 0x80, NULL }, flush = { "flush", NULL, 0x80, NULL };
    write.f = (void*)saanru_py_write;
    flush.f = (void*)saanru_py_flush;
    void* begin = py.help && py.view && ours ? py.PyObject_GetAttrString(py.help, "begin") : NULL;
    if (begin) {
        void* argv = saanru_py_list(saanru_argc);
        for (int i = 0; argv && i < saanru_argc; i++) argv = saanru_py_list_put(argv, i, saanru_py_text(saanru_argv[i], (int64_t)strlen(saanru_argv[i])));
        void* args[] = {
            saanru_py_own_function(&write), saanru_py_own_function(&flush), home ? saanru_py_text(home, (int64_t)strlen(home)) : saanru_py_unit(),
            argv, saanru_py_text(SAANRU_PY_EXE, (int64_t)strlen(SAANRU_PY_EXE)),
            saanru_py_text(SAANRU_PY_MODULES, (int64_t)strlen(SAANRU_PY_MODULES)), saanru_py_text(SAANRU_PY_SITE, (int64_t)strlen(SAANRU_PY_SITE))
        };
        py.PyObject_Vectorcall(begin, args, sizeof args / sizeof *args, NULL);
    }
    free(home);
    if (py.PyErr_Occurred() || !py.help || !py.view) {
        void *type = NULL, *value = NULL, *trace = NULL;
        py.PyErr_Fetch(&type, &value, &trace);
        void* text = value ? py.PyObject_Str(value) : NULL;
        const char* s = text ? py.PyUnicode_AsUTF8AndSize(text, NULL) : NULL;
        saanru_py_missing(s ? s : "its own library does not load");
    }
#ifndef SAANRU_LIBRARY
    if (ours) atexit(saanru_py_end);
#ifdef SAANRU_TASKS
    if (ours) saanru_task_forks = saanru_py_fork;
#endif
#endif
}

static pthread_once_t saanru_py_once = PTHREAD_ONCE_INIT;
#ifdef SAANRU_LIBRARY
/* The caller may have the lock, and wants it back as it was. */
static _Thread_local int saanru_py_was;
static void saanru_py_begin_free(void) { saanru_py_begin(); if (saanru_py_ours) py.PyEval_SaveThread(); else py.PyGILState_Release(saanru_py_host); }
static void saanru_py_enter(void) {
    if (saanru_py_depth++) return;
    pthread_once(&saanru_py_once, saanru_py_begin_free);
    saanru_py_was = py.PyGILState_Ensure();
}
static void saanru_py_leave(void) { if (--saanru_py_depth == 0) py.PyGILState_Release(saanru_py_was); }
static void saanru_py_again(void) {}
static void saanru_py_rest(void) {}
#else
/* A thread keeps what it needs to come back. A program with one thread also keeps the lock
   from one operation to the next, unless Python has other threads by now or it waits. */
static SAANRU_PER_THREAD bool saanru_py_here;
static SAANRU_PER_THREAD void* saanru_py_left;
static SAANRU_PER_THREAD int saanru_py_was;
static void saanru_py_begin_here(void) { saanru_py_begin(); saanru_py_here = true; }
static void saanru_py_enter(void) {
    if (saanru_py_here) return;
    if (saanru_py_left) {
        py.PyEval_RestoreThread(saanru_py_left);
    } else {
        pthread_once(&saanru_py_once, saanru_py_begin_here);
        if (!saanru_py_here) saanru_py_was = py.PyGILState_Ensure();
    }
    saanru_py_here = true;
}
static void saanru_py_again(void) { saanru_py_enter(); }
static void saanru_py_rest(void) {
    if (!saanru_py_here) return;
    saanru_py_left = py.PyEval_SaveThread();
    saanru_py_here = false;
}
static void saanru_py_leave(void) {
#ifndef SAANRU_ATOMIC_RC
    if (!py.PyThreadState_Next(py.PyInterpreterState_ThreadHead(py.PyInterpreterState_Main()))) return;
#endif
    saanru_py_rest();
}
#ifdef SAANRU_TASKS
/* The copy has only this thread, and Python has to hear of that. */
static void saanru_py_fork(int when) {
    if (when == 0) { saanru_py_enter(); py.PyOS_BeforeFork(); return; }
    if (when == 1) py.PyOS_AfterFork_Parent(); else py.PyOS_AfterFork_Child();
    saanru_py_leave();
}
#endif
#ifdef SAANRU_ATOMIC_RC
static void saanru_py_thread_end(void) {
    if (!saanru_py_left) return;
    py.PyEval_RestoreThread(saanru_py_left);
    saanru_py_left = NULL;
    py.PyGILState_Release(saanru_py_was);
}
#undef SAANRU_THREAD_END
#ifdef SAANRU_TASKS
#define SAANRU_THREAD_END() (saanru_loop_end(), saanru_py_thread_end())
#else
#define SAANRU_THREAD_END() saanru_py_thread_end()
#endif
#endif
#endif

/* The message of the exception, which the caller frees. With `show` the program ends with it,
   so it says where in Python that was. */
static char* saanru_py_error(bool show) {
    char* text = saanru_unfit_text();
    if (text) { py.PyErr_Clear(); return text; }
    void *type = NULL, *value = NULL, *trace = NULL;
    py.PyErr_Fetch(&type, &value, &trace);
    py.PyErr_NormalizeException(&type, &value, &trace);
    if (value && trace) py.PyException_SetTraceback(value, trace);
    void* explain = value ? py.PyObject_GetAttrString(py.help, "explain") : NULL;
    void* args[] = { value, show ? saanru_py_bool(true) : saanru_py_bool(false) };
    void* said = explain ? py.PyObject_Vectorcall(explain, args, 2, NULL) : NULL;
    if (said && saanru_py_is(said, py.PyLong_Type)) {
        int over;
        int code = (int)py.PyLong_AsLongLongAndOverflow(said, &over);
        exit(code);
    }
    const char* s = said ? py.PyUnicode_AsUTF8AndSize(said, NULL) : NULL;
    text = strdup(s ? s : "an exception that has no text");
    py.PyErr_Clear();
    if (said) py.Py_DecRef(said);
    if (explain) py.Py_DecRef(explain);
    py.Py_DecRef(args[1]);
    if (type) py.Py_DecRef(type);
    if (value) py.Py_DecRef(value);
    if (trace) py.Py_DecRef(trace);
    if (!text) saanru_no_memory();
    return text;
}

/* ---- Operations. */
typedef struct saanru_py_job {
    void* (*work)(struct saanru_py_job* j, void** a); /* with room before the first of `a` */
    saanru_py_site* site;
    const saanru_operand* args;
    int n;
    void* out;
    bool (*to)(void*, void*);
    bool last;
    char* error;
    void* waiter;
    saanru_stopped stopped;
} saanru_py_job;

/* A module, or something in one. Modules, functions and types stay what they are, so they
   are looked up once. */
static void* saanru_py_module(saanru_py_site* s) {
    if (s->found) return saanru_py_kept(s->found);
    void* f = py.PyObject_GetAttrString(py.help, "module");
    void* path = saanru_py_word(&s->word, s->name);
    void* x = f && path ? py.PyObject_Vectorcall(f, &path, 1, NULL) : NULL;
    if (f) py.Py_DecRef(f);
    if (x && (saanru_py_is(x, py.PyModule_Type) || py.PyCallable_Check(x))) s->found = saanru_py_kept(x);
    return x;
}

/* A function that the program has written in Python. */
static void* saanru_py_own(saanru_py_site* s) {
    saanru_guest* g = &saanru_py_guests[s->op - SAANRU_PY_OWN];
    if (!g->module) {
        void* f = py.PyObject_GetAttrString(py.help, "own");
        void* args[] = { saanru_py_text(g->name, (int64_t)strlen(g->name)), saanru_py_text(g->file, (int64_t)strlen(g->file)), saanru_py_text(g->code, (int64_t)strlen(g->code)) };
        g->module = f && args[0] && args[1] && args[2] ? py.PyObject_Vectorcall(f, args, 3, NULL) : NULL;
        for (int i = 0; i < 3; i++) if (args[i]) py.Py_DecRef(args[i]);
        if (f) py.Py_DecRef(f);
    }
    if (g->module && !s->found) s->found = py.PyObject_GetAttr(g->module, s->word);
    return s->found ? saanru_py_kept(s->found) : NULL;
}

static void* saanru_py_code(void* f, void* text) {
    void* args[] = { text, py.names };
    return py.PyObject_Vectorcall(f, args, 2, NULL);
}

static void* saanru_py_do(saanru_py_job* j, void** a) {
    saanru_py_site* s = j->site;
    int n = j->n, named = 0;
    void* word = NULL;
    if (s->op == SAANRU_PY_CALL || s->op == SAANRU_PY_METHOD) {
        while (named < n && j->args[n - named - 1].name) named++;
        if (named && !s->names) {
            void* names = saanru_py_tuple(named);
            for (int i = 0; names && i < named; i++) names = saanru_py_tuple_put(names, i, py.PyUnicode_InternFromString(j->args[n - named + i].name));
            if (!(s->names = names)) return NULL;
        }
    }
    if (s->name && s->op != SAANRU_PY_MODULE && !(word = saanru_py_word(&s->word, s->name))) return NULL;
    switch (s->op) {
        case SAANRU_PY_VALUE: return saanru_py_kept(a[0]);
        case SAANRU_PY_MODULE: return saanru_py_module(s);
        case SAANRU_PY_GET: return py.PyObject_GetAttr(a[0], word);
        case SAANRU_PY_SET: return py.PyObject_SetAttr(a[0], word, a[1]) == 0 ? saanru_py_unit() : NULL;
        /* The place before the arguments is free, which spares a method of an object a copy.
           Code in a text has the names of its caller, and here that is no function of Python. */
        case SAANRU_PY_CALL:
            if (n == 2 && (a[0] == py.eval || a[0] == py.exec)) return saanru_py_code(a[0], a[1]);
            return py.PyObject_Vectorcall(a[0], a + 1, (size_t)(n - 1 - named) | (size_t)1 << (8 * sizeof(size_t) - 1), s->names);
        case SAANRU_PY_METHOD:
            if (n == 2 && a[0] == py.builtins && strcmp(s->name, "eval") == 0) return saanru_py_code(py.eval, a[1]);
            if (n == 2 && a[0] == py.builtins && strcmp(s->name, "exec") == 0) return saanru_py_code(py.exec, a[1]);
            return py.PyObject_VectorcallMethod(word, a, (size_t)(n - named) | (size_t)1 << (8 * sizeof(size_t) - 1), s->names);
        case SAANRU_PY_ITEM: return py.PyObject_GetItem(a[0], a[1]);
        case SAANRU_PY_SET_ITEM: return py.PyObject_SetItem(a[0], a[1], a[2]) == 0 ? saanru_py_unit() : NULL;
        case SAANRU_PY_NEGATIVE: return py.PyNumber_Negative(a[0]);
        case SAANRU_PY_LEN: {
            intptr_t len = py.PyObject_Size(a[0]);
            return len < 0 ? NULL : saanru_py_int((int64_t)len);
        }
        /* A loop has a list with the iterator, and with the element that it is at. */
        case SAANRU_PY_ITER: {
            void* it = py.PyObject_GetIter(a[0]);
            void* l = it ? saanru_py_list_put(saanru_py_list(2), 0, it) : NULL;
            return l ? saanru_py_list_put(l, 1, saanru_py_unit()) : NULL;
        }
        case SAANRU_PY_MORE: {
            void* x = py.PyIter_Next(py.PyList_GetItem(a[0], 0));
            if (!x && py.PyErr_Occurred()) return NULL;
            if (x && py.PyList_SetItem(a[0], 1, x) != 0) return NULL;
            return saanru_py_int(x ? INT64_MAX : 0);
        }
        case SAANRU_PY_NEXT: return saanru_py_kept(py.PyList_GetItem(a[0], 1));
        case SAANRU_PY_BINARY: return py.PyNumber_Add(a[0], a[1]);
        case SAANRU_PY_BINARY + 1: return py.PyNumber_Subtract(a[0], a[1]);
        case SAANRU_PY_BINARY + 2: return py.PyNumber_Multiply(a[0], a[1]);
        case SAANRU_PY_BINARY + 3: return py.PyNumber_TrueDivide(a[0], a[1]);
        case SAANRU_PY_BINARY + 4: return py.PyNumber_Remainder(a[0], a[1]);
        case SAANRU_PY_BINARY + 5: return py.PyObject_RichCompare(a[0], a[1], 2);
        case SAANRU_PY_BINARY + 6: return py.PyObject_RichCompare(a[0], a[1], 3);
        case SAANRU_PY_BINARY + 7: return py.PyObject_RichCompare(a[0], a[1], 0);
        case SAANRU_PY_BINARY + 8: return py.PyObject_RichCompare(a[0], a[1], 1);
        case SAANRU_PY_BINARY + 9: return py.PyObject_RichCompare(a[0], a[1], 4);
        case SAANRU_PY_BINARY + 10: return py.PyObject_RichCompare(a[0], a[1], 5);
        case SAANRU_PY_BINARY + 11: return py.PyNumber_And(a[0], a[1]);
        case SAANRU_PY_BINARY + 12: return py.PyNumber_Or(a[0], a[1]);
        case SAANRU_PY_BINARY + 13: return py.PyNumber_Xor(a[0], a[1]);
        case SAANRU_PY_BINARY + 14: return py.PyNumber_Lshift(a[0], a[1]);
        case SAANRU_PY_BINARY + 15: return py.PyNumber_Rshift(a[0], a[1]);
        default: return saanru_py_own(s);
    }
}

/* On the stack that the thread came with: newer Pythons look at where that ends. */
static void saanru_py_job_run(void* p) {
    saanru_py_job* j = (saanru_py_job*)p;
    void* few[10];
    void** a = j->n < 10 ? few : (void**)malloc(((size_t)j->n + 1) * sizeof(void*));
    if (!a) saanru_no_memory();
    a++;
    saanru_py_enter();
    int made = 0;
    while (made < j->n && (a[made] = j->args[made].into(j->args[made].of))) made++;
    void* r = made == j->n ? j->work(j, a) : NULL;
    for (int i = 0; i < made; i++) py.Py_DecRef(a[i]);
    if (!r || !j->to(r, j->out)) j->error = saanru_py_error(j->last);
    if (r) py.Py_DecRef(r);
    saanru_py_leave();
    if (a - 1 != few) free(a - 1);
}

#if defined(SAANRU_ATOMIC_RC) && !defined(SAANRU_LIBRARY)
/* Before the first other thread starts. Python takes the thread that it starts on for the
   main one, whose state has to stay until the end of the process. */
static void saanru_py_begin_first(void* p) { (void)p; pthread_once(&saanru_py_once, saanru_py_begin_here); saanru_py_rest(); }
#undef SAANRU_THREAD_BEGIN
#define SAANRU_THREAD_BEGIN() SAANRU_ON_THREAD(saanru_py_begin_first, NULL)
#endif

static void saanru_py_job_do(saanru_py_job* j, saanru_failure* failure) {
    saanru_do(&j->stopped, saanru_py_job_run, j);
    if (__builtin_expect(j->stopped.text != NULL, 0)) { free(j->error); saanru_stop_again(&j->stopped); }
    if (__builtin_expect(j->error != NULL, 0)) {
        if (failure) { failure->text = j->error; return; }
        saanru_fail_with("python", j->site->fn, j->error, j->site->at);
    }
}
static void saanru_py_run(saanru_py_site* site, const saanru_operand* args, int n, void* out, bool (*to)(void*, void*), saanru_failure* failure) {
    if (failure && failure->text) return;
    saanru_py_job j = { saanru_py_do, site, args, n, out, to, saanru_is_last(failure), NULL, NULL };
    saanru_py_job_do(&j, failure);
}

/* `x.await`: asyncio has a loop on a thread of its own, so that a coroutine goes on while
   the program does other things. Meanwhile a task lets others go on. */
#ifdef SAANRU_TASKS
typedef struct { saanru_loop* loop; saanru_task* task; } saanru_py_waiter;
static void* saanru_py_settled(void* capsule, void* const* args, intptr_t n) {
    (void)args; (void)n;
    saanru_py_waiter* w = (saanru_py_waiter*)py.PyCapsule_GetPointer(capsule, NULL);
    saanru_task_call(w->loop, w->task);
    return saanru_py_unit();
}
#endif
static void* saanru_py_wait_begin(saanru_py_job* j, void** a) {
    void* wait = py.PyObject_GetAttrString(py.help, "wait");
    void* done;
#ifdef SAANRU_TASKS
    static struct { const char* name; void* f; int flags; const char* doc; } settled = { "settled", NULL, 0x80, NULL };
    settled.f = (void*)saanru_py_settled;
    void* capsule = py.PyCapsule_New(j->waiter, NULL, NULL);
    done = capsule ? py.PyCFunction_NewEx(&settled, capsule, NULL) : NULL;
    if (capsule) py.Py_DecRef(capsule);
#else
    (void)j;
    done = saanru_py_unit();
#endif
    void* args[] = { a[0], done };
    void* future = wait && done ? py.PyObject_Vectorcall(wait, args, 2, NULL) : NULL;
    if (wait) py.Py_DecRef(wait);
    if (done) py.Py_DecRef(done);
    return future;
}
static void* saanru_py_wait_end(saanru_py_job* j, void** a) {
    void* word = saanru_py_word(&j->site->word, "result");
    return word ? py.PyObject_VectorcallMethod(word, a, 1, NULL) : NULL;
}
static void* saanru_py_into_object(const void* v) { void* o = ((const saanru_py*)v)->o; return saanru_py_kept(o ? o : py._Py_NoneStruct); }
static void saanru_py_drop(saanru_py* v);
static void saanru_py_await(saanru_py_site* site, const saanru_operand* args, int n, void* out, bool (*to)(void*, void*), saanru_failure* failure) {
    if (failure && failure->text) return;
    saanru_py future SAANRU_OWNER(saanru_py_drop) = { NULL };
    saanru_py_job j = { saanru_py_wait_begin, site, args, n, &future, saanru_py_to_object, saanru_is_last(failure), NULL, NULL };
#ifdef SAANRU_TASKS
    saanru_loop* l = saanru_loop_get();
    saanru_poll_open(l);
    saanru_py_waiter w = { l, l->now };
    j.waiter = &w;
#endif
    saanru_py_job_do(&j, failure);
    if (!future.o) return;
#ifdef SAANRU_TASKS
    saanru_task_answer(l);
#endif
    saanru_operand it = { &future, saanru_py_into_object, NULL };
    saanru_py_job k = { saanru_py_wait_end, site, &it, 1, out, to, saanru_is_last(failure), NULL, NULL };
    saanru_py_job_do(&k, failure);
    saanru_py_drop(&future);
#ifdef SAANRU_TASKS
    if (!failure || !failure->text) saanru_task_mind(l);
#endif
}

/* ---- Values that the program holds. */
/* A text that is written in the program. */
typedef struct { void* made; const char* text; int64_t len; } saanru_py_literal;
static void* saanru_py_into_literal(const void* v) {
    saanru_py_literal* t = (saanru_py_literal*)(uintptr_t)v;
    if (!t->made && !(t->made = saanru_py_text(t->text, t->len))) return NULL;
    return saanru_py_kept(t->made);
}
static saanru_py saanru_py_clone(saanru_py v) {
    if (v.o) { saanru_py_enter(); py.Py_IncRef(v.o); saanru_py_leave(); }
    return v;
}
static void saanru_py_let_go(void* o) { saanru_py_enter(); py.Py_DecRef(o); saanru_py_leave(); }
static void saanru_py_drop(saanru_py* v) {
    void* o = v->o;
    v->o = NULL;
    if (o) SAANRU_ON_THREAD(saanru_py_let_go, o);
}
/* As part of a struct that is printed or compared. */
static void saanru_py_put(saanru_py v) {
    static saanru_py_site s = { SAANRU_PY_VALUE, NULL, "println", 0, NULL, NULL, NULL };
    saanru_operand a = { &v, saanru_py_into_object, NULL };
    saanru_string text = saanru_string_new();
    saanru_py_run(&s, &a, 1, &text, saanru_py_to_shown, NULL);
    saanru_write(text.ptr, 1, (size_t)text.len, stdout);
    saanru_string_drop(text);
}
static bool saanru_py_same(saanru_py x, saanru_py y) {
    static saanru_py_site s = { SAANRU_PY_BINARY + 5, NULL, "==", 0, NULL, NULL, NULL };
    saanru_operand a[] = { { &x, saanru_py_into_object, NULL }, { &y, saanru_py_into_object, NULL } };
    bool same = false;
    saanru_py_run(&s, a, 2, &same, saanru_py_to_truth, NULL);
    return same;
}

/* At the end of the process: what Python would do at its own end that others can see. */
static void saanru_py_end_run(void) {
    void* end = py.PyObject_GetAttrString(py.help, "end");
    if (end) py.PyObject_Vectorcall(end, NULL, 0, NULL);
    py.PyErr_Clear();
}
static void saanru_py_end(void) {
    if (!pthread_equal(saanru_py_first, pthread_self())) return;
#ifdef SAANRU_TASKS
    if (saanru_here && saanru_here->now->stack) return;
#endif
    saanru_py_enter();
    saanru_py_end_run();
}
