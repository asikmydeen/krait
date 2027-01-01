"""Run process-level Saanru and Blood feature probes against isolated local projects."""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import tempfile


def invoke(args, cwd, expected=0, env=None):
    proc = subprocess.run(args, cwd=cwd, env=env, capture_output=True, text=True, timeout=90)
    if proc.returncode != expected:
        raise RuntimeError(f"{args} exited {proc.returncode}, expected {expected}\n{proc.stdout}{proc.stderr}")
    return proc.stdout, proc.stderr


def package(root, text):
    root.mkdir()
    (root / "package.blood").write_text('Package { name: "study", entry: "study.main" }\n')
    (root / "main.blood").write_text("namespace study\npub fn main() {}\n" + text)


def capabilities(binary, cwd):
    msgs = [{"id":1, "method":"initialize", "params":{"processId":None,"rootUri":cwd.as_uri(),"capabilities":{}}},
            {"method":"initialized","params":{}}, {"id":2,"method":"shutdown"}, {"method":"exit"}]
    def frame(item):
        data = json.dumps({"jsonrpc":"2.0", **item}).encode()
        return f"Content-Length: {len(data)}\r\n\r\n".encode() + data
    p = subprocess.run([binary, "lsp"], input=b"".join(map(frame, msgs)), cwd=cwd, capture_output=True, timeout=30)
    raw = p.stdout
    while raw:
        head, delim, tail = raw.partition(b"\r\n\r\n")
        if not delim:
            break
        n = int(re.search(rb"Content-Length:\s*(\d+)", head, re.I)[1])
        msg, raw = json.loads(tail[:n]), tail[n:]
        if msg.get("id") == 1:
            c = msg["result"]["capabilities"]
            return {k:c.get(k) for k in ("positionEncoding","documentSymbolProvider","foldingRangeProvider","workspaceSymbolProvider")}
    raise RuntimeError("missing LSP initialize response")


def blood_probe(tmp, binary):
    p = tmp / "services"
    package(p, '''
fn units(n: u64) -> u64 { n / 25 }
test "property" (seed: u64, mut draws: std.Tape) {
    let n = draws.pick(1000)
    assert units(n) * 25 >= n
}
test "time" { provide { std.sys.Clock.Fixed } { assert std.sys.Clock.now() == 0 } }
test "storage" { provide { std.sys.MemFs } {
    std.sys.write_text("meter", "17")?
    assert (std.sys.Fs.read_text("meter") ?? "") == "17"
} }
test "scheduling" { provide { std.tasks.Tasks.Deterministic } {
    let first = race {
        { std.tasks.sleep(std.time.millis(40))?; 40u64 },
        { std.tasks.sleep(std.time.millis(10))?; 10u64 },
    }
    assert first == 10u64
} }
''')
    def test(project, *args, code=0):
        out, err = invoke([binary, "test", *args, "--db", tmp / (project.name+"-db")], project, code)
        transcript = out + err
        counts = dict((k, int(v)) for k,v in re.findall(r"\b(picked|executed|cached|passed|failed|refused|listed)=(\d+)\b", transcript))
        counts.setdefault("cached", 0)
        if not {"picked","executed","passed","failed"} <= counts.keys():
            raise ValueError(transcript)
        return transcript, counts
    report = {"capabilities":capabilities(binary,p), "list":test(p,"--list")[1]}
    for name, extra in [("time",[]),("storage",[]),("scheduling",["--engine","vm"])]:
        _, counts = test(p,"-k",name,*extra)
        if (counts["picked"],counts["executed"], counts["passed"]) != (1,1,1):
            raise AssertionError(counts)
        report[name] = counts
    source, report["property"] = test(p,"-k","property","--engine","vm","--seed","0",code=1)
    original = re.search(r"original: ([^\n]+)",source)[1].strip()
    reduced = re.search(r"reduced: ([^\n]+)",source)[1].strip()
    replay, report["replay"] = test(p,"--replay",reduced,"--engine","vm",code=1)
    if re.search(r"assertion_failed: 0 < 1\b", replay) is None or original == reduced:
        raise AssertionError((source,replay))
    report["witness"] = {"original":original, "reduced":reduced, "replay_diagnostic":"assertion_failed: 0 < 1"}
    reach = tmp / "reuse"
    package(reach, "")
    body = reach / "numbers.blood"
    before = "namespace study\npub fn plus_one(x: u64) -> u64 { x + 1 }\n"
    (reach / "numbers_tests.blood").write_text('namespace study\ntest "caller" { assert plus_one(8) == 9 }\n')
    (reach / "other_tests.blood").write_text('namespace study\ntest "independent" { assert 3u64 + 4 == 7 }\n')
    report["test_verdicts"] = {}
    for label, src, code, expected in [
            ("fresh",before,0,(2,0,2,0)), ("unchanged",None,0,(0,2,2,0)),
            ("changed",before.replace("x + 1","x + 2"),1,(1,1,1,1)), ("restored",before,0,(0,2,2,0))]:
        if src is not None:
            body.write_text(src)
        _, counts = test(reach,code=code)
        if tuple(counts[k] for k in ("executed","cached","passed","failed")) != expected:
            raise AssertionError((label,counts))
        report["test_verdicts"][label] = counts
    return report


