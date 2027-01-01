#!/usr/bin/env python3
"""Crates in a project: how they are installed, linked, and what their modules can do. All of
them are local, so there is no network."""
from concurrent.futures import ThreadPoolExecutor
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile

SAANRU = str(Path(sys.argv[1] if len(sys.argv) > 1 else "target/release/saanru").resolve())
ROOT = Path(__file__).resolve().parents[1]


def run(cwd, *args, success=True):
    result = subprocess.run(args, cwd=cwd, text=True, capture_output=True, timeout=120,
                            env={**os.environ, "CARGO_NET_OFFLINE": "true"})
    if success != (result.returncode == 0):
        raise AssertionError(f"{args!r} returned {result.returncode}\n{result.stdout}{result.stderr}")
    return result


def test(tmp):
    dep = tmp / "math crate"
    (dep / "src").mkdir(parents=True)
    (dep / "Cargo.toml").write_text('[package]\nname = "test-math"\nversion = "1.0.0"\nedition = "2021"\n')
    lib = dep / "src/lib.rs"
    lib.write_text("pub mod calc { pub fn twice(n: i64) -> i64 { n * 2 } }\n"
                   "pub fn identical<T>(x: T) -> T { x }\n")
    app = tmp / "with rust"
    run(tmp, SAANRU, "new", str(app))
    src = app / "src"
    # Install from a subdirectory. Local paths are relative to that caller.
    spec = os.path.relpath(dep, src)
    run(src, SAANRU, "install", "rust", spec)
    bridge = app / "interop/rust"
    manifest, lock = bridge / "Cargo.toml", bridge / "Cargo.lock"
    assert "test-math" in manifest.read_text() and "test-math" in lock.read_text()
    adapter = bridge / "src/lib.rs"
    adapter.write_text('#[no_mangle]\npub extern "C" fn user_answer() -> i64 { test_math::calc::twice(21) }\n')
    saved = [p.read_bytes() for p in [manifest, lock, adapter]]
    run(src, SAANRU, "install", "rust", spec)
    run(src, SAANRU, "install", "rust")
    run(src, SAANRU, "install", "rust", "missing-saanru-fixture@=0.0.1", success=False)
    assert [p.read_bytes() for p in [manifest, lock, adapter]] == saved

    bindings = (
        "extern rust fn twice(n: i64) -> i64 = test_math::calc::twice;\n"
        "extern rust fn identity(n: bool) -> bool = test_math::identical;\n"
        "extern fn user_answer() -> i64;\n"
    )
    (src / "main.snru").write_text(bindings + 'fn main() { println(twice(10), identity(true), user_answer()); }\n'
                                + 'fn test_rust() { assert(twice(21) == user_answer(), "twice"); }\n')
    exe = tmp / "from rust"
    want = "20 true 42\n"
    assert run(tmp, SAANRU, "run", str(src / "main.snru")).stdout == want
    assert "1 test(s), 0 failed" in run(app, SAANRU, "test").stdout
    run(app, SAANRU, "build", "-o", str(exe))
    assert run(tmp, str(exe)).stdout == want
    library = src / "library.snru"
    # Builtin names like min are qualified internally. Library roots are the
    # actual exports, so neither the entry nor a test requires its foreign runtime.
    library.write_text("mod std;\nextern fn user_answer() -> i64;\nfn min() -> i64 { user_answer() }\n"
                       "extern rust fn unused() -> i64 = missing::unused;\nfn main() { println(unused()); }\n"
                       'fn test_unused() { let r = std::py::call("unused", "unused", "[]"); }\n')
    run(app, SAANRU, "build", "--lib", str(library), "-o", str(tmp / "answers"))
    assert run(tmp, sys.executable, "-B", "-c", "import answers; print(answers.min())").stdout == "42\n"
    interpreted = run(app, SAANRU, "run", "--interp", success=False)
    assert interpreted.returncode == 2

    # Cargo sees changed dependencies on a later native run. Entries with
    # different bindings can also build and link against the same Cargo project.
    lib.write_text(lib.read_text().replace("n * 2", "n * 3"))
    second = src / "second.snru"
    second.write_text("extern rust fn id(n: u64) -> u64 = test_math::identical;\n"
                      "fn main() { println(id(17)); }\n")
    with ThreadPoolExecutor(max_workers=2) as pool:
        one = pool.submit(run, app, SAANRU, "run")
        two = pool.submit(run, app, SAANRU, "run", str(second))
        assert one.result().stdout == "30 true 63\n"
        assert two.result().stdout == "17\n"

    wrong = src / "wrong.snru"
    wrong.write_text("extern rust fn missing(n: i64) -> i64 = test_math::unknown;\n"
                     "fn main() { println(missing(1)); }\n")
    error = run(app, SAANRU, "build", str(wrong), success=False)
    assert "unknown" in error.stderr and "cargo rustc" in error.stderr


