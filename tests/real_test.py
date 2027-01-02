#!/usr/bin/env python3
"""Tests the programs of benchmarks/real against references in Python.

- http.snru: no input stops it with an error, which is proved, and it reads random and
  broken requests as a second reader does that is written here.
- gunzip: unpacks what zlib packs in every way it can. Broken files give a message.
- stations: the same as a few lines of Python, with any number of threads.
- server: the whole API over the network, broken requests, and workers that are killed.

The versions in C and Rust get the same files, as far as they can be built here.

usage: python3 tests/real_test.py [--seed S] [http] [gunzip] [stations] [server]
"""
import argparse
import gzip
import http.client
import io
import json
import os
import random
import re
import signal
import socket
import subprocess
import sys
import tempfile
import time
import zlib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "benchmarks/real"))
import bench  # noqa: E402

SAANRU = str(bench.SAANRU)
problems = []


def check(what, got, want):
    if got != want:
        problems.append(what)
        print(f"FAIL {what}: {str(got)[:300]}, wanted {str(want)[:300]}")


# ---------------------------------------------------------------- http.snru

HARNESS = """mod std;
mod http;

// Each case in the file: its length in four bytes, how many bytes come before it, and it.
extern fn open(path: CStr, flags: i32) -> i32;
extern fn read(fd: i32, to: Ptr, n: i64) -> i64;

fn main() {
    let all: Buffer<u8> = buffer_filled(64_000_000, 0);
    let size = read(open(cstr_from(arg(1)), 0), buffer_ptr(all), buffer_len(all));
    let mut at = 0;
    while at < size {
        let mut n = 0;
        for i in 0..4 { n = n * 256 + buffer_get(all, at + i) as i64; }
        let skipped = buffer_get(all, at + 4) as i64;
        let from = at + 5 + skipped;
        let r = http::read_request(&all, from, from + n);
        if r.status == 0 {
            println(0, r.method, r.path - from, r.path_end - from, r.target_end - from, r.body - from, r.end - from, r.keep);
        } else {
            println(r.status);
        }
        at = from + n;
    }
}
"""
TOKEN = rb"[!#$%&'*+\-.^_`|~0-9A-Za-z]+"


def reference(data):
    """What `read_request` has to say about `data`, written another way."""
    short = "431" if len(data) > 8192 else "1"
    word = re.match(rb"[!#$%&'*+\-.^_`|~0-9A-Za-z]*", data).group()
    if len(word) == len(data):
        return short
    if not word or data[len(word)] != 32:
        return "400"
    target = re.match(rb"[^\x00-\x20\x7f]*", data[len(word) + 1:]).group()
    at = len(word) + 1 + len(target)
    if at < len(data) and data[at] != 32:
        return "400"
    version = data[at:at + 11]
    if len(version) < 11:
        return short
    if not target or not re.fullmatch(rb" HTTP/1\.[\x00-\xff]\r\n", version, re.S):
        return "400"
    if version[8:9] not in b"01":
        return "505"
    keep, length = version[8:9] == b"1", None
    at += 11
    while at + 1 < len(data) and data[at] != 13:
        name = re.match(TOKEN + rb"|", data[at:]).group()
        if at + len(name) >= len(data):
            return short
        if not name or data[at + len(name)] != 58:
            return "400"
        value = re.match(rb"[ \t]*([^\r\n]*)", data[at + len(name) + 1:], re.S)
        end = at + len(name) + 1 + value.end()
        if end + 1 >= len(data):
            return short
        if data[end:end + 2] != b"\r\n":
            return "400"
        name, value = name.lower(), value.group(1).rstrip(b" \t")
        if name == b"content-length":
            if not re.fullmatch(rb"[0-9]+", value) or int(value) >= 10**15 or length not in (None, int(value)):
                return "400"
            length = int(value)
        elif name == b"connection":
            keep = {b"close": False, b"keep-alive": True}.get(value.lower(), keep)
        elif name == b"transfer-encoding":
            return "501"
        at = end + 2
    if at + 1 >= len(data):
        return short
    if data[at + 1] != 10:
        return "400"
    if at > 8192:
        return "431"
    if (length or 0) > 65536:
        return "413"
    body = at + 2
    if body + (length or 0) > len(data):
        return "1"
    method = {b"GET": 1, b"POST": 2}.get(word, 0)
    path = len(word) + 1
    query = target.find(b"?")
    path_end = path + (len(target) if query < 0 else query)
    return f"0 {method} {path} {path_end} {path + len(target)} {body} {body + (length or 0)} {str(keep).lower()}"


