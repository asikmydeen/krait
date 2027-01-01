#!/usr/bin/env python3
"""Floats as text, compared with Python: what a text reads as, the shortest text of a
number and the one with some decimals. Random bits, short decimals, powers of two and
their neighbours, halves that round to even, numbers near the limits, texts of more than
1,000 digits, and texts that are no numbers."""
import argparse
import math
import os
import random
import re
import struct
import subprocess
import sys
import tempfile
from fractions import Fraction

SAANRU = os.path.abspath("target/release/saanru")
NUMBER = re.compile(r"-?(\d+\.?\d*|\.\d+)([eE][+-]?\d+)?")
PROGRAM = """mod std;
use std::result::Maybe;

// Each line is a number of decimals, a space and a text.
fn main() {
    for line in stdin_read_all().split("\\n") {
        let at = line.find(" ");
        if at < 0 { return; }
        let text = line.slice(at + 1, line.len());
        match text.try_to_float() {
            Maybe::Yes(x) => println(float_shortest(x), float_to_str(x, line.slice(0, at).to_int()), float_shortest(text.to_float()), x),
            Maybe::No => println("no"),
        }
    }
}
"""


def shortest(x):
    """`repr` in the form that Saanru has."""
    if math.isinf(x):
        return "inf" if x > 0 else "-inf"
    sign = "-" if math.copysign(1, x) < 0 else ""
    digits, e = re.fullmatch(r"-?([\d.]+)(?:e([+-]\d+))?", repr(x)).groups()
    whole, _, part = digits.partition(".")
    e = int(e or 0) + len(whole) - 1
    digits = whole + part
    e -= len(digits) - len(digits.lstrip("0")) if digits.strip("0") else 0
    digits = digits.strip("0") or "0"
    e = e if digits != "0" else 0
    if not -4 <= e <= 15:
        return sign + digits[0] + ("." + digits[1:] if len(digits) > 1 else "") + f"e{e}"
    if e < 0:
        return sign + "0." + "0" * (-e - 1) + digits
    digits = digits.ljust(e + 1, "0")
    return sign + digits[: e + 1] + ("." + digits[e + 1:] if len(digits) > e + 1 else "")


def text(rng):
    kind = rng.randrange(14)
    if kind < 3:
        return repr(struct.unpack("d", struct.pack("Q", rng.getrandbits(64)))[0])
    if kind == 3:
        return f"{rng.uniform(-1000, 1000):.{rng.randint(0, 9)}f}"
    if kind == 4:
        x = 2.0 ** rng.randint(-1074, 1023)
        return repr(rng.choice([x, math.nextafter(x, 0), math.nextafter(x, math.inf)]) * rng.choice([1, -1]))
    if kind == 5:   # halves of the last decimal
        return repr(rng.randint(-10**6, 10**6) / 2 ** rng.randint(1, 8))
    if kind == 6:   # between two 17-digit decimals, both as close
        return f"{2**50 + rng.randint(0, 2**49)}.{rng.choice(['25', '75', '5'])}"
    if kind == 7:
        return repr(rng.randint(1, 2**12) * 5e-324) if rng.random() < 0.5 else repr(rng.uniform(1.7e308, 1.7976931348623157e308))
    if kind in (8, 12):   # the middle of two floats, all of it or the first digits, and just above
        x = math.ldexp(rng.random(), rng.randint(-30, 30) if kind == 8 else rng.randint(-1080, 1023))
        middle = (Fraction(x) + Fraction(math.nextafter(x, math.inf))) / 2
        k = middle.denominator.bit_length() - 1
        digits = str(middle.numerator * 5**k)
        kept = digits[: rng.choice([len(digits), rng.randint(1, len(digits)), rng.randint(17, 40)])]
        more = rng.choice(["", "0" * rng.randint(0, 900), "0" * rng.randint(0, 900) + "1"])
        return f"{kept[0]}.{kept[1:]}{more}e{len(digits) - k - 1}"
    if kind == 13:   # the `strtod` of macOS 27 ends the process with a few of these
        n = rng.randint(20, 900)
        return f"{rng.choice(['9' * n, ''.join(rng.choices('0123456789', k=n))])}e{rng.randint(-340, 310) - n}"
    if kind == 9:
        zeros = "0" * rng.randint(0, 400)
        return rng.choice([f"0.{zeros}7e{len(zeros)}", f"7{zeros}e-{len(zeros)}", f"{zeros}7.{zeros}e5", "1e99999999999999999999", "-1e-99999999999999999999", "0e999999"])
    if kind == 10:
        parts = [rng.choice(["", "-", "+", "--"]), rng.choice(["", "0", "12", "007"]), rng.choice(["", ".", ".5", ".25", ".."]), rng.choice(["", "e5", "E-3", "e", "e+", "e+07", "e1.5"])]
        return "".join(parts)
    return rng.choice(["inf", "nan", "-inf", "Infinity", "0x1p3", "1_000", "1 2", " 1", "1 ", "", "abc", "1f", "½", "١", "1,5"])


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--runs", type=int, default=2000, help="number of texts")
    p.add_argument("--seed", type=int, default=1)
    a = p.parse_args()
    rng = random.Random(a.seed)
    lines, want, read = [], [], 0
    for _ in range(a.runs):
        t, decimals = text(rng), rng.choice([0, 1, 2, 3, 6, 17, 100])
        lines.append(f"{decimals} {t}\n")
        if not NUMBER.fullmatch(t) or not t.isascii():
            want.append("no")
            continue
        x = float(t)
        want.append(f"{shortest(x)} {x:.{decimals}f} {shortest(x)} {x:.6f}")
        read += 1
    with tempfile.NamedTemporaryFile("w", suffix=".snru") as f:
        f.write(PROGRAM)
        f.flush()
        for how in ([], ["--interp"]):
            r = subprocess.run([SAANRU, "run", *how, f.name], input="".join(lines), capture_output=True, text=True)
            got = r.stdout.splitlines()
            if r.returncode or got != want:
                for line, w, g in zip(lines, want, got + [""] * len(want)):
                    if w != g:
                        print(f"FAIL (float model, seed {a.seed}) {how} {line[:300]!r}\nwant {w[:400]}\ngot  {g[:400]}\n{r.stderr[:500]}")
                        return 1
                print(f"FAIL (float model, seed {a.seed}) {how}: status {r.returncode} {r.stderr[:500]}")
                return 1
    print(f"float model: {read} numbers and {a.runs - read} other texts read and print as Python says")
    return 0


if __name__ == "__main__":
    sys.exit(main())
