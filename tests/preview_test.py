#!/usr/bin/env python3
"""`saanru preview` and `saanru sizes`: pictures of a program as a phone has it, what does not fit in a window, and the small window in which one chooses, which is played here.
No window comes to the front, and on Linux none needs a screen.

usage: python3 -B tests/preview_test.py SAANRU
"""
import json
import os
import re
import struct
import subprocess
import sys
import tempfile
import time
import zlib

SAANRU = os.path.abspath(sys.argv[1])
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
failed = 0

# A bar above, rows, and a bar below. Rows are too low for a note with two lines.
PROGRAM = """mod std;
use std::ui::Ui;
struct Model { notes: i64 }
fn update(m: &mut Model, n: i64) { m.notes += n; }
fn view(m: &Model) -> Ui<i64> {
    ui {
        column(height = "100%", background_color = "#ffffff") {
            row(height = "3rem", background_color = "#ff0000") { text("TITLE") }
            list(label = "Notes", row_height = 24, flex_grow = 1, height = 0) { for i in 0..m.notes { text("a note that is long enough for a line of its own in a window for a phone") } }
            row(height = "3rem", background_color = "#0000ff") { button(on_click = 1) { text("Add") } }
        }
    }
}
fn main() { println("started", arg_count()); std::ui::run("Notes", Model { notes: 3 }, update, view); }
"""


def check(name, is_right, more=""):
    global failed
    if not is_right:
        failed += 1
        print("FAIL (%s)%s" % (name, ": %s" % more if more else ""))


