"""Manifest of the sibling Dispatch files that determine the API and served frontend."""
import argparse
import hashlib
import json
from pathlib import Path

p = argparse.ArgumentParser(description=__doc__)
p.add_argument('project', type=Path)
p.add_argument('--verify', type=Path)
args = p.parse_args()
root = args.project.resolve()
patterns = [
    'app/src/**/*.snru', 'app/saanru.toml', 'app/packages.lock', 'labels/**/*.snru',
    'labels/saanru.toml', 'app/.saanru/rust/**/*.snru', 'app/interop/python/*',
    'app/interop/npm/package*.json', 'app/interop/rust/Cargo.*',
    'app/interop/rust/saanru.rs', 'app/interop/rust/src/**/*.rs',
    'benchmarks/README.md', 'benchmarks/run.py', 'benchmarks/parity.py',
    'benchmarks/node_server.cjs', 'benchmarks/python_server.py',
    'web/package*.json', 'web/dist/**/*',
]
files = sorted({f for pattern in patterns for f in root.glob(pattern) if f.is_file()})
manifest = {str(f.relative_to(root)): hashlib.sha256(f.read_bytes()).hexdigest() for f in files}
if args.verify:
    expected = json.loads(args.verify.read_text())
    different = [n for n in sorted(set(manifest) | set(expected)) if manifest.get(n) != expected.get(n)]
    if different:
        raise SystemExit('Dispatch fixture hashes differ: ' + ', '.join(different))
    print('Verified', len(manifest), 'Dispatch file hashes')
else:
    print(json.dumps(manifest, indent=2))
