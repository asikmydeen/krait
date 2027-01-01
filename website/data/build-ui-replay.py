#!/usr/bin/env python3
"""Replay the website's compiler iteration and Fieldnotes workloads on macOS."""
import argparse
import ctypes
from datetime import datetime, timezone
import fcntl
import hashlib
import json
import os
from pathlib import Path
import platform
import plistlib
import re
import shutil
from statistics import median
import subprocess
import sys
import tarfile
import tempfile
from time import perf_counter_ns
from uuid import uuid4

VERSION = '0.7.1'
ARCHIVE_SHA256 = '985d3faf312934cabc7c04357047bac774a0acba9c4b5b20ccae5a5b0e6336c3'
RELEASE_COMMIT = '197cdffda540f8acac8ac1ff5ed31fb86f4f905e'
WINDOW_LOCK = '/tmp/saanru-window.lock'
CC = '/usr/bin/cc'
FRAMEWORKS = ('AppKit', 'CoreText', 'Metal', 'QuartzCore', 'CoreGraphics', 'UniformTypeIdentifiers', 'ImageIO')
# A playback window does not activate the application. A drawable can be submitted
# without a presentation callback when the window is occluded or the display is unavailable.
METAL_PROBE = r"""
#import <Metal/Metal.h>
#import <QuartzCore/QuartzCore.h>
#include <stdatomic.h>
#include <stdio.h>

static void gallery_first_drawable(id<CAMetalDrawable> drawable) {
    static atomic_flag submitted = ATOMIC_FLAG_INIT, presented = ATOMIC_FLAG_INIT;
    if (!atomic_flag_test_and_set(&submitted)) {
        fprintf(stderr, "gallery-submitted %.9f\n", CACurrentMediaTime());
    }
    [drawable addPresentedHandler:^(id<MTLDrawable> actual) {
        double when = actual.presentedTime;
        if (when > 0 && !atomic_flag_test_and_set(&presented)) {
            fprintf(stderr, "gallery-presented %.9f\n", when);
        }
    }];
}
"""
TRACE = ('light', 'settle', 'read', 'read press Tidal inlet 2', 'settle', 'read',
         'read focus Search recordings', 'type 9999', 'settle', 'read',
         'read press Save recording', 'settle', 'read', 'wait 250', 'quit')
FRAMES = (('10000 recordings', 'Glasshouse 1', 'Save recording'),
          ('10000 recordings', 'Tidal inlet 2', 'Remove from saved'),
          ('1 recording', 'Stone bridge 9999', 'Save recording'),
          ('1 recording', 'Stone bridge 9999', 'Remove from saved'))


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def output(*args, **kwargs):
    return subprocess.check_output(args, text=True, **kwargs).strip()


def elapsed(args, cwd, env, timeout=120):
    start = perf_counter_ns()
    result = subprocess.run(args, cwd=cwd, env=env, capture_output=True, timeout=timeout)
    return (perf_counter_ns() - start) / 1e6, result


def check_trials(compiler, work, env, rounds, repo):
    sys.path.insert(0, str(repo / 'benchmarks/validation/compiler'))
    from signature_check import generated, replace, verify

    steps = {}
    diagnostics = {}
    expected = {'contracts': {'proved': 1, 'unproved': 0, 'assumed': 1}, 'functions': 2084}
    for i in range(rounds + 1):
        trial = work / f'check-{i}'
        trial.mkdir()
        project = trial / 'project'
        for step, edit, errors in generated(project, 32, 64, True):
            if edit:
                replace(*edit)
            args = [compiler, 'check', '--json', 'main.snru']
            duration, timed = elapsed(args, project, {**env, 'SAANRU_CACHE': str(trial / 'check-cache')})
            _, cold = elapsed(args, project, {**env, 'SAANRU_CACHE': str(trial / f'control-{step}')})
            observed = (timed.returncode, timed.stdout, timed.stderr)
            verify(observed, errors, expected)
            if observed != (cold.returncode, cold.stdout, cold.stderr):
                raise ValueError(f'{step} disagrees with its cold check')
            diagnostics[step] = errors
            if i:
                steps.setdefault(step, []).append(duration)
    return {'command': 'saanru check --json main.snru', 'rounds': rounds, 'warmup': 1, 'groups': 32,
            'leaf_functions_per_group': 64, 'source_functions': 2085, 'checked_summary': expected,
            'expected_diagnostics': diagnostics, 'samples_ms': steps,
            'median_ms': {name: median(samples) for name, samples in steps.items()}}