def requests(r, n):
    """Good requests, and ones with something wrong in them."""
    parts = [b"GET", b"POST", b"PUT", b" ", b"  ", b"/", b"/items", b"/items/7", b"?limit=3", b"?", b" HTTP/1.1", b" HTTP/1.0", b" HTTP/1.2", b" HTTP/2", b"\r\n", b"\n", b"\r", b":", b": ", b"\t",
             b"Host", b"Content-Length", b"content-LENGTH: 5\r\n", b"Content-Length: 0", b"0005", b"99999999999999999999", b"70000", b"-1", b"Connection: close", b"Connection:keep-alive", b"Transfer-Encoding: chunked",
             b"close", b"hello", b"\x00", b"\x7f", b"\x80", b"\xff", b"a" * 9000]
    for _ in range(n):
        if r.random() < 0.3:
            yield b"".join(r.choice(parts) for _ in range(r.randrange(12)))
            continue
        body = b"x" * r.choice([0, 0, 1, 5, 300])
        lines = [b"%s %s HTTP/1.%d" % (r.choice([b"GET", b"POST", b"DELETE"]), r.choice([b"/", b"/health", b"/items?from=1&limit=2", b"/a?b?c"]), r.choice([1, 1, 1, 0]))]
        lines += r.sample([b"Host: x", b"Accept: */*", b"X-Empty:", b"connection: Close \t", b"Connection: Keep-Alive", b"Cookie: " + b"c" * r.choice([1, 100, 8100, 8200])], r.randrange(5))
        lines += [b"Content-Length: %d" % len(body)] * r.choice([1, 1, 1, 2]) if body or r.random() < 0.3 else []
        lines += [r.choice([b"Content-Length: 65537", b"Transfer-Encoding: chunked"])] if not body and r.random() < 0.05 else []
        data = bytearray(b"\r\n".join(lines) + b"\r\n\r\n" + body)
        for _ in range(r.choice([0, 0, 0, 1, 1, 2, 5])):
            at = r.randrange(len(data))
            data[at:at + r.choice([0, 1, 1, 3])] = r.choice([b"", bytes([r.randrange(256)]), r.choice(parts)])
        yield bytes(data[:r.randrange(len(data) + 1)] if r.random() < 0.3 else data)


def test_http(r, tmp):
    proof = subprocess.run([SAANRU, "check", str(ROOT / "benchmarks/real/http.snru"), "--lib", "--no-traps", "--require-proved", "--allow-effects", "none"], capture_output=True, text=True)
    check("http.snru is proved to stop for no input", (proof.returncode, "places that may stop with an error: 0" in proof.stdout + proof.stderr), (0, True))
    (Path(tmp) / "harness.snru").write_text(HARNESS)
    (Path(tmp) / "http.snru").write_text((ROOT / "benchmarks/real/http.snru").read_text())
    exe = str(Path(tmp) / "harness")
    subprocess.run([SAANRU, "build", str(Path(tmp) / "harness.snru"), "-o", exe], check=True, capture_output=True)
    cases = list(requests(r, 20000))
    file = Path(tmp) / "requests"
    with file.open("wb") as f:
        for data in cases:
            before = r.randbytes(r.randrange(4))
            f.write(len(data).to_bytes(4, "big") + bytes([len(before)]) + before + data)
    ran = subprocess.run([exe, str(file)], capture_output=True, text=True)
    check("http: runs to the end", (ran.returncode, ran.stderr), (0, ""))
    said = ran.stdout.splitlines()
    check("http: answers", len(said), len(cases))
    wrong = [(data, got, reference(data)) for data, got in zip(cases, said) if got != reference(data)]
    for data, got, want in wrong[:3]:
        check(f"http {data[:200]!r}", got, want)
    kinds = {s.split()[0] for s in said}
    check("http: the cases are of every kind", kinds, {"0", "1", "400", "413", "431", "501", "505"})
    return f"{len(cases)} requests, {sum(s[0] == '0' for s in said)} good"


# ---------------------------------------------------------------- programs that end


def versions(name, tmp):
    return bench.build(name, tmp, ["saanru", "c", "rust"])[0]


def run(command, path, *more):
    p = subprocess.run([*command, str(path), *more], capture_output=True, timeout=600)
    return p.returncode, p.stdout, p.stderr.decode(errors="replace")


