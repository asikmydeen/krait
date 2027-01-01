"""Compare normal and reused native test verdicts, including complete CLI startup."""
import argparse
import json
import os
import platform
import statistics
import subprocess
import tempfile
import time
from pathlib import Path

from blood_runtime import reference


def measure(binary, directory, reuse):
    cmd = [binary, "test", "tests.snru", "--json"]
    if reuse:
        cmd.append("--reuse")
    start = time.perf_counter_ns()
    run = subprocess.run(cmd, cwd=directory, env={**os.environ, "SAANRU_CACHE": str(directory / "cache")},
                         capture_output=True, text=True, timeout=120, check=True)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    if run.stderr:
        raise RuntimeError(run.stderr)
    events = [json.loads(line) for line in run.stdout.splitlines()]
    if events[-1] != {"tests": 4, "failed": 0} or any(e["status"] != "ok" for e in events[:-1]):
        raise RuntimeError(run.stdout)
    return round(elapsed, 3), sum(bool(e.get("cached")) for e in events[:-1])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--saanru", type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--steps", type=int, default=30000000)
    args = parser.parse_args()
    if args.rounds < 1 or not 0 <= args.steps <= 100000000:
        parser.error("use positive rounds and 0 to 100000000 steps")
    simulate = Path(__file__).with_name("blood_runtime.snru").read_text().split("fn main()")[0]
    seeds = [7, 11, 13, 19]
    expected = [reference(args.steps, seed) for seed in seeds]
    declarations = [f"fn test_{seed}() -> bool {{ simulate({args.steps}, {seed}) == {value} }}"
                    for seed, value in zip(seeds, expected)]
    samples = {"ordinary": [], "reuse": []}
    with tempfile.TemporaryDirectory() as tmp:
        work = Path(tmp)
        (work / "tests.snru").write_text(simulate + "\n".join(declarations) + "\n")
        for reuse in [False, True]:
            _, hits = measure(args.saanru, work, reuse)
            if hits:
                raise RuntimeError("unexpected saved verdict before warmup")
        for i in range(args.rounds):
            for reuse in ([False, True] if i % 2 == 0 else [True, False]):
                elapsed, hits = measure(args.saanru, work, reuse)
                if hits != (len(seeds) if reuse else 0):
                    raise RuntimeError(f"expected {len(seeds) if reuse else 0} cached tests, got {hits}")
                samples["reuse" if reuse else "ordinary"].append(elapsed)
    print(json.dumps({"system": platform.platform(), "steps_per_test": args.steps, "seeds": seeds,
                      "expected": expected, "samples_ms": samples,
                      "median_ms": {k: statistics.median(v) for k, v in samples.items()}}, indent=2))


if __name__ == "__main__":
    main()
