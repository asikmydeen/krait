"""Give the same tasks to models in Saanru and in Rust, and count what comes out right.

    trial.py run   --work DIR --saanru target/release/saanru --models a b --seeds 3 --cap 40
    trial.py grade --work DIR --saanru target/release/saanru > results.jsonl
    trial.py report results.jsonl

`run` starts `claude -p` and costs money: at most --cap dollars at list price,
plus the runs under way when it is reached. Every run has a directory of its
own, and on macOS a sandbox that hides this repository, the other runs and the
settings and notes of whoever starts it.

Grade with the machine idle for the two tasks with time limits. Give the
report one graded JSONL file per round. It compares the same model, task and
seed within a round and includes the recorded cost of failed attempts. Median
turns uses the runs for which the model reported a turn count.
"""
import argparse
import concurrent.futures
import json
import os
import random
import re
import shutil
import statistics
import subprocess
import sys
import threading
import time
from collections import Counter, defaultdict
from pathlib import Path

import tasks

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
LANGS = ('saanru', 'rust')
LIMIT = {'haiku': 0.60, 'sonnet': 1.50, 'opus': 2.50}                # dollars for one run
LIB = 'digest.dylib' if sys.platform == 'darwin' else 'digest.so'


def build_command(task, lang):
    if lang == 'saanru':
        if task == 'digest':
            return f'saanru build digest.snru --lib -o {Path(LIB).stem}'
        if task == 'order':
            return 'saanru compute order.snru --map order --backend cpu -o main'
        if task == 'recurse':
            return 'saanru build main.snru --gpu total,decay -o main'
        extra = ' --cc-flags "$PWD/ring.o"' if task == 'rings' else ''
        cmd = 'saanru build main.snru -o main' + extra
    else:
        if task == 'digest':
            return f'rustc --edition 2021 -O --crate-type cdylib digest.rs -o {LIB}'
        cmd = 'rustc --edition 2021 -O main.rs -o main' + (' -C link-arg=ring.o' if task == 'rings' else '')
    return 'cc -O2 -c ring.c -o ring.o && ' + cmd if task == 'rings' else cmd


def prepare(folder, task, lang, saanru):
    folder.mkdir(parents=True)
    start = HERE / 'tasks' / task / lang
    files = sorted(p.name for p in start.iterdir()) if start.is_dir() else []
    for f in files:
        shutil.copy(start / f, folder / f)
    (folder / 'build.sh').write_text('#!/bin/sh\nset -e\n' + build_command(task, lang) + '\n')
    (folder / 'build.sh').chmod(0o755)
    if task in tasks.CHECKS:
        (folder / 'check.py').write_text(tasks.CHECKS[task])
    else:
        (folder / 'examples').mkdir()
        for i, (text, want) in enumerate(tasks.cases(task)[:2], 1):
            (folder / 'examples' / f'{i}.in').write_text(text)
            (folder / 'examples' / f'{i}.out').write_text(want)
    if lang == 'saanru':
        (folder / 'bin').mkdir()
        shutil.copy(saanru, folder / 'bin' / 'saanru')
        docs = folder / 'docs'
        shutil.copytree(ROOT / 'skills' / 'saanru', docs)
        for f in ('STDLIB.md', 'FFI.md', 'INTEROP.md'):
            shutil.copy(ROOT / 'docs' / f, docs / f)
        if task in tasks.FEATURES:
            for f in ('REFINEMENTS.md', 'GPU.md', 'COMPUTE.md'):
                shutil.copy(ROOT / 'docs' / f, docs / f)
    return files


def prompt(task, lang, files):
    main = f"{task if task in tasks.CHECKS else 'main'}.{'snru' if lang == 'saanru' else 'rs'}"
    what = tasks.TASKS[task][3]
    if lang == 'saanru':
        tool = ('Use Saanru, a new language that you have not seen before. `docs/SKILL.md` says how to work with it, '
                '`saanru guide` prints the language on one page, and `docs/` has the rest. Write everything in Saanru.')
    else:
        tool = 'Use Rust, edition 2021, with only its standard library.'
    own = f"The code is in {', '.join(files)}." if files else 'There is no code yet.'
    seen = 'check.py' if task in tasks.CHECKS else 'examples/, input and expected output'
    return (f'{what}\n\n{tool} {own} The main file is `{main}`. `sh build.sh` builds it, exactly as it will be built '
            f'for grading. Examples are in {seen}. Hidden tests check much more than the examples, including the '
            'corner cases described above. Work in this directory only, with temporary files in `tmp/`, nobody can answer questions, and stop when '
            'you are confident that the result is right.')


