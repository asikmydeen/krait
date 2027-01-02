#!/usr/bin/env python3
"""Random programs with tasks, in the interpreter and natively.

Tasks start tasks, wait for each other, for channels and for timers, use variables of others, fail
inside and outside of `attempt`, and clean up. They also send to ports, from threads as well: those are joined
at once, as only then both send in the same order. Which one goes on is decided twice, in
`runtime/task.c` and in `src/interp/tasks.rs`, so what the program prints, how it ends and with
which error have to be the same. Both have a clock that passes only while every task waits.

With --web such programs also run as those of a page do, in Node.js, and have no threads.

usage: python3 tests/task_fuzz.py [--runs N] [--seed S] [--keep DIR] [--web]
"""
import argparse
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target/release/saanru"
sys.path.append(str(ROOT / "tests/web"))
import node

HEAD = """mod std;
use std::result::{Maybe, Result};
use std::task::{attempt, finally, pause, Channel, Port, Shared, Task};
use std::vec::Vec;

struct World { a: Channel<i64>, b: Channel<i64>, n: Shared<i64>, p: Port<i64>, q: Port<Vec<String>> }
impl World { fn clone(&self) -> World { World { a: self.a.clone(), b: self.b.clone(), n: self.n.clone(), p: self.p.clone(), q: self.q.clone() } } }
struct Pair { x: i64, v: [i64; 3] }
struct Held { task: Task<i64>, more: i64 }
struct Out { r: &mut i64 }
trait More { fn more(&self) -> i64; }
impl More for Held { fn more(&self) -> i64 { self.more } }

fn got(m: Maybe<i64>) -> i64 { match m { Maybe::Yes(x) => x, Maybe::No => -1 } }
fn told(r: Result<i64, String>) { match r { Result::Ok(n) => println("ok", n), Result::Err(e) => println("error", e) } }
fn at(v: [i64; 3], i: i64) -> i64 { v[i] }
fn words(n: i64) -> Vec<String> { let mut v = Vec::new(); v.push(int_to_str(n)); v.push(str_from("word")); v }
fn read(m: Maybe<Vec<String>>) -> i64 { match m { Maybe::Yes(v) => str_parse_int(v[0]) + v.len(), Maybe::No => -2 } }
fn say(n: i64) -> i64 { println("say", n); n }
fn eat(t: Task<i64>) { println("eat"); }
fn give(t: Task<i64>, n: i64) -> i64 { println("give", n); t.await + n }
fn look(t: &Task<i64>) -> bool { t.is_done() }
fn asks(f: fn() -> bool) -> bool { println("asks"); let done = f(); println("asked"); done }
fn ignores(f: fn() -> bool) -> i64 { println("ignores"); 1 }
fn unpack(h: Held) -> i64 { println("unpack", h.more); h.task.await }
fn later(n: i64) -> Task<i64> { async { pause(); println("later", n); n } }
fn add(r: &mut i64, k: i64) -> i64 { pause(); r += k; r }
impl Pair {
    fn sum(&self) -> i64 { pause(); self.x + self.v[0] + self.v[1] + self.v[2] }
    fn grow(&mut self, w: &World, k: i64) -> i64 {
        self.x += k;
        let i = abs(self.x) % 3;
        w.n.set(w.n.get() + 1);
        self.v[i] = { pause(); self.v[i] + k };
        self.x
    }
}
"""
THREADS = """// Only what there is room for: a thread of the interpreter always has some.
fn from_thread(to: &Port<i64>, room: i64, n: i64, k: i64) {
    let t = spawn(|| { for i in 0..k { if to.len() < room { to.send(n + i); } } });
    join(t);
}
"""


class Scope:
    """What the code at some place can use."""

    def __init__(self, world, outer=None):
        self.world = world              # a `World`, or a reference to one
        self.ints = []                  # variables with a number, that are not lent
        self.own = set()                # those that this function has declared as `mut`
        self.pairs = []                 # variables with a `Pair`, of this function
        self.tasks = []                 # variables with a task, that can be given away
        self.seen = []                  # tasks that can only be looked at
        self.calls = []                 # closures
        self.caught = False             # an error ends less than the program
        self.loop = False
        self.first = False              # in `main`: when that waits for ever, not much happens
        if outer:
            self.ints = list(outer.ints)
            self.calls = list(outer.calls)
            self.caught = outer.caught


