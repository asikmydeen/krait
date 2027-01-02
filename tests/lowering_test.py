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

saanru = Path(sys.argv[1]).resolve()


def run(*args):
    return subprocess.check_output(args, text=True, timeout=600)


with tempfile.TemporaryDirectory() as work:
    tmp = Path(work)
    src = tmp / "bounds.snru"
    original = (repo / "tests/pass/bounds.snru").read_text()
    previous = None
    for n in (0, 3):
        src.write_text("\n" * n + original)
        c, evidence, app = [tmp / p for p in ("out.c", "evidence.json", "app")]
        run(saanru, "build", src, "--emit-c", c, "-o", app)
        run(saanru, "proofs", src, "-o", evidence)
        assert run(app) == run(saanru, "run", "--interp", src)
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
    def refused(label, output, reason=None):
        c.write_text(output)
        try:
            verify(c, evidence)
        except Wrong as e:
            if reason is not None:
                assert str(e) == reason, (label, str(e))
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
    refused("missing inventory", re.sub(r"/\* saanru lowering inventory v1.*?\*/", "", before, flags=re.S))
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

    # Released v1 C shares one pair of parentheses between the length and its addition.
    src = tmp / "buffer.snru"
    src.write_text("fn main() {\n    let b: Buffer<i64> = buffer_filled(1 + 2, 0);\n    println(buffer_len(b));\n}\n")
    run(saanru, "build", src, "--emit-c", c, "-o", app)
    run(saanru, "proofs", src, "-o", evidence)
    assert run(app) == run(saanru, "run", "--interp", src) == "3\n"
    assert verify(c, evidence) == 2
    before = c.read_text()
    outer, inner = MARK.finditer(before)
    assert before[outer.end():inner.start()] == " "
    assert outer[1].startswith("bounds-") and inner[1].startswith("arithmetic-")
    wrong_helper = before.replace("saanru_buf_filled_i64((" + outer[0], "saanru_bad_filled_i64((" + outer[0])
    refused("changed outer helper", wrong_helper, "lowered operation disagrees with evidence at " + outer[1])
    stop = before.index(", ", inner.end())
    bare = hashlib.sha256(before[outer.end() + 1:stop - 1].encode()).hexdigest()
    refused("outer digest omits shared parentheses", before.replace(outer[2], bare),
            "lowered expression differs at " + outer[1])
    # Recompute both nested digests from the inside out and update their inventory rows.
    # The length helper still matches, but the inner proof only permits addition.
    changed = before[:inner.end()] + before[inner.end():].replace(" + ", " - ", 1)
    for marker in (inner, outer):
        digest = hashlib.sha256(("(" + changed[marker.end() + 1:stop]).encode()).hexdigest()
        changed = changed.replace(marker[2], digest)
    refused("changed inner operation", changed, "lowered operation disagrees with evidence at " + inner[1])

    src = tmp / "sum.snru"
    src.write_text("fn main() { let mut sum = 0; for i in 0..1000 { sum += 1; } println(sum); }\n")
    run(saanru, "build", src, "--parallel", "--emit-c", c, "-o", app)
    run(saanru, "proofs", src, "-o", evidence)
    assert run(app) == run(saanru, "run", "--interp", src) == "1000\n"
    assert verify(c, evidence) > 0
    before = c.read_text()
    partial = next(m for m in MARK.finditer(before) if before.startswith(" (int64_t)((uint64_t)(", m.end()))
    expression = before[partial.end() + 1:before.index(";", partial.end())]
    changed = expression.replace(" + (uint64_t)(", " * (uint64_t)(", 1)
    digest = hashlib.sha256(("(" + changed).encode()).hexdigest()
    refused("changed parallel reduction", before.replace(expression, changed).replace(partial[2], digest),
            "lowered operation disagrees with evidence at " + partial[1])

    # As many terms as without the annotations, each of which is one more level in C.
    long = tmp / "long.snru"
    long.write_text("fn total(v: i64) -> i64 {\n    let a = v & 255;\n    " + " + ".join(["a"] * 340) + "\n}\nfn main() { println(total(arg_count())); }\n")
    # The build puts lines at the top for a program that uses Python.
    guest = tmp / "guest.snru"
    guest.write_text("mod std;\nuse python::math;\nfn main() {\n    let a = [1, 2, 3];\n    let mut s = 0;\n    for i in 0..3 { s = (s + a[i]) % 100; }\n    println(s, math.sqrt(16.0) as f64);\n}\n")
    has_python = subprocess.run(["python3-config", "--embed", "--ldflags"], capture_output=True).returncode == 0
    programs = [long, repo / "benchmarks/real/gunzip.snru"]
    if has_python:
        programs.append(guest)
    for src in programs:
        run(saanru, "build", src, "--emit-c", c, "-o", app)
        run(saanru, "proofs", src, "-o", evidence)
        assert verify(c, evidence) > 0, src

    # Connect the scalar rule in formal/i64_add.py to the actual C for two i64 parameters.
    src = repo / "formal/i64_add.snru"
    run(saanru, "build", src, "--emit-c", c, "-o", app)
    run(saanru, "proofs", src, "-o", evidence)
    assert verify(c, evidence) == 1
    claims = {fn["function"]: fn["obligations"][0] for fn in json.loads(evidence.read_text())["functions"]
              if fn["function"] in ("bounded", "open")}
    assert [(claims[f]["operation"], claims[f]["status"]) for f in ("bounded", "open")] == [
        ("add", "proved"), ("add", "unproved")]
    generated = c.read_text()
    bounded = generated.split("static inline int64_t saanru_f_bounded(", 1)[1].split("\n}", 1)[0]
    marker, = MARK.finditer(bounded)
    assert marker[1] == claims["bounded"]["id"]
    assert f"return ({marker[0]} (int64_t)(v_left) + (int64_t)(v_right));" in bounded
    ordinary = generated.split("static inline int64_t saanru_f_open(", 1)[1].split("\n}", 1)[0]
    assert re.search(r'return saanru_add_i\(v_left, v_right, "open", \d+\);', ordinary)
    low, high = -(2**63), 2**63 - 1
    for left, right, mode in [(low + 1, -1, []), (high - 1, 1, []), (0, 0, []),
                              (low, high, ["open"]), (high, 1, ["open"]), (low, -1, ["open"])]:
        args = [str(left), str(right), *mode]
        native = subprocess.run([app, *args], capture_output=True, timeout=120)
        interp = subprocess.run([saanru, "run", "--interp", src, "--", *args], capture_output=True, timeout=120)
        assert (native.returncode, native.stdout) == (interp.returncode, interp.stdout)
        if low <= left + right <= high:
            assert native.returncode == 0 and native.stdout == f"{left + right}\n".encode()
            assert not native.stderr and not interp.stderr
        else:
            # The interpreter also prints source text and a caret below the location.
            diagnostic = native.stderr.splitlines()
            assert len(diagnostic) == 2 and diagnostic == interp.stderr.splitlines()[:2]
            assert native.returncode == 2 and b"E_RUNTIME_OVERFLOW" in diagnostic[0]
    for fixture in ("checked_arith", "buffer_room", "u64_full", "text_positions"):
        src = repo / "tests/pass" / (fixture + ".snru")
        run(saanru, "build", src, "--emit-c", c, "-o", app)
        run(saanru, "proofs", src, "-o", evidence)
        assert verify(c, evidence) > 0, fixture
print("guard identities, operation agreement, inventory completeness and negative controls passed")
