#!/usr/bin/env python3
"""Random integer literals where something else decides their type.

Writes random functions with literals inside of tuples, arrays, branches and
arguments, next to values that have a type. This script works out on its own, from
the rules in docs/SPEC.md, whether `saanru check` has to accept a function and what
it prints. So a mistake that both backends make is found too. What holds:

- `check` refuses a function when a literal does not fit the type of its place or
  two types disagree, and accepts every other one, except for what `parameter` below
  says about type parameters. It never panics.
- What `check` accepts builds. Native code and the interpreter print what is
  predicted, stop where a `min` or `max` does not fit, and report the same error.
- The interpreter, which keeps every check, never says "wrong proof".

usage: python3 tests/literal_fuzz.py [--runs N] [--seed S] [--bin SAANRU]
"""
import argparse
import os
import random
import re
import struct
import subprocess
import sys
import tempfile
from collections import Counter
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"

# A type is the name of a scalar, ("tuple", types) or ("array", type, length).
# LITERAL is the type of an integer literal that nothing has decided yet.
LITERAL = "literal"
LIMITS = {"i8": (-2**7, 2**7 - 1), "i32": (-2**31, 2**31 - 1), "i64": (-2**63, 2**63 - 1),
          "u8": (0, 2**8 - 1), "u32": (0, 2**32 - 1), "u64": (0, 2**64 - 1)}
FLOATS = ("f32", "f64")
SIGNED = ("i8", "i32", "i64") + FLOATS
# How often each scalar is taken.
SCALARS = {"i64": 6, "u8": 6, "f64": 6, "i32": 2, "u64": 2, "u32": 1, "i8": 1, "f32": 2, "bool": 1, "str": 1}
# No sum or negation of these leaves its type.
SMALL = {"i64": (-9, 9), "u8": (0, 255), "i32": (-9, 9), "u64": (0, 9), "u32": (0, 9), "i8": (-9, 9)}
# Each function runs with these. `n < 0` never holds, so its branch only decides types.
INPUTS = (0, 1, 7)
GROUP = 25
CODES = {"E_LITERAL_RANGE", "E_TYPE_MISMATCH", "E_CHECK"}
HEAD = """mod std;
use std::map::Map;
use std::result::Maybe;
use std::vec::Vec;

"""


class Refused(Exception):
    """`check` has to refuse the function."""


class Stopped(Exception):
    """The program has to stop with an error."""


# ---- types -------------------------------------------------------------------

def is_number(t):
    return t == LITERAL or t in LIMITS or t in FLOATS


def type_text(t):
    if isinstance(t, str):
        return t
    if t[0] == "tuple":
        return "(" + ", ".join(map(type_text, t[1])) + ")"
    return f"[{type_text(t[1])}; {t[2]}]"


def join(a, b):
    """The type of what is an `a` or a `b`: only a literal takes another type."""
    if a == b:
        return a
    if LITERAL in (a, b):
        other = b if a == LITERAL else a
        if is_number(other):
            return other
    elif a[0] == b[0] == "tuple" and len(a[1]) == len(b[1]):
        return "tuple", tuple(join(x, y) for x, y in zip(a[1], b[1]))
    elif a[0] == b[0] == "array" and a[2] == b[2]:
        return "array", join(a[1], b[1]), a[2]
    raise Refused(f"`{type_text(a)}` and `{type_text(b)}`")


def number_join(a, b):
    """The type that `min` and `max` compute in, which may mix numbers."""
    if LITERAL in (a, b):
        return join(a, b)
    for t in ("f64", "f32"):
        if t in (a, b):
            return t
    if a != b and "u64" in (a, b) and (a in SIGNED or b in SIGNED):
        raise Refused(f"no type for `{a}` and `{b}`")
    low = min(LIMITS[a][0], LIMITS[b][0])
    high = max(LIMITS[a][1], LIMITS[b][1])
    return next(t for t in ("u8", "i8", "u32", "i32", "u64", "i64") if LIMITS[t][0] <= low and LIMITS[t][1] >= high)


