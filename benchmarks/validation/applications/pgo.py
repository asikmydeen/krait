"""Compare ordinary and profile-guided builds on output-checked application workloads."""
import argparse
import hashlib
import json
import os
import platform
import runpy
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

repo = Path(__file__).resolve().parents[3]
packages = repo / "benchmarks/packages"
real = repo / "benchmarks/real"


def output(argv, **kwargs):
    return subprocess.check_output(argv, timeout=240, **kwargs)


def answer(name, data):
    if name == "orders":
        rows, total = data.decode().splitlines()
        return json.loads(rows), int(total)
    return data.split()


def collect(args, work):
    make_orders = runpy.run_path(str(packages / "bench.py"))["orders"]
    make_stations = runpy.run_path(str(real / "bench.py"))["measurements"]
    order_args, station_args, row_args = [], [], []
    for label, scale in (("train", 1), ("measure", 3)):
        orders, stations = work / (label + ".json"), work / (label + ".txt")
        make_orders(orders, args.size * scale)
        make_stations(stations, args.size * scale * 20, seed=scale)
        order_args.append([str(orders)])
        station_args.append([str(stations)])
        row_args.append([str(args.size * scale * 3)])
    cc = shutil.which(os.environ.get("CC", "clang"))
    llvm = os.environ.get("LLVM_PROFDATA") or shutil.which("llvm-profdata")
    if not cc or not llvm:
        raise ValueError("set CC to clang and LLVM_PROFDATA to its matching llvm-profdata")
    env = {**os.environ, "CC": cc, "SAANRU_OFFLINE": "1"}
    report = {"format": 1, "environment": args.environment, "platform": platform.platform(),
              "cpu": platform.processor(), "cores": os.cpu_count(), "size": args.size,
              "rounds": args.rounds, "compiler": output([args.saanru, "version"], text=True).strip(),
              "compiler_sha256": hashlib.sha256(args.saanru.read_bytes()).hexdigest(),
              "cc": output([cc, "--version"], text=True).splitlines()[0], "workloads": {}}
    for name, source, (training, measured) in [
        ("orders", packages / "json_orders.snru", order_args),
        ("sqlite", packages / "sqlite_rows.snru", row_args),
        ("stations", real / "stations.snru", station_args),
    ]:
        directory = work / name
        directory.mkdir()
        # Reuse the same C filename for instrumentation and consumption, even when the system temp path contains spaces.
        generated = directory / "program.c"
        def build(kind, flags):
            cmd = [args.saanru, "build", source, "--emit-c", generated, "-o", kind]
            if flags:
                cmd.extend(["--cc-flags", flags])
            p = subprocess.run(cmd, cwd=directory, env=env, capture_output=True, text=True, timeout=240)
            if p.returncode or "profile data may be out of date" in p.stderr or "no profile data available" in p.stderr:
                raise ValueError(f"{name}/{kind}: {p.stderr}")
            return directory / kind

        vanilla = build("ordinary", "")
        train = build("training", "-fprofile-instr-generate")
        reference = source.with_suffix(".py")
        cases = [answer(name, output([sys.executable, reference, *inputs])) for inputs in (training, measured)]
        recorded = output([train, *training], cwd=directory, env={**env, "LLVM_PROFILE_FILE": "app.profraw"})
        assert answer(name, recorded) == cases[0], name
        output([llvm, "merge", "-o", "app.profdata", "app.profraw"], cwd=directory)
        guided = build("guided", "-fprofile-instr-use=app.profdata -Werror=profile-instr-out-of-date")
        programs = {"ordinary": vanilla, "pgo": guided}
        samples = {mode: [] for mode in programs}
        for mode, program in programs.items():
            assert answer(name, output([program, *measured])) == cases[1], (name, mode)
        for round_ in range(args.rounds):
            for mode in (["ordinary", "pgo"] if round_ % 2 == 0 else ["pgo", "ordinary"]):
                start = time.perf_counter_ns()
                result = output([programs[mode], *measured])
                samples[mode].append((time.perf_counter_ns() - start) / 1e6)
                assert answer(name, result) == cases[1], (name, mode, round_)
        report["workloads"][name] = {"samples_ms": samples,
            "median_ms": {k: statistics.median(v) for k, v in samples.items()},
            "image_bytes": {k: p.stat().st_size for k, p in programs.items()}}
    return report


def main():
    cli = argparse.ArgumentParser(description=__doc__)
    cli.add_argument("--saanru", type=Path, required=True)
    cli.add_argument("--output", type=Path, required=True)
    cli.add_argument("--environment", required=True, help="identify the machine and whether it is reserved")
    cli.add_argument("--rounds", type=int, default=15)
    cli.add_argument("--size", type=int, default=5000, help="base training rows; held-out workloads use three times this size")
    args = cli.parse_args()
    args.saanru = args.saanru.resolve()
    if args.rounds < 1 or args.size < 1:
        cli.error("rounds and size must be positive")
    with tempfile.TemporaryDirectory(prefix="saanru pgo ") as tmp:
        report = collect(args, Path(tmp))
    args.output.write_text(json.dumps(report, indent=2) + "\n")
    for name, result in report["workloads"].items():
        print(name, result["median_ms"])


if __name__ == "__main__":
    main()
