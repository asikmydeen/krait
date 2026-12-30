#!/usr/bin/env python3
"""Whether the picture of `main.kr` looks right. `make` writes the picture that its CSS names.

usage: python3 surfaces.py make | python3 surfaces.py check SHOT.png
"""

import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.join(os.path.dirname(HERE), "pictures"))
from pictures import pixels, png

RED, GREEN, BLUE, YELLOW, WHITE = (220, 38, 38), (22, 163, 74), (37, 99, 235), (250, 204, 21), (255, 255, 255)
TEAL, PAPER, ROSE = (15, 118, 110), (254, 249, 195), (190, 18, 60)


def mixed(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


# What, where in points, and its color. The picture is 40 x 20: red and green, and below that blue and yellow.
WANTED = [
    ("once, red", 20, 15, RED), ("green", 40, 15, GREEN), ("blue", 20, 25, BLUE), ("yellow", 40, 25, YELLOW), ("nothing beside it", 60, 15, WHITE), ("nor below", 20, 40, WHITE),
    ("as high as the box, from its right side", 115, 20, GREEN), ("below", 160, 60, YELLOW), ("nothing of the left half", 112, 60, YELLOW),
    ("many, red", 220, 32, RED), ("green", 230, 32, GREEN), ("the next one", 240, 32, RED), ("below that", 250, 37, YELLOW), ("on the left the end of one more", 212, 32, GREEN), ("a round corner", 211, 11, WHITE), ("the last one, cut off", 288, 32, GREEN),
    ("a picture above the others", 345, 35, RED), ("a gradient that is half as wide", 325, 40, TEAL), ("the color", 390, 40, PAPER), ("and all go on under the border", 314, 40, mixed(PAPER, (30, 41, 59), 128 / 255)),
    ("a dot", 440, 20, ROSE), ("between dots", 450, 30, WHITE), ("the next one", 460, 40, ROSE),
    ("as wide and high as the box", 530, 20, RED), ("right", 580, 20, GREEN), ("below", 580, 60, YELLOW),
]


def check(path):
    bad = 0
    w, rows = pixels(path)
    scale = w / 600
    for what, x, y, color in WANTED:
        found = rows[int((y + 0.5) * scale)][int((x + 0.5) * scale)]
        if max(abs(a - b) for a, b in zip(found, color)) > 4:
            print("%s: at %d %d is %s, not %s" % (what, x, y, found, color))
            bad = 1
    return bad


if __name__ == "__main__":
    if sys.argv[1] == "check":
        sys.exit(check(sys.argv[2]))
    with open(os.path.join(HERE, "look", "quarters.png"), "wb") as f:
        f.write(png([[RED] * 20 + [GREEN] * 20] * 10 + [[BLUE] * 20 + [YELLOW] * 20] * 10))
