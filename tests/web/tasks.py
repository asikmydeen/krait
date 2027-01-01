#!/usr/bin/env python3
"""Programs with tasks in a page do the same as native ones: output, errors and exit status.

They run in Node.js, whose host is that of a page, `runtime/web.js`. What uses threads is refused, and
listed with the message. `tests/web/tasks/` has what only a page can get wrong: the ends of its stacks.

usage: python3 tests/web/tasks.py [SAANRU]
"""
import sys
import subprocess
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import node
from node import ROOT


def one(saanru, source, tmp):
    """What the program does differently, if anything, and why it was refused."""
    out = Path(tmp) / source.stem
    module, why = node.build(saanru, source, out)
    if why:
        return ("refused" if "not available on the web" in why else "FAIL"), why
    native = out / "native"
    p = subprocess.run([saanru, "build", source, "-o", native], capture_output=True, text=True)
    if p.returncode:
        return "FAIL", p.stderr
    p = subprocess.run([native], capture_output=True, text=True, timeout=120)
    want, got = (p.returncode, p.stdout, p.stderr), node.run(module)
    if got == want:
        return "same", ""
    shown = lambda x: f"status {x[0]}\n{x[1][-1500:]}{x[2][-1500:]}"
    return "FAIL", f"native:\n{shown(want)}\nweb:\n{shown(got)}"


def as_cpp(saanru, tmp):
    """What is generated for the web is valid C++ too, since a program with an `attempt` is compiled as that."""
    bad = []
    for source in [ROOT / "tests/pass/return_cleanup.snru", ROOT / "tests/web/returns.snru"]:
        p = subprocess.run([saanru, "build", source, "--target", "web", "-o", Path(tmp) / ("cpp_" + source.stem), "--cc-flags",
                            "-x c++ -std=gnu++20 -nostdinc++ -fno-rtti -w -Wno-address-of-temporary -Wno-c++11-narrowing"], capture_output=True, text=True)
        if p.returncode: bad.append(f"{source.name} as C++: {p.stderr[:1500]}")
    return bad


def main():
    saanru = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/saanru").resolve()
    if node.missing():
        print(f"skipped: needs {node.missing()}")
        return 0
    cases = [*ROOT.glob("tests/pass/task_*.snru"), *ROOT.glob("tests/runtime_fail/task_*.snru"), *ROOT.glob("tests/runtime_fail/deadlock_*.snru"),
             *ROOT.glob("tests/web/tasks/*.snru")]
    cases = sorted(c.relative_to(ROOT) for c in cases)
    seen = {}
    with tempfile.TemporaryDirectory() as tmp, ThreadPoolExecutor(6) as pool:
        for case, (what, text) in zip(cases, pool.map(lambda c: one(saanru, c, tmp), cases)):
            seen[what] = seen.get(what, 0) + 1
            if what != "same":
                print(f"{what}: {case}: {text}")
        module, why = node.build(saanru, ROOT / "tests/web/host.snru", Path(tmp) / "host")
        status, out, err = (1, "", why) if why else node.run(module, script=ROOT / "tests/web/host.mjs")
        if status:
            print(f"FAIL: tests/web/host.mjs: {out}{err}")
            seen["FAIL"] = seen.get("FAIL", 0) + 1
        for text in as_cpp(saanru, tmp):
            print(f"FAIL: {text}")
            seen["FAIL"] = seen.get("FAIL", 0) + 1
    print(f"tasks on the web: {len(cases)} programs; {seen}")
    return 1 if seen.get("FAIL") or not seen.get("same") else 0


if __name__ == "__main__":
    sys.exit(main())