def existing_exports(tmp):
    app = tmp / "rust exports"
    run(tmp, SAANRU, "new", str(app))
    run(app, SAANRU, "install", "rust", str(ROOT / "examples/rustlib"))
    # Default Cargo libraries can also publish C symbols without requesting a staticlib.
    dep = tmp / "c exports"
    (dep / "src").mkdir(parents=True)
    (dep / "Cargo.toml").write_text('[package]\nname = "exports"\nversion = "1.0.0"\nedition = "2021"\n')
    (dep / "src/lib.rs").write_text('#[no_mangle] pub extern "C" fn c_answer() -> i64 { 42 }\n')
    run(app, SAANRU, "install", "rust", str(dep))
    main = app / "src/main.snru"
    fixture = (ROOT / "tests/native/rustlib.snru").read_text()
    main.write_text("extern fn c_answer() -> i64;\n" + fixture.replace("fn main() {", "fn main() { println(c_answer());"))
    assert run(app, SAANRU, "run").stdout == "42\n" + (ROOT / "tests/native/rustlib.out").read_text()
    main.write_text("extern rust fn add(a:i64,b:i64)->i64 = saanru_rustlib::saanru_rust_add;\n"
                    "fn main() { println(add(5, 6)); }\n")
    assert run(app, SAANRU, "run").stdout == "11\n"
    editable = tmp / "editable staticlib"
    (editable / "src").mkdir(parents=True)
    fixture = ROOT / "examples/rustlib"
    (editable / "Cargo.toml").write_bytes((fixture / "Cargo.toml").read_bytes())
    lib = editable / "src/lib.rs"
    lib.write_bytes((fixture / "src/lib.rs").read_bytes())
    run(app, SAANRU, "install", "rust", str(editable))
    assert run(app, SAANRU, "run").stdout == "11\n"
    lib.write_text(lib.read_text().replace("a + b", "a + b + 1"))
    assert run(app, SAANRU, "run").stdout == "12\n"

    package = dep / "Cargo.toml"
    ordinary = package.read_text()
    main.write_text("extern rust fn typed()->i64 = exports::c_answer;\nextern fn c_answer()->i64;\n"
                    "fn main() { println(typed(), c_answer()); }\n")
    package.write_text(ordinary + '\n[lib]\ncrate-type = ["cdylib"]\n')
    assert run(app, SAANRU, "run").stdout == "42 42\n"
    package.write_text(ordinary + '\n[lib]\ncrate-type = ["dylib"]\n')
    failure = run(app, SAANRU, "run", success=False)
    assert 'add "rlib" to the dependency' in failure.stderr
    # An unused dylib-only installation must not block other C exports.
    main.write_text("extern fn saanru_rust_add(a:i64,b:i64)->i64;\nfn main() { println(saanru_rust_add(1, 2)); }\n")
    assert run(app, SAANRU, "run").stdout == "4\n"

    binary = tmp / "binary only"
    (binary / "src").mkdir(parents=True)
    (binary / "Cargo.toml").write_text('[package]\nname = "only-bin"\nversion = "1.0.0"\nedition = "2021"\n')
    (binary / "src/main.rs").write_text("fn main() {}\n")
    saved = [(app / "interop/rust" / name).read_bytes() for name in ["Cargo.toml", "Cargo.lock"]]
    failed = run(app, SAANRU, "install", "rust", str(binary), success=False)
    assert "only-bin" in failed.stderr and "no library target" in failed.stderr
    assert [(app / "interop/rust" / name).read_bytes() for name in ["Cargo.toml", "Cargo.lock"]] == saved


