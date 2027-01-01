#!/usr/bin/env python3
"""Measure a Fieldnotes source edit through a verified macOS window and clean exit."""
import argparse
import fcntl
import json
import os
from pathlib import Path
import platform
import re
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

from run import ROOT


def measure(compiler, project, cache, mode, label):
    env = dict(os.environ, SAANRU_CACHE=str(cache), SAANRU_PARTS=mode, SAANRU_UI_PLAY="settle;read;quit")
    before = set(cache.glob("objects/*/*.o"))
    with open("/tmp/saanru-window.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        start = time.monotonic_ns()
        result = subprocess.run([compiler, "run"], cwd=project, env=env, text=True, capture_output=True, timeout=180)
        elapsed = (time.monotonic_ns() - start) / 1e6
    if result.returncode or "using the interpreter" in result.stderr:
        raise RuntimeError(result.stderr)
    if not re.search(rf"^AXStaticText Value={re.escape(label)} at ", result.stdout, re.M):
        raise RuntimeError(f"Fieldnotes did not expose the edited label {label!r}")
    after = set(cache.glob("objects/*/*.o"))
    if mode == "all" and not {"start.o", "runtime.o"}.issubset(p.name for p in after):
        raise RuntimeError("the compiler did not populate the program-part cache")
    return {"ms": elapsed, "new_objects": len(after - before)}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--saanru", type=Path, default=ROOT / "target/release/saanru")
    parser.add_argument("--rounds", type=int, default=6)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    if sys.platform != "darwin" or args.rounds < 1:
        parser.error("requires macOS with a window session and at least one round")
    compiler = args.saanru.resolve()
    results = {mode: [] for mode in ("off", "all")}
    with tempfile.TemporaryDirectory(prefix="fieldnotes-edits-") as d:
        work = Path(d)
        project = work / "gallery"
        shutil.copytree(ROOT / "examples/ui/gallery", project)
        toml = project / "saanru.toml"
        toml.write_text(toml.read_text().replace("../../../registry-saanru/", str(ROOT / "registry-saanru") + "/"))
        entry = project / "src/main.snru"
        source = entry.read_text()
        old = 'text("Fieldnotes", class = "brand")'
        if source.count(old) != 1:
            raise RuntimeError("cannot locate the Fieldnotes brand label")
        load = os.getloadavg()
        for i in range(args.rounds + 1):
            label = f"Fieldnotes revision {i}"
            entry.write_text(source.replace(old, old.replace("Fieldnotes", label)))
            for mode in (("off", "all") if i % 2 == 0 else ("all", "off")):
                sample = measure(compiler, project, work / mode, mode, label)
                results[mode].append(sample)
    report = {"platform": platform.platform(), "cpu": subprocess.check_output(
        ["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip(),
        "compiler": subprocess.check_output([compiler, "version"], text=True).strip(),
        "rounds": args.rounds, "load_before": load, "load_after": os.getloadavg(), "samples": results}
    args.output.write_text(json.dumps(report, indent=2) + "\n")
    for mode, samples in results.items():
        warm = statistics.median(r["ms"] for r in samples[1:])
        print(f"{mode}: cold {samples[0]['ms']:.0f} ms, median edit {warm:.0f} ms")


if __name__ == "__main__":
    main()
