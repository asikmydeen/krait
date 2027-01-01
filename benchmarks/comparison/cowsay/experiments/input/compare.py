"""Build checked cowsay input variants, compare their output to Perl and time fresh processes."""
import argparse
import itertools
import json
import os
import platform
import random
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
COWSAY = HERE.parents[1]
sys.path.insert(0, str(COWSAY))
from measure import ORACLE_FILES, digest, prose

VARIANTS = ('stock', 'whole', 'stream')
SEED = 65389
WHOLE_MAIN = '''
fn main() {
    let text = stdin_read_all();
    let mut widest = 0;
    measure(text, true, &mut widest);
    let mut out = top(widest);
    out.emit(text, true);
    out.finish();
}
'''


def build(saanru, work):
    stream = HERE / 'stream.snru'
    text = stream.read_text()
    # Compile exactly the same row renderer in both controls.
    begin = text.index('// Width 40')
    end = text.index('// When the first read')
    whole = work / 'whole.snru'
    whole.write_text(text[begin:end] + WHOLE_MAIN.lstrip('\n'))
    sources = dict(stock=COWSAY / 'experiments' / 'baseline' / 'main.snru', whole=whole, stream=stream)
    for name, src in sources.items():
        subprocess.run([saanru, 'build', src, '--opt-level', '2', '-o', work / name],
                       stdout=sys.stderr, check=True)
    return {k: digest(v.read_bytes()) for k, v in sources.items()}


def fixtures():
    rng = random.Random(723)
    yield 'empty', b''
    yield 'newline', b'\n'
    yield 'word', b'moo'
    yield 'mixed', b'a brown fox jumps over a very small fence\n'
    yield 'exact', b'a' * 39
    yield 'long-word', b'x' * 100011
    yield 'many-short-rows', b' '.join([b'x' * 21] * 12000)
    yield 'late-full', b'y' * 21 + (b' ' + b'x' * 21) * 8000 + b' ' + b'z' * 39 + b'\n'
    yield 'ten-mb', prose()
    for n in (37, 38, 39, 40, 41, 42, 65533, 65534, 65535, 65536, 65537, 65538, 65539, 131071):
        yield 'no-lf-' + str(n), b'z' * n
        yield 'lf-' + str(n), b'z' * (n - 1) + b'\n'
    for k in range(6):
        words = (bytes([97 + rng.randrange(26)]) * rng.randrange(1, 38) for _ in range(7003 + k))
        yield 'uneven-' + str(k), b' '.join(words) + (b'\n' if k % 2 else b'')
    narrow = (b'x' * 21 + b' ') * (10_000_000 // 22)
    yield 'all-narrow', narrow[:-1] + b'\n'


def parity(work, oracle, perl):
    for name, expected in ORACLE_FILES.items():
        if digest((oracle / name).read_bytes()) != expected:
            raise ValueError(f'expected pinned cowsay 3.03 at {oracle / name}')
    env = dict(os.environ, COWPATH=str(oracle / 'cows'), LC_ALL='C.UTF-8')
    records = []
    for name, data in fixtures():
        ref = subprocess.check_output([perl, oracle / 'cowsay', '-W', '40'], input=data, env=env)
        with tempfile.TemporaryFile() as source:
            source.write(data)
            for variant in VARIANTS:
                for mode in ('regular', 'pipe'):
                    source.seek(0)
                    args = {'stdin': source} if mode == 'regular' else {'input': data}
                    if subprocess.check_output([work / variant], **args) != ref:
                        raise ValueError(f'output differs for {name}, {variant}, {mode}')
        records.append([name, len(data), len(ref), digest(ref)])
        if name in ('ten-mb', 'all-narrow'):
            (work / name).write_bytes(data)
    return records


def sample(binary, source):
    with source.open('rb') as stdin:
        start = time.perf_counter_ns()
        child = subprocess.Popen([binary], stdin=stdin, stdout=subprocess.DEVNULL)
        _, status, usage = os.wait4(child.pid, 0)
        wall = (time.perf_counter_ns() - start) / 1_000_000
        child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, [binary])
    rss_mib = usage.ru_maxrss / (1024**2 if sys.platform == 'darwin' else 1024)
    return [wall, 1000 * (usage.ru_utime + usage.ru_stime), rss_mib]


def summarize(rows, rng):
    medians = {name: [statistics.median(r[name][col] for r in rows) for col in range(3)]
               for name in VARIANTS}
    ratios = {}
    for a, b in itertools.combinations(VARIANTS, 2):
        values = [r[a][0] / r[b][0] for r in rows]
        boot = sorted(statistics.median(rng.choices(values, k=len(values))) for _ in range(10000))
        ratios[f'{a}/{b}'] = [statistics.median(values), boot[249], boot[9749]]
    return medians, ratios


def measure(work, name, sets):
    source = work / name
    rng = random.Random(SEED)
    orders = list(itertools.permutations(VARIANTS)) * sets
    rng.shuffle(orders)
    for v in VARIANTS:
        for _ in range(3):
            sample(work / v, source)
    rows = [{v: sample(work / v, source) for v in order} for order in orders]
    medians, ratios = summarize(rows, rng)
    return dict(input_sha256=digest(source.read_bytes()), samples=rows, median=medians,
                paired_wall_ratio=ratios)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--saanru', type=Path, required=True)
    parser.add_argument('--oracle', type=Path, required=True)
    parser.add_argument('--perl', type=Path, default=Path('/usr/bin/perl'))
    parser.add_argument('--check-only', action='store_true', help='verify output without timing')
    parser.add_argument('--sets', type=int, default=5, help='sets of six orders for each corpus')
    args = parser.parse_args()
    if args.sets < 1:
        parser.error('--sets must be positive')
    with tempfile.TemporaryDirectory(prefix='cowsay-input-') as temp:
        work = Path(temp)
        saanru = args.saanru.resolve()
        sources = build(saanru, work)
        checks = parity(work, args.oracle.resolve(), args.perl)
        measurements = {} if args.check_only else {
            name: measure(work, name, args.sets) for name in ('ten-mb', 'all-narrow')
        }
    cpu = platform.processor()
    if sys.platform == 'darwin':
        cpu = subprocess.check_output(['sysctl', '-n', 'machdep.cpu.brand_string'], text=True).strip()
    result = dict(host=platform.platform(), cpu=cpu,
                  saanru=subprocess.check_output([saanru, '--version'], text=True).strip(),
                  compiler_sha256=digest(saanru.read_bytes()), source_sha256=sources,
                  cc=subprocess.check_output([os.environ.get('CC', 'cc'), '--version'], text=True).splitlines()[0],
                  perl=subprocess.check_output([args.perl, '-e', 'print $^V'], text=True),
                  text_wrap=subprocess.check_output([args.perl, '-MText::Wrap', '-e', 'print $Text::Wrap::VERSION'], text=True),
                  oracle_sha256=ORACLE_FILES, seed=SEED, sets=args.sets,
                  parity_fields=['fixture', 'input_bytes', 'output_bytes', 'perl_output_sha256'],
                  parity=checks, sample_fields=['wall_ms', 'child_cpu_ms', 'max_rss_mib'],
                  ratio_fields=['paired_median', 'bootstrap_2.5%', 'bootstrap_97.5%'],
                  measurements=measurements)
    print(json.dumps(result, indent=1))


if __name__ == '__main__':
    main()
