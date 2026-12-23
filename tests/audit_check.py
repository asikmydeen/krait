#!/usr/bin/env python3
"""Checks `krait audit` against what programs do.

Every runtime error a program stops with must be among the places the audit
lists, so a program it lists nothing for cannot stop. Runs the programs of
tests/runtime_fail, tests/pass and tests/main; with arguments, those files.
"""
import json
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
BIN = ROOT / "target/release/krait"
KINDS = {
    "E_RUNTIME_BOUNDS": "bounds", "E_RUNTIME_OVERFLOW": "overflow", "E_RUNTIME_DIV_ZERO": "division by zero",
    "E_RUNTIME_CONTRACT": "contract", "E_RUNTIME_STACK": "stack", "E_RUNTIME_TYPE": "type",
    "E_RUNTIME_UNSUPPORTED": "unsupported",
}


def lines(args):
    r = subprocess.run([str(BIN), *args], cwd=ROOT, capture_output=True, stdin=subprocess.DEVNULL, timeout=120)
    out = []
    for text in r.stdout.decode(errors="replace").splitlines():
        if text.startswith("{") and '"' in text:
            try:
                out.append(json.loads(text))
            except ValueError:
                pass
    return out


def check(path):
    """None when the program does not stop with an error, else whether it was listed."""
    errors = [e for e in lines(["run", str(path), "--json"]) if e.get("phase") == "runtime"]
    if not errors:
        return None
    e = errors[-1]
    kind = KINDS[e["code"]]
    listed = [t for t in lines(["audit", str(path), "--json"]) if t.get("event") == "trap" and t["kind"] == kind]
    if e["line"] == 0 or kind == "stack":
        return bool(listed) or f"{kind} error, none listed"
    if any((t["file"], t["line"]) == (e["file"], e["line"]) for t in listed):
        return True
    # A broken `requires` is reported at the clause and listed at the call.
    if kind == "contract" and "requires {" in e["message"] and listed:
        return True
    return f"{kind} at {e['file']}:{e['line']}:{e['col']} is not listed: {[(t['line'], t['col']) for t in listed]}"


def main():
    files = [Path(a) for a in sys.argv[1:]]
    for folder in [] if files else ["runtime_fail", "pass", "main"]:
        files += sorted((ROOT / "tests" / folder).glob("*.kr"))
    stopped = failed = 0
    for f in files:
        result = check(f.relative_to(ROOT) if f.is_absolute() and ROOT in f.parents else f)
        if result is None:
            continue
        stopped += 1
        if result is not True:
            failed += 1
            print(f"FAIL (audit) {f}: {result}")
    print(f"audit: {stopped - failed}/{stopped} runtime errors were listed")
    return 1 if failed or not stopped else 0


if __name__ == "__main__":
    sys.exit(main())
