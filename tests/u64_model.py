#!/usr/bin/env python3
"""Random `u64` arithmetic, also with other integers, against Python's exact numbers:
the interpreter and native code print the same values and trap in the same places, and
no check that was proved is one that fails."""
import argparse
import json
import os
import random
import subprocess
import sys
import tempfile

SAANRU = os.path.abspath("target/release/saanru")
BITS = {"u8": (0, 8), "i32": (1, 32), "i64": (1, 64), "u64": (0, 64)}
EDGES = [0, 1, 2, 3, 7, 63, 64, 255, 2**31, 2**32 - 1, 2**32, 2**53 + 1, 2**63 - 1, 2**63, 2**63 + 1, 2**64 - 2, 2**64 - 1]


class Trap(Exception):
    pass


def limits(t):
    signed, bits = BITS[t]
    return (-(2 ** (bits - 1)), 2 ** (bits - 1) - 1) if signed else (0, 2**bits - 1)


def wrap(n, t):
    lo, _ = limits(t)
    return (n - lo) % 2 ** BITS[t][1] + lo


def fit(n, t):
    lo, hi = limits(t)
    if not lo <= n <= hi:
        raise Trap
    return n


def value(rng, t):
    lo, hi = limits(t)
    n = rng.choice(EDGES) if rng.random() < 0.7 else rng.getrandbits(rng.randint(1, 64))
    n = -n if lo < 0 and rng.random() < 0.4 else n
    return n if lo <= n <= hi else rng.randint(0, 100)


def join(a, b):
    if a == b:
        return a
    for t in ("u8", "i32", "u64"):
        if all(limits(t)[0] <= limits(x)[0] and limits(x)[1] <= limits(t)[1] for x in (a, b)):
            return t
    return "i64"


def toward_zero(x, y):
    q = abs(x) // abs(y)
    return q if (x < 0) == (y < 0) else -q


class Fn:
    def __init__(self, rng):
        self.rng = rng
        self.vars = [(n, rng.choice(["u64", "u64", "u64", "i64", "u8", "i32"])) for n in "abcd"]
        self.vars[0] = ("a", "u64")

    def expr(self, depth):
        """Text, type, and the value as a function of the variables."""
        rng = self.rng
        if depth == 0 or rng.random() < 0.15:
            if rng.random() < 0.3:
                n = value(rng, "u64")
                return f"({n} as u64)", "u64", lambda v: n
            n, t = rng.choice(self.vars)
            return n, t, lambda v: v[n]
        a, t, f = self.expr(depth - 1)
        kind = rng.random()
        if kind < 0.15:
            to = rng.choice(list(BITS))
            return f"({a} as {to})", to, lambda v: wrap(f(v), to)
        if kind < 0.2:
            return f"(-{a})", t, lambda v: fit(-f(v), t)
        if kind < 0.4 and t == "u64":
            # A literal takes the type of the other side. Adding 2^63 traps unless
            # the value fits an `i64`, which not every `u64` does.
            n = rng.choice([1, 2, 3, 10, 2**63, 2**63, 2**63 - 1, 2**64 - 1, -1, -3])
            op = "+" if n == 2**63 else rng.choice("+-*/%" if n < 0 else "+-*/%&|^")
            return f"({a} {op} {n})", t, lambda v: self.apply(op, f(v), n, t)
        b, u, g = self.expr(depth - 1)
        to = join(t, u)
        mixed = "u64" in (t, u) and to != "u64"
        if kind < 0.5 and not mixed:
            what = rng.choice(["min", "max"])
            return f"{what}({a}, {b})", to, lambda v: (min if what == "min" else max)(f(v), g(v))
        if kind < 0.65:
            op = rng.choice(["<<", ">>"])
            return f"({a} {op} {b})", t, lambda v: self.apply(op, f(v), g(v), t)
        if kind < 0.75:
            op = rng.choice(["<", "<=", ">", ">="] + (["==", "!="] if t == u else []))
            rel = {"<": lambda x, y: x < y, "<=": lambda x, y: x <= y, ">": lambda x, y: x > y, ">=": lambda x, y: x >= y, "==": lambda x, y: x == y, "!=": lambda x, y: x != y}[op]
            one, w, h = self.expr(depth - 1)
            return f"(if {a} {op} {b} {{ {one} }} else {{ (1 as {w}) }})", w, lambda v: h(v) if rel(f(v), g(v)) else 1
        op = rng.choice("+-*/%" if mixed else "+-*/%&|^")
        return f"({a} {op} {b})", to, lambda v: self.apply(op, f(v), g(v), to)

    def probe(self):
        """One operation whose result may be above `i64::MAX`, and a step that traps
        if it is: a proof that forgets those values is wrong here."""
        rng = self.rng
        op = rng.choice(["/", "/", "%", ">>", "<<", "&", "|", "^", "min", "max", "mixed"])
        b, u = rng.choice([v for v in self.vars if (v[1] == "i64") == (op == "mixed")])
        if op == "mixed":
            return f"(a / {b})", "i64", lambda v: self.apply("/", v["a"], v[b], "i64")
        if op in ("min", "max"):
            first, f = f"{op}(a, {b})", lambda v: (min if op == "min" else max)(v["a"], v[b])
        else:
            first, f = f"(a {op} {b})", lambda v: self.apply(op, v["a"], v[b], "u64")
        return f"({first} + {2**63})", "u64", lambda v: self.apply("+", f(v), 2**63, "u64")

    @staticmethod
    def apply(op, x, y, t):
        if op in "/%" and y == 0 or op in ("<<", ">>") and not 0 <= y <= 63:
            raise Trap
        if op == "<<":
            # The bits that leave the 64 are gone; the rest has to fit.
            return fit(wrap(x << y, "u64" if t == "u64" else "i64"), t)
        r = {
            "+": lambda: x + y, "-": lambda: x - y, "*": lambda: x * y, "/": lambda: toward_zero(x, y),
            "%": lambda: x - y * toward_zero(x, y), "&": lambda: x & y, "|": lambda: x | y, "^": lambda: x ^ y, ">>": lambda: x >> y,
        }[op]()
        if op == "%" and x == -(2**63) and y == -1:
            raise Trap
        # `u8` and `i32` are computed in 64 bits before they have to fit.
        return fit(r, t)