class Maker:
    def __init__(self, r, threads):
        self.r = r
        self.threads = threads
        self.count = 0
        self.left = r.randrange(15, 90)  # how many statements there may be
        self.functions = []
        self.room = r.randrange(1, 5)   # of the port for numbers

    def name(self, kind):
        self.count += 1
        return f"{kind}{self.count}"

    def chance(self, p):
        return self.r.random() < p

    # ---- Numbers.

    def number(self, s, depth):
        r = self.r
        simple = [str(r.randrange(0, 9))] + s.ints * 2 + [f"{s.world}.n.get()"]
        if s.pairs:
            p = r.choice(s.pairs)
            simple += [f"{p}.x", f"{p}.v[{r.randrange(3)}]"]
        if depth <= 0 or self.chance(0.35):
            return r.choice(simple)
        d = depth - 1
        kinds = {
            "sum": 5, "try": 3, "receive": 1 if s.first else 2, "port": 3, "async": 4, "say": 2, "value": 2, "if": 2, "index": 3, "add": 1, "later": 2,
            "fail": 3 if s.caught else 0.2, "await": 6 if s.tasks else 0, "timed": 2 if s.tasks or s.seen else 0,
            "call": 3 if s.calls else 0, "function": 3 if self.functions else 0, "pair": 3 if s.pairs else 0, "give": 2 if s.tasks else 0,
            "held": 1, "finally": 1, "attempt": 1, "part": 3 if s.tasks else 0,
        }
        kind = r.choices(list(kinds), kinds.values())[0]
        if kind == "sum":
            return f"({self.number(s, d)} {r.choice(['+', '-', '+'])} {self.number(s, d)})"
        if kind == "try":
            return f"got({s.world}.{r.choice('ab')}.try_receive())"
        if kind == "receive":
            return f"got({s.world}.{r.choice('ab')}.receive())"
        if kind == "port":
            how = r.choice(["try_receive", "try_receive"] + ["receive"] * (not s.first))
            return r.choice([f"got({s.world}.p.{how}())", f"got({s.world}.p.{how}())", f"read({s.world}.q.{how}())", f"{s.world}.p.len()"])
        if kind == "say":
            return f"say({self.number(s, d)})"
        if kind == "add":
            v = self.name("k")
            return f"{{ let mut {v} = {self.number(s, d)}; add(&mut {v}, {self.number(s, d)}) + {v} }}"
        if kind == "later":
            return f"later({self.number(s, d)}).await"
        if kind == "await":
            return f"{self.take(s)}.await"
        if kind == "give":
            return f"give({self.take(s)}, {self.number(s, d)})"
        if kind == "timed":
            t = r.choice(s.tasks + s.seen)
            return f"got({t}.await_for({r.choice([0, 0, 1, 3])}))"
        if kind == "call":
            return f"{r.choice(s.calls)}({self.number(s, d)})"
        if kind == "function":
            return f"{r.choice(self.functions)}({self.lent(s)}, {self.number(s, d)})"
        if kind == "pair":
            p = r.choice(s.pairs)
            return r.choice([f"{p}.sum()", f"{p}.grow({self.lent(s)}, {self.number(Scope(s.world), 0)})"])
        if kind == "fail":
            return f"at([1, 2, 3], abs({self.number(s, d)}) % 5)"
        if kind == "index":
            v = f"[{', '.join(self.number(s, d) for _ in range(3))}]"
            if s.pairs and self.chance(0.6):
                v = f"{r.choice(s.pairs)}.v"
            return f"{v}[abs({self.number(s, d)}) % 3]"
        if kind == "value":
            return self.value(s, d)
        if kind == "if":
            c = self.condition(s, d)
            a, b = self.branches(s, lambda s: self.value(s, d))
            return f"if {c} {a} else {b}"
        if kind == "async":
            head, body = self.task(s, d)
            return f"{{ {head} {body}.await }}" if head else f"{body}.await"
        if kind == "held":
            head, body = self.task(s, d)
            return f"{{ {head} unpack(Held {{ more: {self.number(s, 0)}, task: {body} }}) }}"
        if kind == "finally":
            return f"{{ {self.closure_pair(s, d)} }}"
        if kind == "part":
            # Of a value without a name, which is there until the statement ends.
            held = f"Held {{ task: {self.take(s)}, more: {self.number(s, d)} }}"
            return r.choice([f"{held}.more", f"{held}.more()", f"got({held}.task.await_for(1))", f"got([later(2), {held}.task][{r.randrange(2)}].await_for(1))", f"({held}, {self.number(s, 0)}).1"])
        head, body = self.closure(s, d, True)
        return f"{{ {head} attempt({body}).unwrap_or(-7) }}"

    def take(self, s):
        t = self.r.choice(s.tasks)
        s.tasks.remove(t)
        return t

    def lent(self, s):
        """The world for a parameter that is a reference."""
        return s.world if s.world.startswith("r") else f"&{s.world}"

    def condition(self, s, depth):
        a = f"({self.number(s, depth - 1)}) {self.r.choice(['<', '>', '==', '!='])} ({self.number(s, depth - 1)})"
        x = self.r.random()
        if x < 0.2:
            return f"{a} && ({self.number(s, depth - 1)}) > 1"
        if x < 0.4:
            return f"{a} || ({self.number(s, depth - 1)}) > 3"
        if x < 0.5 and (s.tasks or s.seen):
            return f"look(&{self.r.choice(s.tasks + s.seen)})"
        return a

    def branches(self, s, make):
        """Two pieces of code of which one runs. What either gives away is gone after them."""
        tasks = list(s.tasks)
        a = make(s)
        rest, s.tasks = s.tasks, list(tasks)
        b = make(s)
        s.tasks = [t for t in tasks if t in rest and t in s.tasks]
        return a, b

    def value(self, s, depth):
        inner = self.inside(s)
        lines = self.block(inner, depth, self.r.randrange(0, 3))
        last = self.number(inner, depth)
        self.back(s, inner)
        return "{ " + " ".join(lines) + f" {last} }}"

    def inside(self, s):
        """The scope of a block in the same function."""
        inner = Scope(s.world, s)
        inner.own, inner.pairs, inner.tasks, inner.seen = set(s.own), list(s.pairs), list(s.tasks), list(s.seen)
        inner.loop, inner.first = s.loop, s.first
        return inner

    def back(self, s, inner):
        s.tasks = [t for t in s.tasks if t in inner.tasks]

    # ---- Closures and tasks.

    def closure(self, s, depth, caught, takes=0.4):
        """Code before a closure without parameters, and the closure. It gives a number."""
        head, inner = "", Scope(s.world, s)
        if not s.world.startswith("r"):
            inner.world = self.name("rw")
            head = f"let {inner.world} = &{s.world};"
        inner.caught = caught or s.caught
        if s.tasks and not s.loop and self.chance(takes):
            inner.tasks = [self.take(s)]
        lines = self.block(inner, depth, self.r.randrange(0, 4))
        return head, "|| -> i64 { " + " ".join(lines) + f" {self.number(inner, depth)} }}"

    def closure_pair(self, s, depth):
        head, work = self.closure(s, depth, False)
        inner = Scope(s.world if s.world.startswith("r") else head.split()[1], s)
        inner.caught = True
        lines = self.block(inner, min(depth, 1), self.r.randrange(0, 3))
        return f"{head} finally({work}, || {{ println(\"{self.name('cleanup')}\"); {' '.join(lines)} }})"

    def task(self, s, depth, lends=None):
        """Code before an `async`, and that."""
        lends = self.chance(0.4) if lends is None else lends
        inner = Scope(self.name("rw" if lends else "w"), s)
        head = f"let {inner.world} = &{s.world};" if lends else f"let {inner.world} = {s.world}.clone();"
        if s.tasks and not s.loop and self.chance(0.3):
            inner.tasks = [self.take(s)]
        lines = self.block(inner, depth, self.r.randrange(0, 4))
        return head, "async { " + " ".join(lines) + f" {self.number(inner, depth)} }}"

    # ---- Statements.

    def block(self, s, depth, n):
        out = []
        for _ in range(n):
            if self.left <= 0:
                break
            self.left -= 1
            out.append(self.statement(s, depth))
            if out[-1].startswith("return") or out[-1] in ("break;", "continue;"):
                break
        return out

    def statement(self, s, depth):
        r, d = self.r, depth - 1
        kinds = {
            "print": 8, "pause": 5, "sleep": 4, "send": 3 if s.first else 6, "post": 5, "thread": 1 if self.threads else 0, "close": 0.3, "set": 2, "let": 5, "pair": 2, "assign": 3 if s.own else 0,
            "match": 1 if s.first else 2, "drop": 1.5 if s.tasks else 0, "own": 6 if s.tasks else 0, "leave": 1 if s.loop else 0,
        }
        if depth > 0:
            kinds |= {"task": 9, "forget": 3, "if": 3, "loop": 3, "attempt": 5, "finally": 2, "lend": 3 if s.own else 0, "block": 2, "closure": 2, "try": 1, "struct": 1 if s.own else 0}
        kind = r.choices(list(kinds), kinds.values())[0]
        if kind == "print":
            return f"println(\"{self.name('p')}\", {', '.join(self.number(s, depth) for _ in range(r.randrange(1, 3)))});"
        if kind == "pause":
            return "pause();"
        if kind == "sleep":
            return f"sleep_ms({r.choice([0, 1, 1, 2, 3, 5])});"
        if kind == "send":
            call = f"{s.world}.{r.choice('ab')}.send({self.number(s, d)})"
            return f"println(\"{self.name('sent')}\", {call});" if self.chance(0.4) else call + ";"
        if kind == "post":
            way = r.choice(["send", "send", "send_waiting"])
            port, value = r.choice([("p", self.number(s, d)), ("q", f"words({self.number(s, d)})")])
            call = f"{s.world}.{port}.{way}({value})"
            return f"println(\"{self.name('posted')}\", {call});" if self.chance(0.4) else call + ";"
        if kind == "thread":
            return f"from_thread(&{s.world}.p, {self.room}, {self.number(s, 0)}, {r.randrange(1, 4)});"
        if kind == "close":
            return f"{s.world}.{r.choice('abpq')}.close();"
        if kind == "set":
            return f"{s.world}.n.set({self.number(s, d)});"
        if kind == "let":
            v = self.name("x")
            text = f"let mut {v} = {self.number(s, depth)};"
            s.ints.append(v)
            s.own.add(v)
            return text
        if kind == "pair":
            v = self.name("q")
            text = f"let mut {v} = Pair {{ v: [{self.number(s, d)}, {self.number(s, d)}, 0], x: {self.number(s, d)} }};"
            s.pairs.append(v)
            return text
        if kind == "assign":
            v = r.choice(sorted(s.own))
            if s.pairs and self.chance(0.5):
                p = r.choice(s.pairs)
                return f"{p}.v[abs({self.number(s, d)}) % 3] {r.choice(['=', '+='])} {self.number(s, d)};"
            return f"{v} {r.choice(['=', '+=', '-='])} {self.number(s, depth)};"
        if kind == "match":
            v = self.name("m")
            inner = self.inside(s)
            inner.ints.append(v)
            text = f"match {s.world}.{r.choice('ab')}.{r.choice(['receive', 'try_receive', 'try_receive'])}() {{ Maybe::Yes({v}) => {{ {' '.join(self.block(inner, d, 2))} println(\"{self.name('yes')}\", {v}); }} Maybe::No => println(\"{self.name('no')}\"), }}"
            self.back(s, inner)
            return text
        if kind == "drop":
            t = self.take(s)
            return r.choice([f"eat({t});", f"{{ let {self.name('u')} = {t}; println(\"moved\"); }}", f"println(give({t}, 1));"])
        if kind == "own":
            return self.owner(self.take(s), self.name("o"), self.name("p"), [self.number(s, d) for _ in range(2)])
        if kind == "leave":
            return f"if {self.condition(s, 0)} {{ {r.choice(['break;', 'continue;'])} }}"
        if kind == "task":
            head, body = self.task(s, d)
            t = self.name("t")
            s.tasks.append(t)
            return f"{head} let {t} = {body};"
        if kind == "forget":
            head, body = self.task(s, d)
            return f"{head} {body};"
        if kind == "if":
            c = self.condition(s, d)

            def branch(s):
                inner = self.inside(s)
                lines = self.block(inner, d, r.randrange(0, 4))
                self.back(s, inner)
                return "{ " + " ".join(lines) + " }"
            a, b = self.branches(s, branch)
            return f"if {c} {a} else {b}"
        if kind == "loop":
            inner = self.inside(s)
            i = self.name("i")
            # What a round gives away is gone in the next one.
            inner.seen, inner.tasks, inner.loop = s.seen + s.tasks, [], True
            inner.ints.append(i)
            return f"for {i} in 0..{r.randrange(1, 4)} {{ {' '.join(self.block(inner, d, r.randrange(1, 4)))} }}"
        if kind == "attempt":
            head, body = self.closure(s, d, True)
            return f"{head} told(attempt({body}));"
        if kind == "finally":
            return f"{{ let {self.name('y')} = {{ {self.closure_pair(s, d)} }}; }}"
        if kind == "try":
            head, body = self.closure(s, d, True)
            v = self.name("e")
            return f"{head} if let Result::Err({v}) = attempt({body}) {{ println(\"{self.name('err')}\", {v}); }}"
        if kind == "block":
            inner = self.inside(s)
            lines = self.block(inner, d, r.randrange(1, 5))
            self.back(s, inner)
            return "{ " + " ".join(lines) + " }"
        if kind == "closure":
            f, n = self.name("f"), self.name("n")
            inner = Scope(s.world, s)
            head = ""
            if not s.world.startswith("r"):
                inner.world = self.name("rw")
                head = f"let {inner.world} = &{s.world}; "
            inner.ints.append(n)
            text = f"{head}let {f} = |{n}: i64| -> i64 {{ {' '.join(self.block(inner, min(d, 1), 2))} {self.number(inner, min(d, 1))} }};"
            s.calls.append(f)
            return text
        # A task, or a function, changes a variable of this one.
        v = r.choice(sorted(s.own))
        m = self.name("m")
        inner = self.inside(s)
        inner.ints = [x for x in inner.ints if x != v]
        inner.own.discard(v)
        inner.calls, inner.tasks = [], []
        if kind == "struct":
            return f"{{ let {m} = Out {{ r: &mut {v} }}; {' '.join(self.block(inner, 0, 2))} {m}.r += {self.number(inner, 0)}; }} println(\"{self.name('v')}\", {v});"
        head, body = self.task(inner, d)
        there = Scope(head.split()[1])
        first = " ".join(self.block(there, 0, 1))
        body = body.replace("async {", f"async {{ {first} {m} {r.choice(['+=', '='])} {self.number(there, 0)}; pause();", 1)
        t = self.name("t")
        rest = self.block(inner, d, r.randrange(0, 3))
        end = r.choice(["", "", f"println(\"{self.name('w')}\", {t}.await);", f"eat({t});"])
        return f"{{ let {m} = &mut {v}; {head} let {t} = {body}; {' '.join(rest)} {end} }} println(\"{self.name('v')}\", {v});"

    def owner(self, t, v, p, n):
        """Something that gets the task `t`, and gives it up at another place."""
        done = f"println(\"{p}\", {v}.is_done());"
        return self.r.choice([
            f"{{ let {v} = || -> bool {{ look(&{t}) }}; println(\"{p}\", {v}(), {n[0]}); }}",
            f"{{ let {v} = |t: Task<i64>| -> i64 {{ println(\"{p}\"); 1 }}; println({v}({t}), {n[0]}); }}",
            f"println(\"{p}\", {self.r.choice(['asks', 'ignores'])}(|| -> bool {{ look(&{t}) }}), {n[0]});",
            f"{{ let {v}: dyn More = Held {{ task: {t}, more: {n[0]} }}; println(\"{p}\", {v}.more(), {n[1]}); }}",
            f"{{ let {v}h = Held {{ task: {t}, more: {n[0]} }}; {{ let {v} = {v}h.task; {done} }} println({v}h.more); }}",
            f"println(\"{p}\", Held {{ task: {t}, more: {n[0]} }}.more, {n[1]});",
            f"for {v} in [{t}, later({n[0]})] {{ {done} }}",
            f"{{ let {v}m = Maybe::Yes({t}); match {v}m {{ Maybe::Yes({v}) => {{ {done} }} Maybe::No => println(\"none\"), }} println({n[0]}); }}",
            f"{{ let {v}c: Channel<Task<i64>> = Channel::new(1); {v}c.send({t}); println(\"{p}\", {n[0]}); }}",
            f"{{ let {v}s = Shared::new(Maybe::Yes({t})); {v}s.set(Maybe::No); println(\"{p}\", {n[0]}); }}",
            f"{{ let mut {v} = later({n[0]}); println(\"{p}\", {n[1]}); {v} = later(3); {done} eat({t}); }}",
        ])

    def program(self):
        r = self.r
        text = HEAD + (THREADS if self.threads else "")
        for _ in range(r.randrange(0, 3)):
            f = self.name("fn")
            s = Scope("rw")
            s.ints.append("n")
            lines = self.block(s, 1, r.randrange(1, 4))
            text += f"fn {f}(rw: &World, n: i64) -> i64 {{ {' '.join(lines)} {self.number(s, 1)} }}\n"
            self.functions.append(f)
        s = Scope("w0")
        lines = [f"let w0 = World {{ a: Channel::new({r.randrange(1, 4)}), b: Channel::new({r.randrange(1, 3)}), n: Shared::new(0), p: Port::new({self.room}), q: Port::new({r.randrange(1, 4)}) }};"]
        lines += ["w0.a.send(5);"] * r.randrange(2)
        s.first = True
        # These keep things going for some time.
        if self.chance(0.6):
            lines.append("let wa = w0.clone(); async { for i in 0..15 { sleep_ms(2); println(\"takes\", got(wa.a.receive())); } };")
        if self.chance(0.6):
            lines.append("let wb = w0.clone(); async { for i in 0..15 { sleep_ms(3); println(\"brings\", wb.b.send(100 + i)); } };")
        if self.chance(0.6):
            lines.append("let wp = w0.clone(); async { for i in 0..15 { sleep_ms(2); println(\"posts\", wp.p.send_waiting(200 + i), wp.q.send(words(i))); } };")
        if self.chance(0.4):
            lines.append("let wq = w0.clone(); async { while let Maybe::Yes(x) = wq.p.receive() { println(\"hears\", x, read(wq.q.try_receive())); pause(); } };")
        lines += self.block(s, r.randrange(2, 5), 40)
        lines += [f"println(\"last\", {t}.await);" for t in s.tasks if self.chance(0.7)]
        return text + "fn main() {\n    " + "\n    ".join(lines) + "\n    println(\"end\");\n}\n"


