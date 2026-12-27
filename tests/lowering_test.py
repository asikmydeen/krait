"""Compare fresh-process guard identities with an independent checker and executing both backends."""
import hashlib
import json
import re
import subprocess
import sys
import tempfile
from pathlib import Path

repo = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(repo / "tools"))
from check_lowering import MARK, Wrong, markers, verify

krait = Path(sys.argv[1]).resolve()


def run(*args):
    return subprocess.check_output(args, text=True, timeout=60)


with tempfile.TemporaryDirectory() as work:
    tmp = Path(work)
    src = tmp / "bounds.kr"
    original = (repo / "tests/pass/bounds.kr").read_text()
    previous = None
    for n in (0, 3):
        src.write_text("\n" * n + original)
        c, evidence, app = [tmp / p for p in ("out.c", "evidence.json", "app")]
        run(krait, "build", src, "--emit-c", c, "-o", app)
        run(krait, "proofs", src, "-o", evidence)
        assert run(app) == run(krait, "run", "--interp", src)
        claims = [o for f in json.loads(evidence.read_text())["functions"] for o in f["obligations"]]
        refs = list(markers(c.read_text()))
        assert verify(c, evidence) == len(refs)
        # Both assignment-side indices and reads, and the loop's checked arithmetic.
        proved = {o["id"] for o in claims if o["kind"] in ("arithmetic", "bounds") and o["status"] == "proved"}
        assert set(refs) == proved and len(proved) >= 6, (refs, proved)
        if previous is not None:
            assert refs == previous
        previous = refs
    # A marker with no proof and a marker naming a real but unproved operation are rejected.
    open_id = next(o["id"] for o in claims if o["status"] == "unproved" and o["kind"] == "arithmetic")
    before = c.read_text()
    def refused(label, output):
        c.write_text(output)
        try:
            verify(c, evidence)
        except Wrong:
            return
        raise AssertionError(label)

    for invalid in ["bounds-0000000000000000", open_id]:
        refused(invalid, before.replace(refs[0], invalid))

    a = MARK.search(before)
    b = next(m for m in MARK.finditer(before) if m[1] != a[1] and m[2] != a[2])
    refused("missing annotation", before[:a.start()] + before[a.end():])
    refused("swapped valid identities", before[:a.start()] + b[0] + before[a.end():b.start()] + a[0] + before[b.end():])
    # Identical emitted expressions still have distinct source sites. The location in the
    # inventory prevents moving a marker between them even when expression digests agree.
    moved = before[:a.start()] + " " + before[a.start():]
    refused("moved annotation", moved)
    refused("missing inventory", re.sub(r"/\* krait lowering inventory v1.*?\*/", "", before, flags=re.S))
    quoted = f'\nstatic const char *decoy = "{a[0]}";\n'
    c.write_text(before + quoted)
    assert verify(c, evidence) == len(refs)
    refused("string literal cannot restore a missing annotation", before[:a.start()] + before[a.end():] + quoted)

    # Change the C operation and synchronize every checksum. An inventory alone would accept it.
    additions = [o for o in claims if o.get("operation") == "add" and o["id"] in refs]
    assert additions
    add = next(m for m in MARK.finditer(before) if m[1] == additions[0]["id"])
    code = re.match(r" (\(int64_t\).*? \+ \(int64_t\)\(.*?\)\))", before[add.end():])[1]
    wrong = code.replace(" + ", " - ", 1)
    digest = hashlib.sha256(("(" + wrong).encode()).hexdigest()
    changed = before[:add.end()] + before[add.end():].replace(code, wrong, 1)
    refused("changed native operator with matching checksum", changed.replace(add[2], digest))
    # As many terms as without the annotations, each of which is one more level in C.
    long = tmp / "long.kr"
    long.write_text("fn total(v: i64) -> i64 {\n    let a = v & 255;\n    " + " + ".join(["a"] * 340) + "\n}\nfn main() { println(total(arg_count())); }\n")
    # The build puts lines at the top for a program that uses Python.
    guest = tmp / "guest.kr"
    guest.write_text("mod std;\nuse python::math;\nfn main() {\n    let a = [1, 2, 3];\n    let mut s = 0;\n    for i in 0..3 { s = (s + a[i]) % 100; }\n    println(s, math.sqrt(16.0) as f64);\n}\n")
    has_python = subprocess.run(["python3-config", "--embed", "--ldflags"], capture_output=True).returncode == 0
    for src in (long, guest) if has_python else (long,):
        run(krait, "build", src, "--emit-c", c, "-o", app)
        run(krait, "proofs", src, "-o", evidence)
        assert verify(c, evidence) > 0, src
    for fixture in ("checked_arith", "buffer_room", "u64_full", "text_positions"):
        src = repo / "tests/pass" / (fixture + ".kr")
        run(krait, "build", src, "--emit-c", c, "-o", app)
        run(krait, "proofs", src, "-o", evidence)
        assert verify(c, evidence) > 0, fixture
print("guard identities, operation agreement, inventory completeness and negative controls passed")
