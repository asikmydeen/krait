#!/usr/bin/env python3
"""Compares `std::hash` with the hashlib of Python: every length from 0 to 200 bytes in both
backends, and 10 MB in native code. hash_test.py [SAANRU]"""
import hashlib
import os
import random
import subprocess
import sys
import tempfile
from pathlib import Path

SAANRU = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/saanru")
PROGRAM = """mod std;

fn main() {
    let all = file_read(arg(1));
    if arg_count() > 2 {
        println(std::hash::sha256(all));
        return;
    }
    let bytes = all.bytes();
    for n in 0..201 {
        println(std::hash::sha256(str_raw_slice(all, 0, n)));
        println(std::hash::sha256_bytes(&bytes.slice(0, n)));
    }
}
"""


def main():
    data = random.Random(1).randbytes(10_000_000)
    with tempfile.TemporaryDirectory() as tmp:
        program, short, long = (Path(tmp) / name for name in ("case.snru", "short", "long"))
        program.write_text(PROGRAM)
        short.write_bytes(data[:200])
        long.write_bytes(data)
        wants = [hashlib.sha256(data[:n]).hexdigest() for n in range(201) for _ in range(2)]
        runs = [([], [str(short)], wants), (["--interp"], [str(short)], wants), ([], [str(long), "all"], [hashlib.sha256(data).hexdigest()])]
        for how, args, want in runs:
            r = subprocess.run([SAANRU, "run", str(program), *how, "--", *args], capture_output=True, text=True, timeout=300)
            if (r.returncode, r.stdout.split()) != (0, want):
                print(f"FAIL (hash) {how} {args[1:]}: exit {r.returncode}, {r.stderr[:500]}\nwanted {want[:3]}\ngot    {r.stdout.split()[:3]}")
                return 1
    print("sha256: like hashlib for 0 to 200 bytes and for 10 MB")
    return 0


if __name__ == "__main__":
    sys.exit(main())
