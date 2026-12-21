#!/usr/bin/env python3
"""Random-program differential testing for Krait.

Generates random type-correct programs, runs each through the interpreter and
through the C backend, and requires identical output and exit status.

usage: python3 tests/fuzz.py [--runs N] [--seed S] [--keep]

Programs are built only from constructs that terminate and cannot trap:
counter-bounded loops, in-bounds indices, no division, small integers.
"""

import argparse
import os
import random
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "krait")

INT_LITERAL = [str(n) for n in range(0, 6)]


def expr(rng, names, depth=2):
    if depth <= 0 or rng.random() < 0.35:
        return rng.choice(names + INT_LITERAL)
    op = rng.choice(["+", "-", "*"])
    return "(%s %s %s)" % (expr(rng, names, depth - 1), op, expr(rng, names, depth - 1))


def gen_loop_body(rng, names, indent="        "):
    lines = []
    lines.append(indent + "acc = acc + %s;" % expr(rng, names))
    if rng.random() < 0.5:
        lines.append(indent + "if %s > %d {" % (expr(rng, names), rng.randint(0, 10)))
        lines.append(indent + "    acc = acc - %d;" % rng.randint(0, 3))
        lines.append(indent + "}")
    lines.append(indent + "arr[i %% 8] = arr[i %% 8] + %s;" % expr(rng, names))
    if rng.random() < 0.3:
        lines.append(indent + "arr[%d] = %s;" % (rng.randrange(8), expr(rng, names)))
    lines.append(indent + "i = i + 1;")
    return lines


def gen_struct_program(rng):
    """Struct + &mut reference + function call template."""
    lines = [
        "struct P {",
        "    a: i64,",
        "    b: i64,",
        "}",
        "",
        "fn bump(p: &mut P, d: i64) {",
        "    p.a = p.a + d;",
        "    p.b = p.b + p.a;",
        "}",
        "",
        "fn main() {",
        "    let mut p = P { a: %d, b: %d };" % (rng.randint(0, 4), rng.randint(0, 4)),
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(1, 5),
        "        bump(&mut p, %s);" % expr(rng, ["i"]),
        "        i = i + 1;",
        "    }",
        "    println(p.a);",
        "    println(p.b);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_program(rng):
    if rng.random() < 0.4:
        return gen_struct_program(rng)
    n = rng.randint(1, 6)
    lines = ["fn main() {"]
    lines.append("    let mut acc = %d;" % rng.randint(0, 5))
    lines.append("    let mut arr = [0; 8];")
    lines.append("    let mut i = 0;")
    lines.append("    while i < %d {" % n)
    lines += gen_loop_body(rng, ["acc", "i"])
    lines.append("    }")
    lines.append("    println(acc);")
    lines.append("    println(arr[%d]);" % rng.randrange(8))
    lines.append("    println(i);")
    lines.append("}")
    return "\n".join(lines) + "\n"


def run(cmd):
    p = subprocess.run(cmd, capture_output=True, text=True)
    return p.returncode, p.stdout


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=30)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--keep", action="store_true")
    args = ap.parse_args()

    if not os.path.exists(BIN):
        sys.exit("error: build first: cargo build --release")

    rng = random.Random(args.seed)
    tmpdir = tempfile.mkdtemp(prefix="krait-fuzz-")
    failures = 0
    clipped = 0

    for k in range(args.runs):
        src = gen_program(rng)
        path = os.path.join(tmpdir, "f%d.kr" % k)
        exe = os.path.join(tmpdir, "f%d" % k)
        with open(path, "w") as f:
            f.write(src)

        icode, iout = run([BIN, "run", path])
        # Integer arithmetic can overflow: both sides must agree on that too,
        # but a program that traps is less interesting, so count it separately.
        bcode, _ = run([BIN, "build", path, "-o", exe])
        if bcode != 0:
            print("BUILD FAILED for:\n" + src)
            failures += 1
            continue
        ccode, cout = run([exe])

        if icode == 2 or ccode == 2:
            clipped += 1
            if (icode == 2) != (ccode == 2):
                print("TRAP MISMATCH (interp %d, native %d) for:\n%s" % (icode, ccode, src))
                failures += 1
            continue
        if icode != ccode or iout != cout:
            print("MISMATCH (interp %d %r, native %d %r) for:\n%s" % (icode, iout, ccode, cout, src))
            failures += 1

    if not args.keep:
        for name in os.listdir(tmpdir):
            os.remove(os.path.join(tmpdir, name))
        os.rmdir(tmpdir)

    print("%d/%d programs agreed (%d trapped on overflow)" % (args.runs - failures, args.runs, clipped))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
