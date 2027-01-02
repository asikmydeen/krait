#!/usr/bin/env python3
"""Random windows: random `ui { }` in random functions, and random events.

Each program is a model, some functions with `ui { }`, and a list of events. This script
works out by itself what the window has to show after each of them, and which message an
event sends. The program does the same with `std::ui::test`, interpreted and as native code
with AddressSanitizer and UBSan. So it finds an element that is not updated, a branch or a
row that is taken for another one, an event that reaches the wrong element, and a difference
between the two backends. Elements also have random classes and properties of CSS, and the
pointer and the focus move. Some elements are in windows of their own, which come and go with the model, and which the
user closes and makes larger. The window compares all places and looks with those in a new window after
each event, and both backends have to give the same ones at the end. An event that leaves the model as it was must change no element.

usage: python3 tests/ui_fuzz.py [--runs N] [--seed S] [--keep DIR] [--saanru FILE]
"""

import argparse
import copy
import json
import os
import random
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORDS = ["", "a", "bee", "say \"hi\"", "é", "x y"]

CSS = """.a { padding: 4px; color: red } .b { font-size: 20px; line-height: 1.2 } .c { background: #123456; flex: 1 }
.d:hover { width: 60px; color: blue } .e:focus-within { border: 3px solid lime; font-weight: 700 } .f:active { gap: 9px }
.g { letter-spacing: 0.1em } .g:disabled { opacity: 0.5 } .h:checked { margin: 5px } .i:placeholder-shown { height: 50px }
@media (width >= 200px) { .j { display: grid; grid-template-columns: 1fr 2fr } } @media (prefers-color-scheme: dark) { .k { color: white; padding: 1px } }
.l { min-height: 10vh; max-width: 50vw } .m { position: absolute; inset: 3px }
"""
LETTERS = "abcdefghijklm"

HEAD = """mod std;
use std::result::Maybe;
use std::ui::{Key, KeyCode, Ui};
use std::vec::Vec;

struct Item { id: i64, name: String, tags: Vec<String> }
enum Page { First, Second(i64), Third(String) }
struct Model { n0: i64, n1: i64, b0: bool, b1: bool, s0: String, s1: String, note: Maybe<String>, page: Page, items: Vec<Item> }
enum Msg { Num(i64, i64), Flip(bool), Word(String), Other(String), Note(i64), Go(i64), Push(i64), Drop(i64), Turn(i64), Name(i64, String), Tag(i64), Nothing }

fn update(m: &mut Model, msg: Msg) {
    match msg {
        Msg::Num(which, by) => { if which % 2 == 0 { m.n0 = (m.n0 + by) % 7; } else { m.n1 = (m.n1 + by) % 5; } }
        Msg::Flip(on) => { m.b0 = on; m.b1 = !m.b1; }
        Msg::Word(s) => { m.s0 = s; }
        Msg::Other(s) => { m.s1 = format("{}.", [s]); }
        Msg::Note(x) => { m.note = if x % 2 == 0 { Maybe::No } else { Maybe::Yes(int_to_str(x)) }; }
        Msg::Go(x) => { m.page = if x % 3 == 0 { Page::First } else if x % 3 == 1 { Page::Second(x) } else { Page::Third(int_to_str(x)) }; }
        Msg::Push(x) => {
            let mut id = 0;
            for item in m.items { if item.id >= id { id = item.id + 1; } }
            if m.items.len() < 6 { 
                let mut rest: Vec<Item> = Vec::new();
                let at = x % (m.items.len() + 1);
                while m.items.len() > at { rest.push(m.items.pop()); }
                m.items.push(Item { id: id, name: int_to_str(x), tags: Vec::new() });
                while rest.len() > 0 { m.items.push(rest.pop()); }
            }
        }
        Msg::Drop(x) => { if m.items.len() > 0 { m.items.remove(x % m.items.len()); } }
        Msg::Turn(x) => { if m.items.len() > 1 { let it = m.items.remove(x % m.items.len()); m.items.push(it); } }
        Msg::Name(id, s) => { for i in 0..m.items.len() { if m.items[i].id == id { m.items[i].name = s.clone(); } } }
        Msg::Tag(id) => { for i in 0..m.items.len() { if m.items[i].id == id && m.items[i].tags.len() < 3 { m.items[i].tags.push(int_to_str(m.n0)); } } }
        Msg::Nothing => {}
    }
}

fn log<S, M>(w: &std::ui::test::Window<S, M>) { println("==", w.changes()); print(w.show()); }
"""


