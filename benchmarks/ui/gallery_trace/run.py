#!/usr/bin/env python3
"""Replay four gallery states through both native UI implementations on macOS."""
import argparse
import fcntl
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[2]
EXPECTED = [
    "10000 recordings|Glasshouse 1|Save recording",
    "10000 recordings|Tidal inlet 2|Remove from saved",
    "1 recording|Stone bridge 9999|Save recording",
    "1 recording|Stone bridge 9999|Remove from saved",
]


def run(args, **kw):
    return subprocess.run(args, check=True, text=True, **kw)


def saanru_trace(saanru, work):
    bundle = work / "bundle"
    run([saanru, "bundle", ROOT / "examples/ui/gallery", "-o", bundle], cwd=work)
    program = bundle / "Fieldnotes.app/Contents/MacOS/fieldnotes"
    # Read actual macOS accessibility values from the packaged application after each input.
    events = ["size 900 560", "wait 200", "read", "read press Tidal inlet 2", "read",
              "read focus Search recordings", "type 9999", "read", "read press Save recording", "read", "quit"]
    with open("/tmp/saanru-window.lock", "a") as lock:
        fcntl.flock(lock, fcntl.LOCK_EX)
        result = run([program], env={**os.environ, "SAANRU_UI_PLAY": ";".join(events)},
                     stdout=subprocess.PIPE, timeout=60)
    snapshots = re.findall(r"^AXStaticText Value=(\d+ recordings?) at .*?\n"
                           r".*?^AXStaticText Value=([^\n]*?) at [^\n]+\n"
                           r"AXButton Description=(Save recording|Remove from saved) AXPress",
                           result.stdout, re.M | re.S)
    # The adjacent footer text and save button identify the selection independently of the table.
    return ["|".join((count, name, save)) for count, name, save in snapshots]


def blood_trace(blood, source, work):
    reference = work / "reference"
    reference.mkdir()
    for name in ("std", "pkg"):
        shutil.copytree(source / name, reference / name)
    shutil.copytree(HERE / "blood", reference / "gallery")
    (reference / "workspace.blood").write_text('Workspace { members: ["std", "pkg/**", "gallery"] }\n')
    program = work / "blood-gallery"
    run([blood, "--db", work / "blood-db", "build", "fieldnotes_trace.main", "-o", program], cwd=reference)
    return run([program], cwd=reference, stdout=subprocess.PIPE, timeout=60).stdout.splitlines()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--saanru", type=Path, default=ROOT / "target/release/saanru")
    parser.add_argument("--blood", required=True, type=Path, help="Blood 0.0.29 compiler binary")
    parser.add_argument("--blood-source", required=True, type=Path, help="Blood v0.0.29 source tree")
    args = parser.parse_args()
    if sys.platform != "darwin":
        parser.error("the accessibility replay needs macOS and Metal")
    with tempfile.TemporaryDirectory(prefix="saanru-gallery-") as tmp:
        work = Path(tmp)
        native = saanru_trace(args.saanru.resolve(), work)
        reference = blood_trace(args.blood.resolve(), args.blood_source.resolve(), work)
    for label, values in (("Saanru", native), ("Blood", reference)):
        if values != EXPECTED:
            sys.exit(f"{label} trace mismatch\nexpected {EXPECTED!r}\nreceived {values!r}")
    print("\n".join(native))
    print("Four native view states match.")


if __name__ == "__main__":
    main()
