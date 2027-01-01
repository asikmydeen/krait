#!/usr/bin/env python3
"""Random elements with random classes of Tailwind: the CSS that `saanru build --target web` makes against that of Tailwind itself.

The trees are those of `tests/ui/class_compare.py`. Chrome shows each twice: with the file that Tailwind wrote, and as the page of
a program, in which every look is one class. Then the elements have to be at the same places and look the same, also in the dark, with a
pointer on them, with the focus or disabled.

usage: python3 -B tests/web/ui_classes.py SAANRU [--runs N] [--seed S] [--browser FILE] [--show N]
"""

import argparse
import os
import random
import re
import shutil
import subprocess
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from ui_page import BROWSERS, Chrome, serve
from ui import open_page
import class_compare as cc

EACH = 60
STATES = r"(?<!\\):(hover|active|focus-visible|focus-within|focus|disabled|enabled)\b"


def program(trees):
    functions = cc.program(trees).split("fn view(")[0]
    # Each has a page of its own, one over the other.
    boxes = "".join("        column(position = \"absolute\", left = 0, top = 0, width = \"100%%\", height = \"100%%\") { t%d() }\n" % i for i in range(len(trees)))
    return functions + "fn view(m: &i64) -> Ui<i64> {\n    ui {\n%s    }\n}\n\nfn update(m: &mut i64, n: i64) { m = n; }\n\nfn main() { std::ui::run(\"Classes\", 0, update, view); }\n" % boxes


def measuring():
    """What `class_compare.py` reads from its own page, for this one."""
    head = cc.PAGE.split("const canvas=")[1].split("d.fonts.load(")[0]
    body = "const every=" + cc.PAGE.split("const every=")[1].split(" document.body.textContent=")[0]
    code = "(async()=>{ const d=document, f={contentWindow:window}; const canvas=" + head + body + " return all })()"
    for a, b in [('d.querySelectorAll("section div")', 'd.querySelectorAll("#app > div *")'), ('d.querySelectorAll("section")', 'd.querySelectorAll("#app > div")'), ('s.querySelectorAll("div")', 's.querySelectorAll("*")')]:
        if a not in code:
            sys.exit("class_compare.py has changed: there is no %s in it" % a)
        code = code.replace(a, b)
    return code.replace("%%", "%")


def same(a, b, most=0.03):
    if isinstance(a, list) and isinstance(b, list):
        return len(a) == len(b) and all(same(x, y, most) for x, y in zip(a, b))
    if isinstance(a, (int, float)) and isinstance(b, (int, float)):
        return abs(a - b) <= max(most, abs(b) * 1e-4)
    return a == b


def differs(ours, theirs):
    if len(ours) != len(theirs):
        return "%d elements are there, and %d should be" % (len(ours), len(theirs))
    for i, (a, b) in enumerate(zip(ours, theirs)):
        if a["there"] != b["there"]:
            return "element %d is there: %s, and should be: %s" % (i, a["there"], b["there"])
        if not b["there"]:
            continue
        for k in b:
            x, y = a.get(k), b[k]
            if k == "animation":
                # Only its name is another one.
                x, y = x[1:] + [x[0] == "none"], y[1:] + [y[0] == "none"]
            if k == "background-image":
                # Each has its files somewhere else.
                x, y = (re.sub(r"[^\"]*/|\?v=\w+", "", v) for v in (x, y))
            colors = k.endswith("color") or k == "shadows"
            if not same(x, y, 1 if colors else 0.15 if k == "place" else 0.03):
                return "`%s` of element %d is %s, and should be %s" % (k, i, x, y)
    return None


