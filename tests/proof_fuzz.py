#!/usr/bin/env python3
"""Tests the proof checker (src/proof.rs) on random functions.

- Checks that are proved still run in the interpreter, which says "wrong proof" when
  one fails. Each function runs on many inputs, small ones and extreme ones.
- An `ensures` that is proved must hold on every run.
- In every fourth program loops have invariants, nearly all of them wrong, and a solver
  that says yes to everything. No proof may rest on one of these.
- The evidence must pass `saanru proofs --verify` and tools/check_evidence.py, and
  must not pass once a number in it is changed so that it says something else.

usage: python3 tests/proof_fuzz.py [--runs N] [--seed S]
"""
import argparse
import copy
import json
import os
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

MAX = 2**63 - 1
HEAD = """struct Pair { p: i64, q: i32 }
enum Num { One(i64), Two(Pair, i64), Off }
const STEP: i64 = 3;
const TOP: u64 = 18446744073709551615;
fn bump(r: &mut i64) -> i64 { r = r / 2 + 1; r % 5 }
fn twice(r: &mut i64) -> i64 { bump(r) + bump(r) }
fn near(n: i64) -> i64 ensures { result >= 0 } ensures { result <= 3 } { if n < 0 { return 0; } n % 4 }
fn half(n: i64, d: i64) -> i64 requires { d != 0 } requires { n >= 0 } ensures { d <= 1 || result <= n } { if d > 1 { return n / d; } n }
fn even(n: i64) -> bool { n % 2 == 0 }
fn v(n: i64) -> i64 { n }
fn change(p: &mut Pair, n: i64) { p.p = n; }
fn renew(p: &mut Pair, n: i64) -> i64 { p = Pair { p: n, q: 3 }; 1 }
fn both(n: i64) -> Pair ensures { result.p >= n } ensures { result.q == 4 } { Pair { p: max(n, 0), q: 4 } }
fn num(n: i64) -> Num { if n % 3 == 0 { return Num::One(n); } if n % 3 == 1 { return Num::Two(Pair { p: n, q: 2 }, n / 2); } Num::Off }
fn swap(b: &mut Buffer<i64>, n: i64) { b = buffer_filled(near(n) + 1, 7); }
fn handed_on(b: &mut Buffer<i64>, n: i64) -> i64 { swap(b, n); buffer_len(b) }
fn size(b: &Buffer<i64>) -> i64 ensures { result == buffer_len(b) } { buffer_len(b) }
fn at(b: &Buffer<i64>, i: i64) -> i64 requires { 0 <= i && i < buffer_len(b) } { buffer_get(b, i) }
fn last(t: str) -> i64 requires { str_len(t) > 0 } { str_byte(t, str_len(t) - 1) as i64 }
fn longer(t: &mut String) { str_push(t, "yz"); }
fn cut(t: &mut String) -> i64 { t = str_from("q"); 1 }
"""
# A function of the program with the name of a builtin, which then means this one.
OWN_LENGTH = ["fn buffer_len(b: &Buffer<i64>) -> i64 { 6 }\n", "fn str_len(t: str) -> i64 { 6 }\n"]


LIAR = "#!/bin/sh\ncat >/dev/null\necho unsat\n"


