"""Check complete little-endian output before timing fresh native processes."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import random
import shutil
import struct
import subprocess
import sys
import tempfile
import time

PIN = "6dda2093ab084e21529e1906b3d0e55b8b5ebe50"
HERE = Path(__file__).resolve().parent
PIXELS = HERE.parents[1] / "examples/compute/pixels.snru"
SIZES = (257, 65539, 1048576)


def fixture(n):
    # First 256 cover every green value with unrelated surrounding bytes.
    rng = random.Random(20261223 + n)
    raw = bytearray(rng.getrandbits(8) for _ in range(4 * n))
    for i in range(min(n, 256)):
        raw[4*i + 1] = i
    if n >= 259:
        raw[-12:] = struct.pack("<III", 0, 0xffffffff, 0x80000000)
    # Byte-index oracle avoids both implementations' integer extraction.
    expected = b"".join(struct.pack("<I", g**2) for g in raw[1::4])
    return raw, expected


def checked(work, name, expected, resources=None):
    def launch(**streams):
        if resources is None:
            subprocess.run(cmd, cwd=work, check=True, **streams)
            return
        with subprocess.Popen(cmd, cwd=work, **streams) as child:
            _, status, usage = os.wait4(child.pid, 0)
            child.returncode = os.waitstatus_to_exitcode(status)
            if child.returncode:
                raise subprocess.CalledProcessError(child.returncode, cmd)
        resources[name] = dict(cpu_ms=1000 * (usage.ru_utime + usage.ru_stime),
                               peak_bytes=usage.ru_maxrss * (1 if sys.platform == "darwin" else 1024))

    target = work / "output.bin"
    target.unlink(missing_ok=True)
    cmd = [work / name]
    if name == "bend":
        cmd.extend(["+RTS", "--threads", "1", "--gpu", "off"])
    start = time.perf_counter_ns()
    if name == "bend":
        launch()
    else:
        with (work / "input.bin").open("rb") as src, target.open("wb") as dst:
            launch(stdin=src, stdout=dst)
    elapsed = (time.perf_counter_ns() - start) / 1e6
    actual = target.read_bytes()
    if actual != expected:
        pos = next((i for i, (x, y) in enumerate(zip(actual, expected)) if x != y),
                   min(len(actual), len(expected)))
        raise ValueError(f"{name}: first mismatch at word {pos//4}, "
                         f"{len(actual)} bytes vs {len(expected)} expected")
    return elapsed


def run(args, work):
    upstream = args.bend.resolve()
    def git(*cmd):
        return subprocess.check_output(["git", "-C", upstream, *cmd], text=True).strip()
    if git("rev-parse", "HEAD") != PIN or git("status", "--porcelain", "--", "bend2"):
        sys.exit(f"Need clean Bend sources at {PIN}")
    if sys.byteorder != "little":
        sys.exit("Saanru CLI requires little-endian host for these fixtures")
    os.environ.pop("BENDRTS", None)
    saanru = Path(shutil.which(args.saanru) or args.saanru).resolve()
    print("saanru sha256", hashlib.sha256(saanru.read_bytes()).hexdigest(), file=sys.stderr)
    subprocess.run(["bun", upstream / "bend2/main.ts", HERE / "intensity.bend",
                    "-o", work / "bend"], cwd=work, check=True)
    subprocess.run([saanru, "compute", PIXELS, "--map", "intensity", "--backend",
                    "serial", "-o", work / "saanru"], cwd=work, check=True)
    names = ["bend", "saanru"]
    for n in (0, 1, 31, 256, *SIZES):
        raw, expected = fixture(n)
        (work / "input.bin").write_bytes(raw)
        for name in names:
            checked(work, name, expected)
    print("All preflight outputs matched", file=sys.stderr)
    for session in range(args.sessions):
        rng = random.Random(42 + session)
        sizes = list(SIZES)
        rng.shuffle(sizes)
        for n in sizes:
            raw, expected = fixture(n)
            (work / "input.bin").write_bytes(raw)
            rows = []
            for _ in range(args.rounds):
                rng.shuffle(names)
                rows.append({name: checked(work, name, expected) for name in names})
            print(json.dumps(dict(session=session+1, count=n, ms=rows)), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--bend", type=Path, required=True)
    parser.add_argument("--saanru", default="saanru")
    parser.add_argument("--sessions", type=int, default=3)
    parser.add_argument("--rounds", type=int, default=30)
    args = parser.parse_args()
    with tempfile.TemporaryDirectory() as temp:
        run(args, Path(temp))
