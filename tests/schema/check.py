"""Compile the same quotation schema in four languages and exercise its wire contract."""
import json
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

root = Path(__file__).resolve().parents[2]
saanru = Path(sys.argv[1]).resolve()
schema = root / 'examples/schema/quote.toml'


def run(*args, status=0, cwd=None):
    p = subprocess.run(args, cwd=cwd, text=True, capture_output=True)
    assert p.returncode == status, (args, p.returncode, p.stdout, p.stderr)
    return p.stdout + p.stderr


with tempfile.TemporaryDirectory() as t:
    app = Path(t)
    (app/'saanru.toml').write_text('[package]\nname="consumer"\nversion="0.1.0"\n[dependencies]\njson={path='
                                 + json.dumps(str(root/'registry-saanru/json/0.3.0')) + '}\n')
    for ext in ('snru', 'py', 'mjs', 'rs'):
        out = app / f'models.{ext}'
        run(saanru, 'schema', 'generate', schema, '--out', out)
        first = out.read_bytes()
        run(saanru, 'schema', 'generate', schema, '--out', out)
        assert first == out.read_bytes()
    (app/'main.snru').write_text("""mod std; mod models;
use std::result::Result;
fn main() {
    if arg(1) == "QuoteRequest" {
        match models::decode_QuoteRequest(arg(2)) {
            Result::Ok(v) => println(models::encode_QuoteRequest(&v)),
            Result::Err(e) => println("ERR", e),
        }
    } else {
        match models::decode_QuoteResponse(arg(2)) {
            Result::Ok(v) => println(models::encode_QuoteResponse(&v)),
            Result::Err(e) => println("ERR", e),
        }
    }
}""")
    run(saanru, 'build', app/'main.snru', '-o', app/'native')
    (app/'client.py').write_text("""import models
import sys
r, text = sys.argv[1:]
try:
    print(getattr(models, 'encode_'+r)(getattr(models, 'decode_'+r)(text)))
except ValueError as e:
    print('ERR', e)
""")
    (app/'client.mjs').write_text("""import * as models from './models.mjs';
const [r, text] = process.argv.slice(2);
try { console.log(models['encode_'+r](models['decode_'+r](text))); }
catch (e) { console.log('ERR', e.message); }
""")
    for source in (root/'tests/schema/rust').iterdir():
        if source.is_file(): shutil.copy2(source, app/source.name)
    run('cargo', 'build', '--locked', '--quiet', cwd=app)
    clients = [[app/'native'], [saanru, 'run', '--interp', app/'main.snru', '--'], [sys.executable, app/'client.py'],
               ['node', app/'client.mjs'], [app/'target/debug/schema-roundtrip']]
    request = {'sku': 'Møcha ☕ "S"', 'units': 2, 'currency': 'Usd'}
    response = {'accepted': False, 'total_cents': 2147483647, 'currency': 'Eur'}
    cases = [
        ('QuoteRequest', json.dumps(dict(request, extension=[1, 'ignored']), ensure_ascii=False), request),
        ('QuoteResponse', json.dumps(response), response),
        ('QuoteRequest', '{"currency":"Eur","sku":"old","units":-2147483648,"sku":"new"}',
         {'currency':'Eur','sku':'new','units':-2147483648}),
        ('QuoteRequest', json.dumps(dict(request, units=2.0)), request),
        ('QuoteRequest', json.dumps(dict(request, units=2147483648)), 'QuoteRequest.units: expected i32'),
        ('QuoteRequest', json.dumps(dict(request, units=True)), 'QuoteRequest.units: expected i32'),
        ('QuoteResponse', json.dumps(dict(response, accepted=1)), 'QuoteResponse.accepted: expected bool'),
        ('QuoteRequest', json.dumps(dict(request, currency='Gbp')), 'QuoteRequest.currency: expected Currency'),
        ('QuoteRequest', '{"currency":"Usd","units":1}', 'QuoteRequest.sku: missing'),
        ('QuoteRequest', '[]', 'QuoteRequest: expected object'),
    ]
    for record, wire, expected in cases:
        for client in clients:
            actual = run(*client, record, wire).strip()
            if isinstance(expected, str):
                assert actual == 'ERR '+expected, (client, wire, actual)
            else:
                assert json.loads(actual) == expected, (client, wire, actual)
    for client in clients:
        assert run(*client, 'QuoteRequest', '{broken').startswith('ERR')
    candidate = app/'new.toml'
    original = schema.read_text()
    candidate.write_text(original + '\n[records.Other]\nmessage = "text"\n')
    run(saanru, 'schema', 'check', schema, candidate)
    for candidate_text, mismatch in [
        (original.replace('units = "i32"', 'units = "text"'), 'QuoteRequest.units'),
        (original + '\nstatus = "text"\n', 'QuoteResponse.status'),
        (original.replace('"Usd"]', '"Usd", "Gbp"]'), 'Currency'),
        (original.replace('sku = "text"', 'sku = "decimal"'), 'QuoteRequest.sku'),
    ]:
        candidate.write_text(candidate_text)
        assert mismatch in run(saanru, 'schema', 'check', schema, candidate, status=1)
    out = app/'models.snru'
    previous = out.read_bytes()
    # `mro` is what every class of Python has, so a dataclass takes it for the default of the field.
    for reserved in ('fn', 'mro'):
        candidate.write_text(original.replace('sku = "text"', reserved + ' = "text"'))
        assert f'QuoteRequest.{reserved}' in run(saanru, 'schema', 'generate', candidate, '--out', out, status=1)
    assert out.read_bytes() == previous
print('application schema round trips passed in Saanru native, interpreter, Python, Node and Rust')
