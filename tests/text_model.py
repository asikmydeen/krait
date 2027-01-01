#!/usr/bin/env python3
"""Compares the text functions of std with Python, on texts with characters of one to
four bytes: none may stop at the middle of one, and none may take time in proportion
to the square of the length. Then on bytes that need not be UTF-8, which the program
gets as arguments: there only `slice` may stop, and only inside a character.
text_model.py [RUNS] [SEED]"""
import json
import random
import subprocess
import sys
import tempfile
import time
from pathlib import Path

BIN = Path(__file__).resolve().parent.parent / "target/release/saanru"
PARTS = ["é", "日", "🐍", "a", "b", "ab", " ", "\n", "\t", "\r", ",", ",,", "/", ".", "-", '"', "\\", "x1", "0"]
# Parts of characters, some that only look like one, and letters of Latin-1.
BYTES = [b"\xa3", b"\xa9", b"\x80", b"\xbf", b"\xa0", b"\xc3", b"\xc9", b"\xe9", b"\xff", b"\xc3\xa9", b"\xc9\xa0", b"\xe2\x82", b"\xe2\x82\xac",
         b"\xf0\x9f\x90", b"\xf0\x9f\x90\x8d", b"\xc0\xaf", b"\xed\xa0\x80", b"\xf4\x90\x80\x80", b"a", b",", b" ", b"\n", b"\t", b"/", b"."]
SPACE = " \t\n\r"
SHOW = """mod std;
fn show(s: str) { for i in 0..str_len(s) { print(str_byte(s, i)); print(","); } println(); }
fn show_all(v: &std::vec::Vec<String>) { print(v.len(), ""); for i in 0..v.len() { for k in 0..str_len(v[i]) { print(str_byte(v[i], k)); print(","); } print("|"); } println(); }
"""
ON_BYTES = SHOW + """use std::task::attempt;
fn stops(s: str, from: i64, to: i64) -> str {
    if attempt(|| -> i64 { s.slice(from, to).len() }).is_ok() { "." } else { "x" }
}
fn main() {
    let mut i = 1;
    while i < arg_count() {
        let s = arg(i);
        let t = arg(i + 1);
        println("#");
        show_all(&s.split(t));
        show(s.replace(t, arg(i + 2)));
        show_all(&s.lines());
        for line in s.lines() { show(line); }
        println(s.starts_with(t), s.ends_with(t), s.contains(t), s.find(t), s.valid_up_to());
        show(s.trim_start()); show(s.trim_end()); show(s.trim());
        show(std::path::basename(s)); show(std::path::dirname(s)); show(std::path::extension(s));
        for at in 0..s.len() + 1 { print(stops(s, 0, at)); }
        println();
        for at in 0..s.len() + 1 { print(stops(s, at, s.len())); }
        println();
        i += 3;
    }
}
"""


def shown(s, code="utf-8"):
    return "".join(f"{b}," for b in s.encode(code))


def parts(items, code="utf-8"):
    return f"{len(items)} " + "".join(shown(i, code) + "|" for i in items)


def lines(s):
    return s.split("\n")[:-1] if s == "" or s.endswith("\n") else s.split("\n")


def pad(s, width, fill):
    need = width - len(s.encode())
    if need <= 0 or not fill:
        return s
    whole, rest = divmod(need, len(fill.encode()))
    return fill * whole + fill.encode()[:rest].decode(errors="ignore") + s


def base(p):
    return p.rsplit("/", 1)[-1]


def folder(p):
    at = p.rfind("/")
    return "." if at <= 0 else p[:at]


def flag(b):
    return "true" if b else "false"


def case(r):
    """A statement for each function, and what it prints."""
    text = lambda most: "".join(r.choice(PARTS) for _ in range(r.randrange(most)))
    s, t, u, n = text(9), text(3), text(3), r.randrange(-1, 14)
    at = len(s[:s.find(t)].encode()) if t in s else -1
    k = lambda x: json.dumps(x, ensure_ascii=False)
    a, b, c = k(s), k(t), k(u)
    pairs = {text(3): text(5) for _ in range(r.randrange(4))}
    rendered = json.dumps(pairs, ensure_ascii=False)
    out = [
        (f"show_all(&{a}.split({b}));", parts(s.split(t) if t else [s])),
        (f"show_all(&{a}.lines());", parts(lines(s))),
        (f"show({a}.replace({b}, {c}));", shown(s.replace(t, u) if t else s)),
        (f"println({a}.starts_with({b}), {a}.ends_with({b}), {a}.contains({b}));", " ".join(flag(x) for x in (s.startswith(t), s.endswith(t), t in s))),
        (f"println({a}.index_of({b}), {a}.find({b}));", f"{at} {at}"),
        (f"show({a}.trim_start()); show({a}.trim_end()); show({a}.trim());", "\n".join(map(shown, (s.lstrip(SPACE), s.rstrip(SPACE), s.strip(SPACE))))),
        (f"show({b}.repeat({n})); show({b}.pad_left({n}, {c}));", shown(t * n) + "\n" + shown(pad(t, n, u))),
        (f"show(std::path::basename({a})); show(std::path::dirname({a}));", shown(base(s)) + "\n" + shown(folder(s))),
        (f"show(std::path::extension({a})); show(std::path::join({b}, {c}));",
         shown(base(s).rsplit(".", 1)[1] if "." in base(s) else "") + "\n" + shown(t + ("" if t.endswith("/") else "/") + u)),
        (f"show(std::json::quote({a}));", shown(k(s))),
    ]
    code = "".join(f" show(o.get({k(x)}));" for x in pairs)
    out.append((f"{{ let o = std::json::parse({k(rendered)}); println(o.len());{code} }}", "\n".join([str(len(pairs)), *(shown(v) for v in pairs.values())])))
    return out