def hello_trials(compiler, work, env, rounds, repo):
    source = work / 'hello.snru'
    shutil.copyfile(repo / 'examples/hello.snru', source)
    samples = {'first': [], 'cached': []}
    for i in range(rounds + 1):
        cache = work / f'hello-cache-{i}'
        settings = {**env, 'SAANRU_CACHE': str(cache)}
        durations = []
        saved = None
        for mode in samples:
            if mode == 'first' and cache.exists():
                raise ValueError('first run has a cache')
            duration, result = elapsed([compiler, 'run', source.name], work, settings)
            if result.returncode or result.stdout != b'hello, saanru\n' or result.stderr:
                raise ValueError(f'{mode} launch did not run a clean native program: {result}')
            binaries = [path for path in cache.glob('*/program') if path.is_file()]
            if len(binaries) != 1:
                raise ValueError(f'expected one native cache artifact for {mode}, got {binaries}')
            status = binaries[0].stat()
            identity = (binaries[0], status.st_ino, status.st_mtime_ns)
            if saved is not None and saved != identity:
                raise ValueError('second launch replaced its native artifact')
            saved = identity
            durations.append((mode, duration))
        if i:
            for name, duration in durations:
                samples[name].append(duration)
    return {'command': 'saanru run hello.snru', 'fixture': 'examples/hello.snru', 'source_sha256': digest(source),
            'rounds': rounds, 'warmup': 1, 'expected_stdout': 'hello, saanru\n', 'samples_ms': samples,
            'median_ms': {name: median(rows) for name, rows in samples.items()}}


def changed(text, before, after):
    if text.count(before) != 1:
        raise ValueError(f'expected one source anchor {before!r}')
    return text.replace(before, after)


def gallery(work, repo):
    project = work / 'gallery'
    shutil.copytree(repo / 'examples/ui/gallery', project, ignore=shutil.ignore_patterns('.saanru', 'dist'))
    app_id = f'org.saanru.bench.fieldnotes.run{uuid4().hex}'
    manifest = project / 'saanru.toml'
    text = manifest.read_text()
    text = re.sub(r'(?m)^id = "[^"]+"$', f'id = "{app_id}"', text, count=1)
    text = text.replace('../../../registry-saanru/', str(repo / 'registry-saanru') + '/')
    manifest.write_text(text)
    return project, app_id


