#!/usr/bin/env python3
"""`krait check --watch` must say exactly what `krait check` says, for every
policy and after every kind of change: to the file, to a module it imports, to a
module that was missing, and to krait.toml."""
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import time

KRAIT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/krait")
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
    stage = ".krait/packages/prepared"
    write(stage + "/krait.toml", '[package]\nname="dep"\nversion="1.2.3"\n')
    os.replace(stage, ".krait/packages/dep-1.2.3")


def once(flags):
    r = subprocess.run([KRAIT, "check", "main.kr", "--json", *flags], capture_output=True, text=True)
    return r.returncode, r.stdout, [l for l in r.stderr.splitlines() if not l.startswith("[krait watch]")]


STEPS = [
    ("an import breaks a policy", lambda: write("part.kr", TRAP)),
    ("an import has an effect", lambda: write("part.kr", PRINT)),
    ("an import has an error", lambda: write("part.kr", WRONG)),
    ("a cached caller no longer matches an imported signature", lambda: write("part.kr", "fn half(a: bool) -> i64 { 1 }\nfn top() -> i64 { 9 }\n")),
    ("an import is deleted", lambda: os.remove("part.kr")),
    ("a missing import appears elsewhere", lambda: write("part/mod.kr", TRAP)),
    ("a nearer file replaces it", lambda: write("part.kr", GOOD)),
    ("the file changes", lambda: write("main.kr", MAIN + "fn more(b: i64) -> i64 { 1 / b }\n")),
    ("a source contains invalid UTF-8", lambda: Path("main.kr").write_bytes(b"\xff")),
    ("the file has a syntax error", lambda: write("main.kr", "fn main( {")),
    ("the file is deleted", lambda: os.remove("main.kr")),
    ("the file imports a package", lambda: write("main.kr", "mod dep;\nfn main() { dep::go(); }\n")),
    ("krait.toml names the package", lambda: write("krait.toml", '[package]\nname = "a"\n[dependencies]\ndep = "lib/dep"\n')),
    ("the package changes", lambda: write("lib/dep/src/lib.kr", "fn go() { println(1); }\n")),
    ("a generated crate module is missing", lambda: write("main.kr", "use rust::shop::buy;\nfn main() { buy(); }\n")),
    ("Cargo lists the missing crate", lambda: write("interop/rust/Cargo.toml", '[dependencies]\nshop = "1"\n')),
    ("the generated module appears", lambda: write(".krait/rust/shop/mod.kr", "fn buy() {}\n")),
    ("the project adds a registry dependency", lambda: write("krait.toml", '[package]\nname="a"\n[dependencies]\ndep="1.2.3"\n')),
    ("the package lock appears", lambda: write("packages.lock", 'version=1\n[[package]]\nname="dep"\nversion="1.2.3"\nregistry="local"\nsha256="' + "a" * 64 + '"\n')),
    ("the package seal appears", lambda: write(".krait/packages/dep-1.2.3.sha256", "a" * 64)),
    ("the installed manifest appears", install_manifest),
]


def prepare_aliases():
    module = Path("point_one.kr")
    module.write_text("struct Point { x: i64 }\nfn make() -> Point { Point { x: 1 } }\n")
    Path("point_two.kr").write_bytes(module.read_bytes())
    for name in ("first.kr", "twin.kr"):
        Path(name).symlink_to(module)
    write("main.kr", "mod first; mod twin;\nfn main() { let p: twin::Point = first::make(); }\n")


def split_alias():
    Path("twin.new").symlink_to("point_two.kr")
    os.replace("twin.new", "twin.kr")


def package_alias():
    """A dependency can resolve to an already loaded directory through another symlink."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        for name, value in [("real", "1"), ("other", "true")]:
            src = root / name / "src"
            src.mkdir(parents=True)
            (src / "lib.kr").write_text(f"fn value() -> i64 {{ {value} }}\n")
        (root / "alias").symlink_to("real", target_is_directory=True)
        (root / "krait.toml").write_text('[dependencies]\na="./real"\nb="./alias"\n')
        (root / "main.kr").write_text("mod b;\nfn main() { b::value(); }\n")
        args = [KRAIT, "check", "main.kr", "--json"]
        initial = subprocess.run(args, cwd=root, capture_output=True, text=True)
        assert initial.returncode == 0, initial
        with (root / "log").open("w") as log, (root / "out").open("w") as out:
            p = subprocess.Popen([*args, "--watch", "--max-checks", "2"], cwd=root, stdout=out, stderr=log)
            try:
                end = time.monotonic() + 5
                while "[krait watch] checked" not in (root / "log").read_text():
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
                assert p.wait(timeout=5) == changed.returncode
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
    ("a caller inherits a default and an enclosing name", lambda: write("main.kr", "mod model;\nfn choose() -> bool { true }\nfn main() {}\n")),
    ("an enclosing module changes only a generic default", lambda: write("model/mod.kr", MODEL.replace("= i64", "= bool"))),
    ("the default is restored", lambda: write("model/mod.kr", MODEL)),
    ("an unchanged nested caller now resolves a name in the root", lambda: write("model/mod.kr", MODEL.split("fn choose")[0])),
    ("a nearer declaration returns", lambda: write("model/mod.kr", MODEL)),
    ("the old file-id order reports the worker's error", lambda: write("model/worker.kr", WORKER.replace("v.value", "true"))),
    ("a new module shifts the id of an unchanged erroneous worker", lambda: write("main.kr", "mod model; mod padding;\nfn main() {}\n")),
])


def content_edits():
    """Touches alone must not use up --max-checks. An edit can keep the old size and mtime."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        part = root / "part.kr"
        main = root / "main.kr"
        main.write_text("mod part;\nfn main() { part::value(); }\n")
        good = "fn value() -> i64 { 42 }\n"
        part.write_text(good)
        with (root / "log").open("w") as log, (root / "out").open("w") as out:
            p = subprocess.Popen([KRAIT, "check", "main.kr", "--watch", "--json", "--timings", "--max-checks", "2"],
                                 cwd=root, stdout=out, stderr=log)
            try:
                deadline = time.monotonic() + 10
                while "[krait watch] checked" not in (root / "log").read_text():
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
                assert p.wait(5) == 1, "missed changed bytes having the same length and timestamp"
                once = subprocess.run([KRAIT, "check", "main.kr", "--json"], cwd=root, capture_output=True, text=True)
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
                end = time.monotonic() + 5
                while (root / "log").read_text().count("[krait watch] checked") <= i:
                    if time.monotonic() >= end:
                        raise AssertionError(f"no check after edit {i}")
                    time.sleep(0.005)
                output = (root / "out").read_text()
                assert output[length:] == fresh.stdout, (i, output[length:], fresh.stdout)
                length = len(output)
            assert p.wait(5) == status
        finally:
            if p.poll() is None:
                p.kill()
                p.wait()


