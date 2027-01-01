#!/usr/bin/env python3
"""Replay the site compute and interop measurements on macOS Apple Silicon.

Requires Python 3.12, Node.js 24, rustc, and Apple Clang. Run from a source
checkout whose benchmark fixtures match v0.7.1. Set up the matching toolchain
on PATH and download saanru-macos-arm64.tar.gz from the v0.7.1 release.

python3.12 -B website/data/compute-interop-replay.py --archive /path/to/saanru-macos-arm64.tar.gz > results.json
"""
import argparse
from datetime import datetime, timezone
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import statistics
import subprocess
import sys
import tarfile
import tempfile


VERSION = '0.7.1'
RELEASE_COMMIT = '197cdffda540f8acac8ac1ff5ed31fb86f4f905e'
ARCHIVE_URL = 'https://github.com/asikmydeen/saanru/releases/download/v0.7.1/saanru-macos-arm64.tar.gz'
ARCHIVE_SHA256 = '985d3faf312934cabc7c04357047bac774a0acba9c4b5b20ccae5a5b0e6336c3'
EXECUTABLE_SHA256 = '4fd29ea54a728841c8fba4cb8940d668a6c6daaeab990da21130474ed15df0db'
INPUTS = (
    'benchmarks/compute/compare.py',
    'examples/compute/pixels.snru',
    'runtime/adapters/saanru_compute.py',
    'benchmarks/validation/foreign/batch_checked.py',
    'benchmarks/validation/foreign/batch_checked.snru',
    'benchmarks/validation/foreign/js_view_control.py',
)
BACKENDS = ('serial', 'cpu', 'metal')
COUNT = 1_048_576
WORKERS = 18
ROUNDS = 30


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def now():
    return datetime.now(timezone.utc).isoformat(timespec='seconds')


def compiler_from(archive, work):
    if digest(archive) != ARCHIVE_SHA256:
        raise ValueError('Use the published v0.7.1 macOS ARM64 archive')
    compiler = work / 'saanru'
    with tarfile.open(archive, 'r:gz') as source:
        compiler.write_bytes(source.extractfile('saanru').read())
    if digest(compiler) != EXECUTABLE_SHA256:
        raise ValueError('Archive member differs from the published executable')
    compiler.chmod(0o755)
    if subprocess.check_output([compiler, 'version'], text=True).strip() != f'saanru {VERSION}':
        raise ValueError('Unexpected compiler version')
    return compiler


def fixture_digests(repo):
    signatures = {path: digest(repo / path) for path in INPUTS}
    for path, signature in signatures.items():
        original = subprocess.check_output(['git', '-C', repo, 'show', f'{RELEASE_COMMIT}:{path}'])
        if hashlib.sha256(original).hexdigest() != signature:
            raise ValueError(f'Use the v{VERSION} version of {path}')
    return signatures


def host_details(node):
    def output(*command):
        return subprocess.check_output(command, text=True).strip()

    gpu = json.loads(output('system_profiler', 'SPDisplaysDataType', '-json'))['SPDisplaysDataType'][0]
    return {
        'hardware': output('sysctl', '-n', 'machdep.cpu.brand_string'),
        'cpu_threads': int(output('sysctl', '-n', 'hw.ncpu')),
        'gpu': gpu['sppci_model'],
        'gpu_cores': int(gpu['sppci_cores']),
        'memory_bytes': int(output('sysctl', '-n', 'hw.memsize')),
        'macos': output('sw_vers', '-productVersion'),
        'macos_build': output('sw_vers', '-buildVersion'),
        'arch': platform.machine(),
        'python': output(sys.executable, '--version'),
        'cc': output('cc', '--version').splitlines()[0],
        'rustc': output('rustc', '--version'),
        'node': output(node, '--version'),
        'timing_context': 'Sequential benchmark runs on an AC-powered shared developer Mac. Background OS and app work, thermal state and CPU affinity were uncontrolled. Compare paths within the same benchmark, host and workload.',
    }


