"""Summarize independent runs of compare.py without pooling all trials."""
import argparse
import json
import math
from pathlib import Path
import random
import statistics


def load(path):
    obj = json.loads(path.read_text())
    rows = {}
    for row in obj['rows']:
        samples = row['samples_ns']
        if not {'serial', 'cpu', 'metal'}.issubset(samples):
            raise ValueError('measure serial cpu metal together')
        counts = set(map(len, samples.values()))
        if len(counts) != 1 or min(counts) < 1:
            raise ValueError('unpaired samples')
        if any(type(v) != int or v <= 0 for s in samples.values() for v in s):
            raise ValueError('times must be positive integer nanoseconds')
        key = (row['kernel'], row['n'])
        if key in rows:
            raise ValueError('duplicate workload')
        rows[key] = samples
    return (obj['machine'], obj['os'], obj['workers']), rows


def ratio(row, indices):
    med = {k: statistics.median([v[i] for i in indices]) for k, v in row.items()}
    return min(med['serial'], med['cpu']) / med['metal']


def summary(group):
    rng = random.Random(42)
    counts = [len(row['metal']) for row in group]
    rates = [ratio(row, range(n)) for row, n in zip(group, counts)]
    # Resample sessions, then matched trials inside each selected session.
    dist = []
    for _ in range(2000):
        rates_in_sample = []
        for _ in group:
            session = rng.randrange(len(group))
            n = counts[session]
            rates_in_sample.append(ratio(group[session], rng.choices(range(n), k=n)))
        dist.append(statistics.median(rates_in_sample))
    dist.sort()
    low, high = dist[49], dist[1949]
    complete = len(group) >= 3 and min(counts) >= 30
    eligible = 'insufficient sessions or rounds'
    if complete:
        eligible = 'yes' if low > 1.10 else 'no'
    p95 = statistics.median(sorted(r['metal'])[math.ceil(.95*n)-1]
                            for r, n in zip(group, counts))
    return f'{statistics.median(rates):.2f}x | {low:.2f}–{high:.2f} | {p95/1e6:.4f} | {eligible}'


if __name__ == '__main__':
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument('runs', type=Path, nargs='+')
    args = p.parse_args()
    if len(set(path.resolve() for path in args.runs)) != len(args.runs):
        p.error('use different runs')
    data = [load(path) for path in args.runs]
    settings, first = data[0]
    if any(key != settings or rows.keys() != first.keys() for key, rows in data):
        p.error('run settings or workloads differ')
    print(f'{len(data)} recording(s), {settings[0]} {settings[1]}, {settings[2]} CPU workers')
    print('| Kernel | Elements | Metal speedup over faster CPU | 95% bootstrap interval | Metal p95 ms | Timing gate |')
    print('|---|---:|---:|---:|---:|---|')
    for key in sorted(first):
        print(f'| {key[0]} | {key[1]} | {summary([rows[key] for _, rows in data])} |')
