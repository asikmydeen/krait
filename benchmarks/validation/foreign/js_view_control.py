#!/usr/bin/env python3
"""Compare a fresh mutable Float64Array loan per length call with reusing one Js view.

Requires Python 3, Node.js 22.3+ and a Krait compiler capable of native Node
interop. Each timing and each GC trace gets a separate Node process. Output is
JSON. Raw per-process logs and generated fixtures can be kept with --artifacts.
"""
import argparse
import json
import os
import platform
import re
import shlex
import shutil
import statistics
import subprocess
import tempfile
from pathlib import Path


SOURCE = r'''mod std;
use std::vec::Vec;
extern js fn fresh(xs: &mut Vec<f64>) -> i64 { return xs.length; }
extern js fn view(xs: &mut Vec<f64>) -> Js { return xs; }
extern js fn reused(xs: Js) -> i64 { return xs.length; }
extern js fn begin() -> i64 { process.getBuiltinModule('fs').writeSync(1, 'WORK_BEGIN\n'); return Number(process.hrtime.bigint() / 1000n); }
extern js fn end() -> i64 { const us=Number(process.hrtime.bigint() / 1000n); process.getBuiltinModule('fs').writeSync(1, 'WORK_END\n'); return us; }
fn main() {
    let mut v: Vec<f64> = Vec::new();
    for i in 0..SIZE { v.push(i as f64); }
    PREP
    let mut sum = 0;
    let start = begin();
    for i in 0..CALLS { sum += CALL; }
    let stop = end();
    println(sum, stop - start);
}
'''
ACCOUNTING = r'''mod std;
use std::vec::Vec;
extern js { const views = []; }
extern js fn hold(xs: &mut Vec<f64>) -> i64 { views.push(xs); return process.memoryUsage().external; }
extern js fn before() -> i64 { return process.memoryUsage().external; }
extern js fn totals() -> i64 { return views.reduce((s,v) => s + v.length,0); }
fn main() {
    let mut v: Vec<f64> = Vec::new();
    for i in 0..1000000 { v.push(i as f64); }
    let first = before();
    let one = hold(&mut v);
    let two = hold(&mut v);
    let three = hold(&mut v);
    println(one - first, two - one, three - two, totals());
}
'''
# Sample Node trace prefix: [pid:0x...] 12 ms: Scavenge ... MB, ...
GC_LINE = re.compile(r"^\[\d+:0x[0-9a-fA-F]+\]\s+\d+ ms: .+\bMB,")
STEPS = (("fresh", "", "fresh(&mut v)"), ("reuse", "let a = view(&mut v);", "reused(a)"))


def executable(name):
    path = shutil.which(name)
    if path is None:
        raise ValueError(f"executable unavailable: {name}")
    return str(Path(path).resolve())


def command(args, work, env):
    p = subprocess.run(args, cwd=work, env=env, text=True, capture_output=True)
    if p.returncode:
        raise RuntimeError(f"{args[0]} exited {p.returncode}\n{p.stdout}\n{p.stderr}")
    return p.stdout, p.stderr


def between(lines):
    if lines.count("WORK_BEGIN") != 1 or lines.count("WORK_END") != 1:
        raise ValueError("missing or duplicate work markers")
    start, stop = lines.index("WORK_BEGIN"), lines.index("WORK_END")
    if start >= stop:
        raise ValueError("work markers are out of order")
    return lines[start + 1:stop], lines[stop + 1:]


def collections(lines):
    for line in lines:
        if not GC_LINE.match(line):
            raise ValueError(f"unexpected Node --trace-gc output or benchmark output: {line}")
    return len(lines)


def analyze(output, expected_sum, trace):
    work, trailer = between(output.splitlines())
    # A GC may also happen after the closing marker or after the checksum.
    tail = [line for line in trailer if not GC_LINE.match(line)]
    if len(tail) != 1 or not re.fullmatch(r"[0-9]+ [0-9]+", tail[0]):
        raise ValueError(f"unexpected checksum/timing output: {tail}")
    checksum, micros = map(int, tail[0].split())
    if checksum != expected_sum or micros <= 0:
        raise ValueError(f"expected checksum {expected_sum} and a positive elapsed time, got {tail[0]}")
    if not trace and work:
        raise ValueError(f"unexpected output during untraced run: {work}")
    return micros, collections(work) if trace else None


