"""Run with python3 tests/laws/check.py [path/to/krait]."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
BIN = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/krait").resolve()
EXAMPLE = ROOT / "examples/laws"
LAWS = (EXAMPLE / "LAWS.kr").read_text()
IMPL = (EXAMPLE / "numbers.kr").read_text()


def check(code, *args, message=None):
    p = subprocess.run([BIN, "laws", "--json", *args], cwd=work, text=True,
                       capture_output=True, timeout=15)
    assert p.returncode == code, (args, p.stdout, p.stderr)
    report = json.loads(p.stdout)
    assert report["ok"] == (code == 0) and bool(report["errors"]) == (code != 0)
    if message:
        assert any(message in e["message"] for e in report["errors"]), report
    return report


with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    law = work / "LAWS.kr"
    impl = work / "numbers.kr"
    law.write_text(LAWS)
    impl.write_text(IMPL)
    required = ["--require", "floor_zero"]
    result = check(0, "LAWS.kr", "--require", "floor_zero,keep_positive")
    assert [l["target"] for l in result["laws"]] == ["numbers::clamp"] * 2
    assert {o["status"] for o in result["obligations"]} == {"assumed", "proved"}
    check(0, *required, "--require", "keep_positive")
    check(2)
    check(2, "--require", "")
    check(2, *required, "--no-check")
    check(1, *required, "--require", "numbers::clamp", message="missing required")
    check(1, *required, "--verify", "missing.json", message="cannot read")
    subprocess.run([BIN, "proofs", "LAWS.kr", "--lib", "-o", "proof.json"],
                   cwd=work, check=True)
    verify = [*required, "--verify", "proof.json"]
    check(0, *verify)
    law.write_text(LAWS.replace("result >= 0", "result >= -1"))
    check(1, *verify, message="stale evidence")
    law.write_text("")
    assert check(1, *required)["laws"][0]["status"] == "missing"
    for clause in ["true", "result == result", "x == x", "result >= 0 || result < 0"]:
        law.write_text(LAWS.replace("result >= 0", clause))
        check(1, *required, message="non-vacuity")
    law.write_text(LAWS.replace("x > 0", "x > 0 && x < 0"))
    check(1, "--require", "keep_positive", message="non-vacuity")
    law.write_text(LAWS.replace("ensures { result >= 0 }", ""))
    check(1, *required, message="at least one ensures")
    law.write_text(LAWS.replace("numbers::clamp(x)", "numbers::clamp(0)"))
    check(1, *required, message="direct imported")
    law.write_text(LAWS)
    impl.write_text(IMPL.replace("return 0;", "return x;"))
    wrong = check(1, *required)
    assert any(o["status"] == "runtime-checked" for o in wrong["obligations"])
    impl.write_text(IMPL.replace("return x;", "return clamp(x);"))
    check(1, *required, message="stack")
    impl.write_text(IMPL.replace("return x;", "while true {} return x;"))
    check(1, *required, message="termination")
    impl.write_text(IMPL.replace("return x;", "println(x); return x;"))
    check(1, *required, message="effect")
    impl.write_text(IMPL.replace("return x;", "return unknown;"))
    check(1, *required, message="unknown")
    impl.write_text(IMPL.replace("ensures", "requires { x > 0 } ensures", 1))
    check(1, *required)
    print("project laws checks passed")

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    law = work / 'LAWS.kr'
    impl = work / 'numbers.kr'
    law.write_text(LAWS)
    loop = 'fn count(x: i64) -> i64 { let mut i: i64 = x; while i > 0 { i = i - 1; } return i; }'
    impl.write_text(IMPL + '\n' + loop)
    check(0, *required)
    for change in ['i = i + 1;', 'continue;', 'i = i - 0;', 'i = 10; i = i - 1;']:
        impl.write_text(IMPL + '\n' + loop.replace('i = i - 1;', change))
        check(1, *required, message='termination')
print('counted-loop termination checks passed')
