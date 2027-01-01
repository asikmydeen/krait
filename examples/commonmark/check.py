"""Check a built saanru-mark against the official examples and an optional cmark."""
import argparse
from collections import Counter
import difflib
import json
from pathlib import Path
import subprocess
import sys
import tempfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]


def run(command, data=b"", cwd=None):
    return subprocess.run(command, input=data, capture_output=True, timeout=60, cwd=cwd)


def verify(result, expected, label):
    if result.returncode == 0 and result.stdout == expected and not result.stderr:
        return True
    print(f"FAIL {label} (status {result.returncode})")
    if result.stderr:
        print(result.stderr.decode(errors="replace")[:600])
    difference = difflib.unified_diff(expected.decode(errors="replace").splitlines(True),
                                      result.stdout.decode(errors="replace").splitlines(True),
                                      fromfile="expected", tofile="actual")
    print("".join(difference)[:750])
    return False


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("renderer", type=Path)
    parser.add_argument("--cmark", type=Path, help="also compare README.md and docs/**/*.md")
    parser.add_argument("--interpreter", action="store_true", help="positional argument is the Saanru compiler")
    parser.add_argument("--example", type=int, action="append", help="run a selected example")
    args = parser.parse_args()
    binary = str(args.renderer.resolve())
    command = [binary, "run", "--interp", str(HERE / "main.snru"), "--"] if args.interpreter else [binary]
    cases = json.loads((HERE / "tests/spec.json").read_bytes())
    if [case["example"] for case in cases] != list(range(1, 653)):
        sys.exit("incomplete CommonMark 0.31.2 example corpus")
    if args.example:
        cases = [case for case in cases if case["example"] in args.example]
        if len(cases) != len(set(args.example)):
            parser.error("unknown example number")
    failed = Counter()
    for case in cases:
        res = run([*command, "--commonmark", "--unsafe-html"], case["markdown"].encode())
        if not verify(res, case["html"].encode(), f'{case["example"]} {case["section"]}'):
            failed[case["section"]] += 1
    print(f"CommonMark 0.31.2: {len(cases) - sum(failed.values())}/{len(cases)} exact outputs")
    if failed:
        print(dict(failed))
    if args.example:
        return bool(failed)
    errors = sum(failed.values())
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp, "-document.md")
        path.write_bytes(b"# Hello\r\n\rA\x00B\n")
        expected = b"<h1>Hello</h1>\n<p>A\xef\xbf\xbdB</p>\n"
        for cmd, data in [([*command, "--", path.name], b""), ([*command, "-"], path.read_bytes())]:
            errors += not verify(run(cmd, data, cwd=tmp), expected, "file/stdin and line endings")
        errors += not verify(run(command, b"<div>raw</div>\n"), b"<!-- raw HTML omitted -->\n", "default HTML mode")
        for cmd in [[*command, "--unknown"], [*command, str(path), str(path)], [*command, str(path.parent / "missing")]]:
            res = run(cmd)
            if res.returncode == 0 or res.stdout or not res.stderr:
                print(f"FAIL expected CLI error for {cmd[1:]}")
                errors += 1
    # Validate the entire document before emitting a partial HTML batch.
    invalid = run(command, b"# Header\n" * 12000 + b"\xff")
    if invalid.returncode != 1 or invalid.stdout or b"UTF-8" not in invalid.stderr:
        print("FAIL late invalid UTF-8 was not rejected before output")
        errors += 1
    regressions = [
        (b"`` then `a` and `b`", b"<p>`` then <code>a</code> and <code>b</code></p>\n"),
        (b"\xef\xbb\xbf# Title", b"<h1>Title</h1>\n"),
        (b"```language-r\nx\n```", b'<pre><code class="language-r">x\n</code></pre>\n'),
        (b"~~~\r\n  ~~\r    ~~~\r\t~~~\r\n<&\r   ~~~\r# next",
         b"<pre><code>  ~~\n    ~~~\n\t~~~\n&lt;&amp;\n</code></pre>\n<h1>next</h1>\n"),
        (b"```\r\n<&\x00\r\rfinal", b"<pre><code>&lt;&amp;\xef\xbf\xbd\n\nfinal\n</code></pre>\n"),
        ("one\r\n\tcontinued\n🐍\n---".encode(), "<h2>one\ncontinued\n🐍</h2>\n".encode()),
        (b"para [forward]\nline\n\n> [forward]: /later\n",
         b'<p>para <a href="/later">forward</a>\nline</p>\n<blockquote>\n</blockquote>\n'),
        (b"[label]: /uri\n---\n", b"<p>---</p>\n"),
        (b'` \t ` [text](url "")', b'<p><code>\t</code> <a href="url" title="">text</a></p>\n'),
        (b"a\n" * 40000 + b"\n[far][id]\n\n[id]: /x", b"<p>" + b"a\n" * 39999 + b'a</p>\n<p><a href="/x">far</a></p>\n'),
        (b"[a]: /u ''\n![a][a]", b'<p><img src="/u" alt="a" title="" /></p>\n'),
    ]
    for source, expected in regressions:
        errors += not verify(run(command, source), expected, repr(source))
    if args.cmark:
        cmark = str(args.cmark.resolve())
        docs = [ROOT / "README.md", *sorted((ROOT / "docs").rglob("*.md"))]
        for raw in [False, True]:
            matched = 0
            for path in docs:
                expected = run([cmark, *(["--unsafe"] if raw else []), str(path)])
                expected.check_returncode()
                res = run([*command, *(["--unsafe-html"] if raw else []), str(path)])
                if verify(res, expected.stdout, f"{path.relative_to(ROOT)} (raw HTML {raw})"):
                    matched += 1
                else:
                    errors += 1
            print(f"Documentation, raw HTML {raw}: {matched}/{len(docs)} exact outputs")
    return bool(errors)


if __name__ == "__main__":
    sys.exit(main())