def pinned(t):
    """What nothing decides is an `i64`."""
    if isinstance(t, str):
        return "i64" if t == LITERAL else t
    return ("tuple", tuple(pinned(x) for x in t[1])) if t[0] == "tuple" else ("array", pinned(t[1]), t[2])


# ---- values ------------------------------------------------------------------

def fits(n, t):
    return t not in LIMITS or LIMITS[t][0] <= n <= LIMITS[t][1]


def f32(x):
    return struct.unpack("f", struct.pack("f", x))[0]


def convert(value, t):
    """`value` with the numbers of its literals as the type `t` has them."""
    if isinstance(t, str):
        return f32(value) if t == "f32" else float(value) if t == "f64" else value
    if t[0] == "tuple":
        return tuple(convert(x, u) for x, u in zip(value, t[1]))
    return [convert(x, t[1]) for x in value]


def printed(value):
    if isinstance(value, bool):
        return "true" if value else "false"
    return "%.6f" % value if isinstance(value, float) else str(value)


def half(value, t):
    if t in FLOATS:
        return convert(value / 2, t)
    return abs(value) // 2 * (-1 if value < 0 else 1)


# ---- expressions -------------------------------------------------------------
# Each has its `text`, `find_type(want, rule)` and `value(n)`, which needs the types to
# be found. `want` is what the context asks for, or None.

# When the literals in a value with several parts get their type, if the context asks for
# none. By the RULE an array has its type at once, and a tuple leaves open what its own
# parts do not decide. EARLY and LATE are for type parameters, see `parameter`: a tuple
# leaves nothing open, or both leave everything open.
EARLY, RULE, LATE = range(3)


def typed(e, want=None, rule=RULE):
    t = e.find_type(want, rule)
    if want is not None:
        join(t, want)
    return t


class Integer:
    def __init__(self, n, text):
        self.n, self.text = n, text

    def find_type(self, want, rule=RULE):
        if want is None or not is_number(want):
            return LITERAL
        self.settle(want)
        return want

    def settle(self, t):
        if not fits(self.n, t):
            raise Refused(f"{self.n} is no `{t}`")

    def value(self, n):
        return self.n


class Known:
    """A variable with its type written out, or a literal that is no integer."""

    def __init__(self, text, t, value):
        self.text, self.t, self.known = text, t, value

    def find_type(self, want, rule=RULE):
        return self.t

    def settle(self, t):
        pass

    def value(self, n):
        return self.known


class Float(Known):
    """An `f64`, or an `f32` where the context asks for one."""

    def __init__(self, text):
        super().__init__(text, "f64", float(text))

    def find_type(self, want, rule=RULE):
        self.t = "f32" if want == "f32" else "f64"
        return self.t

    def value(self, n):
        return convert(self.known, self.t)


class Computed:
    """The operands decide the type of an operation, not what is around it."""

    def settle(self, t):
        pass

    def value(self, n):
        value = convert(self.compute(n), self.t)
        if not fits(value, self.t):
            raise Stopped
        return value


class Extreme(Computed):
    def __init__(self, name, left, right):
        self.name, self.left, self.right = name, left, right
        self.text = f"{name}({left.text}, {right.text})"

    def find_type(self, want, rule=RULE):
        a, b = typed(self.left), typed(self.right)
        self.t = pinned(number_join(a, b))
        if self.t == "u64" and any(isinstance(x, Integer) and x.n < 0 for x in (self.left, self.right)):
            raise Refused("a negative literal with a `u64`")
        return self.t

    def compute(self, n):
        a, b = self.left.value(n), self.right.value(n)
        return a if (a <= b if self.name == "min" else a >= b) else b


class Negated(Computed):
    def __init__(self, inner):
        self.inner = inner
        self.text = f"-({inner.text})"

    def find_type(self, want, rule=RULE):
        self.t = pinned(typed(self.inner))
        return self.t

    def compute(self, n):
        # An integer has no -0, a float has.
        return -convert(self.inner.value(n), self.t)


class PlusOne(Computed):
    def __init__(self, variable):
        self.variable = variable
        self.text = f"{variable.text} + 1"

    def find_type(self, want, rule=RULE):
        self.t = typed(self.variable)
        return self.t

    def compute(self, n):
        return self.variable.value(n) + 1


