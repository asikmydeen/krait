#!/usr/bin/env python3
"""Statements in which several parts fail: which error comes, in the interpreter and natively.

C leaves open in which order it evaluates operands and arguments, and compilers differ: GCC on
x86-64 begins with the last argument. So the C that Saanru writes has to say it. Here each case is a
statement with parts that fail, each in a way of its own, and with parts that print. A program runs
one case, and an error stops it. Another one runs all of them inside of `attempt`, for which other C
is written. What is printed and the error with its place have to be those of the interpreter.

usage: python3 tests/order_fuzz.py SAANRU [--runs N] [--seed S] [--cc-flags FLAGS] [--keep DIR]
`CC` is the C compiler, as always. A run is a program with 40 cases.
"""
import argparse
import json
import os
import random
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

HEAD = """mod std;
use std::result::Result;
use std::task::{attempt, pause};
use std::vec::Vec;

struct P { x: i64, a: [i64; 3], s: String }
struct R { a: i64, b: i64, c: i64 }
struct Lent { r: &i64, k: i64 }
struct Out { r: &mut i64 }
enum Kind { One(i64), Two(i64, i64), Text(String, i64), Zero }
trait Adds { fn adds(&self, k: i64, l: i64) -> i64; fn sets(&mut self, k: i64) -> i64; }
impl Adds for P {
    fn adds(&self, k: i64, l: i64) -> i64 { self.x - k + l }
    fn sets(&mut self, k: i64) -> i64 { self.x = k; k }
}
impl P {
    fn get(&self, i: i64) -> i64 { self.a[i] }
    fn sum(&self, k: i64, l: i64) -> i64 { self.x + k + l }
    fn put(&mut self, i: i64, k: i64) -> i64 { self.a[i] = k; self.x }
    fn gone(self, k: i64) -> i64 { self.x - k }
}
fn id(k: i64) -> i64 { k }
fn two(k: i64, l: i64) -> i64 { k - l }
fn three(k: i64, l: i64, m: i64) -> i64 { k - l + m }
fn say(k: i64) -> i64 { println("say", k); WAITS k }
fn read(r: &i64, k: i64) -> i64 { r - k }
fn reads(k: i64, r: &i64, q: &i64) -> i64 { k + r - q }
fn write(r: &mut i64, k: i64) -> i64 { r = k; k }
fn swap(r: &mut i64, q: &mut i64) -> i64 { let k = r; r = q; q = k; k }
fn sees(s: &String, k: i64) -> i64 { s.len() + k }
fn looks(p: &P, k: i64) -> i64 { p.x + k }
fn hands(l: Lent) -> i64 { l.r - l.k }
fn puts(o: Out, k: i64) -> i64 { o.r = k; k }
fn peeks(d: &dyn Adds, k: i64) -> i64 { d.adds(k, 1) }
fn pokes(d: &mut dyn Adds, k: i64) -> i64 { d.sets(k) }
fn word(s: str, k: i64) -> String { format("{}{}", [str_from(s), int_to_str(k)]) }
fn both(s: String, t: String) -> String { str_concat(s, t) }
fn count(s: String, k: i64) -> i64 { s.len() - k }
fn total(e: Kind) -> i64 { match e { Kind::One(a) => a, Kind::Two(a, b) => a - b, Kind::Text(s, a) => s.len() + a, Kind::Zero => 0 } }
fn make(k: i64, l: i64) -> P { P { x: k, a: [k, l, 0], s: int_to_str(l) } }
fn row(k: i64) -> [i64; 3] { [k, k & 1, 7] }
fn vec(k: i64) -> Vec<i64> { let mut v = Vec::new(); v.push(k); v.push(k & 1); v }
fn minus() -> fn(i64, i64) -> i64 { |x: i64, y: i64| -> i64 { x - y } }
fn ends(k: i64, l: i64) -> i64 { if k > l { return k - l; } l - k }
"""

