#!/usr/bin/env python3
"""Tests std::net, std::tls and std::http: against themselves, and against Python's sockets,
`ssl`, `http.client` and small servers written here. Everything is on 127.0.0.1, on ports that
the system picks.

usage: python3 -B tests/net_test.py [--short] [--runs N] [--seed S] [--cc-flags FLAGS] [--simulator DEVICE] [part ...]

The parts are sockets, server, failing, limits, files, random, client, tls, websocket, meeting, workers,
example, js and python; without one, all of them. --runs is the number of connections with random requests.
--short leaves out most of these, and all versions of OpenSSL but one.
`--cc-flags "-fsanitize=address,undefined"` builds the programs with these.
With --simulator the clients run on an iPhone of Xcode's simulator, which has to be on, and the servers here. The parts
client, tls and websocket have some.
"""
import argparse
import base64
import collections
import email.utils
import hashlib
import http.client
import http.server
import json
import os
import random
import re
import resource
import select
import shutil
import signal
import socket
import ssl
import struct
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import warnings

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SAANRU = os.path.join(ROOT, "target", "release", "saanru")
checks = failures = 0
TMP = ""
ARGS = None


def check(name, ok, detail=""):
    global checks, failures
    checks += 1
    if not ok:
        failures += 1
        print(f"FAIL: {name}" + (f"\n    {str(detail)[:1500]}" if detail != "" else ""), flush=True)
    return ok


def same(name, got, want):
    return check(name, got == want, f"want {want!r}\n    got  {got!r}")


built = {}


def build(path, phone=False):
    """Builds a program once, and gives where it is."""
    if (path, phone) not in built:
        out = os.path.join(TMP, os.path.splitext(os.path.basename(path))[0] + ("-phone" if phone else ""))
        flags = ["--cc-flags", ARGS.cc_flags] if ARGS.cc_flags else []
        if phone:
            flags += ["--target", "aarch64-apple-ios-sim" if os.uname().machine == "arm64" else "x86_64-apple-ios"]
        r = subprocess.run([SAANRU, "build", path, "-o", out, *flags], cwd=ROOT, capture_output=True, text=True)
        if r.returncode:
            sys.exit(f"error: {path} does not build\n{r.stdout}{r.stderr}")
        built[path, phone] = out
    return built[path, phone]


def sane(name, said):
    """What a sanitizer says goes to stderr."""
    if at := re.search(r"ERROR: \w+Sanitizer|: runtime error:", said):
        check(f"nothing for the sanitizer to say about {name}", False, said[at.start():])


class App:
    """A server that prints its port at the end of the first line. One that `keeps` memory until
    the end is not asked about leaks: Python does, and so does `std::task::attempt` with what a
    handler had in use that failed. The new process calls `first` before it is the server."""

    def __init__(self, *args, path="tests/net/app.snru", env=None, keeps=False, first=None):
        if keeps:
            env = {"ASAN_OPTIONS": "detect_leaks=0"}
        self.log = tempfile.TemporaryFile("w+", dir=TMP)
        self.process = subprocess.Popen([build(path), *args], cwd=ROOT, stdout=subprocess.PIPE, stderr=self.log, text=True, env={**os.environ, **(env or {})}, start_new_session=True, preexec_fn=first)
        line = self.process.stdout.readline()
        port = re.search(r"\d+$", line)
        if not port:
            raise RuntimeError(f"the server says {line!r}, {self.errors()}")
        self.port = int(port[0])

    def errors(self):
        self.log.seek(0)
        return self.log.read()

    def stop(self, sign=signal.SIGTERM, within=60):
        """Ends it, and gives its exit status and how long that took."""
        start = time.monotonic()
        self.process.send_signal(sign)
        try:
            self.process.wait(within)
        except subprocess.TimeoutExpired:
            return "it does not end", within
        return self.process.returncode, time.monotonic() - start

    def __enter__(self):
        return self

    def __exit__(self, *_):
        if self.process.poll() is None:
            self.stop()
        try:
            os.killpg(self.process.pid, signal.SIGKILL)
        except (ProcessLookupError, PermissionError):
            pass
        self.process.wait()
        self.process.stdout.close()
        sane("the server", self.errors())
        self.log.close()


def why_not(*args, path="tests/net/app.snru", env=None):
    """What a server says that cannot start."""
    r = subprocess.run([build(path), *args], cwd=ROOT, capture_output=True, text=True, timeout=120, env={**os.environ, **(env or {})})
    return r.stderr if r.returncode == 1 else f"exit status {r.returncode}: {r.stdout}{r.stderr}"


def connect(port, timeout=20):
    s = socket.create_connection(("127.0.0.1", port), timeout=timeout)
    s.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    return s


def rest(s):
    """All that comes until the end."""
    out = b""
    try:
        while piece := s.recv(65536):
            out += piece
    except (ConnectionResetError, TimeoutError):
        return out + b"<no end>"
    return out


def ask(port, data):
    """Sends bytes and then the end, and gives all that comes back."""
    with connect(port) as s:
        try:
            s.sendall(data)
            s.shutdown(socket.SHUT_WR)
        except OSError:
            pass
        return rest(s)


Answer = collections.namedtuple("Answer", "status headers body")


def answers(data, methods=()):
    """Reads answers one after the other, strictly. `methods` says what was asked, if not GET."""
    out = []
    at = 0
    while at < len(data):
        method = methods[len(out)] if len(out) < len(methods) else "GET"
        end = data.index(b"\r\n\r\n", at)
        lines = data[at:end].decode("latin1").split("\r\n")
        m = re.fullmatch(r"HTTP/1\.1 (\d\d\d) [^\r\n]+", lines[0])
        assert m, lines[0]
        headers = {}
        for line in lines[1:]:
            name, value = re.fullmatch(r"([A-Za-z0-9-]+): (.*)", line).groups()
            headers.setdefault(name.lower(), []).append(value)
        at = end + 4
        status = int(m[1])
        if status == 100:
            continue
        body = b""
        if method == "HEAD" or status in (204, 304):
            pass
        elif "transfer-encoding" in headers:
            assert headers["transfer-encoding"] == ["chunked"] and "content-length" not in headers
            size = 1
            while size:
                stop = data.index(b"\r\n", at)
                size = int(data[at:stop], 16)
                body += data[stop + 2:stop + 2 + size]
                at = stop + 2 + size + 2
                assert data[at - 2:at] == b"\r\n"
        else:
            assert len(headers["content-length"]) == 1
            size = int(headers["content-length"][0])
            body = data[at:at + size]
            assert len(body) == size, "a body is cut off"
            at += size
        out.append(Answer(status, headers, body))
    return out


def one(port, data):
    got = answers(ask(port, data), [data.split(b" ")[0].decode("latin1")])
    assert len(got) == 1, got
    return got[0]


# ---------------------------------------------------------------- sockets


def part_sockets():
    flags = [] if not ARGS.cc_flags else None
    if flags is None:
        return  # `saanru test` takes no flags for the C compiler.
    r = subprocess.run([SAANRU, "test", os.path.join(ROOT, "tests/net/sockets.snru")], capture_output=True, text=True, cwd=ROOT)
    check("std::net with itself", r.returncode == 0 and " 0 failed" in r.stdout, r.stdout + r.stderr)


# ---------------------------------------------------------------- the server

HELLO = b"GET /hello HTTP/1.1\r\nHost: x\r\n\r\n"


def get(path, *headers, version="1.1", method="GET", body=b""):
    host = ["Host: x"] if version == "1.1" and not any(h.lower().startswith("host") for h in headers) else []
    return "\r\n".join([f"{method} {path} HTTP/{version}", *host, *headers]).encode("latin1") + b"\r\n\r\n" + body