class Tuple:
    def __init__(self, items):
        self.items = items
        self.text = "(" + ", ".join(x.text for x in items) + ")"

    def find_type(self, want, rule=RULE):
        wants = want[1] if want else [None] * len(self.items)
        t = "tuple", tuple(typed(x, w, rule) for x, w in zip(self.items, wants))
        return pinned(t) if rule == EARLY else t

    def settle(self, t):
        for x, u in zip(self.items, t[1]):
            x.settle(u)

    def value(self, n):
        return tuple(x.value(n) for x in self.items)


class Array:
    """`[a, b]`. An array has its type at once, a tuple only in the places decided."""

    def __init__(self, items):
        self.items, self.count = items, len(items)
        self.text = "[" + ", ".join(x.text for x in items) + "]"

    def find_type(self, want, rule=RULE):
        element = LITERAL
        for i, x in enumerate(self.items):
            t = typed(x, want and want[1], rule)
            element = join(element, t) if i else t
        self.element = element if rule == LATE else pinned(element)
        for x in self.items:
            x.settle(self.element)
        return "array", self.element, self.count

    def settle(self, t):
        pass

    def value(self, n):
        return [convert(x.value(n), self.element) for x in self.items]


class Repeated(Array):
    """`[a; 2]`, which computes `a` once."""

    def __init__(self, item, count):
        self.items, self.count = [item], count
        self.text = f"[{item.text}; {count}]"

    def value(self, n):
        return super().value(n) * self.count


class Branches:
    """`if`, `match` or a block; `choose` gives the index of the branch for an `n`."""

    def __init__(self, text, branches, choose):
        self.text, self.branches, self.choose = text, branches, choose

    def find_type(self, want, rule=RULE):
        t = want
        for x in self.branches:
            found = typed(x, None if t == LITERAL else t, rule)
            t = found if t is None else join(t, found)
        self.t = t
        self.settle(t)
        return t

    def settle(self, t):
        for x in self.branches:
            x.settle(t)

    def value(self, n):
        return convert(self.branches[self.choose(n)].value(n), self.t)


# ---- random functions --------------------------------------------------------

def random_type(r, depth):
    if depth == 0 or r.random() < 0.25:
        return r.choices(list(SCALARS), list(SCALARS.values()))[0]
    if r.random() < 0.7:
        return "tuple", tuple(random_type(r, depth - 1) for _ in range(r.choice([2, 2, 3])))
    return "array", random_type(r, depth - 1), r.choice([1, 2, 2, 3])