# What a case declares if it uses it. Those with an `x` in front are written to and never read by others.
LOCALS = {
    "la": "let la = row(n + 1);",
    "lm": "let lm = [row(n + 1), row(n + 4)];",
    "lv": "let lv = vec(n + 3);",
    "lw": "let mut lw = Vec::new(); lw.push(vec(n)); lw.push(vec(n + 2));",
    "lx": "let mut lx = Vec::new(); lx.push(row(n)); lx.push(row(n + 1));",
    "ls": 'let ls = [word("a", n), word("b", n)];',
    "lt": 'let mut lt = Vec::new(); lt.push(word("c", n)); lt.push(word("d", n));',
    "lp": "let lp = [make(n, 2), make(n + 3, 4)];",
    "lq": "let mut lq = Vec::new(); lq.push(make(n + 5, 6)); lq.push(make(n + 7, 8));",
    "lf": "let lf = [1.5, 2.5];",
    "lu": "let lu = [u, u + 1];",
    "lb": "let lb = [b, 7 as u8];",
    "lo": "let lo = buffer_filled(n + 4, 5);",
    "ly": "let mut ly: Vec<u8> = Vec::new(); ly.push(b); ly.push(7 as u8);",
    "ld": "let mut ld: Vec<dyn Adds> = Vec::new(); ld.push(make(n, 3)); ld.push(make(n + 1, 4));",
    "ra": "let ca = row(n + 2); let ra = &ca;",
    "rm": "let cm = [row(n + 1), row(n + 4)]; let rm = &cm;",
    "rv": "let cv = vec(n + 6); let rv = &cv;",
    "rq": "let mut cq = Vec::new(); cq.push(make(n + 5, 6)); let rq = &cq;",
    "h": "let h = |x: i64, y: i64| -> i64 { x - y + n };",
    "d": "let d: dyn Adds = make(n, 3);",
    "xa": "let mut xa = row(n);",
    "xb": "let mut xb = row(n + 1);",
    "xm": "let mut xm = [row(n + 1), row(n + 4)];",
    "xv": "let mut xv = vec(n);",
    "xw": "let mut xw = Vec::new(); xw.push(vec(n)); xw.push(vec(n + 2));",
    "xs": 'let mut xs = [word("a", n), word("b", n)];',
    "xt": 'let mut xt = Vec::new(); xt.push(word("c", n)); xt.push(word("d", n));',
    "xp": "let mut xp = [make(n, 2), make(n + 3, 4)];",
    "xq": "let mut xq = Vec::new(); xq.push(make(n + 5, 6)); xq.push(make(n + 7, 8));",
    "xo": "let mut xo = buffer_filled(n + 4, 5);",
    "xy": "let mut xy: Vec<i32> = Vec::new(); xy.push(s); xy.push(7 as i32);",
    "xe": "let mut xe: dyn Adds = make(n, 3);",
    "xx": "let mut xx = n;",
    "xz": 'let mut xz = word("z", n);',
}
SHOWN = {"xa", "xb", "xm", "xs", "xx", "xz"}