def update(m, msg):
    kind, *a = msg
    items = m["items"]
    if kind == "Num":
        if a[0] % 2 == 0:
            m["n0"] = (m["n0"] + a[1]) % 7
        else:
            m["n1"] = (m["n1"] + a[1]) % 5
    elif kind == "Flip":
        m["b0"], m["b1"] = a[0], not m["b1"]
    elif kind == "Word":
        m["s0"] = a[0]
    elif kind == "Other":
        m["s1"] = a[0] + "."
    elif kind == "Note":
        m["note"] = None if a[0] % 2 == 0 else str(a[0])
    elif kind == "Go":
        m["page"] = [("First",), ("Second", a[0]), ("Third", str(a[0]))][a[0] % 3]
    elif kind == "Push":
        new = max([i["id"] for i in items], default=-1) + 1
        if len(items) < 6:
            items.insert(a[0] % (len(items) + 1), {"id": new, "name": str(a[0]), "tags": []})
    elif kind == "Drop":
        if items:
            items.pop(a[0] % len(items))
    elif kind == "Turn":
        if len(items) > 1:
            items.append(items.pop(a[0] % len(items)))
    elif kind == "Name":
        for i in items:
            if i["id"] == a[0]:
                i["name"] = a[1]
    elif kind == "Tag":
        for i in items:
            if i["id"] == a[0] and len(i["tags"]) < 3:
                i["tags"].append(str(m["n0"]))


def quote(s):
    return json.dumps(s, ensure_ascii=False)