class Values:
    """Random expressions, and the variables that they use."""

    def __init__(self, r, literals, declared):
        self.r = r
        self.literals = literals  # how likely a number is a bare literal
        self.declared = declared  # whether the context gives the type
        self.lets = []
        self.may_refuse = False  # see `parameter`

    def plain(self, t):
        """The text and the value of a constant."""
        r = self.r
        if t in LIMITS:
            n = r.randint(*SMALL[t])
            return str(n), n
        if t in FLOATS:
            text = r.choice(["0.5", "1.5", "2.25", "-3.5"])
            return text, float(text)
        if t == "bool":
            return r.choice([("true", True), ("false", False)])
        if t == "str":
            text = r.choice(["a", "bc"])
            return f'"{text}"', text
        types = t[1] if t[0] == "tuple" else [t[1]] * t[2]
        texts, values = zip(*[self.plain(u) for u in types])
        if t[0] == "tuple":
            return "(" + ", ".join(texts) + ")", values
        return "[" + ", ".join(texts) + "]", list(values)

    def variable(self, t):
        text, value = self.plain(t)
        name = f"k{len(self.lets)}"
        self.lets.append(f"let {name}: {type_text(t)} = {text};")
        return Known(name, t, value)

    def integer(self, t):
        r = self.r
        if t in LIMITS and t != "i64" and r.random() < 0.02:
            # The type decides whether this is an error.
            text = r.choice(["3000", "-7", "70000000000"])
            return Integer(int(text), text)
        if t in FLOATS and r.random() < 0.05:
            # An `f32` has no such number.
            return Integer(16777217, "16777217")
        n = r.randint(*SMALL.get(t, (-9, 9)))
        if r.random() < 0.1:
            return Integer(n, f"- {-n}" if n < 0 else f"- -{n}")
        return Integer(n, str(n))

    def number(self, t, depth):
        r = self.r
        if r.random() < self.literals:
            return self.integer(t)
        if depth < 3:
            roll = r.random()
            if roll < 0.1:
                return self.branches(t, depth + 1)
            if roll < 0.24:
                return Extreme(r.choice(["min", "max"]), self.value(t, depth + 1), self.value(t, depth + 1))
            if roll < 0.29 and t in SIGNED:
                return Negated(self.branches(t, depth + 1))
        # Whether `0.5` takes `f32` from another element or branch is not specified.
        if t == "f64" and r.random() < 0.5 or t == "f32" and self.declared and r.random() < 0.3:
            return Float(r.choice(["0.5", "2.5", "-1.5"]))
        v = self.variable(t)
        return PlusOne(v) if t in SIGNED and t != "i8" and r.random() < 0.15 else v

    def value(self, t, depth=0):
        """An expression that is meant to be a `t`. Its literals may turn out to be `i64`s."""
        r = self.r
        if not isinstance(t, str) and depth < 3 and r.random() < 0.12:
            return self.branches(t, depth + 1)
        if t in LIMITS or t in FLOATS:
            return self.number(t, depth)
        if isinstance(t, str):
            text, value = self.plain(t)
            return Known(text, t, value)
        if r.random() < 0.06:
            return self.variable(t)
        if t[0] == "tuple":
            return Tuple([self.value(u, depth + 1) for u in t[1]])
        if r.random() < 0.15:
            return Repeated(self.value(t[1], depth + 1), t[2])
        return Array([self.value(t[1], depth + 1) for _ in range(t[2])])

    def branches(self, t, depth=1):
        r = self.r
        kind = r.choice(["if", "match", "block", "nested"])
        parts = [self.value(t, depth) for _ in range({"if": 2, "block": 1}.get(kind, 3))]
        text = [x.text for x in parts]
        sign, test = r.choice([(">", lambda n: n > 0), ("<", lambda n: n < 0), ("==", lambda n: n == 0)])
        if kind == "if":
            return Branches(f"if n {sign} 0 {{ {text[0]} }} else {{ {text[1]} }}", parts, lambda n: 0 if test(n) else 1)
        if kind == "match":
            second = r.choice([1, 7])
            return Branches(f"match n {{ 0 => {text[0]}, {second} => {text[1]}, _ => {text[2]} }}", parts,
                            lambda n: 0 if n == 0 else 1 if n == second else 2)
        if kind == "block":
            return Branches(f"{{ let q = {r.randint(0, 5)}; {text[0]} }}", parts, lambda n: 0)
        return Branches(f"if n {sign} 0 {{ if n > 5 {{ {text[0]} }} else {{ {text[1]} }} }} else {{ {text[2]} }}", parts,
                        lambda n: 2 if not test(n) else 0 if n > 5 else 1)


def table(i):
    return i * 3 + 1


def show(name, t):
    """Statements that print every part of the variable `name`, and numbers computed from it.

    Half of it shows an integer where a float belongs, the quotient an `f64` for an `f32`."""
    if isinstance(t, str):
        if t == "u8":
            # Without a bounds check where the type is `u8`.
            return [f"println({name}, table[{name}]);"]
        if t in FLOATS:
            return [f"println({name}, {name} / 2, {name} / 0.0003);"]
        return [f"println({name}, {name} / 2);" if is_number(t) else f"println({name});"]
    out = []
    for i, u in enumerate(t[1] if t[0] == "tuple" else [t[1]] * t[2]):
        out.append(f"let {name}_{i} = {name}{f'.{i}' if t[0] == 'tuple' else f'[{i}]'};")
        out += show(f"{name}_{i}", u)
    return out


