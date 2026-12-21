#!/usr/bin/env python3
"""Drives `krait lsp` over stdio and checks the protocol subset we support."""

import json
import os
import subprocess
import sys

BIN = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "target", "release", "krait")


def frame(obj):
    body = json.dumps(obj).encode()
    return b"Content-Length: %d\r\n\r\n" % len(body) + body


def read_msg(f):
    headers = {}
    while True:
        line = f.readline()
        if not line:
            return None
        line = line.decode().strip()
        if not line:
            break
        k, v = line.split(":", 1)
        headers[k.strip().lower()] = v.strip()
    return json.loads(f.read(int(headers["content-length"])))


proc = subprocess.Popen([BIN, "lsp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)


def send(obj):
    proc.stdin.write(frame(obj))
    proc.stdin.flush()


def recv():
    return read_msg(proc.stdout)


failures = []


def check(name, cond, detail=""):
    if not cond:
        failures.append("%s: %s" % (name, detail))


uri = "file:///tmp/krait_lsp_test.kr"
bad = "fn add(a: i64) -> i64 {\n    return a + true;\n}\n\nfn main() {\n    println(add(1));\n}\n"
good = "fn add(a: i64) -> i64 {\n    return a + 1;\n}\n\nfn main() {\n    println(add(1));\n}\n"

send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})
r = recv()
check("initialize", r and r.get("id") == 1 and "capabilities" in (r.get("result") or {}), r)

send({"jsonrpc": "2.0", "method": "initialized", "params": {}})

send({"jsonrpc": "2.0", "method": "textDocument/didOpen",
      "params": {"textDocument": {"uri": uri, "languageId": "krait", "version": 1, "text": bad}}})
r = recv()
check("diagnostics on open",
      r and r.get("method") == "textDocument/publishDiagnostics" and len(r["params"]["diagnostics"]) >= 1, r)

send({"jsonrpc": "2.0", "method": "textDocument/didChange",
      "params": {"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": good}]}})
r = recv()
check("diagnostics cleared after fix", r and r["params"]["diagnostics"] == [], r)

send({"jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
      "params": {"textDocument": {"uri": uri}, "position": {"line": 5, "character": 13}}})
r = recv()
check("hover shows the signature", r and r.get("id") == 2 and "fn add" in json.dumps(r.get("result")), r)

send({"jsonrpc": "2.0", "id": 3, "method": "textDocument/definition",
      "params": {"textDocument": {"uri": uri}, "position": {"line": 5, "character": 13}}})
r = recv()
check("definition points at the declaration",
      r and r.get("id") == 3 and (r.get("result") or {}).get("range", {}).get("start", {}).get("line") == 0, r)

send({"jsonrpc": "2.0", "id": 9, "method": "shutdown", "params": {}})
r = recv()
check("shutdown", r and r.get("id") == 9, r)

send({"jsonrpc": "2.0", "method": "exit", "params": {}})
proc.stdin.close()
try:
    proc.wait(timeout=5)
except subprocess.TimeoutExpired:
    proc.kill()

if proc.returncode != 0:
    failures.append("server exit code: %s" % proc.returncode)

if failures:
    print("FAIL (lsp):")
    for f in failures:
        print("    " + f)
    sys.exit(1)
print("lsp ok")
