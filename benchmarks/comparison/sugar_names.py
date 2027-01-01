"""Interleave fresh Saanru check processes. Both release binaries must support --timings."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
from time import perf_counter_ns

from blood_check import project


def check(binary, source, cache):
    start = perf_counter_ns()
    run = subprocess.run([binary, "check", source.name, "--timings"], cwd=source.parent, text=True,
                         env={**os.environ, "SAANRU_CACHE": str(cache)}, capture_output=True, check=True)
    wall = (perf_counter_ns() - start) / 1e6
    record = json.loads(run.stderr)
    if record.get("event") != "timings" or record.get("unit") != "ms":
        raise ValueError(f"expected one stage report from {binary}, got {run.stderr!r}")
    return {**record["stages"], "internal_total": record["total"], "process_wall": round(wall, 6)}


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after"):
        parser.add_argument("--" + name, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument("--rounds", type=int, default=12)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    binaries = {"before": args.before, "after": args.after}
    results = {}
    with tempfile.TemporaryDirectory(prefix="saanru-sugar-") as tmp:
        work = Path(tmp)
        large = work / "generated"
        project(large, "saanru", 32, 64)
        actual = Path(__file__).resolve().parents[2] / "examples" / "service-injection" / "main.snru"
        for name, source in (("generated_2082", large / "main.snru"), ("service_injection", actual)):
            for binary in binaries.values():
                check(binary, source, work / "warmup")
            rows = []
            for i in range(args.rounds):
                order = list(binaries) if i % 2 == 0 else list(reversed(binaries))
                rows.append({key: check(binaries[key], source, work / f"{name}-{i}-{key}") for key in order})
            medians = {key: {stage: round(statistics.median(row[key][stage] for row in rows), 6)
                             for stage in rows[0][key]} for key in binaries}
            results[name] = {"medians_ms": medians, "pairs_ms": rows}
    binary_info = {key: {"version": subprocess.check_output([binary, "version"], text=True).strip(),
                         "sha256": hashlib.sha256(binary.read_bytes()).hexdigest()} for key, binary in binaries.items()}
    print(json.dumps({"system": platform.platform(), "rounds": args.rounds, "binaries": binary_info,
                      "workloads": results}, indent=2))
