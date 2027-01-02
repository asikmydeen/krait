#!/usr/bin/env python3
"""`saanru check --watch` must say exactly what `saanru check` says, for every
policy and after every kind of change: to the file, to a module it imports, to a
module that was missing, and to saanru.toml."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

SAANRU = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/saanru")
POLICIES = [
    [],
    ["--no-traps"],
    ["--allow-effects", "none"],
    ["--require-proved"],
    ["--require-contracts"],
    ["--no-traps", "--allow-effects", "none", "--require-proved", "--require-contracts"],
]
MAIN = "mod part;\nfn half(a: i64) -> i64 ensures { result <= part::top() } { part::half(a) }\nfn main() { let x = half(8); }\n"
GOOD = "fn half(a: i64) -> i64 { a / 2 }\nfn top() -> i64 { 9 }\n"
TRAP = "fn half(a: i64) -> i64 { 2 / a }\nfn top() -> i64 { 9 }\n"
PRINT = "fn half(a: i64) -> i64 { println(a); a / 2 }\nfn top() -> i64 { 9 }\n"
WRONG = "fn half(a: i64) -> i64 { true }\nfn top() -> i64 { 9 }\n"


def write(path, text):
    # As editors do it, so the watcher never reads half a file.
    os.makedirs(os.path.dirname(path) or ".", exist_ok=True)
    with open(path + ".new", "w") as f:
        f.write(text)
    os.replace(path + ".new", path)


def install_manifest():
    # The directory and manifest are one publication, as a package install would make them.
    stage = ".saanru/packages/prepared"
    write(stage + "/saanru.toml", '[package]\nname="dep"\nversion="1.2.3"\n')
    os.replace(stage, ".saanru/packages/dep-1.2.3")


def once(flags):
    r = subprocess.run([SAANRU, "check", "main.snru", "--json", *flags], capture_output=True, text=True)
    return r.returncode, r.stdout, [l for l in r.stderr.splitlines() if not l.startswith("[saanru watch]")]


STEPS = [
    ("an import breaks a policy", lambda: write("part.snru", TRAP)),
    ("an import has an effect", lambda: write("part.snru", PRINT)),
    ("an import has an error", lambda: write("part.snru", WRONG)),
    ("a cached caller no longer matches an imported signature", lambda: write("part.snru", "fn half(a: bool) -> i64 { 1 }\nfn top() -> i64 { 9 }\n")),
    ("an import is deleted", lambda: os.remove("part.snru")),
    ("a missing import appears elsewhere", lambda: write("part/mod.snru", TRAP)),
    ("a nearer file replaces it", lambda: write("part.snru", GOOD)),
    ("the file changes", lambda: write("main.snru", MAIN + "fn more(b: i64) -> i64 { 1 / b }\n")),
    ("a source contains invalid UTF-8", lambda: Path("main.snru").write_bytes(b"\xff")),
    ("the file has a syntax error", lambda: write("main.snru", "fn main( {")),
    ("the file is deleted", lambda: os.remove("main.snru")),
    ("the file imports a package", lambda: write("main.snru", "mod dep;\nfn main() { dep::go(); }\n")),
    ("saanru.toml names the package", lambda: write("saanru.toml", '[package]\nname = "a"\n[dependencies]\ndep = "lib/dep"\n')),
    ("the package changes", lambda: write("lib/dep/src/lib.snru", "fn go() { println(1); }\n")),
    ("a generated crate module is missing", lambda: write("main.snru", "use rust::shop::buy;\nfn main() { buy(); }\n")),
    ("Cargo lists the missing crate", lambda: write("interop/rust/Cargo.toml", '[dependencies]\nshop = "1"\n')),
    ("the generated module appears", lambda: write(".saanru/rust/shop/mod.snru", "fn buy() {}\n")),
    ("the project adds a registry dependency", lambda: write("saanru.toml", '[package]\nname="a"\n[dependencies]\ndep="1.2.3"\n')),
    ("the package lock appears", lambda: write("packages.lock", 'version=2\n[[package]]\nname="dep"\nversion="1.2.3"\nregistry="local"\nsha256="' + "a" * 64 + '"\n')),
    ("the package seal appears", lambda: write(".saanru/packages/dep-1.2.3.sha256", "a" * 64)),
    ("the installed manifest appears", install_manifest),
]


def prepare_aliases():
    module = Path("point_one.snru")
    module.write_text("struct Point { x: i64 }\nfn make() -> Point { Point { x: 1 } }\n")
    Path("point_two.snru").write_bytes(module.read_bytes())
    for name in ("first.snru", "twin.snru"):
        Path(name).symlink_to(module)
    write("main.snru", "mod first; mod twin;\nfn main() { let p: twin::Point = first::make(); }\n")


def split_alias():
    Path("twin.new").symlink_to("point_two.snru")
    os.replace("twin.new", "twin.snru")


def package_alias():
    """A dependency can resolve to an already loaded directory through another symlink."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name, value in [("real", "1"), ("other", "true")]:
            src = root / name / "src"
            src.mkdir(parents=True)
            (src / "lib.snru").write_text(f"fn value() -> i64 {{ {value} }}\n")
        (root / "alias").symlink_to("real", target_is_directory=True)
        (root / "saanru.toml").write_text('[dependencies]\na="./real"\nb="./alias"\n')
        (root / "main.snru").write_text("mod b;\nfn main() { b::value(); }\n")
        args = [SAANRU, "check", "main.snru", "--json"]
        initial = subprocess.run(args, cwd=root, capture_output=True, text=True)
        assert initial.returncode == 0, initial
        with (root / "log").open("w") as log, (root / "out").open("w") as out:
            p = subprocess.Popen([*args, "--watch", "--max-checks", "2"], cwd=root, stdout=out, stderr=log)
            try:
                end = time.monotonic() + 60
                while "[saanru watch] checked" not in (root / "log").read_text():
                    if time.monotonic() >= end:
                        raise AssertionError("no initial result for package aliases")
                    time.sleep(0.005)
                (root / "real" / "notes.txt").write_text("unrelated")
                time.sleep(0.12)
                assert p.poll() is None, "unrelated directory entry counted as a source change"
                replacement = root / "new"
                replacement.symlink_to("other", target_is_directory=True)
                replacement.replace(root / "alias")
                changed = subprocess.run(args, cwd=root, capture_output=True, text=True)
                assert changed.returncode == 1 and "bool" in changed.stdout, changed
                assert p.wait(timeout=60) == changed.returncode
                assert (root / "out").read_text() == initial.stdout + changed.stdout
            finally:
                if p.poll() is None:
                    p.kill()
                    p.wait()


