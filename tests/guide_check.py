#!/usr/bin/env python3
"""Checks that the complete programs in the runnable docs still compile, and that
what an agent has to read stays short.

Scans the files in DOCS and docs/guide/. A block opened with "saanru proved" must
have all its contracts proved, one with "saanru error CODE" must be rejected with
that code first, and one with "saanru map NAME" must be a map for `saanru compute` too.
Blocks marked `fragment` (e.g. `guide: fragment`) are skipped: they are pieces that
only make sense in context (a module file without its main, or vice versa).
docs/SPEC.md is excluded on purpose: it is a syntax reference full of grammar
fragments. Blocks that use crates (`rust::regex`) need the network: with --crates they are
checked in a project that has them. The page `registry` is checked in one with the newest
version of each package in registry-saanru/.

The pages on calling C and on libraries are also followed: the C and Python in them
runs with the Saanru.
"""

import ast
import glob
import os
import re
import shutil
import subprocess
import sys
import tempfile

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.path.join(ROOT, "target", "release", "saanru")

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
    "docs/WEB.md",
    "skills/saanru/SKILL.md",
    "skills/saanru/references/contracts.md",
    "skills/saanru/references/errors.md",
]
TOPICS = sorted(os.path.relpath(p, ROOT) for p in glob.glob(os.path.join(ROOT, "docs/guide/*.md")))
# Bytes. An agent reads the first two in every run, and pays for them.
LIMITS = [(["docs/AGENT.md", "skills/saanru/SKILL.md"], 9000), *(([topic], 2500) for topic in TOPICS)]


def read(doc):
    with open(os.path.join(ROOT, doc)) as f:
        return f.read()


def saanru(*args, **more):
    return subprocess.run([BIN, *args], capture_output=True, text=True, timeout=900, **more)


def registry_project(tmp):
    """A project that has the newest version of each package of the registry."""
    app = os.path.join(tmp, "with-packages")
    os.makedirs(app)
    with open(os.path.join(app, "saanru.toml"), "w") as f:
        f.write("[dependencies]\n")
        for folder in sorted(glob.glob(os.path.join(ROOT, "registry-saanru/*/"))):
            newest = max(os.listdir(folder), key=lambda v: [int(n) for n in v.split(".")])
            f.write('%s = "%s"\n' % (os.path.basename(folder[:-1]), os.path.join(folder, newest)))
    return app


def snippets(tmp, failures, crates):
    """Every complete program compiles, or fails the way it should."""
    checked = 0
    packages = registry_project(tmp)
    for doc in DOCS + TOPICS:
        if not os.path.exists(os.path.join(ROOT, doc)):
            continue
        blocks = re.findall(r"```saanru(?: (proved)| error (\w+)| map (\w+))?\n(.*?)```", read(doc), re.S)
        for proved, code, name, block in blocks:
            if "fragment" in block:
                continue
            if re.search(r"^use rust::", block, re.M):
                crates.append((doc, block))
                continue
            path = os.path.join(packages if doc == "docs/guide/registry.md" else tmp, "b%d.snru" % checked)
            with open(path, "w") as f:
                f.write(block)
            r = saanru("check", path, *(["--json"] if code else ["--require-proved"] if proved else []))
            checked += 1
            if name and r.returncode == 0:
                r = saanru("compute", path, "--map", name, "--eval", "0")
            if code:
                got = (r.stdout.splitlines() or [""])[0]
                if r.returncode != 1 or '"code":"%s"' % code not in got:
                    failures.append((doc, code, "got " + got))
            elif r.returncode != 0:
                failures.append((doc, (block.splitlines() or [""])[0], r.stderr.strip()))
    return checked


