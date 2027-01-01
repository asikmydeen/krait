"""Builds programs for the web and runs them in Node.js, without a page: for the tests next to this."""
import os
import shutil
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent.parent
RUN = Path(__file__).resolve().parent / "run.mjs"
NEW = "process.exit('Suspending' in WebAssembly ? 0 : 1)"
OLD_FLAGS = ["--experimental-wasm-jspi", "--experimental-wasm-exnref", "--no-warnings"]


def missing():
    """What this machine does not have for these tests, or None."""
    if not os.environ.get("WASI_SDK_PATH") and not shutil.which("wasm32-wasi-clang"):
        return "a compiler for WebAssembly: set WASI_SDK_PATH"
    if not shutil.which("node"):
        return "Node.js"
    return None if flags() is not None else "a newer Node.js: this one has no JavaScript Promise Integration"


_flags = []


def flags():
    """What Node.js needs to keep the stacks of tasks: Node.js 24 only does so with a flag."""
    if not _flags:
        fits = lambda more: subprocess.run(["node", *more, "-e", NEW], capture_output=True).returncode == 0
        _flags.append(next((more for more in ([], OLD_FLAGS) if fits(more)), None))
    return _flags[0]


def build(saanru, source, folder, more=(), env=None):
    """The module of a program, or the message of the compiler."""
    p = subprocess.run([saanru, "build", source, "--target", "web", "-o", folder, *more], capture_output=True, text=True, env=env)
    return (Path(folder) / "app.wasm", None) if p.returncode == 0 else (None, p.stderr.strip() or p.stdout.strip())


def run(module, args=(), script=RUN, timeout=120):
    """Exit status, stdout and stderr."""
    try:
        p = subprocess.run(["node", *flags(), script, module, *args], capture_output=True, text=True, timeout=timeout)
    except subprocess.TimeoutExpired:
        return "no end", "", ""
    return p.returncode, p.stdout, p.stderr