if os.name == "posix":
    STEPS.extend([
        ("two module names share one file", prepare_aliases),
        ("a symlink changes target with identical contents", split_alias),
    ])


MODEL = "mod worker;\nstruct Tagged<T = i64> { value: T }\nfn choose() -> i64 { 1 }\n"
WORKER = "fn value(v: Tagged) -> i64 { v.value }\nfn selected() -> i64 { choose() }\n"
STEPS.extend([
    ("a caller inherits a default and an enclosing name", lambda: write("main.snru", "mod model;\nfn choose() -> bool { true }\nfn main() {}\n")),
    ("an enclosing module changes only a generic default", lambda: write("model/mod.snru", MODEL.replace("= i64", "= bool"))),
    ("the default is restored", lambda: write("model/mod.snru", MODEL)),
    ("an unchanged nested caller now resolves a name in the root", lambda: write("model/mod.snru", MODEL.split("fn choose")[0])),
    ("a nearer declaration returns", lambda: write("model/mod.snru", MODEL)),
    ("the old file-id order reports the worker's error", lambda: write("model/worker.snru", WORKER.replace("v.value", "true"))),
    ("a new module shifts the id of an unchanged erroneous worker", lambda: write("main.snru", "mod model; mod padding;\nfn main() {}\n")),
])


