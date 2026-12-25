/* Called by std::py::call in a native program. Paths are supplied by the compiler
   from the same virtual environment that installed the package. */
#define PY_SSIZE_T_CLEAN
#include <Python.h>
#include <pthread.h>
#include <stdint.h>
#include <stdlib.h>
#include <string.h>

static pthread_mutex_t krait_python_init = PTHREAD_MUTEX_INITIALIZER;

/* The leading byte distinguishes a result from an exception. Python exceptions
   can contain NUL, so replace it before returning a C string to Krait. */
static char *reply(char tag, const char *text, size_t size) {
    if (size > SIZE_MAX - 2) return NULL;
    char *s = malloc(size + 2);
    if (!s) return NULL;
    s[0] = tag;
    for (size_t i = 0; i < size; i++) s[i + 1] = text[i] ? text[i] : '?';
    s[size + 1] = 0;
    return s;
}

/* The first thread initializes CPython and releases the GIL before other callers
   enter. An embedding host may already own the interpreter. */
static int start_python(char **error) {
    int ready = 1;
    pthread_mutex_lock(&krait_python_init);
    if (!Py_IsInitialized()) {
        PyConfig config;
        PyConfig_InitIsolatedConfig(&config);
        // The host process may exit without finalizing CPython. Make Python's
        // writes visible even when stdout is a pipe.
        config.buffered_stdio = 0;
        PyStatus status = PyConfig_SetBytesString(&config, &config.program_name, KRAIT_PY_PROGRAM);
        if (!PyStatus_Exception(status)) status = Py_InitializeFromConfig(&config);
        if (PyStatus_Exception(status)) {
            const char *message = status.err_msg ? status.err_msg : "could not initialize CPython";
            *error = reply('!', message, strlen(message));
            ready = 0;
        }
        PyConfig_Clear(&config);
        if (ready) PyEval_SaveThread();
    }
    pthread_mutex_unlock(&krait_python_init);
    return ready;
}

/* No caller-provided names or JSON are inserted into Python source. An already
   initialized host interpreter may need the project's site-packages on sys.path. */
static const char call_package[] =
    "import sys, site, importlib, json\n"
    "for path in dict.fromkeys((purelib, platlib)):\n"
    "    if path not in sys.path:\n"
    "        site.addsitedir(path)\n"
    "        sys.path.remove(path)\n"
    "        sys.path.insert(0, path)\n"
    "def invalid_number(token):\n"
    "    raise ValueError('invalid JSON number: ' + token)\n"
    "args = json.loads(arguments, parse_constant=invalid_number)\n"
    "if not isinstance(args, list):\n"
    "    raise TypeError('Python arguments must be a JSON array')\n"
    "target = importlib.import_module(module)\n"
    "for name in function.split('.'):\n"
    "    target = getattr(target, name)\n"
    "value = target(*args)\n"
    "if hasattr(value, '__await__'):\n"
    "    import asyncio\n"
    "    try:\n"
    "        asyncio.get_running_loop()\n"
    "    except RuntimeError:\n"
    "        async def complete(): return await value\n"
    "        value = asyncio.run(complete())\n"
    "    else:\n"
    "        if asyncio.iscoroutine(value): value.close()\n"
    "        raise RuntimeError('cannot wait for Python while an asyncio loop runs on this thread')\n"
    "result = json.dumps(value, allow_nan=False, separators=(',', ':'))\n";

static char *python_exception(void) {
    PyObject *type = NULL, *value = NULL, *trace = NULL;
    PyErr_Fetch(&type, &value, &trace);
    PyErr_NormalizeException(&type, &value, &trace);
    const char *name = type && PyExceptionClass_Check(type) ? PyExceptionClass_Name(type) : "Python error";
    PyObject *message = value ? PyObject_Str(value) : NULL;
    PyObject *full = message ? PyUnicode_FromFormat("%s: %U", name, message) : NULL;
    PyObject *bytes = full ? PyUnicode_AsEncodedString(full, "utf-8", "backslashreplace") : NULL;
    char *out = bytes ? reply('!', PyBytes_AS_STRING(bytes), (size_t)PyBytes_GET_SIZE(bytes)) : reply('!', name, strlen(name));
    Py_XDECREF(bytes);
    Py_XDECREF(full);
    Py_XDECREF(message);
    Py_XDECREF(trace);
    Py_XDECREF(value);
    Py_XDECREF(type);
    PyErr_Clear();
    return out;
}

void *krait_py_package_call(const char *module, int64_t mod_len, const char *function, int64_t fn_len,
                            const char *args, int64_t args_len) {
    char *out = NULL;
    if (!start_python(&out)) return out;
    PyGILState_STATE gil = PyGILState_Ensure();
    fflush(stdout);
    PyObject *vars = Py_BuildValue("{s:s#,s:s#,s:s#,s:s,s:s}", "module", module, (Py_ssize_t)mod_len,
                                   "function", function, (Py_ssize_t)fn_len, "arguments", args, (Py_ssize_t)args_len,
                                   "purelib", KRAIT_PY_PURELIB, "platlib", KRAIT_PY_PLATLIB);
    PyObject *done = vars ? PyRun_String(call_package, Py_file_input, vars, vars) : NULL;
    Py_ssize_t size = 0;
    PyObject *result = done ? PyDict_GetItemString(vars, "result") : NULL;
    const char *json = result ? PyUnicode_AsUTF8AndSize(result, &size) : NULL;
    out = json ? reply('=', json, (size_t)size) : python_exception();
    Py_XDECREF(done);
    /* 'invalid_number' holds a reference to its globals. */
    if (vars) PyDict_Clear(vars);
    Py_XDECREF(vars);
    PyGILState_Release(gil);
    return out;
}

void krait_py_package_free(void *text) { free(text); }