def run(args, work):
    krait = executable(args.krait)
    node = executable(args.node)
    env = dict(os.environ, KRAIT_NODE=node, KRAIT_CACHE=str(work / "cache"))
    # The Krait CLI uses POSIX execvp to launch Node. A shim lets Node consume
    # --trace-gc since Node rejects that V8 flag inside NODE_OPTIONS.
    shim = work / "node-traced"
    shim.write_text("#!/bin/sh\nexec " + shlex.quote(node) + ' --trace-gc "$@"\n')
    shim.chmod(0o700)
    trace_env = dict(env, KRAIT_NODE=str(shim))
    smoke = """
    const fs = require('node:fs');
    fs.writeSync(1, 'WORK_BEGIN\\n');
    global.gc();
    fs.writeSync(1, 'WORK_END\\n');
    """
    out, err = command([node, "--expose-gc", "--trace-gc", "-e", smoke], work, env)
    if err or not collections(between(out.splitlines())[0]):
        raise ValueError("Node --trace-gc format unavailable; use a compatible Node")
    rows = {}
    sizes = (1000, 1000000)
    for mode, prep, call in STEPS:
        for size in sizes:
            name = f"{mode}-{size}"
            source = SOURCE.replace("SIZE", str(size)).replace("PREP", prep)
            source = source.replace("CALLS", str(args.calls)).replace("CALL", call)
            (work / (name + ".kr")).write_text(source)
            command([krait, "build", name + ".kr", "-o", name], work, env)
            rows[name] = {"elements": size, "checksum": args.calls * size,
                          "untraced_ns_per_call": [], "traced_collections": []}
    for trace in (False, True):
        for rep in range(args.runs):
            names = list(rows)
            # Rotate across rounds and reverse during tracing.
            if trace:
                names.reverse()
            names = names[rep % len(names):] + names[:rep % len(names)]
            for name in names:
                row = rows[name]
                out, err = command([str(work / name)], work, trace_env if trace else env)
                label = "trace" if trace else "time"
                (work / f"{name}.{label}.{rep}.log").write_text(out)
                if err:
                    raise ValueError(f"{name} wrote unexpected stderr: {err}")
                micros, count = analyze(out, row["checksum"], trace)
                if trace:
                    row["traced_collections"].append(count)
                else:
                    row["untraced_ns_per_call"].append(round(1000 * micros / args.calls, 1))
    for row in rows.values():
        row["median_untraced_ns_per_call"] = statistics.median(row["untraced_ns_per_call"])
    (work / "accounting.kr").write_text(ACCOUNTING)
    command([krait, "build", "accounting.kr", "-o", "accounting"], work, env)
    deltas = []
    for _ in range(args.runs):
        out, err = command([str(work / "accounting")], work, env)
        fields = out.split()
        if err or len(fields) != 4 or fields[3] != "3000000":
            raise ValueError(f"unexpected output from external-byte accounting: {out} {err}")
        deltas.append(list(map(int, fields[:3])))
    return {"node": command([node, "--version"], work, env)[0].strip(),
            "v8": command([node, "-p", "process.versions.v8"], work, env)[0].strip(),
            "krait": command([krait, "--version"], work, env)[0].strip(),
            "platform": platform.platform(), "calls": args.calls, "runs": args.runs,
            "rows": rows, "external_byte_deltas_3_retained_views_of_1m_f64": deltas}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--krait", default="krait")
    parser.add_argument("--node", default="node")
    parser.add_argument("--runs", type=int, default=3)
    parser.add_argument("--calls", type=int, default=8192)
    parser.add_argument("--artifacts", type=Path,
                        help="keep fixtures and raw logs in this new directory")
    args = parser.parse_args()
    if args.runs < 1 or not 1 <= args.calls <= (2**63 - 1) // 1_000_000:
        parser.error("runs and calls must be positive and the checksum must fit in i64")
    with tempfile.TemporaryDirectory(prefix="krait-js-view-") as folder:
        work = Path(folder)
        result = run(args, work)
        if args.artifacts:
            # Compiled binaries and caches are deterministic scratch files for this comparison.
            args.artifacts.mkdir(parents=True, exist_ok=False)
            for pattern in ("*.kr", "*.log"):
                for file in work.glob(pattern):
                    shutil.copy(file, args.artifacts)
        print(json.dumps(result, indent=2))


if __name__ == "__main__":
    main()
