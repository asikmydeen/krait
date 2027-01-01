"""What `net.py --measure` prints: requests of a page against those of plain JavaScript, the size of the client, and the server."""
import gzip
import http.client
import re
import shutil
import statistics
import subprocess
import time

from ui_page import Chrome

ROUNDS = 7
# The same as `net_speed.snru`, with what is there in JavaScript.
PLAIN = """(async () => {
  const body = async url => (await (await fetch(url)).arrayBuffer()).byteLength, out = [];
  let size = 0;
  for (let i = 0; i < 50; i++) size += await body("/hello");
  let start = performance.now();
  for (let i = 0; i < 1000; i++) size += await body("/hello");
  out.push(["small", performance.now() - start]);
  start = performance.now();
  for (let k = 0; k < 10; k++) for (const n of await Promise.all(Array.from({ length: 100 }, () => body("/hello")))) size += n;
  out.push(["together", performance.now() - start]);
  start = performance.now();
  for (let i = 0; i < 10; i++) size += await body("/large/20000000");
  out.push(["large", performance.now() - start]);
  return out;
})()"""
WORK = {"small": ("a small request, one after the other", 1000), "together": ("a small request, 100 at once", 1000), "large": ("20 MB", 10)}


def requests(chrome, url):
    ours, theirs = {}, {}
    for _ in range(ROUNDS):
        p = chrome.open(url + "/files/")
        while "done" not in (said := p.said()):
            time.sleep(0.05)
        for what, ms in re.findall(r"^(small|together|large) (\d+)$", said, re.M):
            ours.setdefault(what, []).append(float(ms))
        for what, ms in p.js(PLAIN):
            theirs.setdefault(what, []).append(ms)
        p.close()
    print(f"requests of a page, medians of {ROUNDS} rounds:")
    for what, (name, count) in WORK.items():
        a, b = (statistics.median(x[what]) / count for x in (ours, theirs))
        print(f"  {name}: {a:.3f} ms, plain JavaScript {b:.3f} ms")


def files(url):
    print("files of the page from the server, medians of 300:")
    c = http.client.HTTPConnection("127.0.0.1", int(url.rsplit(":")[-1]))
    for name in ("index.html", "app.js", "app.wasm"):
        mark = ""
        for how in ("as it is", "gzip", "br", "known already"):
            headers = {"If-None-Match": mark} if how == "known already" else {} if how == "as it is" else {"Accept-Encoding": how}
            times = []
            for _ in range(300):
                start = time.perf_counter()
                c.request("GET", "/files/" + name, headers=headers)
                r = c.getresponse()
                size = len(r.read())
                times.append(time.perf_counter() - start)
            mark = mark or r.headers["etag"]
            print(f"  {name}, {how}: {size:,} bytes in {statistics.median(times) * 1000:.3f} ms, status {r.status}")


def sizes(saanru, tmp, page):
    task = "let t = async { sleep_ms(1); 1 }; println(t.await);"
    get = task + ' println(std::http::get("/x").is_ok());'
    talk = get + ' if let std::result::Result::Ok(ws) = std::http::connect("ws://x/") { ws.send("x"); ws.receive(); ws.close(); }'
    print("size of the client, compressed with brotli:")
    for name, line in (("a program with a task", task), ("with `std::http::get`", get), ("with a WebSocket as well", talk)):
        source, folder = tmp / "size.snru", tmp / "size"
        source.write_text(f"mod std;\nfn main() {{ {line} }}\n")
        page(saanru, source, folder)
        wasm, script = (len(subprocess.run(["brotli", "-q", "11", "-c", folder / f], capture_output=True).stdout) for f in ("app.wasm", "app.js"))
        print(f"  {name}: app.wasm {wasm:,}, app.js {script:,}")


def measure(saanru, tmp, args):
    from net import App, native, page
    if not shutil.which("brotli"):
        print("needs brotli")
        return 1
    server, dist = native(saanru, "tests/net/app.snru", tmp / "app"), tmp / "dist"
    page(saanru, "tests/web/net_speed.snru", dist)
    for f in list(dist.iterdir()):
        subprocess.run(["brotli", "-k", "-q", "11", f], check=True)
        (dist / (f.name + ".gz")).write_bytes(gzip.compress(f.read_bytes(), 9))
    chrome = Chrome(args.browser)
    try:
        with App(server, f"folder={dist}") as app:
            requests(chrome, app.url)
            files(app.url)
    finally:
        chrome.close()
    sizes(saanru, tmp, page)
    return 0
