"""Run with python3 tests/laws/check.py [path/to/saanru]."""
import json
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[2]
BIN = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/debug/saanru").resolve()
EXAMPLE = ROOT / "examples/laws"
LAWS = (EXAMPLE / "LAWS.snru").read_text()
IMPL = (EXAMPLE / "numbers.snru").read_text()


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
    law = work / "LAWS.snru"
    impl = work / "numbers.snru"
    law.write_text(LAWS)
    impl.write_text(IMPL)
    required = ["--require", "floor_zero"]
    result = check(0, "LAWS.snru", "--require", "floor_zero,keep_positive")
    assert [l["target"] for l in result["laws"]] == ["numbers::clamp"] * 2
    assert {o["status"] for o in result["obligations"]} == {"assumed", "proved"}
    check(0, *required, "--require", "keep_positive")
    check(2)
    check(2, "--require", "")
    check(1, *required, "--no-check", message="unknown flag `--no-check`")
    check(1, *required, "--require", "numbers::clamp", message="missing required")
    check(1, *required, "--verify", "missing.json", message="cannot read")
    subprocess.run([BIN, "proofs", "LAWS.snru", "--lib", "-o", "proof.json"],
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
    law = work / 'LAWS.snru'
    impl = work / 'numbers.snru'
    law.write_text(LAWS)
    loop = 'fn count(x: i64) -> i64 { let mut i: i64 = x; while i > 0 { i = i - 1; } return i; }'
    impl.write_text(IMPL + '\n' + loop)
    check(0, *required)
    for change in ['i = i + 1;', 'continue;', 'i = i - 0;', 'i = 10; i = i - 1;']:
        impl.write_text(IMPL + '\n' + loop.replace('i = i - 1;', change))
        check(1, *required, message='termination')
print('counted-loop termination checks passed')

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    lib = work / 'lib.snru'
    good = (EXAMPLE / 'recursive/lib.snru').read_text()
    (work / 'LAWS.snru').write_text((EXAMPLE / 'recursive/LAWS.snru').read_text())
    required = ['--require', 'counts,ack_nonneg,up,half']
    lib.write_text(good)
    check(0, 'LAWS.snru', *required)
    for old, new, message in [
        ('    decreases { n }\n', '', 'recursion without'),
        ('decreases { m, n }', 'decreases { n, m }', 'gets smaller'),
        ('decreases { m, n }', 'decreases { m }', 'gets smaller'),
        ('count(n - 1) + 1', 'count(n)', 'gets smaller'),
        ('result == n }', 'result == n && count(n) == result }', 'takes part in the recursion'),
        (' decreases { left }', '', 'neither counts'),
        ('left = left / 2;', 'if left == 9 { continue; } left = left / 2;', 'gets smaller'),
        ('left = left / 2;', 'if (if left == 9 { continue } else { true }) { left = left / 2; }', 'gets smaller'),
        ('let sq = i % 7;', 'while true { break; }', 'neither counts'),
        ('decreases { left } {', 'decreases { left * 0 + 1 } {', 'gets smaller'),
    ]:
        assert old in good, old
        lib.write_text(good.replace(old, new, 1))
        check(1, 'LAWS.snru', *required, message=message)
print('recursive termination checks passed')

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    lib = work / 'lib.snru'
    good = (EXAMPLE / 'trees/lib.snru').read_text()
    (work / 'LAWS.snru').write_text((EXAMPLE / 'trees/LAWS.snru').read_text())
    required = ['--require', 'height_bounded,largest_within']
    lib.write_text(good)
    check(0, 'LAWS.snru', *required)
    ends = 'not on a part of the same argument'
    for old, new, message in [
        # Calls on the whole tree, on another one, or on one that was changed.
        ('height(&l)', 'height(t)', ends),
        ('height(&l)', 'height(&Tree::Branch(l.clone(), l))', ends),
        ('let a = height(&l);', 'let l = Tree::Branch(l, Tree::Leaf(0)); let a = height(&l);', ends),
        ('let a = height(&l);', 'let mut l = l; l = Tree::Branch(l, Tree::Leaf(0)); let a = height(&l);', ends),
        ('let a = height(&l);', 'let whole = t; let a = height(&whole);', ends),
        ('let a = height(&l);', 'let a = height(&other(l));', ends),
        ('let a = height(&l);', 'let a = match Tree::Leaf(1) { Tree::Leaf(_) => height(&l), Tree::Branch(l, _) => height(&l) };', ends),
        # The claims themselves.
        ('m + 1', 'm + 2', 'no replayable proof'),
        ('x < lo || x > hi', 'x < lo', 'no replayable proof'),
    ]:
        assert old in good, old
        text = good.replace(old, new, 1)
        lib.write_text(text + '\nfn other(t: Tree) -> Tree { t }\n')
        check(1, 'LAWS.snru', *required, message=message)
    # Parts of parts are parts, also through a struct or another name.
    for old, new in [
        ('let a = height(&l);', 'let part = l; let a = height(&part);'),
        ('let a = height(&l);', 'let a = 1; match l { Tree::Leaf(_) => {} Tree::Branch(x, _) => { return height(&x); } }'),
    ]:
        lib.write_text(good.replace(old, new, 1))
        check(0, 'LAWS.snru', *required)
print('laws about trees passed')

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    lib = work / 'lib.snru'
    good = (EXAMPLE / 'mutual/lib.snru').read_text()
    (work / 'LAWS.snru').write_text((EXAMPLE / 'mutual/LAWS.snru').read_text())
    required = ['--require', 'depth_bounded,largest_within']
    lib.write_text(good)
    check(0, 'LAWS.snru', *required)
    for old, new in [
        # Two functions that hand each other the whole value, for ever.
        ('Expr::Neg(x) => largest(lo, hi, &x)', 'Expr::Neg(x) => largest(lo, hi, e)'),
        # A value that one of them made larger.
        ('Expr::Group(a) => among(lo, hi, &a)', 'Expr::Group(a) => among(lo, hi, &Args::More(Expr::Num(1), a))'),
        ('return inside(e, lo, hi)', 'return inside(&Expr::Neg(e.clone()), lo, hi)'),
        # The rest is a part of `a`, but `a` is what this function gets again.
        ('among(lo, hi, &rest)', 'among(lo, hi, a)'),
        ('deepest(&rest)', 'deepest(&Args::More(Expr::Num(1), rest))'),
    ]:
        assert old in good, old
        lib.write_text(good.replace(old, new, 1))
        check(1, 'LAWS.snru', *required, message=ends)
print('laws about types that hold each other passed')

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    law = work / "LAWS.snru"
    impl = work / "numbers.snru"
    impl.write_text(IMPL)
    derived = """
fn twice(y: i64) -> i64
    requires { y > 0 }
    ensures { result == y }
{
    return keep_positive(keep_positive(y));
}

fn one() -> i64
    ensures { result == 1 }
{
    return keep_positive(1);
}
"""
    law.write_text(LAWS + derived)
    required = ["--require", "keep_positive"]
    use = ["--instantiate", "twice=keep_positive"]
    args = [*required, *use, "--instantiate", "one=keep_positive"]
    report = check(0, *args)
    assert [(l["name"], l["target"]) for l in report["laws"]] == [
        ("keep_positive", "numbers::clamp"), ("twice", "keep_positive"),
        ("one", "keep_positive")]
    calls = [o for o in report["obligations"]
             if o["function"] == "twice -> keep_positive" and o["kind"] == "call"]
    assert len(calls) == 2 and all(o["status"] == "proved" for o in calls)
    subprocess.run([BIN, "proofs", "LAWS.snru", "--lib", "-o", "proof.json"],
                   cwd=work, check=True)
    check(0, *args, "--verify", "proof.json")
    check(2, *required, *use, *use)
    check(2, "--require", "floor_zero", *use)
    check(2, *required, "--require", "twice", *use)
    check(1, *required, "--require", "twice", message="direct imported")
    check(1, "--require", "floor_zero", "--instantiate", "twice=floor_zero",
          message="returning a call")
    for old, new, reason in [
        ("y > 0", "y >= 0", "call"),
        ("result == y", "result > y", "ensures"),
        ("result == y", "result == result", "non-vacuity"),
        ("y > 0", "y > 0 && y < 0", "non-vacuity"),
        ("keep_positive(y)", "numbers::clamp(y)", "returning a call"),
    ]:
        law.write_text(LAWS + derived.replace(old, new))
        check(1, *args, message=reason)
    law.write_text(LAWS + derived)
    impl.write_text(IMPL.replace("return 0;", "return x;"))
    assert all(l["status"] == "rejected" for l in check(1, *args)["laws"])
print("universal law instances passed")

with tempfile.TemporaryDirectory() as tmp:
    work = Path(tmp)
    (work / "numbers.snru").write_text("""
fn first(a: i64, b: i64) -> i64 ensures { result == a } { return a; }
""")
    law = work / "LAWS.snru"
    source = """
mod numbers;
fn project(x: i64, y: i64) -> i64 ensures { result == x } {
    return numbers::first(x, y);
}
fn swap(x: i64, y: i64) -> i64 ensures { result == y } {
    return project(y, x);
}
"""
    law.write_text(source)
    args = ["--instantiate", "swap=project", "--require", "project"]
    check(0, *args)
    law.write_text(source.replace("project(y, x)", "project(x, y)"))
    check(1, *args, message="ensures")
print("simultaneous argument substitution passed")
