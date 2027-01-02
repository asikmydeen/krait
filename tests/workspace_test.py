"""Check workspace package roots, offline member locks, toolchain pins and transitive effects."""
import json
import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

saanru = Path(sys.argv[1]).resolve()
version = subprocess.check_output([saanru, "version"], text=True).split()[1]


def run(cwd, *args, status=0):
    result = subprocess.run([saanru, *args], cwd=cwd, capture_output=True, text=True, timeout=600,
                            env={**os.environ, "SAANRU_OFFLINE": "1", "SAANRU_CACHE": str(cwd / ".cache")})
    assert result.returncode == status, (args, result.returncode, result.stdout, result.stderr)
    return result.stdout + result.stderr


with tempfile.TemporaryDirectory(prefix="saanru members ") as tmp:
    root = Path(tmp).resolve()
    members = '[workspace]\nmembers = ["app", "helper"]\n'
    toolchain = f'[toolchain]\nversion = "{version}"\n'
    (root / "saanru.toml").write_text(toolchain + members)
    app, helper, leaf = [root / n for n in ("app", "helper", "leaf")]
    for folder in (app, helper, leaf):
        (folder / "src").mkdir(parents=True)
    app_manifest = '[package]\nname = "app"\n[dependencies]\nalias = "../helper"\n'
    helper_manifest = '[package]\nname = "helper"\n[dependencies]\nleaf = "../leaf"\n'
    ceiling = '[capabilities]\nallow = []\n'
    (app / "saanru.toml").write_text(app_manifest)
    (helper / "saanru.toml").write_text(helper_manifest + ceiling)
    (leaf / "saanru.toml").write_text('[package]\nname = "leaf"\n')
    (app / "src/main.snru").write_text('mod alias;\nfn main() { println(alias::number()); }\nfn test_number() -> bool { alias::number() == 7 }\n')
    (helper / "src/lib.snru").write_text('mod leaf;\nfn number() -> i64 { leaf::read() }\nfn test_num() -> bool { number() == 7 }\n')
    source = leaf / "src/lib.snru"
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
    (helper / "saanru.toml").write_text(helper_manifest.replace('[dependencies]', 'entry = "src/main.snru"\n[dependencies]') + ceiling)
    assert "main.snru" in run(root, "workspace", "check", status=1)
    (helper / "saanru.toml").write_text(helper_manifest + ceiling)
    (leaf / "saanru.toml").write_text('[package]\nname = "leaf"\n[capabilities]\nrequires = ["files"]\n')
    assert "package `leaf` requires service `files`" in run(app, "check", status=1)
    assert json.loads(run(app, "check", "--json", status=1).splitlines()[0])["code"] == "E_EFFECT"
    (leaf / "saanru.toml").write_text('[package]\nname = "leaf"\n')
    source.write_text('fn read() -> i64 { file_size("missing") }\n')
    for args in [("check",), ("run", "--interp"), ("build",), ("test", "--interp")]:
        error = run(app, *args, status=1)
        assert "package `helper` reaches `files`" in error, error
    run(root, "workspace", "check", status=1)
    (helper / "saanru.toml").write_text(helper_manifest + '[capabilities]\nallow = ["files"]\n')
    run(app, "check")
    (app / "saanru.toml").write_text(app_manifest + '[capabilities]\nallow = ["print"]\n')
    assert "package `app` reaches `files`" in run(app, "check", status=1)
    (app / "saanru.toml").write_text(app_manifest + '[toolchain]\nversion = "9999.0.0"\n')
    assert "requires Saanru 9999.0.0" in run(app, "check", status=1)
    assert json.loads(run(app, "check", "src/main.snru", "--json", status=1).splitlines()[0])["code"] == "E_LOAD"
    # Which compiler the authors of a dependency use is no matter to who uses it.
    pinned = {app: app_manifest, helper: helper_manifest + '[toolchain]\nversion = "9999.0.0"\n'}
    for folder, text in pinned.items():
        (folder / "saanru.toml").write_text(text)
    run(app, "check")
    assert "requires Saanru 9999.0.0" in run(helper, "check", "src/lib.snru", "--lib", status=1)
    (helper / "saanru.toml").write_text(helper_manifest)
    (app / "saanru.toml").write_text(app_manifest + '[toolchain]\nversion = "9999.0.0"\n')
    os.environ.pop("SAANRU_TOOLCHAINS", None)
    assert "requires Saanru 9999.0.0" in run(app, "toolchain", "exec", "version", status=1)
    if os.name == "posix":
        installs = root / "installed compilers"
        os.environ["SAANRU_TOOLCHAINS"] = str(installs)
        installed = installs / "9999.0.0/bin/saanru"
        installed.parent.mkdir(parents=True)
        installed.symlink_to(saanru)
        assert "must report Saanru 9999.0.0" in run(app, "toolchain", "exec", "version", status=1)
        installed.unlink()
        installed.write_text('#!/bin/sh\nif [ "$1" = version ]; then echo "saanru 9999.0.0"; else echo "$2"; exit 2; fi\n')
        installed.chmod(0o755)
        assert run(app / "src", "toolchain", "exec", "run", "two words", status=2).strip() == "two words"
    (app / "saanru.toml").write_text(app_manifest)
    assert run(app / "src", "toolchain", "exec", "version").strip() == f"saanru {version}"
    (root / "saanru.toml").write_text('[workspace]\nmembers = ["app", "./app"]\n')
    assert "duplicate workspace member" in run(root, "workspace", "list", status=1)
    (root / "saanru.toml").write_text('[workspace]\nmembers = ["app", "absent"]\n')
    assert "absent" in run(root, "workspace", "list", status=1)

