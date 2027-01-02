#!/usr/bin/env python3
"""Compares `std::map` and `std::set` with a Python dict on random programs: keys and
values of many types, order, removal, keys written in each way, and enough of them to
grow the table several times. map_model.py [N [SEED]]"""
import random
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"
ITEMS = """struct Point { x: i64, name: String }
enum Kind { Plain, Number(i64), Both(String, u8), Deep(Kind) }
"""


def text(r, size):
    k = r.choice(["", "é", "a b", "longer than eight bytes ", "12345678"] + [f"k{i}" for i in range(size)])
    return k, k, [f'"{k}"', f'str_from("{k}")', f'&str_from("{k}")']


def number(r, size):
    k = r.choice([r.randint(-size, size), r.randint(-size, size) * 2**32, 2**63 - 1, -(2**63 - 1)])
    return k, str(k), [f"({k})", f"&({k})"]


def byte(r, size):
    k = r.randint(0, 255)
    return k, str(k), [f"({k} as u8)", f"&({k} as u8)"]


def unsigned(r, size):
    k = r.choice([r.randint(0, size), 2**64 - 1 - r.randint(0, size)])
    return k, str(k), [f"({k} as u64)", f"&({k} as u64)"]


def pair(r, size):
    k = (r.randint(0, 9), r.randint(-size, size))
    return k, f"({k[0]}, {k[1]})", [f"({k[0]}, {k[1]})", f"&({k[0]}, {k[1]})"]


def flags(r, size):
    k = tuple(r.random() < 0.5 for _ in range(3))
    words = ", ".join(str(b).lower() for b in k)
    return k, f"[{words}]", [f"[{words}]", f"&[{words}]"]


def point(r, size):
    x, name = r.randint(0, size), r.choice(["a", "b", ""])
    return (x, name), f"Point {{ x: {x}, name: {name} }}", [f'&Point {{ x: {x}, name: str_from("{name}") }}']


def kind(r, size, depth=0):
    n = r.randint(0, size)
    pick = r.randrange(4 if depth < 3 else 3)
    if pick == 0:
        return "Plain", "Kind::Plain", ["&Kind::Plain"]
    if pick == 1:
        return n, f"Kind::Number({n})", [f"&Kind::Number({n})"]
    if pick == 2:
        return ("s", n % 5), f"Kind::Both(s, {n % 5})", [f'&Kind::Both(str_from("s"), {n % 5})']
    k, shown, (code,) = kind(r, size, depth + 1)
    return ("deep", k), f"Kind::Deep({shown})", [f"&Kind::Deep({code[1:]})"]


KEYS = {"String": text, "i64": number, "u8": byte, "u64": unsigned, "(i64, i64)": pair, "[bool; 3]": flags, "Point": point, "Kind": kind}
# How to write a value, how it prints, and what `get` gives when there is none.
VALUES = {
    "i64": (lambda n: str(n), str, "0"),
    "f64": (lambda n: f"{n}.5", lambda n: f"{n}.500000", "0.000000"),
    "u8": (lambda n: str(abs(n)), lambda n: str(abs(n)), "0"),
    "String": (lambda n: f'str_from("v{n}")', lambda n: f"v{n}", None),
    "Point": (lambda n: f'Point {{ x: {n}, name: str_from("p") }}', lambda n: f"Point {{ x: {n}, name: p }}", None),
    "(bool, i64)": (lambda n: f"({str(n > 0).lower()}, {n})", lambda n: f"({str(n > 0).lower()}, {n})", None),
}


