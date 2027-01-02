#!/usr/bin/env python3
"""Compares what vulkan.c declares of Vulkan with the real headers (apt install libvulkan-dev libx11-dev).

vulkan.c has declarations of its own, so that nobody needs the headers to build a program. This compiles it
twice, with these and with the real ones, and compares the size of each struct, where each of its fields
is, and the value of each enum. With the real headers the compiler also checks the types of all functions."""
import os, re, subprocess, sys, tempfile

here = os.path.dirname(os.path.abspath(__file__))
text = open(os.path.join(here, "vulkan.c")).read()
own = text[text.index("#ifndef VULKAN_CORE_H_"):text.index("/* The functions.")]
own = re.sub(r"/\*.*?\*/", "", own, flags=re.S)

rows, structs = [], 0
for body, name in re.findall(r"typedef (?:struct|union) \{((?:[^{}]|\{[^{}]*\})*)\} (\w+);", own):
    structs += 1
    rows.append(f'P("{name}", sizeof({name}))')
    body = re.sub(r"\{[^{}]*\}", "", body)
    for declared in body.split(";"):
        for field in declared.split(","):
            m = re.search(r"(\w+)\s*(\[\d+\])?\s*$", field)
            if m and not m[1].startswith("unused"):
                rows.append(f'P("{name}.{m[1]}", offsetof({name}, {m[1]})) P("size of {name}.{m[1]}", sizeof((({name}*)0)->{m[1]}))')
values = re.findall(r"\b(VK_[A-Z0-9_a-z]+) = ", own)
rows += [f'P("{v}", {v})' for v in values] + [f'P("{v}", {v})' for v in re.findall(r"#define (VK_[A-Z_]+) \(~", own)]
functions = re.findall(r"X\([\w ]+\**, (\w+), \(", text)
types = "".join(f'_Static_assert(_Generic(vk.{f}, PFN_vk{f}: 1, default: 0), "vk{f}");\n' for f in functions)
if structs < 60 or len(values) < 120 or len(functions) < 70:
    sys.exit(f"check_vulkan.py no longer understands vulkan.c: {structs} structs, {len(values)} values, {len(functions)} functions")

program = '#define _GNU_SOURCE\n#include <stdio.h>\n#ifdef REAL\n#include <vulkan/vulkan.h>\n#endif\n#include "shared.h"\n#include "events.c"\n#include "shaders/shaders.h"\n#include "vulkan.c"\n#ifdef REAL\n' + types + '#endif\n#define P(name, x) printf("%s %lld\\n", name, (long long)(x));\nint main(void) {\n' + "\n".join(rows) + "\n}\n"
# What the system and draw.c would have.
program = program.replace('#include "vulkan.c"', '#include "vulkan.c"\nstatic void kw_say_pictures(void) {}\nstatic void sys_next(void) {}\nstatic void sys_play(char* step) { (void)step; }\nstatic void sys_own(kw_event* e) { (void)e; }\nstatic void sys_open(kw_win* w, const char* t, double x, double y) { (void)w; (void)t; (void)x; (void)y; }\nstatic void sys_close(kw_win* w) { (void)w; }\nstatic void sys_title(kw_win* w, const char* t) { (void)w; (void)t; }\nstatic void kw_window_gone(kw_win* w) { (void)w; }\nstatic void kw_again_at(kw_win* w, double at) { (void)w; (void)at; }')
out = []
with tempfile.TemporaryDirectory() as folder:
    c, to = os.path.join(folder, "check.c"), os.path.join(folder, "check")
    with open(c, "w") as f:
        f.write(program)
    real = ["-DREAL", "-DVK_USE_PLATFORM_WAYLAND_KHR", "-DVK_USE_PLATFORM_XLIB_KHR"]
    for flags in ([], real):
        r = subprocess.run([os.environ.get("CC", "cc"), "-std=c11", "-w", "-I", here, *flags, c, "-o", to, "-lpthread", "-ldl", "-lm"], capture_output=True, text=True)
        if r.returncode:
            sys.exit(("with the real headers: " if flags else "") + r.stderr)
        out.append(subprocess.run([to], capture_output=True, text=True, check=True).stdout.splitlines())
bad = [f"{a}, but the headers have {b.split()[-1]}" for a, b in zip(*out) if a != b]
if bad:
    sys.exit("\n".join(bad))
print(f"vulkan.c fits the headers: {structs} structs, {len(values)} values, {len(functions)} functions")
