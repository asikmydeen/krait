#!/usr/bin/env python3
"""Random trees of boxes: `std/ui/layout.kr` against a browser.

Each box gets random properties of CSS. A browser (Chrome or Chromium) and `places.kr` lay out
the same trees, with the same font, which `font.py` makes: every letter is half as wide as the
font is high. Then each edge of each box has to be at the same place in the box around it, but
for `--allowed` units of 1/64 of a pixel, and one more for each box before it. A tree that differs is made smaller as long as it
differs.

With `--pictures` some boxes are pictures, which have a size and a shape of their own. In the browser
each is a `<canvas>`. One that nobody aligns is not stretched here, so the browser is told that.

usage: python3 tests/ui/css_compare.py [--runs N] [--seed S] [--allowed N] [--pictures] [--krait FILE]
       [--browser FILE] [--save]
"""

import argparse
import base64
import copy
import html
import json
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from font import test_font

ROOT = os.path.dirname(os.path.dirname(HERE))
# On Linux Chrome makes letters as wide as fits the pixels, and without a screen it has no mouse, so `hover` is never true.
ALIKE = ["--font-render-hinting=none", "--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4"]
WHOLE = 100000000
BROWSERS = ["/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", "google-chrome", "chromium", "chromium-browser"]
SIZES = {"w": "width", "h": "height", "minw": "min-width", "minh": "min-height", "maxw": "max-width", "maxh": "max-height", "basis": "flex-basis",
         "pl": "padding-left", "pt": "padding-top", "pr": "padding-right", "pb": "padding-bottom",
         "ml": "margin-left", "mt": "margin-top", "mr": "margin-right", "mb": "margin-bottom",
         "bl": "border-left-width", "bt": "border-top-width", "br": "border-right-width", "bb": "border-bottom-width",
         "left": "left", "top": "top", "right": "right", "bottom": "bottom", "gapx": "column-gap", "gapy": "row-gap",
         "font": "font-size", "line": "line-height", "spacing": "letter-spacing"}
KINDS = {"auto": 0, "min-content": 2, "max-content": 3, "fit-content": 4}
WAYS = {"normal": 0, "flex-start": 1, "center": 2, "flex-end": 3, "stretch": 4, "baseline": 5, "space-between": 6, "space-around": 7, "space-evenly": 8}
WORDS = {"justifyitems": "justify-items", "justifyself": "justify-self", "items": "align-items", "self": "align-self", "content": "align-content", "justify": "justify-content"}
SPACES = ["normal", "nowrap", "pre-wrap"]


