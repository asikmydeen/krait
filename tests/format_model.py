#!/usr/bin/env python3
"""Compares `f"..."`, the widths of `format` and `+` for texts with Python, whose `format` means
the same by `>8.2`: random values with random layouts, random templates with braces that say
nothing, and random programs that add texts to each other. Both backends have to print the same,
the native one under the sanitizers. Usage: format_model.py [programs] [seed]."""
import random
import re
import subprocess
import sys
import tempfile
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"
WORDS = ["", "a", "ab", "saanru", "é", "日本語", "-12", "+3", "x y", "{}", "a longer text of some words", "😀!"]
INTS = {"i64": (-(2**63), 2**63 - 1), "u8": (0, 255), "i16": (-(2**15), 2**15 - 1), "u64": (0, 2**64 - 1)}
LAYOUT = re.compile(r"(?:(?P<fill>.)(?P<at>[<^>])|(?P<side>[<^>])|(?P<zeros>0)(?=.))?(?P<width>[1-9][0-9]*)?(?:\.(?P<most>0|[1-9][0-9]*))?", re.S)


def quoted(text):
    return '"' + text.replace("\\", "\\\\").replace('"', '\\"') + '"'


def braces(text):
    return quoted(text)[1:-1].replace("{", "{{").replace("}", "}}")


def laid(text, layout, number=False):
    """What `layout` makes of the text of a value, or None if it is no layout."""
    m = LAYOUT.fullmatch(layout)
    if not m or m["zeros"] and not m["width"] or int(m["width"] or 0) > 1000 or int(m["most"] or 0) > 1000:
        return None
    text = text if number or m["most"] is None else text[: int(m["most"])]
    if m["zeros"]:
        sign = text[:1] if text[:1] in ("-", "+") else ""
        return sign + text[len(sign):].rjust(int(m["width"]) - len(sign), "0")
    side = m["at"] or m["side"] or (">" if number else "<")
    return format(text, f"{m['fill'] or ' '}{side}{m['width'] or ''}")


