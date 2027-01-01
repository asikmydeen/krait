"""Run the Saanru repository's existing foreign-call microbenchmarks."""
import argparse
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
from time import perf_counter


def capture(args, *, timeout=600, **kwargs):
    p = subprocess.run(args, capture_output=True, text=True, timeout=timeout, **kwargs)
    if p.returncode:
        raise SystemExit(f"{args} -> {p.returncode}\n{p.stdout}\n{p.stderr}")
    return p.stdout.strip()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--repo", type=Path, required=True)
    parser.add_argument("--saanru", type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("rounds must be positive")
    repo, k = args.repo.resolve(), args.saanru.resolve()
    languages = ("python", "javascript", "rust")
    env = dict(os.environ, SAANRU_PYTHON=os.environ.get("SAANRU_PYTHON") or sys.executable,
               SAANRU_NODE=os.environ.get("SAANRU_NODE") or shutil.which("node"))
    rows = {lang: {} for lang in languages}
    elapsed = {lang: [] for lang in languages}
    version = {"system": platform.platform(), "python": capture([env["SAANRU_PYTHON"], "--version"]),
               "node": capture([env["SAANRU_NODE"], "--version"]), "rust": capture(["rustc", "--version"]),
               "cc": capture([env.get("CC", "cc"), "--version"]).splitlines()[0],
               "saanru": capture([k, "version"]), "commit": capture(["git", "rev-parse", "HEAD"], cwd=repo)}
    if sys.platform == "darwin":
        version["cpu"] = capture(["sysctl", "-n", "machdep.cpu.brand_string"])
    with tempfile.TemporaryDirectory() as work:
        tmp = Path(work)
        exe = {lang: tmp / (lang + "-fixture") for lang in languages}
        env["SAANRU_CACHE"] = str(tmp / "cache")
        for lang in languages:
            capture([k, "build", repo / "benchmarks/foreign" / (lang + ".snru"), "-o", exe[lang]], cwd=tmp, env=env)
        for i in range(args.rounds):
            for shift in range(len(languages)):
                lang = languages[(i + shift) % len(languages)]
                started = perf_counter()
                out = capture([exe[lang]], cwd=tmp, env=env)
                elapsed[lang].append(round(perf_counter() - started, 3))
                sample = {}
                for line in out.splitlines():
                    item = re.fullmatch(r"([0-9]+(?:\.[0-9]+)?) ns\s+(.+)", line)
                    if not item or item[2] in sample:
                        raise ValueError(line)
                    sample[item[2]] = float(item[1])
                if len(sample) != {"python": 8, "javascript": 11, "rust": 11}[lang]:
                    raise ValueError(f"unexpected fixture labels: {sample}")
                for label, value in sample.items():
                    rows[lang].setdefault(label, []).append(value)
                print(f"finished round {i+1} {lang}: {elapsed[lang][-1]} seconds", file=sys.stderr, flush=True)
    print(json.dumps({"toolchain": version, "rounds": args.rounds, "statistic": "per fresh process minimum of five rounds in ns/op (last transport rows labeled per element); rounded by upstream fixture",
                      "process_seconds": elapsed, "raw": rows,
                      "median_ns": {lang: {label: statistics.median(vals) for label, vals in data.items()} for lang, data in rows.items()}}, indent=2))


if __name__ == "__main__":
    main()
