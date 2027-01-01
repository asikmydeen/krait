#!/usr/bin/env python3
"""Random programs whose threads are given storage that others hold as well.

Each is run by the interpreter, which has one thread, and natively under
ThreadSanitizer: the results must be equal and no data race may be reported.
Half are loops for `--parallel` instead, over buffers that may be the same, or
with sums that start anywhere and may overflow; an error has to be the same, too.

usage: python3 tests/race_fuzz.py [--runs N] [--seed S] [--plain]
"""
import argparse
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"

HEAD = """mod std;
use std::vec::Vec;
struct Row { cells: Vec<i64>, raw: Buffer<i64> }
enum Slot { Full(Vec<i64>), Empty }
fn row(n: i64) -> Row {
    let mut c: Vec<i64> = std::vec::empty();
    for i in 0..n { c.push(i); }
    Row { cells: c, raw: buffer_filled(n, n) }
}
fn copy_row(r: &Row) -> Row { r }
fn raw_of(r: &Row) -> Buffer<i64> { r.raw }
fn read(r: &Row) -> i64 {
    let mut s = 0;
    for i in 0..r.cells.len() { s += r.cells[i] * (i + 1) + buffer_get(r.raw, i); }
    s
}
fn read_all(v: &Vec<Row>) -> i64 {
    let mut s = 0;
    for i in 0..v.len() { s = s * 3 + read(&v[i]); }
    s
}
fn write(r: &mut Row, k: i64) {
    for j in 0..60 { for i in 0..r.cells.len() { r.cells[i] = r.cells[i] + k; buffer_set(r.raw, i, buffer_get(r.raw, i) + k); } }
}
// Writes through a shared reference, by way of a second handle.
fn sneak(r: &Row, k: i64) {
    let b = raw_of(r);
    for j in 0..60 { for i in 0..buffer_len(b) { buffer_set(b, i, buffer_get(b, i) + k); } }
}
fn sneak_all(v: &Vec<Row>, k: i64) { for i in 0..v.len() { sneak(&v[i], k); } }
fn write_all(v: &mut Vec<Row>, k: i64) { for i in 0..v.len() { write(&mut v[i], k); } }
"""


def threads(r):
    n = r.randrange(2, 6)
    rows = [f"r{i}" for i in range(r.randrange(2, 5))]
    out = [f"    let mut {x} = {'row(%d)' % n if i == 0 or r.random() < 0.4 else 'copy_row(&%s)' % r.choice(rows[:i])};" for i, x in enumerate(rows)]
    out.append("    let mut all: Vec<Row> = std::vec::empty();")
    out += [f"    all.push(copy_row(&{r.choice(rows)}));" for _ in range(r.randrange(1, 4))]
    out.append(f"    let slot = Slot::Full({r.choice(rows)}.cells);")
    state = {x: "free" for x in rows + ["all"]}  # free, shared, lent or moved
    names = {}

    def act(ref, x, k):
        """What code may do through `ref`: 'own', 'mut' or 'shared'."""
        many = x == "all"
        name = names.get(x, x)
        mutable, shared = ("write_all", "sneak_all") if many else ("write", "sneak")
        kinds = ["read", "sneak"] if ref == "shared" else ["read", "sneak", "write"]
        kind = r.choice(kinds)
        if kind == "read":
            return f"{'read_all' if many else 'read'}(&{name})"
        if kind == "sneak":
            return f"{shared}(&{name}, {k})"
        return f"{mutable}(&mut {name}, {k})"

    started = []
    for t in range(r.randrange(2, 5)):
        out.append(f"    let mut o{t} = 0;")
        out.append(f"    let p{t} = &mut o{t};")
    count = t + 1
    for t in range(count):
        body = []
        for _ in range(r.randrange(1, 3)):
            free = [x for x in state if state[x] in ("free", "shared")]
            if not free:
                break
            x = r.choice(free)
            how = r.choice(["shared", "shared", "mut", "own"]) if state[x] == "free" else "shared"
            if how == "own" and any(b[0] == x for b in body):
                how = "shared"
            if any(b[0] == x for b in body):
                continue
            if how == "own":
                ref, state[x] = x, "moved"
                # Lets the thread change it.
                body.append((x, f"let mut m{t}{x} = {x}; {{ write{'_all' if x == 'all' else ''}(&mut m{t}{x}, {t + 1}); }} p{t} += read{'_all' if x == 'all' else ''}(&m{t}{x});"))
                continue
            state[x] = "shared" if how == "shared" else "lent"
            ref = f"q{t}{x}"
            out.append(f"    let {ref} = &{'mut ' if how == 'mut' else ''}{x};")
            many = "_all" if x == "all" else ""
            code = []
            for _ in range(r.randrange(1, 3)):
                k = r.randrange(1, 9)
                kind = r.choice(["read", "read", "sneak", "write"] if how == "mut" else ["read", "read", "read", "sneak"])
                code.append(f"p{t} += read{many}({ref});" if kind == "read" else f"{kind}{many}({ref}, {k});")
            body.append((x, " ".join(code)))
        if r.random() < 0.2 and state.get("slot") != "moved":
            state["slot"] = "moved"
            body.append(("slot", f"match slot {{ Slot::Full(v) => {{ let mut w = v; w[0] = 7; p{t} += w[0]; }} Slot::Empty => {{}} }}"))
        out.append(f"    let t{t} = spawn(|| {{ p{t} += {t}; " + " ".join(b for _, b in body) + " });")
        started.append(t)
        for _ in range(r.randrange(3)):
            open_ = [x for x in rows + ["all"] if state[x] in ("free", "shared")]
            if open_:
                x = r.choice(open_)
                code = act("own" if state[x] == "free" else "shared", x, r.randrange(1, 9))
                out.append(f"    {'println(' + code + ')' if code.startswith('read') else code};")
    r.shuffle(started)
    # Some wait as a task does.
    out += [f"    t{t}.await;" if r.random() < 0.3 else f"    join(t{t});" for t in started]
    out += [f"    println(o{t});" if False else "" for t in range(count)]
    for x in rows:
        if state[x] in ("free", "shared"):
            out.append(f"    println(read(&{x}));")
    if state["all"] in ("free", "shared"):
        out.append("    println(read_all(&all));")
    # What was lent can be looked at once its block has ended.
    body = "\n".join(line for line in out if line)
    head, rest = body.split("    let slot", 1)
    outs = "".join(f"    let mut o{t} = 0;\n" for t in range(count))
    for t in range(count):
        rest = rest.replace(f"    let mut o{t} = 0;\n", "")
    end = "".join(f"    println(o{t});\n" for t in range(count))
    end += "".join(f"    println(read(&{x}));\n" for x in rows if state[x] == "lent")
    end += "    println(read_all(&all));\n" if state["all"] == "lent" else ""
    return HEAD + "fn main() {\n" + head + outs + "    {\n    let slot" + rest + "\n    }\n" + end + "}\n"


