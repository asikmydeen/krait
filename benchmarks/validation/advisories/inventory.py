"""Make a CycloneDX bill of materials for the public lock entries in a prepared Dispatch checkout (Python 3.11+)."""
import argparse
from collections import Counter
import hashlib
import json
from pathlib import Path
import re
import subprocess
import tomllib
from urllib.parse import quote, urlparse

p = argparse.ArgumentParser()
p.add_argument('dispatch', type=Path)
p.add_argument('compiler', type=Path)
p.add_argument('out', type=Path)
args = p.parse_args()
deps = {}
manifest_hashes = {}
def add(ec, name, v, origin):
    if ec=='pypi':
        name = re.sub(r'[-_.]+','-', name).lower()
    key = ec,name,v
    deps.setdefault(key,set()).add(origin)
def read(file):
    b = (args.dispatch/file).read_bytes()
    manifest_hashes[file] = hashlib.sha256(b).hexdigest()
    return b.decode()
for f in ('app/interop/npm/package-lock.json','web/package-lock.json'):
    for path, obj in json.loads(read(f))['packages'].items():
        if path == '':
            continue
        url = urlparse(obj.get('resolved',''))
        if url.scheme != 'https' or url.netloc != 'registry.npmjs.org' or not obj.get('integrity'):
            raise ValueError('Non-registry npm record; stop to establish provenance locally')
        name = obj.get('name') or path.rsplit('node_modules/',1)[1]
        add('npm',name,obj['version'],f)
for obj in tomllib.loads(read('app/interop/rust/Cargo.lock'))['package']:
    if 'source' not in obj:
        continue
    if obj['source'] != 'registry+https://github.com/rust-lang/crates.io-index' or not obj.get('checksum'):
        raise ValueError('Cargo source is not an immutable crates.io registry record')
    add('cargo',obj['name'],obj['version'],'app/interop/rust/Cargo.lock')
# Identify the target venv's installed wheel metadata locally. Keep a positive list of
# third-party public package names so an unrelated or private distribution is never mistaken for one.
py = args.dispatch/'app/.saanru/python/bin/python'
installed = json.loads(subprocess.check_output([py,'-c','import importlib.metadata as m,json;print(json.dumps({d.metadata["Name"]:d.version for d in m.distributions()}))']))
public = {'annotated-types','packaging','pip','pydantic','pydantic-core','setuptools','typing-inspection','typing-extensions'}
installed = {re.sub(r'[-_.]+','-',n).lower():v for n,v in installed.items()}
# CPython 3.12+ bootstraps pip alone. Older venvs also shipped setuptools.
if set(installed) not in (public, public - {'setuptools'}):
    raise ValueError('Python venv packages differ from the locally verified public set')
for name,v in installed.items():
    add('pypi',name,v,'venv bootstrap tools' if name in {'pip','setuptools'} else 'installed Python environment')
def check_pins(file):
    for line in read(file).splitlines():
        if not line.strip():
            continue
        if file == 'app/interop/python/requirements.txt' and line == '-c constraints.txt':
            check_pins('app/interop/python/constraints.txt')
            continue
        name,v = line.split('==')
        if installed[name] != v:
            raise ValueError('Installed Python version differs from '+file+': '+name)
        add('pypi',name,v,file)
check_pins('app/interop/python/requirements.txt')
compiler_lock = (args.compiler/'Cargo.lock').read_bytes()
compiler_packages = tomllib.loads(compiler_lock.decode())['package']
assert len(compiler_packages) == 1 and compiler_packages[0]['name'] == 'saanru' and 'dependencies' not in compiler_packages[0]
deps_json = [{'ecosystem':ec, 'name':name,'version':v,'sources':sorted(srcs)} for (ec,name,v),srcs in sorted(deps.items())]
args.out.mkdir(parents=True,exist_ok=True)
components = []
for entry in deps_json:
    ec,name,v = entry['ecosystem'],entry['name'],entry['version']
    purl = 'pkg:' + ec + '/' + quote(name,safe='/') + '@' + quote(v,safe='.')
    components.append({'type':'library','name':name,'version':v,'purl':purl,'bom-ref':purl})
bom = {'bomFormat':'CycloneDX','specVersion':'1.5','version':1,'components':components}
(args.out/'public.cdx.json').write_text(json.dumps(bom, indent=2)+'\n')
(args.out/'inventory.json').write_text(json.dumps({'packages':deps_json,'manifest_sha256':manifest_hashes,
     'compiler_lock_sha256':hashlib.sha256(compiler_lock).hexdigest(),'compiler_external_locked_dependencies':0},indent=2)+'\n')
print(dict(Counter(p['ecosystem'] for p in deps_json)))