class Box:
    in_stack = False
    is_loose = False

    def __init__(self, props, children, text=None, picture=None):
        self.props, self.children, self.text, self.picture = props, children, text, picture

    def all(self):
        yield self
        for c in self.children:
            yield from c.all()

    def css(self):
        out = []
        for k, v in self.props.items():
            if k in SIZES:
                out.append("%s:%s" % (SIZES[k], v))
            elif k in WORDS:
                out.append("%s:%s" % (WORDS[k], v))
            elif k in ("columns", "rows", "morerows"):
                out.append("%s:%s" % ({"columns": "grid-template-columns", "rows": "grid-template-rows", "morerows": "grid-auto-rows"}[k], " ".join(v)))
            elif k in ("col", "rowat"):
                out.append("grid-%s:%s" % ("column" if k == "col" else "row", "1/-1" if v[1] < 0 else "%s/span %d" % (v[0] or "auto", v[1])))
            elif k in ("grow", "shrink"):
                out.append("flex-%s:%s" % (k, v))
            else:
                out.append({"flow": "flex-direction:%s", "absolute": "position:absolute%.0s", "clips": "overflow:hidden%.0s", "wraps": "flex-wrap:wrap%.0s",
                            "order": "order:%s", "ratio": "aspect-ratio:%s", "white": "white-space:%s"}[k] % v)
        css = ";".join(out)
        return css.replace("flex-direction:grid", "display:grid").replace("flex-direction:stack", "display:grid")

    def html(self):
        if self.props.get("flow") == "stack":
            for c in self.children:
                c.in_stack = True
        for c in self.children:
            c.is_loose = self.props.get("flow") in ("row", "column") and "items" not in self.props and not {"self", "absolute"} & set(c.props)
        if self.picture:
            return '<canvas width=%d height=%d style="%s%s%s"></canvas>' % (*self.picture, self.css(), ";grid-area:1/1" if self.in_stack and "absolute" not in self.props else "", ";align-self:flex-start" if self.is_loose else "")
        inside = html.escape(self.text) if self.text is not None else "".join(c.html() for c in self.children)
        return '<div%s style="%s">%s</div>' % (" class=t" if self.text is not None else "", self.css() + (";grid-area:1/1" if self.in_stack and "absolute" not in self.props else ""), inside)

    def lines(self, depth, out):
        line = str(depth)
        for k, v in self.props.items():
            kind, px, part = 1, 0, 0
            if k in SIZES:
                if v in KINDS:
                    kind = KINDS[v]
                elif v.endswith("%"):
                    kind = 5
                    part = round(float(v[:-1]) * WHOLE / 100)
                else:
                    px = round(float(v[:-2]) * 64)
            elif k in WORDS:
                px = WAYS[v]
            elif k in ("grow", "shrink"):
                px = round(v * 1000)
            elif k == "flow":
                px = ["row", "column", "grid", "stack"].index(v)
            elif k in ("columns", "rows", "morerows"):
                line += " %s %s" % (k, "/".join(map(track, v)))
                continue
            elif k in ("col", "rowat"):
                px, part = v
            elif k == "white":
                px = SPACES.index(v)
            elif k == "ratio":
                px, part = map(int, v.split("/"))
            elif k == "order":
                px = v
            line += " %s %d %d %d" % (k, kind, px, part)
        if self.picture:
            line += " picture 0 %d %d" % self.picture
        if self.text is not None:
            line += " text " + self.text
        out.append(line)
        for c in self.children:
            c.lines(depth + 1, out)


def size(v):
    if v in KINDS:
        return "%d,0,0" % KINDS[v]
    if v.endswith("%"):
        return "5,0,%d" % round(float(v[:-1]) * WHOLE / 100)
    return "1,%d,0" % round(float(v[:-2]) * 64)


def track(v):
    least, most = v[7:-1].split(",") if v.startswith("minmax") else (v, v)
    if most.endswith("fr"):
        return "%s;0,0,0;%d" % (size("auto" if least == most else least), round(float(most[:-2]) * 1000))
    return "%s;%s;0" % (size(least), size(most))


def some_track(r):
    pick = r.randrange(9)
    if pick < 3:
        return r.choice(["1fr", "1fr", "2fr", "1.5fr"])
    if pick == 3:
        return "minmax(0px,1fr)"
    if pick == 4:
        return "auto"
    if pick == 5:
        return r.choice(["min-content", "max-content"])
    if pick == 6:
        most = r.choice(["%dpx" % r.randrange(100), "auto", "max-content", "1fr"])
        return "minmax(%s,%s)" % (r.choice(["%dpx" % r.randrange(60), "auto"] + ["min-content"] * (most != "1fr")), most)
    return some_length(r, 100)


def some_length(r, most=120, parts=0.2):
    if r.random() < parts:
        return "%g%%" % r.choice([0, 10, 25, 33.333333, 50, 66.666667, 75, 100, 110])
    if r.random() < 0.15:
        return "%gpx" % (r.randrange(most * 8) / 8)
    return "%dpx" % r.randrange(most)


