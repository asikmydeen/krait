#!/usr/bin/env python3
"""Benchmark harness for Saanru.

Every implementation of a benchmark must print the same result: a benchmark
that disagrees is reported as a mismatch and never counted as a time. Every
run is checked, programs are built afresh, and the order of the
implementations changes from round to round. Times are medians of whole
processes. Three separate questions:

  checked    saanru build            against C -O2 and Python: the same algorithm
  unchecked  saanru build --no-check: what the run-time checks cost
  rewritten  --memoize --parallel, checked: not the same algorithm as C any more

`benchmarks/audit/compare.py` adds Rust and memory use.

usage: python3 benchmarks/bench.py [--runs N] [--json PATH] [bench ...]
"""

import argparse
import json
import os
import shutil
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
KRAT = os.path.join(ROOT, "target", "release", "saanru")
CC = os.environ.get("CC", "cc")

BENCHES = ["fib", "loop_sum", "mandelbrot", "sieve"]


IMPLS = {
    "interpreter": None,
    "checked": [],
    "unchecked": ["--no-check"],
    "rewritten": ["--memoize", "--parallel"],
    "python": None,
    "c": None,
}


def command(impl, bench, tmp):
    """Builds the program and returns how to run it."""
    src = os.path.join(ROOT, "benchmarks", bench + {"python": ".py", "c": ".c"}.get(impl, ".snru"))
    if impl == "interpreter":
        return [KRAT, "run", "--interp", src]
    if impl == "python":
        return [sys.executable, src]
    exe = os.path.join(tmp, f"{bench}_{impl}")
    build = [CC, "-O2", "-o", exe, src] if impl == "c" else [KRAT, "build", src, "-o", exe, *IMPLS[impl]]
    subprocess.run(build, check=True, capture_output=True)
    return [exe]


def run_once(cmd):
    t0 = time.perf_counter()
    out = subprocess.run(cmd, capture_output=True, check=True)
    return time.perf_counter() - t0, out.stdout.decode().strip()


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--runs", type=int, default=7)
    ap.add_argument("--json", default=os.path.join(ROOT, "benchmarks", "results.json"))
    ap.add_argument("benches", nargs="*", default=None)
    args = ap.parse_args()

    if not os.path.exists(KRAT):
        sys.exit(f"error: {KRAT} not found; run `cargo build --release` first")

    benches = args.benches or BENCHES
    results, samples, mismatches = {}, {}, []
    tmp = tempfile.mkdtemp(prefix="saanru_bench_")
    try:
        for bench in benches:
            cmds = {impl: command(impl, bench, tmp) for impl in IMPLS}
            expected = run_once(cmds["c"])[1]
            times = {impl: [] for impl in IMPLS}
            for n in range(args.runs + 1):
                order = list(IMPLS)
                order = order[n % len(order) :] + order[: n % len(order)]
                for impl in order:
                    dt, out = run_once(cmds[impl])
                    if out != expected:
                        mismatches.append((bench, impl, expected, out))
                    if n > 0:  # the first round warms up
                        times[impl].append(dt)
            samples[bench] = {impl: [round(t, 5) for t in ts] for impl, ts in times.items()}
            results[bench] = {impl: round(statistics.median(ts), 5) for impl, ts in times.items()}
    finally:
        shutil.rmtree(tmp)

    print("median time, and how many times that of C")
    print(f"{'benchmark':<12}" + "".join(f"{i:>20}" for i in IMPLS))
    for bench in benches:
        r = results[bench]
        print(f"{bench:<12}" + "".join(f"{r[i] * 1000:>10.1f} ms{r[i] / r['c']:>6.1f}x" for i in IMPLS))

    # Compile latency: front end + checker, no execution.
    check_src = os.path.join(ROOT, "benchmarks", "sieve.snru")
    best_check = None
    for _ in range(args.runs + 1):
        dt, _out = run_once([KRAT, "check", check_src])
        best_check = dt if best_check is None else min(best_check, dt)
    print(f"\ncompile latency (saanru check benchmarks/sieve.snru): {best_check * 1000:.1f} ms")

    if mismatches:
        print("\nMISMATCHES (not comparable):")
        for bench, impl, expected, got in mismatches:
            print(f"  {bench}/{impl}: expected {expected!r}, got {got!r}")

    payload = {
        "timestamp": time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime()),
        "platform": subprocess.run(["uname", "-sm"], capture_output=True, text=True).stdout.strip(),
        "runs": args.runs,
        "median_seconds": results,
        "samples_seconds": samples,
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
