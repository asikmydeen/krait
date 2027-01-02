// Exercises the exact compiler artifact published for the playground.
// usage: node --no-warnings tests/web/playground.mjs PATH/compiler.json [PATH/worker.js]
import { strict as assert } from 'node:assert';
import { createHash } from 'node:crypto';
import { closeSync, openSync } from 'node:fs';
import { copyFile, mkdir, mkdtemp, readFile, rm, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { pathToFileURL } from 'node:url';
import { WASI } from 'node:wasi';

const manifest = resolve(process.argv[2] ?? 'website/try/assets/compiler.json');
const { version, wasm } = JSON.parse(await readFile(manifest, 'utf8'));
assert.match(version, /^\d+\.\d+\.\d+/);
const bytes = await readFile(join(dirname(manifest), wasm));
const digest = createHash('sha256').update(bytes).digest('hex').slice(0, 12);
assert.equal(wasm, `saanru-${version}-${digest}.wasm`);
const compiler = await WebAssembly.compile(bytes);
const scratch = await mkdtemp(join(tmpdir(), 'saanru-playground-'));
const files = join(scratch, 'files');
const stdout = join(scratch, 'stdout');
const stderr = join(scratch, 'stderr');

async function call(args, expected, runtimeCode) {
    const out = openSync(stdout, 'w');
    const err = openSync(stderr, 'w');
    try {
        const wasi = new WASI({
            version: 'preview1', args: ['saanru', ...args], env: {}, preopens: { '/src': files },
            stdout: out, stderr: err, returnOnExit: true,
        });
        const instance = await WebAssembly.instantiate(compiler, wasi.getImportObject());
        const got = wasi.start(instance);
        const output = await readFile(stdout, 'utf8');
        const error = await readFile(stderr, 'utf8');
        assert.equal(got, expected, `${args.join(' ')}\n${output}${error}`);
        if (runtimeCode) assert.equal(JSON.parse(error).code, runtimeCode);
        else assert.equal(error, '');
        return output;
    } finally {
        closeSync(out);
        closeSync(err);
    }
}

try {
    await mkdir(files);
    const fixtures = {
        'contracts.snru': '../pass/contracts.snru', 'bounds.snru': '../pass/bounds.snru',
        'map.snru': '../pass/map.snru', 'bad-invariant.snru': '../fail/invariant_entry.snru',
        'bad-call.snru': '../runtime_fail/swapped_requires.snru',
        'recursion.snru': '../runtime_fail/stack_overflow.snru',
    };
    for (const [name, fixture] of Object.entries(fixtures)) {
        await copyFile(new URL(fixture, import.meta.url), join(files, name));
    }
    await writeFile(join(files, 'native-command.snru'), 'fn main() { println(process_id()); }\n');
    await writeFile(join(files, 'timer.snru'), 'fn main() { sleep_ms(1); }\n');
    await writeFile(join(files, 'wide-index.snru'), 'fn at(i: i64) { let a = [7]; println(a[i]); }\nfn main() { at(4294967296); }\n');

    assert.equal(await call(['--version'], 0), `saanru ${version}\n`);
    const summary = JSON.parse(await call(['check', '/src/contracts.snru', '--json'], 0));
    assert.equal(summary.status, 'ok');
    assert.deepEqual(summary.contracts, { proved: 6, unproved: 0, assumed: 1 });
    const rows = (await call(['contracts', '/src/contracts.snru', '--json'], 0)).trimEnd().split('\n').map(JSON.parse);
    assert.equal(rows.filter(row => row.kind === 'ensures' && row.status === 'proved').length, 2);
    assert.equal(rows.filter(row => row.kind === 'requires' && row.role === 'assumption').length, 1);
    const proof = JSON.parse(await call(['proofs', '/src/contracts.snru', '--json'], 0));
    assert.equal(proof.saanru_evidence, 1);
    assert(proof.functions.some(row => row.function === 'clamp'));
    for (const name of ['contracts', 'bounds', 'map']) {
        const expected = await readFile(new URL(`../pass/${name}.out`, import.meta.url), 'utf8');
        assert.equal(await call(['run', '--interp', `/src/${name}.snru`], 0), expected);
    }
    const diag = JSON.parse(await call(['check', '/src/bad-invariant.snru', '--json'], 1));
    assert.equal(diag.code, 'E_CONTRACT');
    assert.match(diag.message, /loop invariant/);
    assert.equal(await call(['run', '--interp', '/src/bad-invariant.snru', '--json'], 1, 'E_CONTRACT'), '');
    for (const [name, code] of [
        ['bad-call', 'E_RUNTIME_CONTRACT'], ['recursion', 'E_RUNTIME_STACK'],
        ['native-command', 'E_RUNTIME_UNSUPPORTED'], ['timer', 'E_RUNTIME_UNSUPPORTED'],
        ['wide-index', 'E_RUNTIME_BOUNDS'],
    ]) {
        const output = await call(['run', '--interp', `/src/${name}.snru`, '--json'], 2, code);
        assert.equal(output, name === 'recursion' ? 'start' : '');
    }
    assert.equal(JSON.parse(await call(['build', '/src/contracts.snru', '--json'], 1)).code, 'E_USAGE');
    console.log(`Saanru ${version} playground compiler passed 15 WASI smoke checks`);

    if (process.argv[3]) {
        // Exercise the packaged browser host as well as Node's independent WASI implementation.
        await import(pathToFileURL(resolve(process.argv[3])).href);
        const browserCall = async (command, source, args = []) => {
            let reply;
            globalThis.postMessage = result => { reply = result; };
            await globalThis.onmessage({ data: { module: compiler, command, source, args } });
            assert.equal(reply.kind, 'result');
            return reply;
        };
        const source = await readFile(new URL('../../website/examples/signal.snru', import.meta.url), 'utf8');
        const success = await browserCall('run', source, ['80']);
        assert.deepEqual(success, { kind: 'result', code: 0, stdout: '100\n80\n', stderr: '' });
        const failed = await browserCall('run', source, ['140']);
        assert.equal(failed.code, 2);
        assert.equal(failed.stdout, '100\n');
        assert.equal(JSON.parse(failed.stderr).code, 'E_RUNTIME_CONTRACT');
        const readonly = await browserCall('run',
            'mod std; fn main() { println(std::fs::replace("/main.snru", "changed").is_err()); }');
        assert.deepEqual(readonly, { kind: 'result', code: 0, stdout: 'true\n', stderr: '' });
        console.log('The packaged browser host passed 3 worker checks');
    }
} finally {
    await rm(scratch, { recursive: true, force: true });
}
