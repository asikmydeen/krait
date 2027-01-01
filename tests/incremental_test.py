#!/usr/bin/env python3
"""Check cross-process declaration read reuse against the uncached compiler."""
import json
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp)
    main = project / "main.snru"
    lib = project / "value.snru"
    cache = project / "cache"
    env = {**os.environ, "SAANRU_CACHE": str(cache), "SAANRU_DEBUG": "1"}
    application = """mod value;
use value::first as apply;
fn independent() -> i64 { 8 }
fn produce(n: i64) -> value::Boxed { value::Boxed { value: n } }
fn main() { println(independent(), apply(1), value::identity(2), produce(3).value); }
"""
    module = """struct Boxed<T = i64> { value: T }
fn first(n: i64) -> i64 requires { n >= 0 } { n }
fn second(n: i64) -> i64 { n + 1 }
fn identity<T>(x: T) -> T { x }
"""
    main.write_text(application)
    lib.write_text(module)

    def run(args):
        return subprocess.run([compiler, "check", str(main), "--json", *args], cwd=project, env=env,
                              capture_output=True, text=True, timeout=60)

    def compare(label, status):
        fresh = run([])
        cached = run(["--incremental"])
        assert fresh.returncode == cached.returncode == status, (label, fresh, cached)
        assert fresh.stdout == cached.stdout, (label, fresh.stdout, cached.stdout)
        def diagnostics(result):
            # The loader's debug print includes unordered Rust hash maps.
            return [s for s in result.stderr.splitlines() if not s.startswith(("[loader]", "[incremental]"))]
        assert diagnostics(fresh) == diagnostics(cached), (label, fresh.stderr, cached.stderr)
        match = re.search(r"\[incremental\] reused (\d+) of (\d+)", cached.stderr)
        assert match, (label, cached.stderr)
        return tuple(map(int, match.groups()))

    reused, total = compare("cold", 0)
    assert reused == 0 and total >= 6
    assert compare("fresh process warm", 0) == (total, total)
    directory, = (cache / "saanru-interface-reads-v3").iterdir()
    indexes = list(directory.iterdir())
    names = {line.split("\t")[0] for index in indexes for line in index.read_text().splitlines()[1:]}
    assert {"fn main", "fn value::identity", "fn value::first"} <= names

    for label, entry, source, status in [
            ("retarget import", application.replace("::first as", "::second as"), module, 0),
            ("edit default", application, module.replace("T = i64", "T = bool"), 1),
            ("contract changes", application, module.replace("n >= 0", "n > 0"), 0),
            ("generic body fails after instantiation", application, module.replace("{ x }", "{ missing() }"), 1),
            ("repaired generic", application, module, 0)]:
        main.write_text(entry)
        lib.write_text(source)
        used, count = compare(label, status)
        assert 0 < used < count, (label, used, count)
        assert compare(label + " warm", status) == (count, count)

    indexes = list(directory.iterdir())
    for damage in [lambda _: b"not an index", lambda body: body[:-5], lambda _: b"f" * 65 + b"\ncorrupt"]:
        for index in indexes:
            index.write_bytes(damage(index.read_bytes()))
        assert compare("corruption falls back", 0) == (0, total)
        assert compare("corruption repaired", 0) == (total, total)
    for index in indexes:
        index.unlink()
    assert compare("missing files fall back", 0) == (0, total)
    before = {i: i.stat().st_ino for i in directory.iterdir()}
    main.write_text(application.replace("{ 8 }", "{ 9 }"))
    compare("edit one declaration", 0)
    changed = [i for i in before if i.stat().st_ino != before[i]]
    assert 0 < len(changed) < len(before), changed

    main.write_text("mod std;\n" + application.replace("println(independent()", "let mut nums = std::vec::new(1, 0); nums.push(5); println(nums.get(0), independent()"))
    used, count = compare("library reachability", 0)
    assert count > total and used < count
    assert compare("library methods warm", 0) == (count, count)
    main.write_text(main.read_text().replace("nums.get(0)", "nums.missing_method()"))
    compare("library method diagnostic", 1)
    # Thread eligibility can depend on a closure of the same type in an uncalled function.
    closures = """fn unused(x: i64) { let f = || { let value = x; }; }
fn sender() { let f = || { println(1); }; let t = spawn(f); join(t); }
fn main() { sender(); }
"""
    main.write_text(closures)
    compare("sendable closure", 0)
    main.write_text(closures.replace("x: i64", "x: Buffer<i64>"))
    compare("signature changes unrelated closure eligibility", 1)
    diagnostic, = [json.loads(line) for line in run(["--incremental"]).stdout.splitlines()]
    assert (diagnostic["code"], diagnostic["line"], diagnostic["col"]) == ("E_THREAD", 2, 56), diagnostic
    main.write_text(closures)
    compare("restored closure eligibility", 0)

print("incremental check matches fresh diagnostics")

# Type size doubles while the source grows by one binding.
with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp)
    src = project / "tuple.snru"
    for depth, status in ((9, 0), (18, 1)):
        bindings = [f"let x{i} = (x{i-1}, x{i-1});" for i in range(1, depth + 1)]
        src.write_text("fn main() { let x0: i64 = 1;\n" + "\n".join(bindings) + "\n}\n")
        r = subprocess.run([compiler, "check", str(src), "--json"], cwd=project, env={**os.environ, "SAANRU_CACHE": str(project / "cache")},
                           capture_output=True, text=True, timeout=30)
        assert r.returncode == status, (depth, r)
        if status:
            assert "inferred tuple type exceeds 16384 type nodes" in r.stdout, r.stdout
print("nested tuple inference stays bounded")
