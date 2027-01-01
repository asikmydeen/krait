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
    (path/'saanru.toml').write_text('[package]\nname = "meter"\nversion = "0.1.0"\nentry = "src/main.snru"\n')
    (path/'src/main.snru').write_text('fn main() {}')
    (path/'src/lib.snru').write_text(source)
    (path/'src/units.snru').write_text('struct Meter { amount: i64 }\nstruct Count { amount: i64 }')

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
    (b/'src/units.snru').write_text((a/'src/units.snru').read_text().replace('struct Meter { amount: i64 }',
                                                                       'struct Meter { count: u8, amount: i64 }'))
    fields = run('api-diff', saved, b, '--deny-breaking', status=1)
    assert [c['symbol'] for c in fields['changes']] == ['type units::Meter']
    (b/'src/units.snru').write_bytes((a/'src/units.snru').read_bytes())
    (b/'src/lib.snru').write_text(source.replace('fn gone() {}','fn added() {}')
                                 .replace('units::Meter as Unit', 'units::Count as Unit')
                                 .replace('Next(i64)', 'Next(i32)'))
    result = run('api-diff', a, b)
    denied = run('api-diff', saved, b, '--deny-breaking', '--json', status=1)
    assert denied['code'] == 'breaking_api' and denied['changes'] == result['changes'] and denied['breaking']
    changes = {c['symbol']:c for c in result['changes']}
    assert changes['fn gone']['change'] == 'removed' and changes['fn gone']['after'] is None
    assert changes['fn read']['after'] == 'fn(units::Count) -> i64'
    assert changes['fn added']['change'] == 'added' and changes['type Choice']['change'] == 'changed'
    (b/'src/lib.snru').write_text(source+'\nfn added() {}\n')
    assert not run('api-diff', saved, b/'src/lib.snru', '--deny-breaking')['breaking']
    (b/'src/lib.snru').write_text(source.replace('fn score(&self) -> i64;', 'fn score(&self) -> i64 { 0 }'))
    assert [c['symbol'] for c in run('api-diff', saved, b)['changes']] == ['trait Score']
    (b/'src/lib.snru').write_text('fn broken() -> i64 { true }')
    assert run('api-diff', saved, b, status=1)['code'] == 'check'
    saved.write_text('{"schema":"other","ok":true,"symbols":{}}')
    assert run('api-diff', saved, a, status=1)['code'] == 'snapshot'
    assert run('api-diff', a, b, '--typo', status=1)['code'] == 'usage'
    assert run('api', status=1)['code'] == 'usage'

    # Exercise exactly the routes a downstream program can name.
    manifest = (a/'saanru.toml').read_text()
    exports = 'exports = ["read", "units::Meter"]\n'
    (a/'saanru.toml').write_text(manifest + exports)
    library = a/'src/lib.snru'
    lib = """mod units;
fn helper(x: i64) -> i64 { x }
fn read(x: i64 where { x >= 1 }) -> i64 where { result >= 1 }
    ensures { result == x }
{ return helper_value(x); }
fn helper_value(x: i64) -> i64 ensures { result == x } { x }
"""
    library.write_text(lib)
    snap = run('api', a)
    assert set(snap['symbols']) == {'fn read', 'type units::Meter'}, snap
    assert [c['kind'] for c in snap['contracts']['fn read']] == ['where parameter 1', 'where result', 'ensures']
    saved.write_text(json.dumps(snap, sort_keys=True))
    library.write_text(lib.replace('x', 'arg').replace('return helper_value(arg);', 'return arg;'))
    assert run('api-diff', saved, a, '--deny-breaking')['changes'] == []
    caller = work/'caller'
    (caller/'src').mkdir(parents=True)
    (caller/'saanru.toml').write_text('[package]\nname="caller"\nversion="1.0.0"\n[dependencies]\nmeter="../old"\n')
    main = caller/'src/main.snru'
    def downstream(source, *args, status=0):
        main.write_text(source)
        proc = subprocess.run([binary, *args, main], capture_output=True, text=True)
        assert proc.returncode == status, (args, source, proc.stdout, proc.stderr)
        return proc.stdout + proc.stderr
    good = 'mod meter; use meter::units as u; fn main() { let v = u::Meter { amount: 1 }; assert(v.amount == 1, "field"); println(meter::read(1)); }'
    for args in [('run',), ('run', '--interp')]:
        assert downstream(good, *args).strip() == '1'
    for bad in ['fn main() { meter::helper(1); }', 'use meter::helper as wrong; fn main() {}',
                'use meter::units as u; fn main() { let x = u::Count { amount: 1 }; }']:
        assert 'unresolved' in downstream('mod meter; '+bad, 'check', status=1)
    # Internal mod edges are not implicit re-exports, including when aliased before lookup.
    package(work/'inside', 'fn secret() -> i64 { 7 }')
    (work/'inside/saanru.toml').write_text('[package]\nname="inside"\nversion="1.0.0"\n')
    (a/'saanru.toml').write_text(manifest+exports+'[dependencies]\ninside="../inside"\n')
    library.write_text('mod inside;\n'+lib+'fn from_inside() -> i64 { inside::secret() }')
    for hidden in ['fn main() { meter::inside::secret(); }', 'use meter::inside as hidden; fn main() { hidden::secret(); }']:
        assert 'unresolved' in downstream('mod meter; '+hidden, 'check', status=1)
    (a/'saanru.toml').write_text(manifest+exports)
    # A stricter refinement rejects the unchanged caller. A stricter requires traps for the same input.
    library.write_text(lib.replace('x >= 1', 'x > 1'))
    diff = run('api-diff', saved, a, '--deny-breaking', status=1)
    assert diff['contracts_compared'] and diff['changes'][0]['contracts_after'][0]['expression'] == '$1 > 1', diff
    downstream(good, 'check', status=1)
    library.write_text(lib.replace('x: i64 where { x >= 1 }', 'x: i64').replace(' where { result >= 1 }', ' requires { x > 1 }'))
    for args in [('run',), ('run', '--interp')]:
        downstream(good.replace('meter::read(1)', 'meter::read(arg_count())'), *args, status=2)
    library.write_text(lib.replace('fn helper(x: i64) -> i64 { x }', 'fn helper() {}'))
    assert run('api-diff', saved, a, '--deny-breaking')['changes'] == []
    legacy = dict(snap, schema='saanru.source-api.v1')
    del legacy['contracts']
    saved.write_text(json.dumps(legacy))
    assert run('api-diff', saved, a)['contracts_compared'] is False
    assert run('api-diff', saved, a, '--deny-breaking', status=1)['code'] == 'contract_coverage_unknown'
    # A consumer gets values of types that the list leaves out, and uses what they have.
    (a/'saanru.toml').write_text(manifest+'exports = ["mk"]\n')
    hidden = """struct Inner { deep: i64 }
struct Hidden { a: i64, inner: Inner }
struct Unused { x: i64 }
impl Twice for Unused { fn twice(&self) -> i64 { 0 } }
trait Twice { fn twice(&self) -> i64; }
impl Twice for Hidden { fn twice(&self) -> i64 { self.a + self.a } }
impl Hidden { fn plain(&self) -> i64 { self.a } }
fn mk() -> Hidden { Hidden { a: 1, inner: Inner { deep: 2 } } }
"""
    library.write_text(hidden)
    use = 'mod meter; fn main() { let h = meter::mk(); println(h.a, h.inner.deep, h.plain(), h.twice()); }'
    assert downstream(use, 'run').strip() == '1 2 1 2'
    snap = run('api', a)
    assert set(snap['symbols']) == {'fn mk', 'type Hidden', 'type Inner', 'trait Twice', 'impl Twice for Hidden',
                                    'method Twice for Hidden::twice', 'method Hidden::plain'}, snap
    saved.write_text(json.dumps(snap))
    library.write_text(hidden.replace('Unused { x', 'Unused { y'))
    assert run('api-diff', saved, a, '--deny-breaking')['changes'] == []
    # Another type has the same trait, and still nobody can get one.
    library.write_text(hidden.replace('Unused', 'Renamed'))
    assert run('api-diff', saved, a, '--deny-breaking')['changes'] == []
    for old, new, symbol in [('deep', 'depth', 'type Inner'), ('fn plain(&self)', 'fn plain(&self, n: i64)', 'method Hidden::plain')]:
        library.write_text(hidden.replace(old, new))
        diff = run('api-diff', saved, a, '--deny-breaking', status=1)
        assert diff['breaking'] and [c['symbol'] for c in diff['changes']] == [symbol], diff
        downstream(use, 'check', status=1)
    library.write_text(lib)
    (a/'saanru.toml').write_text(manifest+'exports = ["typo"]\n')
    assert run('api', a, status=1)['code'] == 'check'
    (a/'saanru.toml').write_text(manifest+'exports = []\n')
    assert run('api', a)['symbols'] == {}
    (a/'saanru.toml').write_text(manifest)
    assert 'fn helper' in run('api', a)['symbols']
print('agent API compatibility checks passed')
