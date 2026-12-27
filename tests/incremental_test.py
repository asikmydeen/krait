#!/usr/bin/env python3
"""Check cross-process declaration read reuse against the uncached compiler."""
import os
import re
from pathlib import Path
import subprocess
import sys
import tempfile

compiler = str(Path(sys.argv[1]).resolve())
with tempfile.TemporaryDirectory() as tmp:
    project = Path(tmp)
    main = project / "main.kr"
    lib = project / "value.kr"
    cache = project / "cache"
    env = {**os.environ, "KRAIT_CACHE": str(cache), "KRAIT_DEBUG": "1"}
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
    index, = (cache / "krait-interface-reads-v2").iterdir()
    names = {line.split("\t")[0] for line in index.read_text().splitlines()[1:]}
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

    for content in [b"not an index", index.read_bytes()[:-5], b"f" * 65 + b"\ncorrupt"]:
        index.write_bytes(content)
        assert compare("corruption falls back", 0) == (0, total)
        assert compare("corruption repaired", 0) == (total, total)
    index.unlink()
    assert compare("missing file falls back", 0) == (0, total)

    main.write_text("mod std;\n" + application.replace("println(independent()", "let mut nums = std::vec::new(1, 0); nums.push(5); println(nums.get(0), independent()"))
    used, count = compare("library reachability", 0)
    assert count > total and used < count
    assert compare("library methods warm", 0) == (count, count)
    main.write_text(main.read_text().replace("nums.get(0)", "nums.missing_method()"))
    compare("library method diagnostic", 1)
print("incremental check matches fresh diagnostics")
