#!/usr/bin/env python3
"""Compares recursive enums with Python tuples on random programs: copies stay
what they were, parts can be taken out and put elsewhere, and nothing is freed
twice or leaked. Usage: tree_model.py [programs] [seed]."""
import random
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"
HEAD = """mod std;
use std::vec::Vec;
use std::result::Maybe;
enum T { Nil, Leaf(String), Two(T, i64, T), Pair((T, T)), Wrap(Box) }
struct Box { name: String, inner: Maybe<T> }
fn left(t: T) -> T { match t { T::Two(l, _, _) => l, T::Pair(p) => p.0, T::Wrap(b) => match b.inner { Maybe::Yes(x) => x, Maybe::No => T::Nil }, _ => t } }
fn right(t: &T) -> T { match t { T::Two(_, _, r) => r, T::Pair(p) => p.1, _ => T::Nil } }
fn flip(t: &T) -> T {
    match t {
        T::Two(l, n, r) => T::Two(flip(&r), n + 1, flip(&l)),
        T::Pair(p) => T::Pair((flip(&p.1), flip(&p.0))),
        T::Wrap(b) => { let mut b = b; str_push(b.name, "'"); T::Wrap(b) }
        _ => t,
    }
}
fn count(t: &T) -> i64 {
    match t {
        T::Nil => 0,
        T::Leaf(s) => len(s),
        T::Two(l, n, r) => count(&l) + count(&r) + n,
        T::Pair(p) => count(&p.0) + count(&p.1),
        T::Wrap(b) => len(b.name) + match b.inner { Maybe::Yes(x) => count(&x), Maybe::No => 1 },
    }
}
fn change(t: &mut T, s: str) { t = T::Two(t, 1, T::Leaf(str_from(s))); }
"""
NIL = ("Nil",)


def left(t):
    return {"Two": lambda: t[1], "Pair": lambda: t[1], "Wrap": lambda: t[2] or NIL}.get(t[0], lambda: t)()


def right(t):
    return {"Two": lambda: t[3], "Pair": lambda: t[2]}.get(t[0], lambda: NIL)()


def flip(t):
    if t[0] == "Two":
        return ("Two", flip(t[3]), t[2] + 1, flip(t[1]))
    if t[0] == "Pair":
        return ("Pair", flip(t[2]), flip(t[1]))
    return ("Wrap", t[1] + "'", t[2]) if t[0] == "Wrap" else t


def count(t):
    return {
        "Nil": lambda: 0,
        "Leaf": lambda: len(t[1]),
        "Two": lambda: count(t[1]) + count(t[3]) + t[2],
        "Pair": lambda: count(t[1]) + count(t[2]),
        "Wrap": lambda: len(t[1]) + (count(t[2]) if t[2] else 1),
    }[t[0]]()


def show(t):
    if t[0] == "Nil":
        return "T::Nil"
    if t[0] == "Leaf":
        return f"T::Leaf({t[1]})"
    if t[0] == "Two":
        return f"T::Two({show(t[1])}, {t[2]}, {show(t[3])})"
    if t[0] == "Pair":
        return f"T::Pair(({show(t[1])}, {show(t[2])}))"
    m = "std::result::Maybe<T>"
    return f"T::Wrap(Box {{ name: {t[1]}, inner: {m}::Yes({show(t[2])}) }})" if t[2] else f"T::Wrap(Box {{ name: {t[1]}, inner: {m}::No }})"


