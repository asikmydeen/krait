#!/usr/bin/env python3
"""Run-time errors at every place where a program can have one, and what they leave behind.

An error that `std::task::attempt` catches leaves the functions between them. What their
variables own has to be given back on the way: memory, files, connections, objects of other
languages. This builds programs so that the check, call or wait number k fails although nothing
is wrong, runs `main` in an `attempt` for many k, and compares what is in use with what was
before. AddressSanitizer looks for what is given back twice, or used after that; it cannot go
into Node.js, so programs with JavaScript are without it.

usage: python3 tests/fault_test.py SAANRU [--few] [--runs N] [--seed S] [--seconds T] [FILE.snru...]

Without files it takes the programs of tests/pass, and those of tests/native with tasks, handles
of C and the languages that this machine has. `--few` is one program for each of these, and
`--runs` takes random programs of `state_fuzz.py` instead. T is for each program.
"""

import argparse
import glob
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
sys.path.insert(0, os.path.join(ROOT, "tests"))

ALL = ["pass/*", "native/task_*", "native/extern_*", "native/python_*", "native/javascript_*", "native/rust_*"]
FEW = ["pass/task_errors", "pass/map", "pass/vec_callback_fails", "native/task_requests", "native/extern_caught", "native/python_errors", "native/javascript_errors", "native/rust_caught"]

# A program has what this test is about if anything in it calls `attempt`.
CATCHES = """
mod std;
fn saanru_fault_catches() -> bool { std::task::attempt(|| -> i64 { 1 }).is_ok() }
"""

# Comes before the first check.
HEAD = r"""
#include <fcntl.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#if SAANRU_FAULT_SANE
size_t __sanitizer_get_current_allocated_bytes(void);
#endif
#ifdef __APPLE__
#include <malloc/malloc.h>
#define saanru_fault_size malloc_size
#else
#include <malloc.h>
#define saanru_fault_size malloc_usable_size
#endif
static bool saanru_fault_caught(void); /* if an error came up now */
static void saanru_fault_hits(void);
__attribute__((noreturn)) static void saanru_fail(const char* kind, const char* fn, const char* msg, int line);
/* 1 counts the places, 2 lets number `saanru_fault_at` fail. */
static int saanru_fault_mode, saanru_fault_hit;
static long saanru_fault_tasks; /* that have not ended */
static int64_t saanru_fault_early; /* how far the clock is ahead, in ns */
/* The bytes that the C of the program has, and its references to objects of JavaScript. */
static long saanru_fault_own, saanru_fault_refs;
static void* saanru_fault_got(void* p) { if (p) __atomic_add_fetch(&saanru_fault_own, (long)saanru_fault_size(p), __ATOMIC_RELAXED); return p; }
static void* saanru_fault_gave(void* p) { if (p) __atomic_sub_fetch(&saanru_fault_own, (long)saanru_fault_size(p), __ATOMIC_RELAXED); return p; }
#define malloc(n) saanru_fault_got(malloc(n))
#define calloc(k, n) saanru_fault_got(calloc(k, n))
#define realloc(p, n) saanru_fault_got(realloc(saanru_fault_gave(p), n))
#define strdup(s) ((char*)saanru_fault_got(strdup(s)))
#define free(p) free(saanru_fault_gave(p))
/* The threads that nobody has joined. An error can leave the function that would, and the C library
   keeps something of them until then. */
enum { SAANRU_FAULT_THREADS = 256 };
static pthread_t saanru_fault_threads[SAANRU_FAULT_THREADS];
static int saanru_fault_running;
static pthread_mutex_t saanru_fault_lock = PTHREAD_MUTEX_INITIALIZER;
static int saanru_fault_started(int error, const pthread_t* t) {
    pthread_mutex_lock(&saanru_fault_lock);
    if (!error && saanru_fault_running < SAANRU_FAULT_THREADS) saanru_fault_threads[saanru_fault_running++] = *t;
    pthread_mutex_unlock(&saanru_fault_lock);
    return error;
}
static int saanru_fault_join(pthread_t t, void** result) {
    pthread_mutex_lock(&saanru_fault_lock);
    for (int i = 0; i < saanru_fault_running; i++) {
        if (pthread_equal(saanru_fault_threads[i], t)) saanru_fault_threads[i--] = saanru_fault_threads[--saanru_fault_running];
    }
    pthread_mutex_unlock(&saanru_fault_lock);
    return pthread_join(t, result);
}
#define pthread_create(t, with, run, arg) saanru_fault_started(pthread_create(t, with, run, arg), t)
#define pthread_join(t, result) saanru_fault_join(t, result)
static long saanru_fault_count, saanru_fault_at;
/* A place in the machine code, and when it was reached. */
typedef struct { void* place; long first, second, last; } saanru_fault_site;
enum { SAANRU_FAULT_SITES = 1 << 16 };
static saanru_fault_site saanru_fault_sites[SAANRU_FAULT_SITES];
__attribute__((noinline)) static int saanru_fault_here(void) {
    if (!saanru_fault_mode || !saanru_fault_caught()) return 0;
    long n = ++saanru_fault_count;
    if (saanru_fault_mode == 2) {
        if (n != saanru_fault_at) return 0;
        saanru_fault_hit = 1;
        saanru_fault_mode = 0;
        saanru_fault_hits();
        return 1;
    }
    void* place = __builtin_return_address(0);
    size_t i = (uintptr_t)place / 4 * 0x9E3779B1u % SAANRU_FAULT_SITES;
    while (saanru_fault_sites[i].place && saanru_fault_sites[i].place != place) i = (i + 1) % SAANRU_FAULT_SITES;
    saanru_fault_site* s = &saanru_fault_sites[i];
    s->place = place;
    if (!s->first) s->first = n; else if (!s->second) s->second = n;
    s->last = n;
    return 0;
}
static void saanru_fault_call(const char* fn) { if (saanru_fault_here()) saanru_fail("fault", fn, "made by the test", 0); }
"""

