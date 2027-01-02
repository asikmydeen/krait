#!/usr/bin/env python3
"""Drives `saanru lsp` over stdio and checks the protocol subset we support."""

import io
import json
import os
import subprocess
from pathlib import Path
import tempfile
import sys

BIN = str(Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else
          Path(__file__).resolve().parents[1] / "target/release/saanru")


def frame(obj):
    body = json.dumps(obj).encode()
    return b"Content-Length: %d\r\n\r\n" % len(body) + body


def read_msg(f):
    headers = {}
    while True:
        line = f.readline()
        if not line:
            return None
        line = line.decode().strip()
        if not line:
            break
        k, v = line.split(":", 1)
        headers[k.strip().lower()] = v.strip()
    return json.loads(f.read(int(headers["content-length"])))


proc = subprocess.Popen([BIN, "lsp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE)


def send(obj):
    proc.stdin.write(frame(obj))
    proc.stdin.flush()


def recv():
    return read_msg(proc.stdout)


failures = []


def check(name, cond, detail=""):
    if not cond:
        failures.append("%s: %s" % (name, detail))


scratch = tempfile.TemporaryDirectory(prefix="saanru-lsp-")
disk = Path(scratch.name) / "not saved.snru"
disk.write_text("fn disk_only() {}\n")
uri = disk.as_uri()
bad = "fn add(a: i64) -> i64 {\n    return a + true;\n}\n\nfn main() {\n    println(add(1));\n}\n"
good = "fn add(a: i64) -> i64 {\n    return a + 1;\n}\n\nfn main() {\n    println(add(1));\n}\n"

root = Path(scratch.name)
outside = tempfile.TemporaryDirectory(prefix="saanru-lsp-outside-")
away = Path(outside.name)
other = root / "other é %.snru"
other.write_text("fn disk_function() {}\n")
(away / "external.snru").write_text("fn outside_boundary() {}\n")
if hasattr(os, "symlink") and os.name == "posix":
    (root / "linked").symlink_to(away, target_is_directory=True)
(root / "target").mkdir()
(root / "target" / "generated.snru").write_text("fn hidden_generated() {}\n")
send({"jsonrpc": "2.0", "id": 1, "method": "initialize",
      "params": {"workspaceFolders": [{"uri": root.as_uri(), "name":"root"}], "rootUri": away.as_uri(),
                 "capabilities": {"workspace":{"workspaceEdit":{"documentChanges":True}}}}})
r = recv()
check("initialize", r and r.get("id") == 1 and "capabilities" in (r.get("result") or {}), r)

caps = r["result"]["capabilities"]
check("document capabilities", caps.get("positionEncoding") == "utf-16" and
      caps.get("renameProvider", {}).get("prepareProvider") and caps.get("documentSymbolProvider") and caps.get("foldingRangeProvider") and caps.get("workspaceSymbolProvider"), caps)

send({"jsonrpc": "2.0", "method": "initialized", "params": {}})

send({"jsonrpc": "2.0", "method": "textDocument/didOpen",
      "params": {"textDocument": {"uri": uri, "languageId": "saanru", "version": 1, "text": bad}}})
r = recv()
check("diagnostics on open",
      r and r.get("method") == "textDocument/publishDiagnostics" and len(r["params"]["diagnostics"]) >= 1, r)

send({"jsonrpc": "2.0", "method": "textDocument/didChange",
      "params": {"textDocument": {"uri": uri, "version": 2}, "contentChanges": [{"text": good}]}})
r = recv()
check("diagnostics cleared after fix", r and r["params"]["diagnostics"] == [], r)

send({"jsonrpc": "2.0", "id": 2, "method": "textDocument/hover",
      "params": {"textDocument": {"uri": uri}, "position": {"line": 5, "character": 13}}})
r = recv()
check("hover shows the signature", r and r.get("id") == 2 and "fn add" in json.dumps(r.get("result")), r)

send({"jsonrpc": "2.0", "id": 3, "method": "textDocument/definition",
      "params": {"textDocument": {"uri": uri}, "position": {"line": 5, "character": 13}}})
r = recv()
check("definition points at the declaration",
      r and r.get("id") == 3 and (r.get("result") or {}).get("range", {}).get("start", {}).get("line") == 0, r)

def change(text):
    send({"jsonrpc": "2.0", "method": "textDocument/didChange",
          "params": {"textDocument": {"uri": uri}, "contentChanges": [{"text": text}]}})
    return recv()["params"]["diagnostics"]


def request(method, **extra):
    send({"jsonrpc": "2.0", "id": 7, "method": "textDocument/" + method,
          "params": {"textDocument": {"uri": uri}, **extra}})
    return recv()["result"]


def utf16(text):
    return len(text.encode("utf-16-le")) // 2


for ending in ("\n", "\r\n", "\r"):
    lines = ["fn main() {", "    // note", '    println("🥝", absent);', "}"]
    diags = change(ending.join(lines))
    pos = {"line": 2, "character": utf16(lines[2].split("absent")[0])}
    check("line endings and UTF-16 diagnostic", any(d["range"]["start"] == pos for d in diags), diags)

# Top-level symbols and methods come from the unsaved document even when type checking fails.
outline = [
    'const WORD: str = "🥝"; fn add() -> i64 { return 3; }',
    "struct Count { n: i64 }",
    "enum Day { Morning, Night }",
    "trait Read { fn value(&self) -> i64; }",
    "impl Read for Count { fn value(&self) -> i64 { return self.n; } }",
    "extern js fn outer() -> i64 {",
    '  const factory = () => { return { inside: "}" }; };',
    "  return 9;",
    "}",
    "fn main() {",                         # line 9
    '    println("🥝"); if true {',
    '        println("}"); // { sole comment brace',
    "    }",
    '    println(r#"{"#);',                # raw string has an unmatched brace
    "    undefined_name();",               # type error leaves syntax valid
    "}",
    "mod local;",
]
change("\r\n".join(outline))
symbols = request("documentSymbol")
names = [(s["name"], s["kind"], s.get("containerName")) for s in symbols]
check("parsed flat document outline", names == [
    ("WORD",14,None), ("add",12,None), ("Count",23,None), ("Day",10,None), ("Read",11,None),
    ("value",6,"Read"), ("value",6,"Read for Count"), ("outer",12,None), ("main",12,None),
    ("local",2,None)], names)
for symbol in symbols:
    loc = symbol["location"]
    start, end = loc["range"]["start"], loc["range"]["end"]
    raw = outline[start["line"]].encode("utf-16-le")
    selected = raw[2*start["character"]:2*end["character"]].decode("utf-16-le")
    check("exact name range for " + symbol["name"], start["line"] == end["line"] and
          loc["uri"] == uri and selected == symbol["name"], loc)
folds = request("foldingRange")
check("matched nested, foreign and ignored literal/comment braces",
      [(f["startLine"], f["endLine"]) for f in folds] == [(5,8),(9,15),(10,12)], folds)

# The lexer can still identify complete blocks in a file with incomplete outer syntax.
change("fn unfinished() {\n  if true {\n    println(0);\n  }\n")
check("no stale symbols for invalid syntax", request("documentSymbol") == [])
check("matched inner folds survive incomplete outer block",
      request("foldingRange") == [{"startLine":1, "endLine":3}])
change('fn unfinished() { "unclosed')
check("invalid tokens clear folds and symbols", request("foldingRange") == [] and request("documentSymbol") == [])

# JSON escaping of astral characters must agree with raw UTF-8, including existing LSP calls.
prefix = 'fn main() { println("🥝🥝🥝"); '
text = prefix + 'add(); } fn add() {}'
check("valid unicode overlay", change(text) == [])
call = {"line": 0, "character": utf16(prefix) + 1}
check("hover reads UTF-16 cursor", "fn add" in json.dumps(request("hover", position=call)))
inside_emoji = {"line": 0, "character": utf16(prefix[:prefix.index("🥝")]) + 1}
check("no symbol halfway through a surrogate pair", request("hover", position=inside_emoji) is None)
definition = request("definition", position=call)
check("definition reports UTF-16", definition is not None and
      definition["range"]["start"] == {"line":0, "character":utf16(text[:text.index("fn add")])}, definition)
diagnostics = change(prefix + 'unknown(); }')
check("diagnostic uses UTF-16", diagnostics and
      diagnostics[0]["range"]["start"] == {"line":0, "character":utf16(prefix + "unknown")}, diagnostics)

send({"jsonrpc":"2.0", "method":"textDocument/didClose", "params":{"textDocument":{"uri":uri}}})
recv()
check("closed document has no symbols or folds", request("documentSymbol") == [] and request("foldingRange") == [])
check("editor requests preserve disk source", disk.read_text() == "fn disk_only() {}\n")
def workspace(query):
    send({"jsonrpc":"2.0", "id":12, "method":"workspace/symbol", "params":{"query":query}})
    return recv()

def names(query):
    return [item["name"] for item in workspace(query)["result"]]

check("workspace uses saved file after close", names("DISK_") == ["disk_function","disk_only"])
check("workspace URI escapes UTF-8", workspace("function")["result"][0]["location"]["uri"] == other.as_uri())
check("source boundaries", names("hidden_generated") == [] and names("outside_boundary") == [])
check("invalid query gets protocol error", workspace(None)["error"]["code"] == -32602)
other.write_text("fn edit_function() {}\n")
check("changed file refreshed", names("function") == ["edit_function"])
moved = other.with_name("renamed.snru")
other.rename(moved)
check("workspace moves location on rename", workspace("function")["result"][0]["location"]["uri"] == moved.as_uri())
moved.unlink()
check("workspace forgets deleted file", names("function") == [])
unsaved = (root/"draft.snru").as_uri()
def open_doc(target, contents):
    send({"jsonrpc":"2.0", "method":"textDocument/didOpen",
          "params":{"textDocument":{"uri":target,"languageId":"saanru","version":1,"text":contents}}})
    recv()

open_doc(unsaved,"fn brand_new() {}")
open_doc(uri,"fn in_buffer() {}")
open_doc((away/"draft.snru").as_uri(),"fn outside_buffer() {}")
check("editors override disk and supply new files", names("") == ["brand_new","in_buffer"])
def folders(added, removed):
    data = lambda paths: [{"uri":p.as_uri(),"name":p.name} for p in paths]
    send({"jsonrpc":"2.0","method":"workspace/didChangeWorkspaceFolders",
          "params":{"event":{"added":data(added),"removed":data(removed)}}})
folders([away], [root])
check("changed workspace folders", names("") == ["outside_boundary","outside_buffer"])
folders([], [away])
check("empty workspace folders", names("") == [])
folders([root], [])
send({"jsonrpc":"2.0", "method":"textDocument/didClose", "params":{"textDocument":{"uri":uri}}})
recv()
(root/"many.snru").write_text("".join(f"fn f_{n:03d}() {{}}\n" for n in reversed(range(220))))
check("deterministic limit", names("f_") == [f"f_{n:03d}" for n in range(200)])
# The entry and a child both have unsaved changes. A third module exists only in the editor.
project = root / "order app"
src = project / "src"
src.mkdir(parents=True)
(project / "saanru.toml").write_text('[package]\nname = "orders"\n')
entry = src / "main.snru"
rates = src / "rates.snru"
other_rates = src / "other.snru"
entry.write_text("fn main() {}\n")
rates.write_text("fn removed_on_disk() {}\n")
entry_text = """mod rates;
mod other;
use rates::{price, FEE};
use rates::price as amount;
fn shadow(price: i64) -> i64 { return price; }
fn main() {
    let local_fee = 9;
    println("🥝 price", price(1), rates::price(FEE), amount(2), other::price(), local_fee);
}
"""
rates_text = """const FEE: i64 = 3;
fn price(n: i64) -> i64 { return n + FEE; }
fn twice() -> i64 { return (price)(price(1)); }
fn note() -> String { return f"price {{FEE}}: {price(2):>4} of {FEE}"; }
"""
other_text = "fn price() -> i64 { return 99; }\nextern js fn raw_amount() -> i64 { return 8; }\n"
open_doc(entry.as_uri(), entry_text)
open_doc(rates.as_uri(), rates_text)
open_doc(other_rates.as_uri(), other_text)

def rename_at(file, text, line, needle, method, new=None):
    prefix, name = needle.split("|")
    source = text.splitlines()[line]
    col = utf16(source[:source.index(prefix + name) + len(prefix)])
    params = {"textDocument":{"uri":file.as_uri()}, "position":{"line":line, "character":col}}
    if new is not None:
        params["newName"] = new
    send({"jsonrpc":"2.0","id":20,"method":"textDocument/"+method,"params":params})
    return recv()

def apply(text, edits):
    lines = text.splitlines(keepends=True)
    for edit in sorted(edits, key=lambda e: tuple(e["range"]["start"][k] for k in ("line", "character")), reverse=True):
        start, end = edit["range"]["start"], edit["range"]["end"]
        n = start["line"]
        check("single line edit", n == end["line"])
        raw = lines[n].encode("utf-16-le")
        lines[n] = (raw[:2*start["character"]] + edit["newText"].encode("utf-16-le") + raw[2*end["character"]:]).decode("utf-16-le")
    return "".join(lines)

def preview(message, texts):
    changed = {}
    for doc in message.get("result", {}).get("documentChanges", []):
        loc = doc["textDocument"]
        check("rename returns buffer version", loc["version"] == 1, loc)
        target = loc["uri"]
        changed[target] = apply(texts[target], doc["edits"])
    return changed

texts = {entry.as_uri():entry_text, rates.as_uri():rates_text, other_rates.as_uri():other_text}
prep = rename_at(entry, entry_text, 7, "rates::|price", "prepareRename")
check("rename prepares exact reference", (prep.get("result") or {}).get("placeholder") == "price", prep)
message = rename_at(entry, entry_text, 7, "rates::|price", "rename", "net_price")
expected_entry = entry_text.replace("{price,", "{net_price,").replace("rates::price", "rates::net_price").replace(" price(1)", " net_price(1)")
check("multi-file preview matches compiler bindings, aliases and UTF-16",
      preview(message, texts) == {entry.as_uri():expected_entry, rates.as_uri():rates_text.replace("price(", "net_price(").replace("(price)", "(net_price)")}, message)
check("rename preview never writes to files", entry.read_text() == "fn main() {}\n" and rates.read_text() == "fn removed_on_disk() {}\n" and not other_rates.exists())
const_edit = rename_at(rates, rates_text, 0, "const |FEE", "rename", "RATE")
check("rename reaches constant in grouped imports and expressions",
      preview(const_edit, texts) == {entry.as_uri():entry_text.replace("FEE", "RATE"), rates.as_uri():rates_text.replace("FEE", "RATE").replace("{{RATE}}", "{{FEE}}")}, const_edit)
capture = rename_at(rates, rates_text, 0, "const |FEE", "rename", "local_fee")
check("reject capture even when both values type check", "error" in capture, capture)
for line, needle in [(4, "return |price"), (7, "|amount("), (7, '🥝 |price'), (5, "fn |main")]:
    refused = rename_at(entry, entry_text, line, needle, "prepareRename")
    check("unsupported rename refused " + needle, refused.get("result") is None, refused)
foreign = rename_at(other_rates, other_text, 1, "fn |raw_amount", "prepareRename")
check("refuse a foreign declaration with a generated Saanru body", foreign.get("result") is None, foreign)
collision = rename_at(rates, rates_text, 1, "fn |price", "rename", "twice")
check("refuse an existing declaration", "error" in collision, collision)
invalid = rename_at(rates, rates_text, 1, "fn |price", "rename", "fn")
check("invalid declaration name refused", "error" in invalid, invalid)
send({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
    "textDocument":{"uri":other_rates.as_uri(),"version":2},"contentChanges":[{"text":"fn broken {"}]}})
recv()
broken = rename_at(rates, rates_text, 1, "fn |price", "rename", "new_price")
check("rename checks the current unsaved module graph", "error" in broken, broken)
scratch.cleanup()
outside.cleanup()

send({"jsonrpc": "2.0", "id": 9, "method": "shutdown", "params": {}})
r = recv()
check("shutdown", r and r.get("id") == 9, r)

send({"jsonrpc": "2.0", "method": "exit", "params": {}})
proc.stdin.close()
try:
    proc.wait(timeout=60)
except subprocess.TimeoutExpired:
    proc.kill()

if proc.returncode != 0:
    failures.append("server exit code: %s" % proc.returncode)


def talk(init, messages, cwd=None):
    """Answers of a new server to `messages`, by id, and what it published, by URI."""
    data = [{"id":0, "method":"initialize", "params":init}, *messages, {"id":"end", "method":"shutdown"}, {"method":"exit"}]
    ran = subprocess.run([BIN, "lsp"], input=b"".join(m if isinstance(m, bytes) else frame({"jsonrpc":"2.0", **m}) for m in data),
                         stdout=subprocess.PIPE, stderr=subprocess.PIPE, timeout=600, cwd=cwd)
    check("server survives", ran.returncode == 0, ran.stderr[-300:])
    answers, published = {}, {}
    out = io.BytesIO(ran.stdout)
    while (m := read_msg(out)) is not None:
        if "id" in m:
            answers[m["id"]] = m
        else:
            published[m["params"]["uri"]] = m["params"]["diagnostics"]
    check("server answers to the end", "end" in answers, answers)
    return answers, published


def opening(uri, text):
    return {"method":"textDocument/didOpen", "params":{"textDocument":{"uri":uri, "languageId":"saanru", "version":1, "text":text}}}


def asking(method, uri, line, character, **more):
    return {"id":1, "method":"textDocument/" + method,
            "params":{"textDocument":{"uri":uri}, "position":{"line":line, "character":character}, **more}}


def write_files(base, files):
    for name, text in files.items():
        (base / name).parent.mkdir(parents=True, exist_ok=True)
        (base / name).write_text(text)


def rename_f(base, files, at="util.snru", new="gg", init=None, buffers=None):
    """Renames the `f` that `at` starts with. Gives the files that change, or the message."""
    write_files(base, files)
    buffers = {at:files[at], **(buffers or {})}
    init = {"workspaceFolders":[{"uri":base.as_uri(), "name":"p"}]} if init is None else init
    answer = talk(init, [*(opening((base / n).as_uri(), t) for n, t in buffers.items()),
                         asking("rename", (base / at).as_uri(), 0, 3, newName=new)])[0][1]
    if "error" in answer:
        return answer["error"]["message"]
    texts = {(base / n).as_uri():(n, t) for n, t in {**files, **buffers}.items()}
    return {texts[u][0]:apply(texts[u][1], edits) for u, edits in answer["result"]["changes"].items()}


def checks(path, *flags):
    ran = subprocess.run([BIN, "check", str(path), *flags], stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
    check("%s checks after the rename" % path.name, ran.returncode == 0, ran.stdout)


UTIL = "fn f(x: i64) -> i64 { return x + 1; }\n"
MAIN = "mod util;\nfn main() { println(util::f(1)); }\n"
LIB = "mod util;\nfn api(x: i64) -> i64 { return util::f(x); }\n"
with tempfile.TemporaryDirectory(prefix="saanru-roots-") as d:
    d = Path(d).resolve()
    renamed = lambda files: {n:t.replace("fn f(", "fn gg(").replace("::f(", "::gg(") for n, t in files.items()}

    # Without a manifest the document is a root, and so is what loads it.
    plain = {"main.snru":MAIN, "util.snru":UTIL}
    got = rename_f(d / "plain", plain)
    check("rename from inside a module edits what loads it", got == renamed(plain), got)
    write_files(d / "plain", got if isinstance(got, dict) else {})
    checks(d / "plain" / "main.snru")
    for name, init in [("null", {"workspaceFolders":None}), ("empty", {"workspaceFolders":[]}),
                       ("empty list and root", {"workspaceFolders":[], "rootUri":(d / "empty list and root").as_uri()})]:
        got = rename_f(d / name, plain, init=init)
        check("rename with folders: " + name, got == renamed(plain), got)
    got = rename_f(d / "unsaved", {"util.snru":UTIL}, buffers={"main.snru":MAIN})
    check("an unsaved program is a root", got == renamed(plain), got)
    # `part.snru` only checks inside the program, which has the module that it names.
    inside = {"main.snru":"mod part;\nmod util;\nfn main() { println(part::f(1)); }\n",
              "part.snru":"fn f(x: i64) -> i64 { return util::one(x); }\n", "util.snru":"fn one(x: i64) -> i64 { return x; }\n"}
    got = rename_f(d / "inside", inside, at="part.snru")
    check("rename from a module that is no program", got == {n:t for n, t in renamed(inside).items() if n != "util.snru"}, got)
    # The name of a builtin: the compiler has the function as `self::min`.
    builtin = {n:t.replace("f(", "min(") for n, t in plain.items()}
    got = rename_f(d / "builtin", builtin)
    check("rename away from the name of a builtin",
          got == {n:t.replace("fn min(", "fn gg(").replace("::min(", "::gg(") for n, t in builtin.items()}, got)

    # An entry, a library, and a test in a file of its own. `part.snru` is a module of the test,
    # and in the program of the test the function has a longer path.
    package = {"saanru.toml":'[package]\nname = "p"\n', "src/main.snru":MAIN, "src/lib.snru":LIB, "src/util.snru":UTIL,
               "src/t.snru":"mod part;\nfn test_f() { assert(part::twice(1) == 3, \"twice\"); }\n",
               "src/part.snru":"mod util;\nfn twice(x: i64) -> i64 { return util::f(x) + 1; }\n",
               "target/old.snru":MAIN}
    got = rename_f(d / "package", package, at="src/util.snru")
    edited = {n:t for n, t in renamed(package).items() if n in ("src/main.snru", "src/lib.snru", "src/util.snru", "src/part.snru")}
    check("rename edits every program of a package", got == edited, got)
    write_files(d / "package", got if isinstance(got, dict) else {})
    checks(d / "package" / "src/main.snru")
    checks(d / "package" / "src/lib.snru", "--lib")
    checks(d / "package" / "src/t.snru", "--lib")

    # A broken program counts if it has the name.
    for name, text in [("type error", "mod util;\nfn test_f() { let y: bool = util::f(1); }\n"),
                       ("no module", "mod nowhere;\nfn test_f() { util::f(1); }\n"),
                       ("no syntax", "mod util;\nfn test_f() { util::f(1);\n"),
                       ("no tokens", 'mod util;\nfn test_f() { util::f(1); "\n')]:
        got = rename_f(d / ("broken " + name), {**package, "src/t.snru":text}, at="src/util.snru")
        check("refuse for a broken program: " + name,
              got == "`src/t.snru` also has `f` and does not check; fix it first, or rename by hand", got)
    got = rename_f(d / "broken elsewhere", {**package, "src/t.snru":"mod util;\nfn test_g() { let y: bool = 1; }\n",
                                            "src/part.snru":"fn twice() {}\n"}, at="src/util.snru")
    check("a broken program without the name does not matter",
          got == {n:t for n, t in edited.items() if n != "src/part.snru"}, got)
    got = rename_f(d / "broken module", {**package, "src/t.snru":"mod util;\nmod part;\nfn test_g() { let y: bool = 1; }\n",
                                         "src/part.snru":"fn twice(x: i64) -> i64 { return util::f(x); }\n"}, at="src/util.snru")
    check("refuse for a module that only a broken program loads", isinstance(got, str) and "`src/part.snru`" in got and "`src/t.snru`" in got, got)
    got = rename_f(d / "broken library", {**package, "src/lib.snru":"fn api() -> i64 { return true; }\n"}, at="src/util.snru")
    check("a broken library refuses", isinstance(got, str) and "return" in got, got)

    # `gg` is free in the entry and the library, and taken in the test.
    got = rename_f(d / "capture", {**package, "src/t.snru":"mod util;\nuse util::f;\nfn gg(x: i64) -> i64 { return x; }\nfn test_f() { assert(f(1) == gg(2), \"f\"); }\n"},
                   at="src/util.snru")
    check("a conflict in another root refuses", isinstance(got, str) and "does not check" not in got, got)
    # In each program `f` is that of its own first file.
    shared = {"saanru.toml":package["saanru.toml"], "src/shared.snru":"fn g() -> i64 { return f(); }\n",
              "src/main.snru":"fn f() -> i64 { return 1; }\nmod shared;\nfn main() { println(shared::g()); }\n",
              "src/lib.snru":"fn f() -> i64 { return 2; }\nmod shared;\n"}
    got = rename_f(d / "shared", shared, at="src/main.snru")
    check("refuse a reference with two meanings", isinstance(got, str) and "disagree" in got, got)

    # Paths that are not escaped as they should be. The module has to be found.
    for folder, shape in [("sub", "file://{0}/sub/../sub/main.snru"), ("a#b", "file://{0}/a#b/main.snru"),
                          ("a?b", "file://{0}/a?b/main.snru"), ("a%x é", "file://{0}/a%x %C3%A9/main.snru"),
                          ("four", "file:///{0}/four/main.snru")]:
        write_files(d / folder, plain)
        odd = shape.format(d)
        answers, published = talk({}, [opening(odd, MAIN), asking("hover", odd, 1, 27)])
        check("modules are found from " + shape, published.get(odd) == [] and "fn util::f" in json.dumps(answers[1]), (answers, published))

    # The place of a function is in its own file, with the columns of that file.
    where = d / "definition"
    unicode_util = 'fn first() { println("🥝"); } fn f(x: i64) -> i64 { return x; }\n'
    write_files(where, {"main.snru":MAIN, "util.snru":unicode_util})
    main_uri, util_uri = (where / "main.snru").as_uri(), (where / "util.snru").as_uri()
    column = utf16(unicode_util[:unicode_util.index("fn f(")])
    for name, buffers in [("disk", []), ("buffer", [opening(util_uri, unicode_util)])]:
        got = talk({}, [opening(main_uri, MAIN), *buffers, asking("definition", main_uri, 1, 27)])[0][1]["result"]
        check("definition in another module, from " + name,
              got and got["uri"] == util_uri and got["range"]["start"] == {"line":0, "character":column}, got)
    with_std = 'mod std;\nfn main() { println(std::str::is_at("ab", "b", 1)); }\n'
    # The repository has a `std` of its own, which a server that is started in it would find.
    answers, published = talk({}, [opening(main_uri, with_std), asking("definition", main_uri, 1, 34),
                                   {**asking("hover", main_uri, 1, 34), "id":2}], cwd=where)
    check("the library in the compiler is no place", published[main_uri] == [] and "is_at" in json.dumps(answers[2]) and answers[1]["result"] is None, (answers, published))

    # What a class does, and where its CSS is.
    where = d / "classes"
    view = 'mod std;\nuse std::ui::Ui;\nfn view() -> Ui<i64> { ui { text("é a", class = "p-4 hover:bg-red") } }\nfn main() {}\n'
    sheet = "/* one\n   two */\n.p-4 {\n  padding: 16px;\n  margin: 0;\n}\n.hover\\:bg-red:hover { background: red }\n"
    write_files(where, {"saanru.toml":'[package]\nname = "p"\n[ui]\nstyles = ["src/a.css"]\n', "src/a.css":sheet, "src/main.snru":view})
    view_uri = (where / "src/main.snru").as_uri()
    line = view.splitlines()[2]
    at = {name: utf16(line[:line.index(name)]) for name in ("p-4", "hover:", "é", "class")}
    answers, published = talk({}, [opening(view_uri, view), asking("hover", view_uri, 2, at["p-4"] + 1), {**asking("definition", view_uri, 2, at["p-4"]), "id":2},
                                   {**asking("hover", view_uri, 2, at["hover:"] + 11), "id":3}, {**asking("hover", view_uri, 2, at["é"]), "id":4},
                                   {**asking("hover", view_uri, 2, at["class"]), "id":5}, {**asking("hover", view_uri, 2, at["p-4"] + 3), "id":6}])
    text = lambda i: answers[i]["result"] and answers[i]["result"]["contents"]["value"]
    check("hover shows the CSS of a class", published[view_uri] == [] and text(1) == "```css\n.p-4 {\n  padding: 16px;\n  margin: 0;\n}\n```", (published, answers))
    got = answers[2]["result"]
    check("the definition of a class", got and got["uri"] == (where / "src/a.css").as_uri() and got["range"]["start"]["line"] == 3, got)
    check("hover on a class with a state", "background: red" in (text(3) or ""), answers[3])
    check("no class at other places", [text(i) for i in (4, 5, 6)] == [None] * 3, answers)

    # Values that are too deep are no messages. The next one is answered.
    deep = b'{"a":' + b"[" * 200000
    fine = b'{"jsonrpc":"2.0","id":5,"method":"shutdown","params":' + b"[" * 100 + b"]" * 100 + b"}"
    answers, _ = talk({}, [b"Content-Length: %d\r\n\r\n" % len(m) + m for m in (deep, fine)])
    check("a nested message below the limit", 5 in answers, answers)
    (d / "deep.json").write_bytes(deep)
    ran = subprocess.run([BIN, "agent", "api-diff", str(d / "deep.json"), str(d / "deep.json")], stdout=subprocess.PIPE, stderr=subprocess.PIPE)
    check("a nested snapshot is an error", ran.returncode in (1, 2) and b"overflowed" not in ran.stderr, (ran.returncode, ran.stdout, ran.stderr))

if failures:
    print("FAIL (lsp):")
    for f in failures:
        print("    " + f)
    sys.exit(1)
print("lsp ok")