def replay(compiler, node, repo, work, signatures):
    env = {key: value for key, value in os.environ.items()
           if not key.startswith(('SAANRU_', 'DYLD_')) and key != 'NODE_OPTIONS'}
    env.update(SAANRU_PYTHON=str(Path(sys.executable).resolve()), SAANRU_NODE=str(node),
               SAANRU_CACHE=str(work / 'cache'))

    def run(label, fixture, *arguments):
        print(f'{label} started {now()}', file=sys.stderr, flush=True)
        stdout = subprocess.check_output([sys.executable, '-B', repo / fixture, *arguments],
                                         cwd=repo, env=env, text=True, timeout=300)
        return json.loads(stdout)

    start = now()
    sessions = [run(f'Compute session {i + 1}', INPUTS[0], compiler, '--sizes', str(COUNT),
                    '--rounds', str(ROUNDS), '--workers', str(WORKERS), '--backends', *BACKENDS)
                for i in range(3)]
    medians = {}
    for name in ('intensity', 'tone'):
        rows = [next(row for row in session['rows'] if row['kernel'] == name) for session in sessions]
        for row in rows:
            if row['n'] != COUNT or any(len(row['samples_ns'][mode]) != ROUNDS for mode in BACKENDS):
                raise ValueError(f'{name} sample dimensions differ from the configured workload')
        medians[name] = {mode: statistics.median(statistics.median(row['samples_ns'][mode]) for row in rows) / 1e6
                         for mode in BACKENDS}
    compute = {
        'started_utc': start,
        'finished_utc': now(),
        'validation': 'One warmup and 30 shuffled timed library calls per configuration in each of three fresh processes. Each call checked every element against an independent Python result. Compilation and process startup are outside the timer. Calls include output delivery to host buffers and synchronization. The chart uses the median of the three process medians.',
        'medians_ms': medians,
        'sessions': sessions,
    }
    start = now()
    batch = run('Python batch', INPUTS[3], '--saanru', compiler, '--rounds', '5')
    python_batch = {
        'started_utc': start,
        'finished_utc': now(),
        'validation': 'Five fresh processes matched each scalar, batch and local result to the independently computed checksum. Timer excludes input allocation and initialization. The scalar path times the language-boundary calls and the Saanru sum. The batch path times a single call and the Python sum over a read-only memoryview.',
        **batch,
    }
    start = now()
    results = run('Node views', INPUTS[5], '--saanru', compiler, '--node', node, '--runs', '3', '--calls', '8192')
    node_views = {
        'started_utc': start,
        'finished_utc': now(),
        'validation': 'Three fresh timing processes per configuration and another three separate GC-traced processes. All paths verified the sum of lengths for 8,192 calls. The timed loop includes length calls and accumulation, after input initialization and reusable-view creation. GC counts cover the measured loop only. Neither path intentionally copies the vector contents.',
        **results,
    }
    return {
        'released_compiler': {
            'version': f'saanru {VERSION}',
            'commit': RELEASE_COMMIT,
            'archive': ARCHIVE_URL,
            'archive_sha256': ARCHIVE_SHA256,
            'executable_sha256': EXECUTABLE_SHA256,
        },
        'environment': host_details(node),
        'inputs': signatures,
        'commands': {
            'parallel_compute': f'for i in 1 2 3; do python3.12 -B {INPUTS[0]} "$SAANRU" --sizes {COUNT} --rounds {ROUNDS} --workers {WORKERS} --backends {" ".join(BACKENDS)} > "compute-$i.json"; done',
            'python_batch': f'python3.12 -B {INPUTS[3]} --saanru "$SAANRU" --rounds 5',
            'node_views': f'python3.12 -B {INPUTS[5]} --saanru "$SAANRU" --node node --runs 3 --calls 8192',
        },
        'setup': 'Use the v0.7.1 checkout and set SAANRU to the absolute path of the extracted published executable. Run the commands one at a time from the repository root, or run the site replay script with the release archive and a source checkout.',
        'parallel_compute': compute,
        'python_batch': python_batch,
        'node_views': node_views,
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', required=True, type=Path, help='Published macOS ARM64 v0.7.1 release archive')
    parser.add_argument('--repo', type=Path, default=Path(__file__).resolve().parents[2], help='Saanru checkout')
    parser.add_argument('--node', default='node', help='Node.js executable')
    args = parser.parse_args()
    if sys.platform != 'darwin' or platform.machine() != 'arm64':
        parser.error('Use macOS on Apple Silicon')
    node = shutil.which(args.node)
    if not node:
        parser.error(f'Cannot find {args.node}')
    node = Path(node).resolve()
    repo = args.repo.resolve()
    signatures = fixture_digests(repo)
    with tempfile.TemporaryDirectory(prefix='saanru-compute-interop-') as folder:
        work = Path(folder).resolve()
        report = replay(compiler_from(args.archive, work), node, repo, work, signatures)
    print(json.dumps(report, ensure_ascii=False, indent=2))


if __name__ == '__main__':
    main()