class Gen:
    def __init__(self, r, invariants=False):
        self.r = r
        self.invariants = invariants
        self.loops = 0
        self.names = 0
        # Structs are followed only if something is claimed about a field.
        self.has_claims = r.random() < 0.5

    def num(self):
        return self.r.choice(["0", "1", "2", "3", "4", "7", "10", "STEP", "0 - 1", "100", str(MAX), str(MAX // 2), f"0 - {MAX}", str(2**31 - 1)])

    def atom(self):
        return self.r.choice(["a", "b", "x", "y", "x", "y", "z", "c", "p.p", "(s as i64)", "(p.q as i64)", "(u % 10) as i64", "(u as i64)", "(w as i64)", self.num(), self.num(),
                              self.r.choice(["buffer_len(g)", "buffer_len(k)", "str_len(t)", "size(&g)", "str_len(word)", "e.p", "e.p", "(e.q as i64)"])])

    def element(self):
        """Reads one element of a buffer or one byte of a text."""
        r = self.r
        b, i = r.choice("gk"), self.index()
        return r.choice([f"buffer_get({b}, {i})", f"buffer_get({b}, {i})", f"at(&{b}, {i})", f"(str_byte(t, {i}) as i64)", f"(str_byte(word, {i}) as i64)", "last(t)"])

    def expr(self, d=2):
        r = self.r
        if d <= 0 or r.random() < 0.25:
            return self.atom()
        k = r.random()
        e = lambda: self.expr(d - 1)
        if k < 0.42:
            return f"({e()} {r.choice('+-+-*')} {e()})"
        if k < 0.52:
            return f"({e()} {r.choice('/%')} {r.choice(['2', '3', '4', '7', '(0 - 2)', 'STEP', self.atom()])})"
        if k < 0.6:
            return f"({e()} {r.choice(['&', '|', '^'])} {r.choice(['3', '1', '15', self.atom()])})"
        if k < 0.65:
            return f"({e()} {r.choice(['<<', '>>'])} {r.choice(['1', '2', '40', self.atom()])})"
        if k < 0.75:
            return r.choice([f"abs({e()})", f"min({e()}, {e()})", f"max({e()}, {e()})"])
        if k < 0.79:
            return f"arr[{self.index()}]"
        if k < 0.82:
            return self.element()
        if k < 0.88:
            return f"(if {self.cond()} {{ {e()} }} else {{ {e()} }})"
        if k < 0.92:
            return f"near({e()})"
        if k < 0.94:
            return f"half({e()}, {e()})"
        if k < 0.97:
            return r.choice(["bump(&mut x)", "twice(&mut y)", "bump(m)", "twice(m)"])
        return f"({{ {r.choice('xy')} = {e()}; {e()} }})"

    def index(self):
        r = self.r
        return r.choice(["x", "y", "a", "c", "near(x)", "x % 4", "x & 3", "abs(y) % 4", "max(0, min(x, 3))", "len(arr) - 1", "z", "u", "u % 4", "u >> 62", self.expr(1),
                         "buffer_len(g) - 1", "min(abs(x), str_len(t) - 1)"])

    def wide(self, d=2):
        """An expression of type `u64`."""
        r = self.r
        if d <= 0 or r.random() < 0.25:
            return r.choice(["u", "u", "w", "w", "(y & 15) as u64", "(x as u64)", "(len(arr) as u64)", "(TOP - u)", "TOP"])
        e = lambda: self.wide(d - 1)
        n = r.choice(["1", "2", "3", "10", "9223372036854775808", "18446744073709551615"])
        return r.choice([f"({e()} {r.choice('+-+-*')} {e()})", f"({e()} {r.choice('+-*/%&|^')} {n})", f"({e()} {r.choice('/%&|^')} {e()})",
                         f"({e()} {r.choice(['<<', '>>'])} {r.choice(['1', '2', '40', '63', 'u', 'z'])})", f"min({e()}, {n})", f"max({e()}, {e()})",
                         f"({e()} + -1)", f"(if {self.cond(0)} {{ {e()} }} else {{ {e()} }})"])

    def cond(self, d=1):
        r = self.r
        if r.random() < 0.12:
            return f"{self.wide(1)} {r.choice(['<', '<=', '>', '>='])} {r.choice([self.wide(1), self.wide(0), self.atom()])}"
        if d and r.random() < 0.35:
            return f"({self.cond(d - 1)} {r.choice(['&&', '&&', '||'])} {self.cond(d - 1)})"
        if r.random() < 0.08:
            return r.choice(["ok", "!ok", "even(x)", f"!({self.cond(0)})"])
        if r.random() < 0.15:
            v = r.choice(["x", "y", "a", "b"])
            return f"({v} >= 0 && {v} < {r.choice(['4', 'len(arr)', '3', 'buffer_len(g)', 'buffer_len(k)', 'str_len(t)'])})"
        return f"{self.expr(r.choice([0, 0, 1]))} {r.choice(['<', '<=', '>', '>=', '==', '!='])} {self.expr(r.choice([0, 0, 1]))}"

    def sized(self, pad):
        """Changes what buffers and texts are, between a test of an index and its use."""
        r = self.r
        w, b = r.choice("xy"), r.choice("gk")
        n = r.choice(["near(y)", "3", "min(abs(x), 9)", "max(0, a % 7)", "y % 5", "buffer_len(k)", "str_len(t)"])
        to = "&mut g" if b == "g" else "k"
        change = r.choice([f"{b} = buffer_filled({n}, {self.atom()});", f"swap({to}, {self.atom()});", f"y = handed_on({to}, x);", f"{w} += 1;", f"{w} = near({w});", "bump(&mut x);",
                           "{ let h = &mut g; h = buffer_filled(2, 0); }", "str_push(t, \"w\");", "longer(&mut t);", "t = t + word;", "t += f\"{y}\";", "t = f\"{t}{x:>3}\";", "t = word + \"!\";", "y = cut(&mut t);", "t = str_from(\"abc\");", "", ""])
        use = r.choice([f"y = buffer_get({b}, {w});", f"buffer_set({b}, {w}, 1);", f"y = at(&{b}, {w});", f"y = str_byte(t, {w}) as i64;", f"{{ {w} = 1; }} y = buffer_get({b}, {w});",
                        f"y = {{ {change} 1 }} + buffer_get({b}, {w});", f"y = buffer_get({b}, {w}) + {{ {change} 1 }}; y = buffer_get({b}, {w});"])
        known = r.choice([f"{w} >= 0 && {w} < buffer_len({b})", f"{w} >= 0 && {w} < str_len(t)", f"{w} > 0 && {w} <= buffer_len({b})", f"buffer_len({b}) > 3", f"{w} < buffer_len({b})"])
        k = r.random()
        if k < 0.5:
            return [f"{pad}if {known} {{ {change} {use} }}"]
        if k < 0.7:
            self.names += 1
            i = f"i{self.names}"
            of, read = r.choice([(f"buffer_len({b})", f"buffer_get({b}, {i})"), ("str_len(t)", f"str_byte(t, {i}) as i64")])
            low, high = r.choice([("0", of), ("1", of), ("0", f"{of} - 1"), ("near(x)", of), ("0", f"{of} + 1")])
            return [f"{pad}for {i} in {low}..{high} {{ fuel -= 1; if fuel < 0 {{ return 0; }} y = {read}; {change if r.random() < 0.3 else ''} }}"]
        if k < 0.85:
            return [f"{pad}{{", f"{pad}    let mut {r.choice('gx')}: Buffer<i64> = buffer_filled({n}, 4);" if r.random() < 0.5 else f"{pad}    let mut t = str_from(\"{'e' * r.randrange(5)}é\");",
                    f"{pad}    if {known.replace('x', 'y')} {{ y = buffer_get(g, y); }}", f"{pad}}}"]
        return [pad + change]

    def fields(self, pad):
        """Changes a struct, or claims something about its fields."""
        r = self.r
        v = r.choice("pe")
        to = "&mut p" if v == "p" else "e"
        change = r.choice([f"{v}.p = {self.atom()};", f"{v}.q = {r.randrange(9)};", f"change({to}, {self.atom()});", f"y = renew({to}, x);", f"{v} = both({self.atom()});", f"{v} = Pair {{ p: x, q: 2 }};",
                           f"{{ let h = &mut {v}; h.p = 5; }}" if v == "p" else "", "", "", f"if {self.cond(0)} {{ {v}.p = y; }}", f"for j in 0..{self.atom()} {{ fuel -= 1; if fuel < 0 {{ return 0; }} {v}.p = j; }}"])
        known = r.choice([f"{v}.p >= 0 && {v}.p < 4", f"{v}.p == x", f"{v}.q == 4", f"{v}.p <= y && {v}.p > 0"])
        use = r.choice([f"y = arr[{v}.p];", f"y = arr[{v}.q as i64 - 1];", "y = arr[x];", f'assert({known}, "known before");', f'assert({v}.p >= 0, "sign");'])
        return [f"{pad}if {known} {{ {change} {use} }}" if r.random() < 0.8 else pad + change]

    def block(self, d, pad):
        out = []
        for _ in range(self.r.randrange(1, 4)):
            out += self.stmt(d, pad)
        return out

    def match(self, d, pad):
        """What a guard says is known in its arm, and that it was false behind it: until something
        writes, which a guard can only do with a closure that was lent the variable."""
        r = self.r
        v = r.choice(["x", "y", "z", "c", "m"])

        def test():
            """A condition without statements in it."""
            while "{" in (c := self.cond()):
                pass
            return c

        low, high = r.choice([f"{v} < 0", f"{v} <= 0", f"0 > {v}", test()]), r.choice([f"{v} >= 4", f"{v} > 3", f"{v} >= len(arr)", f"{v} >= buffer_len(g)", test()])
        inside = r.choice([f"{v} >= 0 && {v} < 4", f"{v} < 4 && {v} > 0", f"{v} >= 0 && {v} < buffer_len(g)", test()])
        use = lambda: r.choice([f"y = arr[{v}];", f"y = buffer_get(g, {v});", f"y = 9 / {v};", f"arr[{v}] = x;", f"{v} = {self.atom()}; y = arr[{v}];", f"y = {v} + 1;"])
        # A name in a pattern stands for the value, whatever happens to the variable.
        named = lambda n: r.choice([f"y = arr[{n}];", f"y = 9 / {n};", f"arr[{n}] = {v};", f"{v} = {self.atom()}; y = arr[{n}];", f"y = {n} - 1;", f"y = arr[{v}];"])
        ends = r.choice(["0..=3", "0..4", "1..=3", "-1..=3", "0..=9", "..4", "0..", "1..", "4..", "..=-1", "2..=2"])
        n = r.choice(["n", "n", "y", "c", v])
        span = r.choice([f"{ends} => {{ {use()} }}", f"{n} @ {ends} => {{ {named(n)} }}", f"{n} @ ({ends} | 7) => {{ {named(n)} }}", f"{n} @ {ends} if {test()} => {{ {named(n)} }}",
                         f"{n} if {n} >= 0 && {n} < {r.choice(['4', '9', 'len(arr)'])} => {{ {named(n)} }}"])
        arms = [f"{r.choice(['0', '1 | 2', '0 | 3', '_', '_'])} if {test()} => {{ {use()} }}" for _ in range(r.randrange(2))]
        arms += r.choice([[f"_ if {low} => {{ {use()} }}", f"_ if {high} => {{ {use()} }}"], [f"_ if {inside} => {{ {use()} }}"], [f"_ if {low} || {high} => {{ {use()} }}"], [span], [span]])
        if r.random() < 0.3:
            arms.insert(r.randrange(len(arms) + 1), "1 => { x = 7; }")
        last = r.choice([f"_ => {{ {use()} }}", f"n => {{ {named('n')} }}"])
        body = [f"{pad}match {v} {{", *(f"{pad}    {a}" for a in arms), f"{pad}    {last}", f"{pad}}}"]
        if r.random() < 0.8:
            return body
        self.names += 1
        f, w = f"f{self.names}", r.choice([w for w in "xyz" if w != v])
        # What is lent cannot be used meanwhile, so the arms do without it.
        arms = [f"{i} if {f}() && {v} {r.choice(['<', '>=', '=='])} {r.choice('ab0')} => {{ {r.choice([f'ok = {f}();', 'c;', ''])} }}" for i in ("_", "0 | 2")[: r.randrange(1, 3)]]
        lent = [f"{{ let r = &mut {w}; let {f} = || -> bool {{ r = {r.choice(['r + 1', '9', '0 - 1', 'a'])}; r {r.choice('<>')} 2 }};", f"match {v} {{", *arms, "_ => {}", "} }"]
        return [f"{pad}if {w} >= 0 && {w} < 4 {{ {' '.join(lent)} y = arr[{w}]; }}"]

    def parts(self, pad):
        """The same for what is inside tuples, structs and enums, also in a `let`."""
        r = self.r
        of = lambda: r.choice(["x", "y", "a", "b", "p.p", "e.p", self.expr(1)])
        ends = lambda: r.choice(["0..=3", "0..4", "1..=3", "-1..=3", "..4", "0..", "1..", "..=-1", "2", "0", "3 | 5"])

        def part(names, sure):
            """A pattern for a number, which takes them all if `sure`."""
            if sure and r.random() < 0.3:
                return "_"
            n = r.choice([n for n in ("n", "k1", "k2", "x", "c") if n not in names])
            if sure:
                names.append(n)
                return n
            if r.random() < 0.4:
                return ends()
            names.append(n)
            return f"{n} @ ({ends()})"

        def pair(names, sure):
            q = r.choice(["..", "..", "q: _", "q: 2..", "q: 7"] if not sure else ["..", "q: _"])
            return f"Pair {{ p: {part(names, sure)}, {q} }}"

        def tuple(names, sure):
            k = r.randrange(3)
            return f"({part(names, sure or k == 0)}, {part(names, sure or k == 1)})"

        def num(names, sure):
            if r.random() < 0.4:
                return f"Num::One({part(names, r.random() < 0.5)})"
            k = r.randrange(3)
            return f"Num::Two({pair(names, k == 0)}, {part(names, k == 1)})"

        def use(names):
            n = r.choice(names) if names and r.random() < 0.85 else "x"
            known = r.choice([f"y = arr[{n}];", f"y = 9 / {n};", f"arr[{n}] = y;", f"y = {n} - 1;", f"y = buffer_get(g, {n});", f"y = arr[p.p];", f"y = arr[y];"])
            return r.choice(["", "", "", f"y = {self.atom()};", f"p.p = {self.atom()};", f"e.p = {self.atom()};", "bump(&mut y);", f"p = both({self.atom()});"]) + " " + known

        shape, value = r.choice([(tuple, f"({of()}, {of()})"), (tuple, f"({of()}, {of()})"), (pair, "p.clone()"), (pair, "e.clone()"), (pair, f"(Pair {{ p: {of()}, q: {r.choice('27')} }})"),
                                 (num, f"num({of()})"), (num, f"Num::Two(both({of()}), {of()})"), (num, f"Num::One({of()})")])
        if shape != num and r.random() < 0.3:
            names = []
            p = shape(names, True)
            return [f"{pad}{{ let {p} = {value}; {use(names)} {use(names)} }}"]
        arms = []
        for _ in range(r.randrange(1, 4)):
            names = []
            p = shape(names, False)
            guard = r.choice(["", "", f" if {r.choice(names or ['x'])} {r.choice(['<', '>=', '!='])} {r.choice(['0', '4', 'y', 'a'])}"])
            arms.append(f"{p}{guard} => {{ {use(names)} }}")
        names = []
        last = "_" if shape == num or r.random() < 0.3 else shape(names, True)
        return [f"{pad}match {value} {{", *(f"{pad}    {a}" for a in arms), f"{pad}    {last} => {{ {use(names)} }}", f"{pad}}}"]

    def stmt(self, d, pad):
        r = self.r
        k = r.random()
        v = r.choice(["x", "y", "x", "y", "z", "m"])
        if r.random() < 0.18:
            return self.match(d, pad) if r.random() < 0.5 else self.parts(pad)
        if r.random() < 0.12:
            # Something known, a write in the same expression or loop, and a use.
            w, o = r.sample(["x", "y"], 2)
            change = r.choice([f"bump(&mut {w})", f"twice(&mut {w})", f"({{ {w} = {self.atom()}; 1 }})", f"(if {self.cond(0)} {{ {w} = {self.atom()}; 1 }} else {{ 2 }})"])
            use = r.choice([f"{o} = {change} + arr[{w}];", f"{o} = arr[{w}] + {change};", f"{o} = {change}; {o} = arr[{w}];", f"if {change} > 0 && arr[{w}] > 0 {{ {o} = 1; }}"])
            jump = f" if {self.cond(0)} {{ break; }}" if self.loops and r.random() < 0.5 else ""
            return [f"{pad}{w} = near({self.atom()});{jump} {use}"]
        if r.random() < 0.12:
            w = r.choice("uw")
            return [pad + r.choice([f"{w} = {self.wide()};", f"{w} += {r.choice(['1', '3', 'u', 'w'])};", f"{w} -= 1;", f"x = {self.wide(1)} - {self.atom()};", f"y = {self.atom()} {r.choice('+*/%')} {w};"])]
        if r.random() < 0.2:
            return self.sized(pad)
        if self.has_claims and r.random() < 0.2:
            return self.fields(pad)
        if k < 0.3 or d <= 0 and k > 0.6:
            return [f"{pad}{v} = {self.expr()};"]
        if k < 0.36:
            return [f"{pad}arr[{self.index()}] = {self.expr(1)};"]
        if k < 0.4:
            return [f"{pad}s = {r.choice(['s + 1', 's * 2', 's - 7', '(x % 100) as i32', 's / 3', 'p.q', '(s & 7) + 1'])};"]
        if k < 0.43:
            return [f"{pad}ok = {self.cond()};"]
        if k < 0.47:
            return [pad + r.choice(["bump(&mut x);", "twice(m);", "change(&mut p, x);", "p.p = y;", "{ let f = || { println(x); }; f(); }"])]
        if k < 0.52:
            w = r.choice(["x", "y", "z", "c"])
            return [f"{pad}{{", f"{pad}    let mut {w} = {self.expr(1)};", *self.block(d - 1, pad + "    "), f"{pad}}}"]
        if k < 0.55 and self.loops:
            return [f"{pad}if {self.cond()} {{ {r.choice(['break', 'continue'])}; }}"]
        if k < 0.6:
            return [f"{pad}if {self.cond()} {{ return {self.expr(1)}; }}"]
        if k < 0.82:
            out = [f"{pad}if {self.cond()} {{", *self.block(d - 1, pad + "    ")]
            if r.random() < 0.5:
                out += [pad + "} else {", *self.block(d - 1, pad + "    ")]
            return out + [pad + "}"]
        self.loops += 1
        if r.random() < 0.5:
            w = r.choice(["i", "i", "c"])
            low, high = r.choice([("0", "4"), ("0", "len(arr)"), ("1", "3"), ("0", "a"), ("x", "y"), ("0", "z"), ("STEP", "9"), ("0", "buffer_len(g)"), ("0", "str_len(t)")])
            out = [f"{pad}for {w} in {low}..{high} {{", f"{pad}    fuel -= 1; if fuel < 0 {{ return 0; }}"]
            if w == "i":
                out.append(f"{pad}    {r.choice(['x = i;', 'arr[i] = y;', 'y = arr[i];', 'z = i + 1;', 'm = i;', 'y = buffer_get(g, i);', 'buffer_set(g, i, x);', 'y = str_byte(t, i) as i64;'])}")
        else:
            w = r.choice(["x", "y", "z"])
            step = r.choice([f"{w} += 1;", f"{w} -= 1;", f"{w} += 2;", f"{w} = {w} + STEP;"])
            out = [f"{pad}while {r.choice([f'{w} < {self.atom()}', f'{w} > {self.atom()}', self.cond()])}"]
            for _ in range(r.randrange(3) if self.invariants else 0):
                claim = r.choice([f"{w} >= 0", f"{w} < 4", f"{w} >= 0 && {w} < 4", f"{w} < buffer_len(g)", f"{w} <= {self.atom()}", f"{w} > {self.atom()}", "u > 3", "fuel >= 0"])
                out.append(f"{pad}    invariant {{ {claim} }}")
            out += [f"{pad}{{", f"{pad}    fuel -= 1; if fuel < 0 {{ return 0; }}"]
            if r.random() < 0.8:
                out.append(f"{pad}    {step}")
        out += self.block(d - 1, pad + "    ")
        self.loops -= 1
        return out + [pad + "}"]

    def program(self):
        r = self.r
        clause = lambda: r.choice(["result >= 0", "result <= 3", "result >= a", "result <= b", "result == a", "result != 0", "result + b >= a", "a > b || result >= b", "result >= 0 - 9",
                                   "result < buffer_len(k)", "buffer_len(k) > 0", "a < 0 || a >= buffer_len(k) || buffer_get(k, a) >= a", "buffer_len(k) == 3",
                                   *(["e.p >= result", "result == e.p", "e.q == 4", "e.p >= 0 && e.q > 0"] if self.has_claims else [])])
        needs = [f"    requires {{ {r.choice(['a <= b', 'a >= 0', 'b > 0', 'b != 0', 'a + 1 <= b', 'a >= 0 && a < 4', 'a >= 0 && a < buffer_len(k)', 'buffer_len(k) > 2', *(['e.p >= 0', 'e.p == a'] if self.has_claims else [])])} }}" for _ in range(r.randrange(3))]
        own = r.choice(OWN_LENGTH) if r.random() < 0.08 else ""
        lines = [HEAD + own + "fn f(a: i64, b: i64, c: i64, m: &mut i64, k: &mut Buffer<i64>, e: &mut Pair) -> i64", *needs, *(f"    ensures {{ {clause()} }}" for _ in range(r.randrange(1, 4))), "{"]
        lines += ["    let mut fuel = 60;", f"    let mut arr = [{self.r.choice('abc')}, 1, 2, 3];", f"    let mut x = {r.choice(['a', '0', 'b', 'c'])};"]
        lines += [f"    let mut y = {r.choice(['b', '1', 'a + 0', 'm'])};", "    let mut z = near(a);", "    let mut s = 5 as i32;", "    let mut ok = a < b;"]
        lines += [f"    let mut u: u64 = {r.choice(['0', '5', 'TOP', 'c as u64', '9223372036854775807'])};", f"    let mut w = {r.choice(['near(b) as u64', 'TOP / 2', 'b as u64'])};"]
        lines += ["    let mut p = Pair { p: b, q: 7 };", f"    let mut g: Buffer<i64> = buffer_filled({r.choice(['4', '0', 'near(a)', 'max(1, b % 9)'])}, {r.choice('abc')});"]
        lines += ['    let mut t = str_from("%s");' % r.choice(["", "abcd", "é"]), '    let word = "%s";' % r.choice(["", "abc", "ïé", "日本x"])]
        if r.random() < 0.1:
            lines += [f"    let kept = &mut {r.choice('xyz')};", "    kept = 77;"]
        if r.random() < 0.15:
            lines += ["    let held = &mut g;", f"    held = buffer_filled({r.randrange(4)}, 1);"]
        lines += self.block(3, "    ")
        if r.random() < 0.5:
            lines.append(f"    if {self.cond()} {{ return {self.expr(1)}; }}")
        lines += [f"    {r.choice(['x', 'y', 'z', 'a', 'near(x)', 'abs(y)', 'm', 'x % 4', 'buffer_len(k) - 1', 'e.p'])}", "}"]
        small = lambda: r.choice([r.randrange(-6, 12), r.randrange(-6, 12), r.randrange(0, 5), r.choice([MAX, -MAX, MAX - 1, 2**31, -(2**31), 2**62])])
        for i in range(30):
            args = ", ".join(f"v(0 - {-n})" if n < 0 else f"v({n})" for n in (small() for _ in range(3)))
            m = r.choice(["0", "3", "9", str(MAX)])
            lines.append(f"fn test_{i}() {{ let mut m = {m}; let mut k: Buffer<i64> = buffer_filled({r.choice([0, 1, 3, 3, 5])}, {r.randrange(4)}); let mut e = Pair {{ p: v({r.randrange(5)}), q: {r.choice([4, 4, 1])} }}; f({args}, &mut m, &mut k, &mut e); }}")
        return "\n".join(lines) + "\nfn main() {}\n"


def tampered(r, evidence):
    """The evidence with one number of one proof changed, or None."""
    e = copy.deepcopy(evidence)
    sites = []

    def walk(p):
        if p[0] == "sum":
            sites.extend((p, u) for u in p[2])
        elif p[0] in ("above", "below"):
            walk(p[1])
        elif p[0] == "all":
            [walk(q) for q in p[1]]
        elif p[0] == "pick":
            walk(p[2])

    for f in e["functions"]:
        for a in f["answers"]:
            if a and isinstance(a[0], str):
                walk(a)
    if not sites:
        return None
    proof, use = r.choice(sites)
    how = r.randrange(3)
    if how == 0:
        use[2] = -int(use[2]) - 1
    elif how == 1:
        proof[2].remove(use)
    else:
        use[1] = use[1] + 1
        use[0] = {"low": "high", "high": "low", "fact": "fact"}[use[0]]
    return e


def one(seed, tmp):
    r = random.Random(seed)
    lies = seed % 4 > 1 and seed // 4 % 2 == 0
    text = Gen(r, lies).program()
    src, out = Path(tmp) / f"p{seed}.snru", Path(tmp) / f"p{seed}.json"
    src.write_text(text)
    # Every other time the checker is offered facts that are mostly wrong.
    env = dict(os.environ, **({"SAANRU_WILD_GUESSES": str(seed)} if seed % 2 else {}), **({"SAANRU_SMT": str(Path(tmp) / "liar")} if lies else {}))
    run = lambda *a: subprocess.run([str(BIN), *map(str, a)], capture_output=True, text=True, env=env)
    made = run("proofs", src, "-o", out)
    if made.returncode:
        bad = "panicked" in made.stderr or made.returncode not in (1,)
        return ("FAIL" if bad else "rejected"), made.stderr[:600] + text
    evidence = json.loads(out.read_text())
    proved = sum(o["status"] == "proved" for f in evidence["functions"] for o in f["obligations"])
    ran = run("test", src, "--interp")
    shown = ran.stdout + ran.stderr
    if "wrong proof" in shown or "panicked" in shown:
        return "FAIL", shown[shown.find("wrong proof") - 200:][:700] + "\n" + text
    good = {(c["fn"], c["text"]) for c in map(json.loads, run("contracts", src, "--json").stdout.splitlines())
            if c["kind"] == "ensures" and c["status"] == "proved" and not (lies and c["rule"] == "smt")}
    for broken in re.findall(r"postcondition violated in `(\w+)`: ensures \{ (.*?) \}", shown):
        if broken in good:
            return "FAIL", f"proved but false: {broken}\n{text}"
    if "test_" not in shown:
        return "FAIL", "ran nothing: " + shown[:300] + text
    try:
        check_evidence.check_file(out)
    except check_evidence.Wrong as e:
        return "FAIL", f"the evidence does not add up: {e}\n{text}"
    v = run("proofs", src, "--verify", out)
    if v.returncode:
        return "FAIL", "its own evidence is refused: " + v.stderr[:400] + "\n" + text
    refused = 0
    for _ in range(3):
        bad = tampered(r, evidence)
        if bad is None:
            break
        out.write_text(json.dumps(bad))
        v = run("proofs", src, "--verify", out)
        if v.returncode not in (0, 1) or "panicked" in v.stderr:
            return "FAIL", "tampered evidence: " + v.stderr[:400] + "\n" + text
        refused += v.returncode
    return "ok", (proved, refused, len(re.findall("wrong|FAIL|fail", shown)) > 0)


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=200)
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()
    seen, proved, refused = {}, 0, 0
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(8) as pool:
        liar = Path(tmp) / "liar"
        liar.write_text(LIAR)
        liar.chmod(0o755)
        seeds = range(args.seed, args.seed + args.runs)
        for seed, (what, info) in zip(seeds, pool.map(lambda s: one(s, tmp), seeds)):
            if what == "FAIL":
                print(f"FAIL (seed {seed}): {info}")
                return 1
            if what == "rejected" and "rejected" not in seen:
                first = info
            if what == "ok":
                proved += info[0]
                refused += info[1]
            seen[what] = seen.get(what, 0) + 1
    ok = seen.get("ok", 0)
    print(f"proof fuzz: {ok} programs, {proved} proofs hold on every run; {refused} of about {3 * ok} changed files refused")
    if ok * 2 < args.runs or refused * 10 < 3 * ok * 9:
        print(f"FAIL: too few of them say anything {seen}\n" + (first if "rejected" in seen else ""))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