def picture(r, known, around):
    """A picture with random properties. Percentages of a height are left out: where that depends on the
    picture, browsers lay out some things twice. So is a `flex-basis` next to a size."""
    p = {}
    has = lambda chance: r.random() < chance
    if around == "grid" and has(0.25):
        p["col"] = (r.choice([0, 0, 1, 2]), r.randrange(1, 3))
    if around in ("grid", "stack") and has(0.2):
        p["justifyself"] = r.choice(["flex-start", "center", "flex-end", "stretch"])
    if has(0.2):
        p["grow"] = r.choice([0.5, 1, 1, 2])
    if has(0.3):
        p["shrink"] = r.choice([0, 0, 1, 2])
    if has(0.1):
        p["basis"] = "0px" if has(0.4) else some_length(r)
    if has(0.3):
        p["self"] = r.choice(["flex-start", "center", "flex-end", "stretch"])
    if has(0.12):
        p["absolute"] = 1
        p.pop("col", None)
        for k in ("left", "top", "right", "bottom"):
            if has(0.4):
                p[k] = some_length(r, 40)
    for k in ("w", "h"):
        if has(0.35):
            p[k] = some_length(r, 200, 0.3 if k == "w" else 0)
    for k in ("minw", "minh", "maxw", "maxh"):
        if has(0.15):
            p[k] = "100%" if k == "maxw" and has(0.5) else some_length(r, 150, 0.2 if k.endswith("w") else 0)
    if "w" in p or "h" in p:
        p.pop("basis", None)
    if has(0.1):
        p["ratio"] = r.choice(["1/1", "16/9", "1/2"])
    for k in ("ml", "mt", "mr", "mb"):
        if has(0.08):
            p[k] = "auto" if has(0.4) else "%dpx" % r.randrange(-10, 20)
    for k in ("pl", "pt", "pr", "pb"):
        if has(0.1):
            p[k] = "%dpx" % r.randrange(1, 20)
    if has(0.1):
        for k in ("bl", "bt", "br", "bb"):
            p[k] = "%dpx" % r.randrange(1, 4)
    return Box(p, [], None, r.choice([(16, 16), (60, 40), (40, 60), (300, 150), (1200, 800), (97, 331)]))


HAS_PICTURES = False