class Case:
    def __init__(self, r):
        self.r = r
        self.used = []
        self.count = 100
        self.names = 0

    def use(self, name):
        if name not in self.used:
            self.used.append(name)
        return name

    def fresh(self):
        """A number that no other part has, so that each error is another one."""
        self.count += 1
        return self.count

    def pick(self, kinds):
        kinds = {k: v for k, v in kinds.items() if v}
        return self.r.choices(list(kinds), kinds.values())[0]()

    # ---- Numbers.

    def index(self, size, d):
        r = self.r
        return self.pick({
            lambda: str(r.randrange(size)): 4,
            lambda: r.choice(["n", "z"]): 2,
            lambda: f"n + {self.fresh()}": 3,
            lambda: f"n - {self.fresh()}": 1,
            lambda: f"u + {self.fresh()}": 0.6,
            # These fail before anybody looks whether they are inside.
            lambda: f"big + {self.fresh()}": 1.2,
            lambda: f"{self.fresh()} / z": 0.8,
            lambda: self.int(d - 1): 3 if d > 0 else 0,
        })

    def small(self, d):
        """For the size of something: a number that is not large, or none at all."""
        return self.pick({
            lambda: str(self.r.randrange(4)): 2,
            lambda: f"n + {self.fresh()}": 2,
            lambda: f"n - {self.fresh()}": 2,
            lambda: f"{self.fresh()} / z": 2,
            lambda: f"big + {self.fresh()}": 1,
        })

    def place(self, d, mutable=False):
        """An `i64` in a variable."""
        i, use = self.index, self.use
        if mutable:
            return self.pick({
                lambda: f"{use('xa')}[{i(3, d)}]": 3,
                lambda: f"{use('xm')}[{i(2, d)}][{i(3, d)}]": 3,
                lambda: f"{use('xv')}[{i(2, d)}]": 3,
                lambda: f"{use('xw')}[{i(2, d)}][{i(2, d)}]": 3,
                lambda: f"{use('xp')}[{i(2, d)}].x": 2,
                lambda: f"{use('xp')}[{i(2, d)}].a[{i(3, d)}]": 2,
                lambda: f"{use('xq')}[{i(2, d)}].a[{i(3, d)}]": 2,
                lambda: use("xx"): 1,
            })
        return self.pick({
            lambda: f"{use('la')}[{i(3, d)}]": 3,
            lambda: f"{use('ra')}[{i(3, d)}]": 2,
            lambda: f"{use('lm')}[{i(2, d)}][{i(3, d)}]": 3,
            lambda: f"{use('rm')}[{i(2, d)}][{i(3, d)}]": 2,
            lambda: f"{use('lv')}[{i(2, d)}]": 3,
            lambda: f"{use('rv')}[{i(2, d)}]": 2,
            lambda: f"{use('lw')}[{i(2, d)}][{i(2, d)}]": 2,
            lambda: f"{use('lx')}[{i(2, d)}][{i(3, d)}]": 2,
            lambda: f"{use('lp')}[{i(2, d)}].x": 2,
            lambda: f"{use('lp')}[{i(2, d)}].a[{i(3, d)}]": 2,
            lambda: f"{use('lq')}[{i(2, d)}].x": 2,
            lambda: f"{use('lq')}[{i(2, d)}].a[{i(3, d)}]": 2,
            lambda: f"{use('rq')}[{i(1, d)}].a[{i(3, d)}]": 1,
        })

    def simple(self):
        r = self.r
        return self.pick({
            lambda: str(r.randrange(9)): 3,
            lambda: r.choice(["n", "z"]): 3,
            lambda: f"{self.use('la')}[1]": 1,
            lambda: f"id({r.randrange(9)})": 1,
            lambda: f"say({self.fresh()})": 1.5,
            lambda: f"(big + {self.fresh()})": 3,
            lambda: f"(z - big - {self.fresh()})": 1,
            lambda: f"({self.fresh()} / z)": 1,
            lambda: f"({self.fresh()} % z)": 1,
            lambda: f"(big * {self.fresh()})": 1,
            lambda: f"(1 << (n + {self.fresh()}))": 1,
            lambda: f"((s + {self.fresh()}) as i64)": 1,
            lambda: f"((b + {self.fresh()}) as i64)": 1,
            lambda: f"id(big + {self.fresh()})": 1,
            lambda: f"ends(big, n - {self.fresh()})": 1,
            lambda: f'str_parse_int(word("p", {self.fresh()}))': 1,
            lambda: self.place(0): 5,
        })

    def int(self, d):
        if d <= 0 or self.r.random() < 0.15:
            return self.simple()
        r, d, use = self.r, d - 1, self.use
        e = lambda: self.int(d)
        i = lambda size: self.index(size, d)
        return self.pick({
            lambda: self.place(d): 6,
            lambda: f"({e()} {r.choice('+-*/%&|^')} {e()})": 12,
            lambda: f"({e()} {r.choice(['<<', '>>'])} {e()})": 2,
            lambda: f"(-{e()})": 1,
            lambda: f"{r.choice(['min', 'max'])}({e()}, {e()})": 2,
            lambda: f"abs({e()})": 1,
            lambda: f"two({e()}, {e()})": 4,
            lambda: f"three({e()}, {e()}, {e()})": 3,
            lambda: f"read(&{self.place(d)}, {e()})": 4,
            lambda: f"reads({e()}, &{self.place(d)}, &{self.place(d)})": 3,
            lambda: f"write(&mut {self.place(d, True)}, {e()})": 4,
            lambda: f"swap(&mut {use('xa')}[{i(3)}], &mut {use('xb')}[{i(3)}])": 1,
            lambda: f"hands(Lent {{ r: &{self.place(d)}, k: {e()} }})": 1,
            lambda: f"hands(Lent {{ k: {e()}, r: &{self.place(d)} }})": 1,
            lambda: f"puts(Out {{ r: &mut {self.place(d, True)} }}, {e()})": 1,
            lambda: f"peeks(&{use(r.choice(['lp', 'lq', 'ld']))}[{i(2)}], {e()})": 1,
            lambda: f"pokes(&mut {use(r.choice(['xp', 'xq']))}[{i(2)}], {e()})": 1,
            lambda: f"{use('ld')}[{i(2)}].adds({e()}, {e()})": 1,
            lambda: f"{self.owner(d)}.sum({e()}, {e()})": 3,
            lambda: f"{self.owner(d)}.get({e()})": 2,
            lambda: f"{self.owner(d)}.gone({e()})": 1,
            lambda: f"{use(r.choice(['xp', 'xq']))}[{i(2)}].put({e()}, {e()})": 3,
            lambda: f"looks(&{use(r.choice(['lp', 'lq']))}[{i(2)}], {e()})": 2,
            lambda: f"sees(&{use(r.choice(['ls', 'lt']))}[{i(2)}], {e()})": 2,
            lambda: f"{self.struct(d)}.a[{i(3)}]": 2,
            lambda: f"{self.array(d)}[{i(3)}]": 2,
            lambda: f"({e()}, {e()}).{r.randrange(2)}": 1,
            lambda: f"{self.fields('R', {'a': e, 'b': e, 'c': e})}.{r.choice('abc')}": 2,
            lambda: f"(if {self.bool(d)} {{ {e()} }} else {{ {e()} }})": 2,
            lambda: self.block(d): 2,
            lambda: f"(match {e()} {{ 0 => {e()}, _ => {e()} }})": 1,
            lambda: f"(match {e()} {{ 0 | 1 if {self.bool(d)} => {e()}, _ if {self.bool(d)} => {e()}, _ => {e()} }})": 2,
            lambda: f"(match {e()} {{ k @ 0..=9 if {e()} > k => {e()}, k @ (100.. | ..0) => k & {e()}, k => {e()} }})": 2,
            lambda: f"{use('h')}({e()}, {e()})": 2,
            lambda: f"minus()({e()}, {e()})": 1,
            lambda: f"{use('d')}.adds({e()}, {e()})": 2,
            lambda: f"{use('xe')}.sets({e()})": 1,
            lambda: f"count({self.string(d)}, {e()})": 2,
            lambda: f"total({self.enum(d)})": 2,
            lambda: f"{self.string(d)}.len()": 1,
            lambda: f"{self.text(d)}.find({self.text(d)})": 1,
            lambda: f"({self.text(d)}.byte({e()}) as i64)": 1,
            lambda: f"str_parse_int({self.text(d)})": 1,
            lambda: f"({self.float(d)} as i64)": 1,
            lambda: f"({self.unsigned(d)} as i64)": 2,
            lambda: f"({use('lb')}[{i(2)}] as i64)": 1,
            lambda: f"({use('ly')}[{i(2)}] as i64)": 1,
            lambda: f"((({e()}) as i32 + s) as i64)": 1,
            lambda: f"buffer_get({use('lo')}, {i(4)})": 1,
            lambda: f"buffer_len(buffer_filled({self.small(d)}, {e()}))": 1,
            lambda: f"len([{e()}, {e()}])": 0.5,
        })

    def block(self, d):
        self.names += 1
        name = f"y{self.names}"
        return f"{{ let {name} = {self.int(d)}; {name} - {self.int(d)} }}"

    def fields(self, name, fields):
        names = self.r.sample(list(fields), len(fields))
        return f"{name} {{ {', '.join(f'{f}: {fields[f]()}' for f in names)} }}"

    def unsigned(self, d):
        r, d = self.r, d - 1
        kinds = {
            lambda: "u": 1,
            lambda: f"(u + {r.randrange(9)})": 1,
            lambda: f"(u - {self.fresh()})": 2,
            lambda: f"{self.use('lu')}[{self.index(2, d)}]": 2,
        }
        if d > 0:
            kinds |= {
                lambda: f"({self.unsigned(d)} {r.choice('+-*/%&')} {self.unsigned(d)})": 5,
                lambda: f"({self.unsigned(d)} {r.choice(['<<', '>>'])} {self.int(d)})": 1,
                lambda: f"min({self.unsigned(d)}, {self.unsigned(d)})": 1,
                lambda: f"({self.int(d)} as u64)": 1,
            }
        return self.pick(kinds)

    def float(self, d):
        d -= 1
        kinds = {lambda: "1.5": 1, lambda: f"{self.use('lf')}[{self.index(2, d)}]": 3}
        if d > 0:
            kinds |= {
                lambda: f"({self.float(d)} {self.r.choice('+-*/')} {self.float(d)})": 3,
                lambda: f"({self.int(d)} as f64)": 2,
                lambda: f"pow({self.float(d)}, {self.float(d)})": 1,
                lambda: f"min({self.float(d)}, {self.float(d)})": 1,
            }
        return self.pick(kinds)

    def bool(self, d):
        r, d = self.r, d - 1
        sign = lambda: r.choice(["<", "<=", ">", ">=", "==", "!="])
        same = lambda: r.choice(["==", "!="])
        kinds = {lambda: f"{self.int(d)} {sign()} {self.int(d)}": 5}
        if d > 0:
            kinds |= {
                lambda: f"({self.bool(d)} && {self.bool(d)})": 2,
                lambda: f"({self.bool(d)} || {self.bool(d)})": 2,
                lambda: f"!({self.bool(d)})": 1,
                lambda: f"{self.text(d)} {sign()} {self.text(d)}": 3,
                lambda: f"{self.unsigned(d)} {sign()} {self.unsigned(d)}": 1,
                lambda: f"{self.float(d)} {sign()} {self.float(d)}": 1,
                lambda: f"({self.array(d)} {same()} {self.array(d)})": 1,
                lambda: f"(({self.int(d)}, {self.int(d)}) {same()} ({self.int(d)}, {self.int(d)}))": 1,
                lambda: f"{self.text(d)}.contains({self.text(d)})": 1,
                lambda: f"{self.use('lv')}.contains({self.int(d)})": 1,
            }
        return "(" + self.pick(kinds) + ")"

    # ---- What is no number.

    def string(self, d):
        """A `String` that somebody gets."""
        d -= 1
        i, use = (lambda size: self.index(size, d)), self.use
        kinds = {
            lambda: f'word("w", {self.int(d)})': 3,
            lambda: f"int_to_str({self.int(d)})": 2,
            lambda: f"{use('ls')}[{i(2)}]": 3,
            lambda: f"{use('lt')}[{i(2)}]": 3,
            lambda: f"{use('lp')}[{i(2)}].s": 1,
            lambda: f"{use('lq')}[{i(2)}].s": 1,
        }
        if d > 0:
            s, t = (lambda: self.string(d)), (lambda: self.text(d))
            kinds |= {
                lambda: f"word({t()}, {self.int(d)})": 3,
                lambda: f"both({s()}, {s()})": 3,
                lambda: f"str_concat({s()}, {s()})": 2,
                lambda: f"str_from({t()})": 1,
                lambda: f"({t()} + {t()})": 2,
                lambda: f'f"{{{t()}:>4}}{{{self.int(d)}}}<{{{t()}}}>{{{self.float(d)}:.1}}"': 3,
                lambda: f"{t()}.slice({i(3)}, {i(3)})": 3,
                lambda: f"{t()}.trim()": 1,
                lambda: f"{t()}.replace({t()}, {t()})": 1,
                lambda: f'format("{{}}-{{}}", [{s()}, {s()}])': 2,
                lambda: f"float_to_str({self.float(d)}, {i(5)})": 1,
                lambda: f"make({self.int(d)}, {self.int(d)}).s": 1,
                lambda: f"(if {self.bool(d)} {{ {s()} }} else {{ {s()} }})": 1,
            }
        return self.pick(kinds)

    def text(self, d):
        """What only somebody looks at."""
        return self.pick({lambda: "t": 1, lambda: '"b1"': 1, lambda: self.string(d): 5})

    def array(self, d):
        d -= 1
        e = lambda: self.int(d)
        kinds = {
            lambda: f"row({e()})": 2,
            lambda: f"[{e()}, {e()}, {e()}]": 3,
            lambda: f"{self.use('lm')}[{self.index(2, d)}]": 1,
            lambda: f"{self.use('lx')}[{self.index(2, d)}]": 1,
        }
        return self.pick(kinds)

    def struct(self, d):
        d -= 1
        e = lambda: self.int(d)
        kinds = {
            lambda: f"make({e()}, {e()})": 3,
            lambda: self.fields("P", {"x": e, "a": lambda: self.array(d), "s": lambda: self.string(d)}): 2 if d > 0 else 0,
        }
        return self.pick(kinds)

    def owner(self, d):
        """A `P` with methods to call."""
        i = lambda: self.index(2, d - 1)
        return self.pick({lambda: self.struct(d): 2, lambda: f"{self.use('lp')}[{i()}]": 2, lambda: f"{self.use('lq')}[{i()}]": 2})

    def enum(self, d):
        d -= 1
        e = lambda: self.int(d)
        return self.pick({lambda: f"Kind::One({e()})": 1, lambda: f"Kind::Two({e()}, {e()})": 3, lambda: f"Kind::Text({self.string(d)}, {e()})": 3})

    # ---- Statements.

    def statement(self):
        r, use = self.r, self.use
        d = r.randrange(1, 4)
        e = lambda: self.int(d)
        i = lambda size: self.index(size, d - 1)
        any = lambda: self.pick({e: 4, lambda: self.string(d): 2, lambda: self.bool(d): 1, lambda: self.unsigned(d): 1, lambda: self.float(d): 1, lambda: self.array(d): 1})
        return self.pick({
            lambda: f"println({', '.join(any() for _ in range(r.randrange(1, 4)))});": 6,
            lambda: f"let y = {any()}; println(y);": 3,
            lambda: f"let (y, w) = ({e()}, {any()}); println(y, w);": 1,
            lambda: f"{self.place(d, True)} {r.choice(['=', '=', '+=', '-=', '*='])} {e()};": 8,
            lambda: f"{use(r.choice(['xs', 'xt']))}[{i(2)}] = {self.string(d)};": 2,
            lambda: f"{use(r.choice(['xp', 'xq']))}[{i(2)}] = {self.struct(d)};": 2,
            lambda: f"{use(r.choice(['xp', 'xq']))}[{i(2)}].s = {self.string(d)};": 1,
            lambda: f"{use('xw')}[{i(2)}] = vec({e()});": 1,
            lambda: f"str_push({use('xs')}[{i(2)}], {self.text(d)});": 1,
            lambda: f"str_push({use('xt')}[{i(2)}], {self.text(d)});": 1,
            lambda: f"str_push({use('xz')}, {self.text(d)});": 1,
            lambda: f"{use('xz')} {r.choice(['+=', '= xz +'])} {self.text(d)};": 1,
            lambda: f"{use(r.choice(['xs', 'xt']))}[{i(2)}] += {self.text(d)} + {self.text(d)};": 1,
            lambda: f"{use('xv')}.push({e()});": 1,
            lambda: f"{use('xw')}[{i(2)}].push({e()});": 1,
            lambda: f"buffer_set({use('xo')}, {i(4)}, {e()});": 1,
            lambda: f"{use('xy')}[{i(2)}] = ({e()}) as i32;": 1,
            lambda: f"{{ let r = &mut {self.place(d, True)}; r = {e()}; }}": 2,
            lambda: f"{{ let r: &mut dyn Adds = &mut {use(r.choice(['xp', 'xq']))}[{i(2)}]; println(r.sets({e()})); }}": 1,
            lambda: f"for i in {self.small(d)}..{self.small(d)} {{ println(i); if i > 2 {{ break; }} }}": 1,
            lambda: f"if {self.bool(d)} {{ println(\"then\", {e()}); }} else {{ println(\"else\", {e()}); }}": 2,
            lambda: f"let mut k = 0; while {self.bool(d)} && k < 2 {{ k += 1; println(\"round\", {e()}); }}": 2,
            lambda: f"let mut k = 0; while k + {e()} < {e()} {{ k += 1; if k > 2 {{ break; }} }}": 1,
            lambda: f"match {e()} {{ 1 => println(\"one\"), _ => println(\"more\", {e()}), }}": 1,
            lambda: f"match {self.string(d)} {{ \"b0\" => println(\"b\"), _ => println(\"not b\"), }}": 1,
            lambda: f"match {self.enum(d)} {{ Kind::Two(y, w) => println(y, w), Kind::Text(y, w) => println(y, w), _ => println(\"other\"), }}": 2,
            lambda: f"match {self.enum(d)} {{ Kind::Two(y, w) if y {r.choice('<>')} w + {e()} => println(y, w), Kind::One(y) | Kind::Two(y, _) | Kind::Two(_, y) if y - {e()} > {e()} => println(y), Kind::Text(y, w) if {self.bool(d)} && y.len() > w => println(y, w), Kind::Text(y, _) if y.contains({self.text(d)}) => println(y), _ if {self.bool(d)} => println(\"other\"), _ => println(\"none\"), }}": 3,
            lambda: f"match {self.string(d)} {{ \"b0\" if {self.bool(d)} => println(\"b\"), k if k > {self.text(d)} => println(k), _ if {self.bool(d)} => println(\"some\"), k => println(k, {e()}), }}": 1,
            lambda: f"match ({self.enum(d)}, {self.string(d)}) {{ (Kind::Text(y, 0..=9), w) if w > {self.text(d)} => println(y, w), (Kind::Two(y, _) | Kind::Text(_, y), _) if y - {e()} > 0 => println(y), (y @ Kind::Two(1.., _), \"b0\") => println(total(y)), (_, w) => println(w, {e()}), }}": 2,
            lambda: f"match ({self.struct(d)}) {{ P {{ x: 0..=4, s: y, .. }} if {self.bool(d)} => println(y, {e()}), P {{ s: \"b0\", x: y, .. }} => println(y), P {{ a: y, .. }} => println(y), }}": 2,
            lambda: f"let P {{ s: y, x: w, .. }} = {self.struct(d)}; println(y, w, {e()});": 1,
            lambda: f"let (y, P {{ a: w, .. }}) = ({self.string(d)}, {self.struct(d)}); println(w, y);": 1,
            lambda: f"assert({self.bool(d)}, {self.string(d)});": 1,
            lambda: f"println(ends({e()}, {e()}), {any()});": 1,
        })

    def text_of(self, k):
        body = self.statement()
        before = "".join(LOCALS[name] + " " for name in self.used)
        after = "".join(f" println({name});" for name in self.used if name in SHOWN)
        return f"fn case{k}(n: i64, z: i64, big: i64, u: u64, s: i32, b: u8, t: str) {{ {before}{body}{after} }}\n"


