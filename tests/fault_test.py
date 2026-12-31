#!/usr/bin/env python3
"""Run-time errors at every place where a program can have one, and what they leave behind.

An error that `std::task::attempt` catches leaves the functions between them. What their
variables own has to be given back on the way: memory, files, connections, objects of other
languages. This builds programs so that the check, call or wait number k fails although nothing
is wrong, runs `main` in an `attempt` for many k, and compares what is in use with what was
before. AddressSanitizer looks for what is given back twice, or used after that; it cannot go
into Node.js, so programs with JavaScript are without it.

usage: python3 tests/fault_test.py KRAIT [--few] [--runs N] [--seed S] [--seconds T] [FILE.kr...]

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
fn krait_fault_catches() -> bool { std::task::attempt(|| -> i64 { 1 }).is_ok() }
"""

# Comes before the first check.
HEAD = r"""
#include <fcntl.h>
#include <pthread.h>
#include <stdlib.h>
#include <string.h>
#if KRAIT_FAULT_SANE
size_t __sanitizer_get_current_allocated_bytes(void);
#endif
#ifdef __APPLE__
#include <malloc/malloc.h>
#define krait_fault_size malloc_size
#else
#include <malloc.h>
#define krait_fault_size malloc_usable_size
#endif
static bool krait_fault_caught(void); /* if an error came up now */
static void krait_fault_hits(void);
__attribute__((noreturn)) static void krait_fail(const char* kind, const char* fn, const char* msg, int line);
/* 1 counts the places, 2 lets number `krait_fault_at` fail. */
static int krait_fault_mode, krait_fault_hit;
static long krait_fault_tasks; /* that have not ended */
static int64_t krait_fault_early; /* how far the clock is ahead, in ns */
/* The bytes that the C of the program has, and its references to objects of JavaScript. */
static long krait_fault_own, krait_fault_refs;
static void* krait_fault_got(void* p) { if (p) __atomic_add_fetch(&krait_fault_own, (long)krait_fault_size(p), __ATOMIC_RELAXED); return p; }
static void* krait_fault_gave(void* p) { if (p) __atomic_sub_fetch(&krait_fault_own, (long)krait_fault_size(p), __ATOMIC_RELAXED); return p; }
#define malloc(n) krait_fault_got(malloc(n))
#define calloc(k, n) krait_fault_got(calloc(k, n))
#define realloc(p, n) krait_fault_got(realloc(krait_fault_gave(p), n))
#define strdup(s) ((char*)krait_fault_got(strdup(s)))
#define free(p) free(krait_fault_gave(p))
/* The threads that nobody has joined. An error can leave the function that would, and the C library
   keeps something of them until then. */
enum { KRAIT_FAULT_THREADS = 256 };
static pthread_t krait_fault_threads[KRAIT_FAULT_THREADS];
static int krait_fault_running;
static pthread_mutex_t krait_fault_lock = PTHREAD_MUTEX_INITIALIZER;
static int krait_fault_started(int error, const pthread_t* t) {
    pthread_mutex_lock(&krait_fault_lock);
    if (!error && krait_fault_running < KRAIT_FAULT_THREADS) krait_fault_threads[krait_fault_running++] = *t;
    pthread_mutex_unlock(&krait_fault_lock);
    return error;
}
static int krait_fault_join(pthread_t t, void** result) {
    pthread_mutex_lock(&krait_fault_lock);
    for (int i = 0; i < krait_fault_running; i++) {
        if (pthread_equal(krait_fault_threads[i], t)) krait_fault_threads[i--] = krait_fault_threads[--krait_fault_running];
    }
    pthread_mutex_unlock(&krait_fault_lock);
    return pthread_join(t, result);
}
#define pthread_create(t, with, run, arg) krait_fault_started(pthread_create(t, with, run, arg), t)
#define pthread_join(t, result) krait_fault_join(t, result)
static long krait_fault_count, krait_fault_at;
/* A place in the machine code, and when it was reached. */
typedef struct { void* place; long first, second, last; } krait_fault_site;
enum { KRAIT_FAULT_SITES = 1 << 16 };
static krait_fault_site krait_fault_sites[KRAIT_FAULT_SITES];
__attribute__((noinline)) static int krait_fault_here(void) {
    if (!krait_fault_mode || !krait_fault_caught()) return 0;
    long n = ++krait_fault_count;
    if (krait_fault_mode == 2) {
        if (n != krait_fault_at) return 0;
        krait_fault_hit = 1;
        krait_fault_mode = 0;
        krait_fault_hits();
        return 1;
    }
    void* place = __builtin_return_address(0);
    size_t i = (uintptr_t)place / 4 * 0x9E3779B1u % KRAIT_FAULT_SITES;
    while (krait_fault_sites[i].place && krait_fault_sites[i].place != place) i = (i + 1) % KRAIT_FAULT_SITES;
    krait_fault_site* s = &krait_fault_sites[i];
    s->place = place;
    if (!s->first) s->first = n; else if (!s->second) s->second = n;
    s->last = n;
    return 0;
}
static void krait_fault_call(const char* fn) { if (krait_fault_here()) krait_fail("fault", fn, "made by the test", 0); }
"""

