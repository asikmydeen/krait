#!/usr/bin/env python3
"""`std::settings` and `std::fs` in a page: what is there again after the page was closed, and what is not kept.

usage: python3 -B tests/web/files.py [SAANRU]
"""
import json
import os
import sys
import tempfile
from pathlib import Path

import node
from node import ROOT

FILES = "replace ok\nreplace ok\ncopy ok\nrename ok\ntwo two 0 -1 false\ncreate_dirs ok\ntrue true\n"
REFUSED = "mod std;\nfn main() { println(std::dirs::music().is_ok()); }\n"
bad = 0


def expect(what, want, got):
    global bad
    if want != got:
        bad += 1
        print(f"FAIL ({what}): it is\n  {got}\nand should be\n  {want}")


def main():
    saanru = Path(sys.argv[1] if len(sys.argv) > 1 else ROOT / "target/release/saanru").resolve()
    if node.missing():
        print(f"skipped: needs {node.missing()}")
        return 0
    with tempfile.TemporaryDirectory() as folder:
        tmp = Path(folder)
        module, why = node.build(saanru, ROOT / "tests/web/files.snru", tmp / "files")
        if why:
            sys.exit(why)
        store = tmp / "store"

        def run():
            os.environ["SAANRU_STORE"] = str(store)
            return node.run(module, script=ROOT / "tests/web/files.mjs")
        expect("the first time", (0, " 0 none\nsave ok\n" + FILES, ""), run())
        expect("the second time", (0, " 1 é😀\n\nsave ok\n" + FILES, ""), run())
        kept = json.loads(store.read_text())
        expect("what is kept", ({"n": 2, "t": "é😀\n"}, ["App/settings.json"]), (json.loads(kept["App/settings.json"]), list(kept)))
        store.write_text(json.dumps({"App/settings.json": "{no"}))
        status, out, _ = run()
        expect("no JSON", (0, "the settings of App are no object of JSON 0 none\nsave ok\n" + FILES), (status, out))
        expect("put aside", "{no", json.loads(store.read_text())["App/settings.json.broken"])
        store.unlink()
        store.mkdir()
        expect("a browser that keeps nothing", (0, " 0 none\nsave cannot write App/settings.json: the browser does not keep it\n" + FILES, ""), run())
        (tmp / "dirs.snru").write_text(REFUSED)
        _, why = node.build(saanru, tmp / "dirs.snru", tmp / "dirs")
        (tmp / "watch.snru").write_text('mod std;\nfn main() { println(std::fs::watch("a").is_ok()); }\n')
        _, no = node.build(saanru, tmp / "watch.snru", tmp / "watch")
        expect("what others change", True, "a page of a browser cannot do what `std::fs::watch` does: its files are only its own" in (no or "") and "watch.snru:2:" in no)
        expect("folders of the user", True, "a page of a browser cannot do what `std::dirs::music` does: it has no folders of the user" in (why or "") and "dirs.snru:2:" in why)
    print(f"files on the web: {bad} wrong")
    return 1 if bad else 0


if __name__ == "__main__":
    sys.exit(main())