CASES = 40
GIVEN = 'n, n, 9223372036854775807 - n, (n as u64), (2147483647 - n) as i32, (250 + n) as u8, "ab0"'
ONE = "fn main() {\n    let n = arg_count() - 2;\n    let at = str_parse_int(arg(1));\n"
ALL = """fn told(k: i64, r: Result<i64, String>) { match r { Result::Ok(n) => println(k, "ok", n), Result::Err(e) => println(k, e) } }
fn main() {
    let n = arg_count() - 1;
"""


def programs(seed, cases):
    # In some programs there are other tasks, so that the interpreter takes its other way through an
    # expression: that of code that may have to wait.
    head = HEAD.replace("WAITS", "pause();" if seed % 4 == 0 else "")
    text = "".join(cases.values())
    one = ONE + "".join(f"    if at == {k} {{ case{k}({GIVEN}); }}\n" for k in cases) + "}\n"
    all = ALL + "".join(f"    told({k}, attempt(|| -> i64 {{ case{k}({GIVEN}); {k} }}));\n" for k in cases) + "}\n"
    return head + text + one, head + text + all


def accepted(saanru, seed, src):
    """The cases of this seed that compile."""
    r = random.Random(seed)
    cases = {k: Case(r).text_of(k) for k in range(CASES)}
    first = HEAD.count("\n") + 1
    for _ in range(6):
        lines = list(cases)
        src.write_text(programs(seed, cases)[0])
        checked = subprocess.run([saanru, "check", "--json", src], capture_output=True, text=True, timeout=120)
        if checked.returncode == 0:
            return cases
        at = {json.loads(l)["line"] - first for l in checked.stdout.splitlines() if '"code"' in l}
        for i in at:
            if 0 <= i < len(lines):
                cases.pop(lines[i], None)
        if not any(0 <= i < len(lines) for i in at):
            raise SystemExit(f"FAIL (seed {seed}): {checked.stdout}{checked.stderr}")
    return {}


