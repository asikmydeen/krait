"""Check the package API manifest and compatibility gate through the CLI."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

binary = Path(sys.argv[1]).resolve()
def run(*args, status=0):
    p = subprocess.run([binary, 'agent', *args], capture_output=True, text=True)
    assert p.returncode == status, (args, p.returncode, p.stdout, p.stderr)
    last = json.loads(p.stdout.splitlines()[-1])
    assert last['ok'] == (status == 0), last
    return last

def package(path, source):
    (path/'src').mkdir(parents=True)
    (path/'krait.toml').write_text('[package]\nname = "meter"\nversion = "0.1.0"\nentry = "src/main.kr"\n')
    (path/'src/main.kr').write_text('fn main() {}')
    (path/'src/lib.kr').write_text(source)
    (path/'src/units.kr').write_text('struct Meter { amount: i64 }\nstruct Count { amount: i64 }')

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    a, b = work/'old', work/'new'
    source = '''mod units;
use units::Meter as Unit;
fn read(m: Unit) -> i64 { m.amount }
fn twice<T>(x: T) -> T { x }
fn gone() {}
trait Score { fn score(&self) -> i64; }
impl Score for Unit { fn score(&self) -> i64 { self.amount } }
enum Choice { First, Next(i64) }
const LIMIT: i64 = 10;
'''
    package(a, source)
    package(b, source.replace(' as Unit', ' as Renamed').replace(': Unit', ': Renamed').replace('for Unit', 'for Renamed')
            .replace('m.amount }','0 }').replace('self.amount }','1 }') + '\nfn test_only() {}\n')
    saved = work/'previous.json'
    saved.write_text(json.dumps(run('api', a)))
    symbols = json.loads(saved.read_text())['symbols']
    assert set(symbols) == {'fn read','fn twice','fn gone','type units::Meter','type units::Count','trait Score',
                            'impl Score for units::Meter','method Score for units::Meter::score','type Choice','const LIMIT'}, symbols
    assert symbols['fn read'] == 'fn(units::Meter) -> i64'
    assert run('api-diff', saved, b, '--deny-breaking')['changes'] == []
    (b/'src/units.kr').write_text((a/'src/units.kr').read_text().replace('struct Meter { amount: i64 }',
                                                                       'struct Meter { count: u8, amount: i64 }'))
    fields = run('api-diff', saved, b, '--deny-breaking', status=1)
    assert [c['symbol'] for c in fields['changes']] == ['type units::Meter']
    (b/'src/units.kr').write_bytes((a/'src/units.kr').read_bytes())
    (b/'src/lib.kr').write_text(source.replace('fn gone() {}','fn added() {}')
                                 .replace('units::Meter as Unit', 'units::Count as Unit')
                                 .replace('Next(i64)', 'Next(i32)'))
    result = run('api-diff', a, b)
    denied = run('api-diff', saved, b, '--deny-breaking', '--json', status=1)
    assert denied['code'] == 'breaking_api' and denied['changes'] == result['changes'] and denied['breaking']
    changes = {c['symbol']:c for c in result['changes']}
    assert changes['fn gone']['change'] == 'removed' and changes['fn gone']['after'] is None
    assert changes['fn read']['after'] == 'fn(units::Count) -> i64'
    assert changes['fn added']['change'] == 'added' and changes['type Choice']['change'] == 'changed'
    (b/'src/lib.kr').write_text(source+'\nfn added() {}\n')
    assert not run('api-diff', saved, b/'src/lib.kr', '--deny-breaking')['breaking']
    (b/'src/lib.kr').write_text(source.replace('fn score(&self) -> i64;', 'fn score(&self) -> i64 { 0 }'))
    assert [c['symbol'] for c in run('api-diff', saved, b)['changes']] == ['trait Score']
    (b/'src/lib.kr').write_text('fn broken() -> i64 { true }')
    assert run('api-diff', saved, b, status=1)['code'] == 'check'
    saved.write_text('{"schema":"other","ok":true,"symbols":{}}')
    assert run('api-diff', saved, a, status=1)['code'] == 'snapshot'
    assert run('api-diff', a, b, '--typo', status=1)['code'] == 'usage'
    assert run('api', status=1)['code'] == 'usage'
print('agent API compatibility checks passed')
