#!/usr/bin/env python3
"""Soundness testing for facts that the prover carries across assignments.

Writes random functions of assignments, branches, shadowing and loops, with
random `ensures` and invariants. Whatever `saanru contracts` says is proved is
evaluated here, in Python, on the results of real runs.

usage: python3 tests/assign_fuzz.py [--runs N] [--seed S]
"""
import argparse
import json
import random
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"
VARS = ["a", "b", "x", "y"]


def linear(r, names):
    out = r.choice(names)
    for _ in range(r.randrange(3)):
        out += r.choice([" + ", " - "]) + r.choice(names + ["1", "2", "5"])
    return r.choice([out, out, out, f"0 - {r.choice(names)}", f"{r.choice(names)} * 2", str(r.randrange(9))])


def cond(r, names):
    return f"{r.choice(names)} {r.choice(['<', '<=', '>', '>=', '==', '!='])} {r.choice(names + ['0', '3'])}"


def block(r, depth, pad):
    out = []
    for _ in range(r.randrange(1, 4)):
        kind = r.random()
        v = r.choice(["x", "y"])
        if kind < 0.6:
            out.append(f"{pad}{v} = {linear(r, VARS)};")
        elif kind < 0.68:
            out.append(f"{pad}bump(&mut {v});")
        elif kind < 0.75:
            out.append(f"{pad}{{ let {r.choice(VARS)} = {linear(r, VARS)}; {v} = {linear(r, VARS)}; }}")
        elif depth:
            out.append(f"{pad}if {cond(r, VARS)} {{")
            out += block(r, depth - 1, pad + "    ")
            if r.random() < 0.5:
                out.append(pad + "} else {")
                out += block(r, depth - 1, pad + "    ")
            out.append(pad + "}")
    return out


def loop(r):
    step = r.choice([1, 1, 1, 2])
    up = r.random() < 0.6
    first, last = ("0", "a") if up else ("a", "0")
    lines = [f"    x = {first};", f"    y = {r.choice(['0', 'b', 'x', 'a'])};",
             f"    while x {'<' if up else '>'} {last}"]
    pool = ["x <= a", "x >= 0", "y >= 0", "y == x", "x + y == a", "y - x == b", "y <= x", "y == b + x", "x < a", "y >= b"]
    lines += [f"        invariant {{ {i} }}" for i in r.sample(pool, r.randrange(0, 3))]
    lines.append("    {")
    lines.append(f"        x {'+' if up else '-'}= {step};")
    if r.random() < 0.8:
        lines.append(f"        y = {r.choice(['y + 1', 'y - 1', '1 + y', 'x', 'y + 2', 'a - x'])};")
    if r.random() < 0.3:
        lines.append(f"        if {cond(r, VARS)} {{ {r.choice(['break', 'break', 'y = y + 1'])}; }}")
    return lines + ["    }"]


def function(r):
    body = [f"    let mut x = {linear(r, ['a', 'b'])};", f"    let mut y = {linear(r, ['a', 'b', 'x'])};"]
    if r.random() < 0.5:
        body += loop(r)
    if len(body) == 2 or r.random() < 0.4:
        body += block(r, 2, "    ")
    ensures = []
    for _ in range(6):
        right = r.choice(["a", "b", "a + b", "a - b", "0", "a + 1", "a * 2", "b - 1", "0 - a"])
        ensures.append(f"result {r.choice(['==', '<=', '>=', '<', '>'])} {right}")
    requires = r.sample(["a >= 0", "b >= 0", "a <= b", "a < b", "b <= 20", "a == b"], r.randrange(0, 3))
    text = "fn bump(v: &mut i64) { v = v + 3; }\nfn f(a: i64, b: i64) -> i64\n"
    text += "".join(f"    requires {{ {q} }}\n" for q in requires) + "".join(f"    ensures {{ {e} }}\n" for e in ensures)
    text += "{\n" + "\n".join(body) + f"\n    {r.choice(['x', 'y', 'x + y', 'x - y'])}\n}}\n"
    test = " && ".join(requires) or "true"
    text += f"fn main() {{\n    for a in -5..12 {{ for b in -5..12 {{ if {test} {{ println(a, b, f(a, b)); }} }} }}\n}}\n"
    return text


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=300)
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()
    tested = loops = 0
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "f.snru"
        for seed in range(args.seed, args.seed + args.runs):
            text = function(random.Random(seed))
            path.write_text(text)
            rep = subprocess.run([BIN, "contracts", "--json", path], capture_output=True, text=True)
            facts = [json.loads(line) for line in rep.stdout.splitlines() if line.startswith("{")]
            proved = [f["text"] for f in facts if f.get("kind") == "ensures" and f.get("status") == "proved"]
            if not proved:
                continue
            # A run that goes on for ever or overflows still shows its first results.
            try:
                run = subprocess.run([BIN, "run", "--interp", "--no-check", path], capture_output=True, text=True, timeout=5).stdout
            except subprocess.TimeoutExpired as e:
                run = (e.stdout or b"").decode()
            for line in run.splitlines()[:-1]:
                a, b, result = map(int, line.split())
                for clause in proved:
                    if not eval(clause, {}, {"a": a, "b": b, "result": result}):
                        print(f"UNSOUND (seed {seed}): `{clause}` is proved, but f({a}, {b}) is {result}\n{text}")
                        return 1
            tested += len(proved)
            loops += "while" in text
    print(f"assign_fuzz: {args.runs} functions, {tested} proved clauses hold in every run; {loops} of the functions loop")
    if tested < args.runs // 10 or not loops:
        print("FAIL: too few were proved to test anything")
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