def ran(command):
    p = subprocess.run(command, capture_output=True, text=True, timeout=120)
    # `saanru` shows the line of the program as well.
    error = re.findall(r"^(?:runtime error.*|  --> .*)$", p.stderr, re.M)
    return p.returncode, p.stdout, "\n".join(error) or p.stderr


def one(saanru, flags, seed, tmp, keep):
    src = [Path(tmp) / f"o{seed}_{how}.snru" for how in ("one", "all")]
    cases = accepted(saanru, seed, src[0])
    out = []
    failed = 0
    for path, text in zip(src, programs(seed, cases)):
        path.write_text(text)
        built = subprocess.run([saanru, "build", path, "-o", path.with_suffix(""), *flags], capture_output=True, text=True, timeout=300)
        if built.returncode:
            return len(cases), 0, [f"seed {seed}: it does not build: {(built.stdout + built.stderr)[:1500]}"]
    for k in cases:
        want = ran([saanru, "run", "--interp", src[0], "--", str(k)])
        got = ran([src[0].with_suffix(""), str(k)])
        failed += want[0] == 2
        if want != got:
            out.append(f"seed {seed}, case {k}: {cases[k]}  interpreter: {want}\n  native code: {got}")
    want, got = ran([saanru, "run", "--interp", src[1]]), ran([src[1].with_suffix("")])
    if want != got:
        a, b = want[1].split("\n"), got[1].split("\n")
        at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)) - 1)
        # The line that ends a case begins with its number.
        k = next((int(l.split()[0]) for l in a[at:] if l.split() and l.split()[0].isdigit()), None)
        out.append(f"seed {seed}, inside of `attempt`, case {k}: {cases.get(k)}  interpreter: {a[at]} {want[0]} {want[2]}\n  native code: {b[at]} {got[0]} {got[2]}")
    if out and keep:
        for path in src:
            (Path(keep) / path.name).write_text(path.read_text())
    for path in src:
        path.unlink()
        path.with_suffix("").unlink()
    return len(cases), failed, out


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("saanru")
    ap.add_argument("--runs", type=int, default=20)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--cc-flags", default="-O0")
    ap.add_argument("--keep", help="where to put the programs that differ")
    args = ap.parse_args()
    saanru = os.path.abspath(args.saanru)
    flags = ["--cc-flags", args.cc_flags] if args.cc_flags else []
    cases = failed = 0
    bad = []
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        seeds = range(args.seed, args.seed + args.runs)
        for n, f, out in pool.map(lambda s: one(saanru, flags, s, tmp, args.keep), seeds):
            cases, failed, bad = cases + n, failed + f, bad + out
    for text in bad[:5]:
        print("FAIL", text)
    print(f"order: {cases} cases in {args.runs} programs, {failed} of them fail; {len(bad)} differ")
    if cases < args.runs * CASES * 3 // 4:
        print("FAIL: too many cases do not compile")
        return 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
