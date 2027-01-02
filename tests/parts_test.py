#!/usr/bin/env python3
"""The C of a large program in parts (`src/parts.rs`): `saanru run` compiles them at once, and after an edit only some again.

- After an edit only those parts are compiled that it changes, and the program is the new one.
- Every variable is in one part: two of them that look like one would be a program that forgets what it knows.
- With a C compiler that refuses a part, the program is compiled in one piece, as `saanru build` does.

usage: python3 -B tests/parts_test.py SAANRU [--all [NAME..]]
With `--all` also every program of tests/pass, native, native_fail and runtime_fail, or those with a NAME in their path: in parts
each prints what it prints in one piece. `tests/run.sh` does that for its programs itself. It takes minutes.
"""
import os
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

# The C compiler. It writes down which files it got, and refuses those that it is told to.
COMPILER = """#!/bin/sh
for a in "$@"; do
    case "$a" in
        */*.[co]) echo "$a" >>"$SAANRU_TEST_LOG" ;;
    esac
    [ "${a##*/}" != "$SAANRU_TEST_REFUSED" ] || { echo "refused: ${a##*/}" >&2; exit 1; }
done
exec "${SAANRU_TEST_CC:-cc}" "$@"
"""
# With variables in which a program keeps something: of tasks, ports, files, windows and their letters, and the blocks of memory.
WITH_STATE = ["task_port_threads", "task_scope", "file_parts", "ui_tasks", "ui_windows", "ui_port"]


def long_function(name, text):
    """It has more C than a function that is copied to where it is called."""
    steps = "".join(f"    n = (n * 31 + {i}) % 1000003;\n    if n % {i + 7} == 0 {{ n += {i}; }}\n" for i in range(60))
    return f'fn {name}(from: i64) -> i64 {{\n    let mut n = from;\n{steps}    println("{text}", n);\n    n\n}}\n'


MAIN = "mod std;\nmod side;\n\n" + long_function("here", "text one") + "\nfn main() {\n    println(here(1) + side::there(2));\n}\n"
SIDE = long_function("there", "text two")


class Saanru:
    def __init__(self, binary, temp):
        self.binary, self.temp = binary, temp
        self.compiler = temp / "compiler"
        self.compiler.write_text(COMPILER)
        self.compiler.chmod(0o755)
        self.log = temp / "log"

    def run(self, file, *args, parts="all", refused="", cwd=ROOT, cache="cache", log=None):
        log = log or self.log
        log.write_text("")
        env = dict(os.environ, CC=str(self.compiler), SAANRU_CACHE=str(self.temp / cache), SAANRU_PARTS=parts, SAANRU_TEST_LOG=str(log), SAANRU_TEST_REFUSED=refused)
        if "CC" in os.environ: env["SAANRU_TEST_CC"] = os.environ["CC"]
        p = subprocess.run([self.binary, "run", *args, str(file)], cwd=cwd, env=env, stdin=subprocess.DEVNULL, capture_output=True, timeout=1200)
        # An object is moved to the cache once it is there, so those that still are where they were said to be have been linked.
        files = log.read_text().split("\n")[:-1]
        compiled = sorted(Path(f).stem for f in files if f.endswith(".c"))
        return p.stdout + p.stderr + b"status %d" % p.returncode, compiled, sorted({f for f in files if f.endswith(".o") and os.path.exists(f)})


def expect(what, want, got):
    if want != got:
        sys.exit(f"{what}: expected {want!r}, got {got!r}")


def edits(saanru):
    dir = saanru.temp / "edits"
    dir.mkdir()

    def after(what, main, side, want):
        (dir / "main.snru").write_text(main)
        (dir / "side.snru").write_text(side)
        said, compiled, _ = saanru.run("main.snru", cwd=dir)
        reference = subprocess.run([saanru.binary, "run", "--interp", "main.snru"], cwd=dir, capture_output=True)
        expect(f"what it prints after {what}", reference.stdout + reference.stderr + b"status 0", said)
        if want is not None: expect(f"compiled after {what}", want, compiled)
        return compiled

    first = after("nothing", MAIN, SIDE, None)
    for part in ("start", "runtime", "program", "program_side"):
        expect(f"`{part}` among the parts", 1, first.count(part))
    after("another text", MAIN.replace("one", "ONE"), SIDE, ["program"])
    after("another text in a module", MAIN, SIDE.replace("two", "TWO"), ["program_side"])
    # Only the table with the lines of errors is another one.
    after("a line above all functions", MAIN.replace("\n\n", "\n\n// A line.\n", 1), SIDE, ["start"])
    after("the text from before", MAIN, SIDE, [])
    both = after("a function more, and a call of it", MAIN.replace("here(1)", "here(1) + more(3)") + long_function("more", "text three"), SIDE, None)
    expect("parts that a new function leaves alone", [], [p for p in both if p not in ("start", "program", "program-1", "program-2")])


