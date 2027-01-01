#!/usr/bin/env python3
"""Replay the website's native workloads with the published macOS 0.7.1 compiler.

Obtain CommonMark/cmark 0.31.2 and build cmark with CMake Release and
BUILD_SHARED_LIBS=OFF. Use the same source tree's test/spec.txt and the
cowsay-3.03 tag from cowsay-org/cowsay. Requires macOS ARM64, Python 3.12+,
Apple Clang, Rust/Cargo, Node with node:sqlite and Bun.

Run from the repository root:

python3.12 -B website/data/workloads.py --archive ~/Downloads/saanru-macos-arm64.tar.gz \
  --work target/site-workloads --cmark /path/to/cmark --spec-text /path/to/test/spec.txt \
  --cowsay /path/to/cowsay-3.03 --output target/site-workloads/results.json
"""
import argparse
import datetime
import gzip
import hashlib
import importlib.util
import io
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
import time

ROOT = Path(__file__).resolve().parents[2]
RELEASE = 'v0.7.1'
ARCHIVE_SHA = '985d3faf312934cabc7c04357047bac774a0acba9c4b5b20ccae5a5b0e6336c3'
WEB_VERSIONS = ('hyper', 'node', 'bun')


def existing(path):
    spec = importlib.util.spec_from_file_location(path.stem, ROOT / path)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def digest(path):
    with path.open('rb') as stream:
        return hashlib.file_digest(stream, 'sha256').hexdigest()


def output(*cmd, **kwargs):
    return subprocess.check_output(cmd, text=True, **kwargs).strip()


