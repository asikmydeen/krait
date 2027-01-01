#!/usr/bin/env python3
"""Measures the HTTP server of `std::http` against others on this machine.

All give the same short answers: `saanru` is server.snru, `hyper` a server in Rust on tokio
(hyper.rs, which needs cargo and the network once), `node` and `bun` are the servers that
come with those. What is not installed is left out. load.c asks. The servers take turns, and
each number is the median of the rounds.

usage: python3 benchmarks/web/bench.py [CASE...] [--servers A,B] [--rounds N] [--seconds S]
           [--cores N] [--json PATH]

  plaintext   one worker, 64 connections, each sends a request when it has the last answer
  json        the same with JSON that is made for each answer
  pipelined   the same with 16 requests at once
  tls         plaintext over HTTPS
  cores       plaintext with a worker for each core
  tls_cores   the same over HTTPS
  idle        10,000 connections that wait: the memory for each

`cpu us` is the time that the server needs a core for one answer, its start included, and
`load` how busy each thread of the load generator was: near 1, that was the limit and not the
server. With a worker for each core, both share the cores.
"""
import argparse
import http.client
import json
import os
import platform
import resource
import shutil
import signal
import socket
import statistics
import struct
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parent.parent
MANIFEST = """[package]
name = "hyperbench"
version = "0.0.0"
edition = "2021"
[dependencies]
hyper = { version = "1", features = ["server", "http1"] }
hyper-util = { version = "0.1", features = ["tokio"] }
http-body-util = "0.1"
tokio = { version = "1", features = ["rt", "rt-multi-thread", "net", "macros"] }
tokio-rustls = { version = "0.26", default-features = false, features = ["ring", "tls12"] }
rustls-pemfile = "2"
[profile.release]
opt-level = 3
lto = true
codegen-units = 1
panic = "abort"
"""
# Case: path, workers (0 for all cores), requests at once, TLS.
CASES = {
    "plaintext": ("/plaintext", 1, 1, False),
    "json": ("/json", 1, 1, False),
    "pipelined": ("/plaintext", 1, 16, False),
    "tls": ("/plaintext", 1, 1, True),
    "cores": ("/plaintext", 0, 1, False),
    "tls_cores": ("/plaintext", 0, 1, True),
}


def run(*command, **more):
    r = subprocess.run([str(c) for c in command], capture_output=True, text=True, **more)
    if r.returncode:
        sys.exit(f"error: {' '.join(map(str, command))}\n{r.stdout}{r.stderr}")
    return r.stdout.strip()


def build_load(tmp):
    """The load generator, with TLS if the headers of OpenSSL are here."""
    exe = tmp / "load"
    base = ["cc", "-O2", "-pthread", str(HERE / "load.c"), "-o", str(exe)]
    places = [[]] + [[f"-I{p}/include", f"-L{p}/lib"] for p in ("/opt/homebrew/opt/openssl@3", "/usr/local/opt/openssl@3") if os.path.isdir(p)]
    for place in places:
        if subprocess.run([*base, "-DWITH_TLS", *place, "-lssl", "-lcrypto"], capture_output=True).returncode == 0:
            return exe, True
    run(*base)
    return exe, False


def build_servers(tmp, wanted):
    """Of each server that can run here: its command, and its version."""
    made = {}
    for name in wanted:
        if name == "saanru":
            saanru = ROOT / "target/release/saanru"
            run(saanru, "build", HERE / "server.snru", "-o", tmp / "saanru")
            made[name] = [tmp / "saanru"], run(saanru, "version")
        elif name == "hyper" and shutil.which("cargo"):
            crate = tmp / "hyper"
            (crate / "src").mkdir(parents=True)
            (crate / "Cargo.toml").write_text(MANIFEST)
            shutil.copy(HERE / "hyper.rs", crate / "src/main.rs")
            run("cargo", "build", "--release", "--quiet", cwd=crate)
            lock = (crate / "Cargo.lock").read_text().split("[[package]]")
            versions = {p: next(x.split('version = "')[1].split('"')[0] for x in lock if f'name = "{p}"\n' in x) for p in ("hyper", "tokio", "rustls")}
            made[name] = [crate / "target/release/hyperbench"], ", ".join(f"{p} {v}" for p, v in versions.items())
        elif name in ("node", "bun") and shutil.which(name):
            made[name] = [name, HERE / f"{name}.mjs"], f"{name} {run(name, '--version').lstrip('v')}"
        else:
            print(f"{name} is not installed", file=sys.stderr)
    return made


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Server:
    def __init__(self, command, workers, certificate):
        self.port = free_port()
        self.process = subprocess.Popen([str(c) for c in (*command, self.port, workers, *certificate)], stdout=subprocess.DEVNULL, start_new_session=True)
        self.ask()
        # The workers of some start one after the other.
        time.sleep(0.3 if workers == 1 else 1.5)

    def ask(self):
        for _ in range(200):
            try:
                socket.create_connection(("127.0.0.1", self.port), timeout=5).close()
                return
            except OSError:
                time.sleep(0.05)
        sys.exit(f"error: {self.process.args[0]} does not start")

    def end(self):
        """Gives the seconds that it needed a core."""
        os.killpg(self.process.pid, signal.SIGKILL)
        _, _, used = os.wait4(self.process.pid, 0)
        self.process.returncode = 0
        return used.ru_utime + used.ru_stime

    def memory(self):
        """In bytes, of all its processes."""
        group = os.getpgid(self.process.pid)
        lines = run("ps", "-A", "-o", "pgid=,rss=").split("\n")
        return sum(int(r) * 1024 for g, r in map(str.split, lines) if int(g) == group)


