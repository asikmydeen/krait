"""Execute real WebAssembly exports in Node and compare with independent scalar results."""
from functools import lru_cache
import json
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
compiler = Path(sys.argv[1]).resolve()
# A Rust toolchain can supply LLVM's wasm-ld when the standalone tool is absent.
env = dict(os.environ)
if "SAANRU_WASM_LD" not in env and not shutil.which("wasm-ld") and shutil.which("rustc"):
    libdir = Path(subprocess.check_output(["rustc", "--print", "target-libdir"], text=True).strip())
    linker = libdir.parent / "bin/gcc-ld" / ("wasm-ld.exe" if os.name == "nt" else "wasm-ld")
    if linker.is_file():
        env["SAANRU_WASM_LD"] = str(linker)
        sysroot = Path(subprocess.check_output(["rustc", "--print", "sysroot"], text=True).strip())
        shared = {"darwin": "DYLD_LIBRARY_PATH", "win32": "PATH"}.get(sys.platform, "LD_LIBRARY_PATH")
        shared_dir = sysroot / ("bin" if os.name == "nt" else "lib")
        env[shared] = os.pathsep.join([str(shared_dir)] + ([env[shared]] if env.get(shared) else []))
tools = [env.get("SAANRU_WASM_CC", "clang"), env.get("SAANRU_WASM_LD", "wasm-ld"), "node"]
missing = [tool for tool in tools if not shutil.which(tool)]
if missing:
    print("skip compute wasm: missing " + ", ".join(missing))
    sys.exit(1 if os.environ.get("SAANRU_REQUIRE_ALL") == "1" else 0)

runner = """
const fs = require('node:fs'), assert = require('node:assert/strict');
const m = new WebAssembly.Module(fs.readFileSync(process.argv[1]));
assert.deepEqual(WebAssembly.Module.imports(m), []);
assert.deepEqual(WebAssembly.Module.exports(m).filter(e => e.kind === 'function'),
                 [{name: 'saanru_scalar', kind: 'function'}]);
const apply = new WebAssembly.Instance(m).exports.saanru_scalar;
const rows = JSON.parse(fs.readFileSync(0, 'utf8'));
assert.equal(apply.length, rows[0][0].length);
for (const [args, output] of rows) assert.equal(apply(...args) >>> 0, output);
"""

batch_runner = """
const fs = require('node:fs'), assert = require('node:assert/strict');
const mod = new WebAssembly.Module(fs.readFileSync(process.argv[1]));
assert.deepEqual(WebAssembly.Module.imports(mod), []);
const {saanru_buffer_base, saanru_batch, saanru_scalar, memory} = new WebAssembly.Instance(mod).exports;
const rows = JSON.parse(fs.readFileSync(0, 'utf8'));
const base = saanru_buffer_base() >>> 0;
assert.equal(base % 4, 0);
assert.ok(base <= memory.buffer.byteLength);
const width = saanru_scalar.length;
memory.grow(1);
const view = new DataView(memory.buffer);
const at = i => view.getUint32(base + 4*i, true);
const put = (i,x) => view.setUint32(base + 4*i, x, true);
for (let i=0; i<rows.length; ++i) rows[i][0].forEach((x,j) => put(width*i+j, x));
const count = rows.length, capacity = Math.floor((memory.buffer.byteLength - base)/(width*4));
assert.equal(saanru_batch(0), 1);
for (const n of [0xffffffff, capacity + 1]) {
  const before = Uint8Array.from(new Uint8Array(memory.buffer, base));
  assert.equal(saanru_batch(n), 0);
  assert.deepEqual(new Uint8Array(memory.buffer, base), before);
}
const sentinel = 0x5ca1ab1e;
put(count*width, sentinel);
assert.equal(saanru_batch(count), 1);
rows.forEach((r,i) => assert.equal(at(i), r[1]));
assert.equal(at(count*width), sentinel);
const finalArgs = rows[rows.length-1][0];
for (let i=0; i<capacity; ++i) finalArgs.forEach((x,j) => put(width*i+j, x));
assert.equal(saanru_batch(capacity), 1);
assert.equal(at(capacity-1), rows[rows.length-1][1]);
console.log(base);
"""


def check_wasmtime(path, cases, base, directory):
    wasmtime = shutil.which("wasmtime")
    if not wasmtime:
        return
    width = len(cases[0][0])
    save = []
    tests = []
    for i, (inputs, answer) in enumerate(cases):
        for j, value in enumerate(inputs):
            save.append(f"(i32.store (i32.const {base+4*(width*i+j)}) (i32.const {value}))")
        tests.append(f'(assert_return (invoke "at" (i32.const {base+4*i})) (i32.const {answer}))')
    literal = "".join(chr(92) + f"{b:02x}" for b in path.read_bytes())
    commands = [f'(module binary "{literal}")', '(register "program")',
                '(module (import "program" "memory" (memory 0))',
                '(import "program" "saanru_batch" (func $batch (param i32) (result i32)))',
                '(func (export "go") (result i32) (drop (memory.grow (i32.const 1)))',
                *save, f'(call $batch (i32.const {len(cases)})))',
                '(func (export "batch") (param i32) (result i32) (call $batch (local.get 0)))',
                '(func (export "at") (param i32) (result i32) (i32.load (local.get 0))))',
                '(assert_return (invoke "go") (i32.const 1))', *tests,
                '(assert_return (invoke "batch" (i32.const -1)) (i32.const 0))', *tests,
                '(assert_return (invoke "batch" (i32.const 0)) (i32.const 1))']
    fixture = directory / "batch.wast"
    fixture.write_text("\n".join(commands))
    subprocess.run([wasmtime, "wast", fixture], cwd=directory, check=True)


