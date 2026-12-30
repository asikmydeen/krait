#!/usr/bin/env python3
"""Whether the zone that would get the files looks like it, in the pictures that `events.txt` makes.

usage: python3 drop.py SHOT, for SHOT1 to SHOT5
"""
import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "../pictures"))
from pictures import pixels

RED, GREEN, WHITE = (220, 38, 38), (22, 163, 74), (255, 255, 255)
# What is in the outer zone and in the inner one, and why.
WANTED = [("before", RED, RED), ("files over the outer one", GREEN, RED), ("over the inner one", RED, GREEN), ("gone again", RED, RED), ("the inner one is gone", RED, RED)]
bad = 0
for i, (what, outer, inner) in enumerate(WANTED):
    w, rows = pixels(sys.argv[1] + str(i + 1))
    scale = w / 900
    for name, x, y, color in (("outer", 300, 100, outer), ("inner", 150, 90, inner)):
        found = rows[int(y * scale)][int(x * scale)]
        if max(abs(a - b) for a, b in zip(found, color)) > 3:
            print("%s: the %s zone is %s, not %s" % (what, name, found, color))
            bad = 1
sys.exit(bad)
