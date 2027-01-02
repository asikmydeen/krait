#!/usr/bin/env python3
"""Random imperative programs: the interpreter against native code.

The interpreter keeps every bounds and overflow check; the C backend drops the
ones the range analysis proved. So a wrong proof about a loop, a `break`, a
write through `&mut`, a shadowed name, a cast or a narrow integer shows up as a
different result - or as an AddressSanitizer/UBSan report, which native code is
built with.

usage: python3 tests/state_fuzz.py [--runs N] [--seed S] [--keep DIR]
"""

import argparse
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "saanru")
TYPES = ["i64", "i64", "i64", "i32", "u8", "i8", "u16", "u64"]


HELPERS = """fn poke(x: &mut i64, by: i64) { x = by; }
fn bump(x: &mut i64, by: i64) -> i64 { x = x + by; x }
struct P { x: i64, s: String, a: [i64; 2] }
fn mk(n: i64) -> P { P { x: n, s: int_to_str(n), a: [n, 1] } }
fn both(p: &mut P, q: &mut std::vec::Vec<P>, i: i64) -> i64 { p.x = p.x + 1; q[i & 1] = mk(i & 63); p.a[0] = p.x; println("both", p.x, p.s); p.x }
fn view(p: &P, s: str, by: i64) -> i64 { println("view", p.x, p.s, s, by); p.a[0] - by }
fn fresh() -> std::vec::Vec<P> { let mut v = std::vec::new<P>(2, mk(7)); v.push(mk(10)); v.push(mk(20)); v }
fn look(x: &i64, y: &i64) -> i64 { println("look", x, y); x - y }
fn say(x: i64) -> i64 { println("say", x); x }
"""


