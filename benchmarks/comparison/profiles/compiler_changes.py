"""Compare Saanru compilers on the Blood dependency graph and bounded type-checker growth cases."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
from time import perf_counter_ns

from check import BAD, GOOD, STEPS, measure, project, replace


def ordinary(root, bins, rounds):
    samples = {name: {step: [] for step in STEPS} for name in bins}
    cpu = {name: {step: [] for step in STEPS} for name in bins}
    for n in range(rounds):
        directory = root / str(n)
        directory.mkdir()
        body, called = project(directory / "graph", "saanru", 32, 64)
        for step in STEPS:
            if step == "unrelated_body":
                replace(body, "x + 1", "x + 2")
            elif step == "called_signature_error":
                replace(called, GOOD, BAD)
            elif step == "fixed":
                replace(called, BAD, GOOD)
            outputs = []
            for name in list(bins)[::1 if n % 2 == 0 else -1]:
                env = {**os.environ, "SAANRU_CACHE": str(directory / name)}
                with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
                    start = perf_counter_ns()
                    with subprocess.Popen([bins[name], "check", "main.snru", "--json"], cwd=body.parent,
                                          env=env, stdout=out, stderr=err) as child:
                        _, status, usage = os.wait4(child.pid, 0)
                        child.returncode = os.waitstatus_to_exitcode(status)
                    elapsed = perf_counter_ns() - start
                    out.seek(0)
                    err.seek(0)
                    stdout = out.read()
                    stderr = err.read()
                samples[name][step].append(round(elapsed / 1e6, 3))
                cpu[name][step].append(round((usage.ru_utime + usage.ru_stime) * 1000, 3))
                expected = int(step == "called_signature_error")
                assert child.returncode == expected and stdout and not stderr, (step, status, stdout, stderr)
                events = [json.loads(line) for line in stdout.splitlines()]
                if expected:
                    assert any(e.get("code") == "E_TYPE_MISMATCH" for e in events)
                else:
                    assert events[-1]["status"] == "ok" and events[-1]["functions"] == 2081
                outputs.append(stdout)
            assert outputs[0] == outputs[1], (step, outputs)
    def medians(measures):
        return {name: {step: statistics.median(times) for step, times in steps.items()}
                for name, steps in measures.items()}
    return {"samples_ms": samples, "median_ms": medians(samples), "cpu_ms": cpu, "median_cpu_ms": medians(cpu)}


def match_source(size, local, error=False):
    variants = [f"V{i}" for i in range(size)]
    lines = ["enum Kind { " + ", ".join(variants) + " }", "fn value(k: Kind) -> i64 {"]
    lines.extend(f"    let n{i}: i64 = {i};" for i in range(32))
    lines.append("    match k {")
    for i, variant in enumerate(variants):
        val = "true" if i == size - 1 and error else f"n{i % 32}"
        arm = f"let result = {val}; return result;" if local else f"return {val};"
        lines.append(f"        Kind::{variant} => {{ {arm} }}")
    lines.extend(["    }", "}", "fn main() { println(value(Kind::V0)); }"])
    return "\n".join(lines)


def tuple_source(depth):
    bindings = [f"let x{i} = (x{i-1}, x{i-1});" for i in range(1, depth + 1)]
    return "fn main() { let x0: i64 = 1;\n" + "\n".join(bindings) + "\n}\n"


def stages(compiler, src, cache):
    # wait4 returns RSS for this child only. Pipe output into files so a large diagnostic cannot block.
    env = {**os.environ, "SAANRU_CACHE": str(cache)}
    with tempfile.TemporaryFile() as out, tempfile.TemporaryFile() as err:
        with subprocess.Popen([compiler, "check", src.name, "--json", "--timings"], cwd=src.parent,
                              env=env, stdout=out, stderr=err) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
        out.seek(0)
        err.seek(0)
        diag = out.read()
        timings, = (json.loads(line) for line in err if line.startswith(b'{"event":"timings"'))
    rss = usage.ru_maxrss if sys.platform == "darwin" else usage.ru_maxrss * 1024
    return {"status": child.returncode, "peak_rss_bytes": rss, "stages_ms": timings["stages"],
            "total_ms": timings["total"]}, diag


def evidence(root, bins):
    root.mkdir()
    src = root / "contract.snru"
    src.write_text("fn id(x: i64) -> i64 ensures { result == x } { x }\n"
                   "fn next(x: i64) -> i64 ensures { result > x } { x }\nfn main() {}\n")
    rows = []
    for step in ("original", "line_shift", "repair"):
        if step == "line_shift":
            src.write_text("\n" + src.read_text())
        elif step == "repair":
            src.write_text(src.read_text().replace("result > x", "result == x"))
        outputs = []
        for name, compiler in bins.items():
            def run(flags):
                return subprocess.run([compiler, *flags], cwd=root, env={**os.environ, "SAANRU_CACHE": str(root / name)},
                                      capture_output=True, timeout=60, check=True).stdout
            first = run(["check", src.name, "--json"])
            assert run(["check", src.name, "--json"]) == first
            contract, = [json.loads(line)["contracts"] for line in first.splitlines()
                         if json.loads(line).get("event") == "summary"]
            assert contract["proved"] > 0 and contract["unproved"] == int(step != "repair"), contract
            proofs = run(["proofs", src.name, "--json"])
            outputs.append((first, proofs))
        assert outputs[0] == outputs[1], (step, outputs)
        rows.append(dict(step=step, counts=contract, evidence_sha256=hashlib.sha256(proofs).hexdigest()))
    return rows


def growth(root, bins):
    root.mkdir()
    src = root / "growth.snru"
    rows = []
    for local in (False, True):
        for size in (64, 128, 256, 512, 1024):
            for step in ("cold", "edit", "repair"):
                src.write_text(match_source(size, local, error=step == "edit"))
                output = []
                for name, compiler in bins.items():
                    data, diag = stages(compiler, src, root / name)
                    assert data["status"] == int(step == "edit"), (size, step, diag[:600])
                    output.append(diag)
                    # Arm i (1-based) compared i variants during the old linear lookup.
                    # The index takes one insertion and one lookup per distinct variant.
                    rows.append(dict(kind="match", size=size, local=local, step=step, compiler=name,
                                     lookup_comparisons_if_linear=size * (size + 1) // 2,
                                     indexed_lookups=size, **data))
                assert output[0] == output[1], (size, step, output)
    for depth in (4, 8, 10, 12, 18):
        src.write_text(tuple_source(depth))
        for name, compiler in bins.items():
            if depth > 12 and name == "before":
                continue
            data, diag = stages(compiler, src, root / name)
            assert data["status"] == int(depth == 18), (depth, data, diag[:600])
            if depth == 18:
                assert b"inferred tuple type exceeds" in diag
            rows.append(dict(kind="tuple", depth=depth, expanded_type_nodes=2 ** (depth + 1) - 1,
                             compiler=name, **data))
    return rows


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("before", "after"):
        parser.add_argument("--" + name, required=True, type=Path)
    parser.add_argument("--rounds", type=int, default=15)
    args = parser.parse_args()
    bins = {n: getattr(args, n).resolve(strict=True) for n in ("before", "after")}
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        graph = ordinary(root, bins, args.rounds)
        idx = {}
        for name, compiler in bins.items():
            path = root / ("index-" + name)
            path.mkdir()
            idx[name] = [{k: v for k, v in row.items() if k not in ("stdout", "mode")}
                         for row in measure(path, compiler, "debug")]
        contract = evidence(root / "evidence", bins)
        sizes = growth(root / "growth", bins)
    result = dict(system=platform.platform(), machine=platform.machine(), shared_host=True,
                  rounds=args.rounds, groups=32, leaves_per_group=64,
                  sha256={n: hashlib.sha256(p.read_bytes()).hexdigest() for n, p in bins.items()},
                  ordinary=graph, incremental=idx, contracts=contract, growth=sizes)
    print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