# After what the runtime declares of Node-API.
REFERENCES = r"""
#define napi_create_reference(env, o, n, to) (napi_create_reference(env, o, n, to) == 0 ? (krait_fault_refs++, 0) : 1)
#define napi_delete_reference(env, r) (krait_fault_refs--, napi_delete_reference(env, r))
"""

# Runs the program again and again.
MAIN = r"""
#if KRAIT_FAULT_JS
#define KRAIT_FAULT_PROMISED (js.waits != NULL)
#else
#define KRAIT_FAULT_PROMISED false
#endif
static bool krait_fault_caught(void) {
    krait_task* t = krait_here ? krait_here->now : NULL;
    return t && t->guarded && (t->stack || t->rescue);
}
/* Node knows since before the error when to come again. Now that is at once, for time to pass faster. */
static void krait_fault_hits(void) {
#if KRAIT_FAULT_JS
    uv_timer_start(js.timer, krait_js_tick, 0, 0);
    js.armed = 1;
#endif
}
/* Python and JavaScript have memory of their own, which does not count. */
static long krait_fault_used(void) {
#if KRAIT_FAULT_SANE && !KRAIT_FAULT_PY
    return (long)__sanitizer_get_current_allocated_bytes();
#else
    return krait_fault_own;
#endif
}
#if KRAIT_FAULT_PY
static long long krait_fault_python(const char* path) {
    int over;
    void *f = py.PyObject_GetAttrString(py.help, "module"), *a[] = { py.PyUnicode_InternFromString(path) };
    void *it = py.PyObject_Vectorcall(f, a, 1, NULL), *n = py.PyObject_Vectorcall(it, NULL, 0, NULL);
    long long value = py.PyLong_AsLongLongAndOverflow(n, &over);
    py.Py_DecRef(f); py.Py_DecRef(a[0]); py.Py_DecRef(it); py.Py_DecRef(n);
    return value;
}
static void krait_fault_blocks(void* to) {
    krait_py_enter();
    krait_fault_python("gc.collect");
    *(long*)to = (long)krait_fault_python("sys.getallocatedblocks");
    krait_py_leave();
}
#endif
/* What is in use: bytes, files, and objects of another language. */
static void krait_fault_things(long now[3]) {
    long objects = 0;
#if KRAIT_FAULT_FILES
    /* Those that `file_read` keeps for the next piece are no more than after another run. */
    for (int i = 0; i < KRAIT_OPEN_FILES; i++) {
        if (krait_open_files[i]) krait_file_end(krait_open_files[i]);
        krait_open_files[i] = NULL;
    }
#endif
#if KRAIT_FAULT_JS
    /* Node.js gives up what nothing refers to in one of the next turns. A program need not have
       expected that a function of Krait fails. */
    static krait_js_site gc = {
        "(v8, vm) => { process.on('unhandledRejection', () => {}); process.on('uncaughtException', () => {}); v8.setFlagsFromString('--expose_gc'); return vm.runInNewContext('gc'); }",
        "[\"node:v8\",\"node:vm\"]", "gc", 0, NULL };
    for (int i = 0; i < 3; i++) { krait_js_run(&gc, NULL, 0, NULL, krait_js_to_nothing, NULL); krait_task_sleep(2); }
    objects = krait_fault_refs;
#elif KRAIT_FAULT_PY
    KRAIT_ON_THREAD(krait_fault_blocks, &objects);
#endif
    now[0] = krait_fault_used();
    now[1] = 0;
    for (int fd = 0; fd < 256; fd++) now[1] += fcntl(fd, F_GETFD) != -1;
    now[2] = objects;
}
/* Who would have answered may be gone. Then the clock goes on, or nothing ever comes. */
static void krait_fault_ask(krait_loop* l, int64_t wait) {
    enum { SOON = 20000000 };
    if (!krait_fault_hit || (wait >= 0 && wait <= SOON)) { krait_poll_ask(l, wait); return; }
    krait_poll_ask(l, SOON);
    if (l->ready.first || l->calling) return;
    /* Whether something can still come to a port, the loop asks itself. */
    if (wait >= 0) krait_fault_early += wait; else if (!l->ears) krait_task_all_wait(l);
}
static krait_unit krait_fault_run(void* env) { (void)env; krait_main(); return 0; }
static char krait_fault_why[400];
static long krait_fault_usual[3]; /* what the program leaves without an error, as in a list of a module */
/* Runs the program, and says what it left. That tells nothing when there are other tasks than
   before: one that nobody can wake keeps what it has, and one that sleeps may end in a later run. */
static bool krait_fault_try(long at, long left[3]) {
    long before[3], tasks = krait_fault_tasks;
    krait_fault_things(before);
    krait_fault_count = 0;
    krait_fault_at = at;
    krait_fault_hit = 0;
    krait_fault_mode = at ? 2 : 1;
    /* As `krait_task_attempt` does it, with the stack that `main` needs. */
    krait_task* t = krait_task_new_on((size_t)256 << 20, krait_fault_run, NULL, NULL, true, true);
    krait_task_join(t, -1);
    krait_fault_mode = 0;
    snprintf(krait_fault_why, sizeof krait_fault_why, "%s in `%s`: %s", t->error ? t->kind : "nothing", t->error && t->fn ? t->fn : "", t->error ? t->error : "no error");
    krait_task_free(t);
    /* Tasks that nobody waits for go on. */
    krait_loop* l = krait_here;
    for (int i = 0; i < 100 && (l->ready.first || l->timer_count || l->watching || l->calling || l->ears || KRAIT_FAULT_PROMISED); i++) krait_task_sleep(2);
    while (krait_fault_running) krait_fault_join(krait_fault_threads[0], NULL);
    fflush(stdout);
    krait_fault_things(left);
    for (int i = 0; i < 3; i++) left[i] -= before[i];
    bool clean = left[1] == 0 && left[0] <= krait_fault_usual[0] && left[2] <= krait_fault_usual[2];
    return clean || krait_fault_tasks != tasks;
}
static int krait_fault_main(int argc, char** argv) {
    if (argc < 3) return 3;
    /* Not the arguments of this test. */
    krait_argc = 1;
    krait_argv = argv;
    double seconds = atof(argv[1]);
    srand((unsigned)atoi(argv[2]));
    FILE* log = fdopen(dup(2), "w");
    if (!freopen("/dev/null", "w", stdout) || !freopen("/dev/null", "r", stdin)) return 3;
    long left[3];
    int failed = 0;
    /* The first run has the C library make what it keeps. */
    krait_fault_try(0, left);
#if KRAIT_FAULT_JS || KRAIT_FAULT_PY
    long most[3] = { 0, 0, 0 };
    for (int i = 0; i < 8; i++) {
        krait_fault_try(krait_fault_count + 1, left);
        for (int k = 0; k < 3; k++) if (left[k] > most[k]) most[k] = left[k];
    }
    memcpy(krait_fault_usual, most, sizeof most);
#endif
    long all = krait_fault_count, *points = (long*)malloc(3 * KRAIT_FAULT_SITES * sizeof(long)), count = 0;
    for (int i = 0; i < KRAIT_FAULT_SITES; i++) {
        krait_fault_site s = krait_fault_sites[i];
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
        bool clean = krait_fault_try(at, left);
        bool hit = krait_fault_hit;
        /* On CPython 3.12 a deep callback error can take over 16 repetitions to reach a
           steady allocation count. Keep the same allowance as a successful run. */
        int object_retries = KRAIT_FAULT_PY ? 32 : 12;
        for (int again = 0; !clean && again < (left[0] || left[1] ? 3 : object_retries); again++) clean = krait_fault_try(at, left);
        /* What waits for the clock does not get to all of them each time. */
        if (hit) tried++;
        if (!clean) {
            fprintf(log, "%s number %ld of %ld leaves %ld bytes, %ld files and %ld objects: %s\n", i < 0 ? "no error, as if" : "error", at, all, left[0], left[1], left[2], krait_fault_why);
            if (++failed == 5) break;
        }
        clock_gettime(CLOCK_MONOTONIC, &now);
        if ((double)(now.tv_sec - from.tv_sec) + 1e-9 * (double)(now.tv_nsec - from.tv_nsec) > seconds) break;
    }
    fprintf(log, "tried %ld of %ld places, %ld checks\n", tried, count, all);
    fflush(log);
    _exit(failed ? 1 : 0);
}
#if !KRAIT_FAULT_JS
int main(int argc, char** argv) { krait_stack_guard(0); return krait_fault_main(argc, argv); }
#endif
"""


