#!/usr/bin/env python3
"""What a window of Krait draws against what a browser draws, pixel by pixel.

Both get the same CSS and the same boxes, which are all `absolute`. For each scene it says how many pixels differ,
and with `--keep FOLDER` it leaves the two pictures there, and one with both and what differs, which
is brighter. It needs Pillow, numpy and a screen.

usage: python3 tests/ui/picture_compare.py [SCENE...] [--keep FOLDER] [--krait FILE] [--browser FILE] [--std FOLDER]
"""

import argparse
import os
import shutil
import subprocess
import sys
import tempfile

import numpy
from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from css_compare import BROWSERS, ROOT

WIDE, HIGH = 900, 640


def grid(all, size=(140, 100), gap=10):
    """One box for each of these, line by line."""
    n = (WIDE - gap) // (size[0] + gap)
    return [("left: %dpx; top: %dpx; width: %dpx; height: %dpx; %s" % (gap + i % n * (size[0] + gap), gap + i // n * (size[1] + gap), size[0], size[1], css), []) for i, css in enumerate(all)]


def grid_of(all, size=(140, 100)):
    return [(place + css, children) for (place, _), (css, children) in zip(grid([""] * len(all), size, 20), all)]


GRADIENTS = [
    "conic-gradient(red, yellow, lime, aqua, blue, magenta, red)", "conic-gradient(from 45deg at 30% 70%, red, blue)", "conic-gradient(red 0 25%, blue 0 50%, lime 0 75%, gold 0)",
    "conic-gradient(from 0.1turn, transparent, #0f172a 120deg 200deg, transparent)", "repeating-conic-gradient(#111 0 15deg, #eee 0 30deg)", "repeating-conic-gradient(from 10deg at 10px 20px, red, blue 20deg, red 40deg)",
    "repeating-linear-gradient(45deg, #334155 0 10px, #e2e8f0 10px 20px)", "repeating-linear-gradient(to right, red, blue 30px)", "repeating-linear-gradient(110deg, red -5px, 3px, blue 12%, lime 25px)",
    "repeating-radial-gradient(circle at 30% 40%, #1e293b 0 6px, #cbd5e1 6px 12px)", "repeating-radial-gradient(closest-side, red, blue 40%)", "repeating-radial-gradient(20px 10px at right, red, lime)",
    "linear-gradient(90deg, red, 20%, blue)", "linear-gradient(90deg, red, 80%, blue)", "linear-gradient(90deg, red, 30px, blue, 90%, lime)", "linear-gradient(red, blue 20%, lime, gold)", "linear-gradient(red 20px, blue 40px, 70px, lime 90px)",
    "linear-gradient(to right in oklab, red, lime)", "linear-gradient(to right in oklch, red, blue)", "linear-gradient(to right in oklch longer hue, red, blue)", "linear-gradient(to right in hsl, red, blue)",
    "linear-gradient(to right in hsl increasing hue, red, blue)", "linear-gradient(to right in oklch decreasing hue, red, 30%, lime, blue)", "conic-gradient(from 90deg, oklch(0.7 0.15 20), oklch(0.6 0.12 250))",
    # Those of Tailwind: from-red-500 via-green-500 to-blue-500.
    "linear-gradient(to right in oklab, oklch(63.7% 0.237 25.331) 0%, oklch(72.3% 0.219 149.579) 50%, oklch(62.3% 0.214 259.815) 100%)",
    "linear-gradient(45deg, rgb(255 0 0 / 0.5), transparent 60%), linear-gradient(-45deg, rgb(0 0 255 / 0.5), transparent 60%), radial-gradient(circle at top, gold, white)",
    "conic-gradient(red, blue); background-color: lime", "linear-gradient(to right, #ef444480 0 50%, transparent 0), repeating-linear-gradient(red 0 4px, white 4px 8px)", "radial-gradient(circle 30px at 40px 40px, red 50%, transparent 50%), gold",
]
def plane(css, children=()):
    return ("left: 20px; top: 10px; width: 160px; height: 160px; " + css, list(children))


def space(*planes, css="", inner=""):
    """Planes in one space, seen with some perspective."""
    return (css + "; perspective: 500px", [("left: 0px; top: 0px; width: 200px; height: 180px; transform-style: preserve-3d; " + inner, list(planes))])


CUBE = [plane("background: %s; opacity: %s; transform: %s translateZ(80px)" % (c, "1", t)) for c, t in zip(("#ef4444", "#22c55e", "#3b82f6", "#eab308", "#a855f7", "#06b6d4"), ("rotateY(0deg)", "rotateY(90deg)", "rotateY(180deg)", "rotateY(270deg)", "rotateX(90deg)", "rotateX(-90deg)"))]
SPACES = [
    space(plane("background: #ef4444; transform: rotateY(40deg)"), plane("background: #3b82f6; transform: rotateY(-40deg)")),
    space(plane("background: #ef4444cc; transform: rotateX(50deg)"), plane("background: #3b82f6cc; transform: rotateY(50deg)"), plane("background: #22c55ecc; transform: rotateX(20deg) rotateY(-30deg)")),
    space(plane("background: #0f172a"), plane("background: #f59e0b; transform: rotateY(60deg)", [("left: 20px; top: 20px; width: 60px; height: 60px; background: white; border-radius: 30px", [])])),
    space(*CUBE, inner="transform: rotateX(-25deg) rotateY(35deg) scale3d(0.7, 0.7, 0.7)"),
    space(*CUBE, plane("background: linear-gradient(red, white); border-radius: 80px; transform: rotateY(45deg) scale(1.3)"), inner="transform: rotateX(-25deg) rotateY(35deg) scale3d(0.6, 0.6, 0.6)"),
    # An own space within one, whose planes are in the same one.
    space(plane("background: #64748b; transform: rotateX(60deg)"), ("left: 0px; top: 0px; width: 200px; height: 180px; transform-style: preserve-3d; transform: rotateY(30deg)", [plane("background: #ec4899; transform: rotateX(-20deg)"), plane("background: #14b8a6; transform: rotateX(70deg)")])),
    # A plane that is flat has what is in it on it.
    space(plane("background: #64748b; transform: rotateX(60deg)"), plane("background: #fde047; transform: rotateY(-30deg)", [("left: 40px; top: 40px; width: 80px; height: 80px; background: #be123c; transform: rotateX(45deg)", [])])),
    space(plane("background: #ef4444; transform: translateZ(1px)"), plane("background: #3b82f6; left: 60px"), plane("background: #22c55e; top: 60px; transform: translateZ(0.5px)")),
    space(plane("background: #ef4444; box-shadow: 0 0 20px black; transform: rotateY(25deg)"), plane("background: #3b82f6; border-radius: 80px; transform: rotateY(-25deg) translateZ(10px)")),
    space(plane("background: #ef4444; transform: rotateY(70deg) translateZ(40px)"), plane("background: #3b82f680; transform: rotateX(70deg)"), plane("background: #22c55e; filter: blur(3px); transform: rotateY(10deg)")),
    space(plane("background: #0f172a; transform: rotateY(-35deg)"), plane("backface-visibility: hidden; background: #f472b6; transform: rotateY(150deg)"), plane("background: #a3e635; transform: rotateY(80deg)")),
    # Three that lie on each other in a ring, without going through each other.
    space(plane("background: #ef4444; height: 40px; transform: rotateY(15deg)"), plane("background: #3b82f6; width: 40px; transform: rotateX(15deg)"), plane("background: #22c55e; height: 40px; top: 60px; transform: rotateZ(45deg) rotateY(-20deg)")),
]
BLENDS = "multiply screen overlay darken lighten color-dodge color-burn hard-light soft-light difference exclusion hue saturation color luminosity plus-lighter normal".split()
BLUE = ("left: 30px; top: 20px; width: 60px; height: 100px; mix-blend-mode: multiply; background: #38bdf8", [])
SCENES = {
    "gradients": grid(["background: " + g for g in GRADIENTS]),
    "gradients-in-boxes": grid(["border: 12px solid rgb(0 0 0 / 0.2); border-left-width: 30px; border-radius: 20px; background: " + g for g in GRADIENTS]),
    "gradients-of-tailwind": grid(["@from-red-500 via-green-500 to-blue-500 " + c for c in "bg-conic bg-conic-180 bg-conic/decreasing bg-conic-[from_45deg_at_25%_25%] bg-linear-to-r bg-linear-to-r/oklch bg-linear-45/srgb bg-linear-to-r/longer bg-radial bg-radial/hsl".split()]
        + ["@" + c for c in "bg-linear-[25deg,red_5%,yellow_60%,lime_90%,teal] bg-[repeating-linear-gradient(45deg,red_0_10px,blue_10px_20px)] bg-[conic-gradient(red,blue)] bg-[linear-gradient(#0008,#0000),repeating-radial-gradient(circle,red,blue_20px)]".split()]),
    "blends": [("left: 0px; top: 0px; width: 900px; height: 640px; background: conic-gradient(from 90deg at 45% 50%, red, yellow, lime, aqua, blue, magenta, #7f1d1d, #888 80%, white, red)", [])]
        + grid(["mix-blend-mode: %s; border-radius: 24px; background: %s" % (m, p) for p in ("linear-gradient(90deg, #f97316, #1d4ed8)", "linear-gradient(#ffffff80, #14532dcc, black)") for m in BLENDS], (140, 80)),
    "blends-in-groups": [("left: 0px; top: 0px; width: 900px; height: 640px; background: linear-gradient(90deg, #fbbf24, #1e40af)", [])] + grid_of([
        ("", [BLUE]), ("isolation: isolate", [BLUE]), ("isolation: isolate; background: #16a34a80", [BLUE]), ("opacity: 0.7; background: #16a34a", [BLUE]), ("background: #16a34a", [BLUE]), ("z-index: 1", [BLUE]), ("filter: blur(2px)", [BLUE]), ("transform: rotate(10deg); background: #16a34a", [BLUE]),
        ("mix-blend-mode: screen; background: #16a34a", [BLUE]), ("overflow: hidden; border-radius: 30px", [BLUE]), ("", [("left: 20px; top: 20px; width: 80px; height: 60px; mix-blend-mode: multiply; transform: rotate(20deg); opacity: 0.8; filter: hue-rotate(90deg); background: #0ea5e9", [])]),
        ("", [("left: 0px; top: 0px; width: 100px; height: 80px", [BLUE])]), ("background: #16a34a80", [("left: 0px; top: 0px; width: 100px; height: 80px; isolation: isolate", [BLUE, ("left: 40px; top: 40px; width: 60px; height: 40px; mix-blend-mode: difference; background: white", [])])]),
        ("isolation: isolate", [("left: 0px; top: 0px; width: 60px; height: 80px; background: red", []), BLUE]), ("mix-blend-mode: luminosity; box-shadow: 0 10px 20px black; background: #f472b6", []), ("mix-blend-mode: difference; background: white; border: 10px solid #22c55e", []),
        ("background: linear-gradient(red, blue), linear-gradient(90deg, lime, white); background-blend-mode: multiply", []), ("background: linear-gradient(90deg, #0008, #fff8), conic-gradient(red, blue, red), gold; background-blend-mode: overlay, difference; border-radius: 30px; border: 8px solid #0006", []),
        ("background: linear-gradient(90deg, black, white), orange; background-blend-mode: luminosity; opacity: 0.5", []), ("mix-blend-mode: plus-lighter; background: #808080", []),
    ]),
    "spaces": grid_of(SPACES, (200, 180)),
    "gradients-turned": grid(["border-radius: 30px; transform: rotate(%ddeg) scale(0.8); background: %s" % (i * 13, g) for i, g in enumerate(GRADIENTS)]),
}


def number(tree, rules):
    """Gives each box a class of its own, and collects their CSS. After an `@` are classes of Tailwind."""
    out = []
    for css, children in tree:
        css, _, more = css.partition("@")
        rules.append(css)
        out.append((" ".join(["s%d" % (len(rules) - 1)] + more.split()), number(children, rules)))
    return out


def as_html(tree):
    return "".join('<div class="%s">%s</div>' % (name, as_html(children)) for name, children in tree)


def as_krait(tree, depth=3):
    pad = "    " * depth
    return "".join('%scolumn(class = "%s") {\n%s%s}\n' % (pad, name, as_krait(children, depth + 1), pad) for name, children in tree)


def in_browser(tree, css, to, tmp, args):
    page = os.path.join(tmp, "page.html")
    with open(page, "w") as f:
        f.write("<!doctype html><style>*{margin:0;box-sizing:border-box} body{background:white;width:%dpx;height:%dpx;overflow:hidden;position:relative} div{position:absolute}\n%s</style>%s" % (WIDE, HIGH, css, as_html(tree)))
    subprocess.run([args.browser, "--headless", "--no-sandbox", "--hide-scrollbars", "--force-color-profile=srgb", "--force-device-scale-factor=2", "--window-size=%d,%d" % (WIDE, HIGH + 200), "--user-data-dir=" + os.path.join(tmp, "user"),
                    "--screenshot=" + to, "file://" + page], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120, check=True)


def in_krait(tree, css, to, tmp, args):
    with open(os.path.join(tmp, "app.css"), "w") as f:
        f.write(css)
    with open(os.path.join(tmp, "krait.toml"), "w") as f:
        f.write('[package]\nname = "x"\n\n[ui]\nstyles = ["app.css"]\n')
    with open(os.path.join(tmp, "main.kr"), "w") as f:
        f.write("""mod std;
use std::ui::Ui;
fn view(m: &i64) -> Ui<i64> {
    ui {
        stack(height = "100%%", width = "100%%", background = "white", overflow = "hidden") {
%s        }
    }
}
fn main() { std::ui::run("Pictures", 0, |m: &mut i64, x: i64| {}, view); }
""" % as_krait(tree))
    if args.std and not os.path.exists(os.path.join(tmp, "std")):
        os.symlink(os.path.abspath(args.std), os.path.join(tmp, "std"))
    built = subprocess.run([args.krait, "build", "main.kr", "-o", "main"], cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if built.returncode:
        sys.exit(built.stdout.decode()[:4000])
    subprocess.run([os.path.join(tmp, "main")], env={**os.environ, "KRAIT_UI_PLAY": "light;wait 200;stop;settle;shot %s;quit" % to}, check=True, timeout=60)


def read(path):
    return numpy.asarray(Image.open(path).convert("RGB")).astype(int)[:HIGH * 2, :WIDE * 2]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("scenes", nargs="*")
    p.add_argument("--keep")
    p.add_argument("--std", help="a folder with another std")
    p.add_argument("--krait", default=os.path.join(ROOT, "target", "release", "krait"))
    p.add_argument("--browser", default=next((shutil.which(b) for b in BROWSERS if shutil.which(b)), None))
    args = p.parse_args()
    args.krait = os.path.abspath(args.krait)
    if not args.browser:
        sys.exit("no Chrome or Chromium; name one with --browser")
    bad = 0
    for name in args.scenes or SCENES:
        with tempfile.TemporaryDirectory() as tmp:
            rules = []
            tree = number(SCENES[name], rules)
            css = (open(os.path.join(HERE, "tailwind.css")).read() if "@" in str(SCENES[name]) else "") + "".join(".s%d { position: absolute; %s }\n" % (i, r) for i, r in enumerate(rules))
            ours, theirs = os.path.join(tmp, "krait.png"), os.path.join(tmp, "browser.png")
            in_krait(tree, css, ours, tmp, args)
            in_browser(tree, css, theirs, tmp, args)
            a, b = read(ours), read(theirs)
            d = abs(a - b).max(axis=2)
            share = [100 * float((d > n).mean()) for n in (2, 8, 32)]
            print("%-24s %.3f%% of the pixels differ by more than 2 of 255, %.3f%% by more than 8, %.3f%% by more than 32" % (name, *share))
            bad += share[1] > 2
            if args.keep:
                os.makedirs(args.keep, exist_ok=True)
                shutil.copy(ours, os.path.join(args.keep, name + "-krait.png"))
                shutil.copy(theirs, os.path.join(args.keep, name + "-browser.png"))
                both = numpy.concatenate([a, b, numpy.repeat((d * 8).clip(0, 255)[:, :, None], 3, axis=2)], axis=0)
                Image.fromarray(both.astype("uint8")).resize((WIDE, HIGH * 3)).save(os.path.join(args.keep, name + ".png"))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