def profile(folder, work):
    home = Path.home()
    q = lambda p: '"' + str(p) + '"'
    return f'''(version 1)
(allow default)
(deny file-read* file-write* (subpath {q(ROOT)}) (subpath {q(work)}) (subpath {q(work.parent)}) (subpath {q(home / '.claude/projects')}))
(allow file-read* file-write* (subpath {q(folder)}))
(allow file-read-metadata)
(deny file-write* (subpath {q(home / '.cargo')}) (subpath {q(home / '.rustup')}))
'''


def one(args, work, model, task, lang, seed, spent, lock):
    name = f'{model}-{task}-{lang}-{seed}'
    folder, record = work / 'runs' / name, work / 'logs' / f'{name}.jsonl'
    if record.exists():
        return
    with lock:
        if spent[0] >= args.cap:
            return print('cap reached, skipping', name, flush=True)
    shutil.rmtree(folder, ignore_errors=True)
    files = prepare(folder, task, lang, args.saanru)
    limit = next((v for k, v in LIMIT.items() if k in model), 2.0)
    cmd = ['claude', '-p', prompt(task, lang, files), '--model', model, '--safe-mode', '--setting-sources', '',
           '--strict-mcp-config', '--tools', 'Bash,Read,Write,Edit', '--allowedTools', 'Bash,Read,Write,Edit',
           '--no-session-persistence', '--output-format', 'stream-json', '--verbose', '--max-budget-usd', str(limit)]
    if sys.platform == 'darwin':
        cmd = ['sandbox-exec', '-p', profile(folder, work)] + cmd
    (folder / 'tmp').mkdir()
    env = dict(os.environ, PATH=f"{folder / 'bin'}:{os.environ['PATH']}", TMPDIR=str(folder / 'tmp'))
    begin = time.time()
    try:
        p = subprocess.run(cmd, cwd=folder, env=env, stdin=subprocess.DEVNULL, capture_output=True, text=True,
                           timeout=args.minutes * 60)
        log, err = p.stdout, p.stderr
    except subprocess.TimeoutExpired as e:
        log, err = (e.stdout or b'').decode(), 'timeout'
    last = [r for r in map(json.loads, filter(lambda l: l.startswith('{') and l.endswith('}'), log.splitlines())) if r.get('type') == 'result']
    cost = last[-1].get('total_cost_usd', 0) if last else limit
    with lock:
        spent[0] += cost
    if not last and err != 'timeout':
        return print('no result', name, log[-300:], err[-300:], flush=True)      # not recorded: run it again
    if last and last[-1].get('is_error') and 'budget' not in last[-1].get('subtype', ''):
        return print('error', name, str(last[-1])[:300], flush=True)
    record.write_text(log + json.dumps(dict(type='trial', seconds=round(time.time() - begin, 1), cost=cost,
                                            stopped=err == 'timeout' or 'budget' in (last[-1]['subtype'] if last else ''))) + '\n')
    print(f'{spent[0]:7.2f}  {name}  ${cost:.3f}  {time.time() - begin:.0f}s', flush=True)


def run(args):
    work = args.work.resolve()
    (work / 'logs').mkdir(parents=True, exist_ok=True)
    spent, lock = [sum(json.loads(f.read_text().splitlines()[-1])['cost'] for f in (work / 'logs').iterdir())], threading.Lock()
    jobs = [(m, t, l, s) for s in range(1, args.seeds + 1) for t in (args.tasks or tasks.TASKS) for m in args.models for l in args.langs
            if l == 'saanru' or t not in tasks.FEATURES]
    random.Random(1).shuffle(jobs)
    jobs.sort(key=lambda j: j[3])                                    # whole rounds, in case the cap is reached
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for f in [pool.submit(one, args, work, *j, spent, lock) for j in jobs]:
            f.result()


