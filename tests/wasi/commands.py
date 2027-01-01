"""Build whole Saanru commands and run them through independent WASI and browser hosts."""
import base64
import html
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path

here = Path(__file__).resolve().parent
saanru = Path(sys.argv[1]).resolve()
runtime = os.environ.get("WASMTIME") or shutil.which("wasmtime")
browser = (os.environ.get("CHROME") or shutil.which("google-chrome") or shutil.which("chromium")
           or "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
if not runtime or not Path(browser).is_file():
    sys.exit("set WASMTIME and CHROME to run both application hosts")


def build(source, out, *flags, ok=True):
    result = subprocess.run([saanru, "build", source, "--target", "wasm32-wasip1", "-o", out, *flags],
                            text=True, capture_output=True, timeout=90)
    assert result.returncode == (0 if ok else 1), result
    return result.stdout + result.stderr


with tempfile.TemporaryDirectory(prefix="saanru wasi ") as folder:
    tmp = Path(folder)
    sample = "東京\nSaanru!\n"
    size = len(sample.encode())
    expected = str(size) + "\n"
    module = tmp / "input.wasm"
    build(here / "main.snru", module)
    assert subprocess.check_output([runtime, module], input=sample, text=True) == expected
    assert subprocess.check_output([saanru, "run", "--interp", here / "main.snru"], input=sample, text=True) == expected
    # Exercise the same 32 dynamic lanes with both Wasm compilation modes. The
    # independent integer oracle keeps the widening and wrapping rules explicit.
    for name, flags in [("scalar", "-O3 -mno-simd128"), ("simd", "-O3 -msimd128")]:
        shifts = tmp / (name + ".wasm")
        build(here.parent / "pass/narrow_shift_lanes.snru", shifts, "--cc-flags", flags)
        for seed in (13, 81):
            sums = []
            for shift in (0, 1, 5, 7, 8, 15):
                sums.append(sum((i + 1) * ((((seed + 37*i) << shift) & 255)
                                + (((seed*211 + 401*i) << shift) & 65535)) for i in range(32)))
            assert subprocess.check_output([runtime, shifts, str(seed)], text=True).splitlines() == list(map(str, sums))
    # A C array of pointers uses four-byte slots in this host.
    columns = here.parent / "native/pointer_columns.snru"
    table = tmp / "columns.wasm"
    build(columns, table, "--cc-flags", "tests/native/pointer_size.c")
    assert subprocess.check_output([runtime, table]) == columns.with_suffix(".out").read_bytes()
    # The library, with what it has for other languages left out.
    source = tmp / "library.snru"
    source.write_text('''mod std;
use std::map::Map;
use std::vec::Vec;
fn main() {
    let mut words: Map<String, i64> = Map::new();
    let mut sizes: Vec<i64> = Vec::new();
    for w in "b a b c".split(" ") { let n = words.get_or(w, 0); words.insert(w, n + 1); sizes.push(w.len()); }
    println(words.len(), words.get_or("b", 0), sizes.len(), 0.1 + 0.2);
}
''')
    library = tmp / "library.wasm"
    build(source, library)
    assert subprocess.check_output([runtime, library], text=True) == subprocess.check_output([saanru, "run", "--interp", source], text=True)

    # Piece by piece: from stdin, and from a file in a folder that the host grants.
    source = tmp / "lines.snru"
    source.write_text('''mod std;
use std::io::Reader;
use std::result::{Maybe, Result};
fn main() -> Result<(), String> {
    println(read_line());
    for input in [Reader::stdin(), Reader::open("lines.txt")?] {
        let mut n = 0;
        while let Maybe::Yes(line) = input.line()? { n += line.len(); }
        println(n);
    }
    println(Reader::open("no.txt").is_err());
    Result::Ok(())
}
''')
    (tmp / "lines.txt").write_text("é\r\n\nlast")
    lines = tmp / "lines.wasm"
    build(source, lines)
    long = "first\n" + "x\n" * 100000
    assert subprocess.check_output([runtime, "run", "--dir", ".", lines], input=long, cwd=tmp, text=True) == "first\n100000\n6\ntrue\n"

    # An address has 32 bits. A size that has more stops the program, and does not lose them.
    stops = {
        "a buffer": "let b: Buffer<i64> = buffer_filled(str_parse_int(\"536870913\"), 0);\n    println(buffer_len(b));",
        "a buffer that grows": "let b: Buffer<i64> = buffer_filled(1, 7);\n    println(buffer_len(buffer_grow(b, str_parse_int(\"536870913\"), 0)));",
        "a size for C": "println(ptr_is_null(malloc(str_parse_int(\"4294967304\"))));",
    }
    source = tmp / "sizes.snru"
    for what, code in stops.items():
        source.write_text(f"extern fn malloc(n: i64) -> Ptr;\nfn main() {{\n    {code}\n}}\n")
        build(source, tmp / "sizes.wasm")
        r = subprocess.run([runtime, tmp / "sizes.wasm"], capture_output=True, text=True)
        assert r.returncode == 2 and r.stdout == "" and "out of memory" in r.stderr, (what, r)
    source.write_text("extern fn labs(x: i64) -> i64;\nfn main() { println(labs(-5000000000)); }\n")
    assert "`labs` takes or gives a `long` of C, which has only 32 bits on wasm32-wasip1; use `llabs`" in build(source, tmp / "sizes.wasm", ok=False)
    # One that the host gives under such a name has nothing to do with C.
    source.write_text("extern fn random() -> i64;\nfn main() { println(random()); }\n")
    build(source, tmp / "sizes.wasm", "--wasm-imports", "random")
    assert b"random" in (tmp / "sizes.wasm").read_bytes()
    source.write_text("extern fn llabs(x: i64) -> i64;\nfn main() { println(llabs(-5000000000)); }\n")
    build(source, tmp / "sizes.wasm")
    assert subprocess.check_output([runtime, tmp / "sizes.wasm"], text=True) == "5000000000\n"

    # More than the 64 KB that a stack has unless somebody asks for more.
    source.write_text("fn sum(n: i64) -> i64 {\n    let mut a = [0; 60000];\n    for i in 0..60000 { a[i] = i; }\n    if n == 0 { a[59999] } else { a[n] + sum(n - 1) }\n}\nfn main() { println(sum(10)); }\n")
    build(source, tmp / "sizes.wasm")
    assert subprocess.check_output([runtime, tmp / "sizes.wasm"], text=True) == "60054\n"
    main = "mod std;\n%sfn main() {\n    %s\n}\n"
    for own, code, what in [("", 'println(exec("true"));', "`exec`"), ("", "let t = async { 1 };\n    println(t.await);", "a task or a connection"),
                            ("extern js fn one() -> i64 { return 1; }\n", "println(one());", "JavaScript"),
                            ("extern python fn one() -> i64 { return 1 }\n", "println(one());", "Python"),
                            ("", "let t = spawn(|| { println(1); });\n    join(t);", "a thread")]:
        source.write_text(main % (own, code))
        assert f"the program uses {what}, which is not available on wasm32-wasip1" in build(source, tmp / "sizes.wasm", ok=False), what
    # Their names in a text are only a text.
    source.write_text('fn main() { println("pthread_create saanru_exec saanru_loop_get saanru_py_help\\n#define SAANRU_ATOMIC_RC 1\\n"); }\n')
    build(source, tmp / "sizes.wasm")
    assert subprocess.check_output([runtime, tmp / "sizes.wasm"], text=True).startswith("pthread_create saanru_exec")
    source = tmp / "permit.snru"
    source.write_text('fn main() { println(file_exists("data.txt")); }\n')
    (tmp / "data.txt").write_text("host file")
    permits = tmp / "permit.wasm"
    build(source, permits)
    assert subprocess.check_output([runtime, permits], cwd=tmp, text=True) == "false\n"
    assert subprocess.check_output([runtime, "run", "--dir", ".", permits], cwd=tmp, text=True) == "true\n"

    imported = tmp / "host.wasm"
    source.write_text("extern fn adjust(x: i32) -> i32;\nfn main() { println(adjust(6)); }\n")
    build(source, imported, "--wasm-imports", "adjust")
    saved = imported.read_bytes()
    assert "adjust" in build(source, imported, ok=False)
    assert "unknown scalar extern" in build(source, imported, "--wasm-imports", "typo", ok=False)
    assert imported.read_bytes() == saved
    bad = tmp / "pointer.snru"
    bad.write_text("extern fn address() -> Ptr;\nfn main() { println(ptr_is_null(address())); }\n")
    assert "only scalar" in build(bad, imported, "--wasm-imports", "address", ok=False)
    assert imported.read_bytes() == saved
    original = source.read_bytes()
    assert "replace the source" in build(source, source, "--wasm-imports", "adjust", ok=False)
    assert source.read_bytes() == original
    project = tmp / "module preservation"
    project.mkdir()
    for name in ["main.snru", "counter.snru"]:
        shutil.copy(here / name, project / name)
    dependency = project / "counter.snru"
    original = dependency.read_bytes()
    assert "source file" in build(project / "main.snru", dependency, ok=False)
    assert "distinct paths" in build(project / "main.snru", imported, "--emit-c", dependency, ok=False)
    assert dependency.read_bytes() == original and imported.read_bytes() == saved
    app, host = [json.dumps(base64.b64encode(p.read_bytes()).decode()) for p in [module, imported]]
    page = tmp / "index.html"
    page.write_text('<!doctype html><pre id="out"></pre><script>\n' + (here / "browser.js").read_text() + f"""
const bytes = s => Uint8Array.from(atob(s), c => c.charCodeAt(0));
try {{
    const output = runCommand(bytes({app}), new TextEncoder().encode({json.dumps(sample)}), {{}});
    const reply = runCommand(bytes({host}), new Uint8Array(), {{adjust: x => x * 7}});
    document.querySelector("pre").textContent = JSON.stringify([output, reply]);
}} catch(e) {{ document.querySelector("pre").textContent = String(e); }}
</script>""")
    document = subprocess.check_output([browser, "--headless", "--disable-gpu", "--disable-background-networking",
                                        f"--user-data-dir={tmp / 'profile'}", "--dump-dom", page.as_uri()],
                                       text=True, stderr=subprocess.DEVNULL, timeout=60)
    report = html.unescape(re.search(r'<pre id="out">(.*?)</pre>', document, re.S).group(1))
    assert json.loads(report) == [[expected, ""], ["42\n", ""]], report
print("WASI command stdin and directory grants, browser command I/O and explicit host imports passed")