# After what the runtime declares of Node-API.
REFERENCES = r"""
#define napi_create_reference(env, o, n, to) (napi_create_reference(env, o, n, to) == 0 ? (saanru_fault_refs++, 0) : 1)
#define napi_delete_reference(env, r) (saanru_fault_refs--, napi_delete_reference(env, r))
"""

# Runs the program again and again.
MAIN = r"""
#if SAANRU_FAULT_JS
#define SAANRU_FAULT_PROMISED (js.waits != NULL)
#else
#define SAANRU_FAULT_PROMISED false
#endif
static bool saanru_fault_caught(void) {
    saanru_task* t = saanru_here ? saanru_here->now : NULL;
    return t && t->guarded && (t->stack || t->rescue);
}
/* Node knows since before the error when to come again. Now that is at once, for time to pass faster. */
static void saanru_fault_hits(void) {
#if SAANRU_FAULT_JS
    uv_timer_start(js.timer, saanru_js_tick, 0, 0);
    js.armed = 1;
#endif
}
/* Python and JavaScript have memory of their own, which does not count. */
static long saanru_fault_used(void) {
#if SAANRU_FAULT_SANE && !SAANRU_FAULT_PY
    return (long)__sanitizer_get_current_allocated_bytes();
#else
    return saanru_fault_own;
#endif
}
#if SAANRU_FAULT_PY
static void* saanru_fault_named(const char* path) {
    void *f = py.PyObject_GetAttrString(py.help, "module"), *a[] = { py.PyUnicode_InternFromString(path) }, *it = py.PyObject_Vectorcall(f, a, 1, NULL);
    py.Py_DecRef(f); py.Py_DecRef(a[0]);
    if (!it) py.PyErr_Clear();
    return it;
}
static long long saanru_fault_python(void* f) {
    int over;
    void* n = f ? py.PyObject_Vectorcall(f, NULL, 0, NULL) : NULL;
    long long value = n ? py.PyLong_AsLongLongAndOverflow(n, &over) : 0;
    if (n) py.Py_DecRef(n);
    if (py.PyErr_Occurred()) py.PyErr_Clear();
    return value;
}
static void saanru_fault_blocks(void* to) {
    /* CPython keeps the names that were looked up last, and how many of them depends on where they lie in memory. So these are found once, and between the last two nothing is looked up. */
    static void *collect, *clear, *blocks;
    saanru_py_enter();
    if (!blocks) {
        collect = saanru_fault_named("gc.collect");
        clear = saanru_fault_named("sys._clear_internal_caches");
        if (!clear) clear = saanru_fault_named("sys._clear_type_cache");
        blocks = saanru_fault_named("sys.getallocatedblocks");
    }
    saanru_fault_python(collect);
    saanru_fault_python(clear);
    *(long*)to = (long)saanru_fault_python(blocks);
    saanru_py_leave();
}
#endif
/* What is in use: bytes, files, and objects of another language. */
static void saanru_fault_things(long now[3]) {
    long objects = 0;
#if SAANRU_FAULT_FILES
    /* Those that `file_read` keeps for the next piece are no more than after another run. */
    for (int i = 0; i < SAANRU_OPEN_FILES; i++) {
        if (saanru_open_files[i]) saanru_file_end(saanru_open_files[i]);
        saanru_open_files[i] = NULL;
    }
#endif
#if SAANRU_FAULT_JS
    /* Node.js gives up what nothing refers to in one of the next turns. A program need not have
       expected that a function of Saanru fails. */
    static saanru_js_site gc = {
        "(v8, vm) => { process.on('unhandledRejection', () => {}); process.on('uncaughtException', () => {}); v8.setFlagsFromString('--expose_gc'); return vm.runInNewContext('gc'); }",
        "[\"node:v8\",\"node:vm\"]", "gc", 0, NULL };
    for (int i = 0; i < 3; i++) { saanru_js_run(&gc, NULL, 0, NULL, saanru_js_to_nothing, NULL); saanru_task_sleep(2); }
    objects = saanru_fault_refs;
#elif SAANRU_FAULT_PY
    SAANRU_ON_THREAD(saanru_fault_blocks, &objects);
#endif
    now[0] = saanru_fault_used();
    now[1] = 0;
    for (int fd = 0; fd < 256; fd++) now[1] += fcntl(fd, F_GETFD) != -1;
    now[2] = objects;
}
/* Who would have answered may be gone. Then the clock goes on, or nothing ever comes. */
static void saanru_fault_ask(saanru_loop* l, int64_t wait) {
    enum { SOON = 20000000 };
    if (!saanru_fault_hit || (wait >= 0 && wait <= SOON)) { saanru_poll_ask(l, wait); return; }
    saanru_poll_ask(l, SOON);
    if (l->ready.first || l->calling) return;
    /* Whether something can still come to a port, the loop asks itself. */
    if (wait >= 0) saanru_fault_early += wait; else if (!l->ears) saanru_task_all_wait(l);
}
static saanru_unit saanru_fault_run(void* env) { (void)env; saanru_main(); return 0; }
static char saanru_fault_why[400];
static long saanru_fault_usual[3]; /* what the program leaves without an error, as in a list of a module */
/* Runs the program, and says what it left. That tells nothing when there are other tasks than
   before: one that nobody can wake keeps what it has, and one that sleeps may end in a later run. */
static bool saanru_fault_try(long at, long left[3]) {
    long before[3], tasks = saanru_fault_tasks;
    saanru_fault_things(before);
    saanru_fault_count = 0;
    saanru_fault_at = at;
    saanru_fault_hit = 0;
    saanru_fault_mode = at ? 2 : 1;
    /* As `saanru_task_attempt` does it, with the stack that `main` needs. */
    saanru_task* t = saanru_task_new_on((size_t)256 << 20, saanru_fault_run, NULL, NULL, true, true);
    saanru_task_join(t, -1);
    saanru_fault_mode = 0;
    snprintf(saanru_fault_why, sizeof saanru_fault_why, "%s in `%s`: %s", t->error ? t->kind : "nothing", t->error && t->fn ? t->fn : "", t->error ? t->error : "no error");
    saanru_task_free(t);
    /* Tasks that nobody waits for go on. */
    saanru_loop* l = saanru_here;
    for (int i = 0; i < 100 && (l->ready.first || l->timer_count || l->watching || l->calling || l->ears || SAANRU_FAULT_PROMISED); i++) saanru_task_sleep(2);
    while (saanru_fault_running) saanru_fault_join(saanru_fault_threads[0], NULL);
    fflush(stdout);
    saanru_fault_things(left);
    for (int i = 0; i < 3; i++) left[i] -= before[i];
    bool clean = left[1] == 0 && left[0] <= saanru_fault_usual[0] && left[2] <= saanru_fault_usual[2];
    return clean || saanru_fault_tasks != tasks;
}
static int saanru_fault_main(int argc, char** argv) {
    if (argc < 3) return 3;
    /* Not the arguments of this test. */
    saanru_argc = 1;
    saanru_argv = argv;
    double seconds = atof(argv[1]);
    srand((unsigned)atoi(argv[2]));
    FILE* log = fdopen(dup(2), "w");
    if (!freopen("/dev/null", "w", stdout) || !freopen("/dev/null", "r", stdin)) return 3;
    long left[3];
    int failed = 0;
    /* The first run has the C library make what it keeps. */
    saanru_fault_try(0, left);
#if SAANRU_FAULT_JS || SAANRU_FAULT_PY
    long most[3] = { 0, 0, 0 };
    for (int i = 0; i < 8; i++) {
        saanru_fault_try(saanru_fault_count + 1, left);
        for (int k = 0; k < 3; k++) if (left[k] > most[k]) most[k] = left[k];
    }
    memcpy(saanru_fault_usual, most, sizeof most);
#endif
    long all = saanru_fault_count, *points = (long*)malloc(3 * SAANRU_FAULT_SITES * sizeof(long)), count = 0;
    for (int i = 0; i < SAANRU_FAULT_SITES; i++) {
        saanru_fault_site s = saanru_fault_sites[i];
        if (!s.place) continue;
        points[count++] = s.first;
        if (s.second) points[count++] = s.second;
        if (s.last != s.first && s.last != s.second) points[count++] = s.last;
    }
    for (long i = count - 1; i > 0; i--) { long j = rand() % (i + 1), p = points[i]; points[i] = points[j]; points[j] = p; }
    struct timespec from, now;
    clock_gettime(CLOCK_MONOTONIC, &from);
    long tried = 0;
    for (long i = -1; i < count; i++) {
        long at = i < 0 ? all + 1 : points[i];
        /* What is left once may be something that a library keeps, and Python keeps the most. */
        bool clean = saanru_fault_try(at, left);
        bool hit = saanru_fault_hit;
        /* On CPython 3.12 a deep callback error can take over 16 repetitions to reach a
           steady allocation count. Keep the same allowance as a successful run. */
        int object_retries = SAANRU_FAULT_PY ? 32 : 12;
        for (int again = 0; !clean && again < (left[0] || left[1] ? 3 : object_retries); again++) clean = saanru_fault_try(at, left);
        /* What waits for the clock does not get to all of them each time. */
        if (hit) tried++;
        if (!clean) {
            fprintf(log, "%s number %ld of %ld leaves %ld bytes, %ld files and %ld objects: %s\n", i < 0 ? "no error, as if" : "error", at, all, left[0], left[1], left[2], saanru_fault_why);
            if (++failed == 5) break;
        }
        clock_gettime(CLOCK_MONOTONIC, &now);
        if ((double)(now.tv_sec - from.tv_sec) + 1e-9 * (double)(now.tv_nsec - from.tv_nsec) > seconds) break;
    }
    fprintf(log, "tried %ld of %ld places, %ld checks\n", tried, count, all);
    fflush(log);
    _exit(failed ? 1 : 0);
}
#if !SAANRU_FAULT_JS
int main(int argc, char** argv) { saanru_stack_guard(0); return saanru_fault_main(argc, argv); }
#endif
"""


