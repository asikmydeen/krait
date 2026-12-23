"""Bounded candidate search for an i64 function under required project laws."""
import argparse
import json
from pathlib import Path
import subprocess
import sys


def invoke(compiler, *args):
    p = subprocess.run([compiler, "agent", *args], text=True, capture_output=True,
                       timeout=60)
    if p.returncode not in (0, 1) or not p.stdout.strip():
        raise RuntimeError(p.stderr or f"compiler exited {p.returncode}")
    rows = [json.loads(line) for line in p.stdout.splitlines()]
    if rows[-1]["ok"] != (p.returncode == 0):
        raise RuntimeError("inconsistent agent response")
    return rows[-1]


def candidates(symbol):
    names = [v["name"] for v in symbol["params"] if v["type"] == "i64"]
    if symbol["return_type"] != "i64" or not names:
        return
    yield "{ 0 }"
    for name in names:
        yield "{ " + name + " }"
    for x in names:
        for y in ["0", *names]:
            if x != y:
                for op in ["<", ">"]:
                    yield f"{{ if {x} {op} {y} {{ return {y}; }} return {x}; }}"


def search(args):
    query = invoke(args.compiler, "symbol", args.file, args.name)
    if not query["ok"]:
        return query
    symbol = query["symbols"][0]
    if not symbol["editable"]:
        return dict(ok=False, code="protected")
    flags = ["edit", args.file, args.name, "--revision", query["revision"],
             "--laws", args.laws, "--require", args.require,
             "--allow-effects", "none", "--require-proved", "--no-traps"]
    history = []
    proposals = [symbol["body"]]
    if args.candidates:
        proposals.extend(args.candidates.read_text().splitlines())
    from itertools import chain, islice
    for body in islice(chain(proposals, candidates(symbol)), args.budget):
        result = invoke(args.compiler, *flags, "--body", body)
        if result["ok"]:
            if args.apply and result["changed"]:
                result = invoke(args.compiler, *flags, "--body", body, "--apply")
            result["rejections"] = history
            return result
        if result["code"] not in ("body", "check", "policy", "law"):
            return result
        history.append(result["code"])
    return dict(ok=False, code="no_accepted_candidate", rejections=history)


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("compiler")
    p.add_argument("file")
    p.add_argument("name")
    p.add_argument("--laws", required=True)
    p.add_argument("--require", required=True)
    p.add_argument("--budget", type=int, default=32)
    p.add_argument("--candidates", type=Path, help="one complete braced body per line")
    p.add_argument("--apply", action="store_true")
    args = p.parse_args()
    if args.budget < 1:
        p.error("budget includes checking the current body")
    answer = search(args)
    print(json.dumps(answer))
    sys.exit(0 if answer["ok"] else 1)