def case(seed):
    r = random.Random(seed)
    n = 4
    v = [NIL] * n
    code = [f"let mut v{i} = T::Nil;" for i in range(n)] + ["let mut all: Vec<T> = std::vec::empty();"]
    kept, want = [], []
    for step in range(r.randrange(10, 60)):
        a, b, c = (r.randrange(n) for _ in range(3))
        op = r.randrange(12)
        size = max(count(t) for t in v)
        if op in (1, 2, 3, 4) and (size > 3000 or len(show(v[b])) + len(show(v[c])) > 20000):
            op = 5
        if op == 0:
            code.append(f'v{a} = T::Leaf(str_from("s{step}"));')
            v[a] = ("Leaf", f"s{step}")
        elif op == 1:
            code.append(f"v{a} = T::Two(v{b}.clone(), {step}, v{c}.clone());")
            v[a] = ("Two", v[b], step, v[c])
        elif op == 2:
            code.append(f"v{a} = T::Pair((v{b}.clone(), v{c}.clone()));")
            v[a] = ("Pair", v[b], v[c])
        elif op == 3:
            some = r.random() < 0.8
            code.append(f'v{a} = T::Wrap(Box {{ name: str_from("w"), inner: {f"Maybe::Yes(v{b}.clone())" if some else "Maybe::No"} }});')
            v[a] = ("Wrap", "w", v[b] if some else None)
        elif op == 4:
            code.append(f'change(&mut v{a}, "c{step}");')
            v[a] = ("Two", v[a], 1, ("Leaf", f"c{step}"))
        elif op == 5:
            code.append(f"v{a} = left(v{b}.clone());")
            v[a] = left(v[b])
        elif op == 6:
            code.append(f"v{a} = right(&v{b});")
            v[a] = right(v[b])
        elif op == 7:
            code.append(f"v{a} = flip(&v{b});")
            v[a] = flip(v[b])
        elif op == 8:
            code.append(f"println(count(&v{a}), v{a} == v{b});")
            want.append(f"{count(v[a])} {str(v[a] == v[b]).lower()}")
        elif op == 9:
            code.append(f"all.push(v{a}.clone());")
            kept.append(v[a])
        elif op == 10 and kept and a != b:
            i = r.randrange(len(kept))
            code.append(f"v{a} = all[{i}]; all[{i}] = v{b}.clone();")
            v[a], kept[i] = kept[i], v[b]
        elif op == 11:
            code.append(f"if let T::Two(l, x, _) = v{a}.clone() {{ let l = flip(&l); println(x, l); v{b} = l; }} else {{ println(v{a}); }}")
            if v[a][0] == "Two":
                l = flip(v[a][1])
                want.append(f"{v[a][2]} {show(l)}")
                v[b] = l
            else:
                want.append(show(v[a]))
    code += [f"println(v{i});" for i in range(n)] + ["for i in 0..len(all) { println(all[i]); }"]
    want += [show(t) for t in v + kept]
    return HEAD + "fn main() {\n    " + "\n    ".join(code) + "\n}\n", "".join(w + "\n" for w in want)


def main():
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 20
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    with tempfile.TemporaryDirectory() as tmp:
        path, exe = Path(tmp) / "case.snru", Path(tmp) / "case"
        for seed in range(first, first + runs):
            text, want = case(seed)
            path.write_text(text)
            flags = "-fsanitize=address,undefined -g"
            built = subprocess.run([str(BIN), "build", str(path), "-o", str(exe), "--cc-flags", flags, *(["--parallel"] if seed % 3 == 0 else [])],
                                   capture_output=True, text=True, timeout=120)
            if built.returncode != 0:
                print(f"FAIL (tree model, build) seed {seed}: {(built.stdout + built.stderr)[:3000]}\n{text}")
                return 1
            for how in ([str(exe)], [str(BIN), "run", str(path), "--interp"]):
                r = subprocess.run(how, capture_output=True, text=True, timeout=120)
                if (r.returncode, r.stdout) != (0, want):
                    print(f"FAIL (tree model) seed {seed} {how[1:]}: {r.stderr[:1500]}\n{text}\nwanted {want[:2000]}\ngot {r.stdout[:2000]}")
                    return 1
                exe.unlink(missing_ok=True)
    print(f"tree model: {runs} programs behaved like tuples")
    return 0


if __name__ == "__main__":
    sys.exit(main())
