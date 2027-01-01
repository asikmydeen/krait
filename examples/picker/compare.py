"""Compare ordered filter output with bfzf and drive the same live terminal trace in fzf."""
import argparse
from collections import Counter
import hashlib
import json
import math
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import tempfile
import time

from check import Terminal


REV = '2d107f137191b2c89b36998034017627a48fbf34'
QUERIES = ('instclose', 'cli_verdict', 'test', 'compiler blood !test')


def sample_filter(program, corpus, query):
    with corpus.open('rb') as source, tempfile.TemporaryFile() as capture:
        start = time.perf_counter()
        status = subprocess.run([program, '-f', query], stdin=source, stdout=capture,
                                stderr=subprocess.PIPE)
        ms = (time.perf_counter() - start) * 1000
        capture.seek(0)
        output = capture.read()
    assert not status.stderr and status.returncode == (0 if output else 1), (program, query, status)
    return ms, output


def filters(programs, corpus, runs):
    rows = {}
    for query in QUERIES:
        warm = {name: sample_filter(path, corpus, query)[1] for name, path in programs.items()}
        for name in ('saanru', 'before'):
            if name in warm:
                assert warm[name] == warm['bfzf'], f'{name} ordered output differs for {query!r}'
        assert Counter(warm['saanru'].splitlines()) == Counter(warm['fzf'].splitlines()), query
        ms = {name: [] for name in programs}
        names = list(programs)
        for i in range(runs):
            for name in names[i % len(names):] + names[:i % len(names)]:
                duration, out = sample_filter(programs[name], corpus, query)
                assert out == warm[name], (name, query)
                ms[name].append(round(duration, 3))
        rows[query] = dict(matches=warm['saanru'].count(b'\n'),
                           ordered_sha256=hashlib.sha256(warm['saanru']).hexdigest(),
                           median_ms={n: statistics.median(m) for n, m in ms.items()}, samples_ms=ms)
    return rows


def cpu_seconds(pid):
    clock = subprocess.check_output(['ps', '-o', 'time=', '-p', str(pid)], text=True).strip()
    seconds = 0.
    for part in clock.split(':'):
        seconds = seconds * 60 + float(part)
    return seconds


def trace(program, fzf):
    # Each edit removes a page of rows. A fresh visible marker confirms paint.
    lines = ['ReadyMarker'] + [f'document-{i}' for i in range(1000)]
    edits = [('x', 'VisibleOne'), ('xy', 'VisibleTwo'), ('xyz', 'VisibleThree'), ('xyza', 'VisibleFour')]
    for word, marker in edits:
        lines += [f'{word} {marker}{i:02d}{marker[-1]}{len(word)}' for i in range(30)]
    argv = [program, '--exact', '--no-sort']
    if fzf:
        argv += ['--sync', '--layout=reverse', '--no-color', '--no-bold']
    with Terminal(argv, ('\n'.join(lines) + '\n').encode(), rows=12, cols=60) as term:
        term.expect(b'ReadyMarker')
        startup = (time.monotonic() - term.started) * 1000
        key_ms = []
        for word, marker in edits:
            start = time.monotonic()
            offset = term.send(word[-1].encode())
            # Both layouts expose ten candidate rows under the prompt/count.
            # Require each unique row before advancing to the next keystroke.
            for i in range(10):
                term.expect(f'{i:02d}{marker[-1]}{len(word)}'.encode(), offset)
            key_ms.append(round((time.monotonic() - start) * 1000, 3))
        while term.read(.05):
            pass
        before = len(term.bytes)
        cpu = cpu_seconds(term.pid)
        steady_rss = int(subprocess.check_output(['ps', '-o', 'rss=', '-p', str(term.pid)])) * 1024
        time.sleep(.25)
        cpu = cpu_seconds(term.pid) - cpu
        while term.read(.005):
            pass
        idle_bytes = len(term.bytes) - before
        term.send(b'\x1b[B\r')
        stats = term.finish()
        assert (stats['status'], stats['stdout'], stats['restored']) == (0, b'xyza VisibleFour01r4\n', True), stats
        return dict(startup_ms=round(startup, 3), key_ms=key_ms,
                    pty_output_bytes=len(term.bytes), idle_output_bytes=idle_bytes,
                    idle_cpu_s=round(cpu, 3), steady_rss_bytes=steady_rss, peak_rss_bytes=stats['peak_rss'])


def interactive(programs, runs):
    rows = {n: [] for n in ('saanru', 'fzf')}
    for i in range(runs + 1):
        order = list(rows) if i % 2 == 0 else list(reversed(rows))
        for name in order:
            result = trace(programs[name], name == 'fzf')
            if i:
                rows[name].append(result)
    result = {}
    for name, samples in rows.items():
        latencies = sorted(t for s in samples for t in s['key_ms'])
        result[name] = dict(startup_median_ms=statistics.median(s['startup_ms'] for s in samples),
                            key_p50_ms=statistics.median(latencies),
                            key_p99_ms=latencies[math.ceil(.99 * len(latencies)) - 1],
                            bytes_median=statistics.median(s['pty_output_bytes'] for s in samples),
                            steady_rss_median_bytes=statistics.median(s['steady_rss_bytes'] for s in samples),
                            rss_median_bytes=statistics.median(s['peak_rss_bytes'] for s in samples),
                            samples=samples)
    return result


def main():
    p = argparse.ArgumentParser(description=__doc__)
    for name in ('picker', 'bfzf', 'fzf', 'blood_repo'):
        p.add_argument(name, type=Path)
    p.add_argument('--runs', type=int, default=5)
    p.add_argument('--before', type=Path, help='also check and time a previous picker using the same corpus')
    args = p.parse_args()
    if args.runs < 1:
        p.error('--runs must be positive')
    programs = {n: str(path.resolve()) for n, path in [('saanru', args.picker), ('bfzf',args.bfzf), ('fzf',args.fzf)]}
    if args.before:
        programs['before'] = str(args.before.resolve())
    paths = subprocess.check_output(['git', '-C', args.blood_repo, 'ls-tree', '-r', '--name-only', REV]).splitlines(True)
    data = b''.join((paths * math.ceil(100000 / len(paths)))[:100000])
    with tempfile.TemporaryDirectory() as tmp:
        corpus = Path(tmp) / 'corpus'
        corpus.write_bytes(data)
        report = dict(host=platform.platform(), cpu_count=os.cpu_count(),
                      source_commit=REV, source_paths=len(paths), corpus_bytes=len(data),
                      corpus_sha256=hashlib.sha256(data).hexdigest(), runs=args.runs,
                      fzf_version=subprocess.check_output([programs['fzf'], '--version'],text=True).strip(),
                      binary_bytes={n: os.stat(exe).st_size for n,exe in programs.items()},
                      filters=filters(programs, corpus, args.runs),
                      tty=interactive(programs, args.runs))
    print(json.dumps(report, indent=2))


if __name__ == '__main__':
    main()
