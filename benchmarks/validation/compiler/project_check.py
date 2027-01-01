"""Compare two release builds checking the same, already installed Saanru application."""
import argparse
import hashlib
import json
import os
import platform
import statistics
import subprocess
import tempfile
import time
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for option in ("baseline", "candidate", "entry"):
        parser.add_argument("--" + option, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument("--pairs", type=int, default=9)
    args = parser.parse_args()
    if args.pairs < 1:
        parser.error("--pairs must be positive")
    samples = {"baseline": [], "candidate": []}
    compilers = {"baseline": args.baseline, "candidate": args.candidate}
    reference = None
    with tempfile.TemporaryDirectory() as scratch:
        # First pair warms executable and filesystem pages. Every command uses a new process.
        for i in range(args.pairs + 1):
            for build in (("baseline", "candidate") if i % 2 == 0 else ("candidate", "baseline")):
                cmd = [compilers[build], "check", "--json", args.entry]
                start = time.perf_counter_ns()
                run = subprocess.run(cmd, cwd=args.entry.parent, capture_output=True, text=True, timeout=120,
                                     env={**os.environ, "SAANRU_CACHE": str(Path(scratch) / build), "SAANRU_OFFLINE": "1"})
                elapsed = (time.perf_counter_ns() - start) / 1e6
                if run.returncode or run.stderr:
                    raise RuntimeError(f"{build} exit {run.returncode}\n{run.stdout}{run.stderr}")
                result = json.loads(run.stdout)
                if result.get("status") != "ok" or reference is not None and result != reference:
                    raise RuntimeError(f"{build} check report differs: {run.stdout}")
                reference = result
                if i:
                    samples[build].append(round(elapsed, 3))
    print(json.dumps({"system": platform.platform(), "entry": args.entry.name, "contracts": reference["contracts"],
                      "entry_sha256": hashlib.sha256(args.entry.read_bytes()).hexdigest(),
                      "compiler_sha256": {k: hashlib.sha256(p.read_bytes()).hexdigest() for k, p in compilers.items()},
                      "pairs": args.pairs, "samples_ms": samples, "median_ms": {k: statistics.median(v) for k, v in samples.items()},
                      "median_paired_saving_ms": round(statistics.median(a-b for a,b in zip(samples["baseline"], samples["candidate"])), 3)},
                     indent=2))


if __name__ == "__main__":
    main()
