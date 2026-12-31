"""Time a rejected signature edit and verify every diagnostic through its repair."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import tempfile
from time import perf_counter_ns

from blood_check import project


def replace(path, old, new):
    source = path.read_text()
    if source.count(old) != 1:
        raise ValueError(f"expected one occurrence of {old!r} in {path}")
    path.write_text(source.replace(old, new))


def check(compiler, directory, cache):
    start = perf_counter_ns()
    run = subprocess.run([compiler, "check", "--json", "main.kr"], cwd=directory,
                         env={**os.environ, "KRAIT_CACHE": str(cache)}, capture_output=True, timeout=120)
    return (perf_counter_ns() - start) / 1e6, (run.returncode, run.stdout, run.stderr)


def verify(result, errors, mixed, functions):
    status, stdout, stderr = result
    records = [json.loads(line) for line in stdout.splitlines()]
    if status != int(bool(errors)) or stderr:
        raise ValueError(f"unexpected status or stderr: {result!r}")
    if errors:
        if [(row.get("file"), row.get("code")) for row in records] != errors:
            raise ValueError(f"expected diagnostics {errors!r}, got {records!r}")
    else:
        contracts = {"proved": int(mixed), "unproved": 0, "assumed": int(mixed)}
        if (len(records) != 1 or records[0].get("status") != "ok"
                or records[0].get("contracts") != contracts or records[0].get("functions") != functions - 1):
            raise ValueError(f"unexpected successful check: {records!r}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("baseline", "candidate"):
        parser.add_argument("--" + name, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument("--scenario", choices=("scalar", "mixed"), default="mixed")
    parser.add_argument("--pairs", type=int, default=9)
    parser.add_argument("--groups", type=int, default=32)
    parser.add_argument("--leaves", type=int, default=64)
    args = parser.parse_args()
    if min(args.pairs, args.groups, args.leaves) < 1:
        parser.error("--pairs, --groups and --leaves must be positive")
    mixed = args.scenario == "mixed"
    compilers = {"baseline": args.baseline, "candidate": args.candidate}
    samples = {}
    good = "leaf_0_0(x: i64) -> i64 { x + 1 }"
    bad = "leaf_0_0(x: bool) -> i64 { if x { 1 } else { 0 } }"
    callers = [("part0.kr", "E_TYPE_MISMATCH")]
    if mixed:
        callers.insert(0, ("main.kr", "E_TYPE_MISMATCH"))
    contract = [("consumer.kr", "E_CONTRACT")]
    functions = args.groups * (args.leaves + 1) + 2 + (3 if mixed else 0)
    for pair in range(args.pairs + 1):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            directory = root / "project"
            _, called = project(directory, "krait", args.groups, args.leaves)
            consumer = directory / "consumer.kr"
            if mixed:
                entry = directory / "main.kr"
                entry.write_text("mod consumer;\n" + entry.read_text())
                replace(entry, "fn main() {", "fn main() {\n    let value = part0::leaf_0_0(consumer::identity<i64>(2));")
                consumer.write_text("fn identity<T>(x: T) -> T { x }\n"
                                    "fn positive(n: i64) -> i64 requires { n > 0 } { n }\n"
                                    "fn compute() -> i64 { positive(3) }\n")
            steps = [("fresh", None, []), ("unchanged", None, []),
                     ("first_rejection", (called, good, bad), callers), ("repeated_rejection", None, callers)]
            if mixed:
                steps += [("new_contract_error", (consumer, "positive(3)", "positive(0)"), callers + contract),
                          ("signature_repaired", (called, bad, good), contract),
                          ("all_repaired", (consumer, "positive(0)", "positive(3)"), [])]
            else:
                steps.append(("all_repaired", (called, bad, good), []))
            for step, edit, errors in steps:
                if edit:
                    replace(*edit)
                results = {}
                for name in (("baseline", "candidate") if pair % 2 == 0 else ("candidate", "baseline")):
                    elapsed, results[name] = check(compilers[name], directory, root / name)
                    if pair:
                        samples.setdefault(step, {}).setdefault(name, []).append(round(elapsed, 3))
                # The reference has no prior verdict for this step. Compare both byte streams, in order.
                _, oracle = check(args.baseline, directory, root / ("reference-" + step))
                verify(oracle, errors, mixed, functions)
                for name, result in results.items():
                    if result != oracle:
                        raise ValueError(f"{name} differs from cold check at {step}: {result!r} != {oracle!r}")

    medians = {step: {name: statistics.median(times) for name, times in pair.items()}
               for step, pair in samples.items()}
    savings = {step: round(statistics.median(a-b for a, b in zip(pair["baseline"], pair["candidate"])), 3)
               for step, pair in samples.items()}
    cpu = platform.processor() or platform.machine()
    if platform.system() == "Darwin":
        cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
    print(json.dumps({"system": platform.platform(), "cpu": cpu, "logical_cpus": os.cpu_count(),
                      "compiler_threads": os.environ.get("KRAIT_THREADS"), "scenario": args.scenario, "pairs": args.pairs,
                      "groups": args.groups, "leaves_per_group": args.leaves, "functions": functions,
                      "compiler_sha256": {name: hashlib.sha256(p.read_bytes()).hexdigest() for name, p in compilers.items()},
                      "median_ms": medians, "median_paired_saving_ms": savings, "samples_ms": samples}, indent=2))


if __name__ == "__main__":
    main()