def inside(s):
    """The places in the middle of a character. A byte that is no part of one counts as its own."""
    at, found = 0, set()
    for c in s.decode(errors="surrogateescape"):
        size = len(c.encode(errors="surrogateescape"))
        found.update(range(at + 1, at + size))
        at += size
    return found


def case_of_bytes(r):
    """Three arguments, and what `ON_BYTES` prints for them."""
    args = [b"".join(r.choice(BYTES) for _ in range(r.randrange(most))) for most in (9, 3, 3)]
    # Python does here with characters what Saanru does with bytes.
    s, t, u = (a.decode("latin-1") for a in args)
    show = lambda x: shown(x, "latin-1")
    show_all = lambda x: parts(x, "latin-1")
    try:
        valid = len(args[0].decode().encode())
    except UnicodeDecodeError as e:
        valid = e.start
    hidden = inside(args[0])
    stops = "".join("x" if at in hidden else "." for at in range(len(s) + 1))
    return args, "\n".join([
        "#", show_all(s.split(t) if t else [s]), show(s.replace(t, u) if t else s), show_all(lines(s)), *map(show, lines(s)),
        " ".join([*(flag(x) for x in (s.startswith(t), s.endswith(t), t in s)), str(s.find(t)), str(valid)]),
        *map(show, (s.lstrip(SPACE), s.rstrip(SPACE), s.strip(SPACE), base(s), folder(s), base(s).rsplit(".", 1)[1] if "." in base(s) else "")),
        stops, stops, ""])


def run(path, how, **more):
    return subprocess.run([str(BIN), "run", str(path), *how], capture_output=True, text=True, timeout=120, **more)


def main():
    runs = int(sys.argv[1]) if len(sys.argv) > 1 else 300
    seed = int(sys.argv[2]) if len(sys.argv) > 2 else 1
    cases = [c for i in range(runs) for c in case(random.Random(seed + i))]
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "case.snru"
        size = 400
        for first in range(0, len(cases), size):
            some = cases[first:first + size]
            body = "\n".join(f"    println(\"#{i}\"); {code}" for i, (code, _) in enumerate(some))
            path.write_text(f"{SHOW}fn main() {{\n{body}\n}}\n")
            want = [f"#{i}\n{w}\n" for i, (_, w) in enumerate(some)]
            for how in ([], ["--interp"]):
                r = run(path, how)
                if (r.returncode, r.stdout) != (0, "".join(want)):
                    got = ["#" + g for g in r.stdout.split("#")[1:]]
                    bad = next((i for i, w in enumerate(want) if i >= len(got) or got[i] != w), 0)
                    print(f"FAIL (text model) {how or 'native'}: {some[bad][0]}\nwanted {want[bad]!r}\ngot {(got + [''] * len(want))[bad]!r}\n{r.stderr[:400]}")
                    return 1
        path.write_text(ON_BYTES)
        of_bytes = [case_of_bytes(random.Random(seed + i)) for i in range(4 * runs)]
        for first in range(0, len(of_bytes), size):
            some = of_bytes[first:first + size]
            for how in ([], ["--interp"]):
                r = run(path, [*how, "--", *(a for args, _ in some for a in args)])
                if (r.returncode, r.stdout) != (0, "".join(want for _, want in some)):
                    got = ["#" + g for g in r.stdout.split("#")[1:]]
                    args, want = next((c for i, c in enumerate(some) if i >= len(got) or got[i] != c[1]), some[0])
                    print(f"FAIL (text model) {how or 'native'}: {args}\nwanted {want!r}\ngot {(got + [''] * len(some))[some.index((args, want))]!r}\n{r.stderr[:400]}")
                    return 1
        # Ten times the text takes ten times as long, not a hundred times.
        path.write_text(SHOW + 'fn main() { let t = stdin_read_all(); let s = t.lines(); println(s.len(), t.split(",").len(), t.replace("e", "é").len()); }')
        for how, few in ([], 40000), (["--interp"], 8000):
            run(path, how, input="")
            times = []
            for n in few, 10 * few:
                text = "one,two,three\n" * n
                want = f"{n} {2 * n + 1} {len(text) + 3 * n}\n"
                start = time.time()
                got = run(path, how, input=text).stdout
                times.append(time.time() - start)
                if got != want:
                    print(f"FAIL (text model) {how or 'native'}, {n} lines: wanted {want!r}, got {got!r}")
                    return 1
            if times[1] > 5 and times[1] > 30 * times[0]:
                print(f"FAIL (text model) {how or 'native'}: {times[0]:.2f} s for {few} lines, {times[1]:.2f} s for ten times as many")
                return 1
    print(f"text model: {len(cases)} calls and {len(of_bytes)} texts in bytes behaved like Python")
    return 0


if __name__ == "__main__":
    sys.exit(main())
