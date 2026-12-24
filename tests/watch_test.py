#!/usr/bin/env python3
"""`krait check --watch` must say exactly what `krait check` says, for every
policy and after every kind of change: to the file, to a module it imports, to a
module that was missing, and to krait.toml."""
import json
import os
import subprocess
import sys
import tempfile
import time

KRAIT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/krait")
POLICIES = [
    [],
    ["--no-traps"],
    ["--allow-effects", "none"],
    ["--require-proved"],
    ["--require-contracts"],
    ["--no-traps", "--allow-effects", "none", "--require-proved", "--require-contracts"],
]
MAIN = "mod part;\nfn half(a: i64) -> i64 ensures { result <= part::top() } { part::half(a) }\nfn main() { let x = half(8); }\n"
GOOD = "fn half(a: i64) -> i64 { a / 2 }\nfn top() -> i64 { 9 }\n"
TRAP = "fn half(a: i64) -> i64 { 2 / a }\nfn top() -> i64 { 9 }\n"
PRINT = "fn half(a: i64) -> i64 { println(a); a / 2 }\nfn top() -> i64 { 9 }\n"
WRONG = "fn half(a: i64) -> i64 { true }\nfn top() -> i64 { 9 }\n"


def write(path, text):
    # As editors do it, so the watcher never reads half a file.
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    with open(path + ".new", "w") as f:
        f.write(text)
    os.replace(path + ".new", path)


def once(flags):
    r = subprocess.run([KRAIT, "check", "main.kr", "--json", *flags], capture_output=True, text=True)
    return r.returncode, r.stdout, [l for l in r.stderr.splitlines() if not l.startswith("[krait watch]")]


STEPS = [
    ("an import breaks a policy", lambda: write("part.kr", TRAP)),
    ("an import has an effect", lambda: write("part.kr", PRINT)),
    ("an import has an error", lambda: write("part.kr", WRONG)),
    ("an import is deleted", lambda: os.remove("part.kr")),
    ("a missing import appears elsewhere", lambda: write("part/mod.kr", TRAP)),
    ("a nearer file replaces it", lambda: write("part.kr", GOOD)),
    ("the file changes", lambda: write("main.kr", MAIN + "fn more(b: i64) -> i64 { 1 / b }\n")),
    ("the file has a syntax error", lambda: write("main.kr", "fn main( {")),
    ("the file is deleted", lambda: os.remove("main.kr")),
    ("the file imports a package", lambda: write("main.kr", "mod dep;\nfn main() { dep::go(); }\n")),
    ("krait.toml names the package", lambda: write("krait.toml", '[package]\nname = "a"\n[dependencies]\ndep = "lib/dep"\n')),
    ("the package changes", lambda: write("lib/dep/src/lib.kr", "fn go() { println(1); }\n")),
]


def main():
    checks = 0
    codes = set()
    for flags in POLICIES:
        with tempfile.TemporaryDirectory() as tmp:
            os.chdir(tmp)
            write("main.kr", MAIN)
            write("part.kr", GOOD)
            write("lib/dep/src/lib.kr", "fn go() {}\n")
            log = open("log", "w+")
            out = open("out", "w+")
            p = subprocess.Popen(
                [KRAIT, "check", "main.kr", "--json", "--watch", "--max-checks", str(len(STEPS) + 1), *flags], stdout=out, stderr=log
            )
            said = 0
            for i, (what, change) in enumerate([("the start", lambda: None)] + STEPS):
                change()
                end = time.time() + 10
                while True:
                    # Without the last piece: a line may be half written.
                    lines = open("log").read().split("\n")[:-1]
                    done = [l for l in lines if l.startswith("[krait watch] checked")]
                    if len(done) > i:
                        break
                    if time.time() > end:
                        p.kill()
                        sys.exit(f"FAIL {flags}: nothing was checked after: {what}")
                    time.sleep(0.005)
                code, want, _ = once(flags)
                text = open("out").read()
                got, said = text[said:], len(text)
                ok = done[i].endswith("(ok)")
                if got != want or ok != (code == 0):
                    p.kill()
                    sys.exit(f"FAIL {flags}, {what}: exit {code}\n--- check\n{want}--- watch ({done[i]})\n{got}")
                for line in got.splitlines():
                    json.loads(line)
                codes.add((i, code))
                checks += 1
            if p.wait(10) != code:
                sys.exit(f"FAIL {flags}: watch ended with {p.returncode}, check with {code}")
            os.chdir("/")
    if not {(0, 0), (0, 1), (1, 1), (6, 0)} <= codes:
        sys.exit(f"FAIL: the steps no longer make a difference: {sorted(codes)}")
    print(f"watch: {checks} checks said what `krait check` says")


main()