def make(r, depth, top=False, known=True, around="row"):
    """A random box. `known` says whether the width of the one around it is not up to what is in it.
    What browsers do else with percentages in margins is a matter of the order in which they look,
    and `std/ui/layout.kr` does not do the same. A box with a ratio is empty and has one size:
    around a text and around a box with that text, Chrome makes it differently high. In a row that
    is as high as what is in it, it is not stretched."""
    p = {}
    text = None
    children = []
    has = lambda chance: r.random() < chance
    if HAS_PICTURES and not top and has(0.4):
        return picture(r, known, around)
    if depth == 0 or not top and has(0.35):
        if has(0.75):
            words = ["".join(r.choice(["a", "b", "\u4f60", "e\u0301"] if has(0.1) else "abc") for _ in range(r.choice([1, 2, 3, 5, 9, 14]))) for _ in range(r.randrange(0 if has(0.1) else 1, 8))]
            text = " ".join(words)
            if has(0.2):
                p["white"] = r.choice(SPACES)
            if has(0.3):
                p["font"] = "%dpx" % r.choice([10, 20, 30])
            if has(0.3):
                p["line"] = "%dpx" % r.choice([20, 28, 40])
            if has(0.05):
                p["spacing"] = "%gpx" % r.choice([0.5, 1, 2])
    else:
        p["flow"] = r.choice(["row"] * 3 + ["column"] * 3 + ["grid"] * 3 + ["stack"])
        children = [make(r, depth - 1, known=top, around=p["flow"]) for _ in range(r.randrange(0 if has(0.1) else 1, 5))]
    if text is None:
        p.setdefault("flow", "row")
        if p["flow"] in ("row", "column") and has(0.25):
            p["wraps"] = 1
        if p["flow"] == "grid":
            if has(0.85):
                p["columns"] = [some_track(r) for _ in range(r.randrange(1, 5))]
            if has(0.35):
                p["rows"] = [some_track(r) for _ in range(r.randrange(1, 4))]
            if has(0.15):
                p["morerows"] = [some_track(r)]
        if p["flow"] in ("grid", "stack") and has(0.25):
            p["justifyitems"] = r.choice(["flex-start", "center", "flex-end", "stretch"])
        if has(0.3):
            p["items"] = r.choice(["flex-start", "center", "flex-end", "stretch"] + ["baseline"] * (p["flow"] == "row"))
        if has(0.3):
            p["justify"] = r.choice(["flex-start", "center", "flex-end", "space-between", "space-around", "space-evenly"])
        if ("wraps" in p or p["flow"] in ("grid", "stack")) and has(0.4):
            p["content"] = r.choice(["flex-start", "center", "flex-end", "stretch", "space-between", "space-around", "space-evenly"])
        for k in ("gapx", "gapy"):
            if has(0.25):
                p[k] = some_length(r, 20, 0.1 if p["flow"] != "grid" or k == "gapx" else 0)
    if around == "grid":
        if has(0.25):
            p["col"] = (0, 1) if has(0.1) else (1, -1) if has(0.2) else (r.choice([0, 0, 1, 2, 3]), r.randrange(1, 4))
        if has(0.12):
            p["rowat"] = (r.choice([0, 1, 2, 3]), r.randrange(1, 3))
    if around in ("grid", "stack") and has(0.15):
        p["justifyself"] = r.choice(["flex-start", "center", "flex-end", "stretch"])
    if not top:
        if has(0.3):
            p["grow"] = r.choice([0.25, 0.5, 1, 1, 1, 2, 3])
        if has(0.25):
            p["shrink"] = r.choice([0, 0, 0.5, 1, 2])
        if has(0.2):
            p["basis"] = "0px" if has(0.4) else some_length(r)
        if has(0.15):
            p["self"] = r.choice(["flex-start", "center", "flex-end", "stretch"] + ["baseline"] * (around == "row"))
        if has(0.07):
            p["order"] = r.randrange(-1, 3)
        if has(0.12):
            p["absolute"] = 1
            p.pop("col", None)
            p.pop("rowat", None)
            for k in ("left", "top", "right", "bottom"):
                if has(0.4):
                    p[k] = some_length(r, 40)
        for k in ("ml", "mt", "mr", "mb"):
            if has(0.08):
                p[k] = "auto" if has(0.4) else "%dpx" % r.randrange(-10, 20) if has(0.8) or not known else "10%"
        for k in ("w", "h"):
            if has(0.25):
                p[k] = r.choice(["min-content", "max-content", "fit-content"]) if k == "w" and has(0.15) else some_length(r, 200)
        for k in ("minw", "minh", "maxw", "maxh"):
            if has(0.07):
                p[k] = some_length(r, 150)
        if not text and not children and has(0.4):
            p["ratio"] = r.choice(["1/1", "16/9", "1/2"])
            for k in ("w", "h", "minw", "minh", "maxw", "maxh", "basis"):
                p.pop(k, None)
            p[r.choice("wh")] = "%dpx" % r.randrange(1, 200)
            p.pop("wraps", None)
            if around != "column" and not known:
                p["self"] = r.choice(["flex-start", "center", "flex-end"])
    # Nor does it look for the width of columns side by side, which depends on their height.
    if p.get("flow") == "column" and "wraps" in p and not top:
        p["w"] = "%dpx" % r.randrange(20, 200)
        if p.get("maxh", "").endswith("%"):
            del p["maxh"]
    if has(0.12):
        p["clips"] = 1
    for k in ("pl", "pt", "pr", "pb"):
        if has(0.12):
            p[k] = "%dpx" % r.randrange(1, 20) if has(0.85) else "5%"
    if has(0.1):
        for k in ("bl", "bt", "br", "bb"):
            p[k] = "%dpx" % r.randrange(1, 4)
    return Box(p, children, text)


def tree(seed):
    r = random.Random(seed)
    t = make(r, r.choice([1, 2, 2, 3, 4]), True)
    size = (r.choice([200, 333, 640]), r.choice([150, 480]))
    return t, size


