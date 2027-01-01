#!/usr/bin/env python3
"""Runs the programs of this folder against the same ones in other languages.

Every version has to give the same output, byte for byte, before anything is timed.
Times are medians of whole processes, which take turns. Whatever is not installed
(Rust, Node.js, Bun, gzip) is left out.

usage: python3 benchmarks/real/bench.py [gunzip] [stations] [server]
           [--runs N] [--rows N] [--megabytes N] [--seconds S] [--data DIR] [--json PATH]
"""
import argparse
import gzip
import hashlib
import http.client
import json
import os
import platform
import random
import shutil
import signal
import socket
import sqlite3
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
SAANRU = ROOT / "target/release/saanru"
# `--no-check` leaves out overflow and contract checks. Those of a `Buffer` stay.
VERSIONS = {
    "saanru": lambda name, exe: [str(SAANRU), "build", str(HERE / f"{name}.snru"), "-o", str(exe)],
    "saanru, unchecked": lambda name, exe: [str(SAANRU), "build", str(HERE / f"{name}.snru"), "--no-check", "-o", str(exe)],
    "c": lambda name, exe: ["cc", "-O2", "-pthread", str(HERE / f"{name}.c"), "-o", str(exe)],
    "rust": lambda name, exe: ["rustc", "-O", str(HERE / f"{name}.rs"), "-o", str(exe)],
    "rust, overflow checks": lambda name, exe: ["rustc", "-O", "-C", "overflow-checks=on", str(HERE / f"{name}.rs"), "-o", str(exe)],
}


def build(name, tmp, versions=VERSIONS):
    """Builds every version that has a compiler here: its command, and what the build took."""
    made, info = {}, {}
    for version in versions:
        exe = Path(tmp) / f"{name}_{version.replace(', ', '_').replace(' ', '_')}"
        command = VERSIONS[version](name, exe)
        if not shutil.which(command[0]):
            continue
        start = time.perf_counter()
        r = subprocess.run(command, capture_output=True, text=True)
        if r.returncode:
            sys.exit(f"error: {' '.join(command)}\n{r.stdout}{r.stderr}")
        made[version] = [str(exe)]
        info[version] = {"build_ms": round((time.perf_counter() - start) * 1000), "bytes": exe.stat().st_size}
    return made, info


# ---------------------------------------------------------------- data


