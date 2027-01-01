"""Offline CLI regression suite. Pass the Saanru executable as argv[1]."""
import hashlib
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

binary = Path(sys.argv[1]).resolve()
options = ["--adapter", 'python=a"b.py', "--tool", "generator=tool",
           "--native", "lib.a", "--target", "aarch64-apple-darwin", "--link", "m"]


def invoke(*args, ok=True):
    p = subprocess.run([binary, "lock", "--json", *args], cwd=root,
                       env=environment, capture_output=True, text=True)
    assert (p.returncode == 0) == ok, (args, p.stdout, p.stderr)
    result = json.loads(p.stdout)
    assert result["ok"] == ok, result
    return result


with tempfile.TemporaryDirectory() as temp:
    root = Path(temp) / "project"
    environment = dict(os.environ, CC="./driver", SAANRU_PATH="")
    contents = {
        "saanru.toml": '[package]\nname = "demo"\n[dependencies]\ndep = "vendor"\n'
                      '[link]\nlibs = "m, z"\nsources = ["interop/a.c"]\nflags = ["-Iinterop"]\n'
                      '[link.macos]\nframeworks = "Foundation"\n[link.linux]\nlibs = "pulse"\n',
        "src/main.snru": "mod dep;\nfn double(x: i64) -> i64 { x + x }\nfn main() {}\n",
        "vendor/src/lib.snru": "mod inner;\n",
        "vendor/src/inner.snru": "extern fn ceil(x: f64) -> f64;\n",
        "driver": "#!/bin/sh\nexit 1\n",
        "interop/a.c": "int a(void) { return 1; }",
        "tool": "generator",
        'a"b.py': "pass",
        "lib.a": "x" * 56,
        "interop/npm/package-lock.json": "{}",
        "interop/python/requirements.txt": "example==1.0",
        "interop/rust/src/lib.rs": "pub fn example() {}",
    }
    for name, text in contents.items():
        file = root / name
        file.parent.mkdir(exist_ok=True, parents=True)
        file.write_text(text)
    (root / "driver").chmod(0o755)
    lock = root / "saanru.lock"
    result = invoke(*options)["manifest"]
    original = lock.read_bytes()
    assert json.loads(original) == result
    # Those for the system of the target, whatever this one is.
    assert result["links"] == ["m", "z", "m"]
    assert (result["frameworks"], result["link_flags"]) == (["Foundation"], ["-Iinterop"])
    assert {"kind": "source", "name": "demo"} in [{k: a[k] for k in ("kind", "name")} for a in result["artifacts"]]
    assert result["externs"][0]["symbol"] == "ceil"
    assert result["adapter_candidates"] == [{"name": "double", "params": ["i64"], "returns": "i64"}]
    assert result["target"] == options[-3]
    assert result["compiler"]["sha256"] == hashlib.sha256(binary.read_bytes()).hexdigest()
    assert {s["path"] for s in result["sources"]} == {n for n in contents if n.endswith(".snru")}
    for obj in result["sources"] + [a["file"] for a in result["artifacts"]]:
        assert obj["sha256"] == hashlib.sha256((root / obj["path"]).read_bytes()).hexdigest()
    invoke("--offline", "--verify", *options)
    invoke(*options)
    assert original == lock.read_bytes()
    moved = Path(temp) / "moved"
    shutil.copytree(root, moved)
    root = moved
    lock = root / "saanru.lock"
    invoke("--verify", *options)
    linux = invoke("--out", "linux.lock", "--target", "x86_64-unknown-linux-gnu")["manifest"]
    assert (linux["links"], linux["frameworks"]) == (["m", "z", "pulse"], [])
    (root / "linux.lock").unlink()
    for name, text in contents.items():
        file = root / name
        file.write_text(text + "\n")
        invoke("--verify", *options, ok=False)
        assert original == lock.read_bytes()
        file.write_text(text)
    invoke("--verify", *options, "--link", "other", ok=False)
    invoke("--verify", *options, "--target", "other", ok=False)
    invoke("--out", "src/main.snru", ok=False)
    assert (root / "src/main.snru").read_text() == contents["src/main.snru"]
    lock.write_bytes(original + b" ")
    invoke("--verify", *options, ok=False)
    lock.unlink()
    invoke("--verify", *options, ok=False)
    assert not lock.exists()
    (root / "vendor/src/inner.snru").unlink()
    invoke(*options, ok=False)
    assert not lock.exists()
    root = Path(temp) / "single"
    root.mkdir()
    environment["CC"] = str(moved / "driver")
    (root / "app.snru").write_text("mod std;\nfn main() {}\n")
    std = invoke("app.snru", "--out", "custom.lock")["manifest"]
    assert any(s["path"] == "<saanru>/std/mod.snru" for s in std["sources"])
    invoke("app.snru", "--out", "custom.lock", "--verify")
print("offline lock checks passed")
