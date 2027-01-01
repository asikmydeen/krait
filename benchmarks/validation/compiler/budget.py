"""Compare complete blood_check.py reports against an explicit regression budget."""
import argparse
import json
import math
from pathlib import Path
from statistics import median
import sys
from fractions import Fraction

STEPS = ('fresh', 'unchanged', 'unrelated_body', 'called_signature_error', 'fixed')
LANGUAGES = ('saanru', 'blood')


def keys(obj, expected, label):
    if not isinstance(obj, dict) or set(obj) != set(expected):
        raise ValueError(f'{label} needs exactly {", ".join(expected)}')


def number(value):
    return type(value) in (int, float) and math.isfinite(value) and value > 0


def read(path):
    report = json.loads(path.read_bytes())
    if not isinstance(report, dict):
        raise ValueError(f'{path}: expected an object')
    for field in ('groups', 'leaves_per_group', 'rounds'):
        if type(report.get(field)) is not int or report[field] < 1:
            raise ValueError(f'{path}: invalid {field}')
    if not isinstance(report.get('system'), str) or not report['system'].strip():
        raise ValueError(f'{path}: missing platform')
    keys(report.get('versions'), LANGUAGES, f'{path}: versions')
    if any(not isinstance(v, str) or not v.strip() for v in report['versions'].values()):
        raise ValueError(f'{path}: missing compiler version')
    keys(report.get('samples_ms'), LANGUAGES, f'{path}: samples_ms')
    keys(report.get('median_ms'), LANGUAGES, f'{path}: median_ms')
    for lang in LANGUAGES:
        samples = report['samples_ms'][lang]
        reported = report['median_ms'][lang]
        keys(samples, STEPS, f'{path}: {lang} samples')
        keys(reported, STEPS, f'{path}: {lang} medians')
        for step in STEPS:
            values = samples[step]
            if not isinstance(values, list) or len(values) != report['rounds'] or not all(map(number, values)):
                raise ValueError(f'{path}: expected {report["rounds"]} positive finite samples for {lang}/{step}')
            if not number(reported[step]) or median(values) != reported[step]:
                raise ValueError(f'{path}: {lang}/{step} median differs from samples')
    env = report.get('environment')
    keys(env, ('driver_sha256', 'blood_sha256', 'cpu', 'logical_cpus', 'python'), f'{path}: environment')
    for field in ('driver_sha256', 'blood_sha256'):
        value = env[field]
        if not isinstance(value, str) or len(value) != 64 or any(c not in '0123456789abcdef' for c in value):
            raise ValueError(f'{path}: invalid {field}')
    for field in ('cpu', 'python'):
        value = env[field]
        if not isinstance(value, str) or not value.strip():
            raise ValueError(f'{path}: missing {field}')
    count = env['logical_cpus']
    if type(count) is not int or count < 1:
        raise ValueError(f'{path}: invalid logical CPU count')
    return report


def measured(report, step, mode):
    saanru = [Fraction(str(ms)) for ms in report['samples_ms']['saanru'][step]]
    if mode == 'raw':
        return median(saanru)
    blood = [Fraction(str(ms)) for ms in report['samples_ms']['blood'][step]]
    return median(k / b for k, b in zip(saanru, blood))


def percentage(text):
    try:
        return Fraction(text)
    except (ValueError, ZeroDivisionError) as e:
        raise argparse.ArgumentTypeError('expected a finite percentage') from e


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('baseline', type=Path)
    parser.add_argument('candidate', type=Path)
    parser.add_argument('--mode', choices=('raw', 'paired'), required=True)
    parser.add_argument('--tolerance-percent', type=percentage, required=True)
    args = parser.parse_args()
    if args.tolerance_percent < 0:
        parser.error('tolerance must be a finite nonnegative percentage')
    try:
        baseline, candidate = read(args.baseline), read(args.candidate)
        for field in ('system', 'groups', 'leaves_per_group', 'rounds', 'environment'):
            if baseline[field] != candidate[field]:
                raise ValueError(f'{field} differs between reports')
        if baseline['versions']['blood'] != candidate['versions']['blood']:
            raise ValueError('Blood control versions differ')
        results = {}
        for step in STEPS:
            old = measured(baseline, step, args.mode)
            new = measured(candidate, step, args.mode)
            change = (new - old) / old * 100
            results[step] = {'baseline': float(old), 'candidate': float(new), 'change_percent': float(change),
                             'within_budget': change <= args.tolerance_percent}
        tolerance = float(args.tolerance_percent)
    except (ValueError, OSError, OverflowError) as e:
        parser.error(str(e))
    passed = all(step['within_budget'] for step in results.values())
    print(json.dumps({'passed': passed, 'mode': args.mode, 'tolerance_percent': tolerance,
                      'environment': baseline['environment'], 'system': baseline['system'],
                      'baseline_versions': baseline['versions'], 'candidate_versions': candidate['versions'],
                      'rounds': baseline['rounds'], 'groups': baseline['groups'],
                      'leaves_per_group': baseline['leaves_per_group'], 'steps': results}, indent=2))
    return 0 if passed else 1


if __name__ == '__main__':
    sys.exit(main())
