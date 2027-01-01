import json
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp)
    example = root / 'examples/laws'
    law = project / 'LAWS.snru'
    law.write_bytes((example / law.name).read_bytes())
    file = project / 'numbers.snru'
    broken = (example / file.name).read_text().replace('return 0;', 'return x;')
    file.write_text(broken)
    cmd = [sys.executable, root / 'tools/repair.py', sys.argv[1], file, 'clamp',
           '--laws', law, '--require', 'floor_zero,keep_positive']
    for extra, success in [(['--budget', '1'], False), ([], True), (['--apply'], True)]:
        r = subprocess.run(cmd + extra, capture_output=True, text=True)
        assert r.returncode == (0 if success else 1), (r.stdout, r.stderr)
        result = json.loads(r.stdout)
        assert result['ok'] == success
        assert (file.read_text() != broken) == ('--apply' in extra)
    assert law.read_bytes() == (example / law.name).read_bytes()
    subprocess.run([sys.argv[1], 'laws', law, '--require', 'floor_zero,keep_positive'], check=True)
print('bounded repair passed')
