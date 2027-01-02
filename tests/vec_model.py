#!/usr/bin/env python3
"""Compares `std::vec::Vec` with a Python list.

The two backends agreeing does not show that either is right, so this predicts
the output of random programs without running Saanru: every value printed, and
the place and message of the error that ends some of them.

The methods that take a function or compare elements are for every type of element, and
`Vec<i64>` has some of its own. `--callbacks` uses little else.
"""
import argparse
import random
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"
LIMITS = {
    "i8": (-(2**7), 2**7 - 1), "i16": (-(2**15), 2**15 - 1), "i32": (-(2**31), 2**31 - 1), "i64": (-(2**63), 2**63 - 1),
    "u8": (0, 2**8 - 1), "u16": (0, 2**16 - 1), "u32": (0, 2**32 - 1),
}


def rest(n, by):
    """`n % by`, which has the sign of `n`."""
    return n % by if n >= 0 else -(-n % by)


class Case:
    def __init__(self, rng, callbacks=False):
        self.rng = rng
        self.callbacks = callbacks or rng.random() < 0.3
        self.type = rng.choice(["i64", "String", "Pair", "u8"] if callbacks else [*LIMITS, "String", "Pair"])
        self.lines = []
        self.out = []
        self.error = None
        self.model = []

    def value(self):
        """(source, printed) of a value of the element type."""
        r = self.rng
        if self.type == "String":
            text = "".join(r.choice("ab z") for _ in range(r.randrange(0, 6)))
            return f'str_from("{text}")', text
        if self.type == "Pair":
            a, b = r.choice(LIMITS["u8"]), r.randrange(-9, 9)
            return f"Pair {{ a: {a}, b: {b} }}", f"{a}:{b}"
        lo, hi = LIMITS[self.type]
        n = r.choice([lo + (self.type == "i64"), hi, 0, 1, r.randrange(max(lo, -99), min(hi, 99))])
        return str(n), str(n)

    def show(self, place):
        return f'println(format("{{}}:{{}}", [int_to_str({place}.a as i64), int_to_str({place}.b)]));' if self.type == "Pair" else f"println({place});"

    def emit(self, code, *printed):
        self.lines.append(code)
        self.out += [str(p) for p in printed]

    def fail(self, code, index):
        self.lines.append(code)
        self.error = f"index {index} out of bounds for Vec of length {len(self.model)}"

    def param(self, own):
        """How a function takes an element. `Vec<i64>` has `own` methods that take the number itself."""
        return "i64" if own and self.type == "i64" else f"&{self.type}"

    def key(self, x):
        """A number for an element, in Saanru and in Python."""
        if self.type == "String":
            return f"len({x})", len
        if self.type == "Pair":
            return f"{x}.b", lambda v: int(v.split(":")[1])
        return f"(({x} as i64) % 7)", lambda v: rest(int(v), 7)

    def order(self, val):
        """What `<` goes by."""
        return val.encode() if self.type == "String" else int(val)

    def call_back(self):
        """A method that takes a function, compares elements or moves them."""
        r, m, n = self.rng, self.model, len(self.lines)
        (code, key), limit = self.key("x"), r.randrange(-4, 6)
        test, holds = f"{code} > {limit}", lambda v: key(v) > limit
        is_ = f"|x: &{self.type}| -> bool {{ {test} }}"
        src, val = self.value()
        look = val
        if m and r.random() < 0.6:
            look = r.choice(m)
            src = f"v[{m.index(look)}]"
        lent = f"&{src}" if self.type == "Pair" else src
        bools = lambda b: str(bool(b)).lower()
        op = r.choice(["contains", "position", "find", "any_all", "each", "map", "filter", "fold", "sort_by", "sort_by_key", "sort", "insert", "insert", "retain", "dedup", "swap", "reverse", "truncate", "remove_at", "bad"])
        if op == "contains":
            self.emit(f"println(v.contains({lent}), v.index_of({lent}));", f"{bools(look in m)} {m.index(look) if look in m else -1}")
        elif op == "position":
            at = next((i for i, v in enumerate(m) if holds(v)), None)
            self.emit(f"println(v.position({is_}).unwrap_or(-1));", -1 if at is None else at)
        elif op == "find":
            found = next((v for v in m if holds(v)), "none")
            self.emit(f"match v.find({is_}) {{ std::result::Maybe::Yes(x) => {{ {self.show('x')} }} std::result::Maybe::No => {{ println(\"none\"); }} }}", found)
        elif op == "any_all":
            self.emit(f"println(v.any({is_}), v.all({is_}));", f"{bools(any(map(holds, m)))} {bools(all(map(holds, m)))}")
        elif op == "each":
            self.emit(f"v.each(|x: {self.param(True)}| {{ print({code}, \"\"); }}); println(\"\");", "".join(f"{key(v)} " for v in m))
        elif op == "map":
            self.emit(f"println(v.map(|x: {self.param(True)}| -> i64 {{ {code} }}).map(|k: i64| -> String {{ int_to_str(k * 2) }}).join(\",\"));", ",".join(str(key(v) * 2) for v in m))
        elif op == "filter":
            self.emit(f"let some{n} = v.filter(|x: {self.param(True)}| -> bool {{ {test} }}); for x in some{n} {{ {self.show('x')} }}", *filter(holds, m))
        elif op == "fold":
            total = 5
            for v in m:
                total = rest(total * 3 + key(v), 1000)
            self.emit(f"println(v.fold(5, |n: i64, x: {self.param(True)}| -> i64 {{ (n * 3 + {code}) % 1000 }}));", total)
        elif op == "sort_by":
            if self.type == "Pair":
                self.emit("v.sort_by(|a: &Pair, b: &Pair| -> bool { a.b < b.b });")
                m.sort(key=key)
            else:
                self.emit(f"v.sort_by(|a: &{self.type}, b: &{self.type}| -> bool {{ a > b }});")
                m.sort(key=self.order, reverse=True)
        elif op == "sort_by_key":
            self.emit(f"v.sort_by_key(|x: &{self.type}| -> i64 {{ {code} }});")
            m.sort(key=key)
        elif op == "sort" and self.type != "Pair":
            self.emit("v.sort();")
            m.sort(key=self.order)
        elif op == "insert":
            i = r.randrange(len(m) + 1)
            self.emit(f"v.insert({i}, {src});")
            m.insert(i, look)
        elif op == "retain":
            self.emit(f"v.retain({is_});")
            m[:] = filter(holds, m)
        elif op == "dedup":
            self.emit("v.dedup();")
            m[:] = [v for i, v in enumerate(m) if i == 0 or v != m[i - 1]]
        elif op == "swap" and m:
            i, j = r.randrange(len(m)), r.randrange(len(m))
            self.emit(f"v.swap({i}, {j});")
            m[i], m[j] = m[j], m[i]
        elif op == "reverse":
            self.emit("v.reverse();")
            m.reverse()
        elif op == "truncate" and r.random() < 0.3:
            end = r.randrange(-1, len(m) + 2)
            self.emit(f"v.truncate({end});")
            del m[max(end, 0):]
        elif op == "remove_at":
            i = r.randrange(-1, len(m) + 1)
            self.emit(f"v.remove_at({i});")
            if 0 <= i < len(m):
                m.pop(i)
        elif op == "bad" and r.random() < 0.1:
            i = r.choice([-1, len(m) + 1, 2**62])
            code = r.choice([f"v.insert({i}, {self.value()[0]});", f"v.swap({i}, 0);", f"v.swap(0, {i});" if m else f"v.swap({i}, 0);"])
            self.fail(code, i)

    def step(self):
        r, m = self.rng, self.model
        if self.callbacks and r.random() < 0.6:
            return self.call_back()
        src, val = self.value()
        op = r.choice(["push"] * 6 + ["pop", "remove", "set", "assign", "get", "read", "len", "clear", "slice", "extend", "copy", "each", "bad", "try"])
        if op == "push":
            self.emit(f"v.push({src});")
            m.append(val)
        elif op == "len":
            self.emit("println(v.len(), v.is_empty());", f"{len(m)} {'false' if m else 'true'}")
        elif op == "clear" and r.random() < 0.4:
            self.emit("v.clear();")
            m.clear()
        elif op == "each":
            i = "i" + str(len(self.lines))
            self.emit(f"for {i} in 0..v.len() {{ let x = v[{i}]; {self.show('x')} }}", *m)
        elif op == "slice" and m:
            a = r.randrange(len(m) + 1)
            b = r.randrange(a, len(m) + 1)
            self.emit(f"v = v.slice({a}, {b});")
            self.model = m[a:b]
        elif op == "extend" and len(m) < 40:
            a = r.randrange(len(m) + 1)
            self.emit(f"let more{len(self.lines)} = v.slice({a}, v.len());")
            self.emit(f"v.extend(&more{len(self.lines) - 1});")
            m += m[a:]
        elif op == "try":
            i = r.choice([-1, 0, len(m) - 1, len(m), len(m) + 7])
            here = 0 <= i < len(m)
            get, got = (f"v.try_get({i})", m[i] if here else "none") if r.random() < 0.5 else ("v.try_pop()", m.pop() if m else "none")
            self.emit(f"match {get} {{ std::result::Maybe::Yes(x) => {{ {self.show('x')} }} std::result::Maybe::No => {{ println(\"none\"); }} }}", got)
        elif op == "bad" and r.random() < 0.3:
            i = r.choice([-1, len(m), len(m) + 1, len(m) + 1000, 2**62])
            code = r.choice([f"v[{i}] = {src};", f"v.set({i}, {src});", f"let bad = v.get({i});", f"let bad = v[{i}];", f"let bad = v.remove({i});"])
            if not m and r.random() < 0.5:
                i, code = -1, "let bad = v.pop();"
            self.fail(code, i)
        elif m:
            i = r.randrange(len(m))
            if op in ("pop", "remove"):
                self.emit(f"let x{len(self.lines)} = v.{'pop()' if op == 'pop' else f'remove({i})'};")
                self.emit(self.show(f"x{len(self.lines) - 1}"), m.pop() if op == "pop" else m.pop(i))
            elif op in ("set", "assign"):
                self.emit(f"v.set({i}, {src});" if op == "set" else f"v[{i}] = {src};")
                m[i] = val
            elif op in ("get", "read"):
                name = f"x{len(self.lines)}"
                self.emit(f"let {name} = {f'v.get({i})' if op == 'get' else f'v[{i}]'};")
                self.emit(self.show(name), m[i])

    def program(self):
        src, _ = self.value()
        make = self.rng.choice([f"std::vec::empty<{self.type}>()", f"std::vec::new<{self.type}>({self.rng.randrange(0, 9)}, {src})"])
        for _ in range(self.rng.randrange(5, 60)):
            self.step()
            if self.error:
                break
        body = "\n    ".join(self.lines)
        return f"mod std;\n\nstruct Pair {{ a: u8, b: i64 }}\n\nfn main() {{\n    let mut v = {make};\n    {body}\n    println(v.len());\n}}\n"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=150)
    ap.add_argument("--seed", type=int, default=1)
    ap.add_argument("--callbacks", action="store_true")
    args = ap.parse_args()
    failed = trapped = 0
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "case.snru"
        for seed in range(args.seed, args.seed + args.runs):
            case = Case(random.Random(seed), args.callbacks)
            path.write_text(case.program())
            want = "\n".join(case.out + ([] if case.error else [str(len(case.model))])) + "\n"
            trapped += case.error is not None
            for how in ([], ["--interp"]):
                r = subprocess.run([str(BIN), "run", str(path), *how], capture_output=True, text=True, timeout=600)
                got = r.stdout if r.stdout or not want.strip() else "\n"
                ok = (r.returncode, got if want.strip() else "") == (2 if case.error else 0, want if want.strip() else "")
                if not ok or (case.error or "") not in r.stderr:
                    failed += 1
                    print(f"FAIL (vec model) seed {seed} {' '.join(how) or 'native'}: exit {r.returncode}, {r.stderr[:300]}")
                    print(f"  wanted {want[-200:]!r} {case.error}\n  got    {r.stdout[-200:]!r}\n{path.read_text()}")
                    if failed > 2:
                        return 1
    print(f"vec model: {args.runs - failed}/{args.runs} programs behaved like a list ({trapped} stopped with the predicted error)")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