def once(text, old, new):
    if text.count(old) != 1:
        raise SystemExit(f"fault_test.py: the generated C has {text.count(old)} times, not once: {old}")
    return text.replace(old, new)


def with_faults(c):
    """The C of a program, with a question at each place where it can stop."""
    python, javascript = "static void krait_py_run(" in c, "static void krait_js_run(" in c
    c = once(c, "#define KRAIT_TEXT_OF(x) #x\n", HEAD + "#define KRAIT_TEXT_OF(x) #x\n")
    files = "static krait_open_file* krait_open_files[" in c
    c = f"#define KRAIT_FAULT_FILES {files:d}\n" + c
    c = f"#define KRAIT_FAULT_PY {python:d}\n#define KRAIT_FAULT_JS {javascript:d}\n#define KRAIT_FAULT_SANE {not javascript:d}\n" + c
    # A field with that name is not the function.
    c = re.sub(r"(\w+(?:->\w+)*->free)\(", r"(\1)(", c)
    c = once(c, "krait_in(int64_t i, int64_t n) { return ", "krait_in(int64_t i, int64_t n) { return !krait_fault_here() && ")
    c = re.sub(r"if \(__builtin_(add|sub|mul)_overflow\(", r"if (krait_fault_here() | __builtin_\1_overflow(", c)
    c = once(c, "if (v < lo || v > hi) krait_misfit", "if (krait_fault_here() || v < lo || v > hi) krait_misfit")
    c = c.replace("if (b == 0) krait_fail(", "if (krait_fault_here() || b == 0) krait_fail(")
    c = once(c, "if (__builtin_expect(a < 0 || b > s.len", "if (__builtin_expect(krait_fault_here() || a < 0 || b > s.len")
    c = once(c, "if (n < 0) krait_outside(\"negative buffer", "if (krait_fault_here() || n < 0) krait_outside(\"negative buffer")
    # What makes the text of an `assert` may count on it to be wrong, so only where that is there.
    c = c.replace(") || (krait_assert_fail(", ") && !krait_fault_here() || (krait_assert_fail(")
    c = once(c, "static void krait_task_mind(krait_loop* l) {\n",
             "static void krait_task_mind(krait_loop* l) {\n    if (!l->now->ending && krait_fault_here()) krait_task_stop(l, \"fault\", \"a wait\", \"made by the test\", 0);\n")
    c = once(c, "    t->owners = 2;\n", "    t->owners = 2;\n    __atomic_add_fetch(&krait_fault_tasks, 1, __ATOMIC_RELAXED);\n")
    c = once(c, "    t->done = true;\n", "    t->done = true;\n    __atomic_sub_fetch(&krait_fault_tasks, 1, __ATOMIC_RELAXED);\n")
    # After an error time passes faster.
    c = once(c, "static void krait_poll(krait_loop* l, bool block) {", "static void krait_fault_ask(krait_loop* l, int64_t wait);\nstatic void krait_poll(krait_loop* l, bool block) {")
    c = once(c, "krait_poll_ask(l, wait);", "krait_fault_ask(l, wait);")
    c = once(c, "    } else if (wait > 0) {\n", "    } else if (krait_fault_hit && wait > 0) {\n        krait_fault_early += wait;\n    } else if (wait > 0) {\n")
    c = once(c, "if ((me->doomed && !me->ending) || (me->reading && me->input_cancelled))",
             "if (((me->doomed || me->stuck) && !me->ending) || (me->reading && me->input_cancelled))")
    c = once(c, "static void krait_task_nap(int64_t ms) {\n", "static void krait_task_nap(int64_t ms) {\n    if (krait_fault_hit && ms > 5) { krait_fault_early += (ms < 1000000000 ? ms - 5 : 1000000000) * 1000000; ms = 5; }\n")
    c = once(c, "return (int64_t)ts.tv_sec * 1000000000 + (int64_t)ts.tv_nsec;", "return (int64_t)ts.tv_sec * 1000000000 + (int64_t)ts.tv_nsec + krait_fault_early;")
    c = once(c, "return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000);", "return (int64_t)ts.tv_sec * 1000 + (int64_t)(ts.tv_nsec / 1000000) + krait_fault_early / 1000000;")
    # A call of any function may fail, once the function has what it was given.
    c, functions = re.subn(
        r"^((?:__attribute__\(\(noinline\)\) )?static (?:inline )?[^;(\n]*?\b(krait_f_\w+|krait_clo_\d+)\([^;\n]*\) \{\n(?: +[^\n]* = given_\w+;\n)*)",
        r'\1    krait_fault_call("\2");\n', c, flags=re.M)
    if not functions:
        raise SystemExit("fault_test.py: there are no functions in the generated C")
    if javascript:
        state = "static struct {\n    void* env;\n    pthread_t home;"
        c = once(c, state, REFERENCES + state)
        wait = "        int64_t wait = next == 1 ? 0 : next - krait_task_now();\n"
        c = once(c, wait, wait + "        if (krait_fault_hit && wait > 20000000) { krait_fault_early += wait; wait = 20000000; }\n")
        c = once(c, "static int krait_main(void);\n", "static int krait_main(void);\nstatic int krait_fault_main(int argc, char** argv);\n")
        c = once(c, "    int code = krait_main();\n", "    int code = krait_fault_main(krait_argc, krait_argv);\n")
        # The rest is what starts it.
        end = c.rindex("#endif")
        return c[:end] + MAIN + c[end:]
    return once(c, "\nint main(int argc, char** argv) {", "\nint krait_other_main(int argc, char** argv) {") + MAIN


