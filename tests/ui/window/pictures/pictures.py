#!/usr/bin/env python3
"""The pictures for `main.snru`, and whether they look right in the window.

usage: python3 pictures.py make FOLDER | python3 pictures.py check SHOT.png
"""

import os
import struct
import sys
import zlib

RED, GREEN, BLUE = (220, 38, 38), (22, 163, 74), (37, 99, 235)
WHITE, BEHIND, YELLOW = (255, 255, 255), (226, 232, 240), (250, 204, 21)
# Where (in points, from the upper left corner of the window), and what is there.
WANTED = [
    ("the corner of the first is round", 17, 97, WHITE),
    ("`fill`, left", 40, 136, RED), ("`fill`, middle", 80, 136, GREEN), ("`fill`, right", 120, 136, BLUE), ("`fill`, up to the edge", 80, 97, GREEN),
    ("`contain` leaves room above", 224, 104, BEHIND), ("`contain`, left", 180, 136, RED), ("`contain`, right", 268, 136, BLUE), ("`contain` leaves room below", 224, 168, BEHIND),
    ("`cover`, left", 316, 136, RED), ("`cover`, middle", 340, 136, GREEN), ("`cover`, before the end of that", 402, 136, GREEN), ("`cover`, right", 420, 136, BLUE), ("`cover` has round corners", 431, 97, WHITE),
    ("padding is not covered", 452, 136, BEHIND), ("`object-position`, left", 460, 136, GREEN), ("`object-position`, right", 512, 136, BLUE),
    ("bytes, as large as they are", 20, 196, RED), ("behind them is nothing", 80, 196, WHITE), ("a wider one keeps its shape", 96, 320, BLUE), ("and ends there", 96, 328, WHITE),
    ("a file that is not there", 320, 210, WHITE),
    ("the icon of a file, in its own color", 212, 30, YELLOW), ("and in that of the text", 236, 48, BLUE),
]


def png(rows):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    head = struct.pack(">IIBBBBB", len(rows[0]), len(rows), 8, 2, 0, 0, 0)
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", head) + chunk(b"IDAT", zlib.compress(b"".join(b"\0" + b"".join(map(bytes, r)) for r in rows))) + chunk(b"IEND", b"")


def pixels(path):
    data = open(path, "rb").read()
    at, body = 8, b""
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        if kind == b"IHDR":
            w, h, depth, color = struct.unpack(">IIBB", data[at + 8:at + 18])
            assert depth == 8 and color in (2, 6), "the picture has another format"
        if kind == b"IDAT":
            body += data[at + 8:at + 8 + size]
        at += size + 12
    each = 4 if color == 6 else 3
    raw, line, before, rows = zlib.decompress(body), w * each, bytearray(w * each), []
    for y in range(h):
        how, row = raw[y * (line + 1)], bytearray(raw[y * (line + 1) + 1:(y + 1) * (line + 1)])
        for i in range(line) if how else ():
            a, b, c = row[i - each] if i >= each else 0, before[i], before[i - each] if i >= each else 0
            p = a + b - c
            near = min((abs(p - a), 0, a), (abs(p - b), 1, b), (abs(p - c), 2, c))[2]
            row[i] = row[i] + (a, b, (a + b) // 2, near)[how - 1] & 255
        rows.append(row)
        before = row
    return w, [[tuple(r[x * each:x * each + 3]) for x in range(w)] for r in rows]


def check(path):
    w, rows = pixels(path)
    scale = w / 900
    bad = 0
    for what, x, y, color in WANTED:
        found = rows[int((y + 0.5) * scale)][int((x + 0.5) * scale)]
        if max(abs(a - b) for a, b in zip(found, color)) > 3:
            print("%s: at %d %d is %s, not %s" % (what, x, y, found, color))
            bad = 1
    # Letters and icons have the same color, and an icon is sharp: much of it is just that color.
    for what, x, y, size, color in [("trash", 16, 40, 16, (15, 23, 42)), ("search", 44, 36, 24, BLUE), ("settings", 80, 24, 48, (15, 23, 42))]:
        inside = [rows[int(j * scale)][int(i * scale)] for j in range(y, y + size) for i in range(x, x + size)]
        full = sum(max(abs(a - b) for a, b in zip(p, color)) <= 3 for p in inside)
        some = sum(p != WHITE for p in inside)
        if not some or full * 4 < some or some * 10 < len(inside) or some * 10 > 9 * len(inside):
            print("the icon `%s` has %d pixels in its color and %d others, of %d" % (what, full, some - full, len(inside)))
            bad = 1
    return bad


if __name__ == "__main__":
    if sys.argv[1] == "check":
        sys.exit(check(sys.argv[2]))
    for name, rows in [("a.png", [[c for c in (RED, GREEN, BLUE) for _ in range(20)]] * 20), ("b.png", [[RED] * 60] * 20 + [[BLUE] * 60] * 20)]:
        with open(os.path.join(sys.argv[2], name), "wb") as f:
            f.write(png(rows))
