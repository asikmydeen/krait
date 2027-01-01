"""Measure explicit and propagated return cleanup in generated C, native text and WASI."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import re
import subprocess
import tempfile


def fixture(kind, owners, exits):
    names = [f"s{i}" for i in range(owners)]
    lines = [
        "mod std;", "use std::result::Result;",
        "fn step(n:i64, i:i64) -> Result<i64, i64> { if n == i { return Result::Err(i); } Result::Ok(i) }",
        "fn pick(n:i64) -> Result<i64,i64> {",
    ]
    lines.extend(f'let {s} = str_concat(int_to_str(n), str_from("{s}"));' for s in names)
    for i in range(exits):
        if kind == "return":
            lines.append(f"if n == {i} {{ return Result::Err({i}); }}")
        else:
            lines.append(f"let step_{i} = step(n, {i})?;")
    lines.extend(["Result::Ok(" + " + ".join(f"str_len({s})" for s in names) + ")", "}",
                  'fn main() { let n = str_len(arg(1)); match pick(n) { Result::Ok(v) => println("ok",v), Result::Err(v) => println("err",v) } }'])
    return "\n".join(lines) + "\n"


def run(work, *args):
    return subprocess.run(args, cwd=work, check=True, capture_output=True, timeout=120).stdout


def native_text(exe):
    if platform.system() == "Darwin":
        text = run(exe.parent, "size", "-m", exe).decode()
        return int(re.search(r"Section __text: (\d+)", text)[1])
    text = run(exe.parent, "size", "-A", exe).decode()
    return int(re.search(r"^\.text\s+(\d+)", text, re.MULTILINE)[1])


def wasm_code(wasm):
    with wasm.open("rb") as module:
        assert module.read(8) == b"\0asm\x01\0\0\0"
        while section := module.read(1):
            size = shift = 0
            while True:
                b = module.read(1)[0]
                size |= (b & 127) << shift
                if b < 128:
                    break
                shift += 7
            if section == b"\x0a":
                return size
            module.seek(size, os.SEEK_CUR)
    raise ValueError("Wasm code section missing")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--compiler", type=Path, required=True)
    args = parser.parse_args()
    compiler = args.compiler.resolve()
    wasm_cc = Path(os.environ["WASI_SDK_PATH"], "bin", "clang") if "WASI_SDK_PATH" in os.environ else "wasm32-wasi-clang"
    print(json.dumps(dict(host=platform.platform(), compiler=run(compiler.parent, compiler, "--version").decode().strip(),
                          compiler_sha256=hashlib.sha256(compiler.read_bytes()).hexdigest(),
                          cc=run(compiler.parent, os.environ.get("CC", "cc"), "--version").decode().splitlines()[0],
                          wasm_cc=run(compiler.parent, wasm_cc, "--version").decode().splitlines()[0], opt_level=2)))
    with tempfile.TemporaryDirectory() as temp:
        work = Path(temp)
        runner = work / "run.cjs"
        runner.write_text("""const {WASI} = require('node:wasi'), fs = require('node:fs');
(async () => { const w = new WASI({ version:'preview1', args:process.argv.slice(2), env:{}, returnOnExit:true });
    const {instance} = await WebAssembly.instantiate(fs.readFileSync(process.argv[2]), w.getImportObject());
    process.exitCode = w.start(instance); })();""")
        for kind in ("return", "propagate"):
            for owners, exits in ((2, 1), (2, 2), (4, 2), (4, 4), (8, 12)):
                src, c, exe, wasm = (work / name for name in ("app.snru", "app.c", "app", "app.wasm"))
                src.write_text(fixture(kind, owners, exits))
                build = [compiler, "build", src, "--opt-level", "2"]
                run(work, *build, "-o", exe, "--emit-c", c)
                run(work, *build, "-o", wasm, "--target", "wasm32-wasip1")
                for n in range(exits + 2):
                    argument = "x" * n
                    expected = f"err {n}" if n < exits else f"ok {sum(len(str(n)) + len(f's{i}') for i in range(owners))}"
                    for command in ([exe], ["node", "--no-warnings", runner, wasm]):
                        assert run(work, *command, argument) == (expected + "\n").encode(), (command, n)
                source = c.read_text()
                start = source.rindex(" saanru_f_pick(int64_t")
                body = source[start:source.index("\n}\n", start)]
                print(json.dumps(dict(kind=kind, owners=owners, early_exits=exits,
                                      drop_sites=body.count("saanru_drop_String("), pick_c_bytes=len(body),
                                      native_text_bytes=native_text(exe), wasm_code_bytes=wasm_code(wasm),
                                      wasm_file_bytes=wasm.stat().st_size)), flush=True)


if __name__ == "__main__":
    main()