class Node:
    def __init__(self, kind, props, events, children):
        self.kind, self.props, self.events, self.children = kind, props, events, children

    def lines(self, depth, out):
        p = self.props
        line = "  " * depth + self.kind
        if self.kind in ("text", "window"):
            line += " " + quote(p["text"])
        if p.get("label"):
            line += " label=" + quote(p["label"])
        if self.kind == "input":
            line += " value=" + quote(p.get("value", ""))
        if p.get("placeholder"):
            line += " placeholder=" + quote(p["placeholder"])
        for n, usual in (("gap", 0), ("columns", 1), ("padding", 0)):
            if p.get(n, usual) != usual:
                line += " %s=%d" % (n, p[n])
        if self.kind == "slider":
            line += " value=%d min=%d max=%d step=%d" % (self.nearest(p["value"]), p["min"], p["max"], p["step"])
        if self.kind == "progress":
            line += " value=%d max=%d" % (min(max(p["value"], 0), p["max"]), p["max"]) if "value" in p else " busy"
        if p.get("tip"):
            line += " tip=" + quote(p["tip"])
        for n in ("checked", "selected", "disabled", "hidden"):
            if p.get(n):
                line += " " + n
        out.append(line)
        for c in self.children:
            c.lines(depth + 1, out)

    def nearest(self, x):
        """Which number a slider can have for `x`: by whole steps from the least on, and up from the middle between two."""
        least, most, step = (self.props[n] for n in ("min", "max", "step"))
        x = min(max(x, least), most)
        return least + min((2 * (x - least) + step) // (2 * step), (most - least) // step) * step

    def name(self):
        if self.props.get("label"):
            return self.props["label"]
        return " ".join(c.props["text"] for c in self.children if not c.props.get("hidden"))


def reachable(nodes, path=()):
    """Those a user can get at, each with all that are around it."""
    for n in nodes:
        if not n.props.get("hidden"):
            yield n, path + (n,)
            yield from reachable(n.children, path + (n,))


class Gen:
    """Makes the text of the program, and beside it functions that do the same in Python.

    An expression is `(text, eval)`. `eval` takes the environment: the model as `m`, and the
    variables. A part of a `ui { }` is `(lines, build)`, and `build` gives nodes.
    """

    def __init__(self, rng):
        self.rng = rng
        self.uid = 0
        self.functions = []
        self.equal_keys = False

    def fresh(self):
        self.uid += 1
        return self.uid

    def int(self, scope, depth=2):
        r = self.rng
        pick = r.randrange(9 if depth else 5)
        ints = [v for v, t in scope if t == "int"]
        rows = [v for v, t in scope if t == "item"]
        if pick < 2 and ints:
            v = r.choice(ints)
            return v, lambda e: e[v]
        if pick == 2 and rows:
            v = r.choice(rows)
            if r.random() < 0.5:
                return v + ".id", lambda e: e[v]["id"]
            return v + ".tags.len()", lambda e: len(e[v]["tags"])
        if pick < 4:
            v = r.choice(["n0", "n1"])
            return "m." + v, lambda e: e["m"][v]
        if pick == 4:
            if r.random() < 0.3:
                return "m.items.len()", lambda e: len(e["m"]["items"])
            k = r.randrange(6)
            return str(k), lambda e: k
        a, b = self.int(scope, depth - 1), self.int(scope, depth - 1)
        if pick < 7:
            return "(%s + %s)" % (a[0], b[0]), lambda e: a[1](e) + b[1](e)
        k = r.randrange(2, 5)
        return "(%s %% %d)" % (a[0], k), lambda e: a[1](e) % k

    def bool(self, scope, depth=2):
        r = self.rng
        pick = r.randrange(6 if depth else 3)
        if pick == 0:
            v = r.choice(["b0", "b1"])
            return "m." + v, lambda e: e["m"][v]
        if pick < 3:
            a, k = self.int(scope, 1), r.randrange(4)
            if r.random() < 0.5:
                return "%s > %d" % (a[0], k), lambda e: a[1](e) > k
            return "%s %% 2 == 0" % a[0], lambda e: a[1](e) % 2 == 0
        a, b = self.bool(scope, depth - 1), self.bool(scope, depth - 1)
        if pick == 3:
            return "!(%s)" % a[0], lambda e: not a[1](e)
        if pick == 4:
            return "(%s && %s)" % (a[0], b[0]), lambda e: a[1](e) and b[1](e)
        return "(%s || %s)" % (a[0], b[0]), lambda e: a[1](e) or b[1](e)

    def str(self, scope):
        r = self.rng
        pick = r.randrange(6)
        texts = [v for v, t in scope if t == "str"]
        rows = [v for v, t in scope if t == "item"]
        if pick == 0 and texts:
            v = r.choice(texts)
            return v, lambda e: e[v]
        if pick == 1 and rows:
            v = r.choice(rows)
            return v + ".name", lambda e: e[v]["name"]
        if pick < 4:
            v = r.choice(["s0", "s1"])
            return "m." + v, lambda e: e["m"][v]
        if pick == 4:
            w = r.choice(WORDS)
            return quote(w), lambda e: w
        a = self.int(scope)
        return "int_to_str(%s)" % a[0], lambda e: str(a[1](e))

    def message(self, scope):
        r = self.rng
        kind = r.choice(["Num", "Num", "Note", "Go", "Go", "Push", "Push", "Push", "Drop", "Turn", "Turn", "Tag", "Tag", "Nothing", "Flip"])
        if kind == "Nothing":
            return "Msg::Nothing", lambda e: ("Nothing",)
        if kind == "Flip":
            b = self.bool(scope, 1)
            return "Msg::Flip(%s)" % b[0], lambda e: ("Flip", b[1](e))
        a = self.int(scope)
        if kind == "Num":
            b = self.int(scope)
            return "Msg::Num(%s, %s)" % (a[0], b[0]), lambda e: ("Num", a[1](e), b[1](e))
        return "Msg::%s(%s)" % (kind, a[0]), lambda e: (kind, a[1](e))

    def label(self, scope):
        """A name that no other element has, as it has all the numbers of the rows around it."""
        u = self.fresh()
        ids = [(v, t) for v, t in scope if t in ("at", "item")]
        if not ids:
            return '"e%d"' % u, lambda e: "e%d" % u
        text = 'format("e%d%s", [%s])' % (u, " {}" * len(ids), ", ".join("int_to_str(%s)" % (v if t == "at" else v + ".id") for v, t in ids))
        return text, lambda e: "e%d" % u + "".join(" %d" % (e[v] if t == "at" else e[v]["id"]) for v, t in ids)

    def element(self, scope, depth, outer=False, kind=None):
        r = self.rng
        kind = kind or ("window" if outer and r.random() < 0.3 else r.choice(["text", "text", "button", "button", "input", "checkbox", "slider", "progress"] + ["column", "row", "column", "row", "grid", "stack", "scroll", "tabs"] * bool(depth)))
        props, events, args, children = {}, {}, [], None

        def prop(name, value):
            props[name] = value
            args.append("%s = %s" % (name, value[0]))

        if kind == "text":
            t = self.str(scope)
            props["text"] = t
            args.append(t[0])
        elif kind == "window":
            t = self.label(scope)
            props["text"] = t
            args.append(t[0])
            for n in ("width", "height"):
                if r.random() < 0.5:
                    args.append("%s = 50 + %s * 40" % (n, self.int(scope, 1)[0]))
            for n in ("gap", "padding"):
                if r.random() < 0.3:
                    prop(n, self.int(scope, 1))
            if r.random() < 0.8:
                m = self.message(scope)
                args.append("on_close = " + m[0])
                events["close"] = m[1]
            children = self.block(scope, depth - 1)
        elif kind in ("column", "row", "grid", "stack", "scroll"):
            if kind == "grid" and r.random() < 0.8:
                prop("columns", self.int(scope, 1))
            for n in ("gap", "padding") if kind != "stack" else ("padding",):
                if r.random() < 0.3:
                    prop(n, self.int(scope, 1))
            children = self.block(scope, depth - 1)
        elif kind == "tabs":
            parts = [self.element(scope, 0, kind="tab") for _ in range(r.randrange(4))]
            children = [x for lines, _ in parts for x in lines], lambda e: [n for _, build in parts for n in build(e)]
        elif kind == "progress":
            prop("label", self.label(scope))
            if r.random() < 0.8:
                prop("value", self.int(scope))
            most = r.randrange(1, 9)
            prop("max", (str(most), lambda e: most))
        else:
            if kind in ("button", "tab") and r.random() < 0.3:
                parts = [(self.str(scope), self.bool(scope, 1) if r.random() < 0.3 else None) for _ in range(r.randrange(1, 3))]
                lines = ["text(%s%s)" % (t[0], ", hidden = " + h[0] if h else "") for t, h in parts]
                children = lines, lambda e: [Node("text", {"text": t[1](e), "hidden": h and h[1](e)}, {}, []) for t, h in parts]
            elif kind in ("button", "tab") and r.random() < 0.3:
                prop("label", ('"go"', lambda e: "go"))
            else:
                prop("label", self.label(scope))
            if r.random() < 0.15:
                prop("disabled", self.bool(scope))
            if kind in ("button", "tab"):
                m = self.message(scope)
                args.append("on_click = " + m[0])
                events["click"] = m[1]
                if kind == "tab":
                    prop("selected", self.bool(scope))
            elif kind == "slider":
                prop("value", self.int(scope))
                for n, k in (("min", r.randrange(-2, 2)), ("max", r.randrange(3, 9)), ("step", r.randrange(1, 4))):
                    prop(n, (str(k), (lambda k: lambda e: k)(k)))
                a = self.int(scope)
                args.append("%s = |x: i64| -> Msg { Msg::Num(x, %s) }" % (r.choice(["on_input", "on_change"]), a[0]))
                events["slide"] = lambda e: (lambda at: lambda x: ("Num", x, at))(a[1](e))
            elif kind == "checkbox":
                prop("checked", self.bool(scope))
                if r.random() < 0.5:
                    args.append("on_change = Msg::Flip")
                    events["change"] = lambda e: lambda v: ("Flip", v)
                else:
                    a = self.int(scope)
                    args.append("on_change = |v: bool| -> Msg { Msg::Num(if v { 1 } else { 0 }, %s) }" % a[0])
                    events["change"] = lambda e: (lambda at: lambda v: ("Num", int(v), at))(a[1](e))
            else:
                prop("value", self.str(scope))
                if r.random() < 0.3:
                    prop("placeholder", self.str(scope))
                rows = [v for v, t in scope if t == "item"]
                if rows and r.random() < 0.7:
                    v = r.choice(rows)
                    args.append("on_input = |s: String| -> Msg { Msg::Name(%s.id, s) }" % v)
                    events["input"] = lambda e: (lambda at: lambda s: ("Name", at, s))(e[v]["id"])
                else:
                    to = r.choice(["Word", "Other"])
                    t = self.str(scope)
                    if r.random() < 0.5:
                        args.append("on_input = Msg::" + to)
                        events["input"] = lambda e: lambda s: (to, s)
                    else:
                        args.append("on_input = |s: String| -> Msg { Msg::%s(format(\"{}{}\", [s, %s])) }" % (to, "str_from(%s)" % t[0] if t[0][0] == '"' or t[0] == "given" else t[0]))
                        events["input"] = lambda e: (lambda more: lambda s: (to, s + more))(t[1](e))
                if r.random() < 0.5:
                    m = self.message(scope)
                    args.append("on_submit = " + m[0])
                    events["submit"] = m[1]
        # How things look is no part of what this script works out, but a window compares that too.
        if r.random() < 0.4:
            some = lambda: '"%s"' % " ".join(r.sample(LETTERS, r.randrange(4)))
            args.append("class = " + (some() if r.random() < 0.5 else "if %s { %s } else { %s }" % (self.bool(scope, 1)[0], some(), some())))
        for text in ("width = %s * 10", "opacity = %s as f64 / 9.0", "color = rgb(%s * 1000)", "margin_left = percent(%s)", 'font_size = 12', 'text_align = if %s > 2 { "center" } else { "right" }'):
            if r.random() < 0.05 and not (kind == "window" and text.startswith("width")):
                args.append(text % self.int(scope, 1)[0] if "%s" in text else text)
        if r.random() < 0.12 and kind != "window":
            prop("hidden", self.bool(scope))
        if r.random() < 0.1 and kind != "window":
            prop("tip", self.str(scope))
        if kind != "text" and r.random() < 0.3:
            m, k = self.message(scope), r.randrange(3)
            args.append("on_key = |k: Key| -> Maybe<Msg> { if k.code == KeyCode::Function(%d) { Maybe::Yes(%s) } else { Maybe::No } }" % (k, m[0]))
            events["key"] = lambda e: (k, m[1](e))
        r.shuffle(args) if kind not in ("text", "window") else None
        head = kind + ("(%s)" % ", ".join(args) if args or children is None else "")
        lines = [head] if children is None else [head + " {"] + ["    " + x for x in children[0]] + ["}"]

        def build(e):
            return [Node(kind, {n: v[1](e) for n, v in props.items()}, {n: v(e) for n, v in events.items()}, children[1](e) if children else [])]

        return lines, build

    def branch(self, scope, depth, outer=False):
        r = self.rng
        pick = r.randrange(3)
        if pick == 0:
            c, a, b = self.bool(scope), self.block(scope, depth - 1, outer=outer), self.block(scope, depth - 1, outer=outer)
            lines = ["if %s {" % c[0]] + ["    " + x for x in a[0]]
            if r.random() < 0.6:
                return lines + ["} else {"] + ["    " + x for x in b[0]] + ["}"], lambda e: a[1](e) if c[1](e) else b[1](e)
            return lines + ["}"], lambda e: a[1](e) if c[1](e) else []
        if pick == 1:
            v = "t%d" % self.fresh()
            a = self.block(scope + [(v, "str")], depth - 1, outer=outer)
            return (["if let Maybe::Yes(%s) = m.note {" % v] + ["    " + x for x in a[0]] + ["}"],
                    lambda e: a[1]({**e, v: e["m"]["note"]}) if e["m"]["note"] is not None else [])
        n, s = "x%d" % self.fresh(), "t%d" % self.fresh()
        arms = {"First": ("Page::First", None, self.block(scope, depth - 1, outer=outer)),
                "Second": ("Page::Second(%s)" % n, n, self.block(scope + [(n, "int")], depth - 1, outer=outer)),
                "Third": ("Page::Third(%s)" % s, s, self.block(scope + [(s, "str")], depth - 1, outer=outer))}
        lines = ["match m.page {"]
        for pattern, _, body in arms.values():
            lines += ["    %s => {" % pattern] + ["        " + x for x in body[0]] + ["    }"]

        def build(e):
            page = e["m"]["page"]
            _, v, body = arms[page[0]]
            return body[1]({**e, v: page[1]} if v else e)

        return lines + ["}"], build

    def loop(self, scope, depth, outer=False):
        r = self.rng
        pick = r.randrange(4)
        v = "r%d" % self.fresh()
        rows = [x for x, t in scope if t == "item"]
        if pick == 3 and rows:
            of = r.choice(rows)
            t = self.block(scope + [(v, "str")], 0, named=False)
            return ["for %s in %s.tags {" % (v, of)] + ["    " + x for x in t[0]] + ["}"], lambda e: [n for tag in e[of]["tags"] for n in t[1]({**e, v: tag})]
        if pick == 2:
            n = self.int(scope, 1)
            body = self.block(scope + [(v, "int"), (v, "at")], depth - 1, outer=outer)
            return (["for %s in 0..(%s %% 4) {" % (v, n[0])] + ["    " + x for x in body[0]] + ["}"],
                    lambda e: [x for i in range(n[1](e) % 4) for x in body[1]({**e, v: i})])
        body = self.block(scope + [(v, "item")], depth - 1, outer=outer)
        key = r.choice([" key %s.id" % v] * 4 + ["", " key %s.id %% 2" % v])
        self.equal_keys |= key.endswith("2")
        return (["for %s in m.items%s {" % (v, key)] + ["    " + x for x in body[0]] + ["}"],
                lambda e: [n for item in e["m"]["items"] for n in body[1]({**e, v: item})])

    def call(self, scope, depth, outer=False):
        """A function with a `ui { }`, some with a block for it."""
        r = self.rng
        name = "part%d" % self.fresh()
        # The number that is handed on makes the names in it different for each row around it.
        ids = [(v, t) for v, t in scope if t in ("at", "item")]
        text, value = "0", lambda e: 0
        for v, t in ids:
            text = "(%s * 10 + %s)" % (text, v if t == "at" else v + ".id")
            value = (lambda f, v, t: lambda e: f(e) * 10 + (e[v] if t == "at" else e[v]["id"]))(value, v, t)
        inner = [("at", "int"), ("at", "at"), ("given", "str")]
        given = self.str(scope)
        block = self.block(scope, depth - 1, outer=outer) if r.random() < 0.6 else None
        body = self.body(inner, depth - 1, "inside" if block else None, outer)
        self.functions.append(["fn %s(m: &Model, at: i64, given: str%s) -> Ui<Msg> {" % (name, ", inside: Ui<Msg>" if block else "")]
                              + ["    " + x for x in body[0]] + ["}"])
        head = "%s(m, %s, %s" % (name, text, given[0])
        if block is None:
            lines = [head + ")"]
        elif r.random() < 0.5:
            lines = [head + ") {"] + ["    " + x for x in block[0]] + ["}"]
        else:
            lines = [head + ", inside = ui {"] + ["    " + x for x in block[0]] + ["})"]
        return lines, lambda e: body[1]({"m": e["m"], "at": value(e), "given": given[1](e), "inside": (lambda: block[1](e)) if block else None})

    def block(self, scope, depth, named=True, inside=None, outer=False):
        r = self.rng
        parts = []
        scope = list(scope)
        size = r.randrange(1, 4)
        for i in range(size):
            pick = r.randrange(10)
            if not named:
                t = self.str(scope)
                parts.append((["text(%s)" % t[0]], (lambda t: lambda e: [Node("text", {"text": t[1](e)}, {}, [])])(t)))
            elif pick == 0:
                v, x = "v%d" % self.fresh(), self.int(scope)
                scope.append((v, "int"))
                parts.append((["let %s = %s;" % (v, x[0])], (v, x[1])))
            elif depth > 0 and pick < 3:
                parts.append(self.branch(scope, depth, outer))
            elif depth > 0 and pick < 5:
                parts.append(self.loop(scope, depth, outer))
            elif depth > 0 and pick == 5:
                parts.append(self.call(scope, depth, outer))
            else:
                parts.append(self.element(scope, depth, outer and depth > 0))
        if inside:
            parts.insert(r.randrange(len(parts) + 1), ([inside], lambda e: e[inside]()))

        def build(e):
            e = dict(e)
            out = []
            for _, b in parts:
                if isinstance(b, tuple):
                    e[b[0]] = b[1](e)
                else:
                    out += b(e)
            return out

        return [x for p, _ in parts for x in p], build

    def body(self, scope, depth, inside=None, outer=False):
        """What a function does: one `ui { }`, or one of two."""
        a = self.block(scope, depth, inside=inside, outer=outer)
        ui = lambda b: ["ui {"] + ["    " + x for x in b[0]] + ["}"]
        if self.rng.random() < 0.75:
            return ui(a), a[1]
        c, b = self.bool(scope), self.block(scope, max(depth - 1, 0), outer=outer)
        early = ui(b)
        early[0], early[-1] = "return " + early[0], "};"
        return ["if %s {" % c[0]] + ["    " + x for x in early] + ["}"] + ui(a), lambda e: b[1](e) if c[1](e) else a[1](e)


def text(s):
    return "str_from(%s)" % quote(s)


def program(seed, steps):
    """The program, what it has to print, and which events change nothing."""
    rng = random.Random(seed)
    while True:
        made = attempt(rng, steps)
        # The interpreter takes 0.1 s for each element of a window in 30 events.
        if max(map(len, made[1])) <= 100:
            return made


def attempt(rng, steps):
    g = Gen(rng)
    view = g.body([], 4, outer=True)
    m = {"n0": rng.randrange(7), "n1": rng.randrange(5), "b0": rng.random() < 0.5, "b1": rng.random() < 0.5, "s0": "one", "s1": "", "note": None,
         "page": ("First",), "items": [{"id": i, "name": "i%d" % i, "tags": []} for i in range(rng.randrange(4))]}
    flag = lambda b: "true" if b else "false"
    start = ["let mut items: Vec<Item> = Vec::new();"]
    start += ["items.push(Item { id: %d, name: str_from(\"i%d\"), tags: Vec::new() });" % (i["id"], i["id"]) for i in m["items"]]
    start.append("let model = Model { n0: %d, n1: %d, b0: %s, b1: %s, s0: str_from(\"one\"), s1: str_from(\"\"), note: Maybe::No, page: Page::First, items: items };"
                 % (m["n0"], m["n1"], flag(m["b0"]), flag(m["b1"])))
    start.append("let mut w = std::ui::test::open(model, update, view);")
    lines, expected, still = [], [], []

    def look(same):
        nodes = view[1]({"m": m})
        out = []
        for n in nodes:
            n.lines(0, out)
        expected.append(out)
        still.append(same)
        lines.append("log(&w);")
        return nodes

    nodes = look(False)
    # From now on the window compares places as well.
    has_places = rng.random() < 0.7
    if has_places:
        lines.append("let first = w.places();")
    for _ in range(steps):
        before = copy.deepcopy(m)
        there = [(n, path) for n, path in reachable(nodes) if n.kind in ("button", "checkbox", "input", "slider", "tab")]
        clickable = [n for n, _ in there if n.kind not in ("input", "slider")]
        names = [n.name() for n, _ in there]
        usable = [(n, path) for n, path in there if not n.props.get("disabled")]
        pick = rng.randrange(10)
        msg = None
        if rng.random() < 0.3:
            # Neither the model nor the elements change for these.
            only = [n for n, _ in there if names.count(n.name()) == 1 and n.name()]
            name = quote(rng.choice(only).name()) if only and rng.random() < 0.8 else '""'
            lines.append(rng.choice(["w.hover(%s);", "w.focus(%s);", "w.hold(%s);"]) % name)
        if rng.random() < 0.05:
            lines.append("w.set_system(%s, false);" % rng.choice(["true", "false"]))
        windows = [n for n in nodes if n.kind == "window" and [x.props["text"] for x in nodes if x.kind == "window"].count(n.props["text"]) == 1]
        if windows and rng.random() < 0.25:
            # What the user does with a window itself.
            n = rng.choice(windows)
            title = quote(n.props["text"])
            what = rng.randrange(3)
            if what == 0 and "close" in n.events:
                lines.append("w.close_window(%s);" % title)
                msg = n.events["close"]
            elif what == 1 and has_places:
                lines.append("w.in_window(%s); w.resize(%d, 300); w.in_window(\"\");" % (title, rng.choice([30, 150, 250, 700])))
            else:
                k = rng.randrange(3)
                lines.append("w.in_window(%s); w.press(\"\", std::ui::key(KeyCode::Function(%d))); w.in_window(\"\");" % (title, k))
                if "key" in n.events and n.events["key"][0] == k:
                    msg = n.events["key"][1]
        elif has_places and rng.random() < 0.1:
            lines.append("w.resize(%d, 600);" % rng.choice([0, 50, 300, 800]))
        elif pick < 2 or not usable:
            # A change that no element asks for.
            msg = rng.choice([("Push", rng.randrange(9)), ("Turn", rng.randrange(9)), ("Drop", rng.randrange(9)), ("Go", rng.randrange(9)), ("Num", rng.randrange(2), rng.randrange(1, 5)), ("Note", rng.randrange(9))])
            lines.append("update(&mut w.model, Msg::%s(%s)); w.refresh();" % (msg[0], ", ".join(map(str, msg[1:]))))
        elif pick < 4:
            single = [(n, p) for n, p in usable if names.count(n.name()) == 1 and n.name()]
            k = rng.randrange(3)
            if single and rng.random() < 0.85:
                n, path = rng.choice(single)
                taken = [n.events["key"][0] for n in path if "key" in n.events]
                if taken and rng.random() < 0.8:
                    k = rng.choice(taken)
                lines.append("w.press(%s, std::ui::key(KeyCode::Function(%d)));" % (quote(n.name()), k))
            else:
                path = [n for n in nodes if n.kind != "window" and not n.props.get("hidden")]
                lines.append("w.press(\"\", std::ui::key(KeyCode::Function(%d)));" % k)
            for n in path:
                if "key" in n.events and n.events["key"][0] == k:
                    msg = n.events["key"][1]
        else:
            n, around = rng.choice(usable)
            name = quote(n.name())
            if n.kind == "input":
                if "submit" in n.events and rng.random() < 0.4:
                    lines.append("w.submit(%s);" % name)
                    msg = n.events["submit"]
                else:
                    s = rng.choice(WORDS)
                    lines.append("w.type_into(%s, %s);" % (name, quote(s)))
                    msg = n.events["input"](s)
            elif n.kind == "slider":
                now, step = n.nearest(n.props["value"]), n.props["step"]
                key, to = rng.choice([("", rng.randrange(-4, 12)), ("Right", now + step), ("Down", now - step), ("Home", n.props["min"]), ("End", n.props["max"])])
                lines.append("w.press(%s, std::ui::key(KeyCode::%s));" % (name, key) if key else "w.slide(%s, %d);" % (name, to))
                msg = n.events["slide"](n.nearest(to)) if n.nearest(to) != now else None
            elif n.kind == "tab" and n.name() and names.count(n.name()) == 1 and rng.random() < 0.5:
                # The arrows go to the next one that can be used, and choose it. A key for `""` would be for the window.
                tabs = next(x for x in reversed(around[:-1]) if x.kind == "tabs")
                all = [x for x in tabs.children if not x.props.get("hidden") and not x.props.get("disabled")]
                by = rng.choice([1, -1])
                to = all[(all.index(n) + by) % len(all)]
                lines.append("w.press(%s, std::ui::key(KeyCode::%s));" % (name, "Right" if by > 0 else "Left"))
                msg = to.events["click"] if to is not n else None
            else:
                same = [x for x in clickable if x.name() == n.name()]
                lines.append("w.click_nth(%s, %d);" % (name, [x is n for x in same].index(True)))
                msg = n.events["click"] if n.kind != "checkbox" else n.events["change"](not n.props.get("checked"))
        if msg:
            update(m, msg)
        nodes = look(m == before)
    if has_places:
        lines.append('println("@@"); print(w.places()); print(w.looks());')
    if g.equal_keys:
        # `open` compares keys too, so the rows come after it.
        rows = start[1:-2]
        start = start[:1] + start[-2:] + ["w.allow_equal_keys = true;"] + [x.replace("items.push", "w.model.items.push", 1) for x in rows] + ["w.refresh();"]
    out = [HEAD]
    for f in g.functions:
        out.append("\n".join(f) + "\n")
    out.append("fn view(m: &Model) -> Ui<Msg> {\n" + "\n".join("    " + x for x in view[0]) + "\n}\n")
    out.append("fn main() {\n" + "\n".join("    " + x for x in start + lines) + "\n}\n")
    return "\n".join(out), expected, still


def run(cmd):
    try:
        p = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=1200)
    except subprocess.TimeoutExpired:
        return -1, "it did not end within 1200 s"
    return p.returncode, p.stdout.decode("utf-8", "replace")


