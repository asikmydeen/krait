"""Run on 64-bit macOS after cargo build --release. Writes JSON to stdout."""
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import tempfile
import time

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def measure(binary):
    with tempfile.TemporaryFile() as output:
        start = time.perf_counter_ns()
        with subprocess.Popen([binary], stdout=output) as child:
            _, status, usage = os.wait4(child.pid, 0)
            elapsed = time.perf_counter_ns() - start
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                raise RuntimeError((binary, child.returncode))
        output.seek(0)
        return dict(output=output.read().decode(), wall_ms=elapsed / 1e6,
                    cpu_ms=1000 * (usage.ru_utime + usage.ru_stime),
                    rss_bytes=usage.ru_maxrss, file_bytes=binary.stat().st_size)


def compare(folder):
    rng = random.Random(42)
    rows = []
    for name in ['fib', 'loop_sum', 'sieve', 'mandelbrot', 'bytes']:
        source = HERE if name == 'bytes' else HERE.parent
        commands = {
            'Saanru': [ROOT / 'target/release/saanru', 'build', source / (name + '.snru')],
            'C': ['cc', '-O2', source / (name + '.c')],
            'Rust': ['rustc', '-C', 'opt-level=2', HERE / (name + '.rs')],
        }
        order = list(commands)
        for lang, cmd in commands.items():
            subprocess.run(cmd + ['-o', folder / lang], check=True, stdout=sys.stderr)
        reference = subprocess.check_output([folder / 'C']).decode()
        for iteration in range(16):
            rng.shuffle(order)
            for lang in order:
                sample = measure(folder / lang)
                if sample['output'] != reference:
                    raise ValueError((name, lang, sample, reference))
                if iteration:
                    rows.append(dict(kernel=name, language=lang, trial=iteration, **sample))
    return rows


if __name__ == '__main__':
    if sys.platform != 'darwin':
        sys.exit('Uses Darwin RSS units')
    with tempfile.TemporaryDirectory() as tmp:
        print(json.dumps(compare(Path(tmp)), indent=2))