def modules(tmp):
    """`use rust::crate;` without any declaration, for each kind of thing that a crate has."""
    crates = ROOT / "tests/crates"
    app = tmp / "with modules"
    run(tmp, SAANRU, "new", str(app))
    run(app, SAANRU, "install", "rust", str(crates / "shop"))
    # It uses tokio, which the project does not name.
    run(app, SAANRU, "install", "rust", str(crates / "clock"))
    main = app / "src/main.snru"
    program = (crates / "shop.snru").read_text()
    main.write_text(program)
    want = (crates / "shop.out").read_text()
    assert run(app, SAANRU, "run").stdout == want, "the first run"
    assert run(app, SAANRU, "run").stdout == want, "the cached run"

    module = app / ".saanru/rust/corner_shop/mod.snru"
    text = module.read_text()
    for line in ["/// A shop and what is in it.", "extern rust type Shop = corner_shop::Shop;", "const MOST: u32 = 1000;",
                 "    extern rust fn with(self, what: str) -> Shop = corner_shop::Shop::with;", "    Large(u16),",
                 "    extern rust fn later(&self, n: i32) -> String { corner_shop::Shop::later(self, n).await }",
                 "//   Shop::raw: it is `unsafe`", "//   Countdown::visit: rustc refuses it as it would be here",
                 "//   forever: `&str, which it keeps for good` as `text`"]:
        assert line in text.splitlines(), line
    assert "fn old(" not in text and "fn visit(" not in text
    formatted = run(app, SAANRU, "fmt", str(module)).stdout
    assert formatted == text
    assert not [l for l in run(app, SAANRU, "check").stdout.splitlines() if "error" in l]
    audit = run(app, SAANRU, "audit").stdout
    assert "corner_shop::Shop::take" in audit and "may stop: rust" in audit, audit

    # What is no longer there is gone from the project too.
    shutil.rmtree(app / ".saanru")
    missing = run(app, SAANRU, "check", success=False)
    assert "cannot find the crate `clock`: run `saanru install`" in missing.stderr
    main.write_text("use rust::nothing::x;\n" + program)
    assert "cannot find the crate `nothing`: run `saanru install rust nothing`" in run(app, SAANRU, "check", success=False).stderr
    main.write_text(program)
    run(app, SAANRU, "install")
    assert module.read_text() == text and run(app, SAANRU, "run").stdout == want

    # A crate that cannot be described keeps nothing else from its module.
    main.write_text("use rust::corner_shop::{Shop, Sise};\nfn main() { println(Shop::new(1)); }\n")
    wrong = run(app, SAANRU, "check", success=False).stderr
    assert "unresolved import `rust::corner_shop::Sise`; did you mean `rust::corner_shop::Size`?" in wrong, wrong


if __name__ == "__main__":
    with tempfile.TemporaryDirectory(prefix="saanru rust packages ") as tmp:
        os.environ["CARGO_HOME"] = str(Path(tmp) / "cargo-home")
        os.environ["SAANRU_CACHE"] = str(Path(tmp) / "saanru-cache")
        test(Path(tmp))
        existing_exports(Path(tmp))
        modules(Path(tmp))
    print("Cargo package interop passed")
