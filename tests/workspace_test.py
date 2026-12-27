"""Check workspace package roots, offline member locks, toolchain pins and transitive effects."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

krait = Path(sys.argv[1]).resolve()
version = subprocess.check_output([krait, "version"], text=True).split()[1]


def run(cwd, *args, status=0):
    result = subprocess.run([krait, *args], cwd=cwd, capture_output=True, text=True, timeout=45,
                            env={**os.environ, "KRAIT_OFFLINE": "1", "KRAIT_CACHE": str(cwd / ".cache")})
    assert result.returncode == status, (args, result.returncode, result.stdout, result.stderr)
    return result.stdout + result.stderr


with tempfile.TemporaryDirectory(prefix="krait members ") as tmp:
    root = Path(tmp).resolve()
    members = '[workspace]\nmembers = ["app", "helper"]\n'
    toolchain = f'[toolchain]\nversion = "{version}"\n'
    (root / "krait.toml").write_text(toolchain + members)
    app, helper, leaf = [root / n for n in ("app", "helper", "leaf")]
    for folder in (app, helper, leaf):
        (folder / "src").mkdir(parents=True)
    app_manifest = '[package]\nname = "app"\n[dependencies]\nalias = "../helper"\n'
    helper_manifest = '[package]\nname = "helper"\n[dependencies]\nleaf = "../leaf"\n'
    ceiling = '[capabilities]\nallow = []\n'
    (app / "krait.toml").write_text(app_manifest)
    (helper / "krait.toml").write_text(helper_manifest + ceiling)
    (leaf / "krait.toml").write_text('[package]\nname = "leaf"\n')
    (app / "src/main.kr").write_text('mod alias;\nfn main() { println(alias::number()); }\nfn test_number() -> bool { alias::number() == 7 }\n')
    (helper / "src/lib.kr").write_text('mod leaf;\nfn number() -> i64 { leaf::read() }\nfn test_num() -> bool { number() == 7 }\n')
    source = leaf / "src/lib.kr"
    source.write_text('fn read() -> i64 { 7 }\n')
    rows = [json.loads(l) for l in run(app / "src", "workspace", "list", "--json").splitlines()]
    assert [(r["name"], Path(r["dir"])) for r in rows] == [("app", app), ("helper", helper)]
    run(root, "workspace", "install", "--offline")
    locks = {p: (p / "packages.lock").read_bytes() for p in (app, helper)}
    run(root, "workspace", "install", "--offline")
    assert all((p / "packages.lock").read_bytes() == data for p, data in locks.items())
    run(root, "workspace", "check")
    grants = [json.loads(line) for line in run(root, "workspace", "grants", "--json").splitlines()]
    assert dict((p["package"], p["allow"]) for p in grants if p["member"] == "app") == {"app": None, "helper": [], "leaf": None}
    run(root, "workspace", "test", "--interp")
    (helper / "krait.toml").write_text(helper_manifest.replace('[dependencies]', 'entry = "src/main.kr"\n[dependencies]') + ceiling)
    assert "main.kr" in run(root, "workspace", "check", status=1)
    (helper / "krait.toml").write_text(helper_manifest + ceiling)
    (leaf / "krait.toml").write_text('[package]\nname = "leaf"\n[capabilities]\nrequires = ["files"]\n')
    assert "package `leaf` requires service `files`" in run(app, "check", status=1)
    (leaf / "krait.toml").write_text('[package]\nname = "leaf"\n')
    source.write_text('fn read() -> i64 { file_size("missing") }\n')
    for args in [("check",), ("run", "--interp"), ("build",), ("test", "--interp")]:
        error = run(app, *args, status=1)
        assert "package `helper` reaches `files`" in error, error
    run(root, "workspace", "check", status=1)
    (helper / "krait.toml").write_text(helper_manifest + '[capabilities]\nallow = ["files"]\n')
    run(app, "check")
    (app / "krait.toml").write_text(app_manifest + '[capabilities]\nallow = ["print"]\n')
    assert "package `app` reaches `files`" in run(app, "check", status=1)
    (app / "krait.toml").write_text(app_manifest + '[toolchain]\nversion = "9999.0.0"\n')
    assert "requires Krait 9999.0.0" in run(app, "check", status=1)
    os.environ.pop("KRAIT_TOOLCHAINS", None)
    assert "requires Krait 9999.0.0" in run(app, "toolchain", "exec", "version", status=1)
    if os.name == "posix":
        installs = root / "installed compilers"
        os.environ["KRAIT_TOOLCHAINS"] = str(installs)
        installed = installs / "9999.0.0/bin/krait"
        installed.parent.mkdir(parents=True)
        installed.symlink_to(krait)
        assert "must report Krait 9999.0.0" in run(app, "toolchain", "exec", "version", status=1)
        installed.unlink()
        installed.write_text('#!/bin/sh\nif [ "$1" = version ]; then echo "krait 9999.0.0"; else echo "$2"; exit 2; fi\n')
        installed.chmod(0o755)
        assert run(app / "src", "toolchain", "exec", "run", "two words", status=2).strip() == "two words"
    (app / "krait.toml").write_text(app_manifest)
    assert run(app / "src", "toolchain", "exec", "version").strip() == f"krait {version}"
    (root / "krait.toml").write_text('[workspace]\nmembers = ["app", "./app"]\n')
    assert "duplicate workspace member" in run(root, "workspace", "list", status=1)
    (root / "krait.toml").write_text('[workspace]\nmembers = ["app", "absent"]\n')
    assert "absent" in run(root, "workspace", "list", status=1)

with tempfile.TemporaryDirectory(prefix="krait package callbacks ") as tmp:
    root = Path(tmp)
    app, helper = root / "app", root / "helper"
    for p in (app, helper): (p / "src").mkdir(parents=True)
    (app / "krait.toml").write_text('[package]\nname = "app"\n[dependencies]\nutil = "../helper"\n')
    (helper / "krait.toml").write_text('[package]\nname = "helper"\n[capabilities]\nallow = []\n')
    (helper / "src/lib.kr").write_text("fn invoke(callback: fn(i64) -> i64) -> i64 { callback(7) }")
    entry = app / "src/main.kr"
    prefix = 'mod util;\nfn read_size(n: i64) -> i64 { file_size("sample.txt") }\nfn identity(n: i64) -> i64 { n }\n'
    entry.write_text(prefix + "fn main() { println(util::invoke(identity)); }")
    run(app, "install", "--offline")
    run(app, "check")
    entry.write_text(prefix + "fn main() { println(util::invoke(read_size)); }")
    for cmd in [("check",), ("test", "--interp"), ("build",)]:
        error = run(app, *cmd, "--json", status=1)
        diagnostic = json.loads(error.splitlines()[0])
        assert diagnostic["code"] == "E_EFFECT" and diagnostic["line"] == 2 and Path(diagnostic["file"]).samefile(entry), error
        assert "package `helper` reaches `files`" in diagnostic["message"] and "read_size" in diagnostic["message"], error
    entry.write_text(prefix + 'fn main() { println(util::invoke(|n: i64| -> i64 { file_size("ordinary.txt") })); }')
    assert "package `helper` reaches `files`" in run(app, "check", status=1)
    (helper / "krait.toml").write_text('[package]\nname = "helper"\n[capabilities]\nallow = ["files"]\n')
    run(app, "check")

with tempfile.TemporaryDirectory(prefix="krait locked workspace ") as tmp:
    root = Path(tmp)
    registry = root / "registry"
    os.environ["KRAIT_REGISTRY"] = str(registry)
    (root / "krait.toml").write_text('[workspace]\nmembers = ["first", "second"]\n')
    for major in (1, 2):
        folder = registry / "meter" / f"{major}.0.0"
        (folder / "src").mkdir(parents=True)
        (folder / "krait.toml").write_text(f'[package]\nname = "meter"\nversion = "{major}.0.0"\n')
        (folder / "src/lib.kr").write_text(f"fn reading() -> i64 {{ {major} }}\n")
    members = []
    for major, name, alias in [(1, "first", "distance"), (2, "second", "measure")]:
        member = root / name
        members.append(member)
        (member / "src").mkdir(parents=True)
        (member / "krait.toml").write_text(f'[package]\nname = "{name}"\n[dependencies]\n'
                                          f'{alias} = {{ package = "meter", version = "{major}" }}\n')
        (member / "src/main.kr").write_text(f"mod {alias};\nfn main() {{ println({alias}::reading()); }}\n")
    run(root, "workspace", "install", "--offline")
    locks = [(m / "packages.lock").read_bytes() for m in members]
    for major, (m, lock) in enumerate(zip(members, locks), 1):
        assert f'version = "{major}.0.0"'.encode() in lock
        shutil.rmtree(m / ".krait/packages")
    run(root, "workspace", "install", "--offline")
    run(root, "workspace", "check")
    for major, (m, lock) in enumerate(zip(members, locks), 1):
        assert lock == (m / "packages.lock").read_bytes()
        assert run(m, "run").strip() == str(major)
    manifest = members[0] / "krait.toml"
    manifest.write_text(manifest.read_text() + 'more = { package = "meter", version = "2" }\n')
    error = run(root, "workspace", "install", "--offline", status=1)
    assert "meter" in error and all(lock == (m / "packages.lock").read_bytes() for m, lock in zip(members, locks)), error

print("workspace members, offline locks, transitive effects and toolchain pin passed")
