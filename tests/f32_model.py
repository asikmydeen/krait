#!/usr/bin/env python3
"""Random `f32` arithmetic, compared bit for bit with Python: every operation is
done in double precision and rounded once, which for + - * / is what IEEE 754
asks of single precision."""
import argparse
import os
import random
import struct
import subprocess
import sys
import tempfile

SAANRU = os.path.abspath("target/release/saanru")


def f32(x):
    try:
        return struct.unpack("f", struct.pack("f", x))[0]
    except OverflowError:
        return float("inf") if x > 0 else float("-inf")


def expression(rng, names, depth):
    """Text, and its value as a function of the variables."""
    if depth == 0 or rng.random() < 0.2:
        if rng.random() < 0.3:
            n = round(rng.uniform(0.001, 50), rng.randint(1, 6))
            return repr(n), lambda v, n=n: f32(n)
        x = rng.choice(names)
        return x, lambda v, x=x: v[x]
    if rng.random() < 0.15:
        t, f = operand(rng, names, depth - 1)
        return f"(-{t})", lambda v: -f(v)
    op = rng.choice("+-*/")
    (a, f), (b, g) = expression(rng, names, depth - 1), expression(rng, names, depth - 1)
    if "x" not in a + b:
        b, g = operand(rng, names, depth - 1)

    def run(v):
        x, y = f(v), g(v)
        if op == "/":
            return f32(x / y) if y else float("nan")
        return f32(x + y if op == "+" else x - y if op == "-" else x * y)

    return f"({a} {op} {b})", run


def operand(rng, names, depth):
    """One with a variable: literals alone make an f64."""
    while True:
        t, f = expression(rng, names, depth)
        if "x" in t:
            return t, f


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--runs", type=int, default=25)
    p.add_argument("--seed", type=int, default=1)
    a = p.parse_args()
    tested = 0
    for seed in range(a.seed, a.seed + a.runs):
        rng = random.Random(seed)
        lines, want = [], []
        lets = []
        v = {}
        for i in range(4):
            x = round(rng.uniform(-100, 100), 5) or 1.0
            v[f"x{i}"] = f32(x)
            lets.append(f"    let x{i}: f32 = {x};")
        for i in range(30):
            t, f = operand(rng, list(v), 4)
            y = f(v)
            if y != y or abs(y) > 1e12 or 0 < abs(y) < 1e-3:
                continue
            # Enough digits to tell any two f32 of this size apart.
            lines += [f"    let r{i}: f32 = {t};", f"    show(r{i});", f"    show(keep.at({t}));"]
            want += [f"{y * 2.0 ** 20:.6f} {y:.6f}"] * 2
        text = (
            "struct Keep { last: f32, all: [f32; 2] }\n"
            "impl Keep {\n    fn at(&mut self, x: f32) -> f32 {\n        self.last = x;\n        self.all[1] = self.last;\n        self.all[1]\n    }\n}\n"
            "fn show(x: f32) {\n    println(x as f64 * 1048576.0, x);\n}\n"
            "fn main() {\n    let mut keep = Keep { last: 0, all: [0, 0] };\n" + "\n".join(lets + lines) + "\n}\n"
        )
        with tempfile.NamedTemporaryFile("w", suffix=".snru") as f:
            f.write(text)
            f.flush()
            for how in ([], ["--interp"]):
                r = subprocess.run([SAANRU, "run", *how, f.name], capture_output=True, text=True)
                got = r.stdout.splitlines()
                if r.returncode or got != want:
                    print(text, file=sys.stderr)
                    bad = [(g, w) for g, w in zip(got, want) if g != w][:3]
                    sys.exit(f"FAIL seed {seed} {how}: exit {r.returncode} {bad}\n{r.stderr}")
        tested += len(want)
    print(f"f32 model: {tested} results have the bits Python gets")


main()