def shown(value, t, real):
    """The lines that `show(_, t)` prints for a value which is a `real`."""
    if not isinstance(t, str):
        for i, x in enumerate(value):
            yield from shown(x, t[1][i] if t[0] == "tuple" else t[1], real[1][i] if t[0] == "tuple" else real[1])
    elif t == "u8":
        if not 0 <= value < 256:
            raise Stopped
        yield f"{value} {table(value)}"
    else:
        parts = [value]
        if is_number(t):
            parts.append(half(value, real))
        if t in FLOATS:
            # An integer divided by an `f64` is one.
            number = "f32" if real == "f32" else "f64"
            parts.append(convert(value / convert(0.0003, number), number))
        yield " ".join(map(printed, parts))


# ---- places for a value ------------------------------------------------------
# Each gives items, the statements of a function, and `plan`. That finds the types, or
# raises `Refused`, and gives a function from `n` to the lines printed.

def alternatives(x):
    """The values that `x` may have, without the branches around them."""
    return [a for b in x.branches for a in alternatives(b)] if isinstance(x, Branches) else [x]


def first_use(values):
    return pinned(typed(values[0], None, EARLY))


def first_known(values):
    """An argument that is only a literal leaves the decision to the next."""
    return pinned(next((t for t in (typed(x, None, EARLY) for x in values) if t != LITERAL), LITERAL))


def any_use(values, rule=RULE):
    """Each use decides what those before it leave open. The branches of one do not see each other."""
    t = None
    for x in values:
        want = None if t == LITERAL else t
        for a in alternatives(x):
            found = typed(a, want, rule)
            t = found if t is None else join(t, found)
    return pinned(t)


def parameter(v, decide):
    """The type of a type parameter `T`, when all of the values are a `T`.

    `decide` gives what has to work. Sometimes `check` takes the literals inside of a
    value for `i64`s before it sees the use that decides: it refuses `h((1, 2), (x, 2))`
    for `fn h<T>(a: T, b: T)` when `x` is a `u8`. The specification leaves that open, so
    either answer is fine there. When `check` accepts it, the values have to be right."""
    def find(*values):
        def all_are(t):
            for x in values:
                typed(x, t)
            return t

        try:
            all_are(decide(values))
        except Refused:
            v.may_refuse = True
        return all_are(any_use(values, LATE))
    return find


def first_decides(first, *later):
    t = pinned(typed(first))
    for x in later:
        typed(x, t)
    return t


def written(t):
    def find(*values):
        for x in values:
            typed(x, t)
        return t
    return find


def lines(t, find, values, pick):
    """The plan for places that compute all of `values`, then print those that `pick` names."""
    def plan():
        real = find(*values)

        def run(n):
            all_values = [convert(x.value(n), real) for x in values]
            for i in pick(n):
                yield from shown(all_values[i], t, real)
        return run
    return plan


def in_let(v, t, i):
    a = v.value(t)
    return [], [f"let a = {a.text};"] + show("a", t), lines(t, first_decides, [a], lambda n: [0])


def in_branches(v, t, i):
    a = v.branches(t)
    return [], [f"let a = {a.text};"] + show("a", t), lines(t, first_decides, [a], lambda n: [0])


def in_assignment(v, t, i):
    a, b = v.value(t), v.value(t)
    return [], [f"let mut a = {a.text};", f"a = {b.text};"] + show("a", t), lines(t, first_decides, [a, b], lambda n: [1])


def in_comparison(v, t, i):
    a, b, c, d, e, f = [v.value(t) for _ in range(6)]
    body = [f"println({a.text} == {b.text});", f"let a = {c.text};", f"println(a == {d.text}, {e.text} != a);",
            f"if a == ({f.text}) {{ println(\"same\"); }}"]

    def both(x, y):
        """Two numbers compare as they are, the literals in two tuples have one type."""
        t = join(typed(x), typed(y))
        if isinstance(t, str):
            return t
        t = pinned(t)
        x.settle(t)
        y.settle(t)
        return t

    def plan():
        first = both(a, b)
        real = pinned(typed(c))
        # `kept` is the variable `a` of the program.
        kept = Known("a", real, None)
        types = [both(kept, x) for x in (d, e, f)]

        def run(n):
            yield printed(convert(a.value(n), first) == convert(b.value(n), first))
            value = convert(c.value(n), real)
            same = []
            for x, u in zip((d, e), types):
                same.append(convert(x.value(n), u) == value)
            yield f"{printed(same[0])} {printed(not same[1])}"
            if convert(f.value(n), types[2]) == value:
                yield "same"
        return run
    return [], body, plan


