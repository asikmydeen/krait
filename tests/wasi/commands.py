"""Build whole Krait commands and run them through independent WASI and browser hosts."""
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
krait = Path(sys.argv[1]).resolve()
runtime = os.environ.get("WASMTIME") or shutil.which("wasmtime")
browser = (os.environ.get("CHROME") or shutil.which("google-chrome") or shutil.which("chromium")
           or "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome")
if not runtime or not Path(browser).is_file():
    sys.exit("set WASMTIME and CHROME to run both application hosts")


def build(source, out, *flags, ok=True):
    result = subprocess.run([krait, "build", source, "--target", "wasm32-wasip1", "-o", out, *flags],
                            text=True, capture_output=True, timeout=90)
    assert result.returncode == (0 if ok else 1), result
    return result.stdout + result.stderr


with tempfile.TemporaryDirectory(prefix="krait wasi ") as folder:
    tmp = Path(folder)
    sample = "東京\nKrait!\n"
    size = len(sample.encode())
    expected = str(size) + "\n"
    module = tmp / "input.wasm"
    build(here / "main.kr", module)
    assert subprocess.check_output([runtime, module], input=sample, text=True) == expected
    assert subprocess.check_output([krait, "run", "--interp", here / "main.kr"], input=sample, text=True) == expected
    source = tmp / "permit.kr"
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
    bad = tmp / "pointer.kr"
    bad.write_text("extern fn address() -> Ptr;\nfn main() { println(ptr_is_null(address())); }\n")
    assert "only scalar" in build(bad, imported, "--wasm-imports", "address", ok=False)
    assert imported.read_bytes() == saved
    original = source.read_bytes()
    assert "replace the source" in build(source, source, "--wasm-imports", "adjust", ok=False)
    assert source.read_bytes() == original
    project = tmp / "module preservation"
    project.mkdir()
    for name in ["main.kr", "counter.kr"]:
        shutil.copy(here / name, project / name)
    dependency = project / "counter.kr"
    original = dependency.read_bytes()
    assert "source file" in build(project / "main.kr", dependency, ok=False)
    assert "distinct paths" in build(project / "main.kr", imported, "--emit-c", dependency, ok=False)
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
