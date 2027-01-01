"""End-to-end compute command checks on independent reference values."""
import argparse
import array
import json
import os
from pathlib import Path
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[2]
parser = argparse.ArgumentParser()
parser.add_argument('compiler', type=Path)
parser.add_argument('--metal', action='store_true')
parser.add_argument('--cuda', action='store_true')
args = parser.parse_args()
compiler = args.compiler.resolve()
source = ROOT / 'examples/compute/pixels.snru'


def check(cmd, data=b'', success=True, report=False):
    env = dict(os.environ)
    if report:
        env['SAANRU_COMPUTE_REPORT'] = '1'
    result = subprocess.run(cmd, input=data, capture_output=True, env=env, timeout=60)
    assert (result.returncode == 0 if success else result.returncode > 0), (cmd, result.stderr)
    return result


def build(*flags, file=source, name='green,invert_byte', success=True):
    return check([compiler, 'compute', file, '--map', name, *flags], success=success)


values = array.array('I', ((i * 2654435761) & 0xffffffff for i in range(131075)))
values[:4] = array.array('I', [0, 0xffffffff, 1, 0x80000000])
expected = array.array('I', (255 - ((x >> 8) & 255) for x in values))
assert values.itemsize == 4
with tempfile.TemporaryDirectory() as tmp:
    directory = Path(tmp)
    exe = directory / 'kernel'
    plan = json.loads(build('--explain').stdout)
    assert plan['effects'] == []
    assert plan['values'][plan['result']]['max'] == 255
    assert b'kernel void saanru_compute_map' in build('--emit-metal').stdout
    for v in values[:8]:
        assert int(build('--eval', str(v)).stdout) == 255 - ((v >> 8) & 255)
    cases = [('serial', []), ('cpu', ['--adaptive']), ('cpu', ['--fork-join']), ('auto', [])]
    if args.metal:
        cases += [('metal', []), ('mixed', ['--gpu-percent', '61']), ('auto', ['--metal-min', '4096'])]
    if args.cuda:
        cases.append(('cuda', []))
    for backend, extra in cases:
        for op in ['map', 'sum', 'scan']:
            build('--backend', backend, '--workers', '4', '--grain', '256', '--op', op,
                  '--max-elements', str(len(values)), *extra, '-o', exe)
            for n in [0, 1, 255, 256, 257, 16384, 16385, 65536, 65537, len(values)]:
                run = check([exe], values[:n].tobytes(), report=True)
                if op == 'map':
                    want = expected[:n]
                elif op == 'sum':
                    want = array.array('Q', [sum(expected[:n])])
                else:
                    from itertools import accumulate
                    want = array.array('Q', accumulate(expected[:n]))
                assert run.stdout == want.tobytes(), (backend, op, n)
                if n == len(values):
                    report = json.loads(run.stderr.splitlines()[-1])
                    actual = report['map']
                    assert report['cpu_reduction'] == (op != 'map' and actual != 'metal'), report
                    chosen = ('metal' if extra else 'cpu') if backend == 'auto' else backend
                    assert actual == chosen, (actual, chosen)
            if backend == 'serial' and op == 'map':
                # A regular file's size is a hint, even at a nonzero offset.
                regular = directory / 'words.bin'
                regular.write_bytes(values.tobytes())
                with regular.open('rb') as stream:
                    for offset in [0, 4, len(values)*4]:
                        stream.seek(offset)
                        assert subprocess.check_output([exe], stdin=stream) == expected.tobytes()[offset:]
            check([exe], b'123', success=False)
            check([exe], values.tobytes() + bytes(4), success=False)
        build('--backend', backend, '--workers', '4', '--op', 'zip', *extra,
              '-o', exe, name='blend,invert_byte')
        raw = values[:-1].tobytes()
        pairs = zip(values[::2], values[1::2])
        want = array.array('I', (255 - ((a & 255) + (b & 255)) // 2 for a, b in pairs))
        assert check([exe], raw).stdout == want.tobytes()
        check([exe], raw + bytes(4), success=False)
        print(f'{backend} {extra}: map, sum, inclusive scan and zip passed')
    assert int(build('--op','zip','--eval','255','--right','1',name='blend').stdout) == 128
    if args.metal:
        wide = directory / 'wide.snru'
        wide.write_text('fn identity(x: u32) -> u32 { return x; }\n')
        for op in ('sum', 'scan'):
            build('--backend', 'metal', '--op', op, '-o', exe, file=wide, name='identity')
            raw = array.array('I', [0xffffffff]) * 65537
            result = check([exe], raw.tobytes())
            counts = [len(raw)] if op == 'sum' else range(1, len(raw) + 1)
            assert result.stdout == array.array('Q', (i * 0xffffffff for i in counts)).tobytes()
    # Compare ordinary execution with lowered computations on the same source.
    comparison = directory / 'comparison.snru'
    comparison.write_text(source.read_text() + '\nfn main() {\n' +
                          ''.join(f'println(invert_byte(green({x})));\n' for x in values[:32]) + '}')
    text = ''.join(f'{x}\n' for x in expected[:32]).encode()
    assert check([compiler, 'run', comparison, '--interp']).stdout == text
    check([compiler, 'build', comparison, '-o', exe])
    assert check([exe]).stdout == text
    bad = directory / 'bad.snru'
    for body in ['x + 1', 'x / x', 'x << 32', 'x - 1', 'x * x', 'println(x); x']:
        bad.write_text('fn f(x: u32) -> u32 { ' + body + ' }')
        build('--explain', file=bad, name='f', success=False)
    bad.write_text('fn f(x: u32) -> u32 ensures { result == x } { x }')
    build('--explain', file=bad, name='f', success=False)
    build('--fork-join', '--adaptive', '--explain', success=False)
    build('--fork-join', '--backend', 'serial', '--explain', success=False)
    build('--workers', '0', '--explain', success=False)
    build('--backend', 'missing', '--explain', success=False)
    build('--max-elements', '0', '--explain', success=False)
    # A failed compilation must not damage a previous build.
    exe.write_bytes(b'keep')
    build('-o', exe, file=bad, name='f', success=False)
    assert exe.read_bytes() == b'keep'
    print('eligibility, limits and output preservation passed')