def in_argument(v, t, i):
    a = v.value(t)
    items = [f"fn h{i}(a: {type_text(t)}, table: &[i64; 256]) {{ {' '.join(show('a', t))} }}"]
    return items, [f"h{i}({a.text}, &table);"], lines(t, written(t), [a], lambda n: [0])


def in_return(v, t, i):
    inner = Values(v.r, v.literals, True)
    a, b = inner.value(t), inner.value(t)
    items = [f"fn h{i}(n: i64) -> {type_text(t)} {{ {' '.join(inner.lets)} if n > 0 {{ return {a.text}; }} {b.text} }}"]
    # Only one of the two is computed.
    taken = Branches("", [a, b], lambda n: 0 if n > 0 else 1)
    return items, [f"let a = h{i}(n);"] + show("a", t), lines(t, written(t), [taken], lambda n: [0])


def in_vec(v, t, i):
    a, b, c = v.value(t), v.value(t), v.value(t)
    body = ["let mut v = Vec::new();", f"v.push({a.text});", f"v.push({b.text});", f"v[0] = {c.text};",
            "let a = v.get(0);", "let b = v.get(1);"]
    return [], body + show("a", t) + show("b", t), lines(t, parameter(v, any_use), [a, b, c], lambda n: [2, 1])


def in_map(v, t, i):
    a, b = v.value(t), v.value(t)
    body = ["let mut m = Map::new();", f'm.insert("x", {a.text});', f'm.insert("y", {b.text});', 'let a = m.get("y");']
    return [], body + show("a", t), lines(t, parameter(v, any_use), [a, b], lambda n: [1])


def in_struct(v, t, i):
    a, b = v.value(t), v.value(t)
    body = [f"let mut s = S{i} {{ f: {a.text} }};", f"s.f = {b.text};", "let a = s.f;"]
    return [f"struct S{i} {{ f: {type_text(t)} }}"], body + show("a", t), lines(t, written(t), [a, b], lambda n: [1])


def in_generic_struct(v, t, i):
    a, b = v.value(t), v.value(t)
    body = [f"let s = S{i} {{ f: {a.text}, g: {b.text} }};", "let a = s.f;", "let b = s.g;"]
    items = [f"struct S{i}<T> {{ f: T, g: T }}"]
    return items, body + show("a", t) + show("b", t), lines(t, parameter(v, first_known), [a, b], lambda n: [0, 1])


def in_generic_call(v, t, i):
    a, b = v.value(t), v.value(t)
    items = [f"fn h{i}<T>(a: T, b: T, first: bool) -> T {{ if first {{ a }} else {{ b }} }}"]
    body = [f"let a = h{i}({a.text}, {b.text}, n > 0);"]
    return items, body + show("a", t), lines(t, parameter(v, first_known), [a, b], lambda n: [0 if n > 0 else 1])


def in_maybe(v, t, i):
    a, b = v.value(t), v.value(t)
    body = [f"let m = if n > 0 {{ Maybe::Yes({a.text}) }} else {{ Maybe::Yes({b.text}) }};",
            f"match m {{ Maybe::Yes(a) => {{ {' '.join(show('a', t))} }} Maybe::No => {{}} }}"]

    def plan():
        real = parameter(v, first_use)(a, b)
        return lambda n: shown(convert((a if n > 0 else b).value(n), real), t, real)
    return [], body, plan


def in_closure(v, t, i):
    a = v.branches(t, 2)
    body = [f"let g = |n: i64| -> {type_text(t)} {{ {a.text} }};", "let a = g(n);"]
    return [], body + show("a", t), lines(t, written(t), [a], lambda n: [0])


