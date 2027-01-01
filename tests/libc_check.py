#!/usr/bin/env python3
"""Compares src/libc.rs with the headers of this system.

- Every function in the table has as many parameters as the header says, as wide, and
  the same kind of result.
- A declaration with other types is refused, and what the message says to write is
  accepted: a program that calls every one of the functions compiles and runs.

usage: python3 tests/libc_check.py
"""
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target/release/saanru"
# `saanru build` takes the same one.
CC = os.environ.get("CC", "cc")
# The C type of an argument, one that is wider if there is one, and what the result is
# for `__builtin_classify_type` (an integer, a pointer, a real number) and `sizeof`.
KINDS = {"h": ("I", "L", 1, 2), "i": ("I", "L", 1, 4), "l": ("L", None, 1, 8), "s": ("L", None, 1, 8), "w": ("L", None, 1, 8), "f": ("F", "D", 8, 4), "d": ("D", None, 8, 8), "p": ("P", None, 5, 8)}
# `mode_t` has 16 bits and `nfds_t` 32 on a Mac, and more on Linux.
NARROWER_HERE = {"creat", "chmod", "fchmod", "mkdir", "mkfifo", "umask", "poll"}
# Nothing is said about an argument that is too wide: `...` on a Mac, an `enum` on Linux.
SILENT = {("shm_open", 2), ("getpriority", 0), ("getrlimit", 0), ("getrusage", 0), ("setpriority", 0), ("setrlimit", 0)}
VALUES = {"i32": "0 as i32", "i64": "0", "u16": "0 as u16", "f32": "0.0 as f32", "f64": "0.0", "Ptr": "p"}


def table():
    """name -> (header, parameters, result), as src/libc.rs has it."""
    text = (ROOT / "src/libc.rs").read_text()
    text = text[text.index("const HEADERS"):text.index("\n];")]
    out = {}
    for header, all in re.findall(r'\(\s*"([\w/.]+\.h)",\s*"((?:[^"\\]|\\.)*)"', text, re.S):
        words = all.replace("\\\n", " ").split()
        for name, types in zip(words[::2], words[1::2]):
            params, result = types.split(">")
            assert name not in out, f"{name} is there twice"
            out[name] = (header, params.rstrip("."), result)
    return out


def against_headers(functions, tmp):
    """What the C compiler says about each function, by the lines of a file."""
    lines = ["#define _GNU_SOURCE", *(f"#include <{h}>" for h in dict.fromkeys(h for h, _, _ in functions.values()))]
    wide = {}
    head = "(long L, int I, void *P, double D, float F)"
    for name, (_, params, result) in functions.items():
        # Some of these are macros and nothing else.
        callee = name if name in ("htonl", "htons", "ntohl", "ntohs") else f"({name})"
        call = lambda args: f"{callee}({', '.join(args)})"
        args = [KINDS[p][0] for p in params]
        if result == "v":
            is_it = f"__builtin_types_compatible_p(__typeof__({call(args)}), void)"
        else:
            is_it = f"__builtin_classify_type({call(args)}) == {KINDS[result][2]} && sizeof({call(args)}) {'<=' if name in NARROWER_HERE else '=='} {KINDS[result][3]}"
        lines.append(f'void r_{name}{head} {{ _Static_assert({is_it}, "result of {name}"); }}')
        if callee == name:
            continue
        for i, p in enumerate(params):
            # An argument that is too wide has to be noticed, and one that fits must not be.
            wider = KINDS[p][1]
            lines.append(f"void a_{name}_{i}{head} {{ (void){call(args[:i] + [wider or KINDS[p][0]] + args[i + 1:])}; }}")
            wide[len(lines)] = (name, i, wider is not None)
    c = Path(tmp) / "all.c"
    c.write_text("\n".join(lines) + "\n")
    flags = ["-fsyntax-only", "-Wconversion", "-Wno-sign-conversion", "-Wno-nonnull", "-Wno-deprecated-declarations", "-ferror-limit=0"]
    if b"clang" not in subprocess.run([CC, "--version"], capture_output=True).stdout:
        flags[-1] = "-fmax-errors=0"
    r = subprocess.run([CC, *flags, str(c)], capture_output=True, text=True, env=dict(os.environ, LC_ALL="C"))
    bad, noticed = [], set()
    for line, kind, text in re.findall(r"all\.c:(\d+):\d+: (error|warning): (.*)", r.stderr):
        if kind == "error":
            bad.append(f"{text}: {lines[int(line) - 1]}")
        elif "conver" in text:
            noticed.add(int(line))
    if r.returncode and not bad:
        bad.append(r.stderr[:400])
    for line, (name, i, wider) in wide.items():
        if (line in noticed) != wider and (wider or name not in NARROWER_HERE) and (name, i) not in SILENT:
            bad.append(f"{name}, parameter {i + 1}: the header says it is {'wider' if wider else 'narrower'} than the table does")
    return bad


def main():
    functions = table()
    with tempfile.TemporaryDirectory() as tmp:
        bad = against_headers(functions, tmp)
        src = Path(tmp) / "wrong.snru"
        no = lambda kind: "f64" if kind in "pv" else "Ptr"
        src.write_text("\n".join(f"extern fn {n}({', '.join(f'p{i}: {no(p)}' for i, p in enumerate(params))}) -> {no(result)};" for n, (_, params, result) in functions.items()) + "\nfn main() {}\n")
        said = subprocess.run([str(BIN), "check", str(src)], capture_output=True, text=True)
        right = re.findall(r"write `(extern fn (\w+)\((.*?)\)(?: -> \w+)?;)`", said.stdout + said.stderr)
        missing = set(functions) - {name for _, name, _ in right}
        bad += [f"{n}: a wrong declaration is accepted" for n in sorted(missing)]
        src = Path(tmp) / "right.snru"
        # Neither that the calls never run nor what `p` is can be known to the C compiler.
        calls = [f"        {name}({', '.join(VALUES[p.split(': ')[1]] for p in params.split(', ') if p)});" for _, name, params in right]
        src.write_text("\n".join(["mod std;", *(d for d, _, _ in right), "fn main() {", "    let p = ptr_offset(null_ptr(), arg_count());", "    if arg_count() > 1000 {", *calls, "    }", '    println("fine");', "}"]) + "\n")
        made = subprocess.run([str(BIN), "build", str(src), "-o", str(Path(tmp) / "right")], capture_output=True, text=True)
        if made.returncode or "warning" in made.stderr:
            bad.append("what the messages say to write is refused:\n" + (made.stdout + made.stderr)[:1500])
        elif subprocess.run([str(Path(tmp) / "right")], capture_output=True, text=True).stdout != "fine\n":
            bad.append("the program that has every function does not run")
    for b in bad:
        print("FAIL", b)
    print(f"C library: {len(functions)} functions, {len(bad)} wrong")
    return bool(bad)


if __name__ == "__main__":
    sys.exit(main())