def function(rng, i):
    fn = Fn(rng)
    probes = rng.random() < 0.3
    if probes:
        fn.vars = [("a", "u64"), ("b", "u64"), ("c", "i64"), ("d", "u64")]
    args = {n: value(rng, t) for n, t in fn.vars}
    clauses = []
    for n, t in fn.vars:
        if rng.random() < 0.4:
            lo, hi = limits(t)
            clauses.append(f"{n} <= {min(hi, args[n] + rng.choice([0, 1, 100, 2**40]))}")
        if rng.random() < 0.5:
            clauses.append(f"{n} >= {max(limits(t)[0], args[n] - rng.choice([0, 1, 100]))}")
    lines, steps = [], []
    for k in range(rng.randint(1, 3)):
        text, t, f = fn.probe() if probes and k == 0 else fn.expr(rng.randint(1, 3))
        lines.append(f"    let x{k}: {t} = {text};\n")
        steps.append((f"x{k}", f))
        fn.vars.append((f"x{k}", t))
    ret = fn.vars[-1][1]
    params = ", ".join(f"{n}: {t}" for n, t in fn.vars[:4])
    needs = f" requires {{ {' && '.join(clauses)} }}" if clauses else ""
    text = f"fn f{i}({params}) -> {ret}{needs} {{\n{''.join(lines)}    return x{len(steps) - 1};\n}}\n"
    call = f"f{i}({', '.join(f'({args[n]}) as {t}' if t == 'u64' else str(args[n]) for n, t in fn.vars[:4])})"
    try:
        for name, f in steps:
            args[name] = f(args)
        return text, call, args[name], ret
    except Trap:
        return text, call, None, ret


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--runs", type=int, default=25)
    p.add_argument("--seed", type=int, default=1)
    a = p.parse_args()
    values = traps = 0
    with tempfile.TemporaryDirectory() as tmp:
        src = os.path.join(tmp, "m.snru")
        for seed in range(a.seed, a.seed + a.runs):
            rng = random.Random(seed)
            text, want = "", {}
            for i in range(40):
                f, call, v, t = function(rng, i)
                n = f"({v} as u64)" if t == "u64" and v is not None else v
                check = f"{call};" if v is None else f'let r = {call}; println(r); assert(r == {n}, "value");'
                text += f"{f}fn test_{i}() {{ {check} }}\n"
                want[f"test_{i}"] = v
            with open(src, "w") as out:
                out.write(text + "fn main() {}\n")
            for mode in ([], ["--interp"]):
                r = subprocess.run([SAANRU, "test", src, "--json", *mode], capture_output=True, text=True)
                got = {}
                for line in (r.stdout + "\n" + r.stderr).split("\n"):
                    if line.startswith("{") and "test" in (d := json.loads(line)):
                        got[d["test"]] = line
                for name, v in want.items():
                    line = got.get(name, "no result")
                    passed = '"status":"ok"' in line
                    trapped = "E_RUNTIME_OVERFLOW" in line or "E_RUNTIME_DIV" in line
                    if passed != (v is not None) or trapped != (v is None) or "wrong proof" in line:
                        keep = os.path.join(tempfile.gettempdir(), f"u64_{seed}.snru")
                        with open(keep, "w") as out:
                            out.write(text)
                        print(f"seed {seed} {mode}: {name} should {'trap' if v is None else f'give {v}'}: {line}\n{r.stderr[:500]}\nThe program is {keep}")
                        sys.exit(1)
            traps += sum(v is None for v in want.values())
            values += sum(v is not None for v in want.values())
    print(f"u64 model: {values} values and {traps} traps are the ones Python predicts")


main()