def saanru_probe(tmp, binary, checkout, is_port):
    p = tmp / ("ports" if is_port else "main")
    p.mkdir()
    env = {**os.environ, "SAANRU_CACHE":str(p/"cache")}
    entry = p / "suite.snru"
    body = p / "numbers.snru"
    before = "fn plus_one(x: i64) -> i64 { x + 1 }\n"
    body.write_text(before)
    entry.write_text('mod numbers;\nfn main() {}\n'
                     'fn test_caller() { assert(numbers::plus_one(8) == 9, "caller"); }\n'
                     'fn test_independent() { assert(3 + 4 == 7, "independent"); }\n')
    def run(*args, code=0):
        return invoke([binary,*args], p, code, env)
    report = {"capabilities":capabilities(binary,p),"test_verdicts":{}}
    for label, src, code in [("fresh",before,0),("unchanged",None,0),("changed",before.replace("x + 1","x + 2"),1),("restored",before,0)]:
        if src is not None:
            body.write_text(src)
        out, _ = run("test",entry,"--json",code=code)
        rows = [json.loads(s) for s in out.splitlines()]
        status = {"test_caller": "failed" if code else "ok", "test_independent": "ok"}
        if (len(rows) != 3 or rows[-1] != {"tests":2, "failed":code}
                or {r["test"]: r["status"] for r in rows[:-1]} != status):
            raise AssertionError((label, rows))
        for row in rows[:-1]:
            if "file" in row:
                row["file"] = str(Path(row["file"]).relative_to(p))
        report["test_verdicts"][label] = rows
    for key, args in {"list":["test",entry,"--list"], "filter":["test",entry,"--filter","test_caller","--exact"], "timings":["check",entry,"--json","--timings"]}.items():
        out, err = run(*args,code=int(not is_port))
        if is_port:
            if key == "list": ok = set(out.splitlines()) == {"test_caller","test_independent"}
            elif key == "filter": ok = "test_caller" in out and "test_independent" not in out
            else: ok = any(json.loads(s).get("event") == "timings" for s in err.splitlines())
            if not ok: raise AssertionError((key,out,err))
        elif "unknown flag" not in out + err: raise AssertionError((key,out,err))
        report[key] = {"accepted":is_port}
    for name in ("model_i64","testing_i64"):
        fixture = p / (name+".snru")
        fixture.write_bytes((checkout/"tests/pass"/fixture.name).read_bytes())
        target = (checkout/"tests/pass"/(name+".out")).read_text()
        for engine, flags in [("native",[]),("interp",["--interp"])]:
            out, err = run("run",*flags,fixture,code=int(not is_port))
            if is_port and out != target: raise AssertionError((name,engine,out,err))
            if not is_port and "unresolved import" not in err: raise AssertionError(err)
            report[name+"_"+engine] = {"matches_golden":out==target}
    return report


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("main","ports","blood","port_checkout"):
        parser.add_argument("--"+name.replace("_","-"), type=lambda p:Path(p).resolve(strict=True), required=True)
    a = parser.parse_args()
    with tempfile.TemporaryDirectory(prefix="feature-claims-") as t:
        d = Path(t)
        print(json.dumps({"main":saanru_probe(d,a.main,a.port_checkout,False), "ports":saanru_probe(d,a.ports,a.port_checkout,True),
                          "blood":blood_probe(d,a.blood)},indent=2))
