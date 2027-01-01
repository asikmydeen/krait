"""Build two native reservoir simulations and compare repeated runs.

Run python3 -B benchmarks/comparison/blood_runtime.py --saanru /path/to/saanru --blood /path/to/blood.
Requires only the two installed toolchains, a C compiler for Saanru and Python 3.
"""
import argparse
import json
import os
import platform
import shutil
import statistics
import subprocess
import tempfile
import time
from pathlib import Path


SOURCES = Path(__file__).resolve().parent


def reference(samples, seed):
    """Independent integer simulation. Skip complete repeated sensor/storage cycles."""
    stored, imported, spilled, done = 50000, 0, 0, 0
    sensor = seed
    while done < samples:
        start = stored
        chunk = min(samples - done, 65536)
        debit = waste = 0
        for _ in range(chunk):
            sensor = (25173 * sensor + 13849) % 65536
            balance = stored + sensor - 32768
            debit += max(0, -balance)
            waste += max(0, balance - 100000)
            stored = max(0, min(100000, balance))
        repeats = 1
        if chunk == 65536 and sensor == seed and stored == start:
            repeats = (samples - done) // chunk
        done += chunk * repeats
        imported += debit * repeats
        spilled += waste * repeats
    return 7 * imported + 3 * spilled + stored


def run(exe, samples, seed, expected):
    start = time.perf_counter_ns()
    raw = subprocess.check_output([exe, str(samples), str(seed)], timeout=120)
    wall = (time.perf_counter_ns() - start) / 1e6
    value, kernel = map(int, raw.split())
    if value != expected or kernel < 0:
        raise RuntimeError(f"{exe.name}({samples}, {seed}): expected {expected}, got {raw!r}")
    return {"kernel_ms": kernel, "process_ms": round(wall, 3)}


def describe(values):
    return dict(median=round(statistics.median(values), 3), min=min(values), max=max(values))


def benchmark(args, work):
    (work / "package.blood").write_text('Package { name: "reservoir", entry: "reservoir.main" }\n')
    shutil.copyfile(SOURCES / "blood_runtime.blood", work / "main.blood")
    shutil.copyfile(SOURCES / "blood_runtime.snru", work / "main.snru")
    programs = {lang: work / ("reservoir-" + lang) for lang in ("saanru", "blood")}
    subprocess.run([args.saanru, "build", "main.snru", "--opt-level", "3", "-o", programs["saanru"]],
                   cwd=work, check=True, stdout=subprocess.DEVNULL)
    subprocess.run([args.blood, "build", "--release", "--opt", "3", "-o", programs["blood"],
                    "--db", work / "db"], cwd=work, check=True, stdout=subprocess.DEVNULL)
    expected = reference(args.steps, args.seed)
    for exe in programs.values():
        for steps in (0, 10, 65545, args.steps):
            run(exe, steps, args.seed, expected if steps == args.steps else reference(steps, args.seed))
    rows = []
    for index in range(args.rounds):
        order = list(programs) if index % 2 == 0 else list(reversed(programs))
        row = {}
        for lang in order:
            exe = programs[lang]
            row[lang] = run(exe, args.steps, args.seed, expected)
            row[lang]["empty_process_ms"] = run(exe, 0, args.seed, 50000)["process_ms"]
        rows.append(row)
    summaries = {lang: {metric: describe([row[lang][metric] for row in rows])
                        for metric in rows[0][lang]} for lang in programs}
    return {"steps": args.steps, "seed": args.seed, "checksum": expected, "rounds": args.rounds,
            "host": platform.platform(), "cpu": platform.machine(),
            "tools": {tool: subprocess.check_output([getattr(args, tool), "--version"], text=True).strip()
                      for tool in programs}, "cc": os.environ.get("CC", "cc"),
            "summary": summaries, "samples": rows}


if __name__ == "__main__":
    ap = argparse.ArgumentParser(description=__doc__)
    ap.add_argument("--saanru", type=Path, default=Path("target/release/saanru"))
    ap.add_argument("--blood", type=Path, required=True)
    ap.add_argument("--seed", type=int, default=7)
    ap.add_argument("--steps", type=int, default=30000000)
    ap.add_argument("--rounds", type=int, default=8)
    args = ap.parse_args()
    args.saanru = args.saanru.resolve()
    args.blood = args.blood.resolve()
    if not (0 <= args.seed < 65536 and 0 < args.steps <= 1000000000 and args.rounds > 0):
        ap.error("seed must be 0..65535, steps must be 1..1000000000 and rounds must be positive")
    with tempfile.TemporaryDirectory(prefix="blood-runtime-") as temp:
        print(json.dumps(benchmark(args, Path(temp)), indent=2))
