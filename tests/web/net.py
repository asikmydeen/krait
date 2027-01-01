#!/usr/bin/env python3
"""The client of `std::http` in a page: requests, streams and WebSockets do the same as in a native program.

`net.snru` asks a server of Saanru, `tests/net/app.snru`: as a native program, in Node.js and as a page in Chrome. What it prints
has to be the same. Lines that start with `own` are about what a browser does not allow, and are listed here.
Then come programs that are no page, what caches can do to a page that was built again, and `examples/web/notes`.

usage: python3 -B tests/web/net.py SAANRU [--browser FILE] [--node] [--measure]

--node leaves the browser out. --measure compares requests with those of plain JavaScript, and says how large the client is and
how long a server takes for the files.
"""
import argparse
import difflib
import http.server
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import node
from node import ROOT
from ui_page import Chrome, Failed

failures = 0

# What a page gets where a native program gets something else. HOME is the address of its server.
NO_ANSWER = "no answer from "
PAGE = {
    "other": NO_ANSWER + "OTHER/hello: the server cannot be reached, or does not allow pages of HOME (CORS); the console of the browser says which",
    "other, open": "200 open",
    "other, header": NO_ANSWER + "OTHER/open: the server cannot be reached, or does not allow pages of HOME (CORS); the console of the browser says which",
    "nobody": NO_ANSWER + "http://127.0.0.1:1/: the server cannot be reached, or does not allow pages of HOME (CORS); the console of the browser says which",
    "Cookie": NO_ANSWER + "/hello: a page cannot set the header `Cookie`, which the browser writes itself",
    "Origin": NO_ANSWER + "/hello: a page cannot set the header `Origin`, which the browser writes itself",
    "Sec-Fetch-Mode": NO_ANSWER + "/hello: a page cannot set the header `Sec-Fetch-Mode`, which the browser writes itself",
    "Referer": NO_ANSWER + "/hello: a page cannot set the header `Referer`, which the browser writes itself",
    "Date": NO_ANSWER + "/hello: a page cannot set the header `Date`, which the browser writes itself",
    "GET with a body": NO_ANSWER + "/tell: a browser sends no body with `GET`",
    "TRACE": NO_ANSWER + "/tell: the browser does not send this: Failed to construct 'Request': 'TRACE' HTTP method is unsupported.",
    "the redirect": NO_ANSWER + "/old: it is a redirect, and a browser does not show where to; leave out `follow(0)`",
    "the page": "200 hello",
    "ping": "a page of a browser cannot ask for a sign of life",
    "header": "no WebSocket at /ws: a page cannot send the header `X-One` with it; put what the server has to know into the address or the first message",
    "nobody there": "no WebSocket at http://127.0.0.1:1/: the server cannot be reached, or does not answer as a WebSocket; the console of the browser says more",
}
# Programs that are no page: a part of the message, and the line that it is about.
REFUSED = [
    ('std::http::serve("127.0.0.1:0", |r: &std::http::Request| -> std::http::Response { std::http::Response::text("") });', "`std::http::serve` does: it is no server"),
    ('let mut s = std::http::Server::new("127.0.0.1:0", |r: &std::http::Request| -> std::http::Response { std::http::Response::text("") }); s.run();', "`std::http::Server::run` does: it is no server"),
    ('std::net::listen("127.0.0.1:0");', "`std::net::listen` does: it is no server"),
    ('std::net::connect("127.0.0.1:1");', "`std::net::connect` does: it has no plain sockets; use `std::http::get`"),
    ('std::tls::connect("127.0.0.1:1");', "`std::tls::connect` does: the browser encrypts by itself"),
    ('let t = std::tls::Client::new();', "`std::tls::Client::new` does: the browser encrypts by itself"),
]


def check(name, ok, detail=""):
    global failures
    if not ok:
        failures += 1
        print(f"FAIL: {name}" + (f"\n{detail}" if detail else ""), flush=True)
    return ok


