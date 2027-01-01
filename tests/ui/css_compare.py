#!/usr/bin/env python3
"""Random trees of boxes: `std/ui/layout.snru` against a browser.

Each box gets random properties of CSS. A browser (Chrome or Chromium) and `places.snru` lay out
the same trees, with the same font, which `font.py` makes: every letter is half as wide as the
font is high. Then each edge of each box has to be at the same place in the box around it, but
for `--allowed` units of 1/64 of a pixel, and one more for each box before it. A tree that differs is made smaller as long as it
differs.

With `--pictures` some boxes are pictures, which have a size and a shape of their own. In the browser
each is a `<canvas>`. One that nobody aligns is not stretched here, so the browser is told that.

With `--sticky` they are boxes that scroll, scrolled to random places, with some in them that are `position: sticky`.
These go through `ui { }` and `std::ui::test`, since layout alone knows nothing of scrolling.

With `--shapes` they are boxes with random shapes of `clip-path`, and random places in them: both have to say the same about whether
the pointer finds the box there. A place at the edge of the shape does not count.

usage: python3 tests/ui/css_compare.py [--runs N] [--seed S] [--allowed N] [--pictures | --sticky | --shapes] [--saanru FILE]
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
    and `std/ui/layout.snru` does not do the same. A box with a ratio is empty and has one size:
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


def in_saanru(trees, args):
    p = subprocess.run([args.exe], input=as_text(trees), stdout=subprocess.PIPE, stderr=subprocess.PIPE, encoding="utf-8")
    out = [[[int(v) for v in b.split()] for b in line.split(";") if b] for line in p.stdout.splitlines()]
    if p.returncode or len(out) != len(trees):
        t, size = trees[min(len(out), len(trees) - 1)]
        sys.exit("places.snru stopped: %s\n%s" % (p.stderr, t.html()))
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
    theirs, ours = in_browser(trees, args, tmp, number), in_saanru(trees, args)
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


class Part:
    """A box of `--sticky`: an element, its CSS, and how far it is scrolled if it can be."""

    def __init__(self, element, css, children=(), to=None):
        self.element, self.css, self.children, self.to = element, css, list(children), to

    def all(self):
        yield self
        for c in self.children:
            yield from c.all()

    def html(self):
        css = {"flex-direction": "row" if self.element == "row" else "column", **self.css}
        to = ' data-to="%d %d"' % self.to if self.to else ""
        return '<div%s style="%s">%s</div>' % (to, ";".join("%s:%s" % x for x in css.items()), "".join(c.html() for c in self.children))

    def saanru(self, names):
        said = ["%s = %s" % (k.replace("-", "_"), json.dumps(v)) for k, v in self.css.items()]
        if self.to:
            names.append(self.to)
            said.append('label = "s%d"' % (len(names) - 1))
        return "%s(%s) { %s }" % (self.element, ", ".join(said), " ".join(c.saanru(names) for c in self.children))


def sticky_box(r, depth, is_scroller=False):
    """A box in one that scrolls, or that one. Nothing gets smaller, so there is something to scroll."""
    has = lambda chance: r.random() < chance
    # A browser scrolls by whole pixels, so all that says how far has none in parts.
    px = lambda most, least=0: "%dpx" % r.randrange(least, most)
    css, to, children = {"flex-shrink": "0"}, None, []
    if is_scroller:
        css["overflow"] = "auto"
        css["width"], css["height"] = px(300, 60), px(300, 60)
        to = (r.choice([0, 0, r.randrange(400)]), r.randrange(600))
    elif depth and has(0.15):
        css["overflow"] = "hidden"
    if not is_scroller and has(0.45 if depth else 0.6):
        css["position"] = "sticky"
        for k in ("top", "bottom", "left", "right"):
            if has(0.6 if k == "top" else 0.25):
                css[k] = px(30, -20) if has(0.7) else "%gpx" % (r.randrange(120) / 4) if has(0.5) else r.choice(["0px", "10%", "50%"])
        # Of one that is in another one, Chrome forgets how far that is moved along an axis for which it has no edge.
        if depth:
            css.setdefault("top", "0px")
            css.setdefault("left", "0px")
    for k in ("padding", "margin"):
        for side in ("top", "right", "bottom", "left"):
            if has(0.15) and not (is_scroller and k == "margin"):
                css["%s-%s" % (k, side)] = px(24, -8 if k == "margin" else 0)
    if has(0.2):
        css["border"] = "%dpx solid black" % r.randrange(1, 5)
    if depth:
        for _ in range(r.randrange(1, 6)):
            children.append(sticky_box(r, depth - 1, depth > 1 and has(0.15)))
        if has(0.2):
            css["gap"] = px(20)
    if is_scroller:
        # The largest one is at the end: how far margins of what is deeper inside count is another question.
        children.append(Part("column", {"flex-shrink": "0", "width": "500px", "height": "900px"}))
    if not is_scroller and (not children or has(0.3)):
        css["width"], css["height"] = px(200, 4), px(200, 4)
    return Part(r.choice(["row", "column", "column"]), css, children, to)


STUCK = """<!doctype html><meta charset=utf-8><style>
body{margin:0} section{position:absolute;left:0;top:0;width:800px;height:600px;display:flex;flex-direction:column;align-items:flex-start}
div{display:flex;box-sizing:border-box;position:static;min-width:auto} ::-webkit-scrollbar{display:none}
</style><body>%s<script>
for(const e of document.querySelectorAll("[data-to]")){ const [x,y]=e.dataset.to.split(" "); e.scrollLeft=x; e.scrollTop=y }
const all=[...document.querySelectorAll("section")].map(s=>[...s.querySelectorAll("div")].map(d=>{ const r=d.getBoundingClientRect(); return [r.x,r.y,r.width,r.height] }))
document.body.textContent="PLACES"+JSON.stringify(all)+"END"</script>"""


def compare_sticky(args, tmp):
    """All trees in one program and one page for each 60 of them."""
    def batch(first):
        trees = [sticky_box(random.Random(args.seed * 1000003 + i), random.Random(i).choice([1, 2, 2, 3]), True) for i in range(first, min(first + 60, args.runs))]
        folder = os.path.join(tmp, "s%d" % first)
        os.mkdir(folder)
        views, steps = [], []
        for i, t in enumerate(trees):
            names = []
            views.append("fn t%d() -> Ui<i64> { ui { column(width = 800, height = 600, align_items = \"flex-start\") { %s } } }" % (i, t.saanru(names)))
            steps.append("    w.model = %d;\n    w.refresh();\n%s    println(w.places(), \"==\");\n" % (i, "".join("    to(&mut w, \"s%d\", %d, %d);\n" % (k, *n) for k, n in enumerate(names))))
        with open(os.path.join(folder, "main.snru"), "w") as f:
            f.write("mod std;\nuse std::ui::Ui;\n\n%s\n\nfn view(m: &i64) -> Ui<i64> {\n    match m {\n%s\n        _ => ui {},\n    }\n}\n\n" % ("\n".join(views), "\n".join("        %d => t%d()," % (i, i) for i in range(len(trees)))))
            f.write("fn to(w: &mut std::ui::test::Window<i64, i64>, name: str, x: i64, y: i64) {\n    for n in w.visible() { if w.frame.label[n] == name { w.frame.scroll_to(n, y * 64); w.frame.scroll_aside(n, x * 64); } }\n    w.refresh();\n}\n\n")
            f.write("fn main() {\n    let mut w = std::ui::test::open(-1, |m: &mut i64, n: i64| {}, view);\n%s}\n" % "".join(steps))
        with open(os.path.join(folder, "p.html"), "w") as f:
            f.write(STUCK % "".join("<section>%s</section>" % t.html() for t in trees))
        exe = os.path.join(folder, "main")
        built = subprocess.run([args.saanru, "build", "main.snru", "-o", exe], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        if built.returncode:
            sys.exit(built.stdout.decode()[:4000])
        said = subprocess.run([exe], stdout=subprocess.PIPE, check=True).stdout.decode().split("==\n")[:-1]
        # The first line is the box around them all.
        ours = [[[float(x) for x in line.split()[-4:]] for line in part.splitlines() if line.strip()][1:] for part in said]
        for _ in range(5):
            out = subprocess.run([args.browser, "--headless", *ALIKE, "--disable-gpu", "--no-sandbox", "--user-data-dir=" + os.path.join(folder, "u"), "--virtual-time-budget=100000", "--dump-dom", "file://" + os.path.join(folder, "p.html")], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=300).stdout.decode()
            found = re.search(r"PLACES(\[.*?)END", out, re.S)
            if found:
                break
        else:
            sys.exit("the browser gave no places: " + out[-500:])
        bad = []
        for t, a, b in zip(trees, ours, json.loads(found.group(1))):
            i = next((i for i, (x, y) in enumerate(zip(a, b)) if any(abs(p - q) > args.allowed / 64 + 0.01 for p, q in zip(x, y))), None)
            if len(a) != len(b) or i is not None:
                bad.append((t, "box %s is at %s, and should be at %s" % (i, a[i], b[i]) if i is not None else "%d boxes, and there should be %d" % (len(a), len(b))))
        return bad

    with ThreadPoolExecutor(6) as pool:
        bad = [x for part in pool.map(batch, range(0, args.runs, 60)) for x in part]
    for t, what in sorted(bad, key=lambda x: len(x[0].html()))[:args.show]:
        print("FAIL %s\n%s" % (what, t.html()))
    print("%d of %d trees with sticky boxes are as in %s" % (args.runs - len(bad), args.runs, os.path.basename(args.browser)))
    return 1 if len(bad) * 300 > args.runs else 0


def some_shape(r):
    length = lambda least=-20, most=140: r.choice(["%dpx" % r.randrange(least, most), "%d%%" % r.randrange(min(least, 0), 110), "0"])
    kind = r.randrange(6)
    if kind < 2:
        sides = [length(-10, 60) for _ in range(r.randrange(1, 5))]
        corners = lambda: " ".join(length(0, 90) for _ in range(r.randrange(1, 5)))
        return "inset(%s%s%s)" % (" ".join(sides), " round " + corners() if r.random() < 0.7 else "", "")
    at = "" if r.random() < 0.3 else " at %s %s" % (length(), length())
    if kind == 2:
        return "circle(%s%s)" % (r.choice(["", "closest-side", "farthest-side", length(0, 90)]), at)
    if kind == 3:
        return "ellipse(%s%s)" % (r.choice(["", "%s %s" % (length(0, 90), r.choice(["closest-side", "farthest-side", length(0, 90)]))]), at)
    return "polygon(%s%s)" % (r.choice(["", "evenodd, ", "nonzero, "]), ", ".join("%s %s" % (length(), length()) for _ in range(r.randrange(3, 9))))


def away_from_polygon_edges(css, w, h, places):
    """Allow one layout unit (1/64 CSS px) at an edge, using the input coordinates."""
    def length(value, whole):
        if value.endswith("%"):
            return float(value[:-1]) * whole / 100
        return float(value[:-2] if value.endswith("px") else value)

    corners = css[len("polygon("):-1].split(", ")
    if corners[0] in ("nonzero", "evenodd"):
        corners = corners[1:]
    vertices = [(length(x, w), length(y, h)) for x, y in (corner.split() for corner in corners)]
    edges = list(zip(vertices, vertices[1:] + vertices[:1]))

    def near(x, y):
        for (ax, ay), (bx, by) in edges:
            dx, dy = bx - ax, by - ay
            span = dx * dx + dy * dy
            t = min(1, max(0, ((x - ax) * dx + (y - ay) * dy) / span)) if span else 0
            if (x - ax - t * dx) ** 2 + (y - ay - t * dy) ** 2 <= (1 / 64) ** 2:
                return True
        return False

    return [at for at in places if not near(*at)]


FOUND = """<!doctype html><meta charset=utf-8><style>body{margin:0} div{position:absolute;left:30px;top:30px;background:red}</style><body><script>
const out=[]
for(const [css,w,h,places] of %s){ const d=document.createElement("div"); d.style="width:"+w+"px;height:"+h+"px;clip-path:"+css; document.body.append(d)
out.push(places.map(([x,y])=>document.elementFromPoint(30+x,30+y)==d?1:0)); d.remove() }
document.body.textContent="PLACES"+JSON.stringify(out)+"END"</script>"""


def compare_shapes(args, tmp):
    r = random.Random(args.seed)
    boxes = [(some_shape(r), r.randrange(10, 200), r.randrange(10, 200)) for _ in range(args.runs)]
    # None at a border of the box: a line of the shape often runs along it.
    boxes = [(css, w, h, [(r.randrange(w) + 0.25, r.randrange(h) + 0.25) for _ in range(40)]) for css, w, h in boxes]
    # Seed 55: the first place lies exactly on a narrow wedge that all eight surrounding probes miss.
    wedge = [(11.25, 2.25), (11.125, 2.25), (11.375, 2.25)]
    boxes.append(("polygon(nonzero, 0 133px, 0 73%, 90% 0, 0 84%)", 14, 25, wedge))
    boxes = [(css, w, h, away_from_polygon_edges(css, w, h, places) if css.startswith("polygon(") else places)
             for css, w, h, places in boxes]
    if boxes[-1][3] != wedge[1:]:
        sys.exit("the polygon edge check must keep the places just inside and outside the wedge")
    exe = os.path.join(tmp, "main")
    with open(os.path.join(tmp, "main.snru"), "w") as f:
        f.write("mod std;\nuse std::ui::Ui;\n\nfn view(m: &i64) -> Ui<i64> {\n    ui {\n%s    }\n}\n" % "".join("        column(clip_path = \"%s\", width = %d, height = %d, flex_shrink = 0.0)\n" % b[:3] for b in boxes))
        # For curves, 2 means a surrounding probe finds an edge. Polygon edges were measured above.
        f.write("""
