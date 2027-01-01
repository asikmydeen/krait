#!/usr/bin/env python3
"""What a window of Saanru draws against what a browser draws, pixel by pixel.

Both get the same CSS and the same boxes, which are all `absolute`. For each scene it says how many pixels differ,
and with `--keep FOLDER` it leaves the two pictures there, and one with both and what differs, which
is brighter. It needs Pillow, numpy and a screen. `canvas` is what programs draw by themselves, against plain JavaScript that
draws the same, and with WASI_SDK_PATH `canvas-page` is the page of that program. `fonts` and `canvas-text` are texts in fonts that
the program has with it, which a script makes.

usage: python3 tests/ui/picture_compare.py [SCENE...] [--keep FOLDER] [--saanru FILE] [--browser FILE] [--std FOLDER]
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
# Pictures and gradients in a background, with a size, a place and a repetition.
BEHIND = [
    "url(photo.png)", "url(photo.png) no-repeat", "url(photo.png) center/cover", "url(photo.png) center/contain no-repeat", "url(photo.png) 0 0/contain", "url(photo.png) right bottom/50% auto no-repeat",
    "url(photo.png) 25% 75%/60px", "url(photo.png) right 10px bottom 20%/auto 40px no-repeat", "url(photo.png) -20px -10px/100% 100%", "url(photo.png) 0 0/40px 30px repeat-x", "url(photo.png) center/40px 30px repeat-y",
    "url(photo.png) 0 0/33px 21px space", "url(photo.png) 0 0/33px 21px round", "url(photo.png) 0 0/33px auto round space", "url(photo.png) 50% 50%/90px 80px space", "url(dots.png)", "url(dots.png) 3px 5px", "url(dots.png) 0 0/7.5px",
    "url(dots.png) center/33.333% auto", "url(flag.png) center no-repeat, url(dots.png) 0 0/24px, gold", "url(flag.png) center/80% no-repeat, linear-gradient(red, blue)", "url(photo.png) top 5px center/20px 20px no-repeat #fde68a",
    "radial-gradient(circle, #334155 1px, transparent 1px) 0 0/16px 16px", "linear-gradient(red, blue) 10px 10px/50px 40px no-repeat", "linear-gradient(90deg, #0003 1px, transparent 0) 0 0/20px 20px, linear-gradient(#0003 1px, transparent 0) 0 0/20px 20px",
    "conic-gradient(#ddd 25%, white 0 50%, #ddd 0 75%, white 0) 0 0/24px 24px", "linear-gradient(45deg, #f472b6, #60a5fa) center/30% 30% space", "repeating-linear-gradient(45deg, red 0 5px, blue 5px 10px) 50% 0/60px 100% no-repeat",
    "url(photo.png) 0 0/auto 30px, lime; background-blend-mode: multiply", "url(photo.png); background-size: 25px, cover", "url(tall.jpg) center/contain no-repeat",
]


# Shapes that leave only a part of an element, with what is in it, behind it and done with it.
SHAPES = ["inset(10px)", "inset(10% 20px 0 5px)", "inset(5px round 20px)", "inset(0 10% round 50% 10px / 20px)", "inset(4px round 90px 10px 90px 10px)", "circle()", "circle(40%)", "circle(30px at 25% 20px)", "circle(farthest-side at 20px 20px)",
          "ellipse()", "ellipse(50% 30%)", "ellipse(20px closest-side at 60% 50%)", "polygon(50% 0, 100% 100%, 0 100%)", "polygon(evenodd, 50% 0, 80% 100%, 0 40%, 100% 40%, 20% 100%)", "polygon(50% 0, 80% 100%, 0 40%, 100% 40%, 20% 100%)",
          "polygon(0 0, 100% 0, 100% 30%, 40% 30%, 40% 70%, 100% 70%, 100% 100%, 0 100%)", "polygon(-20px 10px, 160px 40px, 70px 110px)", "inset(60% 0)"]
CUT = [("clip-path: %s; background: linear-gradient(45deg, #f97316, #1d4ed8); border: 6px solid #14532d; box-shadow: 0 0 12px black" % s, [("left: 60px; top: 30px; width: 90px; height: 50px; background: #fde047; border-radius: 10px", [])]) for s in SHAPES] + [
    ("clip-path: circle(45px); transform: rotate(30deg) scale(1.2, 0.8); background: #be123c", [BOX]) for BOX in [("left: 0px; top: 40px; width: 140px; height: 20px; background: white", [])]] + [
    ("clip-path: inset(10px round 15px); filter: blur(4px); background: #0f766e", []), ("clip-path: polygon(50% 0, 100% 100%, 0 100%); filter: drop-shadow(0 0 8px red) hue-rotate(60deg); background: #0f766e", []), ("clip-path: circle(48px); opacity: 0.5; background: #7c3aed", []),
    ("clip-path: ellipse(60px 30px); mix-blend-mode: multiply; background: #facc15", []), ("clip-path: polygon(0 0, 100% 50%, 0 100%); backdrop-filter: blur(5px) invert(1)", []), ("clip-path: circle(40px at 50% 50%); backdrop-filter: grayscale(1); background: #ffffff40", []),
    ("", [("left: 10px; top: 10px; width: 100px; height: 80px; background: #334155; clip-path: circle(38px)", [("left: 30px; top: 10px; width: 60px; height: 60px; background: #f472b6; clip-path: polygon(0 0, 100% 0, 50% 100%)", [])])]),
]


def make_pictures(folder):
    y, x = numpy.mgrid[0:80, 0:120]
    photo = numpy.stack([x * 2, y * 3, 255 - x - y, numpy.full_like(x, 255)], axis=2)
    photo[20:50, 30:70] = (255, 255, 255, 255)
    photo[25:45, 35:50] = (220, 38, 38, 255)
    Image.fromarray(photo.astype("uint8"), "RGBA").save(os.path.join(folder, "photo.png"))
    y, x = numpy.mgrid[0:16, 0:16]
    dots = numpy.stack([numpy.full_like(x, 30), numpy.full_like(x, 64), numpy.full_like(x, 175), numpy.clip(255 * (6 - numpy.hypot(x - 7.5, y - 7.5)), 0, 255)], axis=2)
    Image.fromarray(dots.astype("uint8"), "RGBA").save(os.path.join(folder, "dots.png"))
    flag = numpy.zeros((40, 60, 4), "uint8")
    flag[4:36, 4:56] = (22, 163, 74, 160)
    flag[14:26, 4:56] = (255, 255, 255, 255)
    Image.fromarray(flag, "RGBA").save(os.path.join(folder, "flag.png"))
    # Taken with a camera that was held upright.
    turned = Image.fromarray(photo.astype("uint8"), "RGBA").convert("RGB")
    exif = turned.getexif()
    exif[0x112] = 6
    turned.save(os.path.join(folder, "tall.jpg"), quality=95, exif=exif)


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
    "backgrounds": grid(["background: " + b for b in BEHIND]),
    "backgrounds-in-boxes": grid(["border: 7px solid rgb(0 0 0 / 0.3); border-left-width: 20px; border-radius: 24px; background: " + b for b in BEHIND]),
    "shapes": [("left: 0px; top: 0px; width: 900px; height: 640px; background: repeating-linear-gradient(90deg, #bae6fd 0 20px, #f0abfc 20px 40px)", [])] + grid_of(CUT, (125, 84)),
    "gradients-turned": grid(["border-radius: 30px; transform: rotate(%ddeg) scale(0.8); background: %s" % (i * 13, g) for i, g in enumerate(GRADIENTS)]),
}


# What a program draws in a `canvas` of 200 x 150, and the same in JavaScript on the context `g`.
CANVASES = [
    ("""c.rect(10, 10, 60, 40, "red"); c.rect(80.25, 10.5, 50.5, 40.25, "#3b82f6"); c.rect(140, 10, 40, 40, "rgb(0 128 0 / 0.5)"); c.rect(150, 40, 40, -20, "#0f172a80");
        for i in 0..40 { c.rect(10.0 + i as f64 * 4.5, 140.0 - i as f64 * 1.7, 3, i as f64 * 1.7, "#8b5cf6"); }""",
     """g.fillStyle="red"; g.fillRect(10,10,60,40); g.fillStyle="#3b82f6"; g.fillRect(80.25,10.5,50.5,40.25); g.fillStyle="rgb(0 128 0 / 0.5)"; g.fillRect(140,10,40,40); g.fillStyle="#0f172a80"; g.fillRect(150,40,40,-20);
        g.fillStyle="#8b5cf6"; for (let i=0;i<40;i++) g.fillRect(10+i*4.5,140-i*1.7,3,i*1.7)"""),
    ("""c.round(10, 10, 80, 50, 12, "#f97316"); c.round(100.5, 10.5, 80, 50, 100, "#0ea5e9"); c.circle(50, 105, 35, "#22c55e"); c.circle(120, 105, 20.5, "#ef444480"); c.circle(140, 105, 20.5, "#3b82f680"); c.circle(180, 105, 2.5, "black");""",
     """const r=(x,y,w,h,q,c)=>{g.fillStyle=c;g.beginPath();g.roundRect(x,y,w,h,q);g.fill()}, o=(x,y,q,c)=>{g.fillStyle=c;g.beginPath();g.arc(x,y,q,0,7);g.fill()}
        r(10,10,80,50,12,"#f97316"); r(100.5,10.5,80,50,100,"#0ea5e9"); o(50,105,35,"#22c55e"); o(120,105,20.5,"#ef444480"); o(140,105,20.5,"#3b82f680"); o(180,105,2.5,"black")"""),
    ("""c.line(10, 10, 190, 10, 1, "black"); c.line(10, 20.5, 190, 20.5, 1, "black"); c.line(10, 30, 190, 60, 0.5, "red"); c.line(20, 60, 100, 130, 12, "#f59e0b"); c.round_ends(true); c.line(110, 70, 180, 130, 12, "#14b8a6"); c.line(30, 130, 30, 130, 14, "blue"); c.line(150, 60, 190, 60, 3, "#7c3aed");""",
     """const l=(a,b,x,y,w,c)=>{g.strokeStyle=c;g.lineWidth=w;g.beginPath();g.moveTo(a,b);g.lineTo(x,y);g.stroke()}
        l(10,10,190,10,1,"black"); l(10,20.5,190,20.5,1,"black"); l(10,30,190,60,0.5,"red"); l(20,60,100,130,12,"#f59e0b"); g.lineCap=g.lineJoin="round"; l(110,70,180,130,12,"#14b8a6"); l(30,130,30,130,14,"blue"); l(150,60,190,60,3,"#7c3aed")"""),
    ("""c.move_to(20, 20); c.line_to(90, 30); c.curve_to(120, 40, 60, 90, 30, 70); c.close(); c.fill("#fca5a5"); c.stroke(3, "#7f1d1d");
        c.move_to(110, 20); c.line_to(140, 80); c.line_to(170, 20); c.line_to(185, 80); c.stroke(6, "#1d4ed8"); c.round_ends(true); c.move_to(20, 100); for i in 1..30 { c.line_to(20.0 + i as f64 * 5.6, 115.0 + (i * 37 % 40) as f64 - 20.0); } c.stroke(2, "#0f766e");
        c.move_to(100, 90); c.line_to(130, 90); c.line_to(130, 120); c.line_to(100, 120); c.close(); c.move_to(110, 100); c.line_to(110, 112); c.line_to(122, 112); c.line_to(122, 100); c.close(); c.fill("#00000080");""",
     """g.beginPath(); g.moveTo(20,20); g.lineTo(90,30); g.bezierCurveTo(120,40,60,90,30,70); g.closePath(); g.fillStyle="#fca5a5"; g.fill(); g.lineWidth=3; g.strokeStyle="#7f1d1d"; g.stroke()
        g.beginPath(); g.moveTo(110,20); g.lineTo(140,80); g.lineTo(170,20); g.lineTo(185,80); g.lineWidth=6; g.strokeStyle="#1d4ed8"; g.stroke(); g.lineCap=g.lineJoin="round"; g.beginPath(); g.moveTo(20,100); for (let i=1;i<30;i++) g.lineTo(20+i*5.6,115+i*37%40-20); g.lineWidth=2; g.strokeStyle="#0f766e"; g.stroke()
        g.beginPath(); g.moveTo(100,90); g.lineTo(130,90); g.lineTo(130,120); g.lineTo(100,120); g.closePath(); g.moveTo(110,100); g.lineTo(110,112); g.lineTo(122,112); g.lineTo(122,100); g.closePath(); g.fillStyle="#00000080"; g.fill()"""),
    ("""let a = c.linear(10, 0, 190, 0, "red", "blue"); c.stop(&a, 0.25, "yellow"); c.stop(&a, 0.75, "lime"); c.rect(10, 10, 180, 30, a); let b = c.linear(10, 50, 70, 110, "#0f172a", "#38bdf8"); c.round(10, 50, 60, 60, 14, b);
        let r = c.radial(110, 80, 30, "white", "#be123c"); c.circle(110, 80, 30, r); let s = c.radial(165, 80, 20, "gold", "#1e3a8a"); c.stop(&s, 0.5, "#dc2626"); c.move_to(140, 50); c.line_to(190, 60); c.line_to(170, 110); c.close(); c.fill(s); c.line(10, 130, 190, 140, 8, a);""",
     """const a=g.createLinearGradient(10,0,190,0); a.addColorStop(0,"red"); a.addColorStop(.25,"yellow"); a.addColorStop(.75,"lime"); a.addColorStop(1,"blue"); g.fillStyle=a; g.fillRect(10,10,180,30); const b=g.createLinearGradient(10,50,70,110); b.addColorStop(0,"#0f172a"); b.addColorStop(1,"#38bdf8"); g.fillStyle=b; g.beginPath(); g.roundRect(10,50,60,60,14); g.fill()
        const r=g.createRadialGradient(110,80,0,110,80,30); r.addColorStop(0,"white"); r.addColorStop(1,"#be123c"); g.fillStyle=r; g.beginPath(); g.arc(110,80,30,0,7); g.fill(); const s=g.createRadialGradient(165,80,0,165,80,20); s.addColorStop(0,"gold"); s.addColorStop(.5,"#dc2626"); s.addColorStop(1,"#1e3a8a"); g.fillStyle=s; g.beginPath(); g.moveTo(140,50); g.lineTo(190,60); g.lineTo(170,110); g.closePath(); g.fill(); g.strokeStyle=a; g.lineWidth=8; g.beginPath(); g.moveTo(10,130); g.lineTo(190,140); g.stroke()"""),
    ("""let a = c.linear(-30, 0, 30, 0, "#f43f5e", "#fbbf24"); c.save(); c.translate(50, 50); c.rotate(30); c.rect(-30, -20, 60, 40, a); c.round(-20, -10, 40, 20, 6, "white"); c.restore(); c.save(); c.translate(140, 50); c.scale(2, 0.75); c.circle(0, 0, 20, "#0284c7"); c.round(-10, -20, 20, 40, 8, "#fde68a"); c.rotate(45); c.rect(-5, -5, 10, 10, "black"); c.line(-20, 0, 20, 0, 2, "red"); c.restore();
        c.save(); c.translate(50, 120); c.rotate(-15); c.scale(-1, 1); c.move_to(-30, 0); c.curve_to(-10, -40, 10, 40, 30, 0); c.stroke(4, a); c.line(-30, 10, 30, 10, 3, "#334155"); c.restore(); c.save(); c.translate(140, 120); c.rotate(20); c.scale(1.5, 0.5); c.move_to(-20, -20); c.line_to(20, -20); c.line_to(0, 30); c.close(); c.fill("#a3e635"); c.stroke(4, "#365314"); c.restore();""",
     """const a=g.createLinearGradient(-30,0,30,0); a.addColorStop(0,"#f43f5e"); a.addColorStop(1,"#fbbf24"); const D=Math.PI/180, r=(x,y,w,h,q,c)=>{g.fillStyle=c;g.beginPath();g.roundRect(x,y,w,h,q);g.fill()}
        g.save(); g.translate(50,50); g.rotate(30*D); g.fillStyle=a; g.fillRect(-30,-20,60,40); r(-20,-10,40,20,6,"white"); g.restore(); g.save(); g.translate(140,50); g.scale(2,.75); g.fillStyle="#0284c7"; g.beginPath(); g.arc(0,0,20,0,7); g.fill(); r(-10,-20,20,40,8,"#fde68a"); g.rotate(45*D); g.fillStyle="black"; g.fillRect(-5,-5,10,10); g.lineWidth=2; g.strokeStyle="red"; g.beginPath(); g.moveTo(-20,0); g.lineTo(20,0); g.stroke(); g.restore()
        g.save(); g.translate(50,120); g.rotate(-15*D); g.scale(-1,1); g.beginPath(); g.moveTo(-30,0); g.bezierCurveTo(-10,-40,10,40,30,0); g.lineWidth=4; g.strokeStyle=a; g.stroke(); g.lineWidth=3; g.strokeStyle="#334155"; g.beginPath(); g.moveTo(-30,10); g.lineTo(30,10); g.stroke(); g.restore(); g.save(); g.translate(140,120); g.rotate(20*D); g.scale(1.5,.5); g.beginPath(); g.moveTo(-20,-20); g.lineTo(20,-20); g.lineTo(0,30); g.closePath(); g.fillStyle="#a3e635"; g.fill(); g.lineWidth=4; g.strokeStyle="#365314"; g.stroke(); g.restore()"""),
    ("""c.save(); c.clip(20, 20, 60, 50); c.circle(50, 45, 40, "#0ea5e9"); c.save(); c.clip(40, 30, 100, 20); c.rect(0, 0, 200, 150, "#facc15"); c.restore(); c.circle(20, 20, 15, "red"); c.restore(); c.circle(100, 20, 10, "red");
        c.save(); c.clip_round(110, 40, 70, 60, 20); c.rect(100, 30, 100, 100, "#16a34a"); c.rect(100, 60, 100, 10, "white"); c.restore(); c.save(); c.translate(55, 110); c.rotate(25); c.clip(-30, -15, 60, 30); c.rect(-100, -100, 200, 200, "#6d28d9"); c.circle(-30, -15, 14, "white"); c.restore(); c.rect(100, 130, 80, 8, "black");
        c.save(); c.clip_round(150, 100, 45, 30, 15); c.clip_round(160, 90, 45, 30, 12); c.rect(0, 0, 200, 150, "#be185d"); c.restore();""",
     """const o=(x,y,q,c)=>{g.fillStyle=c;g.beginPath();g.arc(x,y,q,0,7);g.fill()}, R=(x,y,w,h,c)=>{g.fillStyle=c;g.fillRect(x,y,w,h)}, C=(x,y,w,h,q)=>{g.beginPath();g.roundRect(x,y,w,h,q);g.clip()}
        g.save(); C(20,20,60,50,0); o(50,45,40,"#0ea5e9"); g.save(); C(40,30,100,20,0); R(0,0,200,150,"#facc15"); g.restore(); o(20,20,15,"red"); g.restore(); o(100,20,10,"red"); g.save(); C(110,40,70,60,20); R(100,30,100,100,"#16a34a"); R(100,60,100,10,"white"); g.restore(); g.save(); g.translate(55,110); g.rotate(25*Math.PI/180); C(-30,-15,60,30,0); R(-100,-100,200,200,"#6d28d9"); o(-30,-15,14,"white"); g.restore(); R(100,130,80,8,"black")
        g.save(); C(150,100,45,30,15); C(160,90,45,30,12); R(0,0,200,150,"#be185d"); g.restore()"""),
]
CANVAS_TEXT = ("""c.text("Hamburg 0123", 10, 30, "#0f172a"); c.align(std::ui::Align::Center); c.text("in the middle", 100, 55, "#be123c"); c.align(std::ui::Align::Right); c.font(12, 700); c.text("to the right", 190, 75, "#1d4ed8"); c.align(std::ui::Align::Left);
        c.save(); c.translate(20, 130); c.rotate(-20); c.font(20, 400); c.text("turned", 0, 0, "#15803d"); c.restore(); c.save(); c.translate(120, 130); c.scale(2, 1); c.font(14, 400); c.text("wide", 0, 0, "#000000"); c.restore(); c.save(); c.scale(2, 2); c.font(8, 400); c.text("twice", 60, 50, "#7c2d12"); c.restore();""",
    """const T=(s,w,t,x,y,c)=>{g.font=`${w} ${s}px T`;g.fillStyle=c;g.fillText(t,x,y)}; T(16,400,"Hamburg 0123",10,30,"#0f172a"); g.textAlign="center"; T(16,400,"in the middle",100,55,"#be123c"); g.textAlign="right"; T(12,700,"to the right",190,75,"#1d4ed8"); g.textAlign="left"
        g.save(); g.translate(20,130); g.rotate(-20*Math.PI/180); T(20,400,"turned",0,0,"#15803d"); g.restore(); g.save(); g.translate(120,130); g.scale(2,1); T(14,400,"wide",0,0,"#000000"); g.restore(); g.save(); g.scale(2,2); T(8,400,"twice",60,50,"#7c2d12"); g.restore()""")


# Lines of text in the fonts of `window/fonts/make.py`: CSS, and what is in them.
LINES = [(css, text) for css in (
    "font-family: Plain, sans-serif", "font-family: Pair, serif", "font-family: Pair, serif; font-weight: 550", "font-family: Pair, serif; font-weight: 700", "font-family: Pair, serif; font-style: italic",
    "font-family: Vary, serif; font-weight: 100", "font-family: Vary, serif", "font-family: Vary, serif; font-weight: 640", "font-family: Vary, serif; font-weight: 900", "font-family: Vary, serif; letter-spacing: 1.5px")
    for text in ("The quick brown fox 0123", "jumps over (the) lazy dog!")]


def with_fonts(tmp, *names):
    """Makes the fonts in a folder of the scene. The CSS of three families, or of one that is `T`."""
    subprocess.run([sys.executable, "-B", os.path.join(HERE, "window", "fonts", "make.py"), "make", os.path.join(tmp, "files")], check=True)
    face = '@font-face { font-family: %s; src: url("files/%s.ttf"); font-weight: %s; font-style: %s }\n'
    if names:
        return face % ("T", "Pair-Regular", 400, "normal") + face % ("T", "Pair-Bold", 700, "normal")
    return "".join(face % f for f in (("Plain", "Plain", 400, "normal"), ("Pair", "Pair-Regular", 400, "normal"), ("Pair", "Pair-Bold", 700, "normal"), ("Pair", "Pair-Italic", 400, "italic"), ("Vary", "Vary", "100 900", "normal")))


def font_scene(name, ours, theirs, tmp, args):
    css = with_fonts(tmp) + "".join(".l%d { position: absolute; left: %dpx; top: %dpx; font-size: %dpx; line-height: 30px; color: #0f172a; white-space: nowrap; %s }\n" % (i, 10 + i % 2 * 440, 10 + i // 2 * 40, 18 + i % 3, how) for i, (how, _) in enumerate(LINES))
    with open(os.path.join(tmp, "app.css"), "w") as f:
        f.write(css)
    build("".join('            text("%s", class = "l%d")\n' % (text, i) for i, (_, text) in enumerate(LINES)), tmp, args)
    play(ours, tmp)
    page = os.path.join(tmp, "plain.html")
    with open(page, "w") as f:
        f.write("<!doctype html><style>*{margin:0} body{background:white;width:%dpx;height:%dpx;overflow:hidden;position:relative}\n%s</style>" % (WIDE, HIGH, css) + "".join('<p class="l%d">%s</p>' % (i, text) for i, (_, text) in enumerate(LINES)))
    screenshot("file://" + page, theirs, tmp, args)


def canvases_in_browser(all, face, to, tmp, args):
    page = os.path.join(tmp, "plain.html")
    with open(page, "w") as f:
        f.write("<!doctype html><style>%s *{margin:0} body{background:white;width:%dpx;height:%dpx;overflow:hidden;position:relative} canvas{position:absolute;width:200px;height:150px}</style>" % (face, WIDE, HIGH))
        for i in range(len(all)):
            f.write('<canvas width=400 height=300 style="left:%dpx;top:%dpx"></canvas>' % place_of(i))
        draw = "".join("draw(%d,g=>{%s})\n" % (i, js) for i, (_, js) in enumerate(all))
        f.write("<script>const all=document.querySelectorAll('canvas'), draw=(i,f)=>{const g=all[i].getContext('2d');g.scale(2,2);f(g)}, go=()=>{\n%s}; %s</script>" % (draw, "Promise.all([400,700].map(w=>document.fonts.load(w+' 16px T'))).then(go)" if face else "go()"))
    screenshot("file://" + page, to, tmp, args)


def place_of(i):
    return 10 + i % 4 * 220, 10 + i // 4 * 170


def canvases_in_saanru(all, css, tmp, args):
    """Builds the program, and returns what runs it."""
    with open(os.path.join(tmp, "app.css"), "w") as f:
        f.write(css)
    boxes = "".join('            canvas(position = "absolute", left = %d, top = %d, width = 200, height = 150, %sdraw = |c: &mut std::ui::Canvas| {\n        %s\n            })\n' % (*place_of(i), 'font_family = "T, serif", ' if css else "", saanru) for i, (saanru, _) in enumerate(all))
    build(boxes, tmp, args)


def canvas_scene(name, ours, theirs, tmp, args, all=CANVASES, css="", face=""):
    canvases_in_saanru(all, css, tmp, args)
    canvases_in_browser(all, face, theirs, tmp, args)
    if name.endswith("-page"):
        subprocess.run([args.saanru, "build", "main.snru", "--target", "web", "-o", "web"], cwd=tmp, stdout=subprocess.DEVNULL, check=True)
        sys.path.insert(0, os.path.join(ROOT, "tests", "web"))
        from ui_page import Chrome, serve
        url, server = serve(os.path.join(tmp, "web"))
        chrome = Chrome(args.browser)
        try:
            p = chrome.open(url, WIDE, HIGH)
            p.wait("document.querySelector('canvas')")
            # It has to draw again for the finer screen.
            p.call("Emulation.setDeviceMetricsOverride", width=WIDE, height=HIGH, deviceScaleFactor=2, mobile=False)
            p.js("document.fonts.ready.then(() => new Promise(r => requestAnimationFrame(() => requestAnimationFrame(r))))")
            if p.said():
                sys.exit(p.said())
            p.picture(ours)
        finally:
            chrome.close()
    else:
        play(ours, tmp)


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


def as_saanru(tree, depth=3):
    pad = "    " * depth
    return "".join('%scolumn(class = "%s") {\n%s%s}\n' % (pad, name, as_saanru(children, depth + 1), pad) for name, children in tree)


def in_browser(tree, css, to, tmp, args):
    page = os.path.join(tmp, "page.html")
    with open(page, "w") as f:
        f.write("<!doctype html><style>*{margin:0;box-sizing:border-box} body{background:white;width:%dpx;height:%dpx;overflow:hidden;position:relative} div{position:absolute}\n%s</style>%s" % (WIDE, HIGH, css, as_html(tree)))
    screenshot("file://" + page, to, tmp, args)


def screenshot(url, to, tmp, args):
    # When the machine is busy, it can give up before it has a picture, and also after it, while it ends.
    for attempt in range(4):
        subprocess.run([args.browser, "--headless", "--no-sandbox", "--hide-scrollbars", "--force-color-profile=srgb", "--force-device-scale-factor=2", "--window-size=%d,%d" % (WIDE, HIGH + 200), "--user-data-dir=" + os.path.join(tmp, "user"),
                    "--screenshot=" + to, url], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=120)
        if os.path.exists(to):
            return
    sys.exit("the browser made no picture of " + url)


def in_saanru(tree, css, to, tmp, args):
    with open(os.path.join(tmp, "app.css"), "w") as f:
        f.write(css)
    build(as_saanru(tree), tmp, args)
    play(to, tmp)


def build(elements, tmp, args):
    with open(os.path.join(tmp, "saanru.toml"), "w") as f:
        f.write('[package]\nname = "x"\n\n[ui]\nstyles = ["app.css"]\n')
    with open(os.path.join(tmp, "main.snru"), "w") as f:
        f.write("""mod std;
