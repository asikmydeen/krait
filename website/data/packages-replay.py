#!/usr/bin/env python3
"""Replay the five package comparisons with native Saanru 0.7.1 on Apple Silicon.

Run from the repository root with Python 3.12+, Clang, Cargo and Node.js 24/npm:

  python3.12 -B website/data/packages-replay.py \
    --archive ~/Downloads/saanru-macos-arm64.tar.gz \
    --output target/packages-0.7.1.json

The public registry supplies all five Saanru dependencies. Cargo and npm
resolve their own dependencies. The report records installed versions.
"""
import argparse
from datetime import datetime, timezone
from hashlib import file_digest, sha256
import importlib.util
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tarfile
import tempfile
import tomllib

ROOT = Path(__file__).resolve().parents[2]
SUITE = ROOT / 'benchmarks/packages'
RELEASE = 'v0.7.1'
ARCHIVE_SHA = '985d3faf312934cabc7c04357047bac774a0acba9c4b5b20ccae5a5b0e6336c3'
COMPILER_SHA = '4fd29ea54a728841c8fba4cb8940d668a6c6daaeab990da21130474ed15df0db'
REGISTRY = 'https://github.com/asikmydeen/saanru#registry-saanru'
PACKAGES = {'json': '0.3.0', 'csv': '0.2.0', 'args': '0.2.0', 'dates': '0.2.0', 'sqlite': '0.2.0'}
ARGS = ('-w', '640', '--verbose', '--out=small', 'a.png', 'b.png', 'c.png')
SIZE = {'json': 200_000, 'csv': 1_000_000, 'dates': 1_000_000, 'sqlite': 500_000}


def digest(path):
    with path.open('rb') as stream:
        return file_digest(stream, 'sha256').hexdigest()


def run(*command, **kwargs):
    return subprocess.check_output(command, text=True, **kwargs).strip()


def files(path):
    found = {}
    for file in path.rglob('*'):
        relative = file.relative_to(path)
        if file.is_file() and not any(part.startswith('.') for part in relative.parts):
            found[relative] = digest(file)
    return found


def stage(archive, work):
    if digest(archive) != ARCHIVE_SHA:
        raise ValueError('Use the published v0.7.1 macOS ARM64 archive')
    compiler = work / 'saanru'
    with tarfile.open(archive) as packed:
        compiler.write_bytes(packed.extractfile('saanru').read())
    compiler.chmod(0o755)
    if digest(compiler) != COMPILER_SHA or run(compiler, 'version') != 'saanru 0.7.1':
        raise ValueError('Unexpected archive member')
    pinned = ['benchmarks/packages', *(f'registry-saanru/{name}/{version}' for name, version in PACKAGES.items())]
    subprocess.run(['git', 'diff', '--exit-code', RELEASE, '--', *pinned], check=True, cwd=ROOT)
    project = work / 'fixtures'
    project.mkdir()
    for source in SUITE.iterdir():
        if source.suffix in {'.snru', '.rs', '.mjs', '.py'}:
            shutil.copyfile(source, project / source.name)
    (project / 'saanru.toml').write_text('[dependencies]\n' + ''.join(f'{name} = "={version}"\n' for name, version in PACKAGES.items()))
    print(run(compiler, 'install', cwd=project), flush=True)
    lock = tomllib.loads((project / 'packages.lock').read_text())['package']
    if {record['name']: record['version'] for record in lock} != PACKAGES:
        raise ValueError('Unexpected registry versions')
    for record in lock:
        if record.get('registry') != REGISTRY:
            raise ValueError(f'Unexpected registry for {record["name"]}')
        name, version = record['name'], record['version']
        published = project / f'.saanru/packages/{name}-{version}'
        fixture = ROOT / f'registry-saanru/{name}/{version}'
        if files(published) != files(fixture):
            raise ValueError(f'Installed package differs from repository fixture: {name}')
    return compiler, project, lock


def sqlite_info(work, commands):
    probe = work / 'sqlite-version.c'
    probe.write_text('#include <sqlite3.h>\n#include <stdio.h>\nint main(void) { puts(sqlite3_libversion()); }\n')
    exe = work / 'sqlite-version'
    subprocess.run(['cc', probe, '-lsqlite3', '-o', exe], check=True)
    linked = {name: run('otool', '-L', commands['sqlite'][name][0]) for name in ('saanru', 'rust')}
    if not all('/usr/lib/libsqlite3.dylib' in report for report in linked.values()):
        raise ValueError('Native SQLite implementations must link macOS SQLite')
    return {'saanru': run(exe), 'rust': run(exe),
            'node': run('node', '--no-warnings', '-e', 'const { DatabaseSync } = require("node:sqlite"); console.log(new DatabaseSync(":memory:").prepare("select sqlite_version() as version").get().version)'),
            'python': run(commands['sqlite']['python'][0], '-c', 'import sqlite3; print(sqlite3.sqlite_version)')}