def check(command):
    """All have to give the same answers."""
    server = Server(command, 1, ())
    for path, kind, want in (("/plaintext", "text/plain", "Hello, World!"), ("/json", "application/json", '{"message":"Hello, World!","id":42}')):
        c = http.client.HTTPConnection("127.0.0.1", server.port, timeout=5)
        c.request("GET", path)
        r = c.getresponse()
        got = r.status, r.headers["Content-Type"].split(";")[0].lower(), r.read().decode()
        if got != (200, kind, want):
            sys.exit(f"error: {command[0]} answers {path} with {got}")
        c.close()
    server.end()


def idle(command, count):
    """What each connection that waits for its next request costs."""
    server = Server(command, 1, ())
    try:
        ask = b"GET /plaintext HTTP/1.1\r\nHost: localhost\r\n\r\n"

        def answer(s):
            s.sendall(ask)
            got = b""
            while not got.endswith(b"Hello, World!"):
                got += s.recv(4096)

        def one():
            s = socket.create_connection(("127.0.0.1", server.port), timeout=10)
            # Its port is free again as soon as it is closed.
            s.setsockopt(socket.SOL_SOCKET, socket.SO_LINGER, struct.pack("ii", 1, 0))
            answer(s)
            return s

        for _ in range(100):
            one().close()
        before = server.memory()
        crowd = [one() for _ in range(count)]
        time.sleep(1)
        each = (server.memory() - before) / count
        start = time.perf_counter()
        for s in crowd[:: max(count // 1000, 1)]:
            answer(s)
        took = time.perf_counter() - start
        for s in crowd:
            s.close()
        return {"bytes_each": round(each), "answer_us": round(took * 1e6 / 1000)}
    finally:
        server.end()


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    p.add_argument("cases", nargs="*", metavar="CASE")
    p.add_argument("--servers", default="saanru,hyper,node,bun")
    p.add_argument("--rounds", type=int, default=5)
    p.add_argument("--seconds", type=float, default=3)
    p.add_argument("--cores", type=int, default=os.cpu_count())
    p.add_argument("--connections", type=int, default=10_000, help="for idle")
    p.add_argument("--json")
    args = p.parse_args()
    cases = args.cases or [*CASES, "idle"]
    if unknown := set(cases) - {*CASES, "idle"}:
        sys.exit(f"error: no case `{unknown.pop()}`; there are {', '.join([*CASES, 'idle'])}")
    if "idle" in cases:
        most = resource.getrlimit(resource.RLIMIT_NOFILE)[1]
        room = args.connections + 200
        if most != resource.RLIM_INFINITY and most < room:
            sys.exit(f"error: the system lets a program open only {most} descriptors; pass a smaller --connections")
        resource.setrlimit(resource.RLIMIT_NOFILE, (room, most))
    results = {"machine": f"{platform.platform()}, {os.cpu_count()} cores", "rounds": args.rounds, "seconds": args.seconds, "servers": {}, "cases": {}}
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        load, with_tls = build_load(tmp)
        servers = build_servers(tmp, args.servers.split(","))
        results["servers"] = {name: version for name, (_, version) in servers.items()}
        if with_tls and shutil.which("openssl"):
            run("openssl", "req", "-x509", "-newkey", "ec", "-pkeyopt", "ec_paramgen_curve:prime256v1", "-nodes", "-days", "2", "-subj", "/CN=localhost",
                "-addext", "subjectAltName=DNS:localhost", "-keyout", tmp / "key.pem", "-out", tmp / "cert.pem")
        for command, _ in servers.values():
            check(command)
        for case in cases:
            table = {}
            if case == "idle":
                for name, (command, _) in servers.items():
                    table[name] = idle(command, args.connections)
                print(f"\n{args.connections} connections that wait\n{'':8}{'bytes each':>12}{'an answer':>12}")
                for name, r in table.items():
                    print(f"{name:8}{r['bytes_each']:12,}{r['answer_us']:9} us")
                results["cases"][case] = table
                continue
            path, workers, depth, secure = CASES[case]
            if secure and not (tmp / "cert.pem").exists():
                print(f"\n{case} is left out: it needs OpenSSL with its headers")
                continue
            workers = workers or args.cores
            threads = max(2, args.cores // 2) if workers > 1 else 2
            connections = 64 if workers == 1 else 256
            samples = {name: [] for name in servers}
            for _ in range(args.rounds):
                for name, (command, _) in servers.items():
                    server = Server(command, workers, (tmp / "cert.pem", tmp / "key.pem") if secure else ())
                    sample = json.loads(run(load, server.port, threads, connections, args.seconds, path, depth, *(["tls"] if secure else [])))
                    used = server.end()
                    if workers == 1:
                        sample["cpu_us"] = used * 1e6 / (sample["per_second"] * args.seconds)
                    samples[name].append(sample)
            print(f"\n{case}: {path}, workers {workers}, connections {connections}, at once {depth}{', TLS' if secure else ''}")
            print(f"{'':8}{'a second':>12}{'p50 us':>9}{'p99 us':>9}{'load':>7}{'cpu us' if workers == 1 else '':>9}")
            for name, all_of in samples.items():
                r = {k: round(statistics.median(s[k] for s in all_of), 2) for k in all_of[0]}
                table[name] = r
                print(f"{name:8}{r['per_second']:12,.0f}{r['p50_us']:9.0f}{r['p99_us']:9.0f}{r['load_cpu']:7.2f}{r.get('cpu_us', ''):>9}", flush=True)
            results["cases"][case] = table
    if args.json:
        Path(args.json).write_text(json.dumps(results, indent=1) + "\n")


if __name__ == "__main__":
    main()
