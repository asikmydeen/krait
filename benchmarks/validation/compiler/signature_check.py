"""Time a rejected signature edit and verify every diagnostic through its repair."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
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
    run = subprocess.run([compiler, "check", "--json", "main.snru"], cwd=directory,
                         env={**os.environ, "SAANRU_CACHE": str(cache), "SAANRU_OFFLINE": "1"}, capture_output=True, timeout=120)
    return (perf_counter_ns() - start) / 1e6, (run.returncode, run.stdout, run.stderr)


def verify(result, errors, expected_summary):
    status, stdout, stderr = result
    records = [json.loads(line) for line in stdout.splitlines()]
    if status != int(bool(errors)) or stderr:
        raise ValueError(f"unexpected status or stderr: {result!r}")
    if errors:
        if [(row.get("file"), row.get("code")) for row in records] != errors:
            raise ValueError(f"expected diagnostics {errors!r}, got {records!r}")
    else:
        if len(records) != 1 or records[0].get("status") != "ok" or any(
                records[0].get(key) != value for key, value in expected_summary.items()):
            raise ValueError(f"unexpected successful check: {records!r}")


def commonmark(directory):
    directory.mkdir()
    source = Path(__file__).resolve().parents[3] / "examples" / "commonmark"
    for module in source.glob("*.snru"):
        shutil.copyfile(module, directory / module.name)
    called = directory / "text.snru"
    good = "fn ascii_punct(c: i64) -> bool {"
    bad = "fn ascii_punct(flag: bool) -> bool {\n    let c = if flag { 33 } else { 65 };"
    callers = [(file, "E_TYPE_MISMATCH") for file in ("inlines.snru", "syntax.snru", "syntax.snru",
                                                        "syntax.snru", "text.snru", "text.snru")]
    return [("fresh", None, []), ("unchanged", None, []),
            ("first_rejection", (called, good, bad), callers), ("repeated_rejection", None, callers),
            ("all_repaired", (called, bad, good), [])]


def generated(directory, groups, leaves, mixed):
    _, called = project(directory, "saanru", groups, leaves)
    consumer = directory / "consumer.snru"
    good = "leaf_0_0(x: i64) -> i64 { x + 1 }"
    bad = "leaf_0_0(x: bool) -> i64 { if x { 1 } else { 0 } }"
    callers = [("part0.snru", "E_TYPE_MISMATCH")]
    if mixed:
        entry = directory / "main.snru"
        entry.write_text("mod consumer;\n" + entry.read_text())
        replace(entry, "fn main() {", "fn main() {\n    let value = part0::leaf_0_0(consumer::identity<i64>(2));")
        consumer.write_text("fn identity<T>(x: T) -> T { x }\n"
                            "fn positive(n: i64) -> i64 requires { n > 0 } { n }\n"
                            "fn compute() -> i64 { positive(3) }\n")
        callers.insert(0, ("main.snru", "E_TYPE_MISMATCH"))
    steps = [("fresh", None, []), ("unchanged", None, []),
             ("first_rejection", (called, good, bad), callers), ("repeated_rejection", None, callers)]
    if mixed:
        contract = [("consumer.snru", "E_CONTRACT")]
        steps += [("new_contract_error", (consumer, "positive(3)", "positive(0)"), callers + contract),
                  ("signature_repaired", (called, bad, good), contract),
                  ("all_repaired", (consumer, "positive(0)", "positive(3)"), [])]
    else:
        steps.append(("all_repaired", (called, bad, good), []))
    return steps


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("baseline", "candidate"):
        parser.add_argument("--" + name, type=lambda p: Path(p).resolve(strict=True), required=True)
    parser.add_argument("--scenario", choices=("scalar", "mixed", "commonmark"), default="mixed")
    parser.add_argument("--pairs", type=int, default=9)
    parser.add_argument("--groups", type=int, default=32)
    parser.add_argument("--leaves", type=int, default=64)
    args = parser.parse_args()
    if min(args.pairs, args.groups, args.leaves) < 1:
        parser.error("--pairs, --groups and --leaves must be positive")
    mixed = args.scenario == "mixed"
    compilers = {"baseline": args.baseline, "candidate": args.candidate}
    samples = {}
    functions = args.groups * (args.leaves + 1) + 2 + (3 if mixed else 0)
    real = args.scenario == "commonmark"
    expected = {} if real else {"contracts": {"proved": int(mixed), "unproved": 0, "assumed": int(mixed)},
                                "functions": functions - 1}
    for pair in range(args.pairs + 1):
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            directory = root / "project"
            steps = commonmark(directory) if real else generated(directory, args.groups, args.leaves, mixed)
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
                verify(oracle, errors, expected)
                if real and step == "fresh":
                    report = json.loads(oracle[1])
                    expected = {key: report[key] for key in ("functions", "contracts")}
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
                      "compiler_threads": os.environ.get("SAANRU_THREADS"), "scenario": args.scenario, "pairs": args.pairs,
                      **({} if real else {"groups": args.groups, "leaves_per_group": args.leaves, "functions": functions}),
                      "checked_summary": expected,
                      "compiler_sha256": {name: hashlib.sha256(p.read_bytes()).hexdigest() for name, p in compilers.items()},
                      "median_ms": medians, "median_paired_saving_ms": savings, "samples_ms": samples}, indent=2))


if __name__ == "__main__":
    main()