def variables(file):
    """The names of what the program can write to in an object. Numbers of GCC after a `.` are not part of it."""
    listed = subprocess.run(["objdump", "-t", file], capture_output=True, text=True, check=True).stdout
    for line in listed.splitlines():
        m = re.match(r"[0-9a-f]+ (.{7})\s*(\S+)\s+(.*)$", line)
        # Of what is weak the linker keeps one.
        if not m or m[2] in ("*UND*", "*ABS*") or "d" in m[1] or "w" in m[1]: continue
        section, name = m[2], m[3].split()[-1]
        writable = re.match(r"__DATA,__(data|bss|common|thread_data|thread_bss|thread_vars)$", section) or re.match(r"\.(data|bss|tdata|tbss)(\.(?!rel\.ro)|$)|\*COM\*", section)
        # Labels are no names. GCC tells variables of functions apart by a number alone, and two functions can have one of the same name.
        if writable and not re.match(r"\.|L|l_|ltmp\d", name) and not re.search(r"\.\d+$", name):
            yield name


def once(what, objects):
    """Whether each variable is in one of the objects of the program. Others, such as those of the window, have their own."""
    homes = {}
    for file in objects:
        for name in variables(file):
            homes.setdefault(name, set()).add(Path(file).stem)
    expect(f"variables in several parts of {what}", {}, {n: sorted(h) for n, h in homes.items() if len(h) > 1})
    return len(homes)


def one_home(saanru):
    for name in WITH_STATE:
        said, compiled, objects = saanru.run(f"tests/pass/{name}.snru")
        expect(f"what {name} prints", (ROOT / f"tests/pass/{name}.out").read_bytes() + b"status 0", said)
        if once(name, objects) == 0 or "start" not in compiled: sys.exit(f"{name}: this looks at nothing")


def refused(saanru):
    file = "tests/pass/ui_tasks.snru"
    want = (ROOT / "tests/pass/ui_tasks.out").read_bytes()
    said, compiled, _ = saanru.run(file, parts="", refused="runtime.c", cache="refused")
    expect("what it prints without one of its parts", want + b"status 0", said)
    if "runtime" not in compiled or compiled.count("program") != 2: sys.exit(f"not in parts and then in one piece: {compiled}")
    said, _, _ = saanru.run(file, parts="all", refused="runtime.c", cache="refused_all")
    if b"refused: runtime.c" not in said: sys.exit(f"SAANRU_PARTS=all does not say that a part was refused: {said[-400:]}")


def everything(saanru, names):
    files = [f for d in ("pass", "native", "native_fail", "runtime_fail") for f in sorted((ROOT / "tests" / d).glob("*.snru"))]
    files = [f.relative_to(ROOT) for f in files if not names or any(n in str(f) for n in names)]

    def one(file):
        text = (ROOT / file).read_text()
        flags = " ".join(re.findall(r"^// cc-flags: *(.*)$", text, re.M) + [f"-l{l}" for l in re.findall(r"^// link: *(.*)$", text, re.M)])
        args = ["--cc-flags", flags] if flags else []
        log = saanru.temp / f"log-{file.parent.name}-{file.stem}"
        try:
            whole, _, _ = saanru.run(file, *args, parts="off", log=log)
            said, _, objects = saanru.run(file, *args, log=log)
            if said != whole: return f"{file}: in parts it prints {said[-600:]!r}, and in one piece {whole[-600:]!r}"
            once(file, objects)
        except (SystemExit, subprocess.SubprocessError) as e:
            return f"{file}: {e}"

    with ThreadPoolExecutor(max(1, (os.cpu_count() or 2) // 2)) as pool:
        wrong = [w for w in pool.map(one, files) if w]
    print("\n".join([*wrong, f"{len(files) - len(wrong)} of {len(files)} programs are the same in parts"]))
    return bool(wrong)


if __name__ == "__main__":
    if len(sys.argv) < 2: sys.exit(__doc__)
    temp = Path(tempfile.mkdtemp(prefix="saanru-parts-"))
    try:
        saanru = Saanru(Path(sys.argv[1]).resolve(), temp)
        if sys.argv[2:3] == ["--all"]:
            sys.exit(everything(saanru, sys.argv[3:]))
        for test in (edits, one_home, refused):
            test(saanru)
        print("ok")
    finally:
        shutil.rmtree(temp, ignore_errors=True)