@lru_cache(None)
def tree(n):
    return n & 5 if n <= 7 else tree(n // 2) + tree(n // 3)


rng = random.Random(41)
values = [0, 1, 7, 8, 255, 256, 65535, 2**31 - 1, 2**31, 2**32 - 1]
values += [rng.getrandbits(32) for _ in range(64)]
with tempfile.TemporaryDirectory(prefix="saanru wasm ") as tmp:
    directory = Path(tmp)
    # A nested path with spaces also exercises relative output and tool arguments.
    output = Path("module file.wasm")
    cmd = [compiler, "compute"]
    examples = root / "examples/compute"
    def execute(source, name, args, expect, extra=()):
        subprocess.run([*cmd, source, "--map", name, *extra, "--emit-wasm", "-o", output], cwd=directory, env=env, check=True)
        cases = [[a, expect(*a)] for a in args]
        subprocess.run(["node", "-e", runner, output], input=json.dumps(cases), text=True, cwd=directory, env=env, check=True)
        subprocess.run([*cmd, source, "--map", name, *extra, "--emit-wasm", "--wasm-buffer", "-o", output],
                       cwd=directory, env=env, check=True)
        base = subprocess.check_output(["node", "-e", batch_runner, output], input=json.dumps(cases),
                                       text=True, cwd=directory, env=env)
        check_wasmtime(directory / output, cases, int(base), directory)

    unary = [[x] for x in values]
    execute(examples / "pixels.snru", "green,invert_byte", unary, lambda x: 255 - ((x >> 8) & 255))
    execute(examples / "pixels.snru", "blend", [[x, y] for x, y in zip(values, reversed(values))],
            lambda x, y: ((x & 255) + (y & 255)) // 2, ["--op", "zip"])
    execute(examples / "local.snru", "local", unary, lambda x: x ^ (2 * (x & 255)))
    execute(examples / "tree.snru", "tree", unary, tree)
    saved = (directory / output).read_bytes()
    bad = directory / "unbounded.snru"
    bad.write_text("fn bad(x: u32) -> u32 { return x + 1; }\n")
    failure = subprocess.run([*cmd, bad, "--map", "bad", "--emit-wasm", "-o", output], cwd=directory, env=env, capture_output=True)
    assert failure.returncode == 1 and b"may leave" in failure.stderr, failure.stderr
    common = [*cmd, examples / "pixels.snru", "--map", "green", "--emit-wasm", "-o", output]
    for option in (["--op", "sum"], ["--op", "scan"], ["--lib"], ["--workers", "4"], ["--backend", "cpu"]):
        failure = subprocess.run([*common, *option], cwd=directory, env=env, capture_output=True)
        assert failure.returncode == 1 and b"--emit-wasm" in failure.stderr, failure.stderr
    failure = subprocess.run([*cmd, examples / "pixels.snru", "--map", "green", "--wasm-buffer", "-o", output],
                             cwd=directory, env=env, capture_output=True)
    assert failure.returncode == 1 and b"requires `--emit-wasm`" in failure.stderr
    for key in ("SAANRU_WASM_LD", "SAANRU_WASM_CC"):
        failure = subprocess.run(common, env={**env, key: str(directory / "missing tool")}, cwd=directory, capture_output=True)
        assert failure.returncode == 1 and key.encode() in failure.stderr, failure.stderr
    assert (directory / output).read_bytes() == saved
    source = directory / "replacement.snru"
    for value in (17, 63):
        source.write_text(f"fn value(x: u32) -> u32 {{ return {value}; }}\n")
        execute(source, "value", [[0]], lambda _: value)
    saved_source = source.read_bytes()
    failure = subprocess.run([*cmd, source, "--map", "value", "--emit-wasm", "-o", source],
                             cwd=directory, env=env, capture_output=True)
    assert failure.returncode == 1 and source.read_bytes() == saved_source
    blocked = directory / "not a file"
    blocked.mkdir()
    (blocked / "keep").write_text("present")
    failure = subprocess.run([*common[:-1], blocked], cwd=directory, env=env, capture_output=True)
    assert failure.returncode == 1 and (blocked / "keep").read_text() == "present"

    # Concurrent compiles targeting one path publish either complete result.
    def compete(name):
        args = [*cmd, examples / "pixels.snru", "--map", name, "--emit-wasm", "-o", output]
        subprocess.run(args, cwd=directory, env=env, check=True)
    with ThreadPoolExecutor(max_workers=2) as pool:
        list(pool.map(compete, ["green", "intensity"]))
    verify_winner = """
const mod = new WebAssembly.Module(require('node:fs').readFileSync(process.argv[1]));
const value = new WebAssembly.Instance(mod).exports.saanru_scalar(0x12345678) >>> 0;
require('node:assert/strict').ok(value === 86 || value === 7396);
"""
    subprocess.run(["node", "-e", verify_winner, output], cwd=directory, check=True)
    assert not list(directory.glob(".saanru-compute-*"))
print("compute WebAssembly: fused map, zip, local storage, split recursion, batch bounds and results, eligibility and atomic failures passed")
