#!/usr/bin/env python3
"""Tests proofs about what data contains (src/proof.rs, src/logic.rs) on random programs.

Each program has random functions over trees and random code that builds, changes and
copies trees, with claims about them: many true, many almost. Claims that are not
proved are taken out until all that are left count as proved. Then everything runs in
the interpreter, which checks each claim, on many trees. A claim that fails was
proved wrongly. The evidence must hold on its own as well.

usage: python3 tests/data_fuzz.py [--runs N] [--seed S] [--bin saanru] [--keep]
"""
import argparse
import json
import random
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target/release/saanru"
sys.path.insert(0, str(ROOT / "tools"))
import check_evidence  # noqa: E402

TYPES = """enum T { L, U(i64, T), N(T, i64, T) }
struct P { t: T, n: i64, b: bool }
enum W { One(P), Two(T, bool), No }
"""
FIXED = """fn cut(p: &mut P) { p.t = T::L; }
fn bump(p: &mut P) { p.n = p.n + 1; }
fn swap_in(p: &mut P, t: T) { p.t = t; }
fn off(t: &mut T) { t = T::L; }
"""


class Gen:
    def __init__(self, r):
        self.r = r
        self.names = 0
        self.ints = {}  # name -> (takes k, body for each variant)
        self.bools = {}
        self.datas = {}

    def pick(self, *xs):
        return self.r.choice(xs)

    def small(self):
        return str(self.r.randint(0, 3))

    # --- functions a proof may follow

    def combine(self, parts):
        """An expression over all or some of `parts`."""
        r = self.r
        e = r.choice(parts)
        for p in r.sample(parts, r.randint(0, len(parts))):
            k = r.random()
            if k < 0.5:
                e = f"{e} + {p}"
            elif k < 0.6:
                e = f"{e} - {p}"
            elif k < 0.75:
                e = f"max({e}, {p})"
            elif k < 0.85:
                e = f"min({e}, {p})"
            elif k < 0.9:
                e = f"abs({p}) + {e}"
            else:
                e = f"(if {e} {self.pick('<', '==', '>=')} {p} {{ {p} }} else {{ {e} }})"
        return f"{e} + 1" if r.random() < 0.4 else e

    def define(self):
        out = []
        for i in range(self.r.randint(1, 3)):
            n, takes = f"f{i}", self.r.random() < 0.3
            k = ", k" if takes else ""
            # Sometimes by way of an earlier one, or of its sibling.
            other = [f"{m}(&a{', x' if t else ''})" for m, (t, _) in self.ints.items()]
            leaf = self.pick("0", "0", "1", "k" if takes else "2")
            one = self.combine([f"{n}(&a{k})", "x", self.small()] + other)
            two = self.combine([f"{n}(&a{k})", f"{n}(&b{k})", "x"] + (["k"] if takes else []) + other)
            self.ints[n] = (takes, (leaf, one, two))
            sig = f"fn {n}(t: &T{', k: i64' if takes else ''}) -> i64"
            if self.r.random() < 0.5:
                sig += f"\n    ensures {{ result >= {self.pick('0', '0', '1', '0 - 5')} }}\n"
            out.append(f"{sig} {{ match t {{ T::L => {leaf}, T::U(x, a) => {one}, T::N(a, x, b) => {two} }} }}")
        for i in range(self.r.randint(1, 2)):
            n = f"g{i}"
            op = self.pick("&&", "||")
            test = self.pick("x <= k", "x != k", "x >= k", f"f0(&a{', x' if self.ints['f0'][0] else ''}) > k", "x == k")
            inner = self.pick("k", "k", "x", "max(x, k)")
            leaf = "true" if op == "&&" else "false"
            one = f"{test} {op} {n}(&a, {inner})"
            two = f"{test} {op} {n}(&a, k) {op} {n}(&b, {inner})"
            if self.r.random() < 0.3:
                two = f"if {test} {{ {n}(&a, {inner}) }} else {{ {n}(&b, k) }}"
            self.bools[n] = (leaf, one, two)
            out.append(f"fn {n}(t: &T, k: i64) -> bool {{ match t {{ T::L => {leaf}, T::U(x, a) => {one}, T::N(a, x, b) => {two} }} }}")
        for i in range(self.r.randint(0, 2)):
            n = f"h{i}"
            leaf = self.pick("T::L", "T::L", "T::U(1, T::L)")
            one = self.pick(f"T::U(x, {n}(&a))", f"{n}(&a)", f"T::U(x + 1, {n}(&a))")
            two = self.pick(f"T::N({n}(&b), x, {n}(&a))", f"T::N({n}(&a), x + 1, b)", f"T::N({n}(&a), x, {n}(&b))", f"T::U(x, {n}(&a))")
            self.datas[n] = (leaf, one, two)
            claims = self.claims_of_result("t", ["1"], 2)
            out.append(f"fn {n}(t: &T) -> T\n    {claims}\n{{ match t {{ T::L => {leaf}, T::U(x, a) => {one}, T::N(a, x, b) => {two} }} }}")
        if self.r.random() < 0.4:
            step = self.small()
            out.append(f"fn even(t: &T) -> i64 {{ match t {{ T::L => 0, T::U(x, a) => odd(&a), T::N(a, x, b) => odd(&a) + even(&b) }} }}")
            out.append(f"fn odd(t: &T) -> i64 {{ match t {{ T::L => {step}, T::U(x, a) => even(&a) + 1, T::N(a, x, b) => even(&a) + even(&b) }} }}")
            self.ints["even"] = (False, None)
            self.ints["odd"] = (False, None)
        return out

    # --- claims

    def claims_of_result(self, param, ints, most):
        out = []
        for _ in range(self.r.randint(0, most)):
            out.append(f"ensures {{ {self.claim(['result', param], ints)} }}")
        return "\n    ".join(out)

    def of(self, t, ints):
        n = self.r.choice(list(self.ints))
        return f"{n}(&{t}{', ' + self.r.choice(ints) if self.ints[n][0] else ''})"

    def claim(self, trees, ints):
        r = self.r
        k = r.random()
        t, u = r.choice(trees), r.choice(trees)
        if k < 0.45:
            n = r.choice(list(self.ints))
            arg = f", {r.choice(ints)}" if self.ints[n][0] else ""
            shift = self.pick("", "", " + 1", " + 2", f" + {r.choice(ints)}", f" - {r.choice(ints)}")
            return f"{n}(&{t}{arg}) {self.pick('==', '==', '<=', '>=', '!=')} {n}(&{u}{arg}){shift}"
        if k < 0.6:
            return f"{self.of(t, ints)} {self.pick('<=', '>=', '<', '==')} {self.of(u, ints)}"
        if k < 0.75:
            return f"{self.of(t, ints)} {self.pick('>=', '<=', '!=', '==')} {self.pick('0', '0', '1', *ints)}"
        n, i = r.choice(list(self.bools)), r.choice(ints)
        if k < 0.85:
            return f"{self.pick('', '!')}{n}(&{t}, {i})"
        if k < 0.95:
            return f"{n}(&{t}, {i}) == {n}(&{u}, {i})"
        return f"{n}(&{t}, {i}) || {self.of(u, ints)} > {self.small()}"

    def expected(self, name, which, args, new, ints):
        """What the definition says about a value just made of `args`, or almost."""
        x, a, b = args
        kind = self.pick("int", "int", "bool")
        table = self.ints if kind == "int" else self.bools
        n = self.r.choice(list(table))
        entry = table[n][1] if kind == "int" else table[n]
        if entry is None:
            return None
        k = self.r.choice(ints)
        takes = kind == "bool" or table[n][0]
        body = entry[which]
        names = {"x": x, "a": a, "b": b, "k": k}
        body = re.sub(r"\b([xabk])\b", lambda m: f"({names[m[1]]})" if m[1] in "xk" else names[m[1]], body)
        if self.r.random() < 0.25 and kind == "int":
            body = f"{body} + {self.pick('1', x)}"
        op = "==" if self.r.random() < 0.9 or kind == "bool" else "<="
        return f"{n}(&{new}{', ' + k if takes else ''}) {op} ({body})"

    # --- code

    def name(self):
        self.names += 1
        return f"v{self.names}"

    def value(self, trees, ints):
        """A tree, how it was made, and from what."""
        r = self.r
        x, a, b = r.choice(ints), r.choice(trees), r.choice(trees)
        k = r.random()
        if k < 0.45:
            return f"T::N({a}.clone(), {x}, {b}.clone())", 2, (x, a, b)
        if k < 0.7:
            return f"T::U({x}, {a}.clone())", 1, (x, a, a)
        if k < 0.75:
            return "T::L", 0, (x, a, a)
        if k < 0.85 and self.datas:
            return f"{r.choice(list(self.datas))}(&{a})", None, None
        if k < 0.95:
            return f"made(&{a}, {x})", None, None
        return f"if {x} > 1 {{ {a}.clone() }} else {{ {b}.clone() }}", None, None

    def say(self, trees, ints, pad, made=None):
        out = []
        for _ in range(self.r.randint(1, 3)):
            c = self.expected(*made, ints) if made and self.r.random() < 0.7 else self.claim(trees, ints)
            if c:
                out.append(f"{pad}{self.pick('assert', 'assert', 'assert', 'maybe')}({c});")
        return out

    def body(self, trees, ints, records, depth, pad):
        """`trees` maps the names of trees to whether they can be assigned."""
        r, out = self.r, []
        trees, records, ints = dict(trees), dict(records), list(ints)
        for _ in range(r.randint(2, 6 if depth else 3)):
            k = r.random()
            names = list(trees) + [f"{p}.t" for p in records]
            if k < 0.25:
                v, which, args = self.value(names, ints)
                n = self.name()
                out.append(f"{pad}let mut {n} = {v};")
                trees[n] = True
                out += self.say(names + [n], ints, pad, (None, which, args, n) if which is not None else None)
            elif k < 0.4 and any(trees.values()):
                n = r.choice([n for n, m in trees.items() if m])
                v, which, args = self.value(names, ints)
                out.append(f"{pad}{n} = {v};")
                fresh = args and n not in args[1:]
                out += self.say(names, ints, pad, (None, which, args, n) if fresh and which is not None else None)
            elif k < 0.5:
                n = self.name()
                v = r.choice(names)
                out.append(f"{pad}let mut {n} = P {{ t: {v}.clone(), n: {r.choice(ints)}, b: g0(&{v}, {r.choice(ints)}) }};")
                records[n] = True
                out += self.say(names + [f"{n}.t"], ints + [f"{n}.n"], pad)
            elif k < 0.62 and records:
                n = r.choice(list(records))
                v = r.choice(names)
                out.append(pad + self.pick(f"cut(&mut {n});", f"bump(&mut {n});", f"swap_in(&mut {n}, {v}.clone());", f"off(&mut {n}.t);",
                                          f"{n}.t = {v}.clone();", f"{n}.n = {n}.n + 1;", f"{n} = {r.choice(list(records))}.clone();"))
                out += self.say(names, ints + [f"{n}.n"], pad)
            elif k < 0.67 and any(trees.values()):
                n = r.choice([n for n, m in trees.items() if m])
                out.append(f"{pad}off(&mut {n});")
                out += self.say(names, ints, pad)
            elif k < 0.8 and depth:
                t = r.choice(names)
                a, x, b, y, c = (self.name() for _ in range(5))
                more = self.body({**trees, a: False, b: False}, ints + [x], records, depth - 1, pad + "        ")
                less = self.body({**trees, c: False}, ints + [y], records, depth - 1, pad + "        ")
                out.append(f"{pad}match {t}{'' if t == 'u' and r.random() < 0.5 else '.clone()'} {{")
                if r.random() < 0.4:
                    # An arm that looks further in, with names of its own.
                    d, z, w = (self.name() for _ in range(3))
                    inner, sees, knows = r.choice([(f"T::N({d}, {z}, _)", {d: False}, [z]), (f"T::U({z}, {d})", {d: False}, [z]), ("T::L", {}, []), (f"{d} @ T::N(_, {z}, T::L)", {d: False}, [z])])
                    deep, own = r.choice([(f"T::N({inner}, {w}, _)", [w]), (f"T::N(_, {w}, {inner})", [w]), (f"T::N({inner}, {w} @ 0..=2, _)", [w]), (f"T::U(_, {inner})", [])])
                    out += [f"{pad}    {deep} => {{"] + self.body({**trees, **sees}, ints + knows + own, records, depth - 1, pad + "        ") + [f"{pad}    }}"]
                out += [f"{pad}    T::N({a}, {x}, {b}) => {{"] + more + [f"{pad}    }}"]
                if r.random() < 0.6:
                    out += [f"{pad}    T::U({y}, {c}) => {{"] + less + [f"{pad}    }}", f"{pad}    T::L => {{"]
                else:
                    out += [f"{pad}    _ => {{"]
                out += self.say(names, ints, pad + "        ") + [f"{pad}    }}", f"{pad}}}"]
                out += self.say(names, ints, pad)
            elif k < 0.9 and depth:
                x, y = r.choice(ints), r.choice(ints + ["0", "1"])
                cond = self.pick(f"{x} < {y}", f"{x} == {y}", self.claim(names, ints))
                out.append(f"{pad}if {cond} {{")
                out += self.body(trees, ints, records, depth - 1, pad + "    ")
                out += [f"{pad}}} else {{"] + self.body(trees, ints, records, depth - 1, pad + "    ") + [f"{pad}}}"]
                out += self.say(names, ints, pad)
            elif depth:
                i, n = self.name(), self.name()
                out.append(f"{pad}let mut {n} = {r.choice(names)}.clone();")
                out.append(f"{pad}let mut {i} = 0;")
                inv = f" invariant {{ {self.claim([n] + names, ints + [i])} }}" if r.random() < 0.6 else ""
                out.append(f"{pad}while {i} < {self.small()}{inv} {{")
                out += self.body({**trees, n: True}, ints + [i], records, 0, pad + "    ")
                out += [f"{pad}    {i} = {i} + 1;", f"{pad}}}"]
                trees[n] = True
                out += self.say(names + [n], ints + [i], pad)
        return out

    def program(self):
        r = self.r
        lines = self.define()
        # Recursion with claims that need induction.
        rec = self.pick("T::N(made(&a, k), x, b)", "T::N(a, k, made(&b, x))", "T::N(made(&b, k), x, made(&a, k))", "if x < k { T::N(made(&a, k), x, b) } else { T::N(a, x, made(&b, k)) }")
        lines.append(f"fn made(t: &T, k: i64) -> T\n    {self.claims_of_result('t', ['k'], 5)}\n{{ match t {{ T::L => T::U(k, T::L), T::U(x, a) => T::U(x, {self.pick('a', 'made(&a, k)')}), T::N(a, x, b) => {rec} }} }}")
        for i in range(2):
            lines.append(f"fn work{i}(t: T, u: &T, i: i64, j: i64) {{")
            lines += self.body({"t": False, "u": False}, ["i", "j", "2"], {}, 2, "    ") + ["}"]
        seeds = [r.randint(1, 10**6) for _ in range(12)]
        lines.append("fn grown(n: i64, s: i64) -> T { if n <= 0 || s % 5 == 0 { return T::L; } if s % 5 == 1 { return T::U(s % 4 - 1, grown(n - 1, s / 3)); } "
                     "T::N(grown(n - 1, s / 2 + 1), s % 5 - 1, grown(n - 1, s / 3 + 2)) }")
        for i in range(2):
            for j, s in enumerate(seeds):
                lines.append(f"fn test_{i}_{j}() {{ work{i}(grown({j % 4 + 1}, {s}), &grown({j % 3}, {s // 7}), {r.randint(-1, 3)}, {r.randint(-1, 3)}); }}")
        return TYPES + FIXED + "\n".join(lines) + "\nfn main() {}\n"


