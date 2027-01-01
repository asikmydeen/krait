"""Warm host-to-host compute throughput. Always compare every output."""
import argparse
from array import array
import json
from pathlib import Path
import platform
import random
import statistics
import subprocess
import sys
import tempfile
import time

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root / 'runtime' / 'adapters'))
from saanru_compute import Compute


def tone(value):
    for _ in range(64):
        value = (value % 65521) ** 2 + 13
    return value


def run(args, tmp, name, function):
    maps = ','.join(['tone'] * 64) if name == 'tone' else name
    libs = {}
    for b in args.backends:
        path = tmp / (name + '-' + b + ('.dylib' if sys.platform == 'darwin' else '.so'))
        schedule = b in ('adaptive', 'fork-join')
        backend = 'cpu' if schedule else b
        cmd = [args.compiler, 'compute', root / 'examples/compute/pixels.snru', '--map',
               maps, '--lib', '--backend', backend, '--workers', str(args.workers), '-o', path]
        if schedule:
            cmd.append('--' + b)
        subprocess.run(cmd, check=True)
        libs[b] = Compute(path)
    order = list(libs)
    rng = random.Random(42)
    results = []
    try:
        for n in args.sizes:
            source = array('I', (rng.getrandbits(32) for _ in range(n)))
            reference = array('I', map(function, source)).tobytes()
            out = array('I', [0]) * n
            measurements = {b: [] for b in order}
            for trial in range(args.rounds + 1):
                rng.shuffle(order)
                for b in order:
                    # Never allow the preceding backend's output to mask a missed write.
                    out[:] = array('I', [0xffffffff]) * n
                    start = time.perf_counter_ns()
                    libs[b].map_into(source, out)
                    ns = time.perf_counter_ns() - start
                    if out.tobytes() != reference:
                        raise ValueError((b, name, n, trial))
                    if trial:
                        measurements[b].append(ns)
            medians = {b: round(statistics.median(vals) / 1e6, 4)
                       for b, vals in measurements.items()}
            print(name, n, medians, file=sys.stderr)
            results.append(dict(kernel=name, n=n, median_ms=medians, samples_ns=measurements))
    finally:
        for lib in libs.values():
            lib.shutdown()
    return results


if __name__ == '__main__':
    p = argparse.ArgumentParser()
    p.add_argument('compiler', type=Path)
    p.add_argument('--sizes', type=int, nargs='+', default=[4096, 65536, 1048576])
    p.add_argument('--rounds', type=int, default=30)
    p.add_argument('--workers', type=int, default=8)
    p.add_argument('--backends', nargs='+', default=['serial', 'cpu'])
    opt = p.parse_args()
    with tempfile.TemporaryDirectory() as tmp:
        a = run(opt, Path(tmp), 'intensity', lambda x: ((x >> 8) & 255) ** 2)
        b = run(opt, Path(tmp), 'tone', tone)
        print(json.dumps(dict(machine=platform.machine(), os=platform.system(),
                              workers=opt.workers, rows=a + b), indent=2))
