#!/usr/bin/env python3
"""Looks at the pictures that `events.txt` makes: whether the parts of the sliders are where they belong and have their colors, and
whether the words of a `tip` are there when the pointer rests and when a key brought the focus. tests/web/ui.py does the same with those of a page.

usage: python3 tests/ui/window/controls/controls.py SHOT1.png SHOT2.png SHOT3.png SHOT4.png
"""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "pictures"))
from pictures import pixels

WHITE, NIGHT, TRACK, DARK, BLUE = (255, 255, 255), (15, 23, 42), (203, 213, 225), (71, 85, 105), (37, 99, 235)
# Of each picture, points of the window and what is there.
WANTED = [
    [
        (8, 20, WHITE, "the thumb at the least"), (104, 20, TRACK, "a track"),
        (70, 60, (127, 29, 29), "a thumb where the user has it, though the program does not know yet"), (30, 60, (220, 38, 38), "a fill of its own"), (150, 57, (254, 202, 202), "a track of its own"), (70, 48, (250, 204, 21), "the ring of the focus"),
        (60, 100, (146, 177, 245), "a fill that is disabled"), (75, 130, BLUE, "how much is done"), (160, 130, TRACK, "what is left"),
        (320, 158, WHITE, "a thumb half way up"), (320, 200, BLUE, "what is below it"), (320, 60, TRACK, "what is above it"), (30, 199, BLUE, "the line of the chosen tab"), (90, 199, WHITE, "one that is not chosen"),
    ],
    [(68, 20, WHITE, "the thumb"), (56, 50, (30, 41, 59), "a tip below the slider"), (200, 199, BLUE, "the line of the last tab"), (30, 199, WHITE, "that of the first")],
    [(104, 20, DARK, "a track in the dark"), (200, 208, DARK, "a tip that would begin outside of the window"), (110, 50, NIGHT, "where the first tip was")],
    [(66, 50, DARK, "a tip for the keyboard, in the middle of the slider"), (200, 208, NIGHT, "where the last tip was")],
]


def check(paths):
    wrong = []
    for path, points in zip(paths, WANTED):
        wide, rows = pixels(path)
        scale = wide / 500
        for x, y, color, what in points:
            found = rows[int((y + 0.5) * scale)][int((x + 0.5) * scale)]
            if max(abs(a - b) for a, b in zip(found, color)) > 3:
                wrong.append("%s: %s at %d, %d is %s, not %s" % (os.path.basename(path), what, x, y, found, color))
    return wrong


if __name__ == "__main__":
    if len(sys.argv) != 1 + len(WANTED):
        sys.exit(__doc__.split("\n\n")[1])
    said = check(sys.argv[1:])
    print("\n".join(said))
    sys.exit(bool(said))