class App:
    """A server that prints its port."""

    def __init__(self, program, *args, folder=ROOT, env=None):
        self.log = tempfile.TemporaryFile("w+")
        self.process = subprocess.Popen([program, *args], cwd=folder, stdout=subprocess.PIPE, stderr=self.log, text=True, env={**os.environ, **(env or {})})
        line = self.process.stdout.readline()
        self.url = "http://127.0.0.1:" + re.search(r"\d+$", line)[0]

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.process.terminate()
        self.process.wait()
        self.process.stdout.close()
        self.log.close()


def native(saanru, source, out):
    p = subprocess.run([saanru, "build", source, "-o", out], cwd=ROOT, capture_output=True, text=True)
    if p.returncode:
        sys.exit(f"error: {source} does not build\n{p.stdout}{p.stderr}")
    return out


def page(saanru, source, folder):
    module, why = node.build(saanru, source, folder)
    if why:
        sys.exit(f"error: {source} does not build for the web\n{why}")
    return module


def apart(text):
    """What has to be the same, and what need not."""
    lines = text.splitlines()
    own = [re.match(r"own (.*)", l)[1] for l in lines if l.startswith("own ")]
    return [l for l in lines if not l.startswith("own ")], own


def compare(name, got, want):
    same, _ = apart(got)
    # A browser writes the names of header fields small.
    small = lambda lines: [re.sub(r"[A-Z][A-Za-z-]*(?=: )", lambda m: m[0].lower(), l) for l in lines]
    same, want = small(same), small(apart(want)[0])
    check(name, same == want, "\n".join(difflib.unified_diff(want, same, "native", name, lineterm="")))


def client(saanru, tmp, args):
    server = native(saanru, "tests/net/app.snru", tmp / "app")
    program = native(saanru, "tests/web/net.snru", tmp / "client")
    dist = tmp / "client-page"
    module = page(saanru, "tests/web/net.snru", dist)
    # Each has a server of its own, which counts.
    runs = [("Node.js", None)] + ([] if args.node else [("Chrome", Chrome(args.browser))])
    with App(server) as other:
        options = ["body=30000000", "other=" + other.url, f"folder={dist}"]
        with App(server, *options) as app:
            p = subprocess.run([program, app.url], capture_output=True, text=True, timeout=120)
        want = p.stdout
        if not check("the native client", p.returncode == 0 and want.endswith("the end\n"), want + p.stderr):
            return
        for name, chrome in runs:
            with App(server, *options) as app:
                if chrome is None:
                    status, got, err = run_node(module, app.url)
                    # Node.js takes the mark at the start of a text away. No browser may do that.
                    got = got.replace("text 6 \u00e9", "text 9 \ufeff\u00e9")
                    check(name, status == 0, f"status {status}\n{got[-1500:]}{err}")
                else:
                    try:
                        got = in_page(chrome, app.url + "/files/")
                        lines = dict(re.fullmatch(r"(%s) (.*)" % "|".join(sorted(map(re.escape, PAGE), key=len, reverse=True)), l).groups() for l in apart(got)[1])
                        for what, text in PAGE.items():
                            text = text.replace("OTHER", other.url).replace("HOME", app.url)
                            check(f"in a page, {what}", lines.get(what) == text, f"want {text}\ngot  {lines.get(what)}")
                    except Failed as e:
                        check(name, False, str(e))
                        got = ""
                    chrome.close()
                compare(name, got, want)


def run_node(module, url):
    p = subprocess.run(["node", *node.flags(), node.RUN, module], capture_output=True, text=True, timeout=120, env={**os.environ, "SAANRU_PAGE": url + "/files/"})
    return p.returncode, p.stdout, p.stderr