PAGE = """<!doctype html><meta charset=utf-8><style>
@font-face{font-family:T;src:url(data:font/ttf;base64,%s)}
body{margin:0}
section{position:absolute;left:0;top:0;font:16px/24px T}
div,canvas{position:relative;display:flex;box-sizing:border-box;border:0 solid;overflow-wrap:break-word;min-width:auto;flex-shrink:1}
div.t{display:block}
canvas{display:block}
</style><body><script>
const trees=%s
document.fonts.load("16px T").then(()=>{document.body.innerHTML=trees
const all=[...document.querySelectorAll("section")].map(s=>[...s.querySelectorAll("div,canvas")].map(d=>{
const r=d.getBoundingClientRect(),p=(d.parentElement.tagName=="DIV"?d.parentElement:s).getBoundingClientRect()
return [r.x-p.x,r.y-p.y,r.width,r.height].map(v=>Math.round(v*64))}))
document.body.textContent="PLACES"+JSON.stringify(all)+"END"})</script>"""


def in_browser(trees, args, tmp, number):
    page = os.path.join(tmp, "p%d.html" % number)
    sections = []
    for t, (w, h) in trees:
        t = copy.copy(t)
        t.props = {**t.props, "w": "%dpx" % w, "h": "%dpx" % h}
        sections.append("<section>%s</section>" % t.html())
    with open(page, "w") as f:
        f.write(PAGE % (base64.b64encode(test_font()).decode(), json.dumps("".join(sections))))
    cmd = [args.browser, "--headless", *ALIKE, "--disable-gpu", "--no-sandbox", "--hide-scrollbars", "--user-data-dir=" + os.path.join(tmp, "u%d" % number), "--virtual-time-budget=100000", "--dump-dom", "file://" + page]
    # When the machine is busy, it can give up before the script ran.
    for attempt in range(5):
        out = subprocess.run(cmd, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=300).stdout.decode()
        found = re.search(r"PLACES(\[.*?)END", out, re.S)
        if found:
            break
    else:
        sys.exit("the browser gave no places: " + out[-500:])
    return json.loads(found.group(1))


def as_text(trees):
    lines = []
    for t, size in trees:
        t.lines(0, lines)
        lines.append("= %d %d" % (size[0] * 64, size[1] * 64))
    return "\n".join(lines) + "\n"