def grade_one(folder, task, lang, saanru):
    """'pass', or how it failed."""
    clean = folder.parent.parent / 'grade'
    shutil.rmtree(clean, ignore_errors=True)
    clean.mkdir()
    for f in folder.iterdir():
        if f.suffix in ('.snru', '.rs', '.toml') or f.is_dir() and f.name not in ('bin', 'docs', 'examples', 'target', 'tmp'):
            (shutil.copytree if f.is_dir() else shutil.copy)(f, clean / f.name)
    if task == 'rings':
        for f in ('ring.c', 'ring.h'):
            shutil.copy(HERE / 'tasks/rings' / lang / f, clean / f)
    env = dict(os.environ, PATH=f"{Path(saanru).resolve().parent}:{os.environ['PATH']}")
    b = subprocess.run(['sh', '-c', build_command(task, lang)], cwd=clean, env=env, capture_output=True, text=True)
    if b.returncode:
        return 'does not build', b.stderr[-300:]
    if task == 'digest':
        p = subprocess.run([sys.executable, '-c', tasks.GRADE_DIGEST, './' + LIB], cwd=clean, capture_output=True, text=True, timeout=60)
        return ('pass', '') if p.stdout == 'fine\n' else ('wrong output' if 'Assertion' in p.stderr else 'crash', p.stderr[-300:])
    if task in tasks.FEATURES:
        why = tasks.FEATURES[task](clean, env)
        if why:
            return 'feature not used right', why
    if task in tasks.CHECKS:
        return 'pass', ''
    for i, (text, want) in enumerate(tasks.cases(task), 1):
        try:
            p = subprocess.run(['./main'], cwd=clean, input=text.encode(), capture_output=True, timeout=5)
        except subprocess.TimeoutExpired:
            return 'too slow', f'case {i}'
        tidy = lambda s: '\n'.join(l.rstrip() for l in s.rstrip().split('\n'))
        if p.returncode:
            return 'crash', f'case {i}: ' + p.stderr.decode(errors='replace')[-200:]
        if tidy(p.stdout.decode(errors='replace')) != tidy(want):
            return 'wrong output', f'case {i}'
    return 'pass', ''


def grade(args):
    work = args.work.resolve()
    for log in sorted((work / 'logs').iterdir()):
        model, task, lang, seed = re.fullmatch(r'(.+)-(\w+)-(saanru|rust)-(\d+)', log.stem).groups()
        rows = [json.loads(l) for l in log.read_text().splitlines()]
        end, result = rows[-1], next((r for r in rows if r['type'] == 'result'), {})
        codes, calls = Counter(), 0
        for r in rows:
            for part in (r.get('message', {}).get('content') or []) if r['type'] in ('user', 'assistant') else []:
                if isinstance(part, dict) and part.get('type') == 'tool_use':
                    calls += 1
                if isinstance(part, dict) and part.get('type') == 'tool_result' and lang == 'saanru':
                    text = json.dumps(part.get('content'))
                    if 'saanru error E_' not in text:                 # the page about errors
                        codes.update(re.findall(r'error\[(E_\w+)\]|\\"code\\": ?\\"(E_\w+)', text) and
                                     [a or b for a, b in re.findall(r'error\[(E_\w+)\]|\\"code\\": ?\\"(E_\w+)', text)])
        outcome, why = grade_one(work / 'runs' / log.stem, task, lang, args.saanru)
        usage = result.get('usage', {})
        print(json.dumps(dict(model=model, task=task, kind=tasks.TASKS[task][0], lang=lang, seed=int(seed), outcome=outcome,
                              why=why.replace(str(work), ''), cost=round(end['cost'], 4), seconds=end['seconds'],
                              turns=result.get('num_turns'), calls=calls, output_tokens=usage.get('output_tokens'),
                              stopped=end['stopped'], codes=dict(codes))), flush=True)


