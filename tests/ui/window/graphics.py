#!/usr/bin/env python3
"""The films for `graphics.snru`, and whether its pictures look right.

usage: python3 graphics.py make FOLDER | python3 graphics.py check SHOT1.png SHOT2.png SHOT3.png SHOT4.png
"""

import base64
import os
import struct
import sys
import zlib

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "pictures"))
from pictures import pixels

RED, GREEN, BLUE, YELLOW, WHITE = (220, 38, 38), (22, 163, 74), (37, 99, 235), (250, 204, 21), (255, 255, 255)


def bits(codes, size):
    """Codes of a GIF, all as long, in blocks."""
    n = sum(c << i * size for i, c in enumerate(codes))
    data = n.to_bytes((len(codes) * size + 7) // 8, "little")
    return b"".join(bytes([len(data[i:i + 255])]) + data[i:i + 255] for i in range(0, len(data), 255)) + b"\0"


def gif():
    """40 x 40, each cut 100 ms: all red, the left half green, which is clear after that, then a blue part in the middle that goes back, then nothing new. For ever."""
    out = b"GIF89a" + struct.pack("<HHBBB", 40, 40, 0x81, 0, 0) + bytes(RED + GREEN + BLUE + YELLOW) + b"\x21\xff\x0bNETSCAPE2.0\x03\x01\0\0\0"
    for x, y, w, h, color, after in [(0, 0, 40, 40, 0, 1), (0, 0, 20, 40, 1, 2), (10, 10, 20, 20, 2, 3), (39, 39, 1, 1, 0, 1)]:
        # Every other code begins anew, so that none gets longer: 4 is that, and 5 is the end.
        out += b"\x21\xf9\x04" + struct.pack("<BHB", after << 2, 10, 0) + b"\0\x2c" + struct.pack("<HHHHB", x, y, w, h, 0) + b"\x02" + bits([c for _ in range(w * h) for c in (4, color)] + [5], 3)
    return out + b";"


def apng():
    """Two cuts of 250 ms, twice: yellow, and half of a blue on it."""
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = lambda w, h, c: zlib.compress((b"\0" + bytes(c) * w) * h)
    head = chunk(b"IHDR", struct.pack(">IIBBBBB", 40, 40, 8, 6, 0, 0, 0)) + chunk(b"acTL", struct.pack(">II", 2, 2))
    first = chunk(b"fcTL", struct.pack(">IIIIIHHBB", 0, 40, 40, 0, 0, 250, 1000, 0, 0)) + chunk(b"IDAT", rows(40, 40, YELLOW + (255,)))
    second = chunk(b"fcTL", struct.pack(">IIIIIHHBB", 1, 20, 40, 20, 0, 250, 1000, 0, 1)) + chunk(b"fdAT", struct.pack(">I", 2) + rows(20, 40, BLUE + (128,)))
    return b"\x89PNG\r\n\x1a\n" + head + first + second + chunk(b"IEND", b"")


def webp():
    """Blue for 200 ms, and then its right half yellow. Once."""
    part = lambda kind, data: kind + struct.pack("<I", len(data)) + data + b"\0" * (len(data) % 2)
    three = lambda n: struct.pack("<I", n)[:3]
    full, half = (base64.b64decode(t) for t in ("VlA4TBcAAAAvJ8AJAAfQsZZ0vf8BICH8P69G9D81AAA=", "VlA4TBEAAAAvE8AJAAdQ5uq3ov+BiOh/AAA="))
    body = b"WEBP" + part(b"VP8X", b"\x02\0\0\0" + three(39) + three(39)) + part(b"ANIM", struct.pack("<IH", 0, 1))
    for x, w, data in ((0, 40, full), (20, 20, half)):
        body += part(b"ANMF", three(x // 2) + three(0) + three(w - 1) + three(39) + three(200) + b"\x02" + data)
    return b"RIFF" + struct.pack("<I", len(body)) + body


def mixed(a, b, t):
    return tuple(round(x + (y - x) * t) for x, y in zip(a, b))


# For each picture: what, where in points, and its color. Those of the first are also in the others, if they do not change.
STILL = [
    ("`rotate3d()` with a deep origin", 165, 60, (249, 115, 22)), ("which is not where it was", 145, 24, WHITE), ("a `matrix3d()` with perspective", 300, 60, (139, 92, 246)), ("that is lower at the right", 328, 21, WHITE),
    ("a conic gradient, above", 400, 25, (255, 215, 0)), ("right", 435, 50, (255, 0, 0)), ("below", 400, 75, (0, 255, 0)), ("left", 365, 50, (0, 0, 255)),
    ("stripes", 455, 50, (17, 24, 39)), ("between them", 465, 50, (249, 250, 251)), ("rings, in the middle", 580, 50, (190, 18, 60)), ("the second", 587, 50, (254, 205, 211)),
    ("rays", 640, 90 - 15, (15, 118, 110)), ("under a border it goes on from the other side", 725, 50, (33, 75, 178)),
    ("`multiply`", 40, 140, (186, 40, 1)), ("on blue", 40, 180, (23, 16, 8)), ("`screen`", 90, 140, (252, 183, 22)), ("`hue`", 590, 140, (84, 228, 81)), ("on gray", 590, 220, (128, 128, 128)), ("`plus-lighter`", 790, 180, (54, 202, 241)),
    ("in a group there is nothing to multiply with", 840, 130, (194, 65, 12)), ("but what is in it", 840, 190, (55, 151, 21)), ("and below that nothing", 840, 210, (56, 189, 248)),
]
STILL += [
    ("the left wing", 400, 330, (239, 68, 68)), ("the right one", 480, 330, (59, 130, 246)), ("the floor in front of both", 440, 360, (34, 197, 94)),
    ("the top of the cube", 700, 305, (168, 85, 247)), ("the sheet goes through it", 682, 293, (61, 41, 103)), ("its front", 720, 360, (239, 68, 68)), ("its left side", 640, 360, (234, 179, 8)),
]
WANTED = [
    STILL + [("a matrix", 60, 50, (14, 165, 233)), ("GIF, first cut", 60, 310, RED), ("APNG, first cut", 160, 310, YELLOW), ("WebP, first cut", 260, 310, BLUE), ("GIF again", 340, 290, RED)],
    # 150 ms: the second cut of the GIF.
    STILL + [("GIF, left half", 40, 310, GREEN), ("its other half", 80, 310, RED), ("APNG still", 180, 310, YELLOW), ("WebP still", 280, 310, BLUE), ("GIF again", 330, 290, GREEN)],
    # 260 ms: the third cut, the second of the APNG, and the second of the WebP, which is the last.
    STILL + [("GIF, what was cleared", 25, 280, WHITE), ("GIF, the middle", 60, 310, BLUE), ("GIF, right", 90, 310, RED), ("APNG, left", 140, 310, YELLOW), ("APNG, half of a blue", 180, 310, mixed(YELLOW, BLUE, 0.5)), ("WebP, left", 230, 310, BLUE), ("WebP, right", 280, 310, YELLOW)],
    # 10 s: the GIF began anew, and the others stand still at their end.
    [("GIF, again its first cut", 60, 310, RED), ("APNG, at its end", 180, 310, mixed(YELLOW, BLUE, 0.5)), ("WebP, at its end", 280, 310, YELLOW)],
]


def check(paths):
    bad = 0
    for path, wanted in zip(paths, WANTED):
        w, rows = pixels(path)
        scale = w / 900
        for what, x, y, color in wanted:
            found = rows[int((y + 0.5) * scale)][int((x + 0.5) * scale)]
            if max(abs(a - b) for a, b in zip(found, color)) > 4:
                print("%s: %s: at %d %d is %s, not %s" % (os.path.basename(path), what, x, y, found, color))
                bad = 1
    return bad


if __name__ == "__main__":
    if sys.argv[1] == "check":
        sys.exit(check(sys.argv[2:]))
    for name, data in [("a.gif", gif()), ("b.png", apng()), ("c.webp", webp())]:
        with open(os.path.join(sys.argv[2], name), "wb") as f:
            f.write(data)
