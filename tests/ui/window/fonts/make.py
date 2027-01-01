#!/usr/bin/env python3
"""Makes the fonts of `fonts.snru`, so that no font has to be in the repository: `fonts.py make FOLDER`. They are TTF files with simple
shapes. No two letters are as wide, and neither are two files, so a text says by its width which font it has.

    Plain.ttf                                   one file alone
    Pair-Regular.ttf, -Bold.ttf, -Italic.ttf    a family of three files
    Vary.ttf                                    one that can have all weights from 100 to 900
"""

import os
import struct
import sys

LETTERS = [chr(c) for c in range(0x21, 0x7F)]
be = lambda f, *a: struct.pack(">" + f, *a)


def shape(c, width, high, lean=0):
    """A box with a hole or without, or something with three corners. Clockwise outside and the other way inside."""
    left, right = 60, width - 60
    x = lambda x, y: (round(x + y * lean), y)
    n = ord(c)
    if n % 3 == 0:
        return [[x(left, 0), x((left + right) // 2, high), x(right, 0)]]
    out = [[x(left, 0), x(left, high), x(right, high), x(right, 0)]]
    if n % 3 == 1:
        out.append([x(left + 80, 80), x(right - 80, 80), x(right - 80, high - 80), x(left + 80, high - 80)])
    return out


def glyph(contours):
    if not contours:
        return b""
    points = [p for c in contours for p in c]
    xs, ys = [p[0] for p in points], [p[1] for p in points]
    ends, n = b"", -1
    for c in contours:
        n += len(c)
        ends += be("H", n)
    steps = lambda v: b"".join(be("h", b - a) for a, b in zip([0] + v, v))
    data = be("hhhhh", len(contours), min(xs), min(ys), max(xs), max(ys)) + ends + be("H", 0) + bytes([1] * len(points)) + steps(xs) + steps(ys)
    return data + bytes(-len(data) % 4)


def variations(width, contours, masters):
    """The part of `gvar` for one letter: how it is stretched where the weight is at the one end or the other."""
    points = [p for c in contours for p in c]
    heads, bodies = b"", b""
    for peak, wide in masters:
        by = wide / width
        deltas = [round(p[0] * by) - p[0] for p in points] + [0, wide - width, 0, 0]
        body = b"\0"
        for i in range(0, len(deltas), 64):
            run = deltas[i:i + 64]
            body += bytes([0x40 | len(run) - 1]) + b"".join(be("h", d) for d in run)
        for i in range(0, len(deltas), 64):
            body += bytes([0x80 | len(deltas[i:i + 64]) - 1])
        heads += be("HHh", len(body), 0x8000 | 0x2000, round(peak * 16384))
        bodies += body
    data = be("HH", len(masters), 4 + len(heads)) + heads + bodies
    return data + bytes(-len(data) % 4)


def font(family, style, by, weight=400, lean=0, vary=None):
    """`by` is how wide its letters are against those of the plain one, and `vary` the same for the weights 100 and 900."""
    base = [500, 300] + [round((420 + ord(c) * 37 % 400) * by) for c in LETTERS]
    outlines = [[[(50, 0), (50, 700), (450, 700), (450, 0)]], []] + [shape(c, w, 700 if ord(c) % 2 else 520, lean) for c, w in zip(LETTERS, base[2:])]
    glyphs = [glyph(o) for o in outlines]
    offsets = [sum(map(len, glyphs[:i])) for i in range(len(glyphs) + 1)]
    codes = [0x20] + [ord(c) for c in LETTERS]
    ids = b"".join(be("H", i + 1) for i in range(len(codes)))
    f4 = be("HHHHHHH", 4, 16 + 8 * 2 + len(ids), 0, 4, 4, 1, 0) + be("HH", codes[-1], 0xFFFF) + be("H", 0) + be("HH", codes[0], 0xFFFF) + be("hh", 0, 1) + be("HH", 4, 0) + ids
    names = [(1, family), (2, style), (3, family + style), (4, family + " " + style), (6, family + "-" + style), (256, "Weight")]
    texts, records = b"", b""
    for i, n in names:
        e = n.encode("utf-16-be")
        records += be("HHHHHH", 3, 1, 0x409, i, len(e), len(texts))
        texts += e
    bits = (1 if lean else 0) | (32 if weight >= 700 else 0) | (64 if not lean and weight < 700 else 0)
    widest = max(base)
    tables = {
        "OS/2": be("HhHHHhhhhhhhhhhh", 4, 500, weight, 5, 0, 650, 600, 0, 75, 650, 600, 0, 350, 50, 250, 0) + bytes(10) + be("IIII", 1, 0, 0, 0) + b"KRAI" + be("HHHhhhHHII", bits, 0x20, 0x7E, 900, -300, 0, 900, 300, 1, 0) + be("hhHHH", 500, 700, 0, 0x20, 1),
        "cmap": be("HH", 0, 1) + be("HHI", 3, 1, 12) + f4,
        "glyf": b"".join(glyphs),
        "head": be("IIIIHHqqhhhhHHhhh", 0x10000, 0x10000, 0, 0x5F0F3CF5, 3, 1000, 0, 0, 0, 0, widest, 700, (1 if weight >= 700 else 0) | (2 if lean else 0), 8, 2, 1, 0),
        "hhea": be("IhhhHhhhhhhhhhhhH", 0x10000, 900, -300, 0, widest, 0, 0, widest, 1, 0, 0, 0, 0, 0, 0, 0, len(base)),
        "hmtx": b"".join(be("Hh", w, min([p[0] for c in o for p in c], default=0)) for w, o in zip(base, outlines)),
        "loca": b"".join(be("I", o) for o in offsets),
        "maxp": be("IHHHHHHHHHHHHHH", 0x10000, len(base), 8, 2, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 0),
        "name": be("HHH", 0, len(names), 6 + len(records)) + records + texts,
        "post": be("IIhhIIIII", 0x30000, 0, -100, 50, 0, 0, 0, 0, 0),
    }
    if vary:
        tables["fvar"] = be("IHHHHHH", 0x10000, 16, 2, 1, 20, 0, 8) + b"wght" + be("iiiHH", 100 << 16, 400 << 16, 900 << 16, 0, 256)
        parts = [variations(w, o, [(-1, round(w * vary[0])), (1, round(w * vary[1]))]) if o else b"" for w, o in zip(base, outlines)]
        head = 20 + 4 * (len(parts) + 1)
        tables["gvar"] = be("IHHIHHI", 0x10000, 1, 0, head, len(parts), 1, head) + b"".join(be("I", sum(map(len, parts[:i]))) for i in range(len(parts) + 1)) + b"".join(parts)
        tables["STAT"] = be("HHHHIHIH", 1, 1, 8, 1, 20, 0, 0, 2) + b"wght" + be("HH", 256, 0)
    total = lambda b: sum(struct.unpack(">%dI" % (len(b) // 4), b)) & 0xFFFFFFFF
    whole = lambda b: b + bytes(-len(b) % 4)
    at, index, body = 12 + 16 * len(tables), b"", b""
    power = len(bin(len(tables))) - 3
    for name in sorted(tables):
        index += name.encode() + be("III", total(whole(tables[name])), at + len(body), len(tables[name]))
        body += whole(tables[name])
    out = be("IHHHH", 0x10000, len(tables), 16 << power, power, len(tables) * 16 - (16 << power)) + index + body
    head = at + sum(len(whole(tables[n])) for n in sorted(tables) if n < "head")
    return out[:head + 8] + be("I", (0xB1B0AFBA - total(out)) & 0xFFFFFFFF) + out[head + 12:]


FONTS = {
    "Plain.ttf": lambda: font("Plain", "Regular", 1),
    "Pair-Regular.ttf": lambda: font("Pair", "Regular", 0.8),
    "Pair-Bold.ttf": lambda: font("Pair", "Bold", 0.9, 700),
    "Pair-Italic.ttf": lambda: font("Pair", "Italic", 0.7, 400, 0.2),
    "Vary.ttf": lambda: font("Vary", "Regular", 0.75, vary=(0.5, 1.5)),
}


def make(folder):
    os.makedirs(folder, exist_ok=True)
    for name, of in FONTS.items():
        with open(os.path.join(folder, name), "wb") as f:
            f.write(of())


if __name__ == "__main__":
    if len(sys.argv) != 3 or sys.argv[1] != "make":
        sys.exit(__doc__)
    make(sys.argv[2])