def case(seed):
    r = random.Random(seed)
    size = r.choice([3, 9, 20, 200])
    kt, vt = r.choice(list(KEYS)), r.choice([*VALUES, "set"])
    make = KEYS[kt]
    write, shown, missing = VALUES.get(vt, (None, None, None))
    model, code, want = {}, [], []
    grow = 0.55

    for _ in range(r.randrange(5, 40 + 2 * size)):
        # A map that shrinks again after it got its table is a case of its own.
        if r.random() < 0.05:
            grow = r.choice([0.1, 0.3, 0.55, 0.7])
        (k, look, codes), op = make(r, size), r.random()
        if grow < 0.55 and op >= grow and op < 0.6 and model:
            k, op = r.choice(list(model)), 0.6
            look, codes = model[k][:2]
        elif op < grow:
            op = 0
        key = r.choice(codes)
        if op < 0.55:
            v = r.randrange(-99, 99)
            code.append(f"m.insert({key});" if vt == "set" else f"m.insert({key}, {write(v)});")
            model[k] = (look, codes, v) if k not in model else (*model[k][:2], v)
        elif op < 0.7:
            code.append(f"println(m.remove({key}));")
            want.append(str(k in model).lower())
            model.pop(k, None)
        elif op > 0.97 and vt != "set":
            # What has a smaller number in its value goes.
            limit = r.randrange(-99, 99)
            test = {"i64": "v > LIMIT", "f64": "v > (LIMIT as f64) + 0.25", "u8": "(v as i64) > LIMIT", "String": "v.slice(1, v.len()).to_int() > LIMIT", "Point": "v.x > LIMIT", "(bool, i64)": "v.1 > LIMIT"}
            code.append(f"m.retain(|k: &{kt}, v: &{vt}| -> bool {{ {test[vt].replace('LIMIT', str(limit))} }});")
            kept = {"u8": abs, "f64": lambda n: float(f"{n}.5")}.get(vt, lambda n: n)
            model = {k: v for k, v in model.items() if kept(v[2]) > limit + 0.25}
        elif op > 0.93 and vt != "set":
            v = r.randrange(-99, 99)
            code.append(f"println(m.get_or_insert({key}, {write(v)}), m.len());")
            model.setdefault(k, (look, codes, v))
            want.append(f"{shown(model[k][2])} {len(model)}")
        elif vt == "set":
            code.append(f"println(m.contains({key}), m.len());")
            want.append(f"{str(k in model).lower()} {len(model)}")
        else:
            have, other = k in model, r.randrange(-99, 99)
            value = shown(model[k][2]) if have else None
            code.append(f"println(m.get_or({key}, {write(other)}), m.contains({r.choice(codes)}), m.len());")
            want.append(f"{value if have else shown(other)} {str(have).lower()} {len(model)}")
            if have or missing is not None:
                code.append(f"println(m.get({key}));")
                want.append(value if have else missing)
            code.append(f"match m.try_get({key}) {{ std::result::Maybe::Yes(v) => println(v), std::result::Maybe::No => println(\"none\") }}")
            want.append(value if have else "none")
    if vt == "set":
        code.append(f"for i in 0..m.len() {{ println(m.key_at(i)); }}\n m.each(|k: &{kt}| {{ println(k); }});")
        want += [look for look, _, _ in model.values()] * 2
    else:
        code.append(f"for i in 0..m.len() {{ println(m.key_at(i), m.value_at(i)); }}\n m.each(|k: &{kt}, v: &{vt}| {{ println(k, v); }});")
        code.append("let (ks, vs) = (m.keys(), m.values()); println(ks.len(), vs.len());")
        want += [f"{look} {shown(v)}" for look, _, v in model.values()] * 2 + [f"{len(model)} {len(model)}"]
    made = f"std::set::Set<{kt}> = std::set::new()" if vt == "set" else f"std::map::Map<{kt}, {vt}> = std::map::new()"
    return f"mod std;\n{ITEMS}fn main() {{\n let mut m: {made};\n " + "\n ".join(code) + "\n}\n", "".join(w + "\n" for w in want)


def main():
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 30
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "case.snru"
        for seed in range(first, first + runs):
            text, want = case(seed)
            path.write_text(text)
            for how in ([], ["--interp"]):
                r = subprocess.run([str(BIN), "run", str(path), *how], capture_output=True, text=True, timeout=600)
                if (r.returncode, r.stdout) != (0, want):
                    print(f"FAIL (map model) seed {seed} {how}: {r.stderr[:500]}\n{text}\nwanted {want}\ngot {r.stdout}")
                    return 1
    print(f"map model: {runs} programs behaved like a dict")
    return 0


if __name__ == "__main__":
    sys.exit(main())