def report(args):
    rows, paired = [], []
    seen_files = set()
    for f in args.results:
        if f.resolve() in seen_files:
            raise SystemExit(f'repeated results file: {f}')
        seen_files.add(f.resolve())
        runs = defaultdict(dict)
        for n, line in enumerate(f.read_text().splitlines(), 1):
            r = json.loads(line)
            key = r['model'], r['task'], r['seed']
            if r['lang'] in runs[key]:
                raise SystemExit(f'{f}:{n}: duplicate {r["lang"]} run for {key}')
            runs[key][r['lang']] = r
            rows.append(r)
        for group in runs.values():
            if all(lang in group for lang in LANGS):
                paired.extend(group[lang] for lang in LANGS)
    models = sorted({r['model'] for r in rows})

    def table(records):
        print('| Model | Language | Passed | $ per run | $ per passed run | Median seconds | Median turns |\n|---|---|---:|---:|---:|---:|---:|')
        for m in models:
            for lang in LANGS:
                rs = [r for r in records if (r['model'], r['lang']) == (m, lang)]
                if not rs:
                    continue
                ok = sum(r['outcome'] == 'pass' for r in rs)
                cost = sum(r['cost'] for r in rs)
                per_pass = f'{cost / ok:.3f}' if ok else '—'
                turns = [r['turns'] for r in rs if r['turns'] is not None]
                median_turns = f'{statistics.median(turns):g}' if turns else '—'
                print(f"| {m} | {lang} | {ok}/{len(rs)} | {cost / len(rs):.3f} | {per_pass} | "
                      f"{statistics.median(r['seconds'] for r in rs):.0f} | {median_turns} |")

    print(f'Matched Saanru and Rust runs: {len(paired) // 2} pairs. Unmatched runs: {len(rows) - len(paired)}.\n')
    if paired:
        table(paired)
        print('\nDifference in matched pass rates, Saanru minus Rust, resampling tasks:')
    for m in models:
        by = defaultdict(lambda: {l: [] for l in LANGS})
        for r in paired:
            if r['model'] == m:
                by[r['task']][r['lang']].append(r['outcome'] == 'pass')
        gap = [statistics.mean(v['saanru']) - statistics.mean(v['rust']) for v in by.values()]
        if not gap:
            continue
        rng = random.Random(1)
        draws = sorted(statistics.mean(rng.choices(gap, k=len(gap))) for _ in range(4000))
        print(f'- {m}: {100 * statistics.mean(gap):+.0f} points (95% interval {100 * draws[100]:+.0f} to {100 * draws[3899]:+.0f}, {len(gap)} tasks)')
    if len(paired) < len(rows):
        print('\nAll recorded runs, including unmatched runs:\n')
        table(rows)
    print('\n| Task | Kind | ' + ' | '.join(f'{m} {l}' for m in models for l in LANGS) + ' |\n|---|---|' + '---:|' * (len(models) * 2))
    for t, (kind, *_) in tasks.TASKS.items():
        cells = []
        for m in models:
            for l in LANGS:
                rs = [r for r in rows if (r['model'], r['task'], r['lang']) == (m, t, l)]
                cells.append(f"{sum(r['outcome'] == 'pass' for r in rs)}/{len(rs)}")
        print(f"| {t} | {kind} | {' | '.join(cells)} |")
    print('\nFailures:', dict(Counter((r['lang'], r['outcome']) for r in rows if r['outcome'] != 'pass')))
    print('Saanru diagnostics met:', Counter(c for r in rows for c, n in r['codes'].items() for _ in range(n)).most_common(12))


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    s = p.add_subparsers(dest='do', required=True)
    a = s.add_parser('run')
    a.add_argument('--work', type=Path, required=True)
    a.add_argument('--saanru', type=Path, required=True)
    a.add_argument('--models', nargs='+', required=True)
    a.add_argument('--tasks', nargs='*')
    a.add_argument('--langs', nargs='+', choices=LANGS, default=LANGS)
    a.add_argument('--seeds', type=int, default=3)
    a.add_argument('--cap', type=float, required=True, help='dollars')
    a.add_argument('--jobs', type=int, default=6)
    a.add_argument('--minutes', type=int, default=20)
    a = s.add_parser('grade')
    a.add_argument('--work', type=Path, required=True)
    a.add_argument('--saanru', type=Path, required=True)
    a = s.add_parser('report')
    a.add_argument('results', type=Path, nargs='+')
    args = p.parse_args()
    dict(run=run, grade=grade, report=report)[args.do](args)
