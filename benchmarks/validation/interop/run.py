"""Run version-pinned UTF-8 and Node-API fixtures through a native Saanru program."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import urllib.request


HERE = Path(__file__).resolve().parent
UCD = "https://www.unicode.org/Public/15.0.0/ucd/NormalizationTest.txt"
NODE = "https://raw.githubusercontent.com/nodejs/node/v24.22.2/test/js-native-api/"
NODE_INPUTS = {
    "common-inl.h": "cf88560187040541c9e144974f92247c7de093980495faff75487426a741dfd7",
    "common.h": "98404bfb5411054608cc0516e46585331233dd31714336ed33538b1842ca6344",
    "entry_point.h": "4a679af218acb2cad7f602d5c1c793b1fdd5b3fdf2e89907c4f904c0b5d999dc",
    "test_typedarray/test_typedarray.c": "3bceb96a1701a2cc8a632a7e75b3fcbb4312908a365401584280f9de593cc3ad",
}


def fixture(url, checksum, destination):
    with urllib.request.urlopen(url, timeout=45) as response:
        data = response.read()
    if hashlib.sha256(data).hexdigest() != checksum:
        raise ValueError("contents changed for " + url)
    destination.parent.mkdir(parents=True, exist_ok=True)
    destination.write_bytes(data)


def command(args, cwd, env):
    proc = subprocess.run(args, cwd=cwd, env=env, text=True, capture_output=True, timeout=300)
    if proc.returncode:
        raise RuntimeError(f"{args} exited {proc.returncode}\n{proc.stdout}{proc.stderr}")
    return proc.stdout.strip()


def check_output(args, expected, cwd, env):
    actual = command(args, cwd, env)
    if actual != expected:
        raise ValueError(f"{args}: expected {expected!r}, got {actual!r}")


def unicode_rows(work):
    fixture(UCD, "fb9ac8cc154a80cad6caac9897af55a4e75176af6f4e2bb6edc2bf8b1d57f326", work / "unicode.txt")
    rows = 0
    with (work / "inputs.tsv").open("w", encoding="utf-8", newline="\n") as out:
        for line in (work / "unicode.txt").read_text(encoding="utf-8").splitlines():
            record = line.partition("#")[0].strip()
            if not record or record.startswith("@"):
                continue
            fields = ["".join(chr(int(code, 16)) for code in col.split())
                      for col in record.rstrip(";").split(";")]
            if len(fields) != 5 or any(c in f for f in fields for c in "\x00\t\r\n"):
                raise ValueError("unexpected columns or separators in test row")
            out.write("\t".join(fields) + "\n")
            rows += 1
    if rows != 19074:
        raise ValueError(f"{rows} rows in pinned corpus")
    return rows


def run_normalization(work, saanru, env):
    rows = unicode_rows(work)
    command([saanru, "new", "normalization"], work, env)
    project = work / "normalization"
    command([saanru, "install", "rust", "unicode-normalization@=0.1.26"], project, env)
    # Replay the measured Rust adapter dependency graph, including tinyvec.
    shutil.copyfile(HERE / "Cargo.lock", project / "interop/rust/Cargo.lock")
    shutil.copyfile(HERE / "normalization.snru", project / "src/main.snru")
    exe = work / "normalize"
    command([saanru, "build", "-o", exe], project, env)
    checks = rows * 5 * 4
    check_output([exe, work / "inputs.tsv"], f"{rows} {checks} 0", project, env)
    return {"rows": rows, "comparisons_per_ecosystem": checks, "ecosystems": 3,
            "comparisons": 3 * checks, "mismatches": 0}


def run_node(work, saanru, env):
    node = Path(env["SAANRU_NODE"])
    headers = node.parent.parent / "include/node"
    if not (headers / "node_api.h").is_file():
        raise ValueError(f"matching Node development headers required in {headers}")
    for name, digest in NODE_INPUTS.items():
        fixture(NODE + name, digest, work / "upstream" / name)
    pkg = work / "fixture"
    pkg.mkdir()
    native = ["-bundle", "-undefined", "dynamic_lookup"] if sys.platform == "darwin" else ["-shared", "-fPIC"]
    command([env.get("CC", "cc"), "-std=c11", *native, "-DNODE_GYP_MODULE_NAME=test_typedarray",
             "-I", headers, work / "upstream/test_typedarray/test_typedarray.c", "-o", pkg / "fixture.node"],
            work, env)
    (pkg / "package.json").write_text(json.dumps({"name": "nodefixture", "version": "1.0.0", "main": "fixture.node"}))
    command([saanru, "new", "nodecaller"], work, env)
    project = work / "nodecaller"
    command([saanru, "install", "npm", "../fixture"], project, env)
    shutil.copyfile(HERE / "node_typedarray.snru", project / "src/main.snru")
    exe = work / "node-probe"
    command([saanru, "build", "-o", exe], project, env)
    check_output([exe], "3 Node-API fixture operations passed", project, env)
    return {"operations": 3, "mismatches": 0}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--saanru", type=Path, required=True)
    args = parser.parse_args()
    saanru = args.saanru.resolve()
    node = Path(os.environ.get("SAANRU_NODE") or shutil.which("node") or "node").resolve()
    python = os.environ.get("SAANRU_PYTHON") or sys.executable
    env = {**os.environ, "SAANRU_NODE": str(node), "SAANRU_PYTHON": python}
    with tempfile.TemporaryDirectory(prefix="saanru-ecosystem-checks-") as tmp:
        work = Path(tmp)
        env["SAANRU_CACHE"] = str(work / "cache")
        config = {"saanru": command([saanru, "version"], work, env),
                  "python": command([python, "-c", "import sys,unicodedata; print(sys.version.split()[0], unicodedata.unidata_version)"], work, env),
                  "node": command([node, "-p", "JSON.stringify({node:process.versions.node,napi:process.versions.napi,icu:process.versions.icu})"], work, env),
                  "rust": command(["rustc", "--version"], work, env)}
        data = {"toolchain": config, "unicode": run_normalization(work, saanru, env),
                "node_api": run_node(work, saanru, env)}
        print(json.dumps(data, indent=2))


if __name__ == "__main__":
    main()
