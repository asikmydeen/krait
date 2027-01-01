"""Argument and result refinements stay static across code generation and formatting."""
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
compiler = Path(sys.argv[1]).resolve()
source = (root / "examples/refinements/index.snru").read_text()


def run(*args, failure=None):
    result = subprocess.run([compiler, *args], capture_output=True, text=True, timeout=30)
    text = result.stdout + result.stderr
    if failure:
        assert result.returncode == 1 and failure in text, (args, text)
    else:
        assert result.returncode == 0, (args, text)
    return result.stdout


with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / "case.snru"
    path.write_text(source)
    formatted = run("fmt", path)
    assert formatted.count("where {") == 3
    path.write_text(formatted)
    assert run("fmt", path) == formatted
    assert run("run", path, "--interp") == "7\n"
    exe = Path(tmp) / "native"
    run("build", path, "--parallel", "-o", exe)
    assert subprocess.check_output([exe]) == b"7\n"
    evidence = Path(tmp) / "proof.json"
    run("proofs", path, "-o", evidence)
    run("proofs", path, "--verify", evidence)
    for before, after, reason in [
        ("10, 3", "10, 10", "argument refinement"),
        ("10, 3", "10, arg_count()", "argument refinement"),
        ("length - index", "length + 1", "result refinement"),
        ("length > 0", "length > index", "later parameters"),
        ("length > 0", "true", "its own parameter"),
        ("println(at(10, 3));", "let call = at; println(call(10, 3));", "cannot erase"),
    ]:
        path.write_text(formatted.replace(before, after))
        run("check", path, failure=reason)
        run("build", path, "--no-check", "-o", exe, failure=reason)
    # A variable satisfying a branch condition supplies the necessary facts.
    path.write_text(source.replace("println(at(10, 3));",
                    "let i = arg_count(); if i >= 0 && i < 10 { println(at(10, i)); }"))
    run("check", path)
    # A legacy contract may remain dynamically checked.
    path.write_text("fn f(x: i64) -> i64 requires { x > 0 } { return x; } fn main() { println(f(arg_count())); }")
    run("check", path)
print("static refinement proofs, negative cases, formatting and replay passed")

with tempfile.TemporaryDirectory() as tmp:
    path = Path(tmp) / "case.snru"
    template = (root / "examples/refinements/forall.snru").read_text()
    path.write_text(template)
    assert run("run", path, "--interp") == "4\n"
    run("check", path)
    path.write_text(run("fmt", path))
    run("check", path)
    for change, reason in [("0..0", "1 to 256"), ("1..0", "1 to 256"),
                           ("0..257", "1 to 256"), ("0..n", "bounds")]:
        path.write_text(template.replace("0..4", change))
        run("check", path, failure=reason)
    path.write_text(template.replace("baseline(4)", "baseline(3)"))
    run("check", path, failure="argument refinement")
    path.write_text(template.replace("result > j", "result > 0"))
    run("check", path, failure="must mention")
print("finite forall passed")
