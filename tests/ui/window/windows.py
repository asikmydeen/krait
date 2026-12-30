#!/usr/bin/env python3
"""Looks at the pictures that `windows.txt` makes: each is of one window, as large as that, and with its color.

usage: python3 tests/ui/window/windows.py SHOT1.png SHOT2.png SHOT3.png
"""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "pictures"))
from pictures import pixels

RED, GREEN = (192, 32, 32), (32, 160, 64)
# The size, and the color below the buttons.
WANTED = [(300, 160, RED), (300, 180, GREEN), (400, 260, GREEN)]


def check(paths):
    bad = 0
    for path, (w, h, color) in zip(paths, WANTED):
        wide, rows = pixels(path)
        scale = wide / w
        found = rows[int((h - 10) * scale)][int(20 * scale)] if len(rows) == h * scale else None
        if found is None or max(abs(a - b) for a, b in zip(found, color)) > 2:
            print("%s: %d x %d with %s, not %d x %d with %s" % (os.path.basename(path), wide, len(rows), found, w, h, color))
            bad = 1
    return bad


if __name__ == "__main__":
    sys.exit(check(sys.argv[1:]))
