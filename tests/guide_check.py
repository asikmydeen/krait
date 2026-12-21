#!/usr/bin/env python3
"""Checks that the complete programs in docs/GUIDE.md still compile.

Blocks marked `guide: fragment` are skipped: they are pieces that only make
sense in context (a module file without its main, or vice versa).
"""

import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "krait")


def main():
    src = open(os.path.join(ROOT, "docs", "GUIDE.md")).read()
    blocks = re.findall(r"```krait\n(.*?)```", src, re.S)
    tmp = tempfile.mkdtemp(prefix="krait-guide-")
    checked = 0
    failures = []
    for i, block in enumerate(blocks):
        if "guide: fragment" in block:
            continue
        path = os.path.join(tmp, "b%d.kr" % i)
        with open(path, "w") as f:
            f.write(block)
        r = subprocess.run([BIN, "check", path], capture_output=True, text=True)
        checked += 1
        if r.returncode != 0:
            first = block.splitlines()[0] if block.splitlines() else ""
            failures.append((i, first, r.stderr.strip()))
    for name in os.listdir(tmp):
        os.remove(os.path.join(tmp, name))
    os.rmdir(tmp)
    if failures:
        print("FAIL (guide snippets):")
        for i, first, err in failures:
            print("  block %d: %r" % (i, first))
            for line in err.splitlines()[:3]:
                print("     " + line)
        return 1
    print("%d guide snippets ok" % checked)
    return 0


if __name__ == "__main__":
    sys.exit(main())
