#!/usr/bin/env python3
"""Compares patterns with a model in Python: random enums, structs and tuples, random
patterns for them in `match`, `if let` and `let`, by value and by reference.

- The arm that runs, what its names stand for and which guards are asked must be what the
  model says, in both backends and under the sanitizers.
- An arm that `saanru check` calls unreachable must take none of the values.
- What it calls missing goes in as more arms, which must then be all that is missing, and
  must take the values that no other arm takes.

Usage: pattern_model.py [programs] [seed]."""
import json
import random
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"
VALUES = 16
YES = 'fn yes(k: i64) -> bool { println("ask", k); k % 2 == 0 }\n'
WORDS = ["", "a", "b", "yes", "ïé"]
INTS = {"i64": (-(2**63), 2**63 - 1), "u8": (0, 255), "i8": (-128, 127), "u64": (0, 2**64 - 1)}


class Case:
    def __init__(self, seed):
        self.r = r = random.Random(seed)
        self.structs, self.enums = {}, {"R": [("End", []), ("Next", ["i64", "R"]), ("Both", ["R", "R"])]}
        some = lambda n: [self.type() for _ in range(n)]
        for i in range(r.randrange(1, 4)):
            self.structs[f"S{i}"] = [(f, t) for f, t in zip("pqx", some(r.randrange(1, 4)))]
            twin = some(r.randrange(1, 3))
            self.enums[f"E{i}"] = [("A", []), ("B", twin), ("C", twin if r.random() < 0.6 else some(1)), ("D", some(r.randrange(1, 4)))][: r.randrange(1, 5)]

    # Types are names, or tuples of types.

    def type(self, d=2):
        r = self.r
        if d and r.random() < 0.55:
            named = list(self.structs) + list(self.enums)
            return r.choice(named) if r.random() < 0.7 else tuple(self.type(d - 1) for _ in range(r.randrange(2, 4)))
        return r.choice(["i64", "i64", "u8", "i8", "u64", "bool", "bool", "String"])

    def spell(self, t):
        return t if isinstance(t, str) else f"({', '.join(self.spell(x) for x in t)})"

    def decls(self):
        out = [f"struct {n} {{ {', '.join(f'{f}: {self.spell(t)}' for f, t in fs)} }}" for n, fs in self.structs.items()]
        for n, vs in self.enums.items():
            out.append(f"enum {n} {{ {', '.join(v + (f'({chr(44).join(self.spell(t) for t in ts)})' if ts else '') for v, ts in vs)} }}")
        return "\n".join(out) + "\n"

    # Values: numbers, texts, and lists that begin with the variant if there is one.

    def value(self, t, d=3):
        r = self.r
        if t in INTS:
            low, high = INTS[t]
            return r.choice([max(low, min(high, r.randrange(-3, 12))), max(low, min(high, r.randrange(-3, 12))), low, high, high - 1])
        if t == "bool":
            return r.random() < 0.5
        if t == "String":
            return r.choice(WORDS)
        if t in self.structs:
            return [self.value(x, d) for _, x in self.structs[t]]
        if t in self.enums:
            n, ts = r.choice([v for v in self.enums[t] if d > 0 or t not in v[1]] or self.enums[t])
            return [n] + [self.value(x, d - 1) for x in ts]
        return [self.value(x, d) for x in t]

    def show(self, t, v, code=False):
        """What `println` makes of it, or an expression for it."""
        if t == "bool":
            return str(v).lower()
        if t == "String":
            return f'str_from("{v}")' if code else v
        if t in INTS:
            return str(v)
        if t in self.structs:
            return f"{t} {{ {', '.join(f'{f}: {self.show(x, y, code)}' for (f, x), y in zip(self.structs[t], v))} }}"
        if t in self.enums:
            parts = [self.show(x, y, code) for x, y in zip(dict(self.enums[t])[v[0]], v[1:])]
            return f"{t}::{v[0]}" + (f"({', '.join(parts)})" if parts else "")
        return f"({', '.join(self.show(x, y, code) for x, y in zip(t, v))})"

    # Patterns: ("_",), ("name", n, inside), ("lit", v), ("range", low, high, dots), ("or", all),
    # ("parts", all, fields left out) and ("variant", name, all).

    def pattern(self, t, names, d=3, sure=False, ways=True):
        """One that takes every value if `sure`; `names` gets those it binds, or is None. Alternatives
        have no more of them inside, so `ways` is false there."""
        r = self.r
        if r.random() < (0.35 if d < 3 else 0.06) or d <= 0 and (t in self.structs or t in self.enums or isinstance(t, tuple)):
            if names is None or r.random() < 0.4:
                return ("_",)
            return self.named(t, names, None)
        if not sure and names is not None and r.random() < 0.12:
            return self.named(t, names, self.pattern(t, None, d - 1, ways=ways))
        if not sure and ways and r.random() < 0.15:
            first = self.pattern(t, names, d - 1, ways=False)
            return ("or", [first] + [self.other(t, first) for _ in range(r.randrange(1, 3))])
        if t in INTS and not sure:
            low, high = INTS[t]
            a = max(low, min(high, r.randrange(-3, 12)))
            b = min(high, a + r.randrange(0, 5))
            return r.choice([("lit", a), ("lit", a), ("range", a, b, "..="), ("range", a, min(high, b + 1), ".."), ("range", None, b, "..="), ("range", a, None, "..")][: 6 if b < high else 3])
        if t in ("bool", "String") and not sure:
            return ("lit", self.value(t))
        if t in self.structs:
            left = r.random() < 0.4
            return ("parts", [("_",) if left and r.random() < 0.6 else self.pattern(x, names, d - 1, sure, ways) for _, x in self.structs[t]], left)
        if t in self.enums:
            if sure and len(self.enums[t]) > 1:
                return ("_",)
            n, ts = r.choice(self.enums[t])
            return ("variant", n, [self.pattern(x, names, d - 1, sure, ways) for x in ts])
        if isinstance(t, tuple):
            return ("parts", [self.pattern(x, names, d - 1, sure, ways) for x in t], False)
        return ("_",)

    def named(self, t, names, inside):
        n = f"n{len(names)}"
        names.append((n, t))
        return ("name", n, inside)

    def other(self, t, p):
        """Another pattern with the same names of the same types."""
        r = self.r
        if p[0] == "name":
            return ("name", p[1], p[2] and self.other(t, p[2]))
        if p[0] == "parts":
            types = [x for _, x in self.structs[t]] if t in self.structs else t
            return ("parts", [self.other(x, q) for x, q in zip(types, p[1])], p[2])
        if p[0] == "variant":
            ts = dict(self.enums[t])[p[1]]
            n = r.choice([v for v, us in self.enums[t] if us == ts])
            return ("variant", n, [self.other(x, q) for x, q in zip(ts, p[2])])
        return self.pattern(t, None, 1, ways=False)

    def spelled(self, t, p):
        if p[0] == "name":
            inside = p[2] and self.spelled(t, p[2])
            return p[1] + (f" @ {f'({inside})' if p[2][0] == 'or' else inside}" if inside else "")
        if p[0] == "lit":
            return f'"{p[1]}"' if t == "String" else self.show(t, p[1])
        if p[0] == "range":
            return "".join("" if x is None else str(x) for x in (p[1], p[3], p[2]))
        if p[0] == "or":
            return " | ".join(self.spelled(t, q) for q in p[1])
        if p[0] == "variant":
            ts = dict(self.enums[t])[p[1]]
            return f"{t}::{p[1]}" + (f"({', '.join(self.spelled(x, q) for x, q in zip(ts, p[2]))})" if ts else "")
        if p[0] == "parts" and t in self.structs:
            fields = [(f, self.spelled(x, q)) for (f, x), q in zip(self.structs[t], p[1])]
            if p[2]:
                fields = [(f, q) for f, q in fields if q != "_"]
                self.r.shuffle(fields)
            return f"{t} {{ {', '.join([f'{f}: {q}' for f, q in fields] + ['..'] * p[2])} }}"
        return "_" if p[0] == "_" else f"({', '.join(self.spelled(x, q) for x, q in zip(t, p[1]))})"

    def takes(self, p, v):
        """What the names in `p` stand for, once for each way in which it takes `v`."""
        if p[0] == "name":
            return [{**of, p[1]: v} for of in (self.takes(p[2], v) if p[2] else [{}])]
        if p[0] == "lit":
            return [{}] if v == p[1] else []
        if p[0] == "range":
            return [{}] if (p[1] is None or p[1] <= v) and (p[2] is None or v <= p[2] - (p[3] == "..")) else []
        if p[0] == "or":
            each = [of for q in p[1] for of in self.takes(q, v)]
            return each if any(each) else each[:1]
        if p[0] == "_" or p[0] == "variant" and v[0] != p[1]:
            return [{}] if p[0] == "_" else []
        all = [{}]
        for q, x in zip(*((p[2], v[1:]) if p[0] == "variant" else (p[1], v))):
            all = [{**a, **b} for a in all for b in self.takes(q, x)]
        return all

    def near(self, t, p):
        """A value that `p` takes, or almost."""
        r = self.r
        if p[0] in ("_", "name", "or"):
            inside = p[2] if p[0] == "name" else r.choice(p[1]) if p[0] == "or" else None
            return self.near(t, inside) if inside else self.value(t, 1)
        if p[0] == "lit":
            v = p[1] if t in ("bool", "String") else p[1] + r.choice([0, 0, 0, 1, -1])
        elif p[0] == "range":
            v = (p[1] if p[2] is None or p[1] is not None and r.random() < 0.5 else p[2]) + r.choice([0, 0, 1, -1])
        elif p[0] == "variant":
            return [p[1]] + [self.near(x, q) for x, q in zip(dict(self.enums[t])[p[1]], p[2])]
        else:
            types = [x for _, x in self.structs[t]] if t in self.structs else t
            return [self.near(x, q) for x, q in zip(types, p[1])]
        return max(INTS[t][0], min(INTS[t][1], v)) if t in INTS else v

    def guard(self, names):
        """A condition: its text, and what it is for the names, with the numbers it asks for."""
        r = self.r
        k = r.randrange(6)
        n, t = r.choice(names or [("", "")])
        if t in INTS and r.random() < 0.7:
            return f"{n} {'<' if k < 3 else '>='} {k}", lambda of, ask: of[n] < k if k < 3 else of[n] >= k
        if t == "String" and r.random() < 0.7:
            return f"{n}.len() > 1", lambda of, ask: len(of[n].encode()) > 1
        if t == "bool" and r.random() < 0.7:
            return f"!{n}", lambda of, ask: not of[n]
        return f"yes({k})", lambda of, ask: ask.append(f"ask {k}") or k % 2 == 0


