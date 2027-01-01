#!/usr/bin/env python3
"""Whether the pictures of `canvas.snru` look right: `canvas.py SHOT1.png SHOT2.png`."""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "pictures"))
from pictures import pixels

RED, GREEN, BLUE, WHITE, BLACK, SAND, VIOLET = (220, 38, 38), (22, 163, 74), (37, 99, 235), (255, 255, 255), (0, 0, 0), (253, 230, 138), (124, 58, 237)


def shapes(accent):
    return [
        ("a box", 12, 12, RED), ("beside it", 72, 30, WHITE), ("half of a color", 120, 30, (237, 146, 146)), ("round corners", 200, 30, accent), ("one of them", 171, 11, WHITE), ("a circle", 280, 30, GREEN), ("its corner", 263, 13, WHITE),
        ("a line", 350, 27, BLACK), ("below the line", 350, 36, WHITE), ("a path", 20, 80, accent), ("a hole in it", 40, 100, WHITE), ("a curve", 120, 77, RED), ("below the curve", 120, 100, WHITE), ("where it starts", 90, 125, RED),
        ("a gradient", 170, 100, (221, 41, 41)), ("its middle", 200, 100, (254, 254, 255)), ("its end", 229, 100, (39, 101, 235)), ("the middle of a circle", 280, 100, (28, 165, 79)), ("almost its edge", 252, 100, (234, 247, 238)),
        ("a box that is turned", 362, 112, BLUE), ("where it was before", 362, 90, WHITE), ("a part", 40, 160, RED), ("below the part", 40, 185, WHITE), ("its round corner", 11, 151, WHITE), ("what is not in it", 90, 160, WHITE),
    ]


def wide(w):
    return [("a border", 2, 350, BLACK), ("the padding", 7, 350, WHITE), ("all of it", 12, 312, SAND), ("its last corner", w - 12, 388, RED), ("beyond it", w - 7, 350, WHITE), ("the other border", w - 2, 350, BLACK), ("beside", w + 5, 350, WHITE)]


def bars(more):
    return [part for i in range(10) for part in (("bar %d" % i, i * 20 + 9, 500 - i * 4 - more + 1, BLUE), ("above bar %d" % i, i * 20 + 9, 500 - i * 4 - more - 2, WHITE)) if i * 4 + more > 1 or part[3] == WHITE]


def check(paths):
    bad = 0
    for path, wanted in zip(paths, (shapes(BLUE) + wide(100) + bars(0), shapes(VIOLET) + wide(300) + bars(33))):
        w, rows = pixels(path)
        scale = w / 900
        for what, x, y, color in wanted:
            found = rows[int((y + 0.5) * scale)][int((x + 0.5) * scale)]
            if max(abs(a - b) for a, b in zip(found, color)) > 5:
                print("%s: %s: at %d %d is %s, not %s" % (os.path.basename(path), what, x, y, found, color))
                bad = 1
        # A text has other shapes on each system. It is in the middle, bold and large.
        row = [x / scale for x in range(int(100 * scale), int(300 * scale)) if any(rows[y][x][0] < 60 for y in range(int(172 * scale), int(200 * scale)))]
        if not row or abs((row[0] + row[-1]) / 2 - 200) > 4 or not 70 < row[-1] - row[0] < 140:
            print("%s: the text goes from %s to %s" % (os.path.basename(path), row[:1], row[-1:]))
            bad = 1
    return bad


if __name__ == "__main__":
    sys.exit(check(sys.argv[1:]))