def differs(output, expected, still):
    """What is wrong with this output, or nothing."""
    got = []
    for line in output.split("@@\n")[0].splitlines():
        if line.startswith("== "):
            got.append((line[3:], []))
        elif got:
            got[-1][1].append(line)
        else:
            return "it printed\n" + output[:3000]
    for i, want in enumerate(expected):
        if i >= len(got):
            return "it stopped before event %d\n%s" % (i, output[-3000:])
        if got[i][1] != want:
            return "after event %d the window has\n%s\nbut should have\n%s" % (i, "\n".join(got[i][1]), "\n".join(want))
        if still[i] and got[i][0] != "0":
            return "event %d left the model as it was, but changed %s elements" % (i, got[i][0])
    return None


def one(seed, args, tmp):
    source, expected, still = program(seed, args.steps)
    path = os.path.join(tmp, "ui%d.snru" % seed)
    with open(path, "w") as f:
        f.write(source)
    status, interp = run([args.saanru, "run", "--interp", path])
    problem = differs(interp, expected, still)
    if problem or status:
        return path, "interpreter (%d): %s" % (status, problem or interp[-2000:])
    exe = path[:-3]
    status, out = run([args.saanru, "build", path, "-o", exe, "--cc-flags", "-O1 -fsanitize=address,undefined"])
    if status:
        return path, "build: " + out[:3000]
    status, native = run([exe])
    if status or native != interp:
        return path, "native code (%d): %s" % (status, differs(native, expected, still) or native[-3000:])
    os.remove(exe)
    os.remove(path)
    return None


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--runs", type=int, default=40)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--steps", type=int, default=30)
    p.add_argument("--keep")
    p.add_argument("--saanru", default=os.path.join(ROOT, "target", "release", "saanru"))
    args = p.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        if args.keep:
            os.makedirs(args.keep, exist_ok=True)
        for name, text in (("saanru.toml", '[package]\nname = "f"\n\n[ui]\nstyles = ["f.css"]\n'), ("f.css", CSS)):
            with open(os.path.join(args.keep or tmp, name), "w") as f:
                f.write(text)
        with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
            results = list(pool.map(lambda s: one(s, args, args.keep or tmp), range(args.seed, args.seed + args.runs)))
    bad = [r for r in results if r]
    for path, problem in bad[:5]:
        print("FAIL %s\n%s\n" % (os.path.basename(path), problem))
    print("%d of %d windows are right" % (args.runs - len(bad), args.runs))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
