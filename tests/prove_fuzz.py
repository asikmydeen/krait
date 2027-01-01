#!/usr/bin/env python3
"""Random-program soundness testing for Saanru's static contract prover.

For each generated program:
  1. write a small function with a `requires` and an `ensures` clause,
  2. ask `saanru contracts --json` which clauses are reported as proved,
  3. compile and run the program on many random inputs that satisfy `requires`,
  4. if a clause reported as PROVED is violated at run time, the prover is
     unsound: print the program and the diagnostics and fail.

A clause that is merely runtime-checked may of course be violated; that is not
a prover bug.

usage: python3 tests/prove_fuzz.py [--runs N] [--seed S]
"""

import argparse
import json
import os
import random
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "saanru")

ATOMS = ["a", "b", "0", "1", "2", "3", "5", "7"]


def gen_expr(rng, depth=2):
    if depth <= 0 or rng.random() < 0.4:
        return rng.choice(ATOMS)
    op = rng.choice(["+", "-", "*"])
    return "(%s %s %s)" % (gen_expr(rng, depth - 1), op, gen_expr(rng, depth - 1))


def gen_cond(rng):
    roll = rng.random()
    if roll < 0.4:
        return "%s %s %d" % (rng.choice(["a", "b"]), rng.choice([">=", "<=", ">", "<", "==", "!="]), rng.randint(0, 20))
    if roll < 0.7:
        return "a + b %s %d" % (rng.choice([">=", "<=", "=="]), rng.randint(0, 30))
    return "%s %s %d" % (gen_expr(rng, 1), rng.choice([">=", "<="]), rng.randint(0, 20))


def gen_program(rng):
    """Generates a function whose body and contract are correlated most of the
    time (so the prover has something to prove) and random otherwise (so it
    meets odd clauses it must not prove)."""
    shape = rng.randrange(9)
    k = rng.randint(1, 5)

    if shape == 0:
        req = "a >= 0 && b >= 0"
        body = ["    return a + b;"]
        good = ["result >= a", "result >= b", "result >= 0", "result == a + b", "result >= a + b"]
    elif shape == 1:
        req = "true"
        body = ["    if a > b {", "        return a;", "    }", "    return b;"]
        good = ["result >= a", "result >= b", "result >= 0", "result == a"]
    elif shape == 2:
        req = "true"
        body = ["    if a < 0 {", "        return -a;", "    }", "    return a;"]
        good = ["result >= 0", "result == a"]
    elif shape == 3:
        req = "a >= 0"
        body = ["    return a + %d;" % k]
        good = ["result >= %d" % k, "result >= a", "result == a + %d" % k]
    elif shape == 4:
        req = "a >= 0 && b >= 0"
        body = [
            "    if a > b {",
            "        return a - b;",
            "    }",
            "    return b - a;",
        ]
        good = ["result >= 0", "result >= a - b"]
    elif shape == 5:
        req = "a >= 0 && b >= 0"
        body = ["    return a * b;"]
        good = ["result >= 0", "result == a * b"]
    elif shape == 6:
        req = "true"
        body = ["    return a * a;"]
        good = ["result >= 0", "result == a * a"]
    elif shape == 7:
        req = "a >= 0"
        body = ["    return (a + %d) * (a + %d);" % (k, k)]
        good = ["result >= 0"]
    else:
        req = rng.choice(REQUIRES_POOL)
        body = gen_body(rng)
        good = []

    bad = rng.choice(ENSURES_POOL)
    if good and rng.random() < 0.7:
        ens = rng.choice(good)
    else:
        ens = bad

    lines = [
        "fn f(a: i64, b: i64) -> i64",
        "    requires { %s }" % req,
        "    ensures { %s }" % ens,
        "{",
    ]
    lines += body
    lines += [
        "}",
        "",
        "fn main() {",
        "    let mut total = 0;",
        "    let mut i = 0;",
        "    while i < 2000 {",
        "        let a = rand_i64(-20, 40);",
        "        let b = rand_i64(-20, 40);",
        "        if %s {" % req,
        "            let r = f(a, b);",
        "            total = total + r;",
        "        }",
        "        i = i + 1;",
        "    }",
        "    println(total);",
        "}",
    ]
    return "\n".join(lines) + "\n", req, ens


REQUIRES_POOL = [
    "a >= 0",
    "b >= 0",
    "a <= 20",
    "a == b",
    "a >= 1 && a <= 20",
    "b > 0",
    "a + b >= 0",
]

ENSURES_POOL = [
    "result >= 0",
    "result >= a",
    "result <= a + 10",
    "result == a + b",
    "result == a * 2",
    "result >= a + b",
    "result != 0",
    "result > b",
    "result <= 1000000",
    "result == a - b",
    "result >= b",
]


def gen_body(rng):
    if rng.random() < 0.6:
        return [
            "    if %s {" % gen_cond(rng),
            "        return %s;" % gen_expr(rng),
            "    }",
            "    return %s;" % gen_expr(rng),
        ]
    return ["    return %s;" % gen_expr(rng)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=20)
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()

    if not os.path.exists(BIN):
        sys.exit("error: build first: cargo build --release")

    rng = random.Random(args.seed)
    tmpdir = tempfile.mkdtemp(prefix="saanru-prove-fuzz-")
    unsound = 0
    proved_count = 0

    for k in range(args.runs):
        src, req, ens = gen_program(rng)
        path = os.path.join(tmpdir, "p%d.snru" % k)
        exe = os.path.join(tmpdir, "p%d" % k)
        with open(path, "w") as f:
            f.write(src)

        rep = subprocess.run([BIN, "contracts", "--json", path], capture_output=True, text=True)
        proved_ensures = []
        for line in rep.stdout.splitlines():
            line = line.strip()
            if not line:
                continue
            try:
                obj = json.loads(line)
            except json.JSONDecodeError:
                continue
            if obj.get("kind") == "ensures" and obj.get("status") == "proved":
                proved_ensures.append(obj)
        if not proved_ensures:
            continue
        proved_count += len(proved_ensures)

        b = subprocess.run([BIN, "build", path, "-o", exe], capture_output=True, text=True)
        if b.returncode != 0:
            print("BUILD FAILED for:\n" + src + b.stderr[:800])
            unsound += 1
            continue

        for attempt in range(3):
            run = subprocess.run([exe], capture_output=True, text=True)
            if run.returncode == 2 and "contract" in run.stderr and "ensures" in run.stderr:
                print("UNSOUND PROOF: a proved ensures was violated")
                print("source:\n" + src)
                print("contracts report:")
                for obj in proved_ensures:
                    print("  " + json.dumps(obj))
                print("runtime stderr:\n" + run.stderr)
                unsound += 1
                break
            if run.returncode != 0:
                # Other runtime traps (overflow) are not prover failures.
                break

    for name in os.listdir(tmpdir):
        os.remove(os.path.join(tmpdir, name))
    os.rmdir(tmpdir)

    print("prove_fuzz: %d programs, %d proved ensures clauses tested, %d unsound proofs" % (args.runs, proved_count, unsound))
    return 1 if unsound else 0


if __name__ == "__main__":
    sys.exit(main())
