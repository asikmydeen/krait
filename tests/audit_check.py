#!/usr/bin/env python3
"""Checks `saanru audit` against what programs do.

Every runtime error a program stops with must be among the places the audit
lists, so a program it lists nothing for cannot stop. Runs the programs of
tests/runtime_fail, tests/native_fail, tests/pass and tests/main; with arguments,
those files.

A program that uses the network has that effect, and nothing else that it does not do.
"""
import json
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target/release/saanru"
KINDS = {
    "E_RUNTIME_BOUNDS": "bounds", "E_RUNTIME_OVERFLOW": "overflow", "E_RUNTIME_DIV_ZERO": "division by zero",
    "E_RUNTIME_CONTRACT": "contract", "E_RUNTIME_STACK": "stack", "E_RUNTIME_TYPE": "type",
    "E_RUNTIME_UNSUPPORTED": "unsupported", "E_RUNTIME_DEADLOCK": "deadlock", "E_RUNTIME_PYTHON": "python", "E_RUNTIME_RUST": "rust",
    "E_RUNTIME_JAVASCRIPT": "javascript",
}


def lines(args):
    r = subprocess.run([str(BIN), *args], cwd=ROOT, capture_output=True, stdin=subprocess.DEVNULL, timeout=900)
    out = []
    for text in r.stdout.decode(errors="replace").splitlines():
        if text.startswith("{") and '"' in text:
            try:
                out.append(json.loads(text))
            except ValueError:
                pass
    return out


def check(path):
    """None when the program does not stop with an error, else whether it was listed."""
    # The C files that it needs, as `cc_flags_of` in languages.sh has them.
    flags = " ".join(re.findall(r"^// cc-flags: *(.*)", (ROOT / path).read_text(), re.M))
    errors = [e for e in lines(["run", str(path), "--json", *(["--cc-flags", flags] if flags else [])]) if e.get("phase") == "runtime"]
    if not errors:
        return None
    e = errors[-1]
    kind = KINDS[e["code"]]
    listed = [t for t in lines(["audit", str(path), "--json"]) if t.get("event") == "trap" and t["kind"] == kind]
    if e["line"] == 0 or kind == "stack":
        return bool(listed) or f"{kind} error, none listed"
    if any((t["file"], t["line"]) == (e["file"], e["line"]) for t in listed):
        return True
    # A broken `requires` is reported at the clause and listed at the call.
    if kind == "contract" and "requires {" in e["message"] and listed:
        return True
    return f"{kind} at {e['file']}:{e['line']}:{e['col']} is not listed: {[(t['line'], t['col']) for t in listed]}"


HANDLER = "|r: &std::http::Request| -> std::http::Response { std::http::Response::text(\"x\") }"
# What is in `main`, and the effects that it has.
EFFECTS = [
    # What only needs memory, although it is made of functions of the C library.
    ('let mut m = std::map::new(); m.insert("a", 1); println(m.len(), float_shortest(0.1), str_parse_float("1e-7"), "a,b".positions(",", 0, 3).len());', "print"),
    ('println(read_line());', "input print"),
    ('let t = spawn(|| { println(1); }); join(t);', "print threads"),
    ('let s = stdin_read_all();', "input"),
    ('println(std::io::Reader::stdin().line().is_ok());', "input print"),
    ('let ok = std::fs::read_dir(".").is_ok();', "files"),
    ('let names = list_dir(".");', "files"),
    ('let ok = std::fs::rename("a", "b").is_ok();', "files"),
    ('let when = std::fs::modified("a");', "files"),
    ('let music = std::dirs::music().is_ok();', "env files"),
    ('let s = std::settings::open("App");', "env files"),
    ('let p = std::ui::picture(str_from("x")).to_png().is_ok();', "window"),
    ('let p = std::ui::picture(str_from("x")).size();', ""),
    ('let ok = std::io::Reader::open("/dev/null").is_ok();', "files"),
    ('let r = std::io::Reader::text("x").chunk(1);', ""),
    ('file_write("/dev/null", file_read("/dev/null", 0, 5));', "files"),
    ('std::net::connect("127.0.0.1:1");', "network"),
    ('let l = std::net::listen("127.0.0.1:0");', "network"),
    ('let s = std::net::Stream { socket: std::http::saanru_net_signals(false) }; s.write("x");', "network process"),
    ('std::tls::connect("127.0.0.1:1");', "network"),
    ('std::tls::Server::new("chain.pem", "key.pem");', "files network"),
    ('std::http::get("http://127.0.0.1:1/");', "network time"),
    # A server can have workers, and send files.
    (f'std::http::serve("127.0.0.1:0", {HANDLER});', "files network process time"),
    # What has to do with HTTP and with no connection.
    ('println(std::http::encode("a b"));', "print"),
    ('let r = std::http::Response::text("x").with_header("A", "b");', ""),
    ('let f = std::http::Router::new();', ""),
    ('let t = async { 1 }; t.await;', ""),
    ('let p: std::task::Port<i64> = std::task::Port::new(1); p.send(1); let x = p.receive();', ""),
    ('let n = std::task::on_thread(|| -> i64 { 1 }).await;', "threads"),
]


def effects(tmp):
    """The effects of each program above, and whether `--allow-effects` goes by them."""
    wrong = 0
    for i, (code, want) in enumerate(EFFECTS):
        path = Path(tmp) / f"e{i}.snru"
        path.write_text("mod std;\nfn main() {\n    " + code + "\n}\n")
        got = sorted({t["effect"] for t in lines(["audit", str(path), "--json"]) if t.get("event") == "effect"})
        if got != want.split():
            wrong += 1
            print(f"FAIL (audit) `{code}` has the effects {got}, not {want.split()}")
        for allowed, fine in ((",".join(want.split()) or "none", True), (",".join(set(want.split()) - {"network"}) or "none", "network" not in want)):
            r = subprocess.run([str(BIN), "check", str(path), "--allow-effects", allowed], capture_output=True, text=True)
            if (r.returncode == 0) != fine or not fine and "`network`" not in r.stderr:
                wrong += 1
                print(f"FAIL (audit) `{code}` with --allow-effects {allowed}: {r.stderr[:300]}")
    print(f"audit: the effects of {len(EFFECTS) - wrong}/{len(EFFECTS)} programs are right")
    return wrong


def main():
    files = [Path(a) for a in sys.argv[1:]]
    for folder in [] if files else ["runtime_fail", "native_fail", "pass", "main"]:
        files += sorted((ROOT / "tests" / folder).glob("*.snru"))
    stopped = failed = 0
    with ThreadPoolExecutor(os.cpu_count() or 4) as pool:
        results = list(pool.map(lambda f: check(f.relative_to(ROOT) if f.is_absolute() and ROOT in f.parents else f), files))
    for f, result in zip(files, results):
        if result is None:
            continue
        stopped += 1
        if result is not True:
            failed += 1
            print(f"FAIL (audit) {f}: {result}")
    print(f"audit: {stopped - failed}/{stopped} runtime errors were listed")
    if not sys.argv[1:]:
        with tempfile.TemporaryDirectory() as tmp:
            failed += effects(tmp)
    return 1 if failed or not stopped else 0


if __name__ == "__main__":
    sys.exit(main())