def part_server():
    with App() as app:
        p = app.port
        r = one(p, HELLO)
        same("an answer", (r.status, r.body, r.headers["content-type"], r.headers["content-length"]), (200, b"hello", ["text/plain; charset=utf-8"], ["5"]))
        date = r.headers["date"][0]
        check("the date", re.fullmatch(r"[A-Z][a-z]{2}, \d\d [A-Z][a-z]{2} \d{4} \d\d:\d\d:\d\d GMT", date) and abs(time.time() - email.utils.parsedate_to_datetime(date).timestamp()) < 3, date)

        c = http.client.HTTPConnection("127.0.0.1", p, timeout=10)
        first = None
        for i in range(50):
            c.request("POST" if i % 2 else "GET", f"/tell?n={i}", body=b"x" * i if i % 2 else None)
            a = c.getresponse()
            text = a.read()
            first = first or c.sock
            if not check("http.client, one connection", a.status == 200 and text.startswith(b"POST" if i % 2 else b"GET") and c.sock is first, text):
                break
        c.close()

        got = answers(ask(p, b"".join(get(f"/param/{i}/x/y") for i in range(500))))
        same("500 requests at once", [g.body for g in got], [b"%d|y" % i for i in range(500)])

        def body(path, *headers, **more):
            return one(p, get(path, *headers, **more)).body.decode()

        same("text before a parameter", body("/param/a/x/fixed"), "fixed")
        same("parameters with escapes", body("/param/a%2Fb/x/%C3%A9%20"), "a/b|\u00e9 ")
        same("the rest of a path", [body("/rest/"), body("/rest/a/b%20c/")], ["rest ", "rest a/b c/"])
        same("a query", body("/query?x=0&b%20c=1&a=%41+b&a=2"), "[A b] [1]")
        same("a query with nothing in it", [body("/query"), body("/query?"), body("/query?a"), body("/query?a=&&=")], ["nothing nothing", "nothing nothing", "[] nothing", "[] nothing"])
        same("an escape without digits stays", body("/query?a=100%"), "[100%] nothing")
        same("a form", body("/form", "Content-Length: 11", method="POST", body=b"b=2+3&a=%26"), "[&] [2 3]")
        r = one(p, get("/cookie", "Cookie: b=x=y; a=1"))
        same("cookies", (r.body, r.headers["set-cookie"]), (b"[1] [x=y]", ["seen=1; Path=/; HttpOnly; SameSite=Lax"]))
        same("a URL with a host", body("http://X/query?a=1"), "[1] nothing")
        same("a URL without a path", one(p, get("http://x")).status, 404)
        check("who asks", re.fullmatch(r"127\.0\.0\.1:\d+ plain", body("/peer")), body("/peer"))

        r = one(p, get("/hello", method="DELETE"))
        same("a method without a route", (r.status, r.headers["allow"]), (405, ["GET, HEAD, OPTIONS"]))
        r = one(p, get("/hello", method="OPTIONS"))
        same("OPTIONS", (r.status, r.headers["allow"], r.body, r.headers.get("content-length")), (204, ["GET, HEAD, OPTIONS"], b"", None))
        same("no route", [one(p, get(x)).status for x in ("/", "/hell", "/hello/", "/hello2", "/HELLO", "/param//x/y", "/param/a/x")], [404] * 7)
        same("small letters make another method", one(p, get("/hello", method="get")).status, 405)
        r = one(p, get("/old"))
        same("a redirect", (r.status, r.headers["location"], r.body), (302, ["/hello"], b""))

        got = answers(ask(p, get("/hello", method="HEAD") + get("/large/64000", method="HEAD") + get("/parts/3", method="HEAD") + HELLO), ["HEAD"] * 3)
        same("HEAD", [(g.status, g.headers.get("content-length"), g.body) for g in got], [(200, ["5"], b""), (200, ["64000"], b""), (200, None, b""), (200, ["5"], b"hello")])

        # Keeping the connection, and not.
        def ends(data):
            with connect(p) as s:
                s.sendall(data)
                s.settimeout(0.3)
                try:
                    while s.recv(65536):
                        pass
                    return True
                except TimeoutError:
                    return False

        kinds = (HELLO, get("/hello", "Connection: close"), get("/hello", "Connection: Keep-Alive, Close"), get("/hello", version="1.0"), get("/hello", "Connection: keep-alive", version="1.0"), get("/bye"))
        same("who ends the connection", [ends(x) for x in kinds], [False, True, True, True, False, True])
        same("HTTP/1.0 hears that it is kept", one(p, get("/hello", "Connection: keep-alive", version="1.0")).headers["connection"], ["keep-alive"])
        same("a handler that ends it", one(p, get("/bye")).headers["connection"], ["close"])
        same("nothing after the last request", len(answers(ask(p, get("/hello", "Connection: close") + HELLO))), 1)

        # Bodies.
        def told(*headers, body=b""):
            return one(p, get("/tell", *headers, method="POST", body=body)).body.split(b"\n\n", 1)[1]

        same("a body", told("Content-Length: 5", body=b"a\0b\r\n"), b"a\0b\r\n")
        same("no body", told("Content-Length: 0"), b"")
        same("chunks", told("Transfer-Encoding: chunked", body=b"5\r\nhello\r\n1;name=value\r\n \r\n00B\r\nsome\r\nworld\r\n0\r\n\r\n"), b"hello some\r\nworld")
        same("chunks with trailers", told("Transfer-Encoding: Chunked", body=b"5\r\nhello\r\n0\r\nX-Sum: 1\r\nY:\r\n\r\n"), b"hello")
        got = answers(ask(p, get("/tell", "Transfer-Encoding: chunked", method="POST", body=b"3\r\nabc\r\n0\r\n\r\n") * 3 + HELLO))
        same("chunks and then more requests", [g.body[-5:] for g in got], [b"\n\nabc"] * 3 + [b"hello"])
        big = random.Random(1).randbytes(1_048_576)
        check("a large body", told("Content-Length: 1048576", body=big) == big)
        chunked = b"".join(b"%x\r\n%s\r\n" % (len(part), part) for part in (big[i:i + 1000] for i in range(0, len(big), 1000))) + b"0\r\n\r\n"
        check("a large body in chunks", told("Transfer-Encoding: chunked", body=chunked) == big)
        with connect(p) as s:
            for piece in [b"POST /tell HTTP/1.1\r\nHost: x\r\nTransfer-Enc", b"oding: chunked\r", b"\n\r\n1", b"\r\na\r", b"\n2\r\nbc\r\n0", b"\r\n", b"\r", b"\n"]:
                s.sendall(piece)
                time.sleep(0.02)
            s.shutdown(socket.SHUT_WR)
            same("a request in pieces", answers(rest(s))[0].body[-4:], b"\nabc")
        for size in (1 << 14, (1 << 14) + 16, 1 << 20, 48_000_000):
            check(f"an answer of {size} bytes", one(p, get(f"/large/{size}")).body == b"0123456789abcdef" * (size // 16))
        with connect(p) as s:
            s.sendall(get("/large/32000000") * 2 + HELLO)
            time.sleep(0.3)
            s.shutdown(socket.SHUT_WR)
            same("a client that reads late", [len(g.body) for g in answers(rest(s))], [32_000_000, 32_000_000, 5])

        # `Expect: 100-continue`.
        with connect(p) as s:
            s.sendall(get("/tell", "Expect: 100-continue", "Content-Length: 3", method="POST"))
            same("the client may go on", s.recv(1000), b"HTTP/1.1 100 Continue\r\n\r\n")
            s.sendall(b"abc")
            s.shutdown(socket.SHUT_WR)
            same("and then it is answered", answers(rest(s))[0].body[-3:], b"abc")
        same("a body that is too large is refused before it is sent", one(p, get("/tell", "Expect: 100-continue", "Content-Length: 3000000", method="POST")).status, 413)
        got = ask(p, get("/tell", "Expect: 100-continue", "Content-Length: 3", method="POST", body=b"abc"))
        check("nobody waits when the body is there", got.startswith(b"HTTP/1.1 200"), got)

        # Streams.
        r = one(p, get("/parts/1000"))
        same("a stream", (r.headers["transfer-encoding"], r.body), (["chunked"], b"".join(b"part %d\n" % i for i in range(1000))))
        got = answers(ask(p, get("/parts/2") + HELLO))
        same("a stream and the next request", [g.body for g in got], [b"part 0\npart 1\n", b"hello"])
        data = ask(p, get("/parts/2", version="1.0"))
        check("a stream for HTTP/1.0 ends with the connection", data.endswith(b"\r\n\r\npart 0\npart 1\n") and b"chunked" not in data, data)
        r = one(p, get("/events"))
        same("events", (r.headers["content-type"], r.headers["cache-control"], r.body), (["text/event-stream"], ["no-cache"], b"event: tick\ndata: 1\n\ndata: two\ndata: lines\n\n"))
        with connect(p) as s:
            s.sendall(get("/parts/100000000"))
            s.recv(1000)
        same("a client that leaves in the middle", one(p, HELLO).status, 200)

        # Side by side.
        start = time.monotonic()
        crowd = [connect(p) for _ in range(300)]
        for s in crowd:
            s.sendall(get("/sleep/300"))
        same("a handler that waits keeps nobody else", one(p, HELLO).body, b"hello")
        for s in crowd:
            s.shutdown(socket.SHUT_WR)
        good = sum(answers(rest(s))[0].body == b"slept" for s in crowd)
        took = time.monotonic() - start
        check("300 that wait at once", good == 300 and took < 5, (good, took))
        for s in crowd:
            s.close()

        choice = random.Random(2).choice
        for _ in range(300):
            s = connect(p)
            s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            s.sendall(choice([b"GET", HELLO, get("/large/16000000"), get("/parts/1000"), get("/tell", "Content-Length: 10", method="POST")]))
            s.close()
        same("after 300 clients that broke off", one(p, HELLO).body, b"hello")
        same("it ends when it is told to", app.stop()[0], 0)


def part_failing():
    """Handlers that end with a run-time error."""
    with App(keeps=True) as app:
        p = app.port
        got = answers(ask(p, get("/fail") + HELLO))
        same("a handler that fails, and the next request", [(g.status, g.body) for g in got], [(500, b"500 Internal Server Error\n"), (200, b"hello")])
        check("the error is printed with its place", re.search(r"error: GET /fail: bounds in `.*`: index 3 out of bounds for Vec of length 0 \(.*app\.snru:\d+\)", app.errors()), app.errors())
        same("a value with a line end is refused", [one(p, get("/inject?v=" + v)).status for v in ("ok", "a%0d%0aX:1", "a%0ab", "a%00b")], [200, 500, 500, 500])
        data = ask(p, get("/half"))
        check("a stream that fails has no end", data.endswith(b"4\r\none\n\r\n") and "in the middle" in app.errors(), data)
        check("one for HTTP/1.0 breaks off", ask(p, get("/half", version="1.0")).endswith(b"<no end>"))
        w = WebSocket(p)
        w.send(1, b"fail")
        same("the function of a WebSocket that fails", w.end(), 1011)
        check("and what it said", "asked to fail" in app.errors(), app.errors())
        # The task that it started uses its variables, and has to stop before they are gone.
        for _ in range(20):
            same("a handler that fails while its tasks wait", one(p, get("/orphans")).status, 500)
        same("nothing of them goes on", (one(p, get("/orphans?seen=1")).body, app.stop()[0]), (b"0", 0))


# ---------------------------------------------------------------- what is refused


def part_limits():
    with App("line=200", "head=400", "fields=10", "body=1000", "head_ms=500", "body_ms=600", "idle_ms=700", "write_ms=500") as app:
        p = app.port

        def refused(name, data, want):
            try:
                got = answers(ask(p, data))
                same(name, [(g.status, g.headers["connection"]) for g in got], [(want, ["close"])])
            except (AssertionError, ValueError, KeyError) as e:
                check(name, False, repr(e))

        def post(*headers, body=b""):
            # What is smuggled past a proxy would be the second request.
            return get("/tell", *headers, method="POST", body=body) + HELLO

        for name, data in {
            "two lengths": post("Content-Length: 3", "Content-Length: 4", body=b"abc"),
            "the same length twice": post("Content-Length: 3", "Content-Length: 3", body=b"abc"),
            "a list of lengths": post("Content-Length: 3, 3", body=b"abc"),
            "a length with a sign": post("Content-Length: +3", body=b"abc"),
            "a length below 0": post("Content-Length: -3", body=b"abc"),
            "a length in hexadecimal": post("Content-Length: 0x3", body=b"abc"),
            "a length with a space in it": post("Content-Length: 1 0", body=b"abc"),
            "no length in the header": post("Content-Length:", body=b"abc"),
            "a length that no number holds": post("Content-Length: 99999999999999999999", body=b"abc"),
            "a length and chunks": post("Content-Length: 3", "Transfer-Encoding: chunked", body=b"0\r\n\r\n"),
            "chunks and a length": post("Transfer-Encoding: chunked", "Content-Length: 3", body=b"0\r\n\r\n"),
            "chunks twice": post("Transfer-Encoding: chunked", "Transfer-Encoding: chunked", body=b"0\r\n\r\n"),
            "chunks for HTTP/1.0": get("/tell", "Transfer-Encoding: chunked", version="1.0", method="POST", body=b"0\r\n\r\n"),
            "a line that goes on": get("/hello", "X-A: 1\r\n  2"),
            "a line that goes on with a tab": get("/hello", "X-A: 1\r\n\t2"),
            "a space before the colon": post("Content-Length : 3", body=b"abc"),
            "a tab before the colon": get("/hello", "X-A\t: 1"),
            "a space before the name": get("/hello", " X-A: 1"),
            "no colon": get("/hello", "X-A"),
            "no name": get("/hello", ": 1"),
            "a name with a bracket": get("/hello", "X(A): 1"),
            "a name that is no ASCII": get("/hello", "X-\xe9: 1"),
            "a zero in a value": get("/hello", "X-A: a\0b"),
            "a carriage return in a value": get("/hello", "X-A: a\rb"),
            "a bare line feed after a field": b"GET /hello HTTP/1.1\r\nHost: x\nX-A: 1\r\n\r\n",
            "a bare line feed after the first line": b"GET /hello HTTP/1.1\nHost: x\r\n\r\n",
            "only line feeds": b"GET /hello HTTP/1.1\nHost: x\n\n",
            "a line feed at the end of the head": b"GET /hello HTTP/1.1\r\nHost: x\r\n\n",
            "no host": b"GET /hello HTTP/1.1\r\n\r\n",
            "two hosts": get("/hello", "Host: x", "Host: x"),
            "a host with a space": get("/hello", "Host: a b"),
            "a host with a path": get("/hello", "Host: a/b"),
            "another host in the URL": get("http://y/hello"),
            "two spaces": b"GET  /hello HTTP/1.1\r\nHost: x\r\n\r\n",
            "a space at the end of the line": b"GET /hello HTTP/1.1 \r\nHost: x\r\n\r\n",
            "a tab in the first line": b"GET\t/hello HTTP/1.1\r\nHost: x\r\n\r\n",
            "no version": b"GET /hello\r\nHost: x\r\n\r\n",
            "small letters in the version": b"GET /hello http/1.1\r\nHost: x\r\n\r\n",
            "a path without a slash": get("hello"),
            "another scheme": get("ftp://x/hello"),
            "a target with a fragment": get("/hello#a"),
            "a target that is no ASCII": get("/hell\xf6"),
            "a star for GET": get("*"),
            "an escape without digits in the path": get("/hello%2"),
            "an escape of a zero in the path": get("/hello%00"),
            "CONNECT": get("example.com:443", method="CONNECT"),
            "not HTTP at all": b"\x16\x03\x01\x02\x00\x01\x00\x01\xfc\x03\x03" + b"a" * 50 + b"\r\n\r\n",
            "a chunk without a size": post("Transfer-Encoding: chunked", body=b"\r\nabc\r\n0\r\n\r\n"),
            "a chunk with a sign": post("Transfer-Encoding: chunked", body=b"+3\r\nabc\r\n0\r\n\r\n"),
            "a chunk with 0x": post("Transfer-Encoding: chunked", body=b"0x3\r\nabc\r\n0\r\n\r\n"),
            "a chunk with a space": post("Transfer-Encoding: chunked", body=b"3 \r\nabc\r\n0\r\n\r\n"),
            "a chunk that is longer than it says": post("Transfer-Encoding: chunked", body=b"3\r\nabcd\r\n0\r\n\r\n"),
            "a chunk with a line feed": post("Transfer-Encoding: chunked", body=b"3\nabc\r\n0\r\n\r\n"),
            "a chunk that ends in a line feed": post("Transfer-Encoding: chunked", body=b"3\r\nabc\n0\r\n\r\n"),
            "a line feed in an extension": post("Transfer-Encoding: chunked", body=b"3;a\nb\r\nabc\r\n0\r\n\r\n"),
            "a long line before a chunk": post("Transfer-Encoding: chunked", body=b"1;" + b"a" * 300 + b"\r\na\r\n0\r\n\r\n"),
            "a bad trailer": post("Transfer-Encoding: chunked", body=b"0\r\nX A: 1\r\n\r\n"),
        }.items():
            refused(name, data, 400)
        refused("another encoding", post("Transfer-Encoding: gzip", body=b"abc"), 501)
        refused("two encodings", post("Transfer-Encoding: gzip, chunked", body=b"0\r\n\r\n"), 501)
        refused("something else to expect", post("Expect: tea", "Content-Length: 0"), 417)
        refused("HTTP/2", b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n", 505)
        refused("HTTP/1.2", get("/hello", version="1.2"), 505)
        refused("a long first line", get("/hello?" + "a" * 300), 414)
        refused("a long method", b"G" * 300 + b" / HTTP/1.1\r\nHost: x\r\n\r\n", 414)
        refused("a first line without end", b"GET /" + b"a" * 5000, 414)
        refused("a long value", get("/hello", "X-A: " + "a" * 500), 431)
        refused("a head without end", get("/hello", "X-A: 1")[:-2] + b"X-B: " + b"a" * 9000, 431)
        refused("many fields", get("/hello", *[f"X-{i}: 1" for i in range(12)]), 431)
        same("not too many", one(p, get("/hello", *[f"X-{i}: 1" for i in range(9)])).status, 200)
        refused("a large body", post("Content-Length: 1001", body=b"a" * 1001), 413)
        same("a body that just fits", one(p, get("/tell", "Content-Length: 1000", method="POST", body=b"a" * 1000)).status, 200)
        refused("large chunks", post("Transfer-Encoding: chunked", body=b"1f4\r\n" + b"a" * 500 + b"\r\n1f5\r\n" + b"a" * 501 + b"\r\n0\r\n\r\n"), 413)
        refused("a chunk that no number holds", post("Transfer-Encoding: chunked", body=b"ffffffffffffffffff\r\n"), 413)
        same("one empty line before a request is let through", one(p, b"\r\n" + HELLO).status, 200)
        got = answers(ask(p, HELLO + post("Content-Length: 1", "Content-Length: 2")))
        same("what came before a bad request is answered", [g.status for g in got], [200, 400])

        # Time.
        def timed(first, then=b"", every=0.05):
            with connect(p) as s:
                start = time.monotonic()
                s.sendall(first)
                out = b""
                while time.monotonic() - start < 5:
                    ready, _, _ = select.select([s], [], [], every)
                    try:
                        if ready:
                            piece = s.recv(65536)
                            if not piece:
                                break
                            out += piece
                        elif then:
                            s.send(then)
                    except OSError:
                        break
                return out[:12].decode(), time.monotonic() - start

        slack = 6 if ARGS.cc_flags else 1.2
        for name, first, then, line, least in (
            ("half a head", b"GET /hello HTTP/1.1\r\n", b"", "HTTP/1.1 408", 0.45),
            ("a head that drips", b"GET /hello HTTP/1.1\r\n", b"X", "HTTP/1.1 408", 0.45),
            ("half a body", get("/tell", "Content-Length: 100", method="POST", body=b"abc"), b"", "HTTP/1.1 408", 0.55),
            ("a body that drips", get("/tell", "Content-Length: 1000", method="POST"), b"a", "HTTP/1.1 408", 0.55),
            ("chunks that drip", get("/tell", "Transfer-Encoding: chunked", method="POST"), b"1\r\na\r\n", "HTTP/1.1 408", 0.55),
            ("nothing at all", b"", b"", "", 0.65),
            ("nothing after a request", HELLO, b"", "HTTP/1.1 200", 0.65),
        ):
            said, took = timed(first, then)
            check(f"{name} ends in time", said == line and least <= took <= least + slack, (said, took))

        with connect(p) as s:
            s.sendall(get("/large/96000000"))
            time.sleep(1.5)
            s.settimeout(5)
            n = len(rest(s))
        check("a client that takes nothing is given up", n < 50_000_000, n)

    # More connections than there may be wait for a place.
    with App("open=5") as app:
        p = app.port
        crowd = [connect(p) for _ in range(5)]
        with connect(p) as late:
            late.sendall(HELLO)
            late.settimeout(0.2)
            try:
                check("one more has to wait", False, late.recv(100))
            except TimeoutError:
                check("one more has to wait", True)
            crowd.pop().close()
            late.settimeout(20)
            check("and gets its turn", late.recv(100).startswith(b"HTTP/1.1 200"))
        for s in crowd:
            s.close()
        same("after all that", one(p, HELLO).body, b"hello")


# ---------------------------------------------------------------- files


def part_files():
    folder = os.path.join(TMP, "public")
    os.makedirs(os.path.join(folder, "sub"))
    os.makedirs(os.path.join(TMP, "public-other"))
    os.mkfifo(os.path.join(folder, "pipe"))
    page = b"<p>" + bytes(range(256)) * 40
    files = {"index.html": b"home", "a b.txt": b"space", "page.html": page, "sub/index.html": b"sub", "empty.css": b"", ".env": b"secret", "big.bin": page * 500, "../secret.txt": b"secret", "../public-other/x.txt": b"secret"}
    for name, text in files.items():
        with open(os.path.join(folder, name), "wb") as f:
            f.write(text)
    os.symlink("../secret.txt", os.path.join(folder, "out.txt"))
    os.symlink("../public-other", os.path.join(folder, "outside"))
    os.symlink("page.html", os.path.join(folder, "in.html"))
    with App("folder=" + folder) as app:
        p = app.port

        def file(path, *headers, **more):
            return one(p, get("/files" + path, *headers, **more))

        time.sleep(0.05)  # a file that changed just now has no mark that lasts
        r = file("/page.html")
        same("a file", (r.status, r.body == page, r.headers["content-type"], r.headers["accept-ranges"]), (200, True, ["text/html; charset=utf-8"], ["bytes"]))
        mark, date = r.headers["etag"][0], r.headers["last-modified"][0]
        check("a large file", file("/big.bin").body == page * 500)
        same("an empty file", (file("/empty.css").body, file("/empty.css").headers["content-type"]), (b"", ["text/css; charset=utf-8"]))
        same("a name with a space", file("/a%20b.txt").body, b"space")
        same("a page for a folder", [file("/").body, file("/sub/").body], [b"home", b"sub"])
        r = file("/sub?x=1")
        same("a folder without its slash", (r.status, r.headers["location"]), (301, ["/files/sub/"]))
        check("a link within the folder", file("/in.html").body == page)
        for path in ("/../secret.txt", "/%2e%2e/secret.txt", "/..%2fsecret.txt", "/sub/../../secret.txt", "/sub/%2e%2e/page.html", "//etc/passwd", "/%2Fetc/passwd", "/..", "/.", "/.env", "/%2eenv", "/..%5csecret.txt", "/out.txt", "/outside/x.txt", "/../public-other/x.txt", "/pipe", "/none", "/page.html/", "/page.html/x", "", "/sub//index.html"):
            r = file(path)
            check(f"no way to `{path}`", r.status == 404 and b"secret" not in r.body, r)
        same("a zero in a name", file("/page.html%00.txt").status, 400)
        same("known by its mark", [file("/page.html", h).status for h in (f"If-None-Match: {mark}", f'If-None-Match: "x", W/{mark}', "If-None-Match: *", 'If-None-Match: "x"')], [304, 304, 304, 200])
        r = file("/page.html", f"If-None-Match: {mark}")
        same("a 304 says what it is about", (r.headers["etag"], r.body, "content-length" in r.headers), ([mark], b"", False))
        same("known by its date", [file("/page.html", "If-Modified-Since: " + d).status for d in (date, "Fri, 01 Jan 2100 00:00:00 GMT", "Mon, 01 Jan 2001 00:00:00 GMT", "yesterday")], [304, 304, 200, 200])
        same("the mark counts more than the date", file("/page.html", 'If-None-Match: "x"', "If-Modified-Since: " + date).status, 200)
        size = len(page)
        for asked, start, end in (("0-9", 0, 10), ("10-10", 10, 11), ("100-", 100, size), ("-7", size - 7, size), (f"5-{size * 9}", 5, size), (f"-{size * 9}", 0, size), (f"{size - 1}-", size - 1, size)):
            r = file("/page.html", "Range: bytes=" + asked)
            same(f"bytes={asked}", (r.status, r.body == page[start:end], r.headers.get("content-range")), (206, True, [f"bytes {start}-{end - 1}/{size}"]))
        for asked in (f"{size}-", "-0", "99999999-100000000"):
            r = file("/page.html", "Range: bytes=" + asked)
            same(f"bytes={asked}", (r.status, r.headers.get("content-range")), (416, [f"bytes */{size}"]))
        for asked in ("bytes=5-4", "bytes=0-1,4-5", "bytes=a-b", "bytes=-", "lines=0-1", "bytes=", "bytes=0-99999999999999999999"):
            same(f"a range `{asked}` is let be", file("/page.html", "Range: " + asked).status, 200)
        same("the rest of the same file", [file("/page.html", "Range: bytes=0-1", "If-Range: " + x).status for x in (mark, date, '"x"')], [206, 206, 200])
        got = answers(ask(p, get("/files/page.html", method="HEAD") + get("/files/big.bin") + HELLO), ["HEAD"])
        same("files between other requests", [(g.status, len(g.body)) for g in got], [(200, 0), (200, size * 500), (200, 5)])
        same("HEAD says how large it is", got[0].headers["content-length"], [str(size)])
        with open(os.path.join(ROOT, "tests/net/app.snru"), "rb") as f:
            check("one file by its path", one(p, get("/file")).body == f.read())
        same("one that is not there", one(p, get("/nofile")).status, 404)
        page_of_browser(folder, file)
        with connect(p) as s:
            s.sendall(get("/files/big.bin"))
            s.recv(10)
        same("a client that leaves in the middle of a file", one(p, HELLO).status, 200)
    why = why_not(f"folder={folder}/none")
    check("a folder that is not there", "cannot serve the folder" in why and "No such file" in why, why)


def page_of_browser(folder, file):
    """The files that `saanru build --target web` makes: their types, what lies there compressed, and what caches may do."""
    def put(name, data, age=0):
        with open(os.path.join(folder, name), "wb") as f:
            f.write(data)
        t = time.time() - age
        os.utime(os.path.join(folder, name), (t, t))

    def said(r):
        return r.status, r.body, r.headers.get("content-encoding"), r.headers["content-type"]

    br, gz = ["Accept-Encoding: gzip, deflate, br, zstd"], ["Accept-Encoding: gzip"]
    wasm, script = ["application/wasm"], ["text/javascript; charset=utf-8"]
    put("app.wasm", b"\0asm" * 100, 50)
    put("app.wasm.br", b"small br", 50)
    put("app.wasm.gz", b"small gz", 50)
    put("app.js", b"script", 50)
    put("app.js.gz", b"old script", 60)
    put("x.png", b"picture")
    put("x.png.gz", b"smaller")
    time.sleep(0.05)
    same("a module as it is", said(file("/app.wasm")), (200, b"\0asm" * 100, None, wasm))
    same("compressed", [said(file("/app.wasm", *how)) for how in (br, gz)], [(200, b"small br", ["br"], wasm), (200, b"small gz", ["gzip"], wasm)])
    for how, body in (("br;q=0, gzip;q=0.5", b"small gz"), ("br;q=0.000, gzip; q=0.0", b""), ("*", b"small br"), ("*;q=0", b""), ("identity", b""), ("GZIP", b"small gz"), ("gzip;q=1.0, *;q=0", b"small gz"), ("brr, xgzip", b""), ("", b"")):
        same(f"asked with `{how}`", file("/app.wasm", "Accept-Encoding: " + how).body, body or b"\0asm" * 100)
    same("one that is older is of another file", said(file("/app.js", *br)), (200, b"script", None, script))
    same("nothing that is compressed already", said(file("/x.png", *br)), (200, b"picture", None, ["image/png"]))
    same("a part is one of the file itself", said(file("/app.wasm", *br, "Range: bytes=1-3"))[:3], (206, b"asm", None))
    r = file("/app.wasm", *br)
    same("each way has a mark of its own", len({file("/app.wasm", *how).headers["etag"][0] for how in (br, gz, [])}), 3)
    same("known by it", [file("/app.wasm", *how, "If-None-Match: " + r.headers["etag"][0]).status for how in (br, gz)], [304, 200])
    r = file("/app.wasm", *br, "If-None-Match: " + r.headers["etag"][0])
    same("what a cache has to know", (r.headers.get("vary"), r.headers.get("cache-control")), (["Accept-Encoding"], ["no-cache"]))
    same("HEAD says the same", file("/app.wasm", *br, method="HEAD").headers["content-length"], ["8"])
    # The same length and the same date, as a container or an archive makes them.
    before = file("/app.js").headers
    put("app.js", b"SCRIPT", 50)
    t = os.stat(os.path.join(folder, "app.wasm"))
    os.utime(os.path.join(folder, "app.js"), ns=(t.st_mtime_ns, t.st_mtime_ns))
    one_mark = file("/app.js").headers["etag"]
    put("app.js", b"Script", 50)
    os.utime(os.path.join(folder, "app.js"), ns=(t.st_mtime_ns, t.st_mtime_ns))
    r = file("/app.js", "If-None-Match: " + one_mark[0])
    same("another file with the same date and length", (r.status, r.body), (200, b"Script"))
    check("and another one before", before["etag"] != one_mark)
    # The clock of a file system goes in steps, and two changes can be in one.
    old = 0
    for i in range(300):
        put("app.js", b"%06d" % i, 50)
        mark = file("/app.js").headers["etag"][0]
        put("app.js", b"%06d" % (i + 500), 50)
        old += file("/app.js", "If-None-Match: " + mark).status != 200
    same("changes right after an answer", old, 0)
    time.sleep(0.05)
    mark = file("/app.js").headers["etag"][0]
    same("known again when it rests", file("/app.js", "If-None-Match: " + mark).status, 304)
    os.symlink("../secret.txt", os.path.join(folder, "sub/index.html.br"))
    same("a compressed one that leads out of the folder", file("/sub/", *br).body, b"sub")


# ---------------------------------------------------------------- random requests

TOKEN = rb"[!#$%&'*+\-.^_`|~0-9A-Za-z]+"
LIMITS = {"line": 300, "head": 600, "fields": 12, "body": 500}


def reference_head(head):
    """Reads one head, which ends in its empty line. Gives a dictionary, or the statuses that
    fit what is wrong with it."""
    wrong = set()
    line, _, lines = head.partition(b"\r\n")
    if len(line) > LIMITS["line"]:
        wrong.add(414)
    if len(lines) > LIMITS["head"]:
        wrong.add(431)
    if b"\n" in head.replace(b"\r\n", b"") or b"\r" in head.replace(b"\r\n", b""):
        wrong.add(400)
    m = re.fullmatch(rb"(" + TOKEN + rb") ([!\"$-~]+) HTTP/(\d)\.(\d)", line)
    if not m:
        wrong.add(400)
        return wrong
    method, target, major, minor = m.groups()
    if (major, minor) not in ((b"1", b"0"), (b"1", b"1")):
        wrong.add(505)
    host_in_target = None
    path = target
    if u := re.match(rb"https?://([^/?]*)", target, re.I):
        host_in_target, path = u[1], target[u.end():]
    elif target == b"*":
        if method not in (b"OPTIONS", b"PRI"):
            wrong.add(400)
    elif not target.startswith(b"/"):
        wrong.add(400)
    path, _, query = path.partition(b"?")
    if re.search(rb"%(?![0-9A-Fa-f]{2})|%00", path):
        wrong.add(400)
    fields = []
    for field in lines[:-4].split(b"\r\n") if lines != b"\r\n" else []:
        f = re.fullmatch(rb"(" + TOKEN + rb"):[ \t]*([\t -~\x80-\xff]*?)[ \t]*", field)
        if not f:
            wrong.add(400)
            continue
        fields.append((f[1], f[2]))
    if len(fields) > LIMITS["fields"]:
        wrong.add(431)
    by = lambda name: [v for n, v in fields if n.lower() == name]
    lengths, codings, hosts, expects = by(b"content-length"), by(b"transfer-encoding"), by(b"host"), by(b"expect")
    if len(lengths) + len(codings) > 1 or any(not re.fullmatch(rb"\d+", n) or int(n) >= 10**15 for n in lengths):
        wrong.add(400)
    if any(c.lower() != b"chunked" for c in codings):
        wrong.add(501)
    if codings and minor == b"0":
        wrong.add(400)
    if len(hosts) > 1 or not hosts and minor == b"1" or any(re.search(rb"[^!-~]|[/\\?#@,]", h) for h in hosts):
        wrong.add(400)
    if host_in_target is not None and hosts and host_in_target.lower() != hosts[0].lower():
        wrong.add(400)
    if any(e.lower() != b"100-continue" for e in expects):
        wrong.add(417)
    if lengths and re.fullmatch(rb"\d+", lengths[0]) and int(lengths[0]) > LIMITS["body"]:
        wrong.add(413)
    if wrong:
        return wrong
    words = [w.strip(b" \t").lower() for v in by(b"connection") for w in v.split(b",")]
    return {"method": method, "target": (path + target[target.index(b"?"):] if b"?" in target else path), "fields": fields, "chunked": bool(codings),
            "length": int(lengths[0]) if lengths else 0, "keep": b"close" not in words and (minor == b"1" or b"keep-alive" in words)}


def reference_chunks(data, at):
    """The body in chunks from `at` on: its text and where it ends, statuses, or None when
    there is more to come."""
    body = b""
    while True:
        end = data.find(b"\r\n", at)
        line = data[at:end] if end >= 0 else data[at:]
        m = re.fullmatch(rb"([0-9A-Fa-f]+)(;[\t -~\x80-\xff]*)?", line)
        if end < 0:
            return None if re.fullmatch(rb"[0-9A-Fa-f]*(;[\t -~\x80-\xff]*)?\r?", line) and line != b"\r" and len(line) <= 256 else {400, 413}
        if not m or len(line) > 256:
            return {400, 413}
        size = int(m[1], 16)
        if len(body) + size > LIMITS["body"]:
            return {413}
        at = end + 2
        if size == 0:
            if data[at:at + 2] == b"\r\n":
                return body, at + 2
            stop = data.find(b"\r\n\r\n", at)
            if stop < 0:
                return None
            lines = data[at:stop].split(b"\r\n")
            good = all(re.fullmatch(TOKEN + rb":[\t -~\x80-\xff]*", l) for l in lines)
            special = any(re.match(rb"(content-length|transfer-encoding|host|expect):", l, re.I) for l in lines)
            return (body, stop + 4) if good and not special and len(lines) <= LIMITS["fields"] and stop - at < LIMITS["head"] - 4 else {400, 431}
        if len(data) < at + size + 2:
            return None
        if data[at + size:at + size + 2] != b"\r\n":
            return {400}
        body += data[at:at + size]
        at += size + 2


def reference(data):
    """What a careful server makes of the bytes of one connection: a list of requests, and how
    it ends: with a status, in the middle, or as it should."""
    out = []
    at = 0
    while at < len(data):
        if data[at:at + 2] == b"\r\n":
            at += 2
        end = data.find(b"\r\n\r\n", at)
        # Other line ends are wrong at the latest when the head is complete.
        if end < 0:
            return out, "middle"
        head = reference_head(data[at:end + 4])
        if isinstance(head, set):
            return out, head
        at = end + 4
        if head["chunked"]:
            got = reference_chunks(data, at)
            if got is None:
                return out, "middle"
            if isinstance(got, set):
                return out, got
            head["body"], at = got
        else:
            if len(data) < at + head["length"]:
                return out, "middle"
            head["body"] = data[at:at + head["length"]]
            at += head["length"]
        out.append(head)
        if not head["keep"]:
            return out, "end"
    return out, "end"


def random_request(r):
    names = ["X-A", "Accept", "X-Long-Name", "User-Agent", "Cookie", "connection-x"]
    method = r.choice(["GET", "POST", "PUT", "DELETE", "PATCH", "FOO", "OPTIONS"])
    target = r.choice(["/tell", "/tell/a%20b", "/tell/x", "http://x/tell", "/tell/"]) + r.choice(["", "?", "?a=1&b=%zz", "?q=/?/"])
    fields = [f"{r.choice(names)}:{r.choice(['', ' ', '  ', chr(9)])}{''.join(r.choice('abc 19,;=/é') for _ in range(r.randrange(12))).strip()}{r.choice(['', ' '])}" for _ in range(r.randrange(5))]
    version = r.choice(["1.1"] * 6 + ["1.0"])
    if version == "1.1" or r.random() < 0.5:
        fields.append(r.choice(["Host: x", "host:x", "HOST:  x "]))
    if r.random() < 0.15:
        fields.append("Connection: " + r.choice(["close", "keep-alive", "Close, x", "x"]))
    body = bytes(r.choice(b"abc\r\n0 ") for _ in range(r.randrange(40)))
    if method in ("POST", "PUT", "PATCH"):
        if version == "1.1" and r.random() < 0.5:
            fields.append("Transfer-Encoding: chunked")
            pieces = []
            while body:
                n = r.randrange(1, len(body) + 1)
                pieces.append(b"%s%s\r\n%s\r\n" % (r.choice([b"%x", b"%X", b"0%x"]) % n, r.choice([b"", b"", b";a=b"]), body[:n]))
                body = body[n:]
            body = b"".join(pieces) + b"0\r\n" + r.choice([b"", b"", b"X-T: 1\r\n"]) + b"\r\n"
        else:
            fields.append(f"Content-Length: {len(body)}")
    else:
        body = b""
    r.shuffle(fields)
    return "\r\n".join([f"{method} {target} HTTP/{version}", *fields]).encode("latin1") + b"\r\n\r\n" + body


def broken(r, data):
    """Changes a few places."""
    data = bytearray(data)
    for _ in range(r.choice([0, 0, 1, 1, 1, 2, 5])):
        if not data:
            break
        i = r.randrange(len(data))
        kind = r.randrange(7)
        if kind == 0:
            del data[i:i + r.choice([1, 1, 2, 10])]
        elif kind == 1:
            data[i:i] = r.choice([b" ", b"\r", b"\n", b"\r\n", b"\t", b":", b"\0", b"\x80", b"0", b"/", b"%", b",", b"\r\n\r\n"])
        elif kind == 2:
            data[i] = r.randrange(256)
        elif kind == 3:
            lines = bytes(data).split(b"\r\n")
            k = r.randrange(len(lines))
            lines.insert(k, lines[r.randrange(len(lines))])
            data = bytearray(b"\r\n".join(lines))
        elif kind == 4:
            at = data.find(b"\r\n", i)
            if at >= 0:
                data[at:at + 2] = r.choice([b"\n", b"\r", b"\n\r", b"\r\r\n"])
        elif kind == 5:
            at = data.find(b"\r\n", i)
            if at >= 0:
                data[at:at] = r.choice([b"\r\nContent-Length: 5", b"\r\nTransfer-Encoding: chunked", b"\r\nHost: y", b"\r\n x", b"\r\nX: " + b"a" * r.choice([10, 700]), b"\r\nExpect: 100-continue", b"\r\nContent-Length: 600"])
        else:
            del data[i:]
    return bytes(data)


def told_like(head, body):
    """What /tell answers to a request."""
    path = head["target"].partition(b"?")[0] or b"/"
    path = re.sub(rb"%([0-9A-Fa-f]{2})", lambda m: bytes([int(m[1], 16)]), path)
    lines = [b"%s %s %d" % (head["method"], head["target"], len(head["body"])), b"path " + path, *[n + b": " + v for n, v in head["fields"]]]
    return b"\n".join(lines) + b"\n\n" + head["body"] == body


def part_random():
    r = random.Random(ARGS.seed)
    kinds = collections.Counter()
    with App(*[f"{k}={v}" for k, v in LIMITS.items()]) as app:
        for run in range(ARGS.runs):
            data = broken(r, b"".join(random_request(r) for _ in range(r.choice([1, 1, 2, 3]))))
            want, end = reference(data)
            with connect(app.port) as s:
                at = 0
                try:
                    while at < len(data):
                        n = r.choice([len(data), len(data), 1, 7, 50])
                        s.sendall(data[at:at + n])
                        at += n
                        if at < len(data) and r.random() < 0.3:
                            time.sleep(0.001)
                    s.shutdown(socket.SHUT_WR)
                except OSError:
                    pass
                said = rest(s)
            try:
                got = answers(said)
            except (ValueError, AssertionError, KeyError, AttributeError) as e:
                check(f"random request {run} with seed {ARGS.seed}: an answer that is none", False, f"{e!r}\n    {data!r}\n    {said!r}")
                continue
            good = got[:len(want)]
            more = [g.status for g in got[len(want):]]
            ok = len(good) == len(want)
            for head, g in zip(want, good):
                tells = re.match(rb"/tell(/|\?|$)", head["target"])
                ok = ok and (g.status in (404, 405) if not tells else g.status == 200 and told_like(head, g.body))
            if isinstance(end, set):
                ok = ok and len(more) == 1 and more[0] in end
            elif end == "middle":
                # A mistake may show before the end is there.
                ok = ok and (not more or len(more) == 1 and more[0] in (400, 408, 413, 414, 417, 431, 501, 505))
            else:
                ok = ok and not more
            kinds["good" if end == "end" else "middle" if end == "middle" else "refused"] += 1
            if not check(f"random request {run} with seed {ARGS.seed}", ok, f"sent {data!r}\n    want {want}, {end}\n    got  {said!r}"):
                if failures > 10:
                    break
        same("and it still answers", one(app.port, HELLO).status, 200)
    if ARGS.runs >= 200:
        check("requests of all kinds", min(kinds["good"], kinds["middle"], kinds["refused"]) > ARGS.runs / 20, kinds)


# ---------------------------------------------------------------- clients


class Tiny:
    """A server that does what a function says with each connection: `serve(socket, number)`."""

    def __init__(self, serve, context=None):
        self.listener = socket.create_server(("127.0.0.1", 0), backlog=300)
        self.port = self.listener.getsockname()[1]
        self.serve, self.context = serve, context
        self.count = 0
        self.asked = []
        threading.Thread(target=self.run, daemon=True).start()

    def run(self):
        while True:
            try:
                s, _ = self.listener.accept()
            except OSError:
                return
            self.count += 1
            threading.Thread(target=self.one, args=(s, self.count), daemon=True).start()

    def one(self, s, n):
        try:
            s.settimeout(20)
            if self.context:
                s = self.context.wrap_socket(s, server_side=True)
            self.serve(s, n)
        except (OSError, ValueError):
            pass
        finally:
            s.close()

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.listener.close()


def read_request(s):
    """The head of a request, and its body."""
    data = b""
    while b"\r\n\r\n" not in data:
        piece = s.recv(65536)
        if not piece:
            raise ValueError("no request")
        data += piece
    head, _, body = data.partition(b"\r\n\r\n")
    if m := re.search(rb"\r\nContent-Length: (\d+)", head):
        while len(body) < int(m[1]):
            body += s.recv(65536)
    if b"\r\nTransfer-Encoding: chunked" in head:
        while not body.endswith(b"0\r\n\r\n"):
            body += s.recv(65536)
    return head.decode(), body


def command(*args):
    """What starts a client, here or on the phone."""
    phone = ["xcrun", "simctl", "spawn", ARGS.simulator] if ARGS.simulator else []
    return [*phone, build("tests/net/client.snru", phone=bool(phone)), *map(str, args)]


def client(*args, env=None):
    r = subprocess.run(command(*args), cwd=ROOT, capture_output=True, text=True, timeout=300, env={**os.environ, **(env or {})})
    sane("the client", r.stderr)
    return r.stdout + (f"<status {r.returncode}> {r.stderr}" if r.returncode else "")


def shown(status, url, headers, body):
    return f"status {status} {url}\n" + "".join(f"header {k} = {v}\n" for k, v in headers) + f"length {len(body)}\n{body}\n"


def part_client():
    def always(*pieces, wait=0, keep=False):
        def serve(s, n):
            while True:
                tiny.asked.append(read_request(s))
                for piece in pieces:
                    s.sendall(piece)
                    time.sleep(wait)
                if not keep:
                    return
        return serve

    ok = b"HTTP/1.1 200 OK\r\n"
    for name, pieces, headers, body in (
        ("a length", [ok + b"Content-Length: 5\r\n\r\nhello"], [("Content-Length", "5")], "hello"),
        ("a length in pieces", [b"HT", b"TP/1.1 200 OK\r\nContent-Le", b"ngth: 5\r", b"\n\r\nhe", b"llo"], [("Content-Length", "5")], "hello"),
        ("chunks", [ok + b"Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n", b"2;x\r\nde\r\n0\r\nX: 1\r\n\r\n"], [("Transfer-Encoding", "chunked")], "abcde"),
        ("chunks in pieces", [ok + b"Transfer-Encoding: chunked\r\n\r\n3\r", b"\nab", b"c\r", b"\n0\r\n", b"\r\n"], [("Transfer-Encoding", "chunked")], "abc"),
        ("the end of the connection", [ok + b"X: y\r\n\r\nabc", b"def"], [("X", "y")], "abcdef"),
        ("HTTP/1.0", [b"HTTP/1.0 200 OK\r\n\r\nabc"], [], "abc"),
        ("something before the answer", [b"HTTP/1.1 103 Early Hints\r\nLink: x\r\n\r\n", ok + b"Content-Length: 1\r\n\r\na"], [("Content-Length", "1")], "a"),
        ("no text for the status", [b"HTTP/1.1 200\r\nContent-Length: 1\r\n\r\na"], [("Content-Length", "1")], "a"),
    ):
        with Tiny(None) as tiny:
            tiny.serve = always(*pieces, wait=0.02)
            url = f"http://127.0.0.1:{tiny.port}/x?y=1"
            same(f"a body with {name}", client("ask", "GET", url), shown(200, url, headers, body))
            same("what a client asks", tiny.asked[0][0], f"GET /x?y=1 HTTP/1.1\r\nHost: 127.0.0.1:{tiny.port}\r\nUser-Agent: saanru\r\nAccept: */*")
    for name, answer, what in (
        ("a body that is cut off", ok + b"Content-Length: 100\r\n\r\nhello", "no complete answer from URL: the connection ended before the answer did"),
        ("chunks without an end", ok + b"Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n", "no complete answer from URL: the connection ended before the answer did"),
        ("a chunk that is cut off", ok + b"Transfer-Encoding: chunked\r\n\r\n9\r\nabc", "no complete answer from URL: the connection ended before the answer did"),
        ("a bad chunk", ok + b"Transfer-Encoding: chunked\r\n\r\nx\r\nabc\r\n0\r\n\r\n", "no complete answer from URL: a chunk of the body is not valid"),
        ("a chunk that is too long", ok + b"Transfer-Encoding: chunked\r\n\r\n2\r\nabc\r\n0\r\n\r\n", "no complete answer from URL: a chunk of the body is not valid"),
        ("no answer", b"", "no answer from URL: the connection ended"),
        ("half a head", ok + b"Content-Le", "no answer from URL: the connection ended"),
        ("no HTTP", b"220 ready\r\n\r\nabc", "URL does not answer in HTTP/1.1"),
        ("two lengths", ok + b"Content-Length: 1\r\nContent-Length: 2\r\n\r\nab", "URL does not answer in HTTP/1.1"),
        ("a length and chunks", ok + b"Content-Length: 1\r\nTransfer-Encoding: chunked\r\n\r\n0\r\n\r\n", "URL does not answer in HTTP/1.1"),
        ("another protocol", b"HTTP/1.1 101 Switching Protocols\r\nUpgrade: x\r\n\r\n", "URL wants to talk something else than HTTP"),
    ):
        with Tiny(None) as tiny:
            tiny.serve = always(answer)
            url = f"http://127.0.0.1:{tiny.port}/"
            same(name, client("ask", "GET", url), "error " + what.replace("URL", url) + "\n")
    with Tiny(None) as tiny:
        tiny.serve = always(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\n")
        url = f"http://127.0.0.1:{tiny.port}/"
        same("HEAD has no body", client("ask", "HEAD", url), shown(200, url, [("Content-Length", "10")], ""))
        same("nobody listens", client("ask", "GET", "http://127.0.0.1:1/"), "error cannot connect to 127.0.0.1:1: Connection refused\n")

    # Requests.
    with Tiny(None) as tiny:
        tiny.serve = always(b"HTTP/1.1 204 No Content\r\n\r\n")
        url = f"http://127.0.0.1:{tiny.port}"
        client("ask", "PUT", url, "body=some text", "header=X-Key", "value=a b")
        same("a body and a header", tiny.asked[-1], (f"PUT / HTTP/1.1\r\nHost: 127.0.0.1:{tiny.port}\r\nUser-Agent: saanru\r\nAccept: */*\r\nX-Key: a b\r\nContent-Length: 9", b"some text"))
        client("ask", "POST", url + "?a=1#part", "header=accept", "value=x/y")
        same("no body, a query and a part", tiny.asked[-1][0], f"POST /?a=1 HTTP/1.1\r\nHost: 127.0.0.1:{tiny.port}\r\nUser-Agent: saanru\r\naccept: x/y\r\nContent-Length: 0")
        client("ask", "POST", url, "repeat=1000000")
        check("a large body", tiny.asked[-1][1] == b"0123456789abcdef" * 1_000_000)
        client("upload", url, 1000)
        check("a body in pieces", "Transfer-Encoding: chunked" in tiny.asked[-1][0] and b"".join(re.findall(rb"(piece \d+\n)", tiny.asked[-1][1])) == b"".join(b"piece %d\n" % i for i in range(1000)))
        n = len(tiny.asked)
        said = client("ask", "GET", url, "header=X", "value=a\r\nY: b")
        check("a value with a line end stops the program", "<status 2>" in said and "line end" in said and len(tiny.asked) == n, said)
    for url, why in (("ftp://x/", "it has to start with"), ("/x", "only in a page of a browser an address can start with `/`"), ("//x/", "it has to start with"), ("http://", "the host or the port is missing"), ("http://:80/", "the host or the port is missing"), ("http://x:/", "the host or the port is missing"), ("http://a b/", "it has a space"), ("http://x/\r\nX: y", "it has a space"), ("http://x/\u00e9", "it has a space"), ("http://me:secret@x/", "it has a password")):
        said = client("ask", "GET", url)
        check(f"the URL {url!r}", "is no URL to ask" in said and why in said, said)
    said = client("ask", "GET", "http://x:99999/")
    check("a port that is none", said.startswith("error cannot connect to x:99999: that is no address"), said)

    def early(s, n):
        s.recv(1000)
        s.sendall(b"HTTP/1.1 413 Content Too Large\r\nContent-Length: 3\r\nConnection: close\r\n\r\nbig")
        s.shutdown(socket.SHUT_WR)
        time.sleep(0.3)
    with Tiny(early) as tiny:
        said = client("ask", "POST", f"http://127.0.0.1:{tiny.port}/", "repeat=2000000")
        check("an answer before the body is sent", said.startswith("status 413"), said)

    # Redirects.
    def moved(s, n):
        head, body = read_request(s)
        tiny.asked.append((head, body))
        path = head.split(" ")[1]
        m = re.fullmatch(r"/(\d\d\d)/(.*)", path) or re.fullmatch(r"/deep/down/there\?(\d\d\d)=(.*)", path)
        if m:
            to = m[2].replace("PORT", str(tiny.port)).replace("OTHER", str(other.port))
            s.sendall(f"HTTP/1.1 {m[1]} Moved\r\nLocation: {to}\r\nContent-Length: 4\r\n\r\ngone".encode())
        else:
            s.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
    with Tiny(None) as tiny, Tiny(None) as other:
        other.serve = tiny.serve = moved
        base = f"http://127.0.0.1:{tiny.port}"
        for code in (301, 302, 303, 307, 308):
            said = client("ask", "GET", f"{base}/{code}//there?a=1")
            check(f"{code} for GET", said.startswith(f"status 200 {base}//there") or said.startswith("status 200"), said)
        for to, want in (("http://127.0.0.1:PORT/a", "/a"), ("HTTP://127.0.0.1:PORT", "/"), ("//127.0.0.1:PORT/b", "/b"), ("/c/d?e", "/c/d?e"), ("f/g", "/deep/down/f/g"), ("?q", "/deep/down/there?q"), ("../h", "/deep/h"), ("./i/../j/.", "/deep/down/j/"), ("../../../k", "/k"), ("/l/../m?a=/../n", "/m?a=/../n")):
            client("ask", "GET", f"{base}/deep/down/there?301={to}")
            same(f"a redirect to {to}", tiny.asked[-1][0].split(" ")[1], want)
        for code, method, sent in ((301, "GET", b""), (302, "GET", b""), (303, "GET", b""), (307, "POST", b"text"), (308, "POST", b"text")):
            client("ask", "POST", f"{base}/{code}/http://127.0.0.1:PORT/x", "body=text", "header=Content-Type", "value=text/plain")
            head, body = tiny.asked[-1]
            same(f"{code} for POST", (head.split(" ")[0], body, "Content-Type" in head), (method, sent, method == "POST"))
        for name in ("Authorization", "Cookie"):
            client("ask", "GET", f"{base}/302/http://127.0.0.1:PORT/x", f"header={name}", "value=secret")
            check(f"{name} for the same server", "secret" in tiny.asked[-1][0])
            client("ask", "GET", f"{base}/302/http://127.0.0.1:OTHER/x", f"header={name}", "value=secret")
            check(f"no {name} for another one", "secret" not in tiny.asked[-1][0] and f"Host: 127.0.0.1:{other.port}" in tiny.asked[-1][0], tiny.asked[-1])
        said = client("ask", "GET", f"{base}/302/http://127.0.0.1:PORT/x", "follow=0")
        check("a redirect that is not followed", said.startswith("status 302") and "gone" in said, said)
        said = client("ask", "GET", f"{base}/302/file:///etc/passwd")
        check("a redirect to somewhere else", "is no URL to ask" in said, said)
    with Tiny(None) as tiny:
        tiny.serve = always(b"HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\n\r\n", keep=True)
        same("redirects without end", client("ask", "GET", f"http://127.0.0.1:{tiny.port}/again"), f"error http://127.0.0.1:{tiny.port}/again leads to more than 10 redirects\n")
        same("and how many", len(tiny.asked), 11)

    # Time and size.
    for name, pieces, wait in (("silence", [], 0), ("a body that drips", [ok + b"Content-Length: 1000\r\n\r\n"] + [b"a"] * 1000, 0.02), ("a head that drips", [b"HTTP/1.1 200 OK\r\n"] + [b"X: y\r\n"] * 1000, 0.02)):
        with Tiny(None) as tiny:
            def slow(s, n, pieces=pieces, wait=wait):
                read_request(s)
                for piece in pieces:
                    s.sendall(piece)
                    time.sleep(wait)
                time.sleep(3)
            tiny.serve = slow
            start = time.monotonic()
            said = client("ask", "GET", f"http://127.0.0.1:{tiny.port}/", "timeout=300")
            took = time.monotonic() - start
            check(f"{name} is an error in time", "it took too long" in said and took < 2.5, (said, took))
    with Tiny(None) as tiny:
        tiny.serve = always(ok + b"Transfer-Encoding: chunked\r\n\r\n", b"400\r\n" + b"a" * 1024 + b"\r\n", b"400\r\n" + b"a" * 1024 + b"\r\n0\r\n\r\n")
        said = client("ask", "GET", f"http://127.0.0.1:{tiny.port}/", "most=2000")
        check("a body that is too large", "is longer than 2000 bytes" in said, said)
        same("one that fits", client("ask", "GET", f"http://127.0.0.1:{tiny.port}/", "most=2048").split("\n")[2], "length 2048")

    # The same connection again.
    text = ok + b"Content-Length: 2\r\n\r\nok"
    with Tiny(None) as tiny:
        tiny.serve = always(text, keep=True)
        same("six requests", client("again", f"http://127.0.0.1:{tiny.port}/", 5), "status 200 ok\n" * 6)
        same("one connection", tiny.count, 1)
    with Tiny(None) as tiny:
        tiny.serve = always(ok + b"Transfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n", keep=True)
        same("six with chunks", client("again", f"http://127.0.0.1:{tiny.port}/", 5), "status 200 ok\n" * 6)
        same("one connection for them", tiny.count, 1)
    with Tiny(None) as tiny:
        tiny.serve = always(text)
        same("a server that ends each connection", client("again", f"http://127.0.0.1:{tiny.port}/", 5, "sleep=20"), "status 200 ok\n" * 6)
        same("six connections", tiny.count, 6)
    with Tiny(None) as tiny:
        tiny.serve = always(ok + b"Content-Length: 2\r\nConnection: close\r\n\r\nok", keep=True)
        same("a server that says so", client("again", f"http://127.0.0.1:{tiny.port}/", 2), "status 200 ok\n" * 3)
        same("three connections", tiny.count, 3)
    with Tiny(None) as tiny:
        def second_time(s, n):
            read_request(s)
            s.sendall(text)
            read_request(s)
        tiny.serve = second_time
        same("a connection that ends with the next request", client("again", f"http://127.0.0.1:{tiny.port}/", 3), "status 200 ok\n" * 3 + f"error request outcome unknown: no answer from http://127.0.0.1:{tiny.port}/: the connection ended\n")
        same("GET is sent again, POST is not", tiny.count, 3)
    for replay, interim in ((False, False), (True, False), (True, True)):
        with Tiny(None) as tiny:
            applied = []
            def lose_first_write(s, n):
                if n == 1:
                    read_request(s)
                    s.sendall(text)
                head, _ = read_request(s)
                applied.append(head)
                if n == 1 and interim:
                    s.sendall(b"HTTP/1.1 103 Early Hints\r\n\r\n")
                if n > 1:
                    s.sendall(b"HTTP/1.1 412 Precondition Failed\r\nContent-Length: 0\r\n\r\n")
            tiny.serve = lose_first_write
            url = f"http://127.0.0.1:{tiny.port}/"
            result = client("again", url, 1, "method=PUT", "retry=yes" if replay else "retry=no")
            repeated = replay and not interim
            expected = "status 412 \n" if repeated else f"error request outcome unknown: no answer from {url}: the connection ended\n"
            same("conditional PUT with an unanswered write", result, "status 200 ok\n" + expected)
            same("conditional PUT attempts reaching peer", len(applied), 2 if repeated else 1)
            check("conditional header retained", all("If-Match: v1" in h for h in applied), applied)
    with Tiny(None) as tiny:
        tiny.serve = always(text + b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\nevil", keep=True)
        same("more than was asked for", client("again", f"http://127.0.0.1:{tiny.port}/", 2), "status 200 ok\n" * 3)
        same("is no connection to use again", tiny.count, 3)

    # Python's own server, and a lot at the same time.
    class Handler(http.server.BaseHTTPRequestHandler):
        protocol_version = "HTTP/1.1"

        def do_GET(self):
            self.send_response(200)
            self.send_header("Content-Length", str(len(self.path) * 1000))
            self.end_headers()
            self.wfile.write(self.path.encode() * 1000)

        def log_message(self, *_):
            pass

    class Many(http.server.ThreadingHTTPServer):
        request_queue_size = 300
        daemon_threads = True

    with Many(("127.0.0.1", 0), Handler) as server:
        threading.Thread(target=server.serve_forever, daemon=True).start()
        url = f"http://127.0.0.1:{server.server_port}/abc"
        same("http.server", client("ask", "GET", url).split("\n")[-2], "/abc" * 1000)
        same("100 at the same time", client("together", url, 100), "good 100\n")
        server.shutdown()
    with App() as app:
        same("a large body in pieces", client("download", f"http://127.0.0.1:{app.port}/large/48000000"), "status 200 length 48000000 pieces several\n")
        same("many chunks", client("download", f"http://127.0.0.1:{app.port}/parts/10000"), f"status 200 length {sum(len(f'part {i}' ) + 1 for i in range(10000))} pieces several\n")


# ---------------------------------------------------------------- TLS


def certificates():
    """An authority, a certificate for this machine and one for another name."""
    folder = os.path.join(TMP, "certificates")
    if os.path.exists(folder):
        return folder
    os.makedirs(folder)

    def openssl(*args):
        r = subprocess.run(["openssl", *args], cwd=folder, capture_output=True, text=True)
        if r.returncode:
            sys.exit(f"error: openssl {' '.join(args)}\n{r.stderr}")

    for ca in ("ca", "other"):
        with open(os.path.join(folder, ca + ".cnf"), "w") as f:
            f.write("[req]\ndistinguished_name=n\nx509_extensions=e\nprompt=no\n[n]\nCN=Test authority " + ca + "\n[e]\nbasicConstraints=critical,CA:TRUE\nkeyUsage=critical,keyCertSign,cRLSign\nsubjectKeyIdentifier=hash\n")
        openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", ca + ".key", "-out", ca + ".pem", "-days", "2", "-config", ca + ".cnf")
    for name, alt in (("good", "DNS:localhost,IP:127.0.0.1"), ("wrong", "DNS:elsewhere.example")):
        with open(os.path.join(folder, name + ".ext"), "w") as f:
            f.write(f"subjectAltName={alt}\nbasicConstraints=CA:FALSE\nextendedKeyUsage=serverAuth\nauthorityKeyIdentifier=keyid\n")
        openssl("req", "-newkey", "rsa:2048", "-nodes", "-keyout", name + ".key", "-out", name + ".csr", "-subj", "/CN=" + name)
        openssl("x509", "-req", "-in", name + ".csr", "-CA", "ca.pem", "-CAkey", "ca.key", "-CAcreateserial", "-out", name + ".pem", "-days", "2", "-extfile", name + ".ext")
    openssl("pkcs8", "-topk8", "-in", "good.key", "-out", "locked.key", "-passout", "pass:secret")
    return folder


def libraries():
    """The versions of OpenSSL and LibreSSL to try: what is found by itself, and folders."""
    found = [None]
    if sys.platform == "darwin" and not ARGS.simulator:
        found += [f"{base}/opt/openssl@{n}" for base in ("/opt/homebrew", "/usr/local") for n in (3, 4) if os.path.exists(f"{base}/opt/openssl@{n}/lib")]
        found.append("/usr/lib")
    return found


def part_tls():
    if not shutil.which("openssl"):
        print("tls: skipped, there is no `openssl` to make certificates with")
        return
    c = certificates()
    path = lambda name: os.path.join(c, name)
    for library in libraries()[:1 if ARGS.short else None]:
        env = {"SAANRU_OPENSSL": library} if library else {}
        with_tls(c, path, env, f" ({library})" if library else "", full=not library)
    why = why_not(f"cert={path('good.pem')}", f"key={path('good.key')}", env={"SAANRU_OPENSSL": "/nowhere"})
    check("no OpenSSL", "SAANRU_OPENSSL names the folder `/nowhere`" in why, why)
    for name, cert, key, want in (("a missing certificate", "none.pem", "good.key", "cannot read the certificate"), ("a missing key", "good.pem", "none.key", "cannot read the key"), ("the key of another one", "good.pem", "wrong.key", "cannot use the key"), ("a key as certificate", "good.key", "good.key", "cannot use the certificate"), ("a key with a password", "good.pem", "locked.key", "cannot use the key")):
        why = why_not(f"cert={path(cert)}", f"key={path(key)}")
        check(name, want in why, why)


def with_tls(c, path, env, note, full):
    good = [f"cert={path('good.pem')}", f"key={path('good.key')}"]
    context = ssl.create_default_context(cafile=path("ca.pem"))
    with App(*good, "head_ms=700", env=env) as app:
        def secure(ctx=context, host="localhost", **more):
            return ctx.wrap_socket(connect(app.port), server_hostname=host, **more)

        def say(s, data=HELLO):
            s.sendall(data)
            text = b""
            while not text.endswith(b"hello"):
                piece = s.recv(65536)
                if not piece:
                    break
                text += piece
            return text[-5:]

        with secure() as s:
            same("https" + note, (say(s), say(s, HELLO * 3)), (b"hello", b"hello"))
        with secure(host="127.0.0.1") as s:
            s.sendall(get("/peer", "Connection: close"))
            check("a secure peer" + note, b" secure" in rest(s))
        for version, name in ((ssl.TLSVersion.TLSv1_2, "TLSv1.2"), (ssl.TLSVersion.TLSv1_3, "TLSv1.3")):
            ctx = ssl.create_default_context(cafile=path("ca.pem"))
            ctx.minimum_version = ctx.maximum_version = version
            with secure(ctx) as s:
                same(name + note, (s.version(), say(s)), (name, b"hello"))
                session = s.session
            with secure(ctx, session=session) as s:
                # LibreSSL has no tickets for TLS 1.3.
                same(f"{name}, a client that comes back" + note, (s.session_reused or not full and name == "TLSv1.3", say(s)), (True, b"hello"))
        old = ssl.SSLContext(ssl.PROTOCOL_TLS_CLIENT)
        old.check_hostname, old.verify_mode = False, ssl.CERT_NONE
        try:
            old.set_ciphers("ALL:@SECLEVEL=0")
            with warnings.catch_warnings():
                warnings.simplefilter("ignore")
                old.minimum_version, old.maximum_version = ssl.TLSVersion.TLSv1, ssl.TLSVersion.TLSv1_1
            with secure(old) as s:
                check("TLS 1.1 is refused" + note, False, s.version())
        except (ssl.SSLError, ValueError, ConnectionError):
            check("TLS 1.1 is refused" + note, True)
        ctx = ssl.create_default_context(cafile=path("ca.pem"))
        ctx.set_alpn_protocols(["h2", "http/1.1"])
        with secure(ctx) as s:
            same("the protocol" + note, (s.selected_alpn_protocol(), say(s)), ("http/1.1", b"hello"))
        ctx.set_alpn_protocols(["h2"])
        try:
            with secure(ctx) as s:
                # LibreSSL goes on without a protocol.
                check("a client that only knows HTTP/2" + note, not full and s.selected_alpn_protocol() is None, s.selected_alpn_protocol())
        except (ssl.SSLError, ConnectionError):
            check("a client that only knows HTTP/2" + note, True)
        with secure() as s:
            s.sendall(get("/tell", "Content-Length: 1000000", "Connection: close", method="POST", body=b"abcde" * 200_000))
            check("a large body over TLS" + note, answers(rest(s))[0].body.endswith(b"\n\n" + b"abcde" * 200_000))
        with secure() as s:
            s.sendall(get("/large/32000000", "Connection: close"))
            check("a large answer over TLS" + note, answers(rest(s))[0].body == b"0123456789abcdef" * 2_000_000)
        with secure() as s:
            s.sendall(get("/file") + get("/parts/100", "Connection: close"))
            got = answers(rest(s))
            check("a file and a stream over TLS" + note, [g.status for g in got] == [200, 200] and got[1].body.endswith(b"part 99\n"), got[1:])
        with secure() as s:
            for byte in HELLO:
                s.sendall(bytes([byte]))
            same("a record for each byte" + note, s.recv(1000)[-5:], b"hello")
        start = time.monotonic()
        with connect(app.port) as s:
            same("a client that says nothing" + note, (rest(s), 0.6 < time.monotonic() - start < 3), (b"", True))
        for junk in (HELLO, b"\x16\x03\x01\x00\x05hello", b"\0" * 1000):
            with connect(app.port) as s:
                s.sendall(junk)
                s.shutdown(socket.SHUT_WR)
                rest(s)
        with secure() as s:
            same("after clients that speak no TLS" + note, say(s), b"hello")

        base = f"https://localhost:{app.port}"
        said = client("ask", "GET", base + "/hello", f"ca={path('ca.pem')}", env=env)
        check("the client with its authority" + note, said.startswith(f"status 200 {base}/hello\n") and said.endswith("length 5\nhello\n"), said)
        said = client("ask", "GET", f"https://127.0.0.1:{app.port}/hello", f"ca={path('ca.pem')}", env=env)
        check("the client with an address" + note, said.startswith("status 200"), said)
        said = client("ask", "GET", base + "/hello", env=env)
        check("an authority that nobody knows is refused" + note, re.search("its certificate was refused: .*(certificate|nobody whom the system trusts)", said), said)
        said = client("ask", "GET", base + "/hello", f"ca={path('other.pem')}", env=env)
        check("another authority is refused" + note, "its certificate was refused: " in said, said)
        said = client("ask", "GET", base + "/hello", "trust=all", env=env)
        check("a client that trusts anybody" + note, said.startswith("status 200"), said)
        same("one connection for more requests" + note, client("again", base + "/hello", 3, f"ca={path('ca.pem')}", env=env), "status 200 hello\n" * 3 + "status 405 405 Method Not Allowed\n\n")
        same("a large body for the client" + note, client("download", base + "/large/16000000", f"ca={path('ca.pem')}", env=env), "status 200 length 16000000 pieces several\n")
        if full:
            same("30 at the same time", client("together", base + "/sleep/50", 30, f"ca={path('ca.pem')}", env=env), "good 30\n")
        plain = client("ask", "GET", f"http://localhost:{app.port}/hello", env=env)
        check("http for a server with https" + note, plain.startswith("error no answer from"), plain)
        same("it ends" + note, app.stop()[0], 0)

    with App(f"cert={path('wrong.pem')}", f"key={path('wrong.key')}", env=env) as app:
        said = client("ask", "GET", f"https://localhost:{app.port}/hello", f"ca={path('ca.pem')}", env=env)
        check("a certificate for another name is refused" + note, "its certificate was refused: " in said and "ostname mismatch" in said, said)
        said = client("ask", "GET", f"https://127.0.0.1:{app.port}/hello", f"ca={path('ca.pem')}", env=env)
        check("and for another address" + note, "its certificate was refused: " in said and "mismatch" in said, said)
    with App() as app:
        said = client("ask", "GET", f"https://localhost:{app.port}/hello", f"ca={path('ca.pem')}", env=env)
        check("https for a server without" + note, re.match(r"error cannot start TLS with (localhost|127\.0\.0\.1|\[::1\]):\d+: ", said), said)

    # Python's servers.
    server = ssl.create_default_context(ssl.Purpose.CLIENT_AUTH)
    server.load_cert_chain(path("good.pem"), path("good.key"))

    def echo(s, n):
        while data := s.recv(65536):
            s.sendall(data)
        s.unwrap()
    with Tiny(echo, server) as tiny:
        said = client("secure", f"localhost:{tiny.port}", f"ca={path('ca.pem')}", env=env)
        same("std::tls with Python's ssl" + note, said, f"TLSv1.3 hello\nback {64 * 65536}\n")

    def cut(s, n):
        read_request(s)
        s.sendall(b"HTTP/1.1 200 OK\r\n\r\nhalf")
        s.close()  # Without a word, as somebody on the way could do it.
    with Tiny(cut, server) as tiny:
        said = client("ask", "GET", f"https://localhost:{tiny.port}/", f"ca={path('ca.pem')}", env=env)
        check("a body that is cut off under TLS is an error" + note, said.startswith("error no complete answer"), said)

    def whole(s, n):
        read_request(s)
        s.sendall(b"HTTP/1.1 200 OK\r\n\r\nwhole")
        s.unwrap()
    with Tiny(whole, server) as tiny:
        said = client("ask", "GET", f"https://localhost:{tiny.port}/", f"ca={path('ca.pem')}", env=env)
        check("one that ends as it should" + note, said.endswith("whole\n"), said)

    def hello(s, n):
        s.sendall(s.recv(100))
        s.recv(100)
    with Tiny(hello, server) as tiny:
        same("connections one after the other" + note, client("often", f"localhost:{tiny.port}", 50, f"ca={path('ca.pem')}", env=env), "good 50\n")

    # The client reads late, so much of this waits on its way when the connection ends.
    def much(how):
        def serve(s, n):
            s.recv(100)
            s.sendall(b"x" * 300_000)
            how(s)
        return serve

    def reset(s):
        time.sleep(0.2)
        s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))

    def in_a_record(s, n):
        come, go = ssl.MemoryBIO(), ssl.MemoryBIO()
        o = server.wrap_bio(come, go, server_side=True)

        def until(step):
            while True:
                try:
                    return step()
                except ssl.SSLWantReadError:
                    s.sendall(go.read())
                    come.write(s.recv(65536))
        until(o.do_handshake)
        until(lambda: o.read(100))
        o.write(b"\r\n")  # As large as a goodbye.
        o.write(b"x" * 1000)
        s.sendall(go.read()[:-500])
    for name, serve, context_of, want in (("a proper end", much(lambda s: s.unwrap()), server, "end after 300000\n"), ("an end without a word", much(lambda s: None), server, "cut off\n"),
                                          ("a reset", much(reset), server, "cut off\n"), ("an end within a record", in_a_record, None, "cut off\n")):
        with Tiny(serve, context_of) as tiny:
            same(f"{name} for who reads late" + note, client("pull", f"localhost:{tiny.port}", f"ca={path('ca.pem')}", env=env), want)

    def count(s, n):
        time.sleep(0.3)
        size = 0
        while data := s.recv(65536):
            size += len(data)
        tiny.asked.append(size)
    for end in ("shutdown", "close"):
        with Tiny(count, server) as tiny:
            said = client("push", f"localhost:{tiny.port}", 1_000_000, f"ca={path('ca.pem')}", f"end={end}", env=env)
            for _ in range(100):
                if tiny.asked:
                    break
                time.sleep(0.1)
            same(f"all that was said before the {end} arrives" + note, (said, tiny.asked), ("", [1_000_000]))
    with Tiny(lambda s, n: (read_request(s), s.sendall(f"HTTP/1.1 302 Found\r\nLocation: http://127.0.0.1:{tiny.port}/\r\nContent-Length: 0\r\n\r\n".encode()), s.unwrap()), server) as tiny:
        said = client("ask", "GET", f"https://localhost:{tiny.port}/", f"ca={path('ca.pem')}", env=env)
        check("no redirect from https to http" + note, "which is not encrypted" in said, said)

    with App("secure-echo", *good, path="tests/net/client.snru", env=env) as app:
        with context.wrap_socket(connect(app.port), server_hostname="localhost") as s:
            # In one thread: two that use one connection of Python's `ssl` break it.
            data = random.Random(3).randbytes(3_000_000)
            sent, back = 0, b""
            s.setblocking(False)
            while len(back) < len(data):
                ready = select.select([s], [s] if sent < len(data) else [], [], 0 if s.pending() else 20)
                if not any(ready):
                    break
                try:
                    if ready[1]:
                        sent += s.send(data[sent:sent + 16384])
                except (ssl.SSLWantReadError, ssl.SSLWantWriteError):
                    pass
                try:
                    piece = s.recv(65536)
                    if not piece:
                        break
                    back += piece
                except (ssl.SSLWantReadError, ssl.SSLWantWriteError):
                    pass
            check("std::tls as a server" + note, back == data, len(back))


# ---------------------------------------------------------------- WebSockets


class WebSocket:
    """A small client."""

    def __init__(self, port, path="/ws", *headers, key=None):
        self.s = connect(port)
        key = key or base64.b64encode(os.urandom(16)).decode()
        self.s.sendall(get(path, "Upgrade: websocket", "Connection: keep-alive, Upgrade", "Sec-WebSocket-Version: 13", "Sec-WebSocket-Key: " + key, *headers))
        head = b""
        while b"\r\n\r\n" not in head:
            piece = self.s.recv(1)
            if not piece:
                break
            head += piece
        self.head = head.decode()
        accept = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
        self.open = head.startswith(b"HTTP/1.1 101 ") and f"\r\nSec-WebSocket-Accept: {accept}\r\n" in self.head

    @staticmethod
    def frame(op, data=b"", last=True, mask=b"\x11\x22\x33\x44", bits=0, size=None):
        n = len(data) if size is None else size
        head = bytes([op | (128 if last else 0) | bits])
        flag = 128 if mask else 0
        head += bytes([flag | n]) if n < 126 else bytes([flag | 126]) + struct.pack(">H", n) if n < 65536 else bytes([flag | 127]) + struct.pack(">Q", n)
        if mask:
            data = bytes(b ^ mask[i % 4] for i, b in enumerate(data)) if len(data) < 100_000 else (int.from_bytes(data, "big") ^ int.from_bytes((mask * (len(data) // 4 + 1))[:len(data)], "big")).to_bytes(len(data), "big")
        return head + (mask or b"") + data

    def send(self, *args, **more):
        self.s.sendall(self.frame(*args, **more))

    def exactly(self, n):
        out = b""
        while len(out) < n:
            piece = self.s.recv(n - len(out))
            if not piece:
                raise EOFError
            out += piece
        return out

    def receive(self):
        """The kind and the data of the next frame, or the end."""
        try:
            first, second = self.exactly(2)
            assert first & 128 and not first & 112 and second < 128, (first, second)
            n = second
            if n == 126:
                n = struct.unpack(">H", self.exactly(2))[0]
                assert n > 125
            elif n == 127:
                n = struct.unpack(">Q", self.exactly(8))[0]
                assert n > 65535
            return first & 15, self.exactly(n)
        except (EOFError, ConnectionError):
            return "end"

    def end(self):
        """The code that the server ends with."""
        while (got := self.receive()) != "end":
            if got[0] == 8:
                code = struct.unpack(">H", got[1][:2])[0]
                same("nothing after the end", self.receive(), "end")
                return code
        return "no code"


def part_websocket():
    with App("ws_most=100000", "ws_ping=300") as app:
        p = app.port
        w = WebSocket(p, key="dGhlIHNhbXBsZSBub25jZQ==")
        check("the key of the standard", w.open and "s3pPLMBiTxaQ9kYGzzhZRbK+xOo=" in w.head, w.head)
        for text in ("hello", "", "\u00e9\u20ac\U0001F600", "a" * 125, "a" * 126, "a" * 65535, "a" * 65536, "a" * 100000):
            w.send(1, text.encode())
            same(f"a text of {len(text)}", w.receive(), (1, text.encode()))
        w.send(2, bytes(range(256)))
        same("bytes", w.receive(), (2, bytes(range(256))))
        w.send(1, b"one ", last=False)
        w.send(9, b"are you there")
        w.send(0, b"two ", last=False)
        w.send(0, b"", last=False)
        w.send(10, b"nobody asked")
        w.send(0, b"three")
        same("a ping between parts", w.receive(), (10, b"are you there"))
        same("a text in parts", w.receive(), (1, b"one two three"))
        w.send(1, "\u20ac".encode()[:1], last=False)
        w.send(0, "\u20ac".encode()[1:])
        same("a character in two parts", w.receive(), (1, "\u20ac".encode()))
        for byte in w.frame(1, b"drops") + w.frame(1, b"by drop"):
            w.s.sendall(bytes([byte]))
        same("byte after byte", (w.receive(), w.receive()), ((1, b"drops"), (1, b"by drop")))
        w.s.sendall(b"".join(w.frame(1, b"%d" % i) for i in range(500)))
        same("many at once", [w.receive() for _ in range(500)], [(1, b"%d" % i) for i in range(500)])
        w.send(8, struct.pack(">H", 1000) + b"bye")
        same("the end is said back", w.end(), 1000)

        def ends(*frames):
            w = WebSocket(p)
            w.s.sendall(b"".join(frames))
            return w.end()

        f = WebSocket.frame
        for name, code, frames in (
            ("an end without a code", 1000, [f(8)]),
            ("an end of its own", 3000, [f(8, struct.pack(">H", 3000))]),
            ("a code of one byte", 1002, [f(8, b"\3")]),
            ("a code that nobody may send", 1002, [f(8, struct.pack(">H", 1005))]),
            ("a reason that is no text", 1002, [f(8, struct.pack(">H", 1000) + b"\xff")]),
            ("no mask", 1002, [f(1, b"x", mask=None)]),
            ("an extension", 1002, [f(1, b"x", bits=64)]),
            ("an unknown kind", 1002, [f(3, b"x")]),
            ("an unknown kind that comes alone", 1002, [f(11, b"x")]),
            ("a ping in parts", 1002, [f(9, b"x", last=False)]),
            ("a long ping", 1002, [f(9, b"x" * 126)]),
            ("a part of nothing", 1002, [f(0, b"x")]),
            ("a message in another one", 1002, [f(1, b"x", last=False), f(1, b"x")]),
            ("a text that is no UTF-8", 1007, [f(1, b"\xc3\x28")]),
            ("half a pair", 1007, [f(1, b"\xed\xa0\x80")]),
            ("half a character", 1007, [f(1, b"\xe2\x82")]),
            ("a long message", 1009, [f(1, b"", size=100001)]),
            ("a very long message", 1009, [f(2, b"", size=1 << 62)]),
            ("a long message in parts", 1009, [f(2, b"x" * 60000, last=False), f(0, b"x" * 60000)]),
            ("a function that returns", 1000, [f(1, b"close"), f(8, struct.pack(">H", 1000))]),
        ):
            same(name, ends(*frames), code)

        w = WebSocket(p)
        start = time.monotonic()
        same("a quiet client is asked", w.receive()[0], 9)
        w.send(10)
        same("and asked again", w.receive()[0], 9)
        same("and then given up", w.end(), 1001)
        check("in time", 0.8 < time.monotonic() - start < 6, time.monotonic() - start)
        w = WebSocket(p)
        w.s.close()
        same("a client that is gone", one(p, HELLO).status, 200)

        origin = lambda o, path="/ws": WebSocket(p, path, "Origin: " + o).head.split(" ")[1]
        same("pages of other sites", [origin("http://x"), origin("https://X"), origin("http://evil.example"), origin("null"), origin("http://x.evil.example"), origin("http://evil.example", "/ws-open")], ["101", "101", "403", "403", "403", "101"])
        plain = lambda *h, **m: one(p, get("/ws", *h, **m)).status
        up = ("Upgrade: websocket", "Connection: Upgrade", "Sec-WebSocket-Version: 13", "Sec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==")
        same("no WebSocket", [plain(), plain(*up[1:]), plain(up[0], *up[2:]), plain(*up[:2], up[3]), plain(*up[:3]), plain(*up[:3], "Sec-WebSocket-Key: short"), plain(*up, version="1.0")], [426, 426, 426, 426, 400, 400, 400])
        same("an old version hears the right one", one(p, get("/ws", up[0], up[1], up[3], "Sec-WebSocket-Version: 8")).headers["sec-websocket-version"], ["13"])
        with connect(p) as s:
            s.sendall(HELLO + get("/ws", *up) + f(1, b"right away") + f(8))
            data = rest(s)
            check("a message together with the request", data.count(b"HTTP/1.1") == 2 and b"\x81\x0aright away" in data and data.endswith(b"\x88\x02\x03\xe8"), data)
        w = WebSocket(p)
        w.send(1, b"x")
        w.receive()
        app.process.send_signal(signal.SIGTERM)
        same("a server that stops says so", w.end(), 1001)
        same("and ends", app.process.wait(60), 0)


class Meets:
    """A server that takes one connection for a WebSocket, answers as `head` says, and sends `frames`. `heard` is what comes after
    that, frame by frame, until the client ends the connection."""

    def __init__(self, *frames, head=None, then=b""):
        self.listener = socket.create_server(("127.0.0.1", 0))
        self.port = self.listener.getsockname()[1]
        self.heard, self.asked, self.masks = [], "", []
        self.thread = threading.Thread(target=self.run, args=(frames, head, then), daemon=True)
        self.thread.start()

    def run(self, frames, head, then):
        s, _ = self.listener.accept()
        with s, s.makefile("rb") as f:
            s.settimeout(10)
            while (line := f.readline()) not in (b"\r\n", b""):
                self.asked += line.decode("latin1")
            key = re.search("(?i)sec-websocket-key: (.*)\r", self.asked)[1]
            proof = base64.b64encode(hashlib.sha1((key + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11").encode()).digest()).decode()
            head = head or "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: PROOF\r\n\r\n"
            try:
                s.sendall(head.replace("PROOF", proof).encode() + b"".join(frames))
                if not head.endswith("\r\n\r\n"):
                    return
                while len(h := f.read(2)) == 2:
                    size = h[1] & 127
                    size = struct.unpack(">H", f.read(2))[0] if size == 126 else struct.unpack(">Q", f.read(8))[0] if size == 127 else size
                    mask = f.read(4) if h[1] & 128 else None
                    self.masks.append(mask)
                    data = f.read(size)
                    self.heard.append((h[0], bytes(b ^ mask[i % 4] for i, b in enumerate(data)) if mask else data))
                    if h[0] == 0x88:
                        break
                    if h[0] == 0x81:
                        s.sendall(then)
            except OSError:
                pass
        self.listener.close()


def part_meeting():
    """The client of WebSockets, against a server that does all that is allowed, and more. `tests/web/net.snru` has the rest."""
    def f(op, data=b"", last=True, mask=None):
        return WebSocket.frame(op, data, last=last, mask=mask)

    def meet(*frames, args=(), **more):
        server = Meets(*frames, **more)
        out = client("meet", f"ws://127.0.0.1:{server.port}/x?y=1", *args)
        server.thread.join(10)
        return server, out

    code = lambda n, why=b"": struct.pack(">H", n) + why
    server, out = meet(f(1, b"one ", last=False), f(9, b"alive?"), f(0, b"two"), f(10, b"x"), f(2, bytes(range(256)) * 300), f(1), f(8, code(4000, b"enough")))
    same("messages of a server", out, "text one two\nbytes 76800\ntext \nend 4000 enough\n")
    same("what it hears", server.heard, [(0x8a, b"alive?"), (0x88, code(4000))])
    check("all of it with a mask, and none twice", None not in server.masks and len(set(server.masks)) == 2, server.masks)
    check("what it is asked", server.asked.startswith("GET /x?y=1 HTTP/1.1\r\nHost: 127.0.0.1:") and "\r\nSec-WebSocket-Version: 13\r\n" in server.asked, server.asked)
    server, out = meet(args=["say=" + "a" * 70000, "header=X-One", "value=1"], then=f(1, b"back") + f(8))
    same("a long text", (out, server.heard), ("text back\nend 1005 \n", [(0x81, b"a" * 70000), (0x88, code(1000))]))
    check("with a header", "\r\nX-One: 1\r\n" in server.asked, server.asked)
    for name, number, frames in (
        ("a mask", 1002, [f(1, b"x", mask=b"abcd")]),
        ("a part of nothing", 1002, [f(0, b"x")]),
        ("a text that is no UTF-8", 1007, [f(1, b"\xff")]),
        ("a code that nobody may send", 1002, [f(8, code(1006))]),
        ("a message that is too long", 1009, [f(1, b"x" * (1 << 20) + b"x")]),
    ):
        server, out = meet(*frames)
        same(f"{name} ends it", (server.heard[-1][0], server.heard[-1][1][:2], out.split(" ")[:2]), (0x88, code(number), ["end", str(number)]))
    server, out = meet(f(1, b"x"), args=["quiet=100"])
    same("a server that says nothing is asked", (server.heard[0], out), ((0x89, b""), "text x\nend 1001 \n"))
    at = lambda server: f"error no WebSocket at http://127.0.0.1:{server.port}/x?y=1: "
    for name, head, why in (
        ("a page", "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n", "it answers with the status 200"),
        ("a redirect", "HTTP/1.1 302 Found\r\nLocation: /\r\nContent-Length: 0\r\n\r\n", "it answers with the status 302"),
        ("no proof", "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n\r\n", "it does not answer as one"),
        ("a wrong proof", "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: xPROOF\r\n\r\n", "it does not answer as one"),
        ("something else", "220 mail.example is ready\r\n\r\n", "it does not answer in HTTP/1.1"),
        ("an end", "HTTP/1.1 101", "the connection ended"),
    ):
        server, out = meet(head=head, args=["say=x"])
        same(f"{name} is no WebSocket", out, at(server) + why + "\n")


# ---------------------------------------------------------------- workers and signals


def alive(pid):
    """Not one that has ended and that nobody waits for, as in a container without `init`."""
    try:
        os.kill(pid, 0)
        with open(f"/proc/{pid}/stat") as f:
            return f.read().rpartition(")")[2].split()[0] != "Z"
    except ProcessLookupError:
        return False
    except OSError:
        return True


def gone(pids, within=5):
    end = time.monotonic() + within
    while time.monotonic() < end and any(map(alive, pids)):
        time.sleep(0.02)
    return not any(map(alive, pids))


def part_workers():
    pid = lambda port: int(one(port, get("/pid")).body)
    for sign in (signal.SIGTERM, signal.SIGINT):
        with App("workers=3") as app:
            crowd = [connect(app.port) for _ in range(60)]
            pids = collections.Counter()
            for s in crowd:
                s.sendall(get("/pid"))
            for s in crowd:
                pids[int(re.search(rb"\r\n\r\n(\d+)", s.recv(1000))[1])] += 1
            check("connections go to all workers", len(pids) == 3 and app.process.pid not in pids, pids)
            crowd[0].sendall(get("/sleep/400"))
            crowd[1].sendall(b"GET /hel")
            time.sleep(0.1)
            start = time.monotonic()
            app.process.send_signal(sign)
            text = rest(crowd[0])
            check("a request that runs is finished", text.endswith(b"slept") and b"\r\nConnection: close\r\n" in text, text)
            same("the server ends", app.process.wait(60), 0)
            check("in time", time.monotonic() - start < 14, time.monotonic() - start)
            check("and its workers too", gone(pids), pids)
            check("connections that wait are ended", rest(crowd[2]) in (b"", b"<no end>"))
            for s in crowd:
                s.close()
    with App("workers=2") as app:
        first = pid(app.port)
        while pid(app.port) == first:
            pass
        os.kill(first, signal.SIGKILL)
        good = 0
        for _ in range(40):
            try:
                good += one(app.port, HELLO).status == 200
            except (AssertionError, OSError):
                pass
            time.sleep(0.01)
        check("a worker that dies takes no others with it", good >= 38, good)
        seen = set()
        end = time.monotonic() + 5
        while len(seen) < 2 and time.monotonic() < end:
            seen.add(pid(app.port))
        check("and is replaced", len(seen) == 2 and first not in seen, (first, seen))
        check("which is printed", "a worker of the server ended; starting another" in app.errors(), app.errors())
        os.kill(app.process.pid, signal.SIGKILL)
        check("workers do not outlive the first process", gone(seen))
    # The signal finds workers in every state between their first instruction and their first
    # connection. Before the server has handlers, it ends the program.
    for i in range(20 if ARGS.short else 60):
        with App("workers=3", "stop_ms=3000") as app:
            time.sleep(i % 10 / 5000)
            status, took = app.stop()
            if not check("a server ends that is told so right after its start", status in (0, -signal.SIGTERM) and took < 2, (status, took)):
                break
    with App("workers=2", "stop_ms=3000", first=lambda: signal.signal(signal.SIGTERM, signal.SIG_IGN)) as app:
        one(app.port, HELLO)
        status, took = app.stop(signal.SIGINT)
        told = check("one that ignores SIGTERM ends with SIGINT", status == 0 and took < 2, (status, took))
    # Saanru 0.2.1 fails the check above. Here it would send SIGTERM to -1, which is every process
    # of the user. No limit holds for root.
    if told and os.geteuid():
        most = resource.getrlimit(resource.RLIMIT_NPROC)[1]
        with App("workers=2", "stop_ms=3000", first=lambda: resource.setrlimit(resource.RLIMIT_NPROC, (1, most))) as app:
            time.sleep(0.3)
            check("a worker that cannot start is printed", "cannot start a worker: Resource temporarily unavailable" in app.errors(), app.errors())
            if hasattr(resource, "prlimit"):
                resource.prlimit(app.process.pid, resource.RLIMIT_NPROC, (most, most))
                same("and starts later", one(app.port, HELLO).body, b"hello")
            status, took = app.stop()
            check("and such a server ends too", status == 0 and took < 2, (status, took))
    for workers in ("1", "2"):
        with App(f"workers={workers}", "stop_ms=300") as app:
            with connect(app.port) as s:
                s.sendall(get("/sleep/20000"))
                time.sleep(0.1)
                status, took = app.stop()
                check(f"what takes too long is broken off, {workers} worker(s)", status == 0 and 0.25 < took < 3, (status, took))
    with App() as app:
        with connect(app.port) as s:
            s.sendall(get("/sleep/300") + HELLO)
            time.sleep(0.1)
            app.process.send_signal(signal.SIGTERM)
            got = answers(rest(s))
            same("after the running request the connection ends", (got[0].body, len(got)), (b"slept", 1))
        same("one process", app.process.wait(60), 0)
        check("nobody listens any more", client("ask", "GET", f"http://127.0.0.1:{app.port}/").startswith("error cannot connect"))
    path = os.path.join(TMP, "server.sock")
    with subprocess.Popen([build("tests/net/app.snru"), "address=unix:" + path, "workers=2"], stdout=subprocess.PIPE, text=True) as process:
        process.stdout.readline()
        with socket.socket(socket.AF_UNIX) as s:
            s.connect(path)
            s.sendall(get("/hello", "Connection: close"))
            same("a server on a unix socket", rest(s)[-5:], b"hello")
        process.terminate()
        same("ends", process.wait(60), 0)
    check("and takes its name away", not os.path.exists(path))
    if shutil.which("openssl"):
        c = certificates()
        with App("workers=2", f"cert={c}/good.pem", f"key={c}/good.key") as app:
            ctx = ssl.create_default_context(cafile=f"{c}/ca.pem")
            session, reused = None, 0
            for _ in range(10):
                with ctx.wrap_socket(connect(app.port), server_hostname="localhost", session=session) as s:
                    s.sendall(HELLO)
                    s.recv(1000)
                    session = s.session
                    reused += s.session_reused
            check("a ticket is good for every worker", reused == 9, reused)


# ---------------------------------------------------------------- the example


def part_example():
    """The application in examples/web, as a browser uses it."""
    board = os.path.join(TMP, "board.jsonl")

    def start():
        return App(path="examples/web/main.snru", env={"PORT": "0", "BOARD": board})

    def api(port, method, path, body=None, kind="application/json"):
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        c.request(method, path, body, {"Content-Type": kind} if body is not None else {})
        r = c.getresponse()
        text = r.read().decode()
        c.close()
        return r.status, json.loads(text) if r.headers["content-type"] == "application/json" else text

    with start() as app:
        p = app.port
        status, page = api(p, "GET", "/")
        check("the page", status == 200 and '<script src="app.js">' in page, page)
        same("what belongs to it", [api(p, "GET", x)[0] for x in ("/app.js", "/style.css", "/main.snru", "/../main.snru")], [200, 200, 404, 404])
        same("an empty board", api(p, "GET", "/api/notes"), (200, []))
        w = WebSocket(p, path="/live")
        same("an open page gets the list", w.receive(), (1, b"[]"))
        note = {"id": 1, "text": 'say "h\u00e9llo"\n<b>'}
        same("a note", api(p, "POST", "/api/notes", json.dumps({"text": note["text"]}, ensure_ascii=False).encode()), (201, note))
        same("the open page hears of it", json.loads(w.receive()[1]), [note])
        same("wrong ones", [api(p, "POST", "/api/notes", b)[0] for b in ("", "{}", '{"text": " "}', json.dumps({"text": "a" * 1001}))], [400] * 4)
        same("one from another site", api(p, "POST", "/api/notes", '{"text": "x"}', "text/plain")[0], 400)
        same("a second one", api(p, "POST", "/api/notes", '{"text": "two"}'), (201, {"id": 2, "text": "two"}))
        same("the page again", json.loads(w.receive()[1]), [note, {"id": 2, "text": "two"}])
        same("removing", [api(p, "DELETE", "/api/notes/" + x)[0] for x in ("2", "2", "x")], [204, 404, 404])
        same("and again", json.loads(w.receive()[1]), [note])
        w.send(8, struct.pack(">H", 1000))
        w.end()
        same("it ends", app.stop()[0], 0)
    with start() as app:
        same("the notes are still there", api(app.port, "GET", "/api/notes"), (200, [note]))


def part_js():
    """Handlers that use JavaScript, whose event loop is that of Node.js."""
    if not shutil.which("node"):
        print("js: skipped, there is no `node`")
        return
    with_language("tests/net/js.snru", "Error: no")
    # Saanru 0.2.3 gives back the handler of Node.js in a way that never ends on macOS.
    for sign in (signal.SIGTERM, signal.SIGINT):
        with App("end_ms=1500", path="tests/net/js.snru", keeps=True) as app:
            # The fixture publishes its port before run() installs the signal handlers.
            same("js: the server is handling requests", one(app.port, get("/plain")).body, b"plain")
            app.process.send_signal(sign)
            said = app.process.stdout.readline()
            status, took = app.stop(sign, within=5)
            check("js: a second signal ends it at once", said == "ended\n" and status == -sign and took < 1, (said, status, took))
    r = subprocess.run([build("tests/net/js.snru"), "workers=2"], capture_output=True, text=True, timeout=120)
    check("js: workers are refused", r.returncode == 1 and "Node.js cannot be copied; leave out `workers`" in r.stderr, r)


def part_python():
    """Handlers that use Python."""
    try:
        subprocess.run([shutil.which("python3-config") or sys.executable, "--embed", "--ldflags"], capture_output=True, check=True)
    except (OSError, subprocess.CalledProcessError):
        print("python: skipped, there is no `python3-config --embed`")
        return
    with_language("tests/net/python.snru", "ValueError: no")
    # Python is there before the copies are made, or each worker starts its own.
    for early in ("early=1", ""):
        with App("workers=2", early, path="tests/net/python.snru", keeps=True) as app:
            crowd = [connect(app.port) for _ in range(40)]
            for s in crowd:
                s.sendall(get("/join/a/b") + get("/later/50", "Connection: close"))
            got = [[g.body for g in answers(rest(s))] for s in crowd]
            same(f"python: in workers {early}", got, [[b"a+b", b"later 7"]] * 40)
            same(f"python: which end {early}", app.stop()[0], 0)


def with_language(path, error):
    name = os.path.basename(path)[:-3]
    with App(path=path, keeps=True) as app:
        p = app.port
        text = lambda path: one(p, get(path)).body.decode()
        same(f"{name}: no foreign code", text("/plain"), "plain")
        same(f"{name}: a call", [text(f"/join/{i}/b") for i in range(200)], [f"{i}+b" for i in range(200)])
        same(f"{name}: calls at once", [g.body for g in answers(ask(p, get("/join/a/b") * 500))], [b"a+b"] * 500)
        same(f"{name}: a wait", text("/later/50"), "later 7")
        # Many wait there while others get an answer.
        crowd = [connect(p) for _ in range(100)]
        start = time.monotonic()
        for s in crowd:
            s.sendall(get("/later/400", "Connection: close"))
        same(f"{name}: an answer while others wait", (text("/plain"), text("/join/x/y"), time.monotonic() - start < 0.35), ("plain", "x+y", True))
        good = sum(answers(rest(s))[0].body == b"later 7" for s in crowd)
        took = time.monotonic() - start
        check(f"{name}: 100 waits at once", good == 100 and took < 3, (good, took))
        for s in crowd:
            s.close()
        same(f"{name}: it asks its own server", text(f"/ask/{p}"), "asked: later 7")
        same(f"{name}: a stream with waits", text("/parts"), "".join(f"part {i}\n" for i in range(5)))
        said = text("/caught")
        check(f"{name}: an error that is caught", said.startswith("error ") and "no" in said, said)
        same(f"{name}: one that is not", (one(p, get("/thrown")).status, text("/plain")), (500, "plain"))
        check(f"{name}: and what it says", error in app.errors(), app.errors())
        same(f"{name}: a handler that fails while its task waits", ([one(p, get("/give-up")).status for _ in range(3)], text("/join/a/b")), ([500] * 3, "a+b"))
        # Nobody comes for a while, so both loops sleep.
        time.sleep(1.2)
        same(f"{name}: after a pause", text("/later/1"), "later 7")
        with connect(p) as s, connect(p) as quiet:
            s.sendall(get("/later/600"))
            time.sleep(0.2)
            app.process.send_signal(signal.SIGTERM)
            same(f"{name}: a request that runs is finished", answers(rest(s))[0].body, b"later 7")
            same(f"{name}: and who only waits is not kept", rest(quiet), b"")
        app.process.wait(60)
        same(f"{name}: SIGTERM ends it", (app.process.returncode, app.process.stdout.read()), (0, "ended\n"))
    with App("stop_ms=500", path=path, keeps=True) as app:
        with connect(app.port) as s:
            s.sendall(get("/later/60000"))
            time.sleep(0.2)
            same(f"{name}: nor is it kept by a wait that is too long", app.stop(signal.SIGINT)[0], 0)
    if shutil.which("openssl"):
        c = certificates()
        with App(f"cert={c}/good.pem", f"key={c}/good.key", path=path, keeps=True) as app:
            for _ in range(3):
                with ssl.create_default_context(cafile=c + "/ca.pem").wrap_socket(connect(app.port), server_hostname="localhost") as s:
                    s.sendall(get("/join/a/b") + get("/later/30") + get("/plain", "Connection: close"))
                    same(f"{name}: over TLS", [g.body for g in answers(rest(s))], [b"a+b", b"later 7", b"plain"])


PARTS = {name[5:]: f for name, f in list(globals().items()) if name.startswith("part_")}


def main():
    global ARGS, TMP
    # Whoever starts this in the background may have it ignored, and then the servers do so too, as they should.
    signal.signal(signal.SIGINT, signal.default_int_handler)
    p = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    p.add_argument("parts", nargs="*", metavar="part")
    p.add_argument("--short", action="store_true")
    p.add_argument("--runs", type=int)
    p.add_argument("--seed", type=int, default=1)
    p.add_argument("--cc-flags", default="")
    p.add_argument("--simulator", metavar="DEVICE", help="the clients run on this iPhone of the simulator")
    p.add_argument("--times", action="store_true", help="say how long each part took")
    ARGS = p.parse_args()
    ARGS.runs = ARGS.runs or (60 if ARGS.short else 300)
    if unknown := set(ARGS.parts) - set(PARTS):
        sys.exit(f"error: no such part: {', '.join(unknown)}; there are {', '.join(PARTS)}")
    with tempfile.TemporaryDirectory(prefix="saanru-net-") as TMP:
        TMP = os.path.realpath(TMP)
        for name in ARGS.parts or PARTS:
            start = time.monotonic()
            try:
                PARTS[name]()
            except (AssertionError, OSError, ValueError, KeyError, RuntimeError, subprocess.TimeoutExpired) as e:
                line = [t for t in traceback.extract_tb(e.__traceback__) if t.filename == __file__][-1].lineno
                check(f"{name} runs to its end", False, f"{e!r} in line {line}")
            if ARGS.times:
                print(f"{name}: {time.monotonic() - start:.1f} s", flush=True)
    print(f"net: {checks - failures} of {checks} checks passed")
    sys.exit(failures > 0)


if __name__ == "__main__":
    main()