def in_buffer(v, t, i):
    a, b = v.value(t), v.value(t)
    body = [f"let mut s = buffer_filled(2, {a.text});", f"buffer_set(&mut s, 1, {b.text});",
            "let a = buffer_get(&s, 0);", "let b = buffer_get(&s, 1);"]
    return [], body + show("a", t) + show("b", t), lines(t, first_decides, [a, b], lambda n: [0, 1])


def in_repeated(v, t, i):
    a, b = v.value(t), v.value(t)
    body = [f"let mut r = [{a.text}; 2];", f"r[1] = {b.text};"]
    return [], body + show("r", ("array", t, 2)), lines(t, first_decides, [a, b], lambda n: [0, 1])


def elements(*values):
    return Array(list(values)).find_type(None)[1]


def in_loop(v, t, i):
    values = [v.value(t) for _ in range(3)]
    body = [f"for a in {Array(values).text} {{ {' '.join(show('a', t))} }}"]
    return [], body, lines(t, elements, values, lambda n: [0, 1, 2])


def in_index(v, t, i):
    values = [v.value(t), v.value(t)]
    return [], [f"let a = {Array(values).text}[n % 2];"] + show("a", t), lines(t, elements, values, lambda n: [n % 2])


def in_array(v, t, i):
    values = [v.value(t) for _ in range(3)]
    body = [f"let r = {Array(values).text};", "let a = r[n % 3];", "let b = r[0];"]
    return [], body + show("a", t) + show("b", t), lines(t, elements, values, lambda n: [n % 3, 0])


def in_field(v, t, i):
    a, b = v.value(t), v.value(t)

    def plan():
        other, real = pinned(typed(a)), pinned(typed(b))

        def run(n):
            convert(a.value(n), other)
            yield from shown(convert(b.value(n), real), t, real)
        return run
    return [], [f"let a = ({a.text}, {b.text}).1;"] + show("a", t), plan


PLACES = [in_let, in_let, in_assignment, in_comparison, in_comparison, in_argument, in_return, in_branches, in_branches,
          in_vec, in_vec, in_struct, in_generic_struct, in_maybe, in_closure, in_buffer, in_repeated, in_map, in_loop,
          in_generic_call, in_index, in_field, in_array, in_array]
DECLARED = (in_argument, in_return, in_struct, in_closure)


class Function:
    """A random function, whether `check` has to refuse it, and what it prints."""

    def __init__(self, seed, i):
        r = random.Random(f"{seed} {i}")
        self.i = i
        place = r.choice(PLACES)
        v = Values(r, r.choice([0.4, 0.7, 0.9, 1.0]), place in DECLARED)
        self.place = place.__name__
        items, body, plan = place(v, random_type(r, r.choice([1, 2, 2, 3])), i)
        body = [f'println("-- {i}");'] + v.lets + body
        self.text = "\n".join(items + [f"fn w{i}(n: i64, table: [i64; 256]) {{"] + ["    " + x for x in body] + ["}", ""])
        self.refused = None
        self.may_refuse = self.stops = False
        self.output = []
        try:
            run = plan()
        except Refused as why:
            self.refused = str(why)
            return
        self.may_refuse = v.may_refuse
        try:
            for n in INPUTS:
                self.output.append(f"-- {i}")
                self.output.extend(run(n))
        except Stopped:
            self.stops = True


def program(functions):
    calls = [f"    w{f.i}({n}, table);" for f in functions for n in INPUTS]
    return (HEAD + "".join(f.text + "\n" for f in functions)
            + "fn main() {\n    let mut table = [0; 256];\n    for i in 0..256 { table[i] = i * 3 + 1; }\n"
            + "\n".join(calls) + "\n}\n")


# ---- the compiler ------------------------------------------------------------