def with_crates(tmp, blocks, failures):
    """The same for programs with crates. Those that need no server print what the page says."""
    app = os.path.join(tmp, "with-crates")
    saanru("new", app)
    for spec in (["regex"], ["serde"], ["serde_json"], ["reqwest", "--features", "json"]):
        r = saanru("install", "rust", *spec, cwd=app)
        if r.returncode != 0:
            failures.append(("saanru install rust", spec[0], r.stderr.strip()))
    for i, (doc, block) in enumerate(blocks):
        path = os.path.join(app, "src", "b%d.snru" % i)
        with open(path, "w") as f:
            f.write(block)
        after = read(doc).split(block, 1)[1]
        printed = re.match(r"```\n\n```text\n(.*?)```", after, re.S)
        r = saanru("run", path) if printed else saanru("build", path, "-o", os.path.join(tmp, "b"))
        if r.returncode != 0 or printed and r.stdout != printed.group(1):
            failures.append((doc, block.splitlines()[1], (r.stderr or r.stdout).strip()))
    return len(blocks)


def sizes(failures):
    for docs, limit in LIMITS:
        size = sum(len(read(doc).encode()) for doc in docs)
        if size > limit:
            failures.append((" and ".join(docs), "too long", "%d bytes, at most %d" % (size, limit)))


def follow(tmp, failures):
    """Does what the pages `ffi` and `lib` say."""
    def expect(doc, what, want, got):
        if want != got:
            failures.append((doc, what, "want %r\ngot  %r" % (want, got)))

    block = lambda doc, language: re.search(r"```%s\n(.*?)```" % language, read(doc), re.S).group(1)
    ffi, lib = "docs/guide/ffi.md", "docs/guide/lib.md"
    for shop, want in (("corner", "0 2.500000 3\n12345678901\ncorner: tea, milk\n"), ("", "error: no name\n")):
        with open(os.path.join(tmp, "f.snru"), "w") as f:
            f.write(block(ffi, "saanru").replace('"corner"', '"%s"' % shop))
        r = saanru("run", "f.snru", "--cc-flags", os.path.join(ROOT, "tests/guide/shop.c"), cwd=tmp)
        expect(ffi, "calling C", (0, want, ""), (r.returncode, r.stdout, r.stderr[:400]))

    with open(os.path.join(tmp, "stats.snru"), "w") as f:
        f.write(block(lib, "saanru"))
    r = saanru("build", "stats.snru", "--lib", "--strict-exports", cwd=tmp)
    expect(lib, "building the library", (0, ""), (r.returncode, r.stderr[:400]))
    python = ["import array", "xs = array.array('d', [1, 2.5])"]
    want = []
    for line in block(lib, "python").splitlines():
        code, _, note = line.partition("  # ")
        try:
            want.append(repr(ast.literal_eval(note.strip())))
            python.append("print(repr(%s))" % code)
        except (SyntaxError, ValueError):
            python.append(code)
    r = subprocess.run([sys.executable, "-c", "\n".join([*python, "print(list(xs))"])], cwd=tmp, capture_output=True, text=True)
    expect(lib, "Python", ("\n".join([*want, "[2.0, 5.0]", ""]), ""), (r.stdout, r.stderr[-400:]))
    expect(lib, "results in the Python", 2, len(want))
    with open(os.path.join(tmp, "use.c"), "w") as f:
        f.write('%s\nint main(void) {\n    const uint8_t text[] = "a,b,c";\n    double xs[] = {1, 2.5};\n%s' % (
            block(lib, "c").split("\n", 1)[0], block(lib, "c").split("\n", 1)[1]))
        f.write("    return n == 3 && xs[1] == 5 && !stats_error() ? 0 : 1;\n}\n")
    library = next(n for n in os.listdir(tmp) if n in ("stats.dylib", "libstats.so"))
    compiler = os.environ.get("CC", "cc")
    r = subprocess.run([compiler, "use.c", os.path.join(tmp, library), "-o", "use"], cwd=tmp, capture_output=True, text=True)
    expect(lib, "compiling the C", (0, ""), (r.returncode, r.stderr[:400]))
    if r.returncode == 0:
        expect(lib, "running the C", 0, subprocess.run([os.path.join(tmp, "use")], cwd=tmp).returncode)


def main():
    failures = []
    with tempfile.TemporaryDirectory(prefix="saanru-guide-") as tmp:
        crates = []
        checked = snippets(tmp, failures, crates)
        if "--crates" in sys.argv:
            checked += with_crates(tmp, crates, failures)
        sizes(failures)
        if shutil.which(os.environ.get("CC", "cc")):
            follow(tmp, failures)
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