def loops(r):
    n = r.randrange(200, 3000)
    at = lambda b: f"buffer_get({b}, {r.choice(['i', 'i', 'n - 1 - i', '0', '(i * 7) % n'])})"
    lines = []
    for _ in range(r.randrange(1, 3)):
        what = r.random()
        if what < 0.55:
            lines.append(f"buffer_set(a, {r.choice(['i', 'i', 'i', '0', 'n - 1 - i'])}, ({at(r.choice('abc'))} + {at('b')}) % 1000 + i);")
        elif what < 0.7:
            lines.append(f"poke({r.choice(['a, i', 'a, 0'])}, i);")
        elif what < 0.8:
            lines.append("sly(b, i);")
        else:
            lines.append(f"s += {at(r.choice('abc'))} % 100;")
    r.shuffle(lines)
    text = "struct K { b: Buffer<i64> }\nfn again(b: &Buffer<i64>) -> Buffer<i64> { b }\n"
    text += "fn poke(a: &mut Buffer<i64>, i: i64, v: i64) { buffer_set(a, i, buffer_get(a, i) + v); }\n"
    text += "fn sly(b: &Buffer<i64>, i: i64) { let c = again(b); buffer_set(c, 0, buffer_get(c, 0) + i); }\n"
    text += "fn work(a: &mut Buffer<i64>, b: &Buffer<i64>, c: &Buffer<i64>, n: i64) -> i64 {\n    let mut s = 0;\n    let mut i = 0;\n    while i < n {\n        "
    text += "\n        ".join(lines) + "\n        i += 1;\n    }\n    s\n}\n"
    text += f"fn main() {{\n    let n = {n};\n    let mut a = buffer_filled(n, 1);\n    for i in 0..n {{ buffer_set(a, i, i * 3); }}\n"
    text += f"    let b = {r.choice(['again(&a)', 'buffer_filled(n, 2)'])};\n    let c = {r.choice(['again(&a)', 'again(&b)', 'buffer_filled(n, 4)'])};\n"
    text += "    println(work(&mut a, &b, &c, n));\n    let mut h = 0;\n"
    text += "    for i in 0..n { h = (h * 31 + buffer_get(a, i) + buffer_get(b, i) * 7 + buffer_get(c, i)) % 1000003; }\n    println(h);\n}\n"
    return text


BIG = 2 ** 63 - 1


