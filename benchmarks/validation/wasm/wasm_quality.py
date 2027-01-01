"""Exercise Saanru and Blood wasm exports with official i32 assertions and pixel cases."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import platform
import random
import re
import struct
import subprocess
from tempfile import TemporaryDirectory


SUITE_REV = "92a3d806c7d70f5b63f125e6155b8d76304509f1"
SUITE_DIGEST = "f3b7e8fd641893ea0989a8ab801fce0654d276d27b5cad9cf482291a422cffe8"
OPS = {"and": "x & y", "or": "x | y", "xor": "x ^ y", "shr_u": "x >> (y & 31)"}
for name, operator in {"lt_u":"<", "le_u":"<=", "gt_u":">", "ge_u":">=", "eq":"==", "ne":"!="}.items():
    OPS[name] = f"if x {operator} y {{ 1 }} else {{ 0 }}"
UNARY = {"green": "(x >> 8) & 255", "intensity": "((x >> 8) & 255) * ((x >> 8) & 255)"}
NODE = """
const fs = require("node:fs"), assert = require("node:assert/strict");
const mod = new WebAssembly.Module(fs.readFileSync(process.argv[1]));
assert.deepEqual(WebAssembly.Module.imports(mod), []);
const fn = new WebAssembly.Instance(mod).exports.saanru_scalar;
const rows = JSON.parse(fs.readFileSync(0, "utf8"));
for (const [args, expected] of rows) {
    assert.equal(fn.length, args.length);
    assert.equal(fn(...args) >>> 0, expected);
}
"""


def command(args, **kwargs):
    r = subprocess.run(args, text=True, capture_output=True, timeout=150, **kwargs)
    if r.returncode:
        raise RuntimeError(f"{args}: {r.returncode}\n{r.stdout}{r.stderr}")
    return r.stdout


def i32(n):
    return int(n, 0) & 0xFFFFFFFF


def inspect_module(tmp, path, rows, tools):
    command([tools.wasm_tools, "validate", path])
    wast = tmp / "cases.wast"
    compiled = "".join("\\" + f"{b:02x}" for b in path.read_bytes())
    lines = [f'(module binary "{compiled}")']
    for inputs, expected in rows:
        operands = " ".join(f"(i32.const {v})" for v in inputs)
        lines.append(f'(assert_return (invoke "saanru_scalar" {operands}) (i32.const {expected}))')
    wast.write_text("\n".join(lines) + "\n")
    command([tools.wasmtime, "wast", wast])
    command([tools.node, "-e", NODE, path], input=json.dumps(rows))
    return {"vectors_per_engine": len(rows), "module_bytes": path.stat().st_size,
            "module_sha256": sha256(path.read_bytes()).hexdigest()}


def native_result(tmp, binary, kernel, name, op, vectors):
    exe = tmp / f"main-{name}"
    command([binary, "compute", kernel, "--map", op, "--backend", "serial",
             *(["--op", "zip"] if name in OPS else []), "-o", exe], cwd=tmp)
    data = b"".join(struct.pack("=I", value) for row, _ in vectors for value in row)
    expected = b"".join(struct.pack("=I", value) for _, value in vectors)
    got = subprocess.run([exe], cwd=tmp, input=data, capture_output=True, check=True, timeout=30)
    if got.stdout != expected:
        raise ValueError(f"main native output disagrees for {name}")
    return {"vectors": len(vectors), "backend": "serial"}


def wasm(args):
    source = args.i32_wast.read_bytes()
    if sha256(source).hexdigest() != SUITE_DIGEST:
        raise ValueError("unrecognized upstream i32.wast snapshot")
    text = source.decode()
    tests = {}
    for name in OPS:
        selected = [s for s in text.splitlines() if s.startswith(f'(assert_return (invoke "{name}" ')]
        vectors = []
        for s in selected:
            ints = re.findall(r"\(i32\.const ([^ )]+)\)", s)
            if len(ints) != 3:
                raise ValueError(f"unexpected upstream assertion: {s}")
            x, y, z = map(i32, ints)
            vectors.append(([x, y], z))
        if not vectors:
            raise ValueError(f"missing {name} vectors")
        tests[name] = vectors
    rng = random.Random(41)
    pixels = [0, 1, 255, 256, 65535, 0x7FFFFFFF, 0x80000000, 0xFFFFFFFF, 0x12345678]
    pixels.extend(rng.getrandbits(32) for _ in range(64))
    tests["green"] = [([n], (n // 256) % 256) for n in pixels]
    tests["intensity"] = [([n], ((n // 256) % 256) ** 2) for n in pixels]
    report = {
        "platform": platform.platform(), "upstream_suite_revision": SUITE_REV,
        "upstream_suite_sha256": SUITE_DIGEST, "upstream_assertions_per_compiler_per_engine": sum(len(tests[n]) for n in OPS),
        "project_assertions_per_compiler_per_engine": len(pixels) * len(UNARY),
        "engines": {"wasmtime":command([args.wasmtime, "--version"]).strip(),
                    "wasm_tools":command([args.wasm_tools, "--version"]).strip(),
                    "node":command([args.node, "--version"]).strip()},
        "versions": {"saanru_main":command([args.main, "version"]).strip(), "saanru_ports":command([args.ports, "version"]).strip(),
                     "blood":command([args.blood, "--version"]).strip()}, "results": {},
    }
    with TemporaryDirectory(prefix="wasm-quality-") as root:
        tmp = Path(root)
        kr = tmp / "ops.snru"
        main = subprocess.run([args.main, "compute", args.pixels, "--map", "green", "--emit-wasm", "-o", tmp / "main.wasm"], capture_output=True, text=True)
        report["main_emit_wasm"] = {"exit":main.returncode, "stderr_first_line":main.stderr.splitlines()[:1], "artifact":(tmp / "main.wasm").exists()}
        for name, vectors in tests.items():
            is_binary = name in OPS
            expr = OPS[name] if is_binary else UNARY[name]
            params = "x: u32, y: u32" if is_binary else "x: u32"
            kr.write_text(f"fn scalar({params}) -> u32 {{ {expr} }}\nfn main() {{}}\n")
            (tmp / "package.blood").write_text('Package { name: "probe", entry: "probe.main", ffi: Ffi { symbols: ["saanru_scalar"] } }\n')
            (tmp / "main.blood").write_text(f'namespace probe\npub fn main() {{}}\n@export("saanru_scalar") pub fn scalar({params}) -> u32 {{ {expr} }}\n')
            report["results"].setdefault("main_native", {})[name] = native_result(
                tmp, args.main, kr if is_binary else args.pixels, name, "scalar" if is_binary else name, vectors)
            for label in ("ports", "blood"):
                out = tmp / f"{label}-{name}.wasm"
                if label == "ports":
                    command([args.ports, "compute", kr if is_binary else args.pixels, "--map", "scalar" if is_binary else name,
                             *(["--op", "zip"] if is_binary else []), "--emit-wasm", "-o", out], cwd=tmp)
                else:
                    command([args.blood, "build", "probe.scalar", "--target", "wasm32-unknown", "--emit", "cdylib",
                             "-o", out, "--db", tmp / "blood-db"], cwd=tmp)
                report["results"].setdefault(label, {})[name] = inspect_module(tmp, out, vectors, args)
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("main", "ports", "blood", "wasm-tools", "wasmtime", "node", "pixels", "i32-wast"):
        parser.add_argument("--" + name, type=lambda p: Path(p).resolve(strict=True), required=True)
    args = parser.parse_args()
    print(json.dumps(wasm(args), indent=2))