def prepare(args, compiler, real, web, common):
    work = args.work
    builds = [
        [compiler, 'build', ROOT / 'examples/commonmark/main.snru', '-o', work / 'saanru-mark'],
        [compiler, 'build', ROOT / 'benchmarks/comparison/cowsay/main.snru', '--opt-level', '2', '-o', work / 'saanru-cow'],
        [compiler, 'build', ROOT / 'benchmarks/real/server.snru', '--link', 'sqlite3', '-o', work / 'sqlite-server'],
        [compiler, 'build', ROOT / 'benchmarks/web/server.snru', '-o', work / 'web-server'],
        ['cc', '-O2', '-pthread', ROOT / 'benchmarks/real/load.c', '-o', work / 'sqlite-load'],
        ['cc', '-O2', '-pthread', ROOT / 'benchmarks/web/load.c', '-o', work / 'web-load'],
    ]
    for tool in ('gunzip', 'stations'):
        for name in ('saanru', 'c', 'rust, overflow checks'):
            exe = work / f'{tool}-{name.split(",")[0]}'
            builds.append(real.VERSIONS[name](tool, exe))
    for command in builds:
        subprocess.run(command, check=True)
    hyper = web.build_servers(work, ['hyper']) if not (work / 'hyper.json').exists() else None
    if hyper is not None:
        (work / 'hyper.json').write_text(json.dumps(hyper, default=str))
    for count in (5_000_000, 50_000_000):
        path = work / f'stations-{count}.txt'
        if not path.is_file():
            draft = path.with_suffix('.part')
            real.measurements(draft, count)
            draft.rename(path)
    spec = args.spec_text.read_bytes()
    if common.digest(spec) != '257c41ad946f7a1414a499aca402a1aa8fdac3678532266611348c1cf54f4b80':
        raise ValueError('Use test/spec.txt from cmark 0.31.2')
    (work / 'spec-16.md').write_bytes(b'\n\n'.join([spec] * 16))
    tree = subprocess.check_output(['git', '-C', ROOT, 'archive', RELEASE, 'src', 'std', 'docs', 'tests', 'examples'])
    with tarfile.open(fileobj=io.BytesIO(tree)) as archive:
        files = (member for member in archive if member.isfile() and Path(member.name).suffix in {'.rs', '.snru', '.md', '.py', '.sh'})
        corpus = b''.join(archive.extractfile(member).read() for member in sorted(files, key=lambda member: member.name))
    source = (corpus * (48_000_000 // len(corpus) + 1))[:48_000_000]
    (work / 'source-48mb.gz').write_bytes(gzip.compress(source, 6, mtime=0))


def rotate(names, round_number):
    offset = round_number % len(names)
    return names[offset:] + names[:offset]


def median_rows(samples):
    return {name: {key: statistics.median(s[key] for s in rows) for key in rows[0]} for name, rows in samples.items()}


def files_record(path, commands, samples, order, expected):
    return dict(input_bytes=path.stat().st_size, input_sha256=digest(path), output_sha256=expected,
                executables={name: digest(Path(shutil.which(str(command[0])) or command[0])) for name, command in commands.items()},
                order=order, samples=samples, median=median_rows(samples))


def commonmark(args, common):
    path = args.work / 'spec-16.md'
    expected = subprocess.check_output([args.cmark, '--unsafe', path])
    commands = {'saanru': [args.work / 'saanru-mark', '--commonmark', '--unsafe-html'], 'cmark': [args.cmark, '--unsafe']}
    samples = {name: [] for name in commands}
    order = []
    with tempfile.TemporaryFile() as result, tempfile.TemporaryFile() as errors:
        for step in range(-3, 24):
            names = rotate(list(commands), step)
            if step >= 0:
                order.append(names)
            for name in names:
                sample = common.measure(commands[name], path, expected, result, errors)
                if step >= 0:
                    samples[name].append(sample)
    return files_record(path, commands, samples, order, hashlib.sha256(expected).hexdigest())


def whole_process(args, path, commands, rounds, expected, stdin=False):
    samples = {name: [] for name in commands}
    order = []
    output_file = args.work / 'last.out'
    for step in range(-1, rounds):
        names = rotate(list(commands), step)
        if step >= 0:
            order.append(names)
        for name in names:
            with output_file.open('wb') as result, path.open('rb') as source:
                start = time.perf_counter_ns()
                with subprocess.Popen(commands[name], stdin=source if stdin else subprocess.DEVNULL, stdout=result) as child:
                    _, status, usage = os.wait4(child.pid, 0)
                    elapsed = time.perf_counter_ns() - start
                    child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode or digest(output_file) != expected:
                raise RuntimeError(f'{name} returned different output for {path.name}')
            if step >= 0:
                samples[name].append({'wall_ns': elapsed, 'peak_rss_bytes': usage.ru_maxrss})
    return files_record(path, commands, samples, order, expected)


def command_workloads(args, real, cow):
    work = args.work
    results = {}
    packed = work / 'source-48mb.gz'
    commands = {name: [work / f'gunzip-{name}', packed] for name in ('saanru', 'c', 'rust')}
    commands['gzip'] = ['/usr/bin/gzip', '-dc', packed]
    with gzip.open(packed, 'rb') as original:
        expected = hashlib.file_digest(original, 'sha256').hexdigest()
    results['gunzip'] = whole_process(args, packed, commands, 12, expected)
    for count, threads in ((5_000_000, 1), (50_000_000, 18)):
        path = work / f'stations-{count}.txt'
        names = ('saanru', 'c', 'rust') if threads > 1 else ('saanru',)
        commands = {name: [work / f'stations-{name}', path, str(threads)] for name in names}
        if threads == 1:
            commands['python'] = [sys.executable, ROOT / 'benchmarks/real/stations.py', path]
        with path.open('rb') as source:
            while source.read(1 << 21):
                pass
        expected = real.digest([work / 'stations-c', path, '1'])
        results[f'stations_{count}'] = whole_process(args, path, commands, 6, expected)
    for name, value in cow.ORACLE_FILES.items():
        if digest(args.cowsay / name) != value:
            raise ValueError('Use the pinned cowsay 3.03 source')
    os.environ['COWPATH'] = str(args.cowsay / 'cows')
    os.environ['LC_ALL'] = 'C.UTF-8'
    path = work / 'cowsay-input.txt'
    path.write_bytes(cow.prose())
    commands = {'saanru': [work / 'saanru-cow'], 'perl': ['/usr/bin/perl', args.cowsay / 'cowsay', '-W', '40']}
    with path.open('rb') as source:
        expected = hashlib.sha256(subprocess.check_output(commands['perl'], stdin=source)).hexdigest()
    results['cowsay'] = whole_process(args, path, commands, 10, expected, stdin=True)
    return results


def sqlite(args, real):
    work = args.work
    commands = {'saanru': [work / 'sqlite-server'], 'node': ['node', '--no-warnings', real.HERE / 'server.mjs'], 'bun': ['bun', real.HERE / 'server.mjs']}
    samples = {name: [] for name in commands}
    order = []
    with tempfile.TemporaryDirectory(dir=work) as scratch:
        for name, cmd in commands.items():
            with real.Server(cmd, 1, scratch) as server:
                reply = real.replies(server.port)
            if name == 'saanru':
                expected = reply
            elif reply != expected:
                raise RuntimeError(f'{name} failed API response check')
        for step in range(6):
            names = rotate(list(commands), step)
            order.append(names)
            for name in names:
                with real.Server(commands[name], 1, scratch) as server:
                    sample = json.loads(output(work / 'sqlite-load', str(server.port), '2', '64', '2', 'GET', '/items/#'))
                    sample['rss_bytes'] = server.memory()
                if sample['wrong'] or not sample['per_second']:
                    raise RuntimeError(f'{name} failed API load')
                samples[name].append(sample)
    return dict(order=order, samples=samples, median=median_rows(samples), equivalent_response=True)


def plaintext(args, web):
    work = args.work
    commands = {'saanru': ([work / 'web-server'], 'saanru 0.7.1'), **json.loads((work / 'hyper.json').read_text())}
    commands.update(web.build_servers(work, [name for name in WEB_VERSIONS if name != 'hyper']))
    samples = {name: [] for name in commands}
    order = []
    for cmd, _ in commands.values():
        web.check(cmd)
    for step in range(8):
        names = rotate(list(commands), step)
        order.append(names)
        for name in names:
            server = web.Server(commands[name][0], 1, ())
            try:
                sample = json.loads(output(work / 'web-load', str(server.port), '2', '64', '2', '/plaintext', '1'))
            finally:
                server.end()
            if not sample['per_second']:
                raise RuntimeError(f'{name} failed HTTP load')
            samples[name].append(sample)
    return dict(order=order, samples=samples, median=median_rows(samples), versions={k: v for k, (_, v) in commands.items()})


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', type=Path, required=True)
    parser.add_argument('--work', type=Path, required=True)
    parser.add_argument('--cmark', type=Path, required=True)
    parser.add_argument('--spec-text', type=Path, required=True)
    parser.add_argument('--cowsay', type=Path, required=True)
    parser.add_argument('--output', type=Path, required=True)
    phases = parser.add_mutually_exclusive_group()
    phases.add_argument('--prepare-only', action='store_true')
    phases.add_argument('--reuse-prepared', action='store_true')
    args = parser.parse_args()
    for attr in ('archive', 'work', 'cmark', 'spec_text', 'cowsay', 'output'):
        setattr(args, attr, getattr(args, attr).resolve())
    if digest(args.archive) != ARCHIVE_SHA or platform.system() != 'Darwin' or platform.machine() != 'arm64':
        parser.error('use the published v0.7.1 macOS ARM64 archive on an Apple Silicon Mac')
    args.work.mkdir(parents=True, exist_ok=True)
    compiler = args.work / 'saanru'
    with tarfile.open(args.archive) as archive:
        expected_binary = archive.extractfile('saanru').read()
    if not compiler.exists() or compiler.read_bytes() != expected_binary:
        compiler.write_bytes(expected_binary)
        compiler.chmod(0o755)
    if output(compiler, 'version') != 'saanru 0.7.1' or '0.31.2' not in output(args.cmark, '--version'):
        parser.error('unexpected compiler or cmark version')
    real = existing(Path('benchmarks/real/bench.py'))
    real.SAANRU = compiler
    web = existing(Path('benchmarks/web/bench.py'))
    cow = existing(Path('benchmarks/comparison/cowsay/measure.py'))
    common = existing(Path('examples/commonmark/bench.py'))
    if not args.reuse_prepared:
        prepare(args, compiler, real, web, common)
    if args.prepare_only:
        return
    started = datetime.datetime.now(datetime.timezone.utc).isoformat()
    report = dict(compiler='saanru 0.7.1', compiler_sha256=digest(compiler), archive_sha256=ARCHIVE_SHA,
                  revision=output('git', '-C', ROOT, 'rev-list', '-n1', RELEASE), started_utc=started,
                  host=dict(cpu=output('sysctl', '-n', 'machdep.cpu.brand_string'), workers=os.cpu_count(),
                            system=platform.platform(), ram_bytes=int(output('sysctl', '-n', 'hw.memsize'))),
                  context='Shared unpinned developer host. Workloads timed sequentially on one Apple M5 Pro.',
                  versions={'cmark': output(args.cmark, '--version').splitlines()[0],
                            'clang': output('cc', '--version').splitlines()[0],
                            'rust': output('rustc', '--version'), 'python': platform.python_version(),
                            'gzip': output('/usr/bin/gzip', '--version', stderr=subprocess.STDOUT).splitlines()[0],
                            'perl': output('/usr/bin/perl', '-e', 'print $^V'), 'cowsay': '3.03',
                            'node': output('node', '--version'), 'bun': output('bun', '--version')},
                  load_before=os.getloadavg(),
                  workloads={
                      'commonmark': '24 timed processes per renderer after three warmups, output checked against cmark after every invocation.',
                      'gunzip': '48,000,000 bytes decoded into a temporary file, one warmup and 12 measured processes per tool.',
                      'stations': '5,000,000 readings at one thread and 50,000,000 readings at 18 threads, one warmup and six trial processes per tool.',
                      'cowsay': '10,000,000-byte width-40 ASCII test with a fresh process and file-backed stdin, one warmup and ten timed pairs.',
                      'sqlite': 'One local process, two client threads and 64 persistent connections. API equivalence checked before six two-second GET /items/ID rounds.',
                      'plaintext': 'One local worker, two client threads and 64 persistent connections. Response body, content-type and status checked before eight two-second rounds per server.',
                  })
    for name, take in [('commonmark', lambda: commonmark(args, common)),
                       ('programs', lambda: command_workloads(args, real, cow)),
                       ('sqlite', lambda: sqlite(args, real)), ('plaintext', lambda: plaintext(args, web))]:
        print(f'Timing {name}', flush=True)
        report[name] = take()
        report[f'load_after_{name}'] = os.getloadavg()
    report['finished_utc'] = datetime.datetime.now(datetime.timezone.utc).isoformat()
    args.output.write_text(json.dumps(report, indent=2) + '\n')


if __name__ == '__main__':
    main()