class Gen:
    def __init__(self, rng):
        self.rng = rng
        self.scopes = [{}]
        self.count = 0
        self.lines = []
        self.depth = 1
        self.loops = 0
        self.nested = 0

    def names(self):
        out = {}
        for s in self.scopes:
            out.update(s)
        return out

    def emit(self, text):
        self.lines.append("    " * self.depth + text)

    def expr(self, depth=2):
        """An i64 expression."""
        r = self.rng
        names = list(self.names().items())
        if r.random() < 0.07 and self.nested < 2:
            return self.value()
        if r.random() < 0.05:
            return self.effect()
        roll = r.random()
        if depth <= 0 or roll < 0.3:
            if names and r.random() < 0.7:
                n, t = r.choice(names)
                return n if t == "i64" else "(%s as i64)" % n
            return str(r.choice([0, 1, 2, 3, 4, 5, 7, 8, 100, 255]))
        if roll < 0.75:
            op = r.choice(["+", "-", "*", "&", "|", "^", "+", "-"])
            return "(%s %s %s)" % (self.expr(depth - 1), op, self.expr(depth - 1))
        if roll < 0.82:
            return "(%s %s %d)" % (self.expr(depth - 1), r.choice(["/", "%", "<<", ">>"]), r.choice([1, 2, 3, 5, 8]))
        if roll < 0.86:
            return "(%s %s %s)" % (self.expr(depth - 1), r.choice(["/", "%"]), self.expr(depth - 1))
        if roll < 0.92:
            return "((%s) as %s as i64)" % (self.expr(depth - 1), r.choice(["u8", "i8", "i32", "u16"]))
        if roll < 0.96:
            return "%s(%s, %s)" % (r.choice(["min", "max"]), self.expr(depth - 1), self.expr(depth - 1))
        if r.random() < 0.5:
            return self.element()
        return "xs[%s]" % self.index()

    def element(self):
        """A number inside an element; `ps` and `qs` share their elements."""
        r = self.rng
        i = r.choice(["0", "1", "%s & 1" % self.expr(0)])
        return "%s[%s].%s" % (r.choice(["ps", "qs"]), i, r.choice(["x", "a[0]", "a[1]"]))

    def effect(self):
        """An expression that prints or writes, so its place in the order shows."""
        ints = [n for n, t in self.names().items() if t == "i64" and not n.startswith(("fuel", "i"))]
        if ints and self.rng.random() < 0.6:
            f = self.rng.choice(["bump", "held", "fs[%d]" % self.rng.randint(0, 1)])
            return "%s(&mut %s, %d)" % (f, self.rng.choice(ints), self.rng.randint(-2, 5))
        if self.rng.random() < 0.3:
            a, b = self.rng.choice([("ps", "qs"), ("qs", "ps")])
            i = self.rng.choice(["0", "1", "say(1)"])
            return self.rng.choice([
                "both(&mut %s[%s], &mut %s, %s)" % (a, i, b, self.expr(0)),
                "bump(&mut %s[%s].x, { %s[0].x = %s; 2 })" % (a, i, b, self.expr(0)),
                "view(&%s[%s], %s[0].s, { %s[0] = mk(3); 1 })" % (a, i, a, b),
                "view(&%s[%s], %s[1].s, %s)" % (a, i, b, self.expr(0)),
                "bump(&mut %s, 1)" % self.element()])
        if self.nested < 3 and self.rng.random() < 0.5:
            # Values lent for the call.
            self.nested += 1
            text = "look(&(%s + 0), &%s)" % (self.expr(1), self.rng.choice([self.effect, self.value])())
            self.nested -= 1
            return text
        return "say(%s)" % self.expr(0)

    def branch(self, leave=True):
        """`{ statements; value }`, or a branch that leaves."""
        outer, self.lines = self.lines, []
        self.scopes.append({})
        for _ in range(self.rng.choice([0, 0, 1, 2])):
            self.stmt()
        end = self.expr(1)
        if leave and self.rng.random() < 0.12:
            end = self.rng.choice(["return;", "break;", "continue;"]) if self.loops else "return;"
        self.scopes.pop()
        lines, self.lines = self.lines + [end], outer
        return "{ %s }" % " ".join(x.strip() for x in lines)

    def value(self):
        self.nested += 1
        roll = self.rng.random()
        if roll < 0.55:
            text = "(if %s %s else %s)" % (self.cond(), self.branch(), self.branch(False))
        elif roll < 0.85:
            text = "(match %s & 3 { 0 => %s, 1 | 2 => %s, _ => %s })" % (
                self.expr(0), self.branch(), self.expr(1), self.branch(False))
        else:
            text = "(%s)" % self.branch(False)
        self.nested -= 1
        return text

    def index(self):
        names = [n for n, t in self.names().items() if t == "i64"]
        if names and self.rng.random() < 0.8:
            n = self.rng.choice(names)
            return self.rng.choice([n, n, "%s - 1" % n, "%s + 1" % n, "%s %% 6" % n, "%s & 3" % n])
        return str(self.rng.randint(0, 5))

    def cond(self):
        r = self.rng
        c = "%s %s %s" % (self.expr(1), r.choice(["<", "<=", ">", ">=", "==", "!="]), self.expr(1))
        if r.random() < 0.25:
            c = "%s %s %s" % (c, r.choice(["&&", "||"]), "%s < %d" % (self.expr(0), r.randint(1, 9)))
        return c

    def let(self):
        r = self.rng
        # Sometimes shadow a name from an enclosing block.
        outer = [n for s in self.scopes[:-1] for n in s if n not in self.scopes[-1]]
        if outer and r.random() < 0.3:
            name = r.choice(outer)
        else:
            name = "v%d" % self.count
            self.count += 1
        t = r.choice(TYPES)
        init = self.expr(1) if t == "i64" else "((%s) as %s)" % (self.expr(1), t if t != "u64" else "u8")
        self.emit("let mut %s: %s = %s;" % (name, t, init if t != "u64" else init + " as u64"))
        self.scopes[-1][name] = t

    def block(self, n):
        self.scopes.append({})
        self.depth += 1
        for _ in range(n):
            self.stmt()
        self.depth -= 1
        self.scopes.pop()

    def stmt(self):
        r = self.rng
        roll = r.random()
        ints = [n for n, t in self.names().items() if t == "i64" and not n.startswith(("fuel", "i"))]
        if roll < 0.2:
            self.let()
        elif roll < 0.4:
            targets = [(n, t) for n, t in self.names().items() if not n.startswith(("fuel", "i"))]
            if targets:
                n, t = r.choice(targets)
                if t == "i64":
                    if r.random() < 0.5:
                        self.emit("%s %s= %s;" % (n, r.choice(["+", "-", "*", "&", "|", "^"]), self.expr(1)))
                    else:
                        self.emit("%s = %s;" % (n, self.expr()))
                elif r.random() < 0.5:
                    self.emit("%s = %s %s %d;" % (n, n, r.choice(["+", "-", "*", "&", ">>"]), r.randint(0, 3)))
                else:
                    self.emit("%s = (%s) as %s;" % (n, self.expr(1), t if t != "u64" else "u8 as u64"))
        elif roll < 0.5:
            if r.random() < 0.5:
                self.emit("%s = %s;" % (self.element(), self.expr(1)))
            elif r.random() < 0.3:
                self.emit("%s[%d] = mk(%s & 127);" % (r.choice(["ps", "qs"]), r.randint(0, 1), self.expr(0)))
            else:
                self.emit("xs[%s] = %s;" % (self.index(), self.expr(1)))
        elif roll < 0.58 and ints:
            n = r.choice(ints)
            by = r.choice([x for x in ints if x != n] + [str(r.randint(-9, 99))])
            self.emit("poke(&mut %s, %s);" % (n, by))
        elif roll < 0.64 and ints:
            self.emit("{ let r = &mut %s; r = %s; }" % (r.choice(ints), r.randint(-3, 9)))
        elif roll < 0.7 and self.loops:
            self.emit("if %s { %s; }" % (self.cond(), r.choice(["break", "break", "continue"])))
        elif roll < 0.82 and self.depth < 5:
            self.emit("if %s {" % self.cond())
            self.block(r.randint(1, 3))
            if r.random() < 0.5:
                self.emit("} else {")
                self.block(r.randint(1, 2))
            self.emit("}")
        elif roll < 0.92 and self.depth < 4:
            self.loops += 1
            if r.random() < 0.5:
                name = "i%d" % self.count
                self.count += 1
                self.emit("for %s in %d..%d {" % (name, r.randint(-1, 2), r.randint(2, 7)))
                self.scopes.append({name: "i64"})
                self.block(r.randint(1, 4))
                self.scopes.pop()
            else:
                # Bounded by a counter the body leaves alone.
                fuel = "fuel%d" % self.count
                self.count += 1
                self.emit("let mut %s = 0;" % fuel)
                self.scopes[-1][fuel] = "i64"
                # `break` in the condition would leave the loop around this one.
                self.loops -= 1
                cond = self.cond()
                self.loops += 1
                self.emit("while %s < %d && (%s) {" % (fuel, r.randint(2, 8), cond))
                self.depth += 1
                self.emit("%s = %s + 1;" % (fuel, fuel))
                self.depth -= 1
                self.block(r.randint(1, 4))
                self.emit("}")
                self.loops -= 1
                return
            self.emit("}")
            self.loops -= 1
        else:
            self.emit("println(%s);" % self.expr())

    def program(self):
        self.emit("let mut xs = [3, 1, 4, 1, 5, 9];")
        self.emit("let held = bump;")
        self.emit("let both_ways = [fresh()];")
        self.emit("let mut ps = both_ways[0];")
        self.emit("let mut qs = both_ways[0];")
        self.emit("let fs = [bump, |x: &mut i64, by: i64| -> i64 { x = x - by; x }];")
        for _ in range(3):
            self.let()
        for _ in range(self.rng.randint(4, 12)):
            self.stmt()
        for n, _ in list(self.scopes[0].items()):
            self.emit("println(%s);" % n)
        self.emit("println(xs[0] ^ xs[5]);")
        self.emit("println(ps[0].x, ps[0].s, ps[0].a, ps[1].x, ps[1].s, ps[1].a);")
        return "mod std;\n" + HELPERS + "\nfn main() {\n%s\n}\n" % "\n".join(self.lines)