def in_krait(trees, args):
    p = subprocess.run([args.exe], input=as_text(trees), stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8")
    out = [[[int(v) for v in b.split()] for b in line.split(";") if b] for line in p.stdout.splitlines()]
    if p.returncode or len(out) != len(trees):
        t, size = trees[min(len(out), len(trees) - 1)]
        sys.exit("places.kr stopped: %s\n%s" % (p.stderr, t.html()))
    return out


def wrong(tree, a, b, allowed):
    """The first box that is somewhere else, or nothing. Each one before it in the same row or
    column can have been rounded in the other direction."""
    order = {id(c): i for t in tree.all() for i, c in enumerate(t.children)}
    before = [order.get(id(t), 0) for t in tree.all()]
    for i, (p, q) in enumerate(zip(a, b)):
        off = max(abs(p[0] - q[0]), abs(p[1] - q[1]), abs(p[0] + p[2] - q[0] - q[2]), abs(p[1] + p[3] - q[1] - q[3]))
        if off > allowed + before[i]:
            return i
    return None


def compare(trees, args, tmp, number):
    theirs, ours = in_browser(trees, args, tmp, number), in_krait(trees, args)
    return [(wrong(t, a, b, args.allowed), a, b) for (t, _), a, b in zip(trees, ours, theirs)]


def smaller(t):
    """Trees with one thing less."""
    count = sum(1 for _ in t.all())
    for i in range(count):
        for j in range(len(list(t.all())[i].children)):
            c = copy.deepcopy(t)
            del list(c.all())[i].children[j]
            yield c
        for k in list(t.all())[i].props:
            if k == "absolute" and i and any(x in list(t.all())[i].props for x in ("col", "rowat")) or k == "flow" or (k in "wh" or k == "self") and ("ratio" in list(t.all())[i].props or "wraps" in list(t.all())[i].props):
                continue
            c = copy.deepcopy(t)
            del list(c.all())[i].props[k]
            yield c
        text = list(t.all())[i].text
        if text and " " in text:
            for part in (text.split(" ", 1)[1], text.rsplit(" ", 1)[0]):
                c = copy.deepcopy(t)
                list(c.all())[i].text = part
                yield c
        for k in ("columns", "rows"):
            for j in range(len(list(t.all())[i].props.get(k, [])) if len(list(t.all())[i].props.get(k, [])) > 1 else 0):
                c = copy.deepcopy(t)
                del list(c.all())[i].props[k][j]
                yield c
        if text and " " not in text and len(text.rstrip("\u0301")) > 1:
            c = copy.deepcopy(t)
            list(c.all())[i].text = text[1:].lstrip("\u0301")
            yield c


def shrink(t, size, args, tmp):
    found = compare([(t, size)], args, tmp, 900)[0]
    while True:
        options = [(c, size) for c in smaller(t)]
        if not options:
            return t, found
        for (c, _), result in zip(options, compare(options, args, tmp, 900)):
            if result[0] is not None:
                t, found = c, result
                break
        else:
            return t, found


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--runs", type=int, default=2000)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--allowed", type=int, default=4)
    p.add_argument("--save", action="store_true", help="keep the trees that are right as trees.txt and trees.out, for tests/run.sh")
    p.add_argument("--pictures", action="store_true")
    p.add_argument("--show", type=int, default=5)
    p.add_argument("--krait", default=os.path.join(ROOT, "target", "release", "krait"))
    p.add_argument("--browser", default=next((shutil.which(b) for b in BROWSERS if shutil.which(b)), None))
    args = p.parse_args()
    global HAS_PICTURES
    HAS_PICTURES = args.pictures
    if not args.browser:
        sys.exit("no Chrome or Chromium; name one with --browser")
    with tempfile.TemporaryDirectory() as tmp:
        args.exe = os.path.join(tmp, "places")
        built = subprocess.run([args.krait, "build", os.path.join(HERE, "places.kr"), "-o", args.exe], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if built.returncode:
            sys.exit(built.stdout.decode()[:6000])
        seeds = range(args.seed, args.seed + args.runs)
        parts = [seeds[i:i + 500] for i in range(0, len(seeds), 500)]
        with ThreadPoolExecutor(6) as pool:
            results = list(pool.map(lambda x: list(zip(x[1], compare([tree(s) for s in x[1]], args, tmp, x[0]))), enumerate(parts)))
        bad = [s for part in results for s, r in part if r[0] is not None]
        if args.save:
            good = [tree(s) for s in seeds if s not in bad]
            with open(os.path.join(HERE, "trees.txt"), "w") as f:
                f.write(as_text(good))
            with open(os.path.join(HERE, "trees.out"), "w") as f:
                f.write(subprocess.run([args.exe], input=as_text(good), stdout=subprocess.PIPE, encoding="utf-8").stdout)
        for s in bad[:args.show]:
            t, size = tree(s)
            t, (i, ours, theirs) = shrink(t, size, args, tmp)
            print("FAIL seed %d, window %d x %d, box %d is at %s and should be at %s (x, y, w, h)" % (s, *size, i, [v / 64 for v in ours[i]], [v / 64 for v in theirs[i]]))
            for n, b in enumerate(t.all()):
                print("  %d <%d inside> %s %s" % (n, len(b.children), b.css(), "picture %d x %d" % b.picture if b.picture else "" if b.text is None else repr(b.text)))
        print("%d of %d trees are as in %s" % (args.runs - len(bad), args.runs, os.path.basename(args.browser)))
        # Where rules leave something open or a browser has its own ways, a few in 10,000 differ: 3 with Chrome on a Mac, and 12 and
        # 19 in two runs on Linux, where it adds up widths in another way.
        return 1 if len(bad) * 300 > args.runs else 0


if __name__ == "__main__":
    sys.exit(main())