def window_trials(compiler, work, env, rounds, repo):
    project, app_id = gallery(work, repo)
    entry = project / 'src/main.snru'
    entry.write_text(changed(entry.read_text(),
        'fn main() { std::ui::run("Fieldnotes", start(10000), update, view); }', '''fn main() {
    let mut opt = std::ui::options("Fieldnotes timing");
    opt.width = 900; opt.height = 560;
    std::ui::run_as(opt, start(10000), std::ui::Inbox::new<Msg>(), |m: &mut Model, msg: Msg, inbox: &std::ui::Inbox<Msg>| { update(m, msg); }, view);
}'''))
    generated_c = work / 'gallery.c'
    subprocess.run([compiler, 'build', entry, '--emit-c', generated_c, '-o', work / 'original'],
                   cwd=project, env=env, check=True, capture_output=True, timeout=180)
    runtime = work / 'runtime'
    shutil.copytree(repo / 'runtime', runtime)
    metal = runtime / 'window/metal.m'
    metal.write_text(METAL_PROBE + changed(metal.read_text(), '    [d present];',
                                           '    gallery_first_drawable(d);\n    [d present];'))
    obj = work / 'window.o'
    subprocess.run([CC, '-fobjc-arc', '-O2', '-w', '-c', runtime / 'window.m', '-o', obj],
                   env=env, check=True, capture_output=True, timeout=180)
    bundle = work / 'Fieldnotes timing.app/Contents'
    exe = bundle / 'MacOS/fieldnotes-timing'
    exe.parent.mkdir(parents=True)
    with (bundle / 'Info.plist').open('wb') as stream:
        plistlib.dump({'CFBundleIdentifier': app_id, 'CFBundleExecutable': exe.name,
                       'CFBundleName': 'Fieldnotes timing', 'CFBundlePackageType': 'APPL'}, stream)
    libs = [item for name in FRAMEWORKS for item in ('-framework', name)]
    subprocess.run([CC, '-std=c11', '-O2', '-w', generated_c, obj, *libs, '-o', exe],
                   env=env, check=True, capture_output=True, timeout=180)
    clock = ctypes.CDLL('/System/Library/Frameworks/QuartzCore.framework/QuartzCore').CACurrentMediaTime
    clock.restype = ctypes.c_double
    settings = {**env, 'SAANRU_UI_PLAY': ';'.join(TRACE), 'SAANRU_UI_TIMES': '1'}
    samples = []
    with open(WINDOW_LOCK, 'a') as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        for i in range(rounds + 1):
            start = clock()
            result = subprocess.run([exe], cwd=project, env=settings, capture_output=True, text=True, timeout=60)
            if result.returncode:
                raise ValueError(f'Fieldnotes failed: {result.stderr}')
            states = re.findall(r'^AXStaticText Value=(\d+ recordings?) at .*?\n'
                                r'.*?^AXStaticText Value=([^\n]*?) at [^\n]+\n'
                                r'AXButton Description=(Save recording|Remove from saved) AXPress',
                                result.stdout, re.M | re.S)
            if tuple(states) != FRAMES:
                raise ValueError(f'Fieldnotes visible state mismatch: {states!r}')
            initial = result.stdout.split('AXStaticText Value=10000 recordings', 2)[1]
            top, height = map(float, re.search(r'AXList Description=Recordings at [^ ]+ (\S+) [^ ]+ (\S+)', initial).groups())
            rows = re.findall(r'AXPress row \d+ of 10000 at [^ ]+ (\S+) [^ ]+ (\S+)', initial)
            visible = sum(float(y) < top + height and float(y) + float(h) > top for y, h in rows)
            submitted, = re.findall(r'^gallery-submitted (\S+)$', result.stderr, re.M)
            presented = re.search(r'^gallery-presented (\S+)$', result.stderr, re.M)
            first = (float(submitted) - start) * 1000
            timed = re.search(r'(\d+) frames, from event to drawn: median ([\d.]+) ms, 99% ([\d.]+) ms', result.stderr)
            if not (visible == 7 and 0 < first < 60000 and timed):
                raise ValueError(f'invalid Fieldnotes timing or layout: {visible}, {first}, {result.stderr}')
            if i:
                samples.append({'launch_to_first_submit_ms': first,
                                'launch_to_first_present_ms': (float(presented[1]) - start) * 1000 if presented else None,
                                'visible_rows': visible, 'frames': int(timed[1]),
                                'event_to_draw_p50_ms': float(timed[2]), 'event_to_draw_p99_ms': float(timed[3])})
    first_values = [row['launch_to_first_submit_ms'] for row in samples]
    present_values = [row['launch_to_first_present_ms'] for row in samples if row['launch_to_first_present_ms'] is not None]
    return {'rounds': rounds, 'warmup': 1, 'viewport_points': [900, 560], 'records': 10000,
            'events': TRACE, 'expected_accessibility_states': FRAMES,
            'probe_source_sha256': hashlib.sha256(METAL_PROBE.encode()).hexdigest(),
            'samples': samples,
            'first_submit_ms': {'median': median(first_values), 'min': min(first_values), 'max': max(first_values)},
            'first_present_ms': {'median': median(present_values), 'min': min(present_values), 'max': max(present_values)} if len(present_values) == rounds else None,
            'event_to_draw_ms': {key: median(row[f'event_to_draw_{key}_ms'] for row in samples) for key in ('p50', 'p99')}}


