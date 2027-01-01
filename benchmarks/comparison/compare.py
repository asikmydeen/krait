"""Run from the repository root with python3 -B benchmarks/comparison/compare.py."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import random
import statistics
import struct
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
sys.dont_write_bytecode = True
sys.path.insert(0, str(HERE.parent / "bend"))
import run as baseline

BODIES = {
    "intensity": "+green = U32.and(U32.div(pixel, 256), 255)\n  U32.mul(green, green)",
    "invert_byte": "U32.sub(255, U32.and(pixel, 255))",
    "tone": "+v = U32.mod(pixel, 65521)\n  U32.add(U32.mul(v, v), 13)",
}


def build(work, bend, saanru, name):
    # Share the pinned baseline's file and list traversal, widening its u16 output.
    source = (baseline.HERE / "intensity.bend").read_text()
    start = source.index("def intensity")
    end = source.index("def pack")
    source = source[:start] + f"def transform(pixel: U32) -> U32:\n  {BODIES[name]}\n\n" + source[end:]
    start = source.index("      +y =")
    end = source.index("    case tail:")
    source = source[:start] + """      +y = transform(pack(a, b, c, d))
      +hi = U32.div(y, 65536)
      pixels(rest, U32.div(hi, 256)<>U32.and(hi, 255)<>U32.and(U32.div(y, 256), 255)<>U32.and(y, 255)<>acc)
""" + source[end:]
    (work / "map.bend").write_text(source)
    for cmd in [
        ["bun", bend / "bend2/main.ts", work / "map.bend", "-o", work / "bend"],
        [saanru, "compute", baseline.PIXELS, "--map", name, "--backend", "serial", "-o", work / "saanru"],
        ["rustc", "--edition=2021", "-O", "--cfg", name, HERE / "map.rs", "-o", work / "rust"],
        ["cc", "-O3", "-std=c11", "-D" + name, HERE / "map.c", "-o", work / "c"],
    ]:
        subprocess.run(cmd, cwd=work, check=True, stdout=sys.stderr)


def compare(args, work):
    if sys.platform not in ("linux", "darwin") or sys.version_info < (3, 9):
        sys.exit("Per-process CPU and peak RSS require Linux or macOS with Python 3.9+")
    bend = args.bend.resolve()
    def git(*args):
        return subprocess.check_output(["git", "-C", bend, *args], text=True).strip()

    if git("rev-parse", "HEAD") != baseline.PIN or git("status", "--porcelain", "--", "bend2"):
        sys.exit(f"Need clean Bend at {baseline.PIN}")
    if sys.byteorder != "little" or args.rounds < 1:
        sys.exit("Requires little endian and positive rounds")
    os.environ.pop("BENDRTS", None)
    saanru = args.saanru.resolve()
    digest = hashlib.sha256(saanru.read_bytes()).hexdigest()
    rng = random.Random(42)
    for name in BODIES:
        build(work, bend, saanru, name)
        order = ["saanru", "bend", "rust", "c"]
        for n in (0, 1, 31, 257, 65539, 1048576):
            raw, expected = baseline.fixture(n)
            if name == "invert_byte":
                expected = b"".join(struct.pack("<I", 255 - x) for x in raw[::4])
            elif name == "tone":
                expected = b"".join(struct.pack("<I", (x % 65521)**2 + 13)
                                    for x, in struct.iter_unpack("<I", raw))
            (work / "input.bin").write_bytes(raw)
            for lang in order:
                baseline.checked(work, lang, expected)
            if n < 65539:
                continue
            rows, resources = [], []
            for _ in range(args.rounds):
                rng.shuffle(order)
                resources.append({})
                rows.append({lang: baseline.checked(work, lang, expected, resources[-1]) for lang in order})
            medians = {lang: round(statistics.median(row[lang] for row in rows), 3)
                       for lang in order}
            print(json.dumps(dict(workload=name, words=n, saanru_sha256=digest,
                                  median_ms=medians, ms=rows, resources=resources)), flush=True)


if __name__ == "__main__":
    parser = argparse.ArgumentParser()
    parser.add_argument("--bend", type=Path, required=True)
    parser.add_argument("--saanru", type=Path, default=Path("target/release/saanru"))
    parser.add_argument("--rounds", type=int, default=11)
    with tempfile.TemporaryDirectory() as tmp:
        compare(parser.parse_args(), Path(tmp))
