"""Exercise passing, failing and incomparable budget reports without timing anything."""
import copy
import json
from pathlib import Path
import subprocess
import sys
import tempfile
from statistics import median

here = Path(__file__).resolve().parent
steps = ('fresh', 'unchanged', 'unrelated_body', 'called_signature_error', 'fixed')

def report(saanru, blood):
    samples = {lang: {step: values.copy() for step in steps}
               for lang, values in [('saanru', saanru), ('blood', blood)]}
    return {'versions': {'saanru': 'test', 'blood': 'control'}, 'system': 'test',
            'environment': {'cpu': 'test', 'logical_cpus': 4, 'python': '3.12.14',
                            'driver_sha256': 'a'*64, 'blood_sha256': 'b'*64},
            'groups': 1, 'leaves_per_group': 1, 'rounds': 3, 'samples_ms': samples,
            'median_ms': {lang: {s: median(v) for s,v in times.items()} for lang,times in samples.items()}}

with tempfile.TemporaryDirectory() as tmp:
    base = Path(tmp)/'before.json'
    new = Path(tmp)/'after.json'
    original = report([10, 200, 30], [1, 20, 3])
    base.write_text(json.dumps(original))

    def compare(candidate, mode='paired', tolerance=0, status=0):
        new.write_text(json.dumps(candidate))
        res = subprocess.run([sys.executable, '-B', here/'budget.py', base, new, '--mode', mode,
                              '--tolerance-percent', str(tolerance)], text=True, capture_output=True)
        assert res.returncode == status, (res.returncode, status, res.stdout, res.stderr)
        if status != 2:
            result = json.loads(res.stdout)
            assert result['passed'] == (status == 0)
            return result

    compare(report([20, 400, 60], [2, 40, 6]))
    compare(report([20, 400, 60], [2, 40, 6]), 'raw', 100)
    compare(report([20, 400, 60], [2, 40, 6]), 'raw', 99.9, 1)
    # Identical marginal medians; one out-of-order control changes the paired median.
    paired = compare(report([10, 200, 30], [3, 1, 20]))
    assert paired['steps']['fresh']['candidate'] == 10 / 3
    compare(report([11, 220, 33], [1, 20, 3]), 'paired', 9.9, 1)
    compare(report([11, 220, 33], [1, 20, 3]), 'paired', 10)
    compare(report([11, 220, 33], [1, 20, 3]), 'raw', 10)
    compare(original, tolerance=-1, status=2)
    compare(original, tolerance=float('nan'), status=2)
    for key in ('system', 'groups', 'leaves_per_group', 'rounds', 'environment', 'versions', 'samples_ms', 'median_ms'):
        changed = copy.deepcopy(original)
        if key == 'versions':
            changed[key]['blood'] = 'different'
        elif key == 'environment':
            changed[key]['cpu'] = 'different'
        elif key == 'samples_ms':
            changed[key]['blood']['fresh'].pop()
        elif key == 'median_ms':
            changed[key]['saanru']['fixed'] += 1
        else:
            changed[key] = 2 if key != 'system' else 'different'
        compare(changed, status=2)
    for value in (0, -1, True, float('nan'), float('inf')):
        changed = copy.deepcopy(original)
        changed['samples_ms']['blood']['fresh'][0] = value
        compare(changed, status=2)
    changed = copy.deepcopy(original)
    del changed['environment']
    compare(changed, status=2)
    base.write_text(json.dumps(changed))
    compare(changed, status=2)
    compare(original, status=2)
    base.write_text(json.dumps(original))
    for field in original['environment']:
        changed = copy.deepcopy(original)
        del changed['environment'][field]
        compare(changed, status=2)
    changed = copy.deepcopy(original)
    del changed['samples_ms']['blood']['fixed']
    compare(changed, status=2)
    changed = copy.deepcopy(original)
    changed['versions']['saanru'] = 'new compiler'
    compare(changed)
print('compiler budget controls passed')