def in_page(chrome, url, end="the end", seconds=60):
    """What a page writes to the console until it says `end`."""
    p = chrome.open(url)
    until = time.time() + seconds
    while end not in (said := p.said()) and "runtime error" not in said:
        if time.time() > until:
            raise Failed(f"no end\n{said[-3000:]}")
        time.sleep(0.05)
    p.close()
    return said


def refused(saanru, tmp):
    for i, (line, part) in enumerate(REFUSED):
        source = tmp / f"refused{i}.snru"
        source.write_text(f"mod std;\nfn never() {{ {line} }}\nfn main() {{\n    println(1);\n    {line}\n}}\n")
        p = subprocess.run([saanru, "build", source, "--target", "web", "-o", tmp / f"refused{i}"], capture_output=True, text=True)
        check(f"refused: {line}", p.returncode == 1 and part in p.stderr and f"{source}:5:" in p.stderr and f"{source}:2:" not in p.stderr, p.stdout + p.stderr)
    # What a server and its page share may have both in it.
    source = tmp / "shared.snru"
    source.write_text("mod std;\nfn on_the_server() {\n" + "\n".join(f"    if true {{ {line} }}" for line, _ in REFUSED) + "\n}\nfn main() { println(\"fine\"); }\n")
    module, why = node.build(saanru, source, tmp / "shared")
    check("a file that a server and its page share", why is None and node.run(module)[:2] == (0, "fine\n"), why)


class Plain(http.server.SimpleHTTPRequestHandler):
    """A server that says nothing about caches. A browser guesses then, and asks for nothing again that is some days old."""
    asked = []

    def do_GET(self):
        self.asked.append(self.path)
        super().do_GET()

    def log_message(self, *_):
        pass


def caches(saanru, tmp, args):
    """A page that was built again never mixes files of the two builds."""
    source, dist = tmp / "twice.snru", tmp / "twice"
    (tmp / "saanru.toml").write_text('[package]\nname = "twice"\n\n[ui]\nstyles = ["twice.css"]\n')
    text = "mod std;\nuse std::ui::Ui;\nenum Msg { No }\nfn view(m: &i64) -> Ui<Msg> { ui { text(\"NAME\", class = \"own\") } }\nfn main() { println(\"NAME\"); std::ui::run(\"t\", 0, |m: &mut i64, msg: Msg| {}, view); }\n"

    def build(name, size):
        source.write_text(text.replace("NAME", name))
        (tmp / "twice.css").write_text(f".own {{ font-size: {size}px }}\n")
        page(saanru, source, dist)
        # As if it had been there for long, which makes the guess of a browser a long time.
        for f in dist.iterdir():
            os.utime(f, (time.time() - 1e7, time.time() - 1e7))

    build("first", 11)
    names = sorted(f.name for f in dist.iterdir())
    before = {f.name: f.stat().st_ino for f in dist.iterdir()}
    page(saanru, source, dist)
    check("a build without a change leaves the files", {f.name: f.stat().st_ino for f in dist.iterdir()} == before)
    (dist / "app.wasm.gz").write_bytes(b"old")
    (dist / "app.js.br").write_bytes(b"old")
    server = http.server.ThreadingHTTPServer(("127.0.0.1", 0), lambda *a: Plain(*a, directory=dist))
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"
    chrome = Chrome(args.browser)
    try:
        p = chrome.open(url)
        shows = "(e => e && e.textContent + getComputedStyle(e).fontSize)(document.querySelector('#app p'))"
        p.wait(shows + " == 'first11px'")
        Plain.asked.clear()
        p.js("location.href = location.pathname")
        time.sleep(0.5)
        p.wait(shows + " == 'first11px'")
        warm = [a for a in Plain.asked if "app." in a]
        check("the cache is warm", not warm, warm)
        build("second", 23)
        check("nothing old stays in the folder", sorted(f.name for f in dist.iterdir()) == names, sorted(f.name for f in dist.iterdir()))
        p.call("Page.reload")
        time.sleep(0.5)
        p.wait(shows + " == 'second23px'")
        # Somebody loads the page while its files are replaced: the old `app.js`, and the module of another build.
        script = (dist / "app.js").read_bytes()
        build("third", 31)
        (dist / "app.js").write_bytes(script)
        Plain.asked.clear()
        # One that has nothing of the second build any more.
        chrome.close()
        chrome = Chrome(args.browser)
        fresh = chrome.open(url + "?again")
        end = time.time() + 10
        while time.time() < end and "one build" not in fresh.said():
            time.sleep(0.05)
        times = sum(a.startswith("/?again") for a in Plain.asked)
        check("files that do not belong together are not used", "app.js and app.wasm on the server are not of one build" in fresh.said() and "third" not in fresh.said().split() and times == 2, f"{times} times, {fresh.said()}")
    except Failed as e:
        check("a page that was built again", False, str(e))
    finally:
        chrome.close()
        server.shutdown()