def content_edits():
    """Touches alone must not use up --max-checks. An edit can keep the old size and mtime."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        part = root / "part.snru"
        main = root / "main.snru"
        main.write_text("mod part;\nfn main() { part::value(); }\n")
        good = "fn value() -> i64 { 42 }\n"
        part.write_text(good)
        with (root / "log").open("w") as log, (root / "out").open("w") as out:
            p = subprocess.Popen([SAANRU, "check", "main.snru", "--watch", "--json", "--timings", "--max-checks", "2"],
                                 cwd=root, stdout=out, stderr=log)
            try:
                deadline = time.monotonic() + 60
                while "[saanru watch] checked" not in (root / "log").read_text():
                    if time.monotonic() >= deadline:
                        raise AssertionError("no initial watch result")
                    time.sleep(0.005)
                before = part.stat()
                update = root / "part.new"
                update.write_text(good)
                os.utime(update, ns=(before.st_atime_ns, before.st_mtime_ns + 2000000000))
                update.replace(part)
                time.sleep(0.12)
                assert p.poll() is None, "a save with unchanged contents counted as an edit"

                saved = part.stat()
                update.write_text(good.replace("42", "xx"))
                os.utime(update, ns=(saved.st_atime_ns, saved.st_mtime_ns))
                update.replace(part)
                assert p.wait(60) == 1, "missed changed bytes having the same length and timestamp"
                once = subprocess.run([SAANRU, "check", "main.snru", "--json"], cwd=root, capture_output=True, text=True)
                assert once.returncode == 1
                actual = (root / "out").read_text().splitlines(keepends=True)
                assert "".join(actual[1:]) == once.stdout, "same-stamp edit disagrees with a fresh check"
                records = [json.loads(line) for line in (root / "log").read_text().splitlines() if line.startswith("{")]
                assert len(records) == 2, records
                for record in records:
                    assert record["event"] == "timings" and record["unit"] == "ms", record
                    assert set(record["stages"]) == {"load_resolve", "desugar_mono", "check_draft", "check_prove"}, record
                    assert all(0 <= ms <= record["total"] for ms in record["stages"].values()), record
            finally:
                if p.poll() is None:
                    p.kill()
                    p.wait()


def compare_revisions(root, args, edits, env=None):
    with (root / "log").open("w") as log, (root / "out").open("w") as out:
        p = subprocess.Popen([*args, "--watch", "--max-checks", str(len(edits))], cwd=root, stdout=out, stderr=log, env=env)
        try:
            length = 0
            for i, (edit, status) in enumerate(edits):
                edit()
                fresh = subprocess.run(args, cwd=root, capture_output=True, text=True, env=env)
                assert fresh.returncode == status, fresh
                end = time.monotonic() + 60
                while (root / "log").read_text().count("[saanru watch] checked") <= i:
                    if time.monotonic() >= end:
                        raise AssertionError(f"no check after edit {i}")
                    time.sleep(0.005)
                output = (root / "out").read_text()
                assert output[length:] == fresh.stdout, (i, output[length:], fresh.stdout)
                length = len(output)
            assert p.wait(60) == status
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()


def package_entry():
    """With no explicit file, each check resolves the package's current entry afresh."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        manifest = root / "saanru.toml"
        main = root / "old.snru"
        new = root / "new.snru"
        main.write_text("mod next;\nfn main() { next::ready(); }\n")
        (root / "next.snru").write_text("fn ready() {}\nfn main() {}\n")
        manifest.write_text('[package]\nentry="old.snru"\n')
        def switch(entry):
            replacement = root / "manifest.new"
            replacement.write_text(f'[package]\nentry="{entry}"\n')
            replacement.replace(manifest)
        edits = [(lambda: None, 0), (lambda: switch("next.snru"), 0), (lambda: switch("new.snru"), 1),
                 (lambda: new.write_text("fn main() {}\n"), 0), (lambda: manifest.unlink(), 2), (lambda: switch("new.snru"), 0)]
        args = [SAANRU, "check", "--json"]
        compare_revisions(root, args, edits)