def match_member(prefix, *matches):
    """A stored prefix followed by fixed-Huffman matches of controlled size and distance."""
    raw = bytearray()
    for start in range(0, len(prefix), 65535):
        part = prefix[start:start + 65535]
        raw += b"\0" + len(part).to_bytes(2, "little") + (65535 - len(part)).to_bytes(2, "little") + part
    bits = [1, 1, 0]  # final fixed-Huffman block

    def put(x, width, huffman=False):
        order = reversed(range(width)) if huffman else range(width)
        bits.extend((x >> i) & 1 for i in order)

    plain = bytearray(prefix)
    for distance, length in matches:
        if 3 <= length <= 10:
            put(length - 2, 7, huffman=True)  # symbols 257 through 264
        elif 15 <= length <= 18:
            put(11 + (length - 15) // 2, 7, huffman=True)  # symbols 267 and 268
            put((length - 15) % 2, 1)
        else:
            assert length == 258
            put(0xC5, 8, huffman=True)  # symbol 285
        extra = max(0, (distance - 1).bit_length() - 2)
        code = (distance - 1) >> extra
        put(code + 2 * extra, 5, huffman=True)
        put((distance - 1) & ((1 << extra) - 1), extra)
        if distance <= len(plain):  # An invalid match must fail before the CRC.
            for _ in range(length):
                plain.append(plain[-distance])
    put(0, 7, huffman=True)  # end of block
    for pos in range(0, len(bits), 8):
        raw.append(sum(b << i for i, b in enumerate(bits[pos:pos + 8])))
    return bytes.fromhex("1f8b08000000000000ff") + raw + zlib.crc32(plain).to_bytes(4, "little") + len(plain).to_bytes(4, "little")


def packed(r):
    """Data of many kinds, packed in every way that zlib knows."""
    text = (ROOT / "src/proof.rs").read_bytes()
    plains = [b"", b"a", b"ab" * 5, text[:70000], r.randbytes(70000), bytes(300000), text[:40000] + r.randbytes(40000) + text[:40000],
              b"".join(bytes([r.choice(b"abcdefgh")]) for _ in range(50000)), r.randbytes(32768) * 3, r.randbytes(32769) * 3]
    # Around the sizes at which output is written.
    plains += [text[:1000] * 1080 + text[:n] for n in (1048576 + 32768 - 1080000 + d for d in (-1, 0, 1, 257, 258))]
    for plain in plains:
        for level, strategy in ((6, zlib.Z_DEFAULT_STRATEGY), (r.choice([1, 9]), zlib.Z_DEFAULT_STRATEGY), (6, zlib.Z_FIXED), (6, zlib.Z_HUFFMAN_ONLY), (6, zlib.Z_RLE), (0, zlib.Z_DEFAULT_STRATEGY)):
            z = zlib.compressobj(level, zlib.DEFLATED, 31, r.choice([1, 8, 9]), strategy)
            yield plain, z.compress(plain) + z.flush()
    history = bytes(range(251)) * 131
    window = 32768
    flush_at = window + 1048576
    for distance, length, at in [(1, 258, 1), (2, 258, 2), (15, 17, 15),
                                 (16, 3, 16), (16, 15, 16), (16, 16, 16), (16, 17, 16),
                                 (17, 258, 17), (window, 258, window),
                                 (window, 258, flush_at - 1), (window, 3, flush_at + 1)]:
        data = match_member((history * (at // len(history) + 1))[:at], (distance, length))
        yield gzip.decompress(data), data
    named = io.BytesIO()
    with gzip.GzipFile("a name.txt", "wb", fileobj=named) as f:
        f.write(b"named")
    yield b"named" + text[:5000] + b"named", named.getvalue() + gzip.compress(text[:5000]) + named.getvalue()
    # Every optional part of the header.
    raw = zlib.compressobj(9, zlib.DEFLATED, -15)
    head = b"\x1f\x8b\x08\x1e\0\0\0\0\0\xff" + b"\x04\0wxyz" + b"name\0" + b"comment\0"
    yield b"header", head + (zlib.crc32(head) & 0xFFFF).to_bytes(2, "little") + raw.compress(b"header") + raw.flush() + zlib.crc32(b"header").to_bytes(4, "little") + (6).to_bytes(4, "little")


def test_gunzip(r, tmp):
    commands = versions("gunzip", tmp)
    evidence = Path(tmp) / "proofs.json"
    subprocess.run([SAANRU, "proofs", str(ROOT / "benchmarks/real/gunzip.snru"), "-o", str(evidence)], check=True, capture_output=True)
    functions = json.loads(evidence.read_text())["functions"]
    claims = next(f["obligations"] for f in functions if f["function"] == "copy_match")
    check("gunzip: match loop is proved", {o["status"] for o in claims}, {"proved"})
    check("gunzip: match reads and writes have proofs",
          {"buffer_get", "buffer_set"} <= {o.get("operation") for o in claims}, True)
    path = Path(tmp) / "file.gz"
    good = broken = noticed = 0
    for plain, data in packed(r):
        path.write_bytes(data)
        for name, command in commands.items():
            check(f"gunzip ({name}), {len(plain)} bytes", run(command, path), (0, plain, ""))
        good += 1
    # The first match produces three logical bytes. Its thirteen spare bytes
    # cannot make the second match's distance of twenty valid.
    path.write_bytes(match_member(bytes(range(16)), (16, 3), (20, 3)))
    result = run(commands["saanru"], path)
    check("gunzip: distance beyond history", result, (1, b"", "error: bad or missing data\n"))
    broken += 1
    noticed += result[0] == 1
    plain = (ROOT / "README.md").read_bytes()[:3000] + r.randbytes(200)
    whole = gzip.compress(plain, 6, mtime=0)
    cases = [whole[:n] for n in range(0, len(whole), 7)]
    for _ in range(150):
        data = bytearray(whole)
        for _ in range(r.choice([1, 1, 2, 10])):
            data[r.randrange(len(data))] = r.randrange(256)
        cases.append(bytes(data))
    # All of these are a program's own message, never an error of the language or a signal.
    for data in cases + [b"\x1f\x8b\x08\0\0\0\0\0\0\0" + r.randbytes(60) for _ in range(80)]:
        path.write_bytes(data)
        code, out, said = run(commands["saanru"], path)
        broken += 1
        noticed += code == 1
        if code == 1:
            check("gunzip: message", said.startswith("error: "), True)
        else:
            check("gunzip: a broken file that passes", (code, out, said), (0, plain, ""))
    check("gunzip: most broken files are noticed", noticed > broken * 0.9, True)
    return f"{good} files, {broken} broken ones, {'/'.join(commands)}"


def test_stations(r, tmp):
    commands = versions("stations", tmp)
    path = Path(tmp) / "stations.txt"
    names = ["Å", "é" * 40, "a", "ab", "b", "San José", "x" * 100, "日本", "-", "1.5"]
    texts = [
        "", "a;0.0\n", "a;-0.1\nb;99.9\na;0.1\n", "".join(f"r;{v}\n" for v in ("0.1", "0.2")), "".join(f"r;-{v}\n" for v in ("0.1", "0.2")), "r;-0.1\nr;0.0\n",
        "".join(f"{r.choice(names)};{r.choice(['', '-'])}{r.randrange(100)}.{r.randrange(10)}\n" for _ in range(3000)),
        "".join(f"{i}x;{i % 90}.5\n" for i in range(20000)),
    ]
    for text in texts:
        path.write_text(text, encoding="utf-8")
        want = subprocess.run([sys.executable, str(ROOT / "benchmarks/real/stations.py"), str(path)], capture_output=True, env=dict(os.environ, PYTHONUTF8="1")).stdout
        for name, command in commands.items():
            for threads in ("1", "2", "3", "8"):
                check(f"stations ({name}, {threads} threads), {text[:30]!r}", run(command, path, threads), (0, want, ""))
    # Longer than the pieces it is read in.
    bench.measurements(path, 300_000, r.randrange(1000))
    want = subprocess.run([sys.executable, str(ROOT / "benchmarks/real/stations.py"), str(path)], capture_output=True, env=dict(os.environ, PYTHONUTF8="1")).stdout
    for name, command in commands.items():
        for threads in ("1", "7"):
            check(f"stations ({name}, {threads} threads), long", run(command, path, threads), (0, want, ""))
    for text, place, why in ("a;1.0\nb\n", "read_lines", "out of bounds"), ("a;1.0\nb;2.0", "scan", "a line has no end"), ("".join(f"{i};1.0\n" for i in range(33000)), "find", "too many names"):
        path.write_text(text)
        code, _, said = run(commands["saanru"], path)
        check(f"stations: a broken file, {text[:20]!r}", (code, place in said, why in said), (2, True, True))
    return f"{len(texts) + 4} files, {'/'.join(commands)}"


# ---------------------------------------------------------------- the server


def exchange(port, data, parts=1, wait=0.0):
    """What the server sends for `data`, and whether it ends the connection."""
    out = b""
    with socket.create_connection(("127.0.0.1", port), timeout=5) as s:
        step = max(1, len(data) // parts)
        for i in range(0, len(data), step):
            s.sendall(data[i:i + step])
            time.sleep(wait)
        s.settimeout(0.3)
        try:
            while piece := s.recv(65536):
                out += piece
            return out, True
        except TimeoutError:
            return out, False


def status(port, data, **how):
    out, closed = exchange(port, data, **how)
    return int(out.split(b" ")[1]) if out else 0, closed


def children(pid):
    listed = subprocess.run(["ps", "-A", "-o", "pid=,ppid="], capture_output=True, text=True).stdout.split("\n")
    return [int(l.split()[0]) for l in listed if l.split()[1:] == [str(pid)]]


def test_server(r, tmp):
    exe = str(Path(tmp) / "server")
    made = subprocess.run([SAANRU, "build", str(ROOT / "benchmarks/real/server.snru"), "--link", "sqlite3", "-o", exe], capture_output=True, text=True)
    if made.returncode:
        check("server: builds", made.stderr, "")
        return "not built"
    port, base = bench.free_port(), os.path.join(tmp, "items.db")
    server = subprocess.Popen([exe, str(port), "3", base], stdout=subprocess.PIPE)
    try:
        while not bench.answers(port):
            if server.poll() is not None:
                check("server: starts", server.returncode, None)
                return "ended"
            time.sleep(0.01)
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=5)

        def ask(method, path, body=None):
            c.request(method, path, body if body is None or isinstance(body, bytes) else json.dumps(body))
            answer = c.getresponse()
            return answer.status, json.loads(answer.read())

        check("GET /health", ask("GET", "/health"), (200, {"ok": True}))
        names = ["Tea", 'Käse "alt" \\ / \t\n', "日本 🐍", "x" * 200, "\u0001ctl"]
        for i, name in enumerate(names):
            item = {"id": i + 1, "name": name, "price": i * 100}
            check(f"POST {name[:9]!r}", ask("POST", "/items", {"name": name, "price": i * 100}), (201, item))
            check(f"GET {name[:9]!r}", ask("GET", f"/items/{i + 1}"), (200, item))
        check("escapes", ask("POST", "/items", '{ "price" : 7 , "name" : "\\ud83d\\ude00é" }'.encode()), (201, {"id": 6, "name": "😀é", "price": 7}))
        check("list", [i["id"] for i in ask("GET", "/items?from=2&limit=3")[1]["items"]], [2, 3, 4])
        check("list: all", len(ask("GET", "/items")[1]["items"]), 6)
        check("list: none", ask("GET", "/items?from=99"), (200, {"items": []}))
        for path, want in {"/items/99": 404, "/items/x": 404, "/items/": 404, "/nothing": 404, "/items?limit=0": 400, "/items?limit=101": 400, "/items?limit": 400, "/items?limit=": 400,
                           "/items?from=-1": 400, "/items?&&from=1&": 200, "/items/1234567890123456789": 404}.items():
            check(path, ask("GET", path)[0], want)
        for body in [b"", b"{}", b"[]", b'{"name":"a"}', b'{"price":1}', b'{"name":"","price":1}', b'{"name":"a","price":-1}', b'{"name":"a","price":1.5}', b'{"name":"a","price":01}', b'{"name":"a","price":1}x',
                     b'{"name":"a","price":1,}', b'{"name":"a" "price":1}', b'{"name":1,"price":1}', b'{"name":"a\nb","price":1}', b'{"name":"\\ud800","price":1}', b'{"name":"\\u0000","price":1}',
                     b'{"name":"\xff","price":1}', b'{"name":"\xc0\x80","price":1}', b'{"name":"a","price":99999999999999999999}', b'{"name":"a","size":1,"price":1}', b'{"name":"a', b'{"name":"a\\',
                     b'{"name":"a\\u12', b"{", b'{"', b'{"name":"' + b"y" * 201 + b'","price":1}']:
            check(f"POST {body[:30]!r}", ask("POST", "/items", body)[0], 400)
        check("other methods", [ask("DELETE", "/items")[0], ask("POST", "/health", {})[0], ask("PUT", "/items/1", {})[0]], [405, 405, 405])
        # Bodies with a few bytes changed: a good answer or a message, and never less.
        good = json.dumps({"name": "Käse\n", "price": 1200}, ensure_ascii=False).encode()
        kinds = {}
        for _ in range(400):
            body = bytearray(good)
            for _ in range(r.randrange(1, 4)):
                body[r.randrange(len(body))] = r.choice(b'{}[]":,\\u0123e-. \n\xff\xc3')
            kind = ask("POST", "/items", bytes(body))[0]
            kinds[kind] = kinds.get(kind, 0) + 1
            try:
                item = json.loads(bytes(body))
                fine = isinstance(item, dict) and set(item) == {"name", "price"} and isinstance(item["name"], str) and type(item["price"]) is int and 0 <= item["price"] < 10**15
            except ValueError:
                fine = False
            if kind == 201 and not fine:
                check(f"POST {bytes(body)!r}", kind, 400)
        check("changed bodies", set(kinds), {201, 400})
        c.close()

        get = b"GET /health HTTP/1.1\r\nHost: x\r\n\r\n"
        out, closed = exchange(port, get * 50)
        check("fifty at once", (out.count(b'{"ok":true}'), closed), (50, False))
        out, closed = exchange(port, get * 3, parts=40, wait=0.002)
        check("in pieces", (out.count(b'{"ok":true}'), closed), (3, False))
        body = json.dumps({"name": "split", "price": 1}).encode()
        check("a body in pieces", status(port, b"POST /items HTTP/1.1\r\ncOnTent-LenGth:  %d \r\n\r\n%s" % (len(body), body), parts=20, wait=0.002), (201, False))
        for data, want in {
            b"GET /health HTTP/1.0\r\n\r\n": (200, True), b"GET /health HTTP/1.0\r\nConnection: Keep-Alive\r\n\r\n": (200, False), b"GET /health HTTP/1.1\r\nConnection: close\r\n\r\n": (200, True),
            b"hello\r\n\r\n": (400, True), b"GET /health\r\n\r\n": (400, True), b"GET /health HTTP/1.7\r\n\r\n": (505, True), b"GET /health HTTP/1.1\nHost: x\n\n": (400, True),
            b"POST /items HTTP/1.1\r\nContent-Length: 2\r\nContent-Length: 3\r\n\r\n{}": (400, True), b"POST /items HTTP/1.1\r\nContent-Length: 70000\r\n\r\n": (413, True),
            b"POST /items HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n": (501, True), b"GET /" + b"a" * 9000 + b" HTTP/1.1\r\n\r\n": (431, True), b"\x16\x03\x01\x02\x00\x01": (400, True),
        }.items():
            check(repr(data[:40]), status(port, data), want)
        # Workers that are killed are replaced, and the service goes on.
        workers = children(server.pid)
        check("workers", len(workers), 3)
        for pid in workers:
            os.kill(pid, signal.SIGKILL)
        limit = time.time() + 60
        while len(set(children(server.pid)) - set(workers)) < 3 and time.time() < limit:
            time.sleep(0.02)
        check("after all workers were killed", status(port, get), (200, False))
    finally:
        workers = children(server.pid)
        server.kill()
        server.wait()
    limit = time.time() + 60
    alive = workers
    while alive and time.time() < limit:
        time.sleep(0.05)
        listed = subprocess.run(["ps", "-A", "-o", "pid=,stat="], capture_output=True, text=True).stdout.split("\n")
        alive = [p for p in workers if any(l.split()[0] == str(p) and "Z" not in l for l in listed if l)]
    check("workers end after the first process", alive, [])
    return f"{sum(kinds.values())} changed bodies"


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("parts", nargs="*", metavar="part")
    ap.add_argument("--seed", type=int, default=1)
    args = ap.parse_args()
    for part in args.parts or ["http", "gunzip", "stations", "server"]:
        with tempfile.TemporaryDirectory(prefix="saanru-real-") as tmp:
            said = {"http": test_http, "gunzip": test_gunzip, "stations": test_stations, "server": test_server}[part](random.Random(args.seed), tmp)
        print(f"{part}: {said}")
    print("real programs:", f"{len(problems)} problems" if problems else "ok")
    return bool(problems)


if __name__ == "__main__":
    sys.exit(main())