def pixels(path):
    """Width, height, and a function for the color at a place in 1/1000 of both."""
    data = open(path, "rb").read()
    at, rows, packed = 8, None, b""
    while at < len(data):
        n, kind = struct.unpack(">I4s", data[at:at + 8])
        if kind == b"IHDR":
            wide, high, depth, color = struct.unpack(">IIBB", data[at + 8:at + 18])
        if kind == b"IDAT":
            packed += data[at + 8:at + 8 + n]
        at += n + 12
    size = {2: 3, 6: 4}[color] * depth // 8
    raw, step, before, out = zlib.decompress(packed), wide * size, bytearray(wide * size), []
    for y in range(high):
        how, line = raw[y * (step + 1)], bytearray(raw[y * (step + 1) + 1:(y + 1) * (step + 1)])
        for x in range(step):
            a, b, c = line[x - size] if x >= size else 0, before[x], before[x - size] if x >= size else 0
            p = a + b - c
            near = min((abs(p - a), 0, a), (abs(p - b), 1, b), (abs(p - c), 2, c))[2]
            line[x] = line[x] + [0, a, b, (a + b) // 2, near][how] & 255
        out.append(line)
        before = line
    def color_at(x, y):
        line, i = out[high * y // 1000], wide * x // 1000 * size
        return tuple(line[i + k * depth // 8] for k in range(3))
    return wide, high, color_at


def near(a, b):
    return all(abs(x - y) < 40 for x, y in zip(a, b))


def run(*args, **more):
    return subprocess.run([SAANRU, *args], stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True, **more)


def pictures(program, tmp):
    for name, size, more, spots in [
        # Behind the camera and the bar below is what is next to them.
        ("upright", (393, 852), ["--camera"], [(30, 5, (255, 0, 0)), (500, 30, (0, 0, 0)), (970, 995, (0, 0, 255)), (900, 500, (255, 255, 255))]),
        ("with a keyboard", (393, 852), ["--camera", "--keyboard", "--dark"], [(30, 5, (255, 0, 0)), (995, 570, (0, 0, 255)), (5, 700, (31, 41, 55))]),
        ("on its side", (852, 393), ["--camera"], [(2, 20, (255, 0, 0)), (40, 500, (0, 0, 0)), (998, 998, (0, 0, 255))]),
        ("plain", (393, 852), [], [(990, 30, (255, 0, 0)), (500, 30, (255, 0, 0)), (970, 995, (0, 0, 255))]),
        ("large letters", (393, 852), ["--text", "200"], [(990, 105, (255, 0, 0)), (970, 895, (0, 0, 255))]),
        ("higher than a screen", (320, 2400), [], [(990, 10, (255, 0, 0)), (970, 995, (0, 0, 255))]),
    ]:
        to = os.path.join(tmp, name.replace(" ", "-") + ".png")
        made = run("preview", program, "--size", "%dx%d" % size, *more, "--picture", to)
        if made.returncode or not os.path.exists(to):
            check("picture, %s" % name, False, made.stdout[-2000:])
            continue
        wide, high, color_at = pixels(to)
        check("size of the picture, %s" % name, wide * size[1] == high * size[0] and wide % size[0] == 0, "%d x %d" % (wide, high))
        for x, y, want in spots:
            check("picture, %s, at %d, %d" % (name, x, y), near(color_at(x, y), want), "%s and not %s" % (color_at(x, y), want))
    for args, says in [
        (["--size", "400"], "`--size` takes a width and a height in pixels"),
        (["--text", "20"], "`--text` takes a number from 50 to 400"),
        (["--picture", "a b.png"], "`--picture` takes a path without"),
    ]:
        wrong = run("preview", program, *args)
        check("preview with %s" % " ".join(args), wrong.returncode == 1 and says in wrong.stdout, wrong.stdout)


def sizes(program, tmp):
    said = run("sizes", program, "--json", "--text", "100,200", "--height", "700")
    all = [json.loads(line) for line in said.stdout.splitlines() if line.startswith("{")]
    notes = [r for r in all if "a note that is long" in r["message"]]
    check("sizes says where", said.returncode == 1 and notes and all[0]["file"].endswith("main.snru") and notes[0]["line"] == 9, said.stdout[-2000:])
    first, second = ([r for r in notes if r["text_size"] == t] for t in (100, 200))
    check("sizes says for which widths", len(first) == 1 and len(second) == 1 and first[0]["from"] == 320 and second[0]["to"] > first[0]["to"] * 1.7, notes)
    wide = first[0]["to"] if first else 600
    good = run("sizes", program, "--from", str(wide + 1), "--text", "100")
    check("nothing is wrong beyond that", good.returncode == 0 and "Everything fits in windows %d to 2200 px wide" % (wide + 1) in good.stdout, good.stdout[-2000:])
    said = run("sizes", program, "--from", str(wide), "--to", str(wide), "--height", "700", "--text", "100")
    check("but there", said.returncode == 1 and "1 thing does not fit" in said.stdout and "  100 % letters: nowhere" in said.stdout, said.stdout[-2000:])
    small = run("sizes", program, "--from", "1000", "--text", "100", "--height", "700", "--touch")
    check("one button alone is no trouble for a finger", small.returncode == 0, small.stdout[-2000:])
    other = os.path.join(tmp, "other.snru")
    with open(other, "w") as f:
        f.write("fn main() { println(1); }\n")
    none = run("sizes", other)
    check("a program without a window", none.returncode == 1 and "without opening a window" in none.stdout, none.stdout[-2000:])
    wrong = run("sizes", program, "--from", "9")
    check("a width that is none", wrong.returncode == 1 and "`--from` takes a number from 100 to 20000, not `9`" in wrong.stdout, wrong.stdout)


def played(program, tmp):
    """The small window: it knows how large the other one is, turns it, and hears of a change."""
    text = open(program).read()
    look = ["wait 400", "read"]
    # It is there after some seconds, and each `read` says what a screen reader would find then.
    play = look * 40 + ["click 375 32"] + look * 12 + ["quit"]
    log = os.path.join(tmp, "log")
    with open(log, "w") as out:
        p = subprocess.Popen([SAANRU, "preview", program, "--text", "130", "--", "x"], stdin=subprocess.DEVNULL, stdout=out, stderr=subprocess.STDOUT, env=dict(os.environ, SAANRU_PREVIEW_PLAY=";".join(play)))
        until = time.monotonic() + 300
        while time.monotonic() < until and "started 2" not in open(log).read():
            time.sleep(0.1)
        time.sleep(1)
        with open(program, "w") as f:
            f.write(text.replace("TITLE", "ANOTHER"))
        code = p.wait(900)
    said = open(log).read()
    check("the preview ends with its small window", code == 0, said[-3000:])
    check("the program got its argument and started anew after a change", said.count("started 2") == 2, said[-3000:])
    with open(program, "w") as f:
        f.write(text)


def main():
    with tempfile.TemporaryDirectory() as tmp:
        program = os.path.join(tmp, "main.snru")
        with open(program, "w") as f:
            f.write(PROGRAM)
        pictures(program, tmp)
        sizes(program, tmp)
        played(program, tmp)
        # The small window itself is right at every size.
        panel = os.path.join(ROOT, "tools/preview/src/main.snru")
        said = run("sizes", panel, "--touch")
        check("the small window at every size", said.returncode == 0, said.stdout[-3000:])
        tested = run("test", panel)
        check("tests of the small window", tested.returncode == 0, tested.stdout[-3000:])
    print("%d failed" % failed if failed else "all fine")
    sys.exit(bool(failed))


if __name__ == "__main__":
    main()