def nothing_to_watch():
    """A mistake in the command ends it, as it does without `--watch`."""
    with tempfile.TemporaryDirectory() as tmp:
        for args, status, said in [(["nofile.snru"], 1, "cannot read nofile.snru"), ([], 2, "no saanru.toml found")]:
            r = subprocess.run([SAANRU, "check", *args, "--watch"], cwd=tmp, capture_output=True, text=True, timeout=120)
            assert r.returncode == status and said in r.stderr, r
        Path(tmp, "saanru.toml").write_text('[toolchain]\nversion = "9999.0.0"\n')
        r = subprocess.run([SAANRU, "check", "--watch"], cwd=tmp, capture_output=True, text=True, timeout=120)
        assert r.returncode == 1 and "requires Saanru 9999.0.0" in r.stderr, r


def solver_changes():
    """Every revision discovers the solver and retries the current queries."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        source = root / "main.snru"
        text = (Path(__file__).resolve().parent / "pass" / "smt_contracts.snru").read_text()
        source.write_text(text)
        def change(answer):
            solver = root / "bin" / "z3"
            solver.parent.mkdir(exist_ok=True)
            solver.write_text("#!/bin/sh\n/bin/cat >/dev/null\necho " + answer + "\n")
            solver.chmod(0o755)
            update = root / "main.new"
            update.write_text(text + "// " + answer + "\n")
            update.replace(source)
        env = dict(os.environ, PATH=str(root / "bin"), SAANRU_SMT="")
        args = [SAANRU, "check", "main.snru", "--json", "--require-proved"]
        compare_revisions(root, args, [(lambda: None, 1), (lambda: change("unsat"), 0),
                                       (lambda: change("unknown"), 1)], env)
        # A name alone is a file as well, which can change.
        change("unsat")
        compare_revisions(root, args, [(lambda: None, 0), (lambda: change("unknown"), 1), (lambda: change("unsat"), 0)],
                          dict(env, SAANRU_SMT="z3"))


def main():
    content_edits()
    package_entry()
    nothing_to_watch()
    if os.name == "posix":
        package_alias()
        solver_changes()
    checks = 0
    codes = set()
    for flags in POLICIES:
        with tempfile.TemporaryDirectory() as tmp:
            os.chdir(tmp)
            write("main.snru", MAIN)
            write("part.snru", GOOD)
            write("padding.snru", "fn pad() {}\n")
            write("model/mod.snru", MODEL)
            write("model/worker.snru", WORKER)
            write("lib/dep/src/lib.snru", "fn go() {}\n")
            log = open("log", "w+")
            out = open("out", "w+")
            p = subprocess.Popen(
                [SAANRU, "check", "main.snru", "--json", "--watch", "--max-checks", str(len(STEPS) + 1), *flags], stdout=out, stderr=log
            )
            said = 0
            last_codes = []
            for i, (what, change) in enumerate([("the start", lambda: None)] + STEPS):
                change()
                end = time.time() + 60
                while True:
                    # Without the last piece: a line may be half written.
                    lines = open("log").read().split("\n")[:-1]
                    done = [l for l in lines if l.startswith("[saanru watch] checked")]
                    if len(done) > i:
                        break
                    if time.time() > end:
                        p.kill()
                        sys.exit(f"FAIL {flags}: nothing was checked after: {what}")
                    time.sleep(0.005)
                code, want, _ = once(flags)
                text = open("out").read()
                got, said = text[said:], len(text)
                ok = done[i].endswith("(ok)")
                if got != want or ok != (code == 0):
                    p.kill()
                    sys.exit(f"FAIL {flags}, {what}: exit {code}\n--- check\n{want}--- watch ({done[i]})\n{got}")
                for line in got.splitlines():
                    json.loads(line)
                last_codes.append(code)
                codes.add((i, code))
                checks += 1
            if not flags:
                assert last_codes[-7:] == [0, 1, 0, 1, 0, 1, 1], last_codes[-7:]
            if p.wait(60) != code:
                sys.exit(f"FAIL {flags}: watch ended with {p.returncode}, check with {code}")
            os.chdir("/")
    if not {(0, 0), (0, 1), (1, 1), (7, 0)} <= codes:
        sys.exit(f"FAIL: the steps no longer make a difference: {sorted(codes)}")
    print(f"watch: {checks} checks said what `saanru check` says")


main()