def one(seed, tmp):
    """None when fine, "rejected" when it did not compile, else a report."""
    text = Gen(random.Random(seed)).program()
    src = os.path.join(tmp, "s%d.snru" % seed)
    out = os.path.join(tmp, "s%d" % seed)
    with open(src, "w") as f:
        f.write(text)
    run = subprocess.run([BIN, "run", "--interp", src], capture_output=True, text=True, timeout=600)
    if run.returncode == 1:
        return "rejected", run.stderr
    flags = "-fsanitize=address,undefined -fno-sanitize-recover=all -g"
    build = subprocess.run([BIN, "build", src, "-o", out, "--opt-level", "1", "--cc-flags", flags], capture_output=True, text=True, timeout=600)
    if build.returncode != 0:
        return "bug", "native build failed:\n%s\n%s" % (build.stderr, text)
    nat = subprocess.run([out], capture_output=True, text=True, timeout=600)
    if (run.returncode, run.stdout) != (nat.returncode, nat.stdout):
        return "bug", "seed %d: interpreter exit %d, native exit %d\n%s%s\n%s" % (
            seed, run.returncode, nat.returncode, run.stderr, nat.stderr[:1500], text)
    subprocess.run(["rm", "-rf", out, src, out + ".dSYM"])
    return ("ok" if run.returncode == 0 else "trapped"), ""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=100)
    ap.add_argument("--seed", type=int, default=0)
    ap.add_argument("--keep", help="directory for the programs (kept on failure)")
    args = ap.parse_args()
    tmp = args.keep or tempfile.mkdtemp(prefix="saanru-state-")
    os.makedirs(tmp, exist_ok=True)
    counts = {}
    with ThreadPoolExecutor(os.cpu_count()) as pool:
        for kind, detail in pool.map(lambda s: one(s, tmp), range(args.seed, args.seed + args.runs)):
            counts[kind] = counts.get(kind, 0) + 1
            if kind == "bug":
                print("MISMATCH", detail)
            elif kind == "rejected" and counts[kind] <= 2:
                print("rejected:", detail[:300])
    print("state fuzz:", ", ".join("%d %s" % (n, k) for k, n in sorted(counts.items())))
    return 1 if counts.get("bug") else 0


if __name__ == "__main__":
    sys.exit(main())
