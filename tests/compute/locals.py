"""Verify storage scalarization using native, interpreter and independent outputs."""
from array import array
import json
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
compiler = Path(sys.argv[1]).resolve()
src = (root / 'examples/compute/local.snru').read_text()
values = array('I', [0, 1, 255, 256, 2**32 - 1] + [(i * 4321987) & 0xffffffff for i in range(4097)])
want = array('I', (v ^ (2 * (v & 255)) for v in values))
with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / 'program.snru'
    path.write_text(src + '\nfn main() {\n' + ''.join(f'println(local({n}));\n' for n in values[:10]) + '}')
    assert list(map(int, subprocess.check_output([compiler, 'run', path, '--interp']).split())) == list(want[:10])
    cmd = [compiler, 'compute', path, '--map', 'local']
    record = subprocess.check_output(cmd + ['--explain'])
    assert json.loads(record)['effects'] == []
    subprocess.run([sys.executable, root / 'tools/check_compute.py', '--expect', '255=257'], input=record, check=True)
    for backend in ['cpu'] + [b for b in ['metal','cuda'] if '--'+b in sys.argv]:
        exe = Path(tmp) / 'out'
        subprocess.run(cmd + ['--backend', backend, '-o', exe], check=True)
        assert subprocess.check_output([exe], input=values.tobytes()) == want.tobytes()
    for a,b in [('items[1]', 'items[2]'), ('buf, 1, adjust', 'buf, 2, adjust'),
                ('return (v', 'println(v); return (v'), ('buffer_filled(2', 'buffer_filled(257')]:
        path.write_text(src.replace(a,b))
        run = subprocess.run(cmd + ['--explain'], capture_output=True)
        assert run.returncode == 1, (a,b,run.stderr)
print('local storage and capturing closure passed')