with tempfile.TemporaryDirectory(prefix="saanru package callbacks ") as tmp:
    root = Path(tmp)
    app, helper = root / "app", root / "helper"
    for p in (app, helper): (p / "src").mkdir(parents=True)
    (app / "saanru.toml").write_text('[package]\nname = "app"\n[dependencies]\nutil = "../helper"\n')
    (helper / "saanru.toml").write_text('[package]\nname = "helper"\n[capabilities]\nallow = []\n')
    (helper / "src/lib.snru").write_text("fn invoke(callback: fn(i64) -> i64) -> i64 { callback(7) }")
    entry = app / "src/main.snru"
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
    (helper / "saanru.toml").write_text('[package]\nname = "helper"\n[capabilities]\nallow = ["files"]\n')
    run(app, "check")

with tempfile.TemporaryDirectory(prefix="saanru own traits ") as tmp:
    # A trait of a package that has the name of one of the library, and a module of the library
    # that only a package mentions.
    root = Path(tmp)
    for folder, manifest, source in [
        ("timers", "", "trait Clock { fn now_ms(&self) -> i64; }\nfn read(c: &dyn Clock) -> i64 { c.now_ms() }\n"
                       "fn twice<T: Clock>(c: &T) -> i64 { c.now_ms() * 2 }\n"),
        ("notes", "", "mod std;\nuse std::services::{MemoryFiles, memory_files};\n"
                      "fn size() -> i64 { let m: MemoryFiles = memory_files(); 3 }\n"),
        ("app", '[dependencies]\ntimers = "../timers"\nnotes = "../notes"\n',
         "mod std;\nmod timers;\nmod notes;\nstruct Fake { t: i64 }\nimpl Clock for Fake { fn now_ms(&self) -> i64 { self.t } }\n"
         "fn main() { let f = Fake { t: 7 }; println(timers::read(&f), timers::twice(&f), notes::size()); }\n")]:
        (root / folder / "src").mkdir(parents=True)
        (root / folder / "saanru.toml").write_text(f'[package]\nname = "{folder}"\n{manifest}')
        (root / folder / "src" / ("main.snru" if folder == "app" else "lib.snru")).write_text(source)
    for how in ([], ["--interp"]):
        assert run(root / "app", "run", *how).strip() == "7 14 3"