def sources(megabytes):
    """The text files of this repository, over and over. gzip looks back 32 KB, so it
    does not notice."""
    listed = subprocess.run(["git", "-C", str(ROOT), "ls-files", "src", "std", "docs", "tests", "examples"], capture_output=True, text=True).stdout.split("\n")
    files = [ROOT / f for f in listed if f.endswith((".rs", ".snru", ".md", ".py", ".sh"))] or sorted((ROOT / "src").glob("*.rs"))
    text = b"".join(f.read_bytes() for f in files if f.is_file())
    size = megabytes * 1_000_000
    return (text * (size // len(text) + 1))[:size]


def measurements(path, rows, seed=1, names=413):
    """Lines such as `Hamburg;-12.3`: made-up names, each with its own mean."""
    r = random.Random(seed)
    known = set()
    while len(known) < names:
        name = "".join(r.choice("abcdefghijklmnopqrstuvwxyz") for _ in range(r.randrange(3, 14))).capitalize()
        known.add(name + (r.choice(["é", " ö", "ñ", " 日本", "-X", "'s"]) if r.random() < 0.1 else ""))
    known = sorted(known)
    means = [r.uniform(-10, 35) for _ in known]
    with open(path, "w", encoding="utf-8") as f:
        while rows:
            n = min(rows, 500_000)
            rows -= n
            f.write("".join(f"{known[i]};{max(-99.9, min(99.9, r.gauss(means[i], 10))):.1f}\n" for i in r.choices(range(names), k=n)))


# ---------------------------------------------------------------- programs that end


def run_once(command, out=subprocess.DEVNULL):
    """Seconds, and the most memory it had."""
    start = time.perf_counter()
    p = subprocess.Popen(command, stdout=out)
    _, status, usage = os.wait4(p.pid, 0)
    took = time.perf_counter() - start
    p.returncode = os.waitstatus_to_exitcode(status)
    if p.returncode:
        sys.exit(f"error: {' '.join(command)} ended with {p.returncode}")
    return took, usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024)


def digest(command):
    p = subprocess.Popen(command, stdout=subprocess.PIPE)
    h = hashlib.sha256()
    while piece := p.stdout.read(1 << 20):
        h.update(piece)
    if p.wait():
        sys.exit(f"error: {' '.join(command)} ended with {p.returncode}")
    return h.hexdigest()


def race(commands, runs, want=None):
    """Checks that all give the same, then times them."""
    for name, command in commands.items():
        got = digest(command)
        want = want or got
        if got != want:
            sys.exit(f"error: {name} gives another result; nothing is timed")
    took = {name: [] for name in commands}
    memory = dict.fromkeys(commands, 0)
    order = list(commands)
    for n in range(runs + 1):
        for name in order[n % len(order):] + order[:n % len(order)]:
            seconds, most = run_once(commands[name])
            if n:  # The first round is to warm up.
                took[name].append(seconds)
                memory[name] = max(memory[name], most)
    return {name: {"ms": round(statistics.median(t) * 1000, 1), "best_ms": round(min(t) * 1000, 1), "mb": round(memory[name] / 1e6, 1)} for name, t in took.items()}


def table(title, rows, columns):
    print(f"\n{title}\n")
    print("| |" + "".join(f" {c} |" for c in columns))
    print("|---|" + "---:|" * len(columns))
    for name, cells in rows.items():
        print(f"| {name} |" + "".join(f" {c} |" for c in cells))


def gunzip(args, tmp):
    plain = sources(args.megabytes)
    packed = Path(args.data or tmp) / f"sources-{args.megabytes}.gz"
    packed.write_bytes(gzip.compress(plain, 6, mtime=0))
    commands, built = build("gunzip", tmp)
    commands = {name: [*c, str(packed)] for name, c in commands.items()}
    if shutil.which("gzip"):
        commands["gzip of the system"] = ["gzip", "-dc", str(packed)]
    times = race(commands, args.runs, hashlib.sha256(plain).hexdigest())
    table(f"gunzip: {args.megabytes} MB of source code out of {packed.stat().st_size / 1e6:.0f} MB", {n: [f"{t['ms']:.0f} ms", f"{t['ms'] / times['c']['ms']:.2f}", f"{t['mb']:.0f} MB"] for n, t in times.items()}, ["time", "times C", "memory"])
    return {"plain_bytes": len(plain), "packed_bytes": packed.stat().st_size, "built": built, "runs": times}


def stations(args, tmp):
    path = Path(args.data or tmp) / f"measurements-{args.rows}.txt"
    if not path.exists():
        measurements(path, args.rows)
    path.read_bytes()  # So that no version has to wait for the disk.
    commands, built = build("stations", tmp)
    result = {"rows": args.rows, "bytes": path.stat().st_size, "built": built}
    want = digest([*commands["c"], str(path)])
    for threads in dict.fromkeys([1, os.cpu_count()]):
        some = {name: [*c, str(path), str(threads)] for name, c in commands.items()}
        times = result[f"threads_{threads}"] = race(some, args.runs, want)
        table(f"stations: {args.rows / 1e6:g} million lines, {threads} thread(s)", {n: [f"{t['ms']:.0f} ms", f"{t['ms'] / times['c']['ms']:.2f}", f"{t['mb']:.0f} MB"] for n, t in times.items()}, ["time", "times C", "memory"])
    # The way it is written in Python takes a while, so a tenth of the lines has to do.
    tenth = Path(args.data or tmp) / f"measurements-{args.rows // 10}.txt"
    if not tenth.exists():
        measurements(tenth, args.rows // 10)
    some = {"saanru": [*commands["saanru"], str(tenth)], "python": [sys.executable, str(HERE / "stations.py"), str(tenth)]}
    times = result["tenth"] = race(some, 2)
    table(f"stations: {args.rows / 1e7:g} million lines, 1 thread", {n: [f"{t['ms']:.0f} ms"] for n, t in times.items()}, ["time"])
    return result


# ---------------------------------------------------------------- servers

REQUESTS = {
    "GET /health": ("GET", "/health"),
    "GET /items/ID": ("GET", "/items/#"),
    "GET /items (20 of them)": ("GET", "/items?from=#&limit=20"),
    "POST /items": ("POST", "/items", '{"name":"Green tea","price":450}'),
}


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def fill_database(path, items=10_000):
    db = sqlite3.connect(path)
    db.execute("CREATE TABLE items (id INTEGER PRIMARY KEY, name TEXT NOT NULL, price INTEGER NOT NULL)")
    db.executemany("INSERT INTO items (name, price) VALUES (?, ?)", ((f"Item number {i}", i * 5) for i in range(items)))
    db.commit()
    db.close()


def answers(port):
    """Whether the server gives its first answer."""
    try:
        with socket.create_connection(("127.0.0.1", port), timeout=1) as s:
            s.sendall(b"GET /health HTTP/1.1\r\nHost: x\r\n\r\n")
            return s.recv(100).startswith(b"HTTP/1.1 200")
    except OSError:
        return False


def replies(port):
    """Status and JSON for a few requests, good and bad ones."""
    out = []
    asked = [("GET", "/health"), ("GET", "/items/7"), ("GET", "/items?from=9990&limit=20"), ("GET", "/items"), ("POST", "/items", '{"name":"Käse \\"1\\"","price":7}'), ("GET", "/items/10001")]
    for method, path, *body in asked + [("GET", "/items/0"), ("GET", "/items?limit=0"), ("DELETE", "/items"), ("POST", "/items", '{"name":""}'), ("GET", "/nothing")]:
        c = http.client.HTTPConnection("127.0.0.1", port, timeout=5)
        c.request(method, path, *[b.encode() for b in body])
        r = c.getresponse()
        said = json.loads(r.read())
        # What is wrong is said in other words.
        out.append((method, path, r.status, said if r.status < 400 else sorted(said)))
        c.close()
    return out


class Server:
    """A server with a database of its own, and its processes in one group."""

    def __init__(self, command, workers, folder):
        self.port = free_port()
        path = os.path.join(folder, f"items-{self.port}.db")
        fill_database(path)
        start = time.perf_counter()
        self.process = subprocess.Popen([*command, str(self.port), str(workers), path], stdout=subprocess.DEVNULL, start_new_session=True)
        while not answers(self.port):
            if self.process.poll() is not None or time.perf_counter() - start > 20:
                sys.exit(f"error: {' '.join(command)} does not answer")
            time.sleep(0.001)
        self.ready = time.perf_counter() - start

    def memory(self):
        listed = subprocess.run(["ps", "-A", "-o", "pgid=,rss="], capture_output=True, text=True).stdout.split("\n")
        return sum(int(l.split()[1]) for l in listed if l.split()[:1] == [str(self.process.pid)]) * 1024

    def __enter__(self):
        return self

    def __exit__(self, *_):
        os.killpg(self.process.pid, signal.SIGKILL)
        self.process.wait()


def server_commands(tmp):
    exe = Path(tmp) / "server"
    start = time.perf_counter()
    subprocess.run([str(SAANRU), "build", str(HERE / "server.snru"), "--link", "sqlite3", "-o", str(exe)], check=True, capture_output=True)
    built = {"build_ms": round((time.perf_counter() - start) * 1000), "bytes": exe.stat().st_size}
    commands = {"saanru": [str(exe)]}
    if shutil.which("node") and subprocess.run(["node", "--no-warnings", "-e", "require('node:sqlite')"], capture_output=True).returncode == 0:
        commands["node"] = ["node", "--no-warnings", str(HERE / "server.mjs")]
    if shutil.which("bun"):
        commands["bun"] = ["bun", str(HERE / "server.mjs")]
    return commands, built


def server(args, tmp):
    load = str(Path(tmp) / "load")
    subprocess.run(["cc", "-O2", "-pthread", str(HERE / "load.c"), "-o", load], check=True)
    commands, built = server_commands(tmp)
    said = {}
    for name, command in commands.items():
        with Server(command, 1, tmp) as s:
            said[name] = replies(s.port)
        if said[name] != said["saanru"]:
            sys.exit(f"error: {name} answers in another way; nothing is measured\n{said[name]}\n{said['saanru']}")
    found = {name: {r: [] for r in REQUESTS} for name in commands}
    memory, ready = {n: [] for n in commands}, {n: [] for n in commands}
    for _ in range(args.rounds):
        for name, command in commands.items():
            with Server(command, 1, tmp) as s:
                ready[name].append(s.ready * 1000)
                for request, what in REQUESTS.items():
                    r = subprocess.run([load, str(s.port), "2", "64", str(args.seconds), *what], capture_output=True, text=True)
                    said = json.loads(r.stdout or '{"wrong": 1}')
                    if said["wrong"]:
                        sys.exit(f"error: {name} gives wrong answers to {request}: {said} {r.stderr}")
                    found[name][request].append(said)
                memory[name].append(s.memory() / 1e6)
    middle = lambda list, key: statistics.median(x[key] for x in list)
    result = {"built": built, "connections": 64, "servers": {}}
    for name in commands:
        result["servers"][name] = {
            "mb": round(statistics.median(memory[name]), 1),
            "ready_ms": round(statistics.median(ready[name]), 1),
            "requests": {r: {k: round(middle(l, k)) for k in ("per_second", "p50_us", "p99_us")} for r, l in found[name].items()},
        }
    rows = {r: [f"{result['servers'][n]['requests'][r]['per_second']:,} ({result['servers'][n]['requests'][r]['p99_us'] / 1000:.1f} ms)" for n in commands] for r in REQUESTS}
    rows["memory"] = [f"{result['servers'][n]['mb']:.0f} MB" for n in commands]
    rows["first answer after"] = [f"{result['servers'][n]['ready_ms']:.0f} ms" for n in commands]
    table("server: one process, 64 connections; requests per second (99 of 100 answered within)", rows, list(commands))
    return result


def version(*command):
    try:
        return subprocess.run(command, capture_output=True, text=True).stdout.split("\n")[0].strip()
    except FileNotFoundError:
        return None


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("programs", nargs="*", metavar="program")
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--rows", type=int, default=50_000_000)
    ap.add_argument("--megabytes", type=int, default=200)
    ap.add_argument("--seconds", type=float, default=3)
    ap.add_argument("--rounds", type=int, default=3)
    ap.add_argument("--data", help="folder to keep the data in; made anew otherwise")
    ap.add_argument("--json", default=str(HERE / "results.json"))
    args = ap.parse_args()
    if not SAANRU.exists():
        sys.exit("error: build the compiler first: cargo build --release")
    chip = version("sysctl", "-n", "machdep.cpu.brand_string") if sys.platform == "darwin" else platform.processor() or platform.machine()
    versions = {"c": version("cc", "--version"), "rust": version("rustc", "--version"), "node": version("node", "--version"), "bun": version("bun", "--version"), "python": platform.python_version()}
    result = {"machine": f"{chip}, {os.cpu_count()} cores, {platform.system()} {platform.release()}", "versions": {k: v for k, v in versions.items() if v}, "runs": args.runs}
    with tempfile.TemporaryDirectory(prefix="saanru-real-") as tmp:
        for name in args.programs or ["gunzip", "stations", "server"]:
            result[name] = {"gunzip": gunzip, "stations": stations, "server": server}[name](args, tmp)
    Path(args.json).write_text(json.dumps(result, indent=1) + "\n")
    print(f"\n{result['machine']}; wrote {args.json}")


if __name__ == "__main__":
    main()