def run(src, how, tmp):
    env = dict(os.environ, SAANRU_CACHE=str(Path(tmp) / "cache"), SAANRU_TEST_CLOCK="1")
    try:
        p = subprocess.run([BIN, "run", *how, src], capture_output=True, text=True, timeout=600, env=env)
    except subprocess.TimeoutExpired:
        return "no end", "", ""
    return p.returncode, p.stdout, p.stderr


NATIVE = ["--cc-flags", f"-O0 -include {ROOT / 'tests/test_clock.h'}"]
# The C of a program for the web is compiled as C++ there, which can go wrong only with -O.
WEB = ["--opt-level", "1", "--cc-flags", f"-include {ROOT / 'tests/test_clock.h'}"]


def one(seed, tmp, web):
    text = Maker(random.Random(seed), not web).program()
    src = Path(tmp) / f"p{seed}.snru"
    src.write_text(text)
    want = run(src, ["--interp"], tmp)
    if want[0] == 1:
        return "rejected", want[2][:400] + "\n" + text
    got = {"native code": run(src, NATIVE, tmp)}
    if web:
        module, why = node.build(BIN, src, Path(tmp) / f"web{seed}", WEB)
        got["the web"] = node.run(module) if module else (1, "", why)
        # What is built says where an error is. `run` shows the line as well.
        if got["the web"] == (want[0], want[1], re.sub(r"(?s)\n +\|\n.*", "\n", want[2])):
            del got["the web"]
        shutil.rmtree(Path(tmp) / f"web{seed}", ignore_errors=True)
    for where, what in got.items():
        if what != want:
            shown = lambda x: f"status {x[0]}\n{x[1]}{x[2][:1500]}"
            return "FAIL", f"the interpreter:\n{shown(want)}\n{where}:\n{shown(what)}\n{text}"
    src.unlink()
    if want[0] == 0:
        return "ends", ""
    return ("deadlock" if "E_RUNTIME_DEADLOCK" in want[2] else "error"), ""


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=100)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--keep", help="where to put the programs that fail")
    ap.add_argument("--web", action="store_true")
    ap.add_argument("--saanru", type=Path, default=BIN, help="the compiler to test")
    args = ap.parse_args()
    globals()["BIN"] = args.saanru
    if args.web and node.missing():
        print(f"task fuzz: not for the web, which needs {node.missing()}")
        args.web = False
    seen, bad, first = {}, 0, ""
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        seeds = range(args.seed, args.seed + args.runs)
        for seed, (what, text) in zip(seeds, pool.map(lambda s: one(s, tmp, args.web), seeds)):
            seen[what] = seen.get(what, 0) + 1
            if what == "FAIL":
                bad += 1
                if bad <= 3:
                    print(f"FAIL (seed {seed}): {text}")
                if args.keep:
                    Path(args.keep, f"t{seed}.snru").write_text(text.split("\nmod std;", 1)[1].join(["mod std;", ""]))
            if what == "rejected" and not first:
                first = f"(seed {seed}) {text}"
    print(f"task fuzz: {args.runs} programs; {seen}")
    if seen.get("rejected", 0) * 4 > args.runs:
        print("FAIL: too many programs do not compile, such as\n" + first)
        return 1
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