with tempfile.TemporaryDirectory(prefix="saanru timed waits ") as tmp:
    # A wait that ends after a time looks at the clock, one for a task does not.
    root = Path(tmp)
    (root / "src").mkdir()
    (root / "saanru.toml").write_text('[package]\nname = "app"\n[capabilities]\nallow = ["print"]\n')
    wait = "mod std;\nfn main() {\n    let t = async { 1 };\n    println(%s);\n}\n"
    entry = root / "src/main.snru"
    entry.write_text(wait % "t.await")
    assert run(root, "run").strip() == "1"
    entry.write_text(wait % "t.await_for(5).is_yes()")
    assert "package `app` reaches `time` in" in run(root, "run", status=1)
    (root / "saanru.toml").unlink()
    assert run(root, "run", "src/main.snru").strip() == "true"
    assert "has the effect `time` through `saanru_task_join_for`" in run(root, "check", "src/main.snru", "--allow-effects", "print", status=1)

with tempfile.TemporaryDirectory(prefix="saanru locked workspace ") as tmp:
    root = Path(tmp).resolve()
    registry = root / "registry"
    os.environ["SAANRU_REGISTRY"] = str(registry)
    (root / "saanru.toml").write_text('[workspace]\nmembers = ["first", "second"]\n')
    for major in (1, 2):
        folder = registry / "meter" / f"{major}.0.0"
        (folder / "src").mkdir(parents=True)
        # The second one was made with another compiler, which its users need not have.
        pin = '[toolchain]\nversion = "9999.0.0"\n' if major == 2 else ""
        (folder / "saanru.toml").write_text(f'[package]\nname = "meter"\nversion = "{major}.0.0"\n{pin}')
        (folder / "src/lib.snru").write_text(f"fn reading() -> i64 {{ {major} }}\n")
    members = []
    for major, name, alias in [(1, "first", "distance"), (2, "second", "measure")]:
        member = root / name
        members.append(member)
        (member / "src").mkdir(parents=True)
        (member / "saanru.toml").write_text(f'[package]\nname = "{name}"\n[dependencies]\n'
                                          f'{alias} = {{ package = "meter", version = "{major}" }}\n')
        (member / "src/main.snru").write_text(f"mod {alias};\nfn main() {{ println({alias}::reading()); }}\n")
    run(root, "workspace", "install", "--offline")
    locks = [(m / "packages.lock").read_bytes() for m in members]
    for major, (m, lock) in enumerate(zip(members, locks), 1):
        assert f'version = "{major}.0.0"'.encode() in lock
        shutil.rmtree(m / ".saanru/packages")
    run(root, "workspace", "install", "--offline")
    run(root, "workspace", "check")
    for major, (m, lock) in enumerate(zip(members, locks), 1):
        assert lock == (m / "packages.lock").read_bytes()
        assert run(m, "run").strip() == str(major)
    # A folder in a variable is meant from where the command is given, not from each member.
    for m in members:
        shutil.rmtree(m / ".saanru/packages")
        (m / "packages.lock").unlink()
    os.environ["SAANRU_REGISTRY"] = "registry"
    run(root, "workspace", "install", "--offline")
    assert locks == [(m / "packages.lock").read_bytes() for m in members]
    os.environ["SAANRU_REGISTRY"] = str(registry)
    # A test that only one member has.
    for m, name in zip(members, ("test_near", "test_far")):
        entry = m / "src/main.snru"
        entry.write_text(entry.read_text() + f"fn {name}() -> bool {{ true }}\n")
    for how in ([], ["--interp"]):
        said = run(root, "workspace", "test", "--filter", "near", *how)
        assert "test test_near ... ok" in said and "far" not in said and "no test" not in said, said
    assert "no test in the workspace matches `middle`" in run(root, "workspace", "test", "--filter", "middle", status=1)
    entry.write_text(entry.read_text() + "fn broken() -> i64 { true }\n")
    assert "E_TYPE_MISMATCH" in run(root, "workspace", "test", "--filter", "near", status=1)
    entry.write_text(entry.read_text().replace("fn broken() -> i64 { true }\n", ""))
    manifest = members[0] / "saanru.toml"
    manifest.write_text(manifest.read_text() + 'more = { package = "meter", version = "2" }\n')
    error = run(root, "workspace", "install", "--offline", status=1)
    assert "meter" in error and all(lock == (m / "packages.lock").read_bytes() for m, lock in zip(members, locks)), error

print("workspace members, offline locks, transitive effects and toolchain pin passed")