def edit_trials(compiler, work, env, rounds, repo):
    project, _ = gallery(work, repo)
    entry = project / 'src/main.snru'
    original = entry.read_text()
    anchor = 'text("Fieldnotes", class = "brand")'
    samples = {'off': [], 'all': []}
    settings = {**env, 'SAANRU_UI_PLAY': 'settle;read;quit'}
    for i in range(rounds + 1):
        revision = f'Fieldnotes revision {i}'
        entry.write_text(changed(original, anchor, anchor.replace('Fieldnotes', revision)))
        with open(WINDOW_LOCK, 'a') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            for mode in (('off', 'all') if i % 2 == 0 else ('all', 'off')):
                cache = work / mode
                before = set(cache.glob('objects/*/*.o'))
                duration, result = elapsed([compiler, 'run'], project,
                                           {**settings, 'SAANRU_CACHE': str(cache), 'SAANRU_PARTS': mode}, timeout=180)
                if result.returncode or b'using the interpreter' in result.stderr:
                    raise ValueError(f'Fieldnotes failed to launch natively: {result.stderr!r}')
                if f'AXStaticText Value={revision} at '.encode() not in result.stdout:
                    raise ValueError(f'Fieldnotes did not expose {revision!r}')
                after = set(cache.glob('objects/*/*.o'))
                if mode == 'all' and not {'start.o', 'runtime.o'}.issubset(path.name for path in after):
                    raise ValueError('sectioned C build did not populate its cache')
                samples[mode].append({'ms': duration, 'new_objects': len(after - before)})
    return {'command': 'saanru run', 'records': 10000, 'rounds': rounds,
            'order': 'alternating; off before all in the first run', 'samples_including_initial_build': samples,
            'median_edit_ms': {key: median(row['ms'] for row in data[1:]) for key, data in samples.items()}}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--archive', type=Path, required=True)
    parser.add_argument('--repo', type=Path, default=Path(__file__).resolve().parents[2])
    parser.add_argument('--suite', choices=('check', 'hello', 'window', 'edits'), required=True)
    parser.add_argument('--rounds', type=int)
    parser.add_argument('--output', type=Path, required=True)
    args = parser.parse_args()
    repo = args.repo.resolve(strict=True)
    trials = {'check': (check_trials, 9), 'hello': (hello_trials, 15),
              'window': (window_trials, 12), 'edits': (edit_trials, 6)}
    run, default_rounds = trials[args.suite]
    rounds = default_rounds if args.rounds is None else args.rounds
    if platform.system() != 'Darwin' or platform.machine() != 'arm64' or rounds < 1:
        parser.error('requires Apple Silicon macOS and at least one measured round')
    if digest(args.archive) != ARCHIVE_SHA256:
        parser.error('the archive must be the published v0.7.1 macOS arm64 archive')
    if output('git', '-C', repo, 'rev-parse', 'v0.7.1^{}') != RELEASE_COMMIT:
        parser.error('fetch and verify the Saanru v0.7.1 tag')
    subprocess.run(['git', '-C', repo, 'diff', '--exit-code', RELEASE_COMMIT, '--', 'runtime', 'examples/hello.snru',
                    'examples/ui/gallery', 'registry-saanru/fuzzy', 'registry-saanru/ui_kit',
                    'benchmarks/validation/compiler', 'benchmarks/ui/gallery_trace'], check=True)
    with tempfile.TemporaryDirectory(prefix=f'saanru-{args.suite}-') as scratch:
        work = Path(scratch).resolve()
        compiler = work / 'saanru'
        with tarfile.open(args.archive) as archive:
            compiler.write_bytes(archive.extractfile('saanru').read())
        compiler.chmod(0o755)
        if output(compiler, 'version') != f'saanru {VERSION}':
            raise ValueError('release binary reports a different version')
        sandbox = work / 'state'
        sandbox.mkdir()
        env = {key: value for key, value in os.environ.items() if not key.startswith('SAANRU_')}
        env.update(CC=CC, CFFIXED_USER_HOME=str(sandbox), XDG_CONFIG_HOME=str(sandbox),
                   XDG_CACHE_HOME=str(sandbox), XDG_DATA_HOME=str(sandbox),
                   SAANRU_CACHE=str(work / 'isolated-cache'), SAANRU_OFFLINE='1')
        report = {'compiler': f'saanru {VERSION}', 'release_commit': RELEASE_COMMIT,
                  'archive_sha256': ARCHIVE_SHA256, 'compiler_sha256': digest(compiler),
                  'macos': output('sw_vers', '-productVersion'), 'machine': output('sysctl', '-n', 'machdep.cpu.brand_string'),
                  'logical_cpus': os.cpu_count(), 'cc': output(CC, '--version').splitlines()[0],
                  'smt': next((name for name in ('z3', 'cvc5') if shutil.which(name)), None),
                  'shared_host': True, 'recorded_utc': datetime.now(timezone.utc).date().isoformat(),
                  'suite': args.suite,
                  'replay': f'python3 -B website/data/build-ui-replay.py --archive saanru-macos-arm64.tar.gz --suite {args.suite} --rounds {rounds} --output report.json',
                  'load_before': os.getloadavg()}
        report.update(run(compiler, work, env, rounds, repo), load_after=os.getloadavg())
    args.output.write_text(json.dumps(report, indent=2) + '\n')
    print(f'Wrote {args.output}', flush=True)


if __name__ == '__main__':
    main()
