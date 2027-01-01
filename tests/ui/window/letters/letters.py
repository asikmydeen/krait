#!/usr/bin/env python3
"""Whether all icons of `main.snru` are in both pictures: `letters.py SHOT1.png SHOT2.png`. The first one is of the frame in which the
sheets grew, and the second of a later one, where they were large already."""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "pictures"))
from pictures import pixels

RED, GREEN, BLUE, WHITE = (220, 38, 38), (22, 163, 74), (37, 99, 235), (255, 255, 255)


def check(path):
    w, rows = pixels(path)
    scale, bad = w / 900, 0
    for i in range(70):
        x, y, half = i % 10 * 84 + 42, 50 + i // 10 * 84 + 42, (46 + i // 2) / 2
        left, right = (RED, GREEN) if i % 2 == 0 else (BLUE, WHITE)
        for what, at, color in (("before it", -half - 1, WHITE), ("its edge", -half + 1, left), ("its left", -2, left), ("its right", 2, right), ("its end", half - 1, right), ("after it", half + 1, WHITE)):
            for up in (1 - half, 0, half - 1):
                found = rows[int((y + up) * scale)][int((x + at) * scale)]
                if max(abs(a - b) for a, b in zip(found, color)) > 3:
                    print("%s: icon %d, %s: %s, not %s" % (os.path.basename(path), i, what, found, color))
                    bad = 1
    return bad, rows


if __name__ == "__main__":
    (bad, first), (worse, second) = map(check, sys.argv[1:])
    if first != second:
        print("the frame in which the sheets grew is another one than later")
    sys.exit(bad or worse or first != second)