class Case:
    def __init__(self, seed):
        self.r = random.Random(seed)
        self.code, self.want = [], []

    def layout(self, kind):
        r = self.r
        side = r.choice(["", "", ">", "<", "^", "*>", "é^", "0<", ">>"])
        width = r.choice(["", "1", "4", "9", "17", "30"])
        if kind in ("int", "float") and not side and width and r.random() < 0.4:
            side = "0"
        most = r.choice(["", ".0", ".1", ".3", ".9", ".17"]) if kind in ("float", "text") else ""
        return side + width + most

    def value(self):
        """The source of a value, its text, and a layout for it, which may be empty."""
        r = self.r
        kind = r.choice(["int", "int", "float", "text", "text", "bool"])
        layout = self.layout(kind) if r.random() < 0.8 else ""
        if kind == "int":
            t = r.choice(list(INTS))
            low, high = INTS[t]
            n = r.choice([low, high, max(low, r.randrange(-1000, 0)), r.randrange(0, 200), min(high, 10 ** r.randrange(19))])
            return f"({n} as {t})", format(n, layout), layout
        if kind == "float":
            x = r.choice([r.uniform(-1000, 1000), r.randrange(-8, 9) / 8, 10.0 ** r.randrange(-9, 25), 0.0, -0.0])
            return f"({x!r})" if "e" not in repr(x) else f"({x:.30f})", format(float(f"{x:.30f}") if "e" in repr(x) else x, layout + ("" if "." in layout else ".6") + "f"), layout
        if kind == "bool":
            b = r.random() < 0.5
            return str(b).lower(), laid(str(b).lower(), layout), layout
        w = r.choice(WORDS)
        return r.choice([quoted(w), f"str_from({quoted(w)})"]), laid(w, layout), layout

    def text(self):
        r = self.r
        source, want = "", ""
        for _ in range(r.randrange(1, 5)):
            between = r.choice(WORDS + [" ", ": ", '"', "}"])
            value, shown, layout = self.value()
            source += braces(between) + f"{{{value}{':' * bool(layout)}{layout}}}"
            want += between + shown
        self.code.append(f'println(f"{source}");')
        self.want.append(want)

    def template(self):
        r = self.r
        parts = [r.choice(["{}", "{:>5}", "{:.2}", "{:05}", "{{", "}}", "{", "}", "{:", ":", "a", "é", " ", "{:?}", "{:é^7}", "{:1001}", "{:>05}", "{:9.4}", "{:}", "{: }"]) for _ in range(r.randrange(1, 9))]
        template, want, values, rest = "".join(parts), "", [], "".join(parts)
        while rest:
            end = rest.find("}")
            layout = rest[2:end] if rest.startswith("{:") and end > 0 else "" if rest.startswith("{}") else None
            if rest[:2] in ("{{", "}}"):
                want, rest = want + rest[0], rest[2:]
            elif layout is not None and laid("", layout) is not None:
                values.append(r.choice(WORDS))
                want, rest = want + laid(values[-1], layout), rest[end + 1:]
            else:
                want, rest = want + rest[0], rest[1:]
        # A text that only the program knows is not looked at before it runs.
        self.code.append(f"{{ let template = {quoted(template)}; println(format(template, [{', '.join(f'str_from({quoted(v)})' for v in values)}])); }}" if values else "")
        self.want += [want] if values else []

    def sums(self):
        """Adds texts to each other, which must not change copies of them."""
        r = self.r
        names = ["a", "b", "c"]
        of = {n: r.choice(WORDS) for n in names}
        self.code += ["{"] + [f"let mut {n} = str_from({quoted(of[n])});" for n in names] + ['let mut p = P { s: str_from("p"), n: 1 }; let mut v: Vec<String> = std::vec::empty(); v.push(str_from("v")); v.push(str_from("w"));']
        of |= {"p.s": "p", "v[0]": "v", "v[1]": "w"}
        for _ in range(r.randrange(3, 14)):
            to = r.choice(list(of))
            if sum(map(len, of.values())) > 4000:
                break

            def part():
                """A text, and what it is now."""
                n, w = r.choice(list(of)), r.choice(WORDS)
                return r.choice([(n, of[n]), (n, of[n]), (quoted(w), w), (f"{n}.trim()", of[n].strip(" ")), (f'f"<{{{n}:>4}}>"', f"<{of[n]:>4}>"), (f"({n} + {quoted(w)})", of[n] + w), (f"cut(&{n})", of[n][:1])])

            parts = [part() for _ in range(r.randrange(1, 4))]
            more, adds = " + ".join(s for s, _ in parts), "".join(w for _, w in parts)
            how = r.randrange(7)
            if how < 2:
                self.code.append(f"{to} = {to} + {more};")
                of[to] += adds
            elif how == 2:
                self.code.append(f"{to} += {more};")
                of[to] += adds
            elif how == 3:
                self.code.append(f'{to} = {more} + "";')
                of[to] = adds
            elif how == 4:
                self.code.append(f'{to} = f"{{{to}}}-{{{parts[0][0]}}}";')
                of[to] += "-" + parts[0][1]
            elif how == 5:
                n = r.choice(list(of))
                self.code.append(f"{to} = {n}.clone();")
                of[to] = of[n]
            else:
                k = r.randrange(4)
                self.code.append(f'for i in 0..{k} {{ {to} = {to} + f"{{i}}" + {quoted(r.choice(["", ",", "é"]))}; }}')
                of[to] += "".join(f"{i}" + self.code[-1].split('+ "')[1].split('"')[0] for i in range(k))
            if r.random() < 0.4:
                self.code.append(f'println({more} == {quoted("x")}, {to} + "|" + {more});')
                now = [self.now(s, of) for s, _ in parts]
                self.want.append(f"{str(''.join(now) == 'x').lower()} {of[to]}|{''.join(now)}")
        self.code += [f'println(f"{{{n}}}");' for n in of] + ["}"]
        self.want += list(of.values())

    def now(self, source, of):
        """What a part of a sum is after the texts have changed."""
        if source.startswith("f"):
            return f"<{of[source[4:-6]]:>4}>"
        if source.startswith("("):
            n, w = source[1:-1].split(" + ", 1)
            return of[n] + w[1:-1]
        if source.startswith("cut("):
            return of[source[5:-1]][:1]
        if source.endswith(".trim()"):
            return of[source[:-7]].strip(" ")
        return of[source] if source in of else source[1:-1]

    def program(self):
        for _ in range(12):
            self.text()
            self.template()
        for _ in range(4):
            self.sums()
        return ("mod std;\nuse std::vec::Vec;\nstruct P { s: String, n: i64 }\n"
                "fn cut(s: str) -> String { for i in 1..len(s) { if str_byte(s, i) & 192 != 128 { return s.slice(0, i); } } str_from(s) }\n"
                "fn main() {\n    " + "\n    ".join(self.code) + "\n}\n"), "".join(w + "\n" for w in self.want)


def main():
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 20
    first = int(sys.argv[2]) if len(sys.argv) > 2 else 0
    lines = 0
    with tempfile.TemporaryDirectory() as tmp:
        path, exe = Path(tmp) / "case.snru", Path(tmp) / "case"
        for seed in range(first, first + runs):
            text, want = Case(seed).program()
            path.write_text(text, encoding="utf-8")
            lines += want.count("\n")
            built = subprocess.run([str(BIN), "build", str(path), "-o", str(exe), "--cc-flags", "-fsanitize=address,undefined -g"], capture_output=True, text=True, timeout=300)
            if built.returncode != 0:
                print(f"FAIL (format model, build) seed {seed}: {(built.stdout + built.stderr)[:3000]}")
                return 1
            for how in ([str(exe)], [str(BIN), "run", str(path), "--interp"]):
                r = subprocess.run(how, capture_output=True, timeout=300)
                got = r.stdout.decode("utf-8", "replace")
                if (r.returncode, got) != (0, want):
                    a, b = got.split("\n"), want.split("\n")
                    at = next((i for i, (x, y) in enumerate(zip(a, b)) if x != y), min(len(a), len(b)) - 1)
                    print(f"FAIL (format model) seed {seed} {how[1:]}: line {at + 1}\nwanted {b[at]!r}\ngot    {a[at]!r}\n{r.stderr.decode()[:1500]}")
                    return 1
                exe.unlink(missing_ok=True)
    print(f"format model: {lines} texts in {runs} programs are what Python makes of them")
    return 0


if __name__ == "__main__":
    sys.exit(main())
