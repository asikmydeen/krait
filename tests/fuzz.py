#!/usr/bin/env python3
"""Random-program differential testing for Saanru.

Generates random type-correct programs, runs each through the interpreter and
through the C backend, and requires identical output and exit status.

usage: python3 tests/fuzz.py [--runs N] [--seed S] [--keep]

Programs are built only from constructs that terminate and cannot trap:
counter-bounded loops, in-bounds indices, no division, small integers.
"""

import argparse
import os
import random
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "saanru")

INT_LITERAL = [str(n) for n in range(0, 6)]


def expr(rng, names, depth=2):
    if depth <= 0 or rng.random() < 0.35:
        return rng.choice(names + INT_LITERAL)
    op = rng.choice(["+", "-", "*"])
    return "(%s %s %s)" % (expr(rng, names, depth - 1), op, expr(rng, names, depth - 1))


def gen_loop_body(rng, names, indent="        "):
    lines = []
    lines.append(indent + "acc = acc + %s;" % expr(rng, names))
    if rng.random() < 0.5:
        lines.append(indent + "if %s > %d {" % (expr(rng, names), rng.randint(0, 10)))
        lines.append(indent + "    acc = acc - %d;" % rng.randint(0, 3))
        lines.append(indent + "}")
    lines.append(indent + "arr[i %% 8] = arr[i %% 8] + %s;" % expr(rng, names))
    if rng.random() < 0.3:
        lines.append(indent + "arr[%d] = %s;" % (rng.randrange(8), expr(rng, names)))
    lines.append(indent + "i = i + 1;")
    return lines