def measure(bench, made, work, runs):
    measured = {}
    original = bench.once

    def record(command, starter):
        seconds, peak = original(command, starter)
        name = next(name for name, prepared in commands.items() if command == prepared)
        samples[name].append({'wall_ns': round(seconds * 1e9), 'peak_rss_bytes': peak})
        return seconds, peak

    bench.once = record
    for case, implementations in made.items():
        print(f'Timing {case}', flush=True)
        before = os.getloadavg()
        args = ARGS
        data = None
        if case in ('json', 'csv', 'dates'):
            data = work / f'{case}.txt'
            {'json': bench.orders, 'csv': bench.rows, 'dates': bench.times}[case](data, SIZE[case])
            args = (data,)
        elif case == 'sqlite':
            args = (str(SIZE[case]),)
        commands = {name: [*command, *args] for name, command in implementations.items()}
        samples = {name: [] for name in commands}
        parity = sha256(subprocess.check_output(commands['saanru'])).hexdigest()
        count = runs * 3 if case == 'args' else runs
        times = bench.race(commands, count, None)
        measured[case] = {'count': SIZE.get(case, 1), 'runs': count, 'input_bytes': data.stat().st_size if data else None,
                          'input_sha256': digest(data) if data else None, 'output_sha256': parity,
                          'libraries': {name: bench.TASKS[case][name][1] for name in commands},
                          'samples': {name: points[1:] for name, points in samples.items()},
                          'summary': times, 'load_before': before, 'load_after': os.getloadavg()}
    return measured


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    parser.add_argument('--runs', type=int, default=11)
    args = parser.parse_args()
    if platform.system() != 'Darwin' or platform.machine() != 'arm64' or args.runs < 1:
        parser.error('Use macOS ARM64 and at least one timed round')
    spec = importlib.util.spec_from_file_location('package_benchmarks', SUITE / 'bench.py')
    bench = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(bench)
    with tempfile.TemporaryDirectory(prefix='site-package-replay-') as folder:
        work = Path(folder).resolve()
        for key in list(os.environ):
            if key.startswith('SAANRU_'):
                del os.environ[key]
        os.environ['SAANRU_CACHE'] = str(work / 'compiler-cache')
        compiler, project, packages = stage(args.archive, work)
        bench.HERE = project
        made, libraries = bench.build(list(bench.TASKS), str(compiler), work)
        if {case: set(group) for case, group in made.items()} != {case: set(group) for case, group in bench.TASKS.items()}:
            raise ValueError('A comparison tool is missing')
        report = {'compiler': run(compiler, 'version'), 'compiler_sha256': COMPILER_SHA, 'archive_sha256': ARCHIVE_SHA,
                  'release_revision': run('git', 'rev-list', '-n1', RELEASE, cwd=ROOT),
                  'host': {'cpu': run('sysctl', '-n', 'machdep.cpu.brand_string'), 'logical_cpus': os.cpu_count(),
                           'os': platform.platform(), 'ram_bytes': int(run('sysctl', '-n', 'hw.memsize'))},
                  'context': 'Shared host. Workload implementations ran sequentially. Preparation, output verification, and package installation are outside the timer. Each timed trial starts a fresh process.',
                  'fixture_sources': 'benchmarks/packages at the release revision',
                  'method': f'Output parity uses SHA-256 of stdout before timing. The suite shuffles process order deterministically, runs one warmup, then records {args.runs} trials ({args.runs * 3} for CLI startup). Timed stdout goes to /dev/null.',
                  'packages': packages, 'libraries': libraries,
                  'versions': {'clang': run('cc', '--version').splitlines()[0], 'rust': run('rustc', '--version'),
                               'node': run('node', '--version'), 'npm': run('npm', '--version'), 'python': platform.python_version()},
                  'sqlite_versions': sqlite_info(work, made), 'started_utc': datetime.now(timezone.utc).isoformat()}
        report['tasks'] = measure(bench, made, work, args.runs)
        report['finished_utc'] = datetime.now(timezone.utc).isoformat()
        args.output.write_text(json.dumps(report, indent=2) + '\n')


if __name__ == '__main__':
    main()
