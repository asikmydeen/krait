#!/usr/bin/env python3
"""Benchmark harness for Krait.

Every implementation of a benchmark must print the same result: a benchmark
that disagrees is reported as a mismatch and never counted as a time.

usage: python3 benchmarks/bench.py [--runs N] [--json PATH] [bench ...]
"""

import argparse
import json
import os
import subprocess
import sys
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KRAT = os.path.join(ROOT, "target", "release", "krait")
CC = os.environ.get("CC", "cc")

BENCHES = ["fib", "loop_sum", "mandelbrot", "sieve"]


def command(impl, bench):
    ext = {"krait": "kr", "kraitc": "kr", "kraitc-chk": "kr", "kraitc-opt": "kr", "python": "py", "c": "c"}[impl]
    src = os.path.join(ROOT, "benchmarks", f"{bench}.{ext}")
    if impl == "krait":
        return [KRAT, "run", "--interp", src]
    if impl in ("kraitc", "kraitc-chk", "kraitc-opt"):
        opt = impl == "kraitc-opt"
        chk = impl == "kraitc-chk"
        exe = os.path.join("/tmp", f"krait_native_{'opt_' if opt else 'chk_' if chk else ''}{bench}")
        if not os.path.exists(exe) or os.path.getmtime(exe) < os.path.getmtime(src):
            cmd = [KRAT, "build", src, "-o", exe]
            if not chk:
                cmd.append("--no-check")
            if opt:
                cmd += ["--memoize", "--parallel"]
            subprocess.run(cmd, check=True, capture_output=True)
        return [exe]
    if impl == "python":
        return [sys.executable, src]
    if impl == "c":
        exe = os.path.join("/tmp", f"krait_bench_{bench}")
        if not os.path.exists(exe) or os.path.getmtime(exe) < os.path.getmtime(src):
            subprocess.run([CC, "-O2", "-o", exe, src], check=True)
        return [exe]
    raise ValueError(impl)


def run_once(cmd):
    t0 = time.perf_counter()
    out = subprocess.run(cmd, capture_output=True, check=True)
    return time.perf_counter() - t0, out.stdout.decode().strip()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=3)
    ap.add_argument("--json", default=os.path.join(ROOT, "benchmarks", "results.json"))
    ap.add_argument("benches", nargs="*", default=None)
    args = ap.parse_args()

    if not os.path.exists(KRAT):
        sys.exit(f"error: {KRAT} not found; run `cargo build --release` first")

    benches = args.benches or BENCHES
    impls = ["krait", "kraitc-chk", "kraitc", "kraitc-opt", "python", "c"]
    results = {}
    mismatches = []

    for bench in benches:
        outputs = {}
        times = {}
        for impl in impls:
            cmd = command(impl, bench)
            run_once(cmd)  # warmup
            best = None
            out = None
            for _ in range(args.runs):
                dt, out = run_once(cmd)
                best = dt if best is None else min(best, dt)
            outputs[impl] = out
            times[impl] = best
        baseline = outputs["c"]
        for impl, out in outputs.items():
            if out != baseline:
                mismatches.append((bench, impl, baseline, out))
        results[bench] = {impl: round(times[impl], 4) for impl in impls}

    header = (
        f"{'benchmark':<12}"
        + "".join(f"{i:>14}" for i in impls)
        + f"{'interp/C':>10}{'chk/C':>8}{'kraitc/C':>10}{'opt/C':>9}{'py/C':>8}"
    )
    print(header)
    print("-" * len(header))
    for bench in benches:
        r = results[bench]
        print(
            f"{bench:<12}"
            + "".join(f"{r[i]:>13.4f}s" for i in impls)
            + f"{r['krait'] / r['c']:>9.1f}x{r['kraitc-chk'] / r['c']:>7.1f}x{r['kraitc'] / r['c']:>9.1f}x{r['kraitc-opt'] / r['c']:>8.1f}x{r['python'] / r['c']:>7.1f}x"
        )

    # Compile latency: front end + checker, no execution.
    check_src = os.path.join(ROOT, "benchmarks", "sieve.kr")
    best_check = None
    for _ in range(args.runs + 1):
        dt, _out = run_once([KRAT, "check", check_src])
        best_check = dt if best_check is None else min(best_check, dt)
    print(f"\ncompile latency (krait check benchmarks/sieve.kr): {best_check * 1000:.1f} ms")

    if mismatches:
        print("\nMISMATCHES (not comparable):")
        for bench, impl, expected, got in mismatches:
            print(f"  {bench}/{impl}: expected {expected!r}, got {got!r}")

    payload = {
        "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "platform": subprocess.run(["uname", "-sm"], capture_output=True, text=True).stdout.strip(),
        "runs": args.runs,
        "results_seconds": results,
        "compile_check_seconds": round(best_check, 4),
        "mismatches": mismatches,
    }
    with open(args.json, "w") as f:
        json.dump(payload, f, indent=2)
        f.write("\n")
    print(f"\nwrote {os.path.relpath(args.json, ROOT)}")
    return 1 if mismatches else 0


if __name__ == "__main__":
    sys.exit(main())
