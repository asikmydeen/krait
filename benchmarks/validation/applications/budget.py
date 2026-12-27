"""Calibrate application budgets from repeated baseline collections and check a candidate."""
import argparse
import hashlib
import json
import math
import statistics
import sys
from pathlib import Path

APPS = {"orders", "sqlite", "stations"}
MODES = {"ordinary", "pgo"}
SETTING = ("environment", "platform", "cpu", "cores", "size", "rounds", "cc")


def collection(path):
    raw = path.read_bytes()
    report = json.loads(raw)
    if report.get("format") != 1 or set(report["workloads"]) != APPS:
        raise ValueError(f"{path}: unsupported application report")
    n = report["rounds"]
    if not isinstance(n, int) or n < 1:
        raise ValueError(f"{path}: invalid round count")
    medians = {}
    for name, sample in report["workloads"].items():
        if set(sample["samples_ms"]) != MODES or set(sample["median_ms"]) != MODES:
            raise ValueError(f"{path}: missing timings for {name}")
        medians[name] = {}
        for mode in MODES:
            times = sample["samples_ms"][mode]
            if len(times) != n or not all(type(v) in (int, float) and 0 < v and math.isfinite(v) for v in times):
                raise ValueError(f"{path}: invalid samples for {name}/{mode}")
            observed = statistics.median(times)
            if observed != sample["median_ms"][mode]:
                raise ValueError(f"{path}: inconsistent median for {name}/{mode}")
            medians[name][mode] = observed
    return ({k: report[k] for k in SETTING}, report["compiler_sha256"], hashlib.sha256(raw).hexdigest(), medians)


def calibrate(files):
    runs = [collection(p) for p in files]
    settings, compiler, _, _ = runs[0]
    if len({r[2] for r in runs}) < 2:
        raise ValueError("calibration needs at least two distinct baseline collections")
    if any(s != settings or image != compiler for s, image, _, _ in runs):
        raise ValueError("baseline compiler, workload or environment differs between collections")
    return {"format": 1, "settings": settings, "baseline_compiler": compiler, "reports": [r[2] for r in runs],
            "ceiling_ms": {a: {m: max(r[3][a][m] for r in runs) for m in sorted(MODES)} for a in sorted(APPS)}}


def check(path, budget):
    settings, _, _, medians = collection(path)
    if budget["format"] != 1 or budget["settings"] != settings:
        raise ValueError("candidate environment or workload differs from calibration")
    passed = True
    for app in sorted(APPS):
        for mode in sorted(MODES):
            limit = budget["ceiling_ms"][app][mode]
            if type(limit) not in (int, float) or not math.isfinite(limit) or limit <= 0:
                raise ValueError(f"invalid budget for {app}/{mode}")
            value = medians[app][mode]
            print(f"{app}/{mode}  {value:.2f} ms / {limit:.2f} ms  {'pass' if value <= limit else 'over budget'}")
            passed &= value <= limit
    return passed


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    modes = cli.add_subparsers(dest="mode", required=True)
    baseline = modes.add_parser("calibrate")
    baseline.add_argument("reports", nargs="+", type=Path)
    baseline.add_argument("--output", required=True, type=Path)
    compare = modes.add_parser("check")
    compare.add_argument("budget", type=Path)
    compare.add_argument("candidate", type=Path)
    args = cli.parse_args()
    try:
        if args.mode == "calibrate":
            args.output.write_text(json.dumps(calibrate(args.reports), indent=2) + "\n")
        elif not check(args.candidate, json.loads(args.budget.read_text())):
            sys.exit(1)
    except (KeyError, ValueError, TypeError, OSError) as error:
        cli.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