def package_entry():
    """With no explicit file, each check resolves the package's current entry afresh."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        manifest = root / "krait.toml"
        main = root / "old.kr"
        new = root / "new.kr"
        main.write_text("mod next;\nfn main() { next::ready(); }\n")
        (root / "next.kr").write_text("fn ready() {}\nfn main() {}\n")
        manifest.write_text('[package]\nentry="old.kr"\n')
        def switch(entry):
            replacement = root / "manifest.new"
            replacement.write_text(f'[package]\nentry="{entry}"\n')
            replacement.replace(manifest)
        edits = [(lambda: None, 0), (lambda: switch("next.kr"), 0), (lambda: switch("new.kr"), 1),
                 (lambda: new.write_text("fn main() {}\n"), 0), (lambda: manifest.unlink(), 2), (lambda: switch("new.kr"), 0)]
        args = [KRAIT, "check", "--json"]
        compare_revisions(root, args, edits)


def nothing_to_watch():
    """A mistake in the command ends it, as it does without `--watch`."""
    with tempfile.TemporaryDirectory() as tmp:
        for args, status, said in [(["nofile.kr"], 1, "cannot read nofile.kr"), ([], 2, "no krait.toml found")]:
            r = subprocess.run([KRAIT, "check", *args, "--watch"], cwd=tmp, capture_output=True, text=True, timeout=10)
            assert r.returncode == status and said in r.stderr, r
        Path(tmp, "krait.toml").write_text('[toolchain]\nversion = "9999.0.0"\n')
        r = subprocess.run([KRAIT, "check", "--watch"], cwd=tmp, capture_output=True, text=True, timeout=10)
        assert r.returncode == 1 and "requires Krait 9999.0.0" in r.stderr, r


def solver_changes():
    """Every revision discovers the solver and retries the current queries."""
    with tempfile.TemporaryDirectory() as tmp:
        root = Path(tmp)
        source = root / "main.kr"
        text = (Path(__file__).resolve().parent / "pass" / "smt_contracts.kr").read_text()
        source.write_text(text)
        def change(answer):
            solver = root / "bin" / "z3"
            solver.parent.mkdir(exist_ok=True)
            solver.write_text("#!/bin/sh\n/bin/cat >/dev/null\necho " + answer + "\n")
            solver.chmod(0o755)
            update = root / "main.new"
            update.write_text(text + "// " + answer + "\n")
            update.replace(source)
        env = dict(os.environ, PATH=str(root / "bin"), KRAIT_SMT="")
        args = [KRAIT, "check", "main.kr", "--json", "--require-proved"]
        compare_revisions(root, args, [(lambda: None, 1), (lambda: change("unsat"), 0),
                                       (lambda: change("unknown"), 1)], env)
        # A name alone is a file as well, which can change.
        change("unsat")
        compare_revisions(root, args, [(lambda: None, 0), (lambda: change("unknown"), 1), (lambda: change("unsat"), 0)],
                          dict(env, KRAIT_SMT="z3"))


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
            write("main.kr", MAIN)
            write("part.kr", GOOD)
            write("padding.kr", "fn pad() {}\n")
            write("model/mod.kr", MODEL)
            write("model/worker.kr", WORKER)
            write("lib/dep/src/lib.kr", "fn go() {}\n")
            log = open("log", "w+")
            out = open("out", "w+")
            p = subprocess.Popen(
                [KRAIT, "check", "main.kr", "--json", "--watch", "--max-checks", str(len(STEPS) + 1), *flags], stdout=out, stderr=log
            )
            said = 0
            last_codes = []
            for i, (what, change) in enumerate([("the start", lambda: None)] + STEPS):
                change()
                end = time.time() + 10
                while True:
                    # Without the last piece: a line may be half written.
                    lines = open("log").read().split("\n")[:-1]
                    done = [l for l in lines if l.startswith("[krait watch] checked")]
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
            if p.wait(10) != code:
                sys.exit(f"FAIL {flags}: watch ended with {p.returncode}, check with {code}")
            os.chdir("/")
    if not {(0, 0), (0, 1), (1, 1), (7, 0)} <= codes:
        sys.exit(f"FAIL: the steps no longer make a difference: {sorted(codes)}")
    print(f"watch: {checks} checks said what `krait check` says")


main()
