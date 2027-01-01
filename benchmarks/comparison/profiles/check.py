"""Report fresh-process Saanru check stages and read-set cache use for the Blood comparison graph."""
import argparse
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent))
from blood_check import project

STEPS = ("fresh", "unchanged", "unrelated_body", "called_signature_error", "fixed")
GOOD = "leaf_0_0(x: i64) -> i64 { x + 1 }"
BAD = "leaf_0_0(x: bool) -> i64 { if x { 1 } else { 0 } }"


def replace(path, old, new):
    source = path.read_text()
    if source.count(old) != 1:
        raise ValueError(f"expected exactly one occurrence of {old!r} in {path}")
    path.write_text(source.replace(old, new))


def measure(tmp, compiler, mode):
    workspace = tmp / mode
    cache = tmp / (mode + "-cache")
    body, called = project(workspace, "saanru", 32, 64)
    args = [compiler, "check", "main.snru", "--json", "--timings"]
    env = {**os.environ, "SAANRU_CACHE": str(cache)}
    env.pop("SAANRU_DEBUG", None)
    if mode != "default":
        args.append("--incremental")
    if mode == "debug":
        env["SAANRU_DEBUG"] = "1"

    rows = []
    previous_index = None
    for step in STEPS:
        if step == "unrelated_body":
            replace(body, "x + 1", "x + 2")
        elif step == "called_signature_error":
            replace(called, GOOD, BAD)
        elif step == "fixed":
            replace(called, BAD, GOOD)
        result = subprocess.run(args, cwd=workspace, env=env, capture_output=True,
                                text=True, timeout=120)
        diagnostics = [json.loads(line) for line in result.stdout.splitlines()]
        expected = 1 if step == "called_signature_error" else 0
        if result.returncode != expected or not diagnostics:
            raise ValueError(f"{mode} {step}: {result.stdout}{result.stderr}")
        if expected and not any(d.get("code") == "E_TYPE_MISMATCH" for d in diagnostics):
            raise ValueError(f"missing signature error for {mode} {step}")
        row = {"mode": mode, "step": step, "status": result.returncode, "stdout": diagnostics}
        if mode == "debug":
            hits = re.findall(r"^\[incremental\] reused (\d+) of (\d+) declaration read sets$",
                              result.stderr, re.MULTILINE)
            if len(hits) != 1:
                raise ValueError(f"expected one cache report for {step}")
            row["reused"], row["declarations"] = map(int, hits[0])
            indexes = list(cache.glob("saanru-interface-reads-v3/*/*")) or list(cache.glob("saanru-interface-reads-v2/*"))
            if not indexes:
                raise ValueError(f"missing read-set index in {cache}")
            state = {p.name: (p.stat().st_ino, p.stat().st_size) for p in indexes}
            row["index_bytes"] = sum(size for _, size in state.values())
            row["index_replaced"] = state != previous_index
            row["index_replaced_bytes"] = sum(size for name, (inode, size) in state.items()
                                                if (previous_index or {}).get(name) != (inode, size))
            previous_index = state
        else:
            events = [json.loads(line) for line in result.stderr.splitlines()
                      if line.startswith('{"event":"timings"')]
            if len(events) != 1 or events[0]["unit"] != "ms":
                raise ValueError(f"missing stage timings for {mode} {step}")
            row["stages_ms"] = events[0]["stages"]
            row["total_ms"] = events[0]["total"]
        rows.append(row)
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--saanru", type=Path, required=True)
    compiler = parser.parse_args().saanru.resolve(strict=True)
    with tempfile.TemporaryDirectory() as tmp:
        groups = [measure(Path(tmp), compiler, mode) for mode in ("default", "incremental", "debug")]
    for group in zip(*groups):
        if any(row["stdout"] != group[0]["stdout"] for row in group[1:]):
            raise ValueError(f"diagnostics changed with cache mode on {group[0]['step']}")
    print(json.dumps(dict(host=platform.platform(), groups=32, leaves_per_group=64,
                          saanru=subprocess.check_output([compiler, "version"], text=True).strip())))
    for group in groups:
        for row in group:
            print(json.dumps(row))


if __name__ == "__main__":
    main()