def example(saanru, tmp, args):
    """`examples/web/notes`: a server and its page out of one project."""
    folder = tmp / "notes"
    shutil.copytree(ROOT / "examples/web/notes", folder, ignore=shutil.ignore_patterns("dist", "notes.jsonl"))
    server = native(saanru, folder / "src/server.snru", tmp / "notes-server")
    page(saanru, folder / "src/page.snru", folder / "dist")
    kept = lambda: [json.loads(line)["text"] for line in (folder / "notes.jsonl").read_text().splitlines()]
    chrome = Chrome(args.browser)
    has = lambda text: f"!!document.body?.innerText.includes({json.dumps(text)})"
    try:
        with App(server, folder=folder, env={"PORT": "0"}) as app:
            port = app.url.rsplit(":")[-1]
            p = chrome.open(app.url)
            p.wait(has("0 kept"))
            for i, text in enumerate(["Buy tea", 'a "quote" \\ and \u00e9']):
                p.js("document.querySelector('input').focus()")
                p.call("Input.insertText", text=text)
                p.key("Enter")
                p.wait(has(text) + " && " + has(f"{i + 1} kept"))
            check("the example keeps notes", kept() == ["Buy tea", 'a "quote" \\ and \u00e9'], kept())
            p.click("document.querySelector('[aria-label=\"Remove Buy tea\"]')")
            p.wait(has("1 kept") + " && !" + has("Buy tea"))
            check("and forgets them", kept() == ['a "quote" \\ and \u00e9'], kept())
            p.call("Page.reload")
            time.sleep(0.3)
            p.wait(has('a "quote" \\ and \u00e9') + " && " + has("1 kept"))
        p.js("document.querySelector('input').focus()")
        p.call("Input.insertText", text="later")
        p.key("Enter")
        p.wait(has("the server cannot be reached") + " && " + has("Try again"))
        with App(server, folder=folder, env={"PORT": port}):
            p.click("[...document.querySelectorAll('button')].find(b => b.textContent == 'Try again')")
            p.wait("!" + has("Try again") + " && " + has("1 kept"))
    except Failed as e:
        check("the example", False, str(e))
    finally:
        chrome.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("saanru", nargs="?", default=ROOT / "target/release/saanru")
    parser.add_argument("--browser")
    parser.add_argument("--node", action="store_true")
    parser.add_argument("--measure", action="store_true")
    args = parser.parse_args()
    saanru = Path(args.saanru).resolve()
    if node.missing():
        print(f"skipped: needs {node.missing()}")
        return 0
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp).resolve()
        if args.measure:
            import net_speed
            return net_speed.measure(saanru, tmp, args)
        client(saanru, tmp, args)
        refused(saanru, tmp)
        if not args.node:
            caches(saanru, tmp, args)
            example(saanru, tmp, args)
    print("network of a page: " + (f"{failures} failed" if failures else "all as in a native program"))
    return failures > 0


if __name__ == "__main__":
    sys.exit(main())
