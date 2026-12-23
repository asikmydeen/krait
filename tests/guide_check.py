#!/usr/bin/env python3
"""Checks that the complete programs in the runnable docs still compile.

Scans README.md, docs/GUIDE.md, docs/STDLIB.md, docs/FFI.md,
docs/PERFORMANCE.md, docs/CLI.md, docs/DEVELOPING.md and the agent skill. A block
opened with "krait proved" must have all its contracts proved, and one with
"krait error CODE" must be rejected with that code first. Blocks marked
`fragment` (e.g. `guide: fragment`) are skipped: they are pieces that only make
sense in context (a module file without its main, or vice versa). docs/SPEC.md
is excluded on purpose: it is a syntax reference full of grammar fragments.
"""

import os
import re
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "krait")

DOCS = [
    "README.md",
    "docs/GUIDE.md",
    "docs/AGENT.md",
    "docs/STDLIB.md",
    "docs/FFI.md",
    "docs/PERFORMANCE.md",
    "docs/CLI.md",
    "docs/DEVELOPING.md",
    "docs/INTEROP.md",
    "skills/krait/SKILL.md",
    "skills/krait/references/contracts.md",
    "skills/krait/references/errors.md",
]


def main():
    tmp = tempfile.mkdtemp(prefix="krait-guide-")
    checked = 0
    failures = []
    i = 0
    for doc in DOCS:
        full = os.path.join(ROOT, doc)
        if not os.path.exists(full):
            continue
        src = open(full).read()
        blocks = re.findall(r"```krait(?: (proved)| error (\w+))?\n(.*?)```", src, re.S)
        for proved, code, block in blocks:
            if "fragment" in block:
                continue
            path = os.path.join(tmp, "b%d.kr" % i)
            i += 1
            with open(path, "w") as f:
                f.write(block)
            how = ["--json"] if code else ["--require-proved"] if proved else []
            r = subprocess.run([BIN, "check", path, *how], capture_output=True, text=True)
            checked += 1
            if code:
                got = (r.stdout.splitlines() or [""])[0]
                if r.returncode != 1 or '"code":"%s"' % code not in got:
                    failures.append((doc, code, "got " + got))
            elif r.returncode != 0:
                first = block.splitlines()[0] if block.splitlines() else ""
                failures.append((doc, first, r.stderr.strip()))
    for name in os.listdir(tmp):
        os.remove(os.path.join(tmp, name))
    os.rmdir(tmp)
    if failures:
        print("FAIL (guide snippets):")
        for doc, first, err in failures:
            print("  %s: %r" % (doc, first))
            for line in err.splitlines()[:3]:
                print("     " + line)
        return 1
    print("%d guide snippets ok" % checked)
    return 0


if __name__ == "__main__":
    sys.exit(main())