def compile_with_faults(args):
    """`krait build` calls this as its C compiler."""
    cc = os.environ["KRAIT_FAULT_CC"]
    if not any(a.startswith("-DKRAIT_LAUNCHER") for a in args):
        path = args[args.index("-o") + 2]
        with open(path) as f:
            c = with_faults(f.read())
        with open(path, "w") as f:
            f.write(c)
        args = args + ["-w", "-g", "-O1", "-fno-omit-frame-pointer", "-DKRAIT_CHECK_MEMORY", "-DKRAIT_TASK_STACK=((size_t)8<<20)"]
        if "#define KRAIT_FAULT_SANE 1\n" in c:
            # The runtime copies no bytes from nowhere, which is no mistake that errors make.
            args += ["-fsanitize=address,undefined", "-fno-sanitize-recover=undefined", "-fno-sanitize=nonnull-attribute"]
    os.execvp(cc, [cc, *args])


def try_program(krait, name, source, flags, seconds, seed, keep):
    """None if nothing was left, or what was."""
    with tempfile.TemporaryDirectory() as tmp:
        kr, c, out, cc = (os.path.join(tmp, "program" + end) for end in (".kr", ".c", "", ".cc"))
        with open(kr, "w") as f:
            f.write(source + CATCHES)
        with open(cc, "w") as f:
            f.write(f'#!/bin/sh\nexec "{sys.executable}" -B "{os.path.abspath(__file__)}" --compile "$@"\n')
        os.chmod(cc, 0o755)
        built = subprocess.run([krait, "build", kr, "--emit-c", c, "-o", out, *flags], capture_output=True, text=True, cwd=ROOT,
                               env={**os.environ, "CC": cc, "KRAIT_FAULT_CC": os.environ.get("CC", "cc")})
        if not os.path.exists(c):
            return name, "skip", built.stderr[:300]
        if keep:
            shutil.copy(c, os.path.join(keep, name + ".c"))
        if built.returncode:
            return name, "FAIL", "does not compile: " + built.stderr[:2000]
        try:
            ran = subprocess.run([out, str(seconds), str(seed)], capture_output=True, text=True, errors="replace", cwd=tmp, timeout=60 + 10 * seconds,
                                 env={**os.environ, "ASAN_OPTIONS": "detect_leaks=0:allocator_may_return_null=1", "UBSAN_OPTIONS": "print_stacktrace=1"})
        except subprocess.TimeoutExpired:
            return name, "FAIL", "does not end"
        tried = re.search(r"tried (\d+) of", ran.stderr)
        if ran.returncode or not tried:
            return name, "FAIL", f"status {ran.returncode}\n" + ran.stderr[-3000:]
        return name, "ok", int(tried.group(1))


def programs_of(names):
    """Those that this machine can run. A task of `task_long_wait` sleeps for ever, and keeps what it has."""
    here = {"python": shutil.which("python3"), "rust": shutil.which("rustc"), "javascript": shutil.which(os.environ.get("KRAIT_NODE", "node"))}
    files = [f for n in names for f in sorted(glob.glob(os.path.join(ROOT, "tests", n + ".kr")))]
    return [f for f in files if all(here[x] for x in here if x in os.path.basename(f)) and "task_long_wait" not in f]


def main():
    if sys.argv[1:2] == ["--compile"]:
        compile_with_faults(sys.argv[2:])
    p = argparse.ArgumentParser()
    p.add_argument("krait")
    p.add_argument("files", nargs="*")
    p.add_argument("--few", action="store_true")
    p.add_argument("--runs", type=int, default=0)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--seconds", type=float, default=5)
    p.add_argument("--jobs", type=int, default=os.cpu_count() or 2)
    p.add_argument("--keep", help="a folder for the C of the programs")
    args = p.parse_args()
    krait = os.path.abspath(args.krait)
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
        results = list(pool.map(lambda x: try_program(krait, *x, args.seconds, args.seed, args.keep), programs))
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