use std::ui::Ui;
fn view(m: &i64) -> Ui<i64> {
    ui {
        stack(height = "100%%", width = "100%%", background = "white", overflow = "hidden") {
%s        }
    }
}
fn main() { std::ui::run("Pictures", 0, |m: &mut i64, x: i64| {}, view); }
""" % elements)
    if args.std and not os.path.exists(os.path.join(tmp, "std")):
        os.symlink(os.path.abspath(args.std), os.path.join(tmp, "std"))
    built = subprocess.run([args.saanru, "build", "main.snru", "-o", "main"], cwd=tmp, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    if built.returncode:
        sys.exit(built.stdout.decode()[:4000])


def play(to, tmp):
    subprocess.run([os.path.join(tmp, "main")], env={**os.environ, "SAANRU_UI_PLAY": "light;wait 200;stop;settle;shot %s;quit" % to}, check=True, timeout=60)


def read(path):
    return numpy.asarray(Image.open(path).convert("RGB")).astype(int)[:HIGH * 2, :WIDE * 2]


def main():
    p = argparse.ArgumentParser()
    p.add_argument("scenes", nargs="*")
    p.add_argument("--keep")
    p.add_argument("--std", help="a folder with another std")
    p.add_argument("--saanru", default=os.path.join(ROOT, "target", "release", "saanru"))
    p.add_argument("--browser", default=next((shutil.which(b) for b in BROWSERS if shutil.which(b)), None))
    args = p.parse_args()
    args.saanru = os.path.abspath(args.saanru)
    if not args.browser:
        sys.exit("no Chrome or Chromium; name one with --browser")
    bad = 0
    canvases = ["canvas", "canvas-text", "fonts"] + ["canvas-page", "canvas-text-page"] * bool(os.environ.get("WASI_SDK_PATH"))
    for name in args.scenes or [*SCENES, *canvases]:
        with tempfile.TemporaryDirectory() as tmp:
            make_pictures(tmp)
            ours, theirs = os.path.join(tmp, "saanru.png"), os.path.join(tmp, "browser.png")
            if name not in SCENES:
                if name == "fonts":
                    font_scene(name, ours, theirs, tmp, args)
                elif name.startswith("canvas-text"):
                    face = with_fonts(tmp, "T")
                    canvas_scene(name, ours, theirs, tmp, args, [CANVAS_TEXT], face, face)
                else:
                    canvas_scene(name, ours, theirs, tmp, args)
                bad += compare(name, ours, theirs, args)
                continue
            rules = []
            tree = number(SCENES[name], rules)
            css = (open(os.path.join(HERE, "tailwind.css")).read() if "@" in str(SCENES[name]) else "") + "".join(".s%d { position: absolute; %s }\n" % (i, r) for i, r in enumerate(rules))
            in_saanru(tree, css, ours, tmp, args)
            in_browser(tree, css, theirs, tmp, args)
            bad += compare(name, ours, theirs, args)
    return 1 if bad else 0


def compare(name, ours, theirs, args):
    """Says how much differs, and returns whether that is too much."""
    a, b = read(ours), read(theirs)
    d = abs(a - b).max(axis=2)
    share = [100 * float((d > n).mean()) for n in (2, 8, 32)]
    print("%-24s %.3f%% of the pixels differ by more than 2 of 255, %.3f%% by more than 8, %.3f%% by more than 32" % (name, *share))
    if args.keep:
        os.makedirs(args.keep, exist_ok=True)
        shutil.copy(ours, os.path.join(args.keep, name + "-saanru.png"))
        shutil.copy(theirs, os.path.join(args.keep, name + "-browser.png"))
        both = numpy.concatenate([a, b, numpy.repeat((d * 8).clip(0, 255)[:, :, None], 3, axis=2)], axis=0)
        Image.fromarray(both.astype("uint8")).resize((WIDE, HIGH * 3)).save(os.path.join(args.keep, name + ".png"))
    return share[1] > 2


if __name__ == "__main__":
    sys.exit(main())