def sums(r):
    """Loops with sums and products that start anywhere, may overflow on the way, and may stop with another error."""
    n = r.randrange(64, 900)
    fns, calls = [], []
    for k in range(r.randrange(1, 4)):
        lines, starts = [], []
        for x in range(r.randrange(1, 3)):
            op = r.choice("+++*&|")
            size = r.choice([1, 7, 1000, BIG // n, BIG // 40])
            part = r.choice(["v[i]", "i", "v[i] % 7", f"(1 - i / {r.randrange(9, 200)} % 2 * 2) * {size}", f"(i % 3 - 1) * {size}", f"v[i] - {size}"])
            if op == "*":
                part = r.choice(["1", "(1 - i % 2 * 2)", "(1 + (i + 1) / n)", "(1 + i / 60 % 2)", "(v[i] / (v[i] + 1) + 1)"])
            lines.append(f"s{x} = s{x} {op} {part if op in '*' else '(' + part + ')'};")
            starts.append(r.choice(["0", "1", "v[3]", "-9", str(BIG), f"-{BIG}", str(BIG // 3), "from"]))
        if r.random() < 0.35:
            lines.append(r.choice([f"let q = 100 / (i - {r.randrange(n + 20)});", f"let q = v[i + {r.randrange(20)}];", f"assert(i != {r.randrange(n + 50)}, \"no such\");", f"let q = i * {BIG // r.randrange(1, n + 60)};"]))
        if r.random() < 0.3:
            lines.append(r.choice(["buffer_set(w, i, v[i] + 1);", "buffer_set(w, i, buffer_get(w, i) + v[i]);", "if i % 3 == 0 { buffer_set(w, i, i); }"]))
        r.shuffle(lines)
        lets = "".join(f"let mut s{x} = {start}; " for x, start in enumerate(starts))
        loop = f"let mut i = {r.choice(['0', '0', '1', 'from % 5'])};\n    while i < n {{\n        " + "\n        ".join(lines) + "\n        i += 1;\n    }"
        body = f"{lets}{loop}\n    println(i, {', '.join(f's{x}' for x in range(len(starts)))});"
        if r.random() < 0.25:
            body = "let work = || {\n    " + body + "\n    };\n    work();"
        fns.append(f"fn f{k}(v: &Vec<i64>, w: &mut Buffer<i64>, n: i64, from: i64) {{\n    {body}\n}}\n")
        calls.append(f"    f{k}(&v, &mut w, n, {r.randrange(-5, 50)});\n")
    return "mod std;\nuse std::vec::Vec;\n" + "".join(fns) + f"fn main() {{\n    let n = {n};\n    let mut v: Vec<i64> = Vec::new();\n    for i in 0..n {{ v.push(i * 7 % 101); }}\n    let mut w = buffer_filled(n, 5);\n" + "".join(calls) + "    let mut h = 0;\n    for i in 0..n { h = (h * 31 + buffer_get(w, i)) % 1000003; }\n    println(h);\n}\n"


def error(said):
    """An error and its place: only the interpreter shows the line of the program, and a sanitizer has its own to say."""
    lines = said.splitlines()
    return next((lines[i:i + 2] for i, line in enumerate(lines) if line.startswith("runtime error")), [])


def one(seed, tmp, plain):
    r = random.Random(seed)
    parallel = seed % 2 == 1
    text = (sums(r) if seed % 4 == 3 else loops(r)) if parallel else threads(r)
    src, exe = Path(tmp) / f"p{seed}.snru", Path(tmp) / f"p{seed}"
    src.write_text(text)
    want = subprocess.run([BIN, "run", "--interp", src], capture_output=True, text=True)
    if want.returncode == 1:
        return "rejected", want.stderr[:300] + "\n" + text
    build = [BIN, "build", src, "-o", exe] + (["--parallel"] if parallel else [])
    built = subprocess.run(build + ([] if plain else ["--cc-flags", "-fsanitize=thread -g"]), capture_output=True, text=True)
    if built.returncode:
        return "FAIL", "does not build: " + built.stderr[:800] + "\n" + text
    for _ in range(3 if plain else 1):
        got = subprocess.run([exe], capture_output=True, text=True, timeout=120, env={"SAANRU_THREADS": str(r.choice([2, 3, 4, 9])) if parallel else "4"})
        if "data race" in got.stderr:
            return "FAIL", got.stderr[:1500] + "\n" + text
        if (got.returncode, got.stdout) != (want.returncode, want.stdout) or parallel and error(got.stderr) != error(want.stderr):
            return "FAIL", f"wanted {want.stdout!r}\ngot {got.returncode} {got.stdout!r} {got.stderr[:500]}\n{text}"
    exe.unlink()
    return "parallel" if parallel else "threads", ""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=60)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--plain", action="store_true", help="without ThreadSanitizer: compare results only")
    args = ap.parse_args()
    seen = {}
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(6) as pool:
        seeds = range(args.seed, args.seed + args.runs)
        for seed, (what, text) in zip(seeds, pool.map(lambda s: one(s, tmp, args.plain), seeds)):
            if what == "FAIL":
                print(f"FAIL (seed {seed}): {text}")
                return 1
            if what == "rejected" and "rejected" not in seen:
                first = text
            seen[what] = seen.get(what, 0) + 1
    print(f"race fuzz: {args.runs} programs without a data race and with equal results; {seen}")
    if seen.get("rejected", 0) * 4 > args.runs:
        print("FAIL: too many programs do not compile, such as\n" + first)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
