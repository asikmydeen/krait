#!/usr/bin/env python3
"""Compares `std::vec::Vec` with a Python list.

The two backends agreeing does not show that either is right, so this predicts
the output of random programs without running Krait: every value printed, and
the place and message of the error that ends some of them.
"""
import argparse
import random
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/krait"
LIMITS = {
    "i8": (-(2**7), 2**7 - 1), "i16": (-(2**15), 2**15 - 1), "i32": (-(2**31), 2**31 - 1), "i64": (-(2**63), 2**63 - 1),
    "u8": (0, 2**8 - 1), "u16": (0, 2**16 - 1), "u32": (0, 2**32 - 1),
}


class Case:
    def __init__(self, rng):
        self.rng = rng
        self.type = rng.choice([*LIMITS, "String", "Pair"])
        self.lines = []
        self.out = []
        self.error = None
        self.model = []

    def value(self):
        """(source, printed) of a value of the element type."""
        r = self.rng
        if self.type == "String":
            text = "".join(r.choice("ab z") for _ in range(r.randrange(0, 6)))
            return f'str_from("{text}")', text
        if self.type == "Pair":
            a, b = r.choice(LIMITS["u8"]), r.randrange(-9, 9)
            return f"Pair {{ a: {a}, b: {b} }}", f"{a}:{b}"
        lo, hi = LIMITS[self.type]
        n = r.choice([lo + (self.type == "i64"), hi, 0, 1, r.randrange(max(lo, -99), min(hi, 99))])
        return str(n), str(n)

    def show(self, place):
        return f'println(format("{{}}:{{}}", [int_to_str({place}.a as i64), int_to_str({place}.b)]));' if self.type == "Pair" else f"println({place});"

    def emit(self, code, *printed):
        self.lines.append(code)
        self.out += [str(p) for p in printed]

    def fail(self, code, index):
        self.lines.append(code)
        self.error = f"index {index} out of bounds for Vec of length {len(self.model)}"

    def step(self):
        r, m = self.rng, self.model
        src, val = self.value()
        op = r.choice(["push"] * 6 + ["pop", "remove", "set", "assign", "get", "read", "len", "clear", "slice", "extend", "copy", "each", "bad", "try"])
        if op == "push":
            self.emit(f"v.push({src});")
            m.append(val)
        elif op == "len":
            self.emit("println(v.len(), v.is_empty());", f"{len(m)} {'false' if m else 'true'}")
        elif op == "clear" and r.random() < 0.4:
            self.emit("v.clear();")
            m.clear()
        elif op == "each":
            i = "i" + str(len(self.lines))
            self.emit(f"for {i} in 0..v.len() {{ let x = v[{i}]; {self.show('x')} }}", *m)
        elif op == "slice" and m:
            a = r.randrange(len(m) + 1)
            b = r.randrange(a, len(m) + 1)
            self.emit(f"v = v.slice({a}, {b});")
            self.model = m[a:b]
        elif op == "extend" and len(m) < 40:
            a = r.randrange(len(m) + 1)
            self.emit(f"let more{len(self.lines)} = v.slice({a}, v.len());")
            self.emit(f"v.extend(&more{len(self.lines) - 1});")
            m += m[a:]
        elif op == "try":
            i = r.choice([-1, 0, len(m) - 1, len(m), len(m) + 7])
            here = 0 <= i < len(m)
            get, got = (f"v.try_get({i})", m[i] if here else "none") if r.random() < 0.5 else ("v.try_pop()", m.pop() if m else "none")
            self.emit(f"match {get} {{ std::result::Maybe::Yes(x) => {{ {self.show('x')} }} std::result::Maybe::No => {{ println(\"none\"); }} }}", got)
        elif op == "bad" and r.random() < 0.3:
            i = r.choice([-1, len(m), len(m) + 1, len(m) + 1000, 2**62])
            code = r.choice([f"v[{i}] = {src};", f"v.set({i}, {src});", f"let bad = v.get({i});", f"let bad = v[{i}];", f"let bad = v.remove({i});"])
            if not m and r.random() < 0.5:
                i, code = -1, "let bad = v.pop();"
            self.fail(code, i)
        elif m:
            i = r.randrange(len(m))
            if op in ("pop", "remove"):
                self.emit(f"let x{len(self.lines)} = v.{'pop()' if op == 'pop' else f'remove({i})'};")
                self.emit(self.show(f"x{len(self.lines) - 1}"), m.pop() if op == "pop" else m.pop(i))
            elif op in ("set", "assign"):
                self.emit(f"v.set({i}, {src});" if op == "set" else f"v[{i}] = {src};")
                m[i] = val
            elif op in ("get", "read"):
                name = f"x{len(self.lines)}"
                self.emit(f"let {name} = {f'v.get({i})' if op == 'get' else f'v[{i}]'};")
                self.emit(self.show(name), m[i])

    def program(self):
        src, _ = self.value()
        make = self.rng.choice([f"std::vec::empty<{self.type}>()", f"std::vec::new<{self.type}>({self.rng.randrange(0, 9)}, {src})"])
        for _ in range(self.rng.randrange(5, 60)):
            self.step()
            if self.error:
                break
        body = "\n    ".join(self.lines)
        return f"mod std;\n\nstruct Pair {{ a: u8, b: i64 }}\n\nfn main() {{\n    let mut v = {make};\n    {body}\n    println(v.len());\n}}\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=150)
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()
    failed = trapped = 0
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "case.kr"
        for seed in range(args.seed, args.seed + args.runs):
            case = Case(random.Random(seed))
            path.write_text(case.program())
            want = "\n".join(case.out + ([] if case.error else [str(len(case.model))])) + "\n"
            trapped += case.error is not None
            for how in ([], ["--interp"]):
                r = subprocess.run([str(BIN), "run", str(path), *how], capture_output=True, text=True, timeout=60)
                got = r.stdout if r.stdout or not want.strip() else "\n"
                ok = (r.returncode, got if want.strip() else "") == (2 if case.error else 0, want if want.strip() else "")
                if not ok or (case.error or "") not in r.stderr:
                    failed += 1
                    print(f"FAIL (vec model) seed {seed} {' '.join(how) or 'native'}: exit {r.returncode}, {r.stderr[:300]}")
                    print(f"  wanted {want[-200:]!r} {case.error}\n  got    {r.stdout[-200:]!r}\n{path.read_text()}")
                    if failed > 2:
                        return 1
    print(f"vec model: {args.runs - failed}/{args.runs} programs behaved like a list ({trapped} stopped with the predicted error)")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
