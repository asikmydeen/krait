"""Exercise an installed temporary Dispatch example with the official Grafana k6 binary."""
import argparse
from contextlib import ExitStack, contextmanager
import hashlib
import json
import os
import platform
from pathlib import Path
import shutil
import socket
import sqlite3
import statistics
import subprocess
import sys
import tempfile

p = argparse.ArgumentParser()
p.add_argument('--project', type=Path, required=True, help='Temporary copy of the prepared Dispatch example')
p.add_argument('--exe', type=Path, required=True, help='Saanru Dispatch executable built in that copy')
p.add_argument('--k6', type=Path, required=True)
p.add_argument('--output', type=Path, required=True)
p.add_argument('--phase', choices=['check', 'measure'], required=True)
args = p.parse_args()
project = args.project.resolve()
bench = project / 'benchmarks'
sys.path.insert(0, str(bench))
from run import server, db_settings, fill_fixture
from parity import check_parity

base = Path(__file__).resolve().parent
env = dict(os.environ, K6_NO_USAGE_REPORT='true', NO_PROXY='127.0.0.1', no_proxy='127.0.0.1', PYTHONDONTWRITEBYTECODE='1')
output = args.output.resolve()
output.parent.mkdir(parents=True, exist_ok=True)
k6 = args.k6.resolve()
exe = args.exe.resolve()
settings = db_settings()

def listener(port):
    cmd = ['lsof', '-nP', '-iTCP:' + str(port), '-sTCP:LISTEN', '-Fpn']
    proc = subprocess.run(cmd, capture_output=True, text=True)
    if proc.returncode not in (0, 1) or (proc.returncode and proc.stderr.strip()):
        raise RuntimeError('lsof failed: ' + proc.stderr)
    return proc.stdout.splitlines()

summary = {
    'machine': {'system': platform.platform(), 'arch': platform.machine(), 'logical_cpus': os.cpu_count(),
                'load_start': os.getloadavg(), 'cpu': subprocess.check_output(
                    ['sysctl','-n','machdep.cpu.brand_string'], text=True).strip() if platform.system()=='Darwin' else platform.processor()},
    'phase': args.phase, 'route': 'GET /api/orders/SEED-000000 through SEED-000999',
    'sqlite': settings, 'engine_versions': {
        'k6': subprocess.check_output([k6, 'version'], text=True).strip(),
        'node': subprocess.check_output(['node', '-v'], text=True).strip(),
        'node_sqlite': subprocess.check_output(['node', '-p', 'process.versions.sqlite'], text=True).strip(),
        'python': subprocess.check_output([project/'app/.saanru/python/bin/python', '-V'], text=True).strip(),
    }, 'clients': 8, 'duration_seconds': 3, 'processes': [], 'trials': [],
    'driver_sha256': hashlib.sha256((base/'web_probe.js').read_bytes()).hexdigest(),
    'app_file_sha256': {f: hashlib.sha256((project/f).read_bytes()).hexdigest() for f in (
        'app/src/server.snru', 'benchmarks/parity.py', 'benchmarks/run.py',
        'benchmarks/node_server.cjs', 'benchmarks/python_server.py', 'web/dist/index.html')},
}

@contextmanager
def owned(name, db):
    mark = {}
    try:
        with server(name, exe, db, settings) as (pid, port, startup):
            mark.update(name=name, pid=pid, port=port)
            records = listener(port)
            owners = [int(line[1:]) for line in records if line.startswith('p')]
            endpoints = [line[1:] for line in records if line.startswith('n')]
            if not owners or not all(os.getpgid(process) == pid for process in owners):
                raise RuntimeError(f'unexpected listener owner on {port}: {records}')
            if endpoints != [f'127.0.0.1:{port}']:
                raise RuntimeError(f'unexpected listener address on {port}: {records}')
            yield port
    finally:
        if mark:
            proc_group_exists = True
            try:
                os.killpg(mark['pid'], 0)
            except ProcessLookupError:
                proc_group_exists = False
            mark['listener_gone'] = not listener(mark['port'])
            mark['group_gone'] = not proc_group_exists
            summary['processes'].append(mark)
            if not (mark['listener_gone'] and mark['group_gone']):
                raise RuntimeError(f'owned process still running: {mark}')

def invoke(name, stage, port, trial, clients):
    raw = output.parent / f'{args.phase}-{trial}-{name}-{stage}.json'
    cmd = [str(k6), 'run', '-q', '--no-usage-report', '-e', 'PORT='+str(port), '-e', 'RESULT='+str(raw),
           '-e', 'STAGE='+stage, '-e', 'CLIENTS='+str(clients), str(base/'web_probe.js')]
    result = subprocess.run(cmd, env=env, timeout=35, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    if result.returncode:
        raise RuntimeError(f'k6 failed ({result.returncode}): {result.stdout}, raw: {raw}')
    metrics = json.loads(raw.read_text())['metrics']
    values = lambda key: metrics[key]['values']
    count = values('http_reqs')['count']
    if count != values('iterations')['count'] or count != values('fixture_responses')['count']:
        raise AssertionError('unvalidated or incomplete request')
    if values('opened_connections')['count'] != clients or values('checks')['passes'] != count * 2:
        raise AssertionError('wrong connection count or validation failure')
    if stage == 'smoke' and count != clients*3:
        raise AssertionError('incomplete warmup')
    latency = values('http_req_duration')
    sample = dict(engine=name, stage=stage, round=trial+1, completed=count, connections=clients,
                  req_per_s=values('http_reqs')['rate'], p95_ms=latency['p(95)'], p99_ms=latency['p(99)'],
                  raw=raw.name)
    summary['trials'].append(sample)
    print(sample, flush=True)

def validate_seed(db):
    with sqlite3.connect(db) as conn:
        assert conn.execute('select count(*) from orders where status="fulfilled"').fetchone() == (1000,)
        assert conn.execute('select count(*) from order_events').fetchone() == (3000,)
with tempfile.TemporaryDirectory(prefix='dispatch-k6-') as tmp:
    work = Path(tmp)
    if args.phase == 'check':
        with ExitStack() as stack:
            ports = {name: stack.enter_context(owned(name, work / (name + '.db'))) for name in ('saanru','node','python')}
            summary['parity_cases'] = check_parity(ports['saanru'], ports['python'], ports['node'])
    template = work/'fixture.db'
    with owned('saanru', template):
        pass
    fill_fixture(template)
    validate_seed(template)
    orders = [('saanru','node','python'), ('node','python','saanru'), ('python','saanru','node')]
    rounds = orders[:1] if args.phase == 'check' else orders
    for ix, names in enumerate(rounds):
        for name in names:
            db = work/f'{ix}-{name}.db'
            shutil.copyfile(template, db)
            with owned(name, db) as port:
                invoke(name, 'smoke', port, ix, 8)
                if args.phase == 'measure':
                    invoke(name, 'timed', port, ix, 8)
            validate_seed(db)
if args.phase == 'measure':
    summary['median'] = {}
    for name in ('saanru','node','python'):
        rows = [r for r in summary['trials'] if r['stage']=='timed' and r['engine']==name]
        summary['median'][name] = {key: statistics.median([r[key] for r in rows]) for key in ('req_per_s','p95_ms','p99_ms')}
summary['machine']['load_end'] = os.getloadavg()
output.write_text(json.dumps(summary, indent=2) + '\n')
print(f'Saved {output}', flush=True)