def once(text, old, new):
    if text.count(old) != 1:
        raise SystemExit(f"fault_test.py: the generated C has {text.count(old)} times, not once: {old}")
    return text.replace(old, new)


def with_faults(c):
    """The C of a program, with a question at each place where it can stop."""
    python, javascript = "static void saanru_py_run(" in c, "static void saanru_js_run(" in c
    c = once(c, "#define SAANRU_TEXT_OF(x) #x\n", HEAD + "#define SAANRU_TEXT_OF(x) #x\n")
    files = "static saanru_open_file* saanru_open_files[" in c
    c = f"#define SAANRU_FAULT_FILES {files:d}\n" + c
    c = f"#define SAANRU_FAULT_PY {python:d}\n#define SAANRU_FAULT_JS {javascript:d}\n#define SAANRU_FAULT_SANE {not javascript:d}\n" + c
    # A field with that name is not the function.
    c = re.sub(r"(\w+(?:->\w+)*->free)\(", r"(\1)(", c)
    c = once(c, "saanru_in(int64_t i, int64_t n) { return ", "saanru_in(int64_t i, int64_t n) { return !saanru_fault_here() && ")
    c = re.sub(r"if \(__builtin_(add|sub|mul)_overflow\(", r"if (saanru_fault_here() | __builtin_\1_overflow(", c)
    c = once(c, "if (v < lo || v > hi) saanru_misfit", "if (saanru_fault_here() || v < lo || v > hi) saanru_misfit")
    c = c.replace("if (b == 0) saanru_fail(", "if (saanru_fault_here() || b == 0) saanru_fail(")
    c = once(c, "if (__builtin_expect(a < 0 || b > s.len", "if (__builtin_expect(saanru_fault_here() || a < 0 || b > s.len")
    c = once(c, "if (n < 0) saanru_outside(\"negative buffer", "if (saanru_fault_here() || n < 0) saanru_outside(\"negative buffer")
    # What makes the text of an `assert` may count on it to be wrong, so only where that is there.
    c = c.replace(") || (saanru_assert_fail(", ") && !saanru_fault_here() || (saanru_assert_fail(")
    c = once(c, "static void saanru_task_mind(saanru_loop* l) {\n",
             "static void saanru_task_mind(saanru_loop* l) {\n    if (!l->now->ending && saanru_fault_here()) saanru_task_stop(l, \"fault\", \"a wait\", \"made by the test\", 0);\n")
    c = once(c, "    t->owners = 2;\n", "    t->owners = 2;\n    __atomic_add_fetch(&saanru_fault_tasks, 1, __ATOMIC_RELAXED);\n")
    c = once(c, "    t->done = true;\n", "    t->done = true;\n    __atomic_sub_fetch(&saanru_fault_tasks, 1, __ATOMIC_RELAXED);\n")
    # After an error time passes faster.
    c = once(c, "static void saanru_poll(saanru_loop* l, bool block) {", "static void saanru_fault_ask(saanru_loop* l, int64_t wait);\nstatic void saanru_poll(saanru_loop* l, bool block) {")
    c = once(c, "saanru_poll_ask(l, wait);", "saanru_fault_ask(l, wait);")
    c = once(c, "    } else if (wait > 0) {\n", "    } else if (saanru_fault_hit && wait > 0) {\n        saanru_fault_early += wait;\n    } else if (wait > 0) {\n")
    c = once(c, "if ((me->doomed && !me->ending) || (me->reading && me->input_cancelled))",
             "if (((me->doomed || me->stuck) && !me->ending) || (me->reading && me->input_cancelled))")
    c = once(c, "static void saanru_task_nap(int64_t ms) {\n", "static void saanru_task_nap(int64_t ms) {\n    if (saanru_fault_hit && ms > 5) { saanru_fault_early += (ms < 1000000000 ? ms - 5 : 1000000000) * 1000000; ms = 5; }\n")
    c = once(c, "return (int64_t)ts.tv_sec * 1000000000 + (int64_t)ts.tv_nsec;", "return (int64_t)ts.tv_sec * 1000000000 + (int64_t)ts.tv_nsec + saanru_fault_early;")
    c = once(c, "return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000);", "return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000) + saanru_fault_early / 1000000;")
    # A call of any function may fail, once the function has what it was given.
    c, functions = re.subn(
        r"^((?:__attribute__\(\(noinline\)\) )?static (?:inline )?[^;(\n]*?\b(saanru_f_\w+|saanru_clo_\w+)\([^;\n]*\) \{\n(?: +[^\n]* = given_\w+;\n)*)",
        r'\1    saanru_fault_call("\2");\n', c, flags=re.M)
    if not functions:
        raise SystemExit("fault_test.py: there are no functions in the generated C")
    if javascript:
        state = "static struct {\n    void* env;\n    pthread_t home;"
        c = once(c, state, REFERENCES + state)
        wait = "        int64_t wait = next == 1 ? 0 : next - saanru_task_now();\n"
        c = once(c, wait, wait + "        if (saanru_fault_hit && wait > 20000000) { saanru_fault_early += wait; wait = 20000000; }\n")
        c = once(c, "static int saanru_main(void);\n", "static int saanru_main(void);\nstatic int saanru_fault_main(int argc, char** argv);\n")
        c = once(c, "    int code = saanru_main();\n", "    int code = saanru_fault_main(saanru_argc, saanru_argv);\n")
        # The rest is what starts it.
        end = c.rindex("#endif")
        return c[:end] + MAIN + c[end:]
    return once(c, "\nint main(int argc, char** argv) {", "\nint saanru_other_main(int argc, char** argv) {") + MAIN