class Choice:
    """A function that takes a value apart."""

    def __init__(self, case, name):
        r = case.r
        self.case, self.name = case, name
        self.type = case.type(3) if r.random() < 0.8 else tuple(case.type() for _ in range(2))
        while self.type in INTS or self.type in ("bool", "String"):
            self.type = case.type(3)
        self.how = r.choice(["match", "match", "match", "if", "let"])
        self.lent = r.random() < 0.4
        self.arms, self.rest = [], []
        for _ in range(1 if self.how == "let" else r.randrange(1, 7)):
            names = []
            p = case.pattern(self.type, names, sure=self.how == "let")
            guard = case.guard(names) if self.how == "match" and r.random() < 0.25 else None
            self.arms.append((case.spelled(self.type, p), p, names, guard))
        self.values = [case.near(self.type, r.choice(self.arms)[1]) if r.random() < 0.7 else case.value(self.type) for _ in range(VALUES)]

    def text(self):
        """One arm to a line, as `line` below counts them."""
        says = lambda i, names, end="": f"{{ println({', '.join([f'{i}', *(n for n, _ in names)])}); {end or i} }}"
        head = f"fn {self.name}(v: {'&' * self.lent}{self.case.spell(self.type)}) -> i64 {{\n"
        if self.how == "let":
            text, _, names, _ = self.arms[0]
            return f"{head}let {text} = v;\n{says(0, names)[2:]}\n"
        if self.how == "if":
            return head + "".join(f"{'else ' if i else ''}if let {text} = v {says(i, names, f'return {i};')}\n" for i, (text, _, names, _) in enumerate(self.arms)) + "else { println(99); 99 }\n}\n"
        arms = [f"{text}{f' if {guard[0]}' if guard else ''} => {says(i, names)}\n" for i, (text, _, names, guard) in enumerate(self.arms)]
        return head + "match v {\n" + "".join(arms) + "".join(f"{w} => {says(99, [])}\n" for w in self.rest) + "}\n}\n"

    def runs(self, v):
        """The lines for the value `v`, and the arm that took it."""
        said = []
        for i, (_, p, names, guard) in enumerate(self.arms):
            # A guard is asked for each of the alternatives that have names.
            for of in self.case.takes(p, v)[: None if names else 1]:
                if guard is None or guard[1](of, said):
                    return said + [" ".join([str(i), *(self.case.show(t, of[n]) for n, t in names)])], i
        return said + ["99"], 99

    def call(self, v):
        text = self.case.show(self.type, v, True)
        if not self.lent:
            return f"    println({self.name}({text}));"
        return f"    {{ let v: {self.case.spell(self.type)} = {text}; println({self.name}(&v)); println(v); }}"

    def wants(self, v):
        said, arm = self.runs(v)
        return said + [str(arm)] + ([self.case.show(self.type, v)] if self.lent else [])


