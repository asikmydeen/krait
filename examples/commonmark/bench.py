"""Compare prebuilt C, Blood and Saanru HTML renderers on identical documents."""
import argparse
import hashlib
import itertools
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
import time


def digest(data):
    return hashlib.sha256(data).hexdigest()


def measure(command, path, expected, output, errors):
    output.seek(0)
    output.truncate()
    errors.seek(0)
    errors.truncate()
    start = time.perf_counter_ns()
    with subprocess.Popen([*command, path], stdout=output, stderr=errors) as child:
        _, status, usage = os.wait4(child.pid, 0)
        elapsed = time.perf_counter_ns() - start
        child.returncode = os.waitstatus_to_exitcode(status)
    errors.seek(0)
    diagnostic = errors.read()
    if child.returncode or diagnostic:
        raise SystemExit(f"{command[0]} failed on {path}: {child.returncode}, {diagnostic!r}")
    output.seek(0)
    if output.read() != expected:
        raise SystemExit(f"HTML differs for {command[0]} on {path}")
    return {"wall_ns": elapsed, "cpu_ns": round((usage.ru_utime + usage.ru_stime) * 1e9),
            "peak_rss_bytes": usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024)}


def host():
    if sys.platform == "darwin":
        cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
        return f"{cpu}, macOS {platform.mac_ver()[0]} {platform.machine()}"
    return f"{platform.platform()} {platform.processor()}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--saanru", required=True, type=Path, help="path to the built saanru-mark")
    parser.add_argument("--baseline", type=Path, help="also measure a previous saanru-mark build")
    parser.add_argument("--cmark", required=True, type=Path)
    parser.add_argument("--bmd", required=True, type=Path)
    parser.add_argument("--spec-text", required=True, type=Path, help="cmark 0.31.2 test/spec.txt")
    parser.add_argument("--rounds", type=int, default=24)
    parser.add_argument("--output", required=True, type=Path)
    args = parser.parse_args()
    if platform.system() not in ("Darwin", "Linux"):
        parser.error("peak RSS measurement requires Linux or macOS")
    if args.rounds < 1:
        parser.error("rounds must be positive")
    root = Path(__file__).resolve().parents[2]
    commands = {"C": [str(args.cmark.resolve()), "--unsafe"],
                "Blood": [str(args.bmd.resolve()), "--commonmark", "--unsafe-html"],
                "Saanru": [str(args.saanru.resolve()), "--commonmark", "--unsafe-html"]}
    if args.baseline:
        commands["Saanru baseline"] = [str(args.baseline.resolve()), "--commonmark", "--unsafe-html"]
    orders = list(itertools.permutations(commands))
    executables = {}
    for name, cmd in commands.items():
        executable = Path(cmd[0])
        version = subprocess.check_output([executable, "--version"], text=True).splitlines()[0]
        executables[name] = dict(version=version, flags=cmd[1:], bytes=executable.stat().st_size,
                                 sha256=digest(executable.read_bytes()))
    report = dict(host=host(), rounds=args.rounds, warmups=3, order=orders, executables=executables,
                  documents={}, load_before=os.getloadavg())
    spec = args.spec_text.read_bytes()
    if digest(spec) != "257c41ad946f7a1414a499aca402a1aa8fdac3678532266611348c1cf54f4b80":
        parser.error("--spec-text must be test/spec.txt from cmark 0.31.2")
    with tempfile.TemporaryDirectory() as directory, tempfile.TemporaryFile() as output, tempfile.TemporaryFile() as errors:
        large = Path(directory) / "spec-16.md"
        large.write_bytes(b"\n\n".join([spec] * 16))
        for label, path in [("README", root / "README.md"), ("spec", args.spec_text), ("spec-16", large)]:
            data = path.read_bytes()
            expected = subprocess.check_output([*commands["C"], path])
            for _ in range(3):
                for cmd in commands.values():
                    measure(cmd, path, expected, output, errors)
            samples = {name: [] for name in commands}
            for i in range(args.rounds):
                for name in orders[i % len(orders)]:
                    samples[name].append(measure(commands[name], path, expected, output, errors))
            summary = {}
            for name, runs in samples.items():
                ns = statistics.median(r["wall_ns"] for r in runs)
                peak = statistics.median(r["peak_rss_bytes"] for r in runs)
                summary[name] = dict(median_ms=ns / 1e6,
                                     median_cpu_ms=statistics.median(r["cpu_ns"] for r in runs) / 1e6,
                                     input_mib_per_second=len(data) * 1e9 / (ns * 2**20),
                                     median_peak_mib=peak / 2**20)
            report["documents"][label] = dict(bytes=len(data), sha256=digest(data),
                                               html_sha256=digest(expected), samples=samples, summary=summary)
            print(label, json.dumps(summary))
    report["load_after"] = os.getloadavg()
    args.output.write_text(json.dumps(report, indent=2) + "\n")


if __name__ == "__main__":
    main()
