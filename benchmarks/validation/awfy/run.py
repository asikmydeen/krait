"""Time two pinned Are We Fast Yet? workloads as complete, verified processes."""
import argparse
import json
from pathlib import Path
import platform
import shlex
import shutil
import statistics
import subprocess
import sys
from tempfile import TemporaryDirectory


ROOT = Path(__file__).resolve().parent
UPSTREAM = "18be3568b637d26f84fb6b2d2aa108436cd7cfb9"
CASES = {"sieve": ["100"], "mandelbrot": ["220", "639352"]}


def output(*cmd, cwd=None):
    return subprocess.check_output(cmd, cwd=cwd, text=True, timeout=120).strip()


def run_checked(cmd, cwd):
    subprocess.run(cmd, cwd=cwd, check=True, timeout=120, stdout=subprocess.DEVNULL)


def commands(work, upstream, saanru, node, cxx):
    kr = work / "saanru-awfy"
    cc = work / "cpp-awfy"
    run_checked([saanru, "build", ROOT / "main.snru", "--opt-level", "3", "-o", kr], work)
    run_checked([cxx, "-std=c++17", "-O3", "-ffp-contract=off", "-I", upstream / "C++/src",
                 ROOT / "driver.cpp", "-o", cc], work)

    # The peer languages use their original benchmark methods and verification predicates.
    js = work / "run.cjs"
    js.write_text("""const path = require('node:path');
const [directory, task, count] = process.argv.slice(2);
const runner = require(path.join(directory, task + '.js')).newInstance();
if (!runner.innerBenchmarkLoop(Number(count))) process.exit(1);
""")
    py = work / "run.py"
    py.write_text("""import importlib, sys
directory, task, count = sys.argv[1:4]
sys.path.insert(0, directory)
runner = getattr(importlib.import_module(task), task.capitalize())()
if not runner.inner_benchmark_loop(int(count)):
    raise SystemExit(1)
""")
    result = {}
    for task, args in CASES.items():
        result[task] = {
            "Saanru": [kr, task, *args], "C++": [cc, task, args[0]],
            "Node.js": [node, js, upstream / "JavaScript", task, args[0]],
            "CPython": [sys.executable, "-B", py, upstream / "Python", task, args[0]],
        }
        for cmd in result[task].values():
            run_checked(cmd, work)
    # Also check small inputs through Saanru's independent interpreter.
    for args in (["sieve", "1"], ["mandelbrot", "30", "13243"]):
        run_checked([saanru, "run", "--interp", ROOT / "main.snru", "--", *args], work)
    return result


def measure(work, hyperfine, matrix, rounds):
    rows = {}
    for workload, peers in matrix.items():
        samples = {name: [] for name in peers}
        names = list(peers)
        for round_no in range(rounds):
            start = round_no % len(names)
            order = names[start:] + names[:start]
            for name in order:
                path = work / "sample.json"
                cmd = shlex.join([str(part) for part in peers[name]])
                run_checked([hyperfine, "--shell=none", "--runs", "1", "--export-json", path, cmd], work)
                sample, = json.loads(path.read_text())["results"][0]["measurements"]
                if sample["exit_code"] != 0:
                    raise RuntimeError(f"benchmark failed: {name} {workload}")
                elapsed = sample["time_wall_clock"]
                rss = sample["memory_peak_resident"]
                if (elapsed["unit"], rss["unit"]) != ("second", "byte"):
                    raise ValueError("unknown hyperfine measurement units")
                samples[name].append({"wall_ms": round(elapsed["value"] * 1000, 3),
                                      "peak_rss_bytes": int(rss["value"])})
        rows[workload] = {name: {"median_ms": statistics.median(row["wall_ms"] for row in sample),
                                 "median_rss_mib": statistics.median(row["peak_rss_bytes"] for row in sample) / 2**20,
                                 "samples": sample} for name, sample in samples.items()}
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--awfy", type=Path, required=True, help="unmodified upstream checkout")
    parser.add_argument("--saanru", type=Path, required=True)
    parser.add_argument("--hyperfine", type=Path, required=True, help="hyperfine 2.0.0")
    parser.add_argument("--rounds", type=int, default=8)
    args = parser.parse_args()
    repo = args.awfy.resolve()
    if (output("git", "rev-parse", "HEAD", cwd=repo) != UPSTREAM
            or output("git", "status", "--porcelain", "--", "benchmarks", cwd=repo)):
        parser.error("use the clean upstream benchmark revision " + UPSTREAM)
    if args.rounds < 1:
        parser.error("rounds must be positive")
    saanru, hyperfine = args.saanru.resolve(), args.hyperfine.resolve()
    version = output(hyperfine, "--version")
    if version != "hyperfine 2.0.0":
        parser.error("expected hyperfine 2.0.0")
    node, cxx = shutil.which("node"), shutil.which("clang++")
    if not node or not cxx:
        parser.error("requires Node.js and clang++ on PATH")
    with TemporaryDirectory(prefix="saanru-awfy-") as tmp:
        work = Path(tmp)
        peers = commands(work, repo / "benchmarks", saanru, node, cxx)
        rows = measure(work, hyperfine, peers, args.rounds)
    versions = {"saanru": output(saanru, "version"), "node": output(node, "--version"),
                "python": platform.python_version(), "cxx": output(cxx, "--version").splitlines()[0],
                "hyperfine": version, "os": platform.platform()}
    print(json.dumps({"upstream_commit": UPSTREAM, "versions": versions, "rounds": args.rounds,
                      "results": rows}, indent=2))


if __name__ == "__main__":
    main()