def split(text):
    """The parts of a list of patterns."""
    out, depth, start = [], 0, 0
    for i, c in enumerate(text):
        depth += (c in "({") - (c in ")}")
        if c == "," and depth == 0:
            out.append(text[start:i].strip())
            start = i + 1
    return out + [text[start:].strip()]


def program(case, choices):
    main = [c.call(v) for c in choices for v in c.values]
    return case.decls() + YES + "".join(c.text() for c in choices) + "fn main() {\n" + "\n".join(main) + "\n}\n"


def settle(case, choices, path):
    """Checks the program, and does what the errors about its arms ask for. What is wrong with them, or None."""
    for _ in range(60):
        text = program(case, choices)
        path.write_text(text)
        run = subprocess.run([str(BIN), "check", str(path), "--json"], capture_output=True, text=True, timeout=120)
        errors = [json.loads(line) for line in run.stdout.splitlines() if line.startswith("{")]
        errors = [e for e in errors if e.get("severity", "error") == "error"]
        if run.returncode == 0:
            return None
        lines, dead = text.split("\n"), {}
        for e in errors:
            line = e["line"] - 1
            top = next(i for i in range(line, -1, -1) if lines[i].startswith("fn "))
            choice = next((c for c in choices if lines[top].startswith(f"fn {c.name}(")), None)
            if choice is None:
                return f"{e}"
            if e["code"] == "E_NOT_EXHAUSTIVE" and "missing: " in e["message"]:
                all = split(e["message"].split("missing: ", 1)[1].split("; ")[0])
                # Of an enum whose arms do not look inside, only the names of the variants.
                parts = dict(case.enums.get(choice.type, []))
                whole = lambda w: f"{choice.type}::{w}" + (f"({', '.join('_' * len(parts[w]))})" if parts[w] else "") if w in parts else w
                choice.rest += [whole(w) for w in all if not w.startswith("and ") and "more" not in w.split()]
                if choice.how != "match":
                    return f"{e}"
            elif "too many combinations" in e["message"]:
                del choice.arms[-1]
                break
            elif e["code"] == "E_DUPLICATE" and choice.how == "match":
                dead[choice, line - top - 2] = e["message"]
            elif e["code"] == "E_DUPLICATE" and choice.how == "if":
                dead[choice, line - top - 1] = e["message"]
            else:
                return f"{e}"
        for (choice, i), message in sorted(dead.items(), key=lambda d: -d[0][1]):
            if i >= len(choice.arms):
                return f"an arm for what is missing: {message}"
            if choice.arms[i][1][0] == "or":
                # Only one of its alternatives may be too much.
                if len(choice.arms) == 1:
                    choice.arms[i] = ("_", ("_",), [], None)
                    break
            elif len(choice.arms) == 1:
                return message
            else:
                taken = [v for v in choice.values if choice.runs(v)[1] == i]
                if taken:
                    return f"{message}: but it takes {case.show(choice.type, taken[0])}"
            del choice.arms[i]
    return "no end of missing arms"


