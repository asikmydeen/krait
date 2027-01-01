"""Differential checks for split recursion, inlining, and predicated returns."""
from array import array
from functools import lru_cache
import json
import os
from pathlib import Path
import random
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
sys.path.insert(0, str(root / 'tools'))
from check_compute import check, evaluate, InvalidCertificate

compiler = Path(sys.argv[1]).resolve()
source = (root / 'examples/compute/tree.snru').read_text()
rng = random.Random(19)
samples = [0, 1, 7, 8, 15, 16, 1234, 65535, 65536, 65537, 2**31, 2**32-1]
samples += [rng.getrandbits(32) for _ in range(256)]


@lru_cache(None)
def tree(n):
    return n & 5 if n <= 7 else tree(n // 2) + tree(n // 3)


def classify(n):
    v = tree(n)
    return v if v < 128 else 255 - (v & 255)


def run(*cmd, data=b'', workers=4, fail=False):
    p = subprocess.run(cmd, input=data, capture_output=True, timeout=60,
                       env=dict(os.environ, SAANRU_THREADS=str(workers)))
    assert p.returncode == (1 if fail else 0), (cmd, p.stderr)
    return p.stdout


with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / 'tree.snru'
    exe = Path(tmp) / 'tree'
    c = path.with_suffix('.c')
    compute = [compiler, 'compute', path, '--map', 'classify']
    path.write_text(source)
    record = json.loads(run(*compute, '--explain'))
    check(record)
    assert [evaluate(record, n) for n in samples] == list(map(classify, samples))
    for field, value in [('args', [0, 7, 5, 1, 3]), ('join', '*'), ('max', 1)]:
        bad = json.loads(json.dumps(record))
        bad['values'][1][field] = value
        try:
            check(bad)
        except InvalidCertificate:
            continue
        raise AssertionError(field)
    data = array('I', samples).tobytes()
    expected = array('I', map(classify, samples)).tobytes()
    for backend in ['serial', 'cpu'] + [b for b in ('metal','cuda') if '--'+b in sys.argv]:
        run(*compute, '--backend', backend, '--grain', '8', '-o', exe)
        assert run(exe, data=data) == expected, backend
    # A standalone split uses a 32-lane Metal group per tree. Exercise the
    # last partial group of inputs, nested reduction passes and mixed dispatch.
    raw = [tree(n) for n in samples]
    standalone = [compiler, 'compute', path, '--map', 'tree']
    assert b'threadgroup_position_in_grid' in run(*standalone, '--emit-metal')
    if '--metal' in sys.argv:
        from itertools import accumulate
        for backend in ('metal', 'mixed', 'auto'):
            extra = ['--metal-min', '1'] if backend == 'auto' else []
            for op, output in [('map', array('I', raw)), ('sum', array('Q', [sum(raw)])),
                               ('scan', array('Q', accumulate(raw)))]:
                run(*standalone, '--backend', backend, '--op', op, *extra, '-o', exe)
                assert run(exe, data=data) == output.tobytes(), (backend, op)
    # Exercise all join rules, maximum depth, divisor powers exceeding
    # u32, asymmetric trees and a branch that never needs recursion.
    for join, a, b, limit in [('^', 2, 2, 0), ('|', 3, 5, 17),
                               ('&', 7, 2, 255), ('+', 2, 2, 1),
                               ('+', 11, 13, 2**32-1)]:
        path.write_text(f"""fn tree(n: u32) -> u32 {{
            if n <= {limit} {{ return n; }}
            return tree(n / {a}) {join} tree(n / {b});
        }}""")
        cert = json.loads(run(*standalone, '--explain'))
        check(cert)
        want = array('I', (evaluate(cert, n) for n in samples)).tobytes()
        assert run(*standalone, '--eval', str(samples[11])).strip() == str(evaluate(cert, samples[11])).encode()
        for backend in ['cpu'] + (['metal'] if '--metal' in sys.argv else []):
            run(*standalone, '--backend', backend, '-o', exe)
            assert run(exe, data=data) == want, (join, a, b, limit, backend)
        if '--metal' in sys.argv:
            # Fused maps use the compact per-thread table on Metal.
            with path.open('a') as f:
                f.write('\nfn pass_bits(n: u32) -> u32 { return n ^ 0; }\n')
            run(compiler, 'compute', path, '--map', 'tree,pass_bits', '--backend', 'metal', '-o', exe)
            assert run(exe, data=data) == want, (join, a, b, limit, 'fused')
    # The interpreter runs the original tree. Keep its inputs small.
    def program(values):
        return source + '\nfn main() {\n' + ''.join(f'println(tree({x}));\n' for x in values) + '}\n'
    path.write_text(program(samples[:7]))
    assert list(map(int,run(compiler,'run',path,'--interp').split())) == list(map(tree,samples[:7]))
    path.write_text(program(samples[:12]))
    run(compiler, 'build', path, '--parallel', '--emit-c', c, '-o', exe)
    assert 'saanru_compute_task_saanru_f_tree' in c.read_text()
    for workers in [1, 2, 8]:
        assert list(map(int,run(exe,workers=workers).split())) == list(map(tree,samples[:12]))
    for old, new in [('n / 2', 'n / 1'), ('n / 3', 'n'), ('result <= n', 'result < n'),
                     ('+ tree', '* tree'), ('return x & 255;', 'println(x); return x & 255;'),
                     ('return x & 255;', 'return x + 1;')]:
        path.write_text(source.replace(old, new))
        run(*compute,'--explain',fail=True)
    print('recursive lowering, helper purity and replay passed')
