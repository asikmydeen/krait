#!/usr/bin/env python3
"""The pictures for `remake.snru`, and what is in those that it makes: read here, and on a Mac by `sips` as well.

usage: python3 remake.py make FOLDER | python3 remake.py check FOLDER
"""
import os
import re
import struct
import subprocess
import sys
import zlib

W, H = 300, 200


def steps(x, y):
    """Smooth ones, and a sharp edge."""
    return (x * 255 // (W - 1), y * 255 // (H - 1), 40 if x < W // 2 else 220, 255)


def clear(x, y):
    return (200, 100, 50, 128) if x < 10 else (0, 0, 0, 0)


def png(w, h, color):
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    rows = b"".join(b"\0" + b"".join(bytes(color(x, y)) for x in range(w)) for y in range(h))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 6, 0, 0, 0)) + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b"")


def pixels(path):
    """Width, height, and the pixels of a row after the other, each with four numbers."""
    data = open(path, "rb").read()
    assert data[:8] == b"\x89PNG\r\n\x1a\n", path + " is no PNG"
    at, body = 8, b""
    while at < len(data):
        size, kind = struct.unpack(">I4s", data[at:at + 8])
        assert zlib.crc32(data[at + 4:at + 8 + size]) == struct.unpack(">I", data[at + 8 + size:at + 12 + size])[0], path
        if kind == b"IHDR":
            w, h, depth, color, _, _, lace = struct.unpack(">IIBBBBB", data[at + 8:at + 21])
            assert depth == 8 and color in (2, 6) and not lace, "%s has another format: %s" % (path, (depth, color, lace))
        if kind == b"IDAT":
            body += data[at + 8:at + 8 + size]
        at += size + 12
    each = 4 if color == 6 else 3
    raw, line, before, out = zlib.decompress(body), w * each, bytearray(w * each), []
    for y in range(h):
        how, row = raw[y * (line + 1)], bytearray(raw[y * (line + 1) + 1:(y + 1) * (line + 1)])
        for i in range(line) if how else ():
            a, b, c = row[i - each] if i >= each else 0, before[i], before[i - each] if i >= each else 0
            p = a + b - c
            near = min((abs(p - a), 0, a), (abs(p - b), 1, b), (abs(p - c), 2, c))[2]
            row[i] = row[i] + (a, b, (a + b) // 2, near)[how - 1] & 255
        out.append([tuple(row[x * each:x * each + 3]) + ((row[x * each + 3],) if each == 4 else (255,)) for x in range(w)])
        before = row
    return w, h, out


bad = 0


def close(name, size, color, most, share=0.0):
    """Each pixel is `color` but for `most`, and at most a `share` of them is not."""
    global bad
    path = os.path.join(FOLDER, name)
    if not os.path.exists(path):
        print(name, "is not there")
        bad = 1
        return
    w, h, rows = pixels(path)
    if (w, h) != size:
        print(name, "is", w, "x", h, "and not", size)
        bad = 1
        return
    wrong = [(x, y, rows[y][x], color(x, y)) for y in range(h) for x in range(w) if max(abs(a - b) for a, b in zip(rows[y][x], color(x, y))) > most]
    if len(wrong) > share * w * h:
        print(name, len(wrong), "pixels are different, such as", wrong[:3])
        bad = 1


def scaled(w, h):
    """What `steps` is with another size: the part of the picture that each pixel is about, in its middle."""
    def color(x, y):
        a, b = (x + 0.5) * W / w - 0.5, (y + 0.5) * H / h - 0.5
        return (min(max(a, 0), W - 1) * 255 / (W - 1), min(max(b, 0), H - 1) * 255 / (H - 1), 40 if a < W / 2 - 0.5 else 220, 255)
    return color


def size_of_jpeg(data):
    at = 2
    while data[at] == 0xff:
        kind, size = data[at + 1], struct.unpack(">H", data[at + 2:at + 4])[0]
        if 0xc0 <= kind <= 0xcf and kind not in (0xc4, 0xc8, 0xcc):
            return struct.unpack(">HH", data[at + 5:at + 9])[::-1]
        at += 2 + size


def check():
    global bad
    close("same.png", (W, H), steps, 0)
    # At the edge a pixel has some of both sides.
    close("half.png", (150, 100), scaled(150, 100), 2, 0.02)
    close("wide.png", (700, 467), scaled(700, 467), 2, 0.01)
    close("thin.png", (11, 7), scaled(11, 7), 16, 0.2)
    close("thread.png", (60, 40), scaled(60, 40), 4, 0.04)
    close("back.png", (W, H), steps, 12, 0.04)
    close("small.png", (30, 20), scaled(30, 20), 8, 0.08)
    close("clear2.png", (10, 10), lambda x, y: (200, 100, 50, 128) if x < 5 else (0, 0, 0, 0), 2, 0.2)
    close("white.png", (20, 20), lambda x, y: (227, 177, 152, 255) if x < 10 else (255, 255, 255, 255), 6, 0.2)
    close("turned.png", (H, W), lambda x, y: steps(y, H - 1 - x), 14, 0.04)
    good, poor = (open(os.path.join(FOLDER, n), "rb").read() for n in ("good.jpg", "poor.jpg"))
    if size_of_jpeg(good) != (W, H) or size_of_jpeg(poor) != (W, H) or len(poor) * 2 > len(good):
        print("a JPEG has another size, or its quality does nothing:", size_of_jpeg(good), len(good), size_of_jpeg(poor), len(poor))
        bad = 1
    if sys.platform != "darwin":
        return
    # Another program of the system reads the same.
    for name, size in [("good.jpg", (W, H)), ("same.png", (W, H)), ("half.png", (150, 100))]:
        path = os.path.join(FOLDER, name)
        said = subprocess.run(["sips", "-g", "pixelWidth", "-g", "pixelHeight", "-g", "format", path], capture_output=True, text=True).stdout
        found = re.findall(r"(?:pixelWidth|pixelHeight|format): (\S+)", said)
        if found != [str(size[0]), str(size[1]), "jpeg" if name.endswith("jpg") else "png"]:
            print("sips says", said)
            bad = 1
    subprocess.run(["sips", "-s", "format", "png", os.path.join(FOLDER, "good.jpg"), "--out", os.path.join(FOLDER, "sips.png")], capture_output=True)
    close("sips.png", (W, H), steps, 12, 0.04)


if __name__ == "__main__":
    FOLDER = sys.argv[2]
    if sys.argv[1] == "make":
        # As a camera writes it into a JPEG: tag 0x112 is 6.
        exif = b"Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0\x06\0\0\0\0\0\0"
        for name, data in [("steps.png", png(W, H, steps)), ("clear.png", png(20, 20, clear)), ("exif", b"\xff\xe1" + struct.pack(">H", len(exif) + 2) + exif)]:
            with open(os.path.join(FOLDER, name), "wb") as f:
                f.write(data)
    else:
        check()
        sys.exit(bad)