def main():
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 20
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    arms = 0
    with tempfile.TemporaryDirectory() as tmp:
        path, exe = Path(tmp) / "case.snru", Path(tmp) / "case"
        for seed in range(first, first + runs):
            case = Case(seed)
            choices = [Choice(case, f"f{i}") for i in range(5)]
            wrong = settle(case, choices, path)
            if wrong:
                print(f"FAIL (pattern model, check) seed {seed}: {wrong}\n{path.read_text()}")
                return 1
            want = "".join(line + "\n" for c in choices for v in c.values for line in c.wants(v))
            arms += sum(len(c.arms) for c in choices)
            flags = "-fsanitize=address,undefined -g"
            built = subprocess.run([str(BIN), "build", str(path), "-o", str(exe), "--cc-flags", flags], capture_output=True, text=True, timeout=300)
            if built.returncode != 0:
                print(f"FAIL (pattern model, build) seed {seed}: {(built.stdout + built.stderr)[:3000]}\n{path.read_text()}")
                return 1
            for how in ([str(exe)], [str(BIN), "run", str(path), "--interp"]):
                r = subprocess.run(how, capture_output=True, text=True, timeout=300)
                if (r.returncode, r.stdout) != (0, want):
                    got = r.stdout.splitlines()
                    at = next((i for i, (a, b) in enumerate(zip(got, want.splitlines())) if a != b), len(got))
                    print(f"FAIL (pattern model) seed {seed} {how[1:]}: {r.stderr[:1500]}\n{path.read_text()}\nline {at + 1}: wanted {want.splitlines()[at:at + 2]}, got {got[at:at + 2]}")
                    return 1
                exe.unlink(missing_ok=True)
    print(f"pattern model: {arms} arms in {runs} programs took what they should")
    return 0


if __name__ == "__main__":
    sys.exit(main())