def compile_with_faults(args):
    """`saanru build` calls this as its C compiler."""
    cc = os.environ["SAANRU_FAULT_CC"]
    if not any(a.startswith("-DSAANRU_LAUNCHER") for a in args):
        path = args[args.index("-o") + 2]
        with open(path) as f:
            c = with_faults(f.read())
        with open(path, "w") as f:
            f.write(c)
        args = args + ["-w", "-g", "-O1", "-fno-omit-frame-pointer", "-DSAANRU_CHECK_MEMORY", "-DSAANRU_TASK_STACK=((size_t)8<<20)"]
        if "#define SAANRU_FAULT_SANE 1\n" in c:
            # The runtime copies no bytes from nowhere, which is no mistake that errors make.
            args += ["-fsanitize=address,undefined", "-fno-sanitize-recover=undefined", "-fno-sanitize=nonnull-attribute"]
    os.execvp(cc, [cc, *args])


def try_program(saanru, name, source, flags, seconds, seed, keep):
    """None if nothing was left, or what was."""
    with tempfile.TemporaryDirectory() as tmp:
        kr, c, out, cc = (os.path.join(tmp, "program" + end) for end in (".snru", ".c", "", ".cc"))
        with open(kr, "w") as f:
            f.write(source + CATCHES)
        with open(cc, "w") as f:
            f.write(f'#!/bin/sh\nexec "{sys.executable}" -B "{os.path.abspath(__file__)}" --compile "$@"\n')
        os.chmod(cc, 0o755)
        built = subprocess.run([saanru, "build", kr, "--emit-c", c, "-o", out, *flags], capture_output=True, text=True, cwd=ROOT,
                               env={**os.environ, "CC": cc, "SAANRU_FAULT_CC": os.environ.get("CC", "cc")})
        if not os.path.exists(c):
            return name, "skip", built.stderr[:300]
        if keep:
            shutil.copy(c, os.path.join(keep, name + ".c"))
        if built.returncode:
            return name, "FAIL", "does not compile: " + built.stderr[:2000]
        try:
            ran = subprocess.run([out, str(seconds), str(seed)], capture_output=True, text=True, errors="replace", cwd=tmp, timeout=600 + 10 * seconds,
                                 env={**os.environ, "ASAN_OPTIONS": "detect_leaks=0:allocator_may_return_null=1", "UBSAN_OPTIONS": "print_stacktrace=1"})
        except subprocess.TimeoutExpired:
            return name, "FAIL", "does not end"
        tried = re.search(r"tried (\d+) of", ran.stderr)
        if ran.returncode or not tried:
            return name, "FAIL", f"status {ran.returncode}\n" + ran.stderr[-3000:]
        return name, "ok", int(tried.group(1))


