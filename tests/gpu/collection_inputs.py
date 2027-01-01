"""Compare read-only imported data and closure calls, including failure behavior."""
import os
from pathlib import Path
import subprocess
import sys
import tempfile

root = Path(__file__).resolve().parents[2]
compiler = Path(sys.argv[1]).resolve()
metal = "--metal" in sys.argv


def build(path, name):
    subprocess.run([compiler, "build", path, "--gpu", name, "-o", exe], check=True)


def run(mode, **settings):
    return subprocess.run([exe], capture_output=True, timeout=60,
                          env=dict(os.environ, SAANRU_GPU=mode, SAANRU_GPU_REPORT="1", **settings))


with tempfile.TemporaryDirectory() as temp:
    exe = Path(temp) / "test"
    fixture = Path(temp) / "case.snru"
    for filename, name, calls in [("inputs", "total", 3), ("captures", "calc", 2)]:
        source = (root / "tests/gpu" / (filename + ".snru")).read_text()
        fixture.write_text(source)
        build(fixture, name)
        expected = run("off")
        assert expected.returncode == 0, expected.stderr
        assert subprocess.check_output([compiler, "run", fixture, "--interp"]) == expected.stdout
        for mode in ["host"] + (["metal"] if metal else []):
            actual = run(mode)
            assert actual.returncode == 0 and actual.stdout == expected.stdout, actual.stderr
            assert actual.stderr.count(b"done by the " + (b"GPU" if mode == "metal" else b"host")) == calls, actual.stderr
        if filename == "inputs":
            # The buffer is nonempty but the Vec has no initialized elements.
            fixture.write_text(source.replace("0, 0));", "0, 1));"))
            build(fixture, name)
            fail = run("off")
            assert fail.returncode != 0
            for mode in ["host"] + (["metal"] if metal else []):
                p = run(mode)
                assert (p.returncode, p.stdout) == (fail.returncode, fail.stdout)
                assert b"stops with an error" in p.stderr and fail.stderr in p.stderr, p.stderr
        else:
            fixture.write_text(source.replace("return (v", "println(v); return (v"))
            bad = subprocess.run([compiler, "build", fixture, "--gpu", name, "-o", exe], capture_output=True)
            assert bad.returncode == 1 and b"effects" in bad.stderr, bad.stderr
print("GPU read-only buffer and vector inputs, closure captures and negative cases passed")