def batch(chrome, number, classes, css, args, tmp):
    r = random.Random(args.seed * 100000 + number)
    trees = [cc.make(r, classes, r.choice([1, 2, 3]), True) for _ in range(min(EACH, args.runs - number * EACH))]
    trees = [cc.with_button(r, classes, t) if r.random() < 0.6 else t for t in trees]
    size, dark = (r.choice([360, 700, 900, 1200]), 600), r.random() < 0.4
    folder = os.path.join(tmp, "w%d" % number)
    os.makedirs(folder)
    cc.write_pictures(folder)
    for name, text in [("app.css", css), ("saanru.toml", '[package]\nname = "x"\n\n[ui]\nstyles = ["app.css"]\n'), ("main.snru", program(trees))]:
        with open(os.path.join(folder, name), "w", encoding="utf-8") as f:
            f.write(text)
    built = subprocess.run([args.saanru, "build", "main.snru", "--target", "web", "-o", "dist"], cwd=folder, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if built.returncode:
        sys.exit(built.stdout.decode()[:4000])
    path = os.path.join(folder, "dist", "app.css")
    text = open(path, encoding="utf-8").read()
    at = text.index("}", text.index(".e{"))
    with open(path, "w", encoding="utf-8") as f:
        # Without a window Chrome has no mouse.
        f.write(text[:at] + re.sub(STATES, r".is-\1", text[at:].replace("(hover:hover)", "(width>=0px)")))
    url, server = serve(os.path.join(folder, "dist"))
    p = open_page(chrome, url, size, dark=dark)
    states = [[n.now() for n in t.all() for _ in range(2 if n.kind == "button" else 1)] for t in trees]
    for all in states:
        for i, now in enumerate(all):
            # The text in a button has none of these itself.
            if "is-enabled" in now or any(s in now for s in ("is-focus", "is-disabled")):
                if i + 1 < len(all):
                    all[i + 1] = []
    p.js("(all=>[...document.querySelectorAll('#app > div')].forEach((s,i)=>[...s.querySelectorAll('*')].forEach((e,k)=>e.classList.add(...all[i][k]))))(%s)" % cc.json.dumps(states))
    # Those classes came late, and what changes with time because of that is on its way.
    p.js("document.body.offsetWidth; document.getAnimations().forEach(a=>{ if (a instanceof CSSTransition) a.finish() })")
    ours = p.js(measuring())
    p.close()
    server.shutdown()
    path = os.path.join(folder, "theirs.html")
    cc.write_page(trees, css, size, dark, path)
    p = chrome.open("file://" + path, 1300, 700)
    p.wait("document.body && document.body.textContent.startsWith('PLACES')", 60)
    theirs = cc.json.loads(p.js("document.body.textContent.slice(6, -3)"))
    p.close()
    return [(t, size, dark, differs(a, b)) for t, a, b in zip(trees, ours, theirs)]


def main():
    a = argparse.ArgumentParser(usage=__doc__.split("usage: ")[1])
    a.add_argument("saanru")
    a.add_argument("--runs", type=int, default=300)
    a.add_argument("--seed", type=int, default=1)
    a.add_argument("--show", type=int, default=6)
    a.add_argument("--browser", default=next((shutil.which(b) for b in BROWSERS if shutil.which(b)), None))
    args = a.parse_args()
    args.saanru = os.path.abspath(args.saanru)
    path = os.path.join(os.path.dirname(cc.__file__), "tailwind.css")
    css = open(path, encoding="utf-8").read()
    classes = [c for c in cc.names(path) if not re.search(cc.NOT, c)]
    chrome = Chrome(args.browser)
    try:
        with tempfile.TemporaryDirectory() as tmp:
            all = [x for n in range((args.runs + EACH - 1) // EACH) for x in batch(chrome, n, classes, css, args, tmp)]
    finally:
        chrome.close()
    bad = [x for x in all if x[3]]
    for t, size, dark, msg in sorted(bad, key=lambda x: len(x[0].html()))[:args.show]:
        print("FAIL (page %d%s) %s\n%s" % (size[0], ", dark" if dark else "", msg, t.saanru(1)))
    print("%d of %d trees look as with the CSS of Tailwind" % (len(all) - len(bad), len(all)))
    sys.exit(bool(bad))


if __name__ == "__main__":
    main()