def programs_of(names):
    """Those that this machine can run. A task of `task_long_wait` sleeps for ever, and keeps what it has."""
    here = {"python": shutil.which("python3"), "rust": shutil.which("rustc"), "javascript": shutil.which(os.environ.get("SAANRU_NODE", "node"))}
    files = [f for n in names for f in sorted(glob.glob(os.path.join(ROOT, "tests", n + ".snru")))]
    return [f for f in files if all(here[x] for x in here if x in os.path.basename(f)) and "task_long_wait" not in f]


def main():
    if sys.argv[1:2] == ["--compile"]:
        compile_with_faults(sys.argv[2:])
    p = argparse.ArgumentParser()
    p.add_argument("saanru")
    p.add_argument("files", nargs="*")
    p.add_argument("--few", action="store_true")
    p.add_argument("--runs", type=int, default=0)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--seconds", type=float, default=5)
    p.add_argument("--jobs", type=int, default=os.cpu_count() or 2)
    p.add_argument("--keep", help="a folder for the C of the programs")
    args = p.parse_args()
    saanru = os.path.abspath(args.saanru)
    with tempfile.TemporaryDirectory() as tmp:
        test = [os.environ.get("CC", "cc"), "-fsanitize=address,undefined", "-x", "c", "-", "-o", os.path.join(tmp, "test")]
        if subprocess.run(test, input="int main(void) { return 0; }", capture_output=True, text=True).returncode:
            print("skip: the C compiler has no -fsanitize=address,undefined")
            return
    programs = []
    if args.runs:
        import state_fuzz
        for i in range(args.runs):
            programs.append((f"random_{args.seed + i}", state_fuzz.Gen(random.Random(args.seed + i)).program(), []))
    for path in args.files or ([] if args.runs else programs_of(FEW if args.few else ALL)):
        with open(path) as f:
            source = f.read()
        flags = " ".join(re.findall(r"^// cc-flags: *(.*)$", source, re.M))
        programs.append((os.path.basename(path)[:-3], source, ["--cc-flags", flags] if flags else []))
    if args.keep:
        os.makedirs(args.keep, exist_ok=True)
    with ThreadPoolExecutor(args.jobs) as pool:
        results = list(pool.map(lambda x: try_program(saanru, *x, args.seconds, args.seed, args.keep), programs))
    bad = [r for r in results if r[1] == "FAIL"]
    skipped = [r for r in results if r[1] == "skip"]
    good = [r for r in results if r[1] == "ok"]
    for name, _, why in bad:
        print(f"FAIL {name}: {why}")
    for name, _, why in skipped:
        print(f"left out {name}: {why.strip().splitlines()[0] if why.strip() else ''}")
    print(f"{len(good)} of {len(programs)} programs leave nothing after {sum(r[2] for r in good)} errors, {len(bad)} do, {len(skipped)} left out")
    sys.exit(1 if bad or not good else 0)


if __name__ == "__main__":
    main()
