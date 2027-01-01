"""Time a fresh CLI process checking the same dependency graph in Saanru and Blood."""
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


def project(directory, language, groups, leaves):
    directory.mkdir()
    blood = language == "blood"
    suffix = "blood" if blood else "snru"
    prefix = "namespace study\n" if blood else ""
    fn = "pub fn" if blood else "fn"
    end = "" if blood else ";"
    for group in range(groups):
        definitions = []
        calls = []
        for leaf in range(leaves):
            name = f"leaf_{group}_{leaf}"
            definitions.append(f"{fn} {name}(x: i64) -> i64 {{ x + {leaf + 1} }}")
            calls.append(f"    let n{leaf} = {name}(x){end}")
        definitions.append(f"{fn} group_{group}(x: i64) -> i64 {{\n" + "\n".join(calls) + f"\n    n{leaves - 1}\n}}")
        (directory / f"part{group}.{suffix}").write_text(prefix + "\n".join(definitions) + "\n")
    modules = "" if blood else "".join(f"mod part{g};\n" for g in range(groups)) + "mod separate;\n"
    calls = [f"    let n{g} = " + ("" if blood else f"part{g}::") + f"group_{g}(1){end}" for g in range(groups)]
    (directory / f"main.{suffix}").write_text(prefix + modules + f"{fn} main() {{\n" + "\n".join(calls) + "\n}\n")
    body = directory / f"separate.{suffix}"
    body.write_text(prefix + f"{fn} independent(x: i64) -> i64 {{ x + 1 }}\n")
    if blood:
        (directory / "package.blood").write_text('Package {\n    name: "study"\n    version: "0.1.0"\n    entry: "study.main"\n}\n')
    return body, directory / f"part0.{suffix}"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for language in ("blood", "saanru"):
        parser.add_argument("--" + language, required=True, type=lambda p: Path(p).resolve(strict=True))
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--groups", type=int, default=8)
    parser.add_argument("--leaves", type=int, default=24)
    args = parser.parse_args()
    if min(args.rounds, args.groups, args.leaves) < 1:
        parser.error("rounds, groups and leaves must be positive")

    timings = {name: {} for name in ("saanru", "blood")}
    versions = {name: subprocess.check_output([getattr(args, name), flag], text=True).strip()
                for name, flag in (("saanru", "version"), ("blood", "--version"))}
    cpu = platform.processor() or platform.machine()
    if platform.system() == "Darwin":
        cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
    elif Path("/proc/cpuinfo").is_file():
        descriptions = Path("/proc/cpuinfo").read_text().splitlines()
        cpu = next((line.partition(":")[2].strip() for line in descriptions
                    if line.partition(":")[0].strip() == "model name"), cpu)
    environment = {"cpu": cpu, "logical_cpus": os.cpu_count(), "python": platform.python_version(),
                   "driver_sha256": hashlib.sha256(Path(__file__).read_bytes()).hexdigest(),
                   "blood_sha256": hashlib.sha256(args.blood.read_bytes()).hexdigest()}
    for round_index in range(args.rounds):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            languages = ["saanru", "blood"] if round_index % 2 == 0 else ["blood", "saanru"]
            projects = {lang: project(root / lang, lang, args.groups, args.leaves) for lang in languages}
            for step in ("fresh", "unchanged", "unrelated_body", "called_signature_error", "fixed"):
                for lang in languages:
                    body, called = projects[lang]
                    if step == "unrelated_body":
                        body.write_text(body.read_text().replace("x + 1", "x + 2"))
                    good = "leaf_0_0(x: i64) -> i64 { x + 1 }"
                    bad = "leaf_0_0(x: bool) -> i64 { if x { 1 } else { 0 } }"
                    if step in ("called_signature_error", "fixed"):
                        old, new = (good, bad) if step == "called_signature_error" else (bad, good)
                        source = called.read_text()
                        assert source.count(old) == 1
                        called.write_text(source.replace(old, new))
                    cmd = ([args.blood, "check", "--db", root / "db"] if lang == "blood"
                           else [args.saanru, "check", "main.snru"])
                    start = perf_counter_ns()
                    run = subprocess.run(cmd, cwd=body.parent, capture_output=True, text=True, timeout=120,
                                         env={**os.environ, "SAANRU_CACHE": str(root / "cache")})
                    elapsed = (perf_counter_ns() - start) / 1_000_000
                    diagnostic = run.stdout + run.stderr
                    expected = 1 if step == "called_signature_error" else 0
                    if run.returncode != expected or expected and "bool" not in diagnostic:
                        raise RuntimeError(f"{lang} {step}: exit {run.returncode}\n{diagnostic}")
                    timings[lang].setdefault(step, []).append(round(elapsed, 3))
    summaries = {lang: {step: statistics.median(values) for step, values in times.items()}
                 for lang, times in timings.items()}
    print(json.dumps({"versions": versions, "system": platform.platform(), "environment": environment, "rounds": args.rounds,
                      "groups": args.groups, "leaves_per_group": args.leaves,
                      "median_ms": summaries, "samples_ms": timings}, indent=2))


if __name__ == "__main__":
    main()