def with_messages(lines):
    """`maybe(c)` teaches the checker a claim without a claim of its own."""
    out = []
    for i, s in enumerate(lines):
        s = re.sub(r"^(\s*)maybe\((.*)\);$", r"\1if \2 { println(1); }", s)
        out.append(re.sub(r"^(\s*)assert\((.*)\);$", rf'\1assert(\2, "claim {i + 1}.");', s))
    return "\n".join(out) + "\n"


def one(seed, tmp, binary):
    r = random.Random(seed)
    lines = Gen(r).program().split("\n")
    src, out = Path(tmp) / f"d{seed}.snru", Path(tmp) / f"d{seed}.json"
    run = lambda *a: subprocess.run([str(binary), *map(str, a)], capture_output=True, text=True, timeout=900)
    for _ in range(12):
        src.write_text(with_messages(lines))
        got = run("contracts", src, "--json")
        said = [json.loads(s) for s in got.stdout.splitlines() if s.startswith("{")]
        if "panicked" in got.stderr:
            return "FAIL", got.stderr[:600] + src.read_text()
        if got.returncode:
            # An invariant that is not proved is an error.
            got = run("contracts", src)
            bad = {int(m) for m in re.findall(r"loop invariant.*\n\s*-->.*?:(\d+):\d+", got.stderr)}
            if not bad or "E_CONTRACT" not in got.stderr:
                return "rejected", got.stderr[:500] + src.read_text()
            lines = [re.sub(r" invariant \{.*\} \{$", " {", s) if i + 1 in bad else s for i, s in enumerate(lines)]
            continue
        open_ = {c["line"] for c in said if c["status"] != "proved" and c["kind"] in ("assert", "ensures")}
        if not open_:
            break
        kept = []
        for i, s in enumerate(lines):
            if i + 1 in open_:
                # Keep the numbers of the lines.
                s = "" if s.lstrip().startswith(("assert", "ensures")) else s
            kept.append(s)
        if kept == lines:
            return "FAIL", "cannot take out what is not proved: " + str(open_) + src.read_text()
        lines = kept
    else:
        return "rejected", "never settles"
    proved = sum(c["status"] == "proved" for c in said)
    ran = run("test", src, "--interp")
    shown = ran.stdout + ran.stderr
    if "wrong proof" in shown or "panicked" in shown or "claim " in shown or "postcondition" in shown:
        return "FAIL", "proved but false:\n" + shown[:900] + "\n" + src.read_text()
    if "test_" not in shown:
        return "FAIL", "ran nothing: " + shown[:300] + src.read_text()
    if run("proofs", src, "-o", out).returncode or run("proofs", src, "--verify", out).returncode:
        return "FAIL", "its own evidence is refused\n" + src.read_text()
    try:
        check_evidence.check_file(out)
    except check_evidence.Wrong as e:
        return "FAIL", f"the evidence does not add up: {e}\n" + src.read_text()
    return "ok", proved


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=200)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--bin", default=str(BIN))
    ap.add_argument("--keep", action="store_true", help="go on after a failure")
    args = ap.parse_args()
    seen, proved, first, failed = {}, 0, "", []
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(8) as pool:
        seeds = range(args.seed, args.seed + args.runs)
        for seed, (what, info) in zip(seeds, pool.map(lambda s: one(s, tmp, args.bin), seeds)):
            seen[what] = seen.get(what, 0) + 1
            if what == "FAIL":
                failed.append(seed)
                if not args.keep:
                    print(f"FAIL (seed {seed}): {info}")
                    return 1
            elif what == "ok":
                proved += info
            else:
                first = first or info
    print(f"data fuzz: {seen.get('ok', 0)} programs, {proved} claims about data are proved and hold on every run {seen if len(seen) > 1 else ''}")
    if failed:
        print("failed:", failed)
        return 1
    if seen.get("ok", 0) * 10 < args.runs * 8:
        print("FAIL: too few of them say anything\n" + first)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
