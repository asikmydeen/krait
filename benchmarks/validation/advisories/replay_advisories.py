"""Repeat the recorded inventory scan on macOS arm64, using only the public OSV files."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
from urllib.request import urlopen
import shutil

p = argparse.ArgumentParser()
p.add_argument('--cache', type=Path, help='optional persistent directory for the pinned scanner and advisory databases')
p.add_argument('--evidence', type=Path, help='recorded inventory and findings directory (defaults to the original scan)')
args = p.parse_args()
source = Path(__file__).resolve().parent
evidence = args.evidence.resolve() if args.evidence else source
expected = json.loads((evidence/'findings.json').read_text())
work = Path(tempfile.mkdtemp(prefix='dispatch-osv-replay-'))
cache = args.cache.resolve() if args.cache else work
print('Evidence directory:',work,flush=True)
def fetch(url, dst, expected):
    dst.parent.mkdir(parents=True,exist_ok=True)
    if not dst.exists():
        with urlopen(url, timeout=120) as r, dst.with_suffix('.part').open('wb') as w:
            shutil.copyfileobj(r,w)
        dst.with_suffix('.part').replace(dst)
    with dst.open('rb') as f:
        if hashlib.file_digest(f,'sha256').hexdigest()!=expected:
            raise RuntimeError('Pinned digest mismatch: '+str(dst))
scanner=cache/'osv-scanner'
fetch('https://github.com/google/osv-scanner/releases/download/v2.8.1/osv-scanner_darwin_arm64',scanner,
      '93c32a5854767fe0d99a5065ee082d9d9f62a20499b3dae2d0d7d21e62d84fe5')
scanner.chmod(0o755)
for ec, snap in json.loads((source/'snapshot.json').read_text()).items():
    fetch('https://storage.googleapis.com/osv-vulnerabilities/'+ec+'/all.zip?generation='+snap['generation'],
          cache/'db/osv-scalibr'/ec/'all.zip',snap['sha256'])
for file in ('public.cdx.json','inventory.json'):
    shutil.copyfile(evidence/file, work/file)
args=[scanner,'scan','source','--offline','--all-packages','--format','json','--output-file','raw.json','public.cdx.json']
result=subprocess.run(args,cwd=work,env=dict(os.environ, OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY=str(cache/'db')))
if result.returncode not in {0,1} or not (work/'raw.json').exists():
    raise SystemExit('Scanner failed: '+str(result.returncode))
summary=subprocess.check_output([sys.executable,'-B',source/'summarize.py',work,expected['scanned_at_utc']],text=True)
(work/'findings.json').write_text(summary)
if json.loads(summary)!=expected:
    raise SystemExit('Results differ from recorded snapshot')
print('Verified exact packages and advisory counts against the recorded snapshot.')
