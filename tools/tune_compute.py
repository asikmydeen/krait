"""Offline, output-checked placement for a fused u32 Saanru map."""
from array import array
import argparse
import hashlib
import json
from pathlib import Path
import platform
import random
import statistics
import subprocess
import sys
import tempfile
import time

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / "runtime/adapters"))
from saanru_compute import Compute


def choose(rows):
    # Require a consistent 10% gain before paying for a placement change.
    # Only permit a transition if it is still beneficial at all larger samples.
    cpu = metal = None
    for n, m in reversed(rows):
        if "metal" in m and m["metal"] * 1.10 <= min(m["serial"], m["cpu"]):
            metal = n
        else:
            break
    for n, m in reversed(rows):
        if metal and n >= metal:
            continue
        if m["cpu"] * 1.10 <= m["serial"]:
            cpu = n
        else:
            break
    return cpu, metal


def tune(opt, folder):
    rng = random.Random(42)
    base = [str(opt.compiler), "compute", str(opt.source), "--map", opt.map,
            "--workers", str(opt.workers), "--max-elements", str(max(opt.sizes))]
    certificate = subprocess.check_output(base + ["--explain"])
    backends = ["serial", "cpu"] + (["metal"] if opt.metal else [])
    libs = {}
    try:
        for backend in backends:
            lib = folder / (backend + (".dylib" if sys.platform == "darwin" else ".so"))
            subprocess.run(base + ["--backend", backend, "--lib", "-o", lib], check=True)
            libs[backend] = Compute(lib)
        rows = []
        for n in sorted(set(opt.sizes)):
            src = array("I", (rng.getrandbits(32) for _ in range(n)))
            expected = array("I", [0]) * n
            libs["serial"].map_into(src, expected)
            reference = expected.tobytes()
            timings = {b: [] for b in backends}
            for trial in range(opt.rounds + 1):
                rng.shuffle(backends)
                for b in backends:
                    out = array("I", [0]) * n
                    start = time.perf_counter_ns()
                    libs[b].map_into(src, out)
                    elapsed = time.perf_counter_ns() - start
                    if out.tobytes() != reference:
                        raise ValueError(f"output mismatch for {b} at {n}")
                    if trial:
                        timings[b].append(elapsed)
            rows.append((n, {b: statistics.median(t) for b, t in timings.items()}))
        cpu, metal = choose(rows)
        flags = ["--backend", "auto", "--workers", str(opt.workers),
                 "--max-elements", str(max(opt.sizes)),
                 "--cpu-min", str(cpu or (max(opt.sizes) + 1))]
        if metal:
            flags += ["--metal-min", str(metal)]
        return dict(schema=1, platform=platform.platform(), source=str(opt.source),
                    map=opt.map, certificate_sha256=hashlib.sha256(certificate).hexdigest(),
                    median_ns=rows, rounds=opt.rounds, flags=flags)
    finally:
        for lib in libs.values():
            lib.shutdown()


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("compiler", type=Path)
    p.add_argument("source", type=Path)
    p.add_argument("--map", required=True)
    p.add_argument("--metal", action="store_true")
    p.add_argument("--workers", type=int, default=8)
    p.add_argument("--rounds", type=int, default=30)
    p.add_argument("--sizes", type=int, nargs="+", default=[4096, 65536, 262144, 1048576])
    args = p.parse_args()
    if min(args.sizes) < 1 or max(args.sizes) > 0xfffffffe or args.rounds < 3:
        p.error("use positive element counts below UINT32_MAX and at least three rounds")
    with tempfile.TemporaryDirectory() as tmp:
        print(json.dumps(tune(args, Path(tmp)), indent=2))
