#!/usr/bin/env python3
"""Changes at random what goes into a program with `[link]`: a source file, headers in several
folders, static libraries that hide each other, flags. `saanru run` has to print what the files say
now, and the next run must not need the C compiler. Files also change with the length and the time
that they had. link_fuzz.py [SAANRU] [--runs N] [--seed S]"""
import argparse
import os
import random
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
MAIN = "extern fn sum() -> i32;\nextern fn extra() -> i32;\nfn main() { println(sum(), extra()); }\n"


class Program:
    """The files, and the number that each of them gives to the program."""

    def __init__(self, at, r, saanru):
        self.at, self.r, self.saanru = at, r, saanru
        self.cc = os.environ.get("CC") or "cc"
        self.app = at / "an app"
        for folder in ("interop/one", "interop/two", "libs/one", "libs/two"):
            (self.app / folder).mkdir(parents=True)
        self.calls = at / "calls"
        counting = at / "cc"
        counting.write_text(f'#!/bin/sh\necho call >> "{self.calls}"\nexec {self.cc} "$@"\n')
        counting.chmod(0o755)
        self.env = {**os.environ, "CC": str(counting), "SAANRU_CACHE": str(at / "cache")}
        # The first of three headers and of two libraries counts. None: it is not there.
        self.now = {"source": 1, "near": None, "one": None, "two": 3, "flag": 4, "lib one": None, "lib two": 5, "extra": 6, "define": 7}
        (self.app / "main.snru").write_text(MAIN)
        for name in self.now:
            self.write(name)

    def put(self, path, text):
        path = self.app / path
        before = path.stat() if path.exists() else None
        times = before and (before.st_atime_ns, before.st_mtime_ns)
        if self.r.random() < 0.3:
            new = path.with_name(path.name + ".new")
            new.write_text(text)
            if times:
                os.utime(new, ns=times)
            new.rename(path)
        else:
            path.write_text(text)
            if times and self.r.random() < 0.4:
                os.utime(path, ns=times)

    def write(self, name):
        n = self.now[name]
        header = {"near": "interop/part.h", "one": "interop/one/part.h", "two": "interop/two/part.h"}.get(name)
        if name == "source":
            self.put("interop/sum.c", f'#include "part.h"\nint library(void);\nint sum(void) {{ return {n} + PART * 10 + FLAG * 100 + library() * 1000 + DEFINE * 100000; }}\n')
        elif header and n is None:
            (self.app / header).unlink(missing_ok=True)
        elif header:
            self.put(header, f"#define PART {n}\n")
        elif name == "flag":
            self.put("saanru.toml", '[package]\nname = "app"\nentry = "main.snru"\n[link]\nlibs = "part"\nsources = ["interop/sum.c"]\n'
                     f'flags = ["-DFLAG={n}", "-Iinterop/one", "-Iinterop/two", "-Llibs/one", "-Llibs/two"]\n')
        elif name.startswith("lib"):
            file = self.app / "libs" / name.split()[1] / "libpart.a"
            if n is None:
                file.unlink(missing_ok=True)
                return
            source = self.at / "library.c"
            source.write_text(f"int library(void) {{ return {n}; }}\n")
            subprocess.run([self.cc, "-c", source, "-o", source.with_suffix(".o")], check=True)
            subprocess.run(["ar", "rcs", file, source.with_suffix(".o")], check=True, capture_output=True)
        elif name == "extra":
            self.put("extra.c", f"int extra(void) {{ return {n}; }}\n")

    def change(self):
        names = self.r.sample(list(self.now), self.r.choice([0, 1, 1, 1, 2]))
        for name in names:
            self.now[name] = self.r.choice([None, 1, 2, 3]) if name in ("near", "one", "lib one") else self.r.randrange(1, 9)
            self.write(name)
        return names

    def wanted(self):
        n = self.now
        part = next(n[k] for k in ("near", "one", "two") if n[k] is not None)
        library = n["lib two"] if n["lib one"] is None else n["lib one"]
        return f"{n['source'] + part * 10 + n['flag'] * 100 + library * 1000 + n['define'] * 100000} {n['extra']}\n"

    def run(self):
        """What it prints, and how often the C compiler was called."""
        self.calls.write_text("")
        flags = f"-DDEFINE={self.now['define']} extra.c"
        r = subprocess.run([self.saanru, "run", "--cc-flags", flags], cwd=self.app, env=self.env, capture_output=True, text=True, timeout=120)
        return r.stdout + r.stderr, len(self.calls.read_text().split())


def main():
    p = argparse.ArgumentParser()
    p.add_argument("saanru", nargs="?", default=str(ROOT / "target/release/saanru"))
    p.add_argument("--runs", type=int, default=100)
    p.add_argument("--seed", type=int, default=1)
    args = p.parse_args()
    built = 0
    with tempfile.TemporaryDirectory() as tmp:
        program = Program(Path(tmp).resolve(), random.Random(args.seed), os.path.abspath(args.saanru))
        for step in range(args.runs):
            changed = program.change() if step else []
            for again in (False, True):
                said, calls = program.run()
                built += calls > 0 and not again
                if said != program.wanted() or again and calls:
                    print(f"FAIL (seed {args.seed}, step {step}{', again' if again else ''}): changed {changed}, now {program.now}\n"
                          f"    want {program.wanted()!r}\n    got  {said!r}\n    after {calls} call(s) of the C compiler")
                    sys.exit(1)
    print(f"linked programs: {args.runs} steps ok, {built} built something")


main()