class Tester:
    def __init__(self, binary, directory):
        self.binary, self.directory = binary, directory
        self.env = {**os.environ, "SAANRU_CACHE": os.path.join(directory, "cache")}

    def run(self, *command):
        try:
            p = subprocess.run(command, capture_output=True, text=True, timeout=120, env=self.env, cwd=self.directory)
        except subprocess.TimeoutExpired:
            return "timeout", "", ""
        return p.returncode, p.stdout, p.stderr

    def check(self, f):
        """Whether `check` accepts `f`, and None or what is wrong with that."""
        path = os.path.join(self.directory, f"check{f.i}.snru")
        Path(path).write_text(program([f]))
        status, _, err = self.run(self.binary, "check", path)
        os.remove(path)
        accepted = status == 0
        if status not in (0, 1) or "panicked" in err:
            return False, f"`check` ends with {status}\n{err}"
        if accepted:
            return True, f.refused and f"`check` accepts it, but it should not: {f.refused}"
        if not f.refused and not f.may_refuse:
            return False, f"`check` refuses it, but every literal fits:\n{err}"
        if not set(re.findall(r"error\[(\w+)\]", err)) & CODES:
            return False, f"`check` refuses it, but not for its numbers:\n{err}"
        return False, None

    def compare(self, functions, name):
        """None, or how the program of `functions` differs from what it has to do."""
        path, native = os.path.join(self.directory, name + ".snru"), os.path.join(self.directory, name)
        Path(path).write_text(program(functions))
        status, _, err = self.run(self.binary, "build", path, "-o", native, "--opt-level", "0")
        if status:
            return f"`check` accepts it, `build` does not:\n{err}"
        want = [line for f in functions for line in f.output]
        stops = any(f.stops for f in functions)
        results = {"native code": self.run(native), "the interpreter": self.run(self.binary, "run", "--interp", path)}
        os.remove(native)
        for who, (status, out, err) in results.items():
            if "wrong proof" in err:
                return err
            if status != (2 if stops else 0):
                return f"{who} ends with {status} instead of {2 if stops else 0}\n{err}"
            got = out.splitlines()
            if got != want:
                at = next((i for i, (a, b) in enumerate(zip(got, want)) if a != b), min(len(got), len(want)))
                return f"{who} prints {got[at:at + 1]} as line {at + 1} instead of {want[at:at + 1]}"
        # The message and its place. The interpreter shows the line as well.
        errors = [err.splitlines()[:2] for _, _, err in results.values()]
        if errors[0] != errors[1]:
            return "the errors differ:\n" + "\n".join(sum(errors, []))
        return None

    def test(self, functions):
        """The mistakes in accepted functions as (functions, text)."""
        why = self.compare(functions, f"run{functions[0].i}")
        if why is None or len(functions) == 1:
            return [(functions, why)] if why else []
        alone = [found for f in functions for found in self.test([f])]
        return alone or [(functions, why)]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=300, help="number of functions")
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--bin", default=str(BIN))
    args = ap.parse_args()
    functions = [Function(args.seed, i) for i in range(args.runs)]
    wrong = []
    with tempfile.TemporaryDirectory(prefix="saanru-literal-") as tmp, ThreadPoolExecutor(os.cpu_count()) as pool:
        tester = Tester(os.path.abspath(args.bin), tmp)
        accepted = []
        for f, (fine, why) in zip(functions, pool.map(tester.check, functions)):
            if why:
                wrong.append(([f], why))
            elif fine:
                accepted.append(f)
        # One build for many is faster, but a program that stops says nothing about the rest.
        calm = [f for f in accepted if not f.stops]
        jobs = [calm[i:i + GROUP] for i in range(0, len(calm), GROUP)] + [[f] for f in accepted if f.stops]
        for found in pool.map(tester.test, jobs):
            wrong += found
    for group, why in wrong[:3]:
        print(f"WRONG (seed {args.seed}, function {group[0].i}, {group[0].place}): {why}\n\n{program(group)}")
    stops = sum(f.stops for f in accepted)
    refused = sum(f.refused is not None for f in functions)
    print(f"literal_fuzz: {args.runs} functions, {len(accepted)} accepted, {stops} of them stop; "
          f"{refused} have to be refused; {len(wrong)} wrong")
    # About four of five are accepted.
    if len(accepted) < args.runs // 2 or not accepted:
        print("FAIL: too few were accepted to test anything")
        return 1
    if wrong:
        places = Counter(group[0].place for group, _ in wrong)
        print("FAIL:", ", ".join(f"{n} {place}" for place, n in places.most_common()))
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