fn main() {
    let w = std::ui::test::open(0, |m: &mut i64, x: i64| {}, view);
    let places = file_read(arg(1)).split("\\n");
    for n in 0..%d {
        let l = w.frame.looks[w.frame.look_of[n]].clone();
        let e = w.frame.edges(n);
        let s = std::ui::clip::shape(&l.clip, e[2] - e[0], e[3] - e[1]);
        let at = places[n].split(" ");
        for i in 0..at.len() / 2 {
            let (x, y) = (str_parse_float(at[i * 2]) * 64.0, str_parse_float(at[i * 2 + 1]) * 64.0);
            let is = std::ui::clip::holds(&s, x, y);
            let mut near = false;
            if s.kind != std::ui::clip::POLYGON {
                for by in [(64.0, 0.0), (-64.0, 0.0), (0.0, 64.0), (0.0, -64.0), (45.0, 45.0), (45.0, -45.0), (-45.0, 45.0), (-45.0, -45.0)] { if std::ui::clip::holds(&s, x + by.0, y + by.1) != is { near = true; } }
            }
            print(if near { "2" } else if is { "1" } else { "0" });
        }
        println("");
    }
}
""" % len(boxes))
    with open(os.path.join(tmp, "places"), "w") as f:
        f.write("\n".join(" ".join("%g %g" % at for at in b[3]) for b in boxes))
    with open(os.path.join(tmp, "p.html"), "w") as f:
        f.write(FOUND % json.dumps(boxes))
    built = subprocess.run([args.saanru, "build", "main.snru", "-o", exe], cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if built.returncode:
        sys.exit(built.stdout.decode()[:4000])
    ours = subprocess.run([exe, os.path.join(tmp, "places")], stdout=subprocess.PIPE, check=True).stdout.decode().splitlines()
    out = subprocess.run([args.browser, "--headless", *ALIKE, "--disable-gpu", "--no-sandbox", "--window-size=600,600", "--user-data-dir=" + os.path.join(tmp, "u"), "--virtual-time-budget=100000", "--dump-dom", "file://" + os.path.join(tmp, "p.html")], stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, timeout=300).stdout.decode()
    theirs = json.loads(re.search(r"PLACES(\[.*?)END", out, re.S).group(1))
    if len(ours) != len(boxes) or len(theirs) != len(boxes):
        sys.exit("missing clip-path results")
    if ours[-1] != "10" or theirs[-1] != [1, 0]:
        sys.exit("the places beside the wedge edge should be inside, then outside")
    bad, sure = 0, 0
    for (css, w, h, places), a, b in zip(boxes, ours, theirs):
        if len(a) != len(places) or len(b) != len(places):
            sys.exit("missing places for " + css)
        sure += sum(x != "2" for x in a)
        wrong = [at for at, x, y in zip(places, a, b) if x != "2" and int(x) != y]
        bad += bool(wrong)
        if wrong and bad <= args.show:
            print("FAIL %s in %d x %d: other than in the browser at %s" % (css, w, h, wrong[:4]))
    print("%d of %d shapes have what %s finds in them, at %d places" % (len(boxes) - bad, len(boxes), os.path.basename(args.browser), sure))
    return 1 if bad else 0


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--runs", type=int, default=2000)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--allowed", type=int, default=4)
    p.add_argument("--save", action="store_true", help="keep the trees that are right as trees.txt and trees.out, for tests/run.sh")
    p.add_argument("--pictures", action="store_true")
    p.add_argument("--sticky", action="store_true")
    p.add_argument("--shapes", action="store_true")
    p.add_argument("--show", type=int, default=5)
    p.add_argument("--saanru", default=os.path.join(ROOT, "target", "release", "saanru"))
    p.add_argument("--browser", default=next((shutil.which(b) for b in BROWSERS if shutil.which(b)), None))
    args = p.parse_args()
    global HAS_PICTURES
    HAS_PICTURES = args.pictures
    if not args.browser:
        sys.exit("no Chrome or Chromium; name one with --browser")
    with tempfile.TemporaryDirectory() as tmp:
        if args.shapes:
            return compare_shapes(args, tmp)
        if args.sticky:
            return compare_sticky(args, tmp)
        args.exe = os.path.join(tmp, "places")
        built = subprocess.run([args.saanru, "build", os.path.join(HERE, "places.snru"), "-o", args.exe], cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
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
