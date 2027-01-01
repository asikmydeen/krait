"""Black-box agent protocol checks. Pass the path of a built saanru binary."""

import json
from pathlib import Path
import subprocess
import sys
import tempfile

BIN = Path(sys.argv[1]).resolve()
SOURCE = """mod helper;
/// Curly } and café
fn value(x: i64) -> i64 requires { x >= 0 } ensures { result >= 0 } {
    // }
    if x == 0 { return 0; }
    x
}
fn test_value() {}
fn id<T>(x: T) -> T { x }
"""


def call(*args, error=None):
    proc = subprocess.run([BIN, "agent", *args], capture_output=True, text=True)
    records = [json.loads(line) for line in proc.stdout.splitlines()]
    assert records, (args, proc.stderr)
    last = records[-1]
    assert last["version"] == 1
    assert (proc.returncode, last["ok"]) == ((1, False) if error else (0, True)), (args, records)
    if error:
        assert last["code"] == error, records
    return records


with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp) / 'a"b.snru'
    dep = root.with_name("helper.snru")
    dep.write_text("fn zero() -> i64 ensures { result == 0 } { 0 }")
    for ending in ("\n", "\r\n", "\r"):
        raw = SOURCE.replace("\n", ending).encode()
        root.write_bytes(raw)
        entry = call("symbol", root, "value")[-1]["symbols"][0]
        assert raw[entry["body_start"]:entry["body_end"]] == entry["body"].encode()
    root.write_text(SOURCE)
    query = call("symbols", root, "--json")[-1]
    assert query["checked"], query
    rev = query["revision"]
    value, test, generic = query["symbols"]
    assert value["params"] == [{"name": "x", "type": "i64"}]
    assert value["return_type"] == "i64"
    assert value["body"].encode() == root.read_bytes()[value["body_start"]:value["body_end"]]
    assert value["body"].endswith("x\n}")
    assert not test["editable"] and not generic["editable"]
    assert call("symbol", root, "value")[-1]["symbols"] == [value]
    call("symbol", root, "missing", error="symbol")

    def edit(body, *flags, error=None, name="value", revision=rev):
        before = root.read_bytes()
        records = call("edit", root, name, "--revision", revision, "--body", body,
                       *flags, error=error)
        if error or "--apply" not in flags:
            assert before == root.read_bytes()
        return records

    call("edit", root, "value", "--apply", "--body", "{ x }", error="usage")
    edit("{ x }", "--apply", "--dry-run", error="usage")
    edit("{ x }", "--apply", "--no-check", error="usage")
    edit("{}", "--apply", name="test_value", error="protected")
    edit("{ x }", "--apply", name="id", error="protected")
    declaration = "fn value(x: i64) -> i64 { x }"
    message = "expected a braced function body; pass only `{ ... }` and omit the function signature"
    for mode in ("--apply", "--dry-run"):
        assert edit(declaration, mode, error="body") == [
            {"version": 1, "ok": False, "code": "body", "message": message}]
    candidate_file = root.with_suffix(".body")
    candidate_file.write_text("/// New implementation\n" + declaration + "\n")
    assert call("edit", root, "value", "--revision", rev, "--body-file", candidate_file,
                "--apply", error="body")[-1]["message"] == message
    assert root.read_bytes() == SOURCE.encode()
    alias = root.with_name("link.snru")
    alias.symlink_to(root)
    call("edit", alias, "value", "--revision", rev, "--body", declaration, "--apply", error="target")
    edit(declaration, "--apply", revision="stale", error="stale_revision")
    edit(declaration, "--apply", name="missing", error="symbol")
    edit(declaration, "--apply", name="test_value", error="protected")
    edit("fn incomplete(", "--apply", error="parse")
    edit("{ x } fn injected() {}", "--apply", error="body")
    edit("{", "--apply", error="parse")
    assert edit("{ true }", "--apply", error="check")[0]["code"] == "E_TYPE_MISMATCH"
    for body, flags, code in [
        ('{ print("}"); x }', ["--allow-effects", "none"], "E_EFFECT"),
        ("{ x + 1 }", ["--no-traps"], "E_UNPROVED_TRAP"),
        ("{ -1 }", ["--require-proved"], "E_UNPROVED_CONTRACT"),
    ]:
        assert edit(body, "--apply", *flags, error="policy")[0]["code"] == code
    assert edit('{ print("}"); x }')[-1]["symbol"]["analysis"]["effects"] == ["print"]
    dep.write_text(dep.read_text() + "\n")
    edit("{ x }", "--apply", error="stale_revision")
    dep.write_text(dep.read_text().rstrip())
    root.write_text(SOURCE + "// changed\n")
    edit("{ x }", "--apply", error="stale_revision")
    root.write_text(SOURCE)
    body = "{ 0 }"
    preview = edit(body, "--dry-run", "--require-proved")[-1]
    assert not preview["applied"] and preview["changed"]
    sibling = root.with_suffix(".snru.agent-tmp")
    sibling.write_text("busy")
    edit(body, "--apply", error="io")
    assert sibling.read_text() == "busy"
    sibling.unlink()
    replacement = root.with_suffix(".txt")
    replacement.write_text(body + "\n")
    receipt = call("edit", root, "value", "--revision", rev, "--body-file", replacement,
                   "--require-proved", "--apply")[-1]
    assert receipt["applied"] and not sibling.exists()
    assert root.read_text() == SOURCE.replace(value["body"], body)
    assert receipt["candidate_revision"] == preview["candidate_revision"] == call("symbols", root)[-1]["revision"]
    edit(body, "--apply", error="stale_revision")
    for file in ("LAWS.snru", "PROOFS.snru"):
        protected = root.with_name(file)
        protected.write_text(SOURCE)
        token = call("symbols", protected)[-1]["revision"]
        call("edit", protected, "value", "--revision", token, "--body", body,
             "--apply", error="protected")
        assert protected.read_text() == SOURCE
    root.write_text("fn bad() -> i64 { true }")
    broken = call("symbols", root)[-1]
    assert not broken["checked"]
    edit(body, "--require-contracts", "--apply", name="bad", revision=broken["revision"], error="policy")
    edit(body, "--apply", name="bad", revision=broken["revision"])
    assert call("symbols", root)[-1]["checked"]

print("agent edit checks passed")

with tempfile.TemporaryDirectory() as tmp:
    example = Path(__file__).resolve().parents[2] / 'examples' / 'laws'
    project = Path(tmp)
    for name in ['LAWS.snru', 'numbers.snru']:
        (project / name).write_bytes((example / name).read_bytes())
    impl = project / 'numbers.snru'
    original = impl.read_bytes()
    token = call("symbol", impl, "clamp")[-1]["revision"]
    opts = ['--revision', token, '--apply', '--laws', project / 'LAWS.snru',
            '--require', 'floor_zero,keep_positive']
    call('edit', impl, 'clamp', '--body', '{ 0 }', *opts, error='law')
    assert impl.read_bytes() == original
    body = '{ if x > 0 { return x; } return 0; }'
    result = call('edit', impl, 'clamp', '--body', body, *opts)[-1]
    assert result['applied'] and body in impl.read_text()
print('project law edit gate passed')
