#!/usr/bin/env python3
"""Random GIF, APNG and WebP files that move: what `runtime/window/film.c` makes of them against a browser.

The files are put together here from still pictures, so that each cut has some place, some time, and some way to go. For every cut
both have to come to the same pixels and the same end, and the file has to run as often. It needs Pillow, and a Mac or a Linux with what windows need.

usage: python3 tests/ui/film_compare.py [--runs N] [--seed S] [--browser FILE]
"""

import argparse
import base64
import http.server
import io
import json
import os
import queue
import random
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import zlib

from PIL import Image

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, HERE)
from css_compare import BROWSERS, ROOT


def chunk(kind, data):
    return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))


def still(r, w, h, kind, has_alpha):
    """Blocks of a few colors, some of which are clear, or half."""
    colors = [tuple(r.randrange(256) for _ in range(3)) + ((r.choice([0, 255, 128, 255]) if has_alpha else 255),) for _ in range(6)]
    if kind == "gif":
        colors = [c[:3] + ((255 if c[3] else 0),) for c in colors]
    size = r.choice([1, 3, 8])
    im = Image.new("RGBA", (w, h))
    im.putdata([colors[(x // size * 7 + y // size * 3 + x // size * (y // size)) % 6] for y in range(h) for x in range(w)])
    return im


def times(r, kind):
    return r.choice([0, 10, 20, 30, 100, 250]) if kind == "gif" else r.choice([0, 20, 33, 100, 250, 1000])


def make(r, kind):
    W, H, n = r.randrange(1, 60), r.randrange(1, 60), r.randrange(2, 9)
    cuts = []
    for i in range(n):
        full = i == 0 and kind == "png" or r.random() < 0.3
        w, h = (W, H) if full else (r.randrange(1, W + 1), r.randrange(1, H + 1))
        x, y = (0, 0) if full else (r.randrange(W - w + 1), r.randrange(H - h + 1))
        cuts.append((x, y, w, h, times(r, kind), r.randrange(3), r.randrange(2)))
    loops = r.choice([None, 0, 1, 3])
    if kind == "gif":
        out = b"GIF89a" + struct.pack("<HHBBB", W, H, 0, 0, 0)
        if loops is not None:
            out += b"\x21\xff\x0bNETSCAPE2.0\x03\x01" + struct.pack("<H", loops) + b"\0"
        for x, y, w, h, time, after, over in cuts:
            f = io.BytesIO()
            still(r, w, h, kind, over).save(f, "GIF", interlace=r.randrange(2))
            p = f.getvalue()
            at = 13 + (3 << (p[10] & 7) + 1 if p[10] & 128 else 0)
            colors, clear = p[13:at], None
            while p[at] == 0x21:
                if p[at + 1] == 0xF9 and p[at + 3] & 1:
                    clear = p[at + 6]
                at += 2
                while p[at]:
                    at += p[at] + 1
                at += 1
            assert p[at] == 0x2C and not p[at + 9] & 128
            out += b"\x21\xf9\x04" + struct.pack("<BHB", (after + 1) % 4 << 2 | (clear is not None), time // 10, clear or 0) + b"\0"
            out += b"\x2c" + struct.pack("<HHHH", x, y, w, h) + bytes([p[at + 9] | 128 | p[10] & 7]) + colors + p[at + 10:-1]
        return out + b";", "image/gif"
    if kind == "png":
        out, number = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 6, 0, 0, 0)) + chunk(b"acTL", struct.pack(">II", n, loops or 0)), 0
        first = r.random() < 0.2
        if first:
            # A picture for those that do not know films.
            out += chunk(b"IDAT", zlib.compress(b"".join(b"\0" + b"\xff\0\0\xff" * W for _ in range(H))))
        for i, (x, y, w, h, time, after, over) in enumerate(cuts):
            out += chunk(b"fcTL", struct.pack(">IIIIIHHBB", number, w, h, x, y, time, 1000, after, over))
            number += 1
            f = io.BytesIO()
            still(r, w, h, kind, True).save(f, "PNG")
            p, at = f.getvalue(), 8
            while at < len(p):
                size = struct.unpack(">I", p[at:at + 4])[0]
                if p[at + 4:at + 8] == b"IDAT":
                    data = p[at + 8:at + 8 + size]
                    out += chunk(b"IDAT", data) if i == 0 and not first else chunk(b"fdAT", struct.pack(">I", number) + data)
                    number += i > 0 or first
                at += size + 12
        return out + chunk(b"IEND", b""), "image/apng"
    three = lambda n: struct.pack("<I", n)[:3]
    part = lambda kind, data: kind + struct.pack("<I", len(data)) + data + b"\0" * (len(data) % 2)
    body = b"WEBP" + part(b"VP8X", b"\x12\0\0\0" + three(W - 1) + three(H - 1)) + part(b"ANIM", struct.pack("<IH", 0, loops or 0))
    for x, y, w, h, time, after, over in cuts:
        x, y = x // 2 * 2, y // 2 * 2
        f = io.BytesIO()
        still(r, w, h, kind, r.random() < 0.7).save(f, "WEBP", lossless=r.random() < 0.6, quality=90)
        p, at, data = f.getvalue(), 12, b""
        while at < len(p):
            size = struct.unpack("<I", p[at + 4:at + 8])[0]
            if p[at:at + 4] in (b"ALPH", b"VP8 ", b"VP8L"):
                data += p[at:at + 8 + size + size % 2]
            at += 8 + size + size % 2
        body += part(b"ANMF", three(x // 2) + three(y // 2) + three(w - 1) + three(h - 1) + three(time) + bytes([after % 2 | (0 if over else 2)]) + data)
    return b"RIFF" + struct.pack("<I", len(body)) + body, "image/webp"


def broken(r, data):
    data = bytearray(data)
    for _ in range(r.choice([0, 1, 3, 20])):
        # Mostly where sizes and kinds are, which is near the start.
        data[min(int(r.expovariate(3 / len(data))), len(data) - 1)] = r.choice([0, 1, 255, 127, 128, r.randrange(256)])
    return bytes(data[:r.randrange(len(data)) if r.random() < 0.5 else len(data)])


HARNESS = """
#include "%s"
int main(int argc, char** argv) {
    for (int i = 1; i < argc; i++) {
        FILE* f = fopen(argv[i], "rb");
        uint8_t* p = malloc(1 << 20);
        size_t n = fread(p, 1, 1 << 20, f);
        fclose(f);
        film_of* film = film_open(p, n);
        if (!film) { printf("none\\n"); free(p); continue; }
        printf("%%d %%d %%lld", film->w, film->h, (long long)film->runs);
        /* From one to the next, and then the same from anywhere. */
        for (int round = 0; round < 2; round++) for (size_t k = 0; k < film->count; k++) {
            size_t at = round ? (k * 7 + 3) %% film->count : k;
            film_go_to(film, at);
            if (round) { film_go_to(film, k); at = k; }
            printf(" %%lld ", (long long)film->cuts[at].end);
            for (size_t b = 0; b < (size_t)film->w * (size_t)film->h * 4; b++) printf("%%02x", film->canvas[b]);
        }
        printf("\\n");
        film_free(film);
    }
}
"""
PAGE = """<!doctype html><body><script>
const all=%s
async function one([type,data]){ const d=new ImageDecoder({type,data:Uint8Array.from(atob(data),c=>c.charCodeAt(0))}); await d.tracks.ready; await d.completed; const t=d.tracks.selectedTrack, out=[]
 for(let i=0;i<t.frameCount;i++){ const f=(await d.decode({frameIndex:i})).image; const b=new Uint8Array(f.allocationSize({format:"BGRA"})); await f.copyTo(b,{format:"BGRA"}); out.push([f.codedWidth,f.codedHeight,f.duration,btoa(String.fromCharCode(...b))]); f.close() }
 return [t.repetitionCount===Infinity?0:t.repetitionCount+1,out] }
(async()=>{ const out=[]; for(const x of all) out.push(await one(x).catch(e=>String(e))); await fetch("/done",{method:"POST",body:JSON.stringify(out)}) })()
</script>"""


def in_browser(page, tmp, args):
    """What the page sends back. A browser decodes in its own time, which `--dump-dom` does not wait for."""
    said = queue.Queue()

    class Handler(http.server.BaseHTTPRequestHandler):
        def do_GET(self):
            self.send_response(200)
            self.end_headers()
            self.wfile.write(page.encode() if self.path == "/" else b"")

        def do_POST(self):
            said.put(json.loads(self.rfile.read(int(self.headers["Content-Length"]))))
            self.send_response(200)
            self.end_headers()

        def log_message(self, *_):
            pass

    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()
    browser = subprocess.Popen([args.browser, "--headless", "--no-sandbox", "--user-data-dir=" + os.path.join(tmp, "user"), "http://127.0.0.1:%d/" % server.server_port], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        return said.get(timeout=120)
    finally:
        browser.terminate()
        browser.wait()
        server.shutdown()


def main():
    p = argparse.ArgumentParser()
    p.add_argument("--runs", type=int, default=300)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--broken", action="store_true", help="only read files with wrong bytes; best with FILM_FLAGS=-fsanitize=address,undefined")
    p.add_argument("--browser", default=next((shutil.which(b) for b in BROWSERS if shutil.which(b)), None))
    args = p.parse_args()
    r = random.Random(args.seed)
    films = [make(r, ("gif", "png", "webp")[i % 3]) for i in range(args.runs)]
    if args.broken:
        films = [(broken(r, d), t) for d, t in films]
    with tempfile.TemporaryDirectory() as tmp:
        paths = []
        for i, (data, _) in enumerate(films):
            paths.append(os.path.join(tmp, "%d.film" % i))
            with open(paths[-1], "wb") as f:
                f.write(data)
        is_mac = sys.platform == "darwin"
        source, exe = os.path.join(tmp, "films." + ("m" if is_mac else "c")), os.path.join(tmp, "films")
        with open(source, "w") as f:
            f.write(HARNESS % os.path.join(ROOT, "runtime", "window.m" if is_mac else "window/linux.c"))
        flags = ["-fobjc-arc"] + [x for n in ("AppKit", "CoreText", "Metal", "QuartzCore", "CoreGraphics", "UniformTypeIdentifiers", "ImageIO") for x in ("-framework", n)] if is_mac else ["-lpthread", "-ldl", "-lm"]
        subprocess.run([os.environ.get("CC", "cc"), "-O1", "-w", "-g", source, "-o", exe] + os.environ.get("FILM_FLAGS", "").split() + flags, check=True)
        ours = subprocess.run([exe] + paths, stdout=subprocess.PIPE, check=True).stdout.decode().splitlines()
        if args.broken:
            print("%d broken files, of which %d still move" % (len(ours), sum(x != "none" for x in ours)))
            return 0
        if not args.browser:
            sys.exit("no Chrome or Chromium; name one with --browser")
        theirs = in_browser(PAGE % json.dumps([[t, base64.b64encode(d).decode()] for d, t in films]), tmp, args)
    bad = 0
    for i, (line, want) in enumerate(zip(ours, theirs)):
        w = line.split()
        why = None
        if w[0] == "none" or isinstance(want, str):
            why = "is %s, and in the browser %s" % (line[:20], str(want)[:80])
        elif int(w[2]) != want[0] or len(w) - 3 != 4 * len(want[1]):
            why = "runs %s times with %d cuts, and should %d with %d" % (w[2], (len(w) - 3) // 4, want[0], len(want[1]))
        else:
            end = 0
            for k, (wide, high, time, data) in enumerate(want[1]):
                # What a browser waits for one without a time is not said here.
                end += time if time >= 20000 else 100000
                for again in (0, len(want[1])):
                    at, pixels = int(w[3 + 2 * (k + again)]), bytes.fromhex(w[4 + 2 * (k + again)])
                    # A browser gives colors that are not times their alpha.
                    want_pixels = base64.b64decode(data)
                    far = max(abs(a - b * (want_pixels[n | 3] if n % 4 < 3 else 255) / 255) for n, (a, b) in enumerate(zip(pixels, want_pixels)))
                    if (int(w[0]), int(w[1])) != (wide, high) or at != end or far > 3:
                        why = why or "cut %d of %d is %s x %s until %d, and should be %d x %d until %d; the pixels differ by %d" % (k, len(want[1]), w[0], w[1], at, wide, high, end, far)
        if why:
            bad += 1
            if bad < 8:
                print("FAIL %d (%s, seed %d): %s" % (i, films[i][1], args.seed, why))
    print("%d of %d films are as in %s" % (len(films) - bad, len(films), os.path.basename(args.browser)))
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