def gen_struct_program(rng):
    """Struct + &mut reference + function call template."""
    lines = [
        "struct P {",
        "    a: i64,",
        "    b: i64,",
        "}",
        "",
        "fn bump(p: &mut P, d: i64) {",
        "    p.a = p.a + d;",
        "    p.b = p.b + p.a;",
        "}",
        "",
        "fn main() {",
        "    let mut p = P { a: %d, b: %d };" % (rng.randint(0, 4), rng.randint(0, 4)),
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(1, 5),
        "        bump(&mut p, %s);" % expr(rng, ["i"]),
        "        i = i + 1;",
        "    }",
        "    println(p.a);",
        "    println(p.b);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_enum_program(rng):
    """Enum with payloads, match, and a helper returning an enum."""
    lines = [
        "enum E {",
        "    A,",
        "    B(i64),",
        "    C(i64, i64),",
        "}",
        "",
        "fn pick(n: i64) -> E {",
        "    if n % 3 == 0 {",
        "        return E::A;",
        "    }",
        "    if n % 3 == 1 {",
        "        return E::B(n);",
        "    }",
        "    return E::C(n, n * 2);",
        "}",
        "",
        "fn score(e: E) -> i64 {",
        "    match e {",
        "        E::A => {",
        "            return %d;" % rng.randint(0, 3),
        "        }",
        "        E::B(x) => {",
        "            return x + %d;" % rng.randint(0, 3),
        "        }",
        "        E::C(x, y) => {",
        "            return x - y;",
        "        }",
        "    }",
        "}",
        "",
        "fn main() {",
        "    let mut total = 0;",
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(1, 8),
        "        total = total + score(pick(i));",
        "        i = i + 1;",
        "    }",
        "    println(total);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_closure_program(rng):
    """A closure capturing a local, called in a loop."""
    lines = [
        "fn main() {",
        "    let base = %d;" % rng.randint(0, 5),
        "    let f = |x: i64| -> i64 {",
        "        return x * base + %d;" % rng.randint(0, 3),
        "    };",
        "    let mut total = 0;",
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(1, 6),
        "        total = total + f(i);",
        "        i = i + 1;",
        "    }",
        "    println(total);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_string_program(rng):
    """Heap strings: push in a loop, then measure and print."""
    lines = [
        "fn main() {",
        "    let mut s = str_from(\"ab\");",
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(0, 5),
        "        s = str_push(s, \"cd\");",
        "        i = i + 1;",
        "    }",
        "    println(str_len(s));",
        "    println(s);",
        "    println(str_find(s, \"d\"));",
        "    let t = str_from(\"abcd\");",
        "    println(s == t);",
        "    println(s == \"abcd\");",
        "    match s {",
        "        \"abcd\" => {",
        "            println(1);",
        "        }",
        "        _ => {",
        "            println(0);",
        "        }",
        "    }",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_ref_program(rng):
    """A local &mut binding: writes go through the cell and back."""
    lines = [
        "fn main() {",
        "    let mut x = %d;" % rng.randint(0, 5),
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(1, 5),
        "        {",
        "            let mut r = &mut x;",
        "            r = r + i;",
        "            r = r * 2;",
        "        }",
        "        i = i + 1;",
        "    }",
        "    println(x);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_buffer_program(rng):
    """Heap buffer writes and reads."""
    n = rng.randint(1, 5)
    lines = [
        "fn main() {",
        "    let b = buffer_filled(%d, %d);" % (n, rng.randint(0, 3)),
        "    let mut i = 0;",
        "    while i < %d {" % n,
        "        buffer_set(b, i, i * %d);" % rng.randint(1, 4),
        "        i = i + 1;",
        "    }",
        "    let mut total = 0;",
        "    let mut j = 0;",
        "    while j < %d {" % n,
        "        total = total + buffer_get(b, j);",
        "        j = j + 1;",
        "    }",
        "    println(total);",
        "    println(buffer_len(b));",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_higher_order_program(rng):
    """A closure passed to a function-typed parameter."""
    lines = [
        "fn apply(f: fn(i64) -> i64, x: i64) -> i64 {",
        "    return f(x);",
        "}",
        "",
        "fn main() {",
        "    let k = %d;" % rng.randint(0, 4),
        "    let c = %d;" % rng.randint(0, 3),
        "    let f = |x: i64| -> i64 {",
        "        return x * k + c;",
        "    };",
        "    let mut total = 0;",
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(0, 6),
        "        total = total + apply(f, i);",
        "        i = i + 1;",
        "    }",
        "    println(total);",
        "    println(apply(f, %d));" % rng.randint(0, 5),
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_map_program(rng):
    """The standard library map, driven from a loop."""
    lines = [
        "mod std;",
        "",
        "fn main() {",
        "    let mut m = std::map::new();",
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(1, 9),
        "        let key = int_to_str(i % 3);",
        "        let mut c = 0;",
        "        if m.contains(&key) {",
        "            c = m.get(&key);",
        "        }",
        "        m.insert(key, c + 1);",
        "        i = i + 1;",
        "    }",
        "    println(m.len());",
        "    let k = str_from(\"1\");",
        "    println(m.get(&k));",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_print_program(rng):
    """Aggregate printing: arrays, structs and enums must render identically."""
    k = rng.randint(0, 9)
    lines = [
        "struct P {",
        "    a: i64,",
        "    b: bool,",
        "}",
        "",
        "enum E {",
        "    X,",
        "    Y(i64),",
        "}",
        "",
        "fn main() {",
        "    let arr = [%d, %d, %d];" % (k, k + 1, k + 2),
        "    println(arr);",
        "    println(P { a: %d, b: %s });" % (k, "true" if rng.random() < 0.5 else "false"),
        "    println(E::X);",
        "    println(E::Y(%d));" % k,
        "    let grid = [[%d, 2], [3, 4]];" % k,
        "    println(grid);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_nested_generic_program(rng):
    """Nested generic structs through a generic function."""
    lines = [
        "struct Pair<A, B> {",
        "    first: A,",
        "    second: B,",
        "}",
        "",
        "struct Wrap<T> {",
        "    inner: T,",
        "}",
        "",
        "fn swap<A, B>(p: Pair<A, B>) -> Pair<B, A> {",
        "    return Pair<B, A> { first: p.second, second: p.first };",
        "}",
        "",
        "fn main() {",
        "    let p = Pair<i64, bool> { first: %d, second: true };" % rng.randint(0, 9),
        "    let q = swap<i64, bool>(p);",
        "    println(q.first);",
        "    println(q.second);",
        "    let w = Wrap<Pair<bool, i64>> { inner: q };",
        "    println(w.inner.first);",
        "    println(w.inner.second);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_scalar_match_program(rng):
    """match on integers, booleans and strings."""
    lines = [
        "fn classify(n: i64) -> i64 {",
        "    match n {",
        "        0 => {",
        "            return %d;" % rng.randint(0, 5),
        "        }",
        "        1 => {",
        "            return %d;" % rng.randint(0, 5),
        "        }",
        "        -1 => {",
        "            return 99;",
        "        }",
        "        _ => {",
        "            return n * 2;",
        "        }",
        "    }",
        "}",
        "",
        "fn tag(b: bool) -> i64 {",
        "    match b {",
        "        true => {",
        "            return 1;",
        "        }",
        "        false => {",
        "            return 0;",
        "        }",
        "    }",
        "}",
        "",
        "fn word(s: str) -> i64 {",
        "    match s {",
        "        \"a\" => {",
        "            return 10;",
        "        }",
        "        \"bb\" => {",
        "            return 20;",
        "        }",
        "        _ => {",
        "            return 0;",
        "        }",
        "    }",
        "}",
        "",
        "fn main() {",
        "    let mut total = 0;",
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(1, 7),
        "        total = total + classify(i - 1);",
        "        total = total + tag(i % 2 == 0);",
        "        i = i + 1;",
        "    }",
        "    println(total);",
        "    println(word(\"a\"));",
        "    println(word(\"bb\"));",
        "    println(word(\"zzz\"));",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_tuple_program(rng):
    """Multiple return values, .0 access and destructuring."""
    b = rng.randint(1, 5)
    lines = [
        "fn divmod(a: i64, b: i64) -> (i64, i64) {",
        "    return (a / b, a % b);",
        "}",
        "",
        "fn main() {",
        "    let (q, r) = divmod(%d, %d);" % (rng.randint(0, 40), b),
        "    println(q);",
        "    println(r);",
        "    let t = (q, true);",
        "    println(t.0);",
        "    println(t.1);",
        "    println(divmod(q + 7, %d));" % b,
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_vec_methods_program(rng):
    """A tour of Vec<i64> methods."""
    vals = [rng.randint(-9, 9) for _ in range(4)]
    lines = [
        "mod std;",
        "",
        "fn main() {",
        "    let mut v = std::vec::new<i64>(4, 0);",
    ]
    for k in vals:
        lines.append("    v.push(%d);" % k)
    lines += [
        "    println(v.len());",
        "    v.sort();",
        "    println(v.get(0));",
        "    println(v.get(3));",
        "    v.reverse();",
        "    println(v.get(0));",
        "    println(v.index_of(%d));" % vals[0],
        "    println(v.contains(%d));" % vals[1],
        "    v.remove_at(1);",
        "    println(v.len());",
        "    println(v.min());",
        "    println(v.max());",
        "    println(v.sum());",
        "    println(v.fold(0, |a: i64, b: i64| -> i64 {",
        "        return a * 2 + b;",
        "    }));",
        "    let evens = v.filter(|x: i64| -> bool {",
        "        return x % 2 == 0;",
        "    });",
        "    println(evens.len());",
        "    let doubled = v.map(|x: i64| -> i64 {",
        "        return x * 2;",
        "    });",
        "    println(doubled.sum());",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_string_methods_program(rng):
    """A tour of String methods."""
    k = rng.randint(1, 9)
    lines = [
        "mod std;",
        "",
        "fn main() {",
        "    let s = str_from(\"Saanru,Language,Test\");",
        "    let parts = s.split(\",\");",
        "    println(parts.len());",
        "    println(parts.join(\"|\"));",
        "    println(s.starts_with(\"Saanru\"));",
        "    println(s.ends_with(\"Test\"));",
        "    println(s.index_of(\"Lang\"));",
        "    println(s.char_at(0));",
        "    println(s.len());",
        "    let padded = str_from(\"%d\").pad_left(3, \"0\");" % k,
        "    println(padded);",
        "    println(str_from(\"42\").to_int());",
        "    println(s.replace(\",\", \";\"));",
        "    let ls = str_from(\"a\\nb\\nc\").lines();",
        "    println(ls.len());",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_arith_program(rng):
    """Arithmetic and array loop, with a top-level constant bound."""
    n = rng.randint(1, 6)
    lines = ["const LIMIT: i64 = %d * 2;" % n]
    lines.append("")
    lines.append("fn main() {")
    lines.append("    let mut acc = %d;" % rng.randint(0, 5))
    lines.append("    let mut arr = [0; 8];")
    lines.append("    let mut i = 0;")
    lines.append("    while i < LIMIT {")
    lines += gen_loop_body(rng, ["acc", "i"])
    lines.append("    }")
    lines.append("    println(acc);")
    lines.append("    println(arr[%d]);" % rng.randrange(8))
    lines.append("    println(i);")
    lines.append("}")
    return "\n".join(lines) + "\n"


# (weight, generator): every template below is reachable and has a non-zero weight.
def gen_or_pattern_program(rng):
    """match with or-patterns over enum variants, integers and strings."""
    k = rng.randint(0, 4)
    lines = [
        "enum E {",
        "    A,",
        "    B(i64),",
        "    C(i64),",
        "}",
        "",
        "fn score(e: E) -> i64 {",
        "    match e {",
        "        E::A => {",
        "            return %d;" % k,
        "        }",
        "        E::B(v) | E::C(v) => {",
        "            return v * 2;",
        "        }",
        "    }",
        "}",
        "",
        "fn classify(n: i64) -> i64 {",
        "    match n {",
        "        0 | 1 | 2 => {",
        "            return 10;",
        "        }",
        "        3 | 4 => {",
        "            return 20;",
        "        }",
        "        _ => {",
        "            return -1;",
        "        }",
        "    }",
        "}",
        "",
        "fn word(s: String) -> i64 {",
        "    match s {",
        "        \"yes\" | \"ok\" => {",
        "            return 1;",
        "        }",
        "        _ => {",
        "            return 0;",
        "        }",
        "    }",
        "}",
        "",
        "fn main() {",
        "    let mut total = 0;",
        "    total += score(E::A);",
        "    total += score(E::B(%d));" % rng.randint(0, 5),
        "    total += score(E::C(%d));" % rng.randint(0, 5),
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(1, 8),
        "        total += classify(i);",
        "        i += 1;",
        "    }",
        "    total += word(str_from(\"yes\"));",
        "    total += word(str_from(\"ok\"));",
        "    total += word(str_from(\"no\"));",
        "    println(total);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_vec_index_program(rng):
    """Vec indexing, assignment, len and for-iteration, plus compound assignment."""
    n = rng.randint(2, 5)
    lines = [
        "mod std;",
        "",
        "fn main() {",
        "    let mut v = std::vec::new<i64>(4, 0);",
    ]
    for i in range(n):
        lines.append("    v.push(%d);" % rng.randint(0, 9))
    lines += [
        "    println(len(v));",
        "    println(v[0]);",
        "    println(v[%d]);" % (n - 1),
        "    v[0] += 5;",
        "    v[1] = v[1] * 2;",
        "    println(v[0]);",
        "    println(v[1]);",
        "    let mut total = 0;",
        "    for x in v {",
        "        total += x;",
        "    }",
        "    println(total);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_if_let_program(rng):
    """if let / while let over a payload enum."""
    lines = [
        "enum Boxed {",
        "    Full(i64),",
        "    Empty,",
        "}",
        "",
        "fn make(n: i64, limit: i64) -> Boxed {",
        "    if n < limit && n % 2 == 0 {",
        "        return Boxed::Full(n);",
        "    }",
        "    return Boxed::Empty;",
        "}",
        "",
        "fn main() {",
        "    let mut total = 0;",
        "    let mut i = 0;",
        "    while i < %d {" % rng.randint(2, 8),
        "        if let Boxed::Full(v) = make(i, 100) {",
        "            total += v;",
        "        } else {",
        "            total -= 1;",
        "        }",
        "        i += 1;",
        "    }",
        "    println(total);",
        "    let mut next = 0;",
        "    while let Boxed::Full(v) = make(next, %d) {" % rng.randint(2, 10),
        "        total += v;",
        "        next += 2;",
        "    }",
        "    println(total);",
        "}",
    ]
    return "\n".join(lines) + "\n"


def gen_pattern_text_program(rng):
    """Guards, ranges, names for the whole value, patterns in patterns, `let` with a pattern,
    `f"..."` with widths, and texts that are added to each other."""
    n = lambda low=-3, high=12: rng.randint(low, high)
    guard = lambda name: rng.choice(["", "", f" if {name} {rng.choice(['<', '>', '!='])} {n()}", f" if {name} % 2 == {n(0, 1)}"])
    span = lambda: rng.choice([f"{n(-3, 2)}..={n(3, 9)}", f"..{n()}", f"{n()}..", f"{n(-3, 2)}..{n(3, 9)}", str(n())])
    layout = lambda: rng.choice(["", ":>6", ":<7", ":^5", ":04", ":*>8", ":3"])
    shapes = [f"Shape::Dot(Point {{ x: {span()}, y }}){guard('y')} => f\"dot {{y{layout()}}}\",",
              f"Shape::Dot(p @ Point {{ x: _, y: {span()} }}) => f\"{{p}}\" + \"{rng.choice(['', '!', 'é'])}\",",
              f"Shape::Line(Point {{ x: a, .. }}, Point {{ y: b @ ({span()} | {n(20, 30)}), .. }}){guard('a')} => f\"{{a{layout()}}}|{{b{layout()}}}\",",
              f"Shape::Named(name, Maybe::Yes(k @ {span()})) => name + f\"-{{k{layout()}}}\",",
              f"Shape::Named(name, _) if name.len() > {n(0, 3)} => f\"{{name:>5}}{{name.len()}}\","]
    rng.shuffle(shapes)
    values = [f"Shape::Dot(Point {{ x: {n()}, y: {n()} }})" for _ in range(4)] + [f"Shape::Line(Point {{ x: {n()}, y: 0 }}, Point {{ x: 1, y: {n()} }})" for _ in range(4)]
    values += [f"Shape::Named(str_from(\"{rng.choice(['', 'ab', 'name'])}\"), {rng.choice(['Maybe::No', f'Maybe::Yes({n()})'])})" for _ in range(4)]
    return "\n".join(["mod std;", "use std::result::Maybe;", "struct Point { x: i64, y: i64 }", "enum Shape { Dot(Point), Line(Point, Point), Named(String, Maybe<i64>) }",
        f"fn step(k: i64) -> i64 {{ match k {{ {span()} if k % 3 == {n(0, 2)} => 1, m @ 0..=5 => m, m if m > {n()} => m / 2, _ => 0 - 1 }} }}",
        "fn about(s: Shape) -> String {", "    match s {", *("        " + a for a in shapes[: rng.randint(2, 5)]), "        other => f\"other {other}\",", "    }", "}",
        "fn main() {", *(f"    println(about({v}));" for v in values), "    let mut all = str_new();", f"    for i in {n(-2, 0)}..{n(3, 9)} {{",
        f"        let (k, Point {{ x, .. }}) = (step(i), Point {{ x: i * {n(1, 5)}, y: i }});",
        f"        {rng.choice(['all = all + f', 'all += f', 'all = f'])}\"{{all.len(){layout()}}}{{k}},{{x{layout()}}}\"{rng.choice(['', ' + all.trim()', ' + int_to_str(k)'])};", "    }", "    println(all, all + \"|\" == \"\");", "}"]) + "\n"


TEMPLATES = [
    (0.05, gen_pattern_text_program),
    (0.07, gen_arith_program),
    (0.14, gen_struct_program),
    (0.13, gen_enum_program),
    (0.08, gen_closure_program),
    (0.08, gen_string_program),
    (0.06, gen_ref_program),
    (0.06, gen_buffer_program),
    (0.05, gen_higher_order_program),
    (0.05, gen_map_program),
    (0.04, gen_print_program),
    (0.03, gen_nested_generic_program),
    (0.04, gen_scalar_match_program),
    (0.02, gen_tuple_program),
    (0.02, gen_vec_methods_program),
    (0.02, gen_string_methods_program),
    (0.02, gen_or_pattern_program),
    (0.02, gen_vec_index_program),
    (0.02, gen_if_let_program),
]


def gen_program(rng):
    roll = rng.random()
    acc = 0.0
    for weight, generator in TEMPLATES:
        acc += weight
        if roll < acc:
            return generator(rng)
    return gen_arith_program(rng)


def run(cmd):
    p = subprocess.run(cmd, capture_output=True, text=True)
    return p.returncode, p.stdout


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=30)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--keep", action="store_true")
    args = ap.parse_args()

    if not os.path.exists(BIN):
        sys.exit("error: build first: cargo build --release")

    # Guard against a dispatch change silently making templates unreachable.
    total_weight = sum(w for w, _ in TEMPLATES)
    if abs(total_weight - 1.0) > 1e-9 or any(w <= 0 for w, _ in TEMPLATES):
        sys.exit("error: template weights must be positive and sum to 1.0 (got %r)" % total_weight)

    rng = random.Random(args.seed)
    tmpdir = tempfile.mkdtemp(prefix="saanru-fuzz-")
    failures = 0
    clipped = 0

    for k in range(args.runs):
        src = gen_program(rng)
        path = os.path.join(tmpdir, "f%d.snru" % k)
        exe = os.path.join(tmpdir, "f%d" % k)
        with open(path, "w") as f:
            f.write(src)

        icode, iout = run([BIN, "run", "--interp", path])
        # Integer arithmetic can overflow: both sides must agree on that too,
        # but a program that traps is less interesting, so count it separately.
        bcode, _ = run([BIN, "build", path, "-o", exe])
        if bcode != 0:
            print("BUILD FAILED for:\n" + src)
            failures += 1
            continue
        ccode, cout = run([exe])

        if icode == 2 or ccode == 2:
            clipped += 1
            if (icode == 2) != (ccode == 2):
                print("TRAP MISMATCH (interp %d, native %d) for:\n%s" % (icode, ccode, src))
                failures += 1
            continue
        if icode != ccode or iout != cout:
            print("MISMATCH (interp %d %r, native %d %r) for:\n%s" % (icode, iout, ccode, cout, src))
            failures += 1

    if not args.keep:
        for name in os.listdir(tmpdir):
            os.remove(os.path.join(tmpdir, name))
        os.rmdir(tmpdir)

    print("%d/%d programs agreed (%d trapped on overflow)" % (args.runs - failures, args.runs, clipped))
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
