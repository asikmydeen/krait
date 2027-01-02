#!/usr/bin/env python3
"""The command line says what it does not do: unknown flags, missing values and
second files are refused, arguments of a program reach it, and `saanru run` says when
and why it interprets. cli_test.py [SAANRU]"""
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

SAANRU = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/saanru")
ROOT = Path(__file__).resolve().parent.parent
TOPICS = ["vec", "string", "map", "set", "io", "async", "ui", "app", "ffi", "lib", "registry", "packages", "contracts", "gpu", "compute"]
DIVIDES = "fn div(a: i64, b: i64) -> i64 { a / b }\nfn main() { println(div(7, arg_count())); }\n"
ARGS = "fn main() -> i64 { for i in 1..arg_count() { println(arg(i)); } 3 }\n"
failures = []
checks = 0


def saanru(*args, env=None, stdin="", timeout=60):
    r = subprocess.run([SAANRU, *args], capture_output=True, text=True, input=stdin, env={**os.environ, **(env or {})}, timeout=timeout)
    return r.returncode, r.stdout, r.stderr


def expect(what, want, got):
    global checks
    checks += 1
    if want != got:
        failures.append(f"{what}\n    want {want!r}\n    got  {got!r}")


def refused(args, message, code="E_USAGE"):
    """Exit status 1 and nothing done, as text and as JSON."""
    name = "saanru " + " ".join(args)
    expect(name, (1, "", f"error: {message}\n"), saanru(*args))
    if args[0] in ("run", "test", "build", "check", "audit", "contracts", "proofs"):
        status, out, err = saanru(args[0], "--json", *args[1:])
        got = json.loads(out)
        want = {"file": "", "line": 0, "col": 0, "phase": "usage", "code": code, "message": message}
        if "; " in message:
            want["hint"] = message.split("; ", 1)[1]
        expect(name + " (as JSON)", (1, want, ""), (status, got, err))


def classes_of_tailwind():
    """`saanru ui css` starts the Tailwind of the project in its folder. Here a script stands for it."""
    refused(["ui"], "`saanru ui` needs to know what to do; write `saanru ui css`")
    refused(["ui", "json"], "`saanru ui` needs to know what to do; write `saanru ui css`")
    at = Path("with css")
    (at / "src/deep").mkdir(parents=True)
    node = Path("own node").resolve() / "node"
    node.parent.mkdir()
    node.write_text("")

    def css(*args, where=at, node=node):
        r = subprocess.run([SAANRU, "ui", "css", *args], cwd=where, capture_output=True, text=True, timeout=60, env={**os.environ, "SAANRU_NODE": str(node)})
        return r.returncode, r.stdout, r.stderr

    def failed(what, message, got):
        expect("saanru ui css " + what, (1, "", True), (*got[:2], message in got[2]))

    def check():
        return json.loads(saanru("check", str(at / "src/main.snru"), "--json")[1].splitlines()[0]).get("message")

    failed("outside of a package", "there is no `saanru.toml` here", css())
    (at / "saanru.toml").write_text('[package]\nname = "a"\n')
    failed("without `tailwind`", 'names no CSS for Tailwind; add `[ui]`, `tailwind = "src/app.css"`', css())
    (at / "saanru.toml").write_text('[package]\nname = "a"\n\n[ui]\ntailwind = "app.scss"\n')
    failed("with another file", "saanru.toml:5: `tailwind` takes the CSS file that Tailwind reads", css())
    (at / "saanru.toml").write_text('[package]\nname = "a"\n\n[ui]\ntailwind = "src/app.css"\nstyles = ["src/own.css"]\n')
    failed("without its source", 'there is no src/app.css; write `@import "tailwindcss";` into it', css())
    (at / "src/app.css").write_text('@import "tailwindcss";\n')
    (at / "src/own.css").write_text(".own { order: 1 }\n")
    failed("without Tailwind", "run `saanru install npm tailwindcss` and `saanru install npm @tailwindcss/cli`", css())
    program = 'mod std;\nuse std::ui::Ui;\nfn view() -> Ui<i64> { ui { text("a", class = "p-4 own") } }\nfn main() {}\n'
    (at / "src/main.snru").write_text(program)
    expect("a file of Tailwind that is not there", f"there is no {at.resolve()}/src/app.tailwind.css; write it with `saanru ui css`", check())
    for folder, path in [("node_modules/.bin", ""), ("interop/npm/node_modules/.bin", str(at.resolve() / "interop/npm/node_modules"))]:
        cli = at / folder / "tailwindcss"
        cli.parent.mkdir(parents=True)
        cli.write_text('#!/bin/sh\necho "$@" "|$NODE_PATH|" "${PATH%%:*}" > said\necho hello\n[ ! -e breaks ] || { echo "no class" >&2; exit 3; }\nprintf ".p-4 {\\n  padding: 16px;\\n}\\n" > "$4"\n')
        cli.chmod(0o755)
        for where, shown in [(at, "src/app.tailwind.css"), (at / "src/deep", str(at.resolve() / "src/app.tailwind.css"))]:
            expect(f"saanru ui css with {folder} in {where}", (0, f"wrote {shown}\n", ""), css(where=where))
            expect("what Tailwind gets", f"-i src/app.css -o src/app.tailwind.css |{path}| {node.parent}\n", (at / "said").read_text())
        failed("without Node.js", "there is no `node` on the PATH, and Tailwind needs it", saanru_in(at, {"SAANRU_NODE": "", "PATH": "/nonexistent"}))
        (at / "breaks").write_text("")
        failed("when Tailwind fails", "exit status: 3\nhello\nno class", css())
        (at / "breaks").unlink()
        expect("saanru ui css --watch", (0, "hello\n", ""), css("--watch"))
        expect("saanru ui css --watch", True, (at / "said").read_text().startswith("-i src/app.css -o src/app.tailwind.css --watch"))
        cli.unlink()
    expect("classes of both files", 0, saanru("check", str(at / "src/main.snru"))[0])
    (at / "src/main.snru").write_text(program.replace("p-4", "p-5"))
    expect("a class that is new", "no CSS has a class `p-5`; run `saanru ui css` if Tailwind has it, or did you mean `p-4`?", check())
    (at / "src/main.snru").write_text(program.replace("p-4", "underline"))
    expect("another one", "no CSS has a class `underline`; run `saanru ui css` if Tailwind has it", check())


def saanru_in(where, env):
    r = subprocess.run([SAANRU, "ui", "css"], cwd=where, capture_output=True, text=True, timeout=60, env={**os.environ, **env})
    return r.returncode, r.stdout, r.stderr


def nobody_reads():
    """When the reader of its output goes away, `saanru` ends as a program it built does:
    without a word, and with the status of SIGPIPE in a shell."""
    def gone(stream, *args):
        reader, writer = os.pipe()
        os.close(reader)
        r = subprocess.run([SAANRU, *args], stdin=subprocess.DEVNULL, timeout=60,
                           **{"stdout": subprocess.PIPE, "stderr": subprocess.PIPE, stream: writer})
        os.close(writer)
        other = r.stderr if stream == "stdout" else r.stdout
        return (r.returncode if r.returncode >= 0 else 128 - r.returncode), other

    with open("wrong.snru", "w") as out:
        out.write("fn main() { let x: i64 = true; }\n")
    for args in (["help"], ["version"], ["guide", "vec"], ["check", "args.snru"], ["check", "--json", "wrong.snru"], ["fmt", "args.snru"],
                 ["audit", "args.snru"], ["agent", "symbols", "args.snru"], ["laws", "--help"], ["lock", "--help"], ["compute", "--help"],
                 ["build", "args.snru", "-o", "x"], ["test", "t.snru"], ["test", "--interp", "t.snru"], ["run", "args.snru", "x"], ["run", "--interp", "args.snru", "x"]):
        expect(f"saanru {' '.join(args)}, and nobody reads", (141, b""), gone("stdout", *args))
    for args in (["check", "wrong.snru"], ["run", "wrong.snru"], ["nonsense"]):
        expect(f"saanru {' '.join(args)}, and nobody reads the errors", (141, b""), gone("stderr", *args))


def flags_in(text):
    return set(re.findall(r"(?<![\w-])--?[a-z][a-z-]*", text))


def check_timings():
    Path("syntax.snru").write_text("fn main( {\n")
    Path("mistyped.snru").write_text("fn main() { let x: i64 = true; }\n")
    checked = {"load_resolve", "desugar_mono", "check_draft", "check_prove"}
    cases = [
        (["check", "f.snru"], 0, checked),
        (["check", "f.snru", "--allow-effects", "print"], 0, checked | {"audit"}),
        (["check", "f.snru", "--no-traps"], 1, checked | {"audit"}),
        (["check", "mistyped.snru", "--no-traps"], 1, checked),
        (["check", "syntax.snru"], 1, {"load_resolve"}),
        (["check", "missing-timing-test.snru"], 1, {"load_resolve"}),
    ]
    for args, status, stages in cases:
        for mode in ([], ["--json"]):
            label = " ".join([*args, *mode, "--timings"])
            plain = saanru(*args, *mode)
            code, out, err = saanru(*args, *mode, "--timings")
            lines = err.splitlines(keepends=True)
            records = [s for s in lines if s.startswith('{"event":"timings"')]
            expect(label + " emits one timing record", 1, len(records))
            expect(label + " preserves diagnostics", plain, (code, out, "".join(s for s in lines if s not in records)))
            expect(label + " exit status", status, code)
            if len(records) == 1:
                record = json.loads(records[0])
                expect(label + " fields", {"event", "unit", "stages", "total"}, set(record))
                expect(label + " units and reached stages", ("ms", stages), (record["unit"], set(record["stages"])))
                values = [record["total"], *record["stages"].values()]
                expect(label + " durations", True, all(type(v) in (int, float) and 0 <= v <= record["total"] for v in values))


def test_selection():
    with open("select.snru", "w") as f:
        f.write('mod nested;\nfn test_total() { println("ran root"); }\n'
                'fn test_unselected() -> bool { false }\nfn test_with_input(n: i64) {}\n')
    with open("nested.snru", "w") as f:
        f.write('fn test_total() { println("ran nested"); }\n')
    args = ["test", "select.snru"]
    names = ["test_total", "test_unselected", "nested::test_total"]
    status, out, err = saanru(*args, "--list", env={"CC": "/absent/cc"})
    expect("list qualified tests, without executing or compiling C", (0, sorted(names), ""), (status, sorted(out.splitlines()), err))
    status, out, err = saanru(*args, "--list", "--json", "--filter", "total")
    expect("JSON test listing", (0, sorted([names[0], names[2]]), ""),
           (status, sorted(json.loads(line)["test"] for line in out.splitlines()), err))
    expect("empty listing", (0, "", ""), saanru(*args, "--list", "--filter", "TOTAL"))
    refused([*args, "--exact"], "`--exact` does nothing without `--filter`; add `--filter <text>`")
    refused([*args, "--filter", "missing"], "no test matches `missing`; use `--list` to see test names")
    for backend in ([], ["--interp"]):
        status, out, err = saanru(*args, *backend, "--filter", "total")
        expect("substring selects both qualified names " + str(backend), (0, True, True, True, ""),
               (status, "ran root\n" in out, "ran nested\n" in out, out.endswith("2 test(s), 0 failed\n"), err))
        expect("exact qualified selection " + str(backend), (0, "ran nested\ntest nested::test_total ... ok\n1 test(s), 0 failed\n", ""),
               saanru(*args, *backend, "--filter", names[2], "--exact"))


def plain_check_cache():
    if os.name != "posix":
        return
    from unittest.mock import patch
    cache = Path("check-cache").resolve()
    path = Path("check-project")
    path.mkdir()
    main = path / "main.snru"
    main.write_text("mod child;\nfn main() { println(child::foo(3)); }\n")
    nested = path / "child"
    nested.mkdir()
    module = nested / "mod.snru"
    good = "fn foo(x: i64) -> i64 { x + 1 }\n"
    module.write_text(good)
    env = {"SAANRU_CACHE": str(cache)}

    def compare(label, status, flags=()):
        cached = saanru("check", str(main), "--json", *flags, env=env)
        plain = saanru("check", str(main), "--json", "--timings", *flags, env=env)
        expect(label, (status, plain[1]), (cached[0], cached[1]))

    with patch.dict(os.environ):
        for k in ("SAANRU_SMT", "SAANRU_DEBUG", "SAANRU_WILD_GUESSES"):
            os.environ.pop(k, None)
        compare("fresh eligible check", 0)
        records = list((cache / "plain-check-v1").glob("*"))
        expect("one summary saved", 1, len(records))
        compare("unchanged summary", 0)
        if records:
            records[0].write_text("truncated")
        compare("damaged summary runs the checker", 0)
        other = path / "other.snru"
        other.write_text("fn main() {}\n")
        saanru("check", str(other), "--json", env=env)
        if records:
            misplaced = [f for f in (cache / "plain-check-v1").glob("*") if f != records[0]]
            expect("separate standalone records", 1, len(misplaced))
            if misplaced:
                records[0].write_bytes(misplaced[0].read_bytes())
            compare("displaced summary runs the checker", 0)
        old_stamp = module.stat()
        module.write_text(good.replace("x + 1", "x + z"))
        os.utime(module, ns=(old_stamp.st_atime_ns, old_stamp.st_mtime_ns))
        compare("same-size same-mtime invalid module", 1)
        module.write_text(good)
        compare("restored module", 0)
        shadow = path / "child.snru"
        shadow.write_text("fn foo(x: bool) -> bool { x }\n")
        compare("new higher-priority module", 1)
        shadow.unlink()
        compare("missing probe restored", 0)
        compare("policy runs separately", 1, ["--require-contracts"])
        module.write_text("fn foo(x: i64) -> i64 ensures { result == x } { x }\n")
        compare("proved contract after edit", 0)
        module.write_text("fn foo(x: i64) -> i64 ensures { result > x } { x }\n")
        compare("unproved contract after edit", 0)
        compare("policy observes unproved contract", 1, ["--require-proved"])
        module.write_text(good)
        (path / "saanru.toml").write_text("!invalid manifest")
        compare("nearer manifest invalidates saved success", 1)
        (path / "saanru.toml").unlink()
        compare("removed manifest", 0)
        # SAANRU_PATH can contain the internal bundled path spelling as an ordinary directory.
        root = Path("resolver-root")
        root.mkdir()
        entry = root / "main.snru"
        entry.write_text("mod from_path; fn main() { println(from_path::foo(0)); }\n")
        prefix = Path("<saanru>")
        prefix.mkdir()
        dynamic = prefix / "from_path.snru"
        dynamic.write_text(good)
        custom = {**env, "SAANRU_PATH": str(prefix)}
        expect("relative search root is usable", 0, saanru("check", str(entry), env=custom)[0])
        dynamic.write_text(good.replace("x + 1", "x + z"))
        expect("relative search root edit is seen", 1, saanru("check", str(entry), env=custom)[0])


def on_any_number_of_threads():
    """Functions are checked on all cores. What is said about them, and in which order, does not show it."""
    files = ["examples/ui/tasks/src/main.snru", "examples/web/main.snru", "tests/pass/features.snru", "tests/pass/generic_infer.snru"]
    for file in map(str, map(ROOT.joinpath, files)):
        for command in (["check", "--json"], ["contracts", "--json"], ["proofs"]):
            one, *more = [saanru(*command, file, env={"SAANRU_THREADS": str(n)}) for n in (1, 2, 7, 64)]
            for said in more:
                expect(f"{command[0]} of {file} with more threads", one, said)
    # Enough functions for several threads, with errors in many of them.
    wrong = "".join(f"fn f{i}(x: i64) -> i64 {{ {'true' if i % 7 == 3 else 'y' if i % 7 == 5 else 'x + 1'} }}\n" for i in range(400))
    Path("wrong.snru").write_text(wrong + "fn main() { println(f1(2)); }\n")
    one, many = (saanru("check", "--json", "wrong.snru", env={"SAANRU_THREADS": n}) for n in ("1", "16"))
    expect("errors in many functions with more threads", one, many)
    lines = [json.loads(e)["line"] for e in one[1].splitlines() if "line" in e]
    expect("errors in the order of the functions", sorted(lines), lines)
    expect("all of the errors", 114, len(lines))


def selective_check():
    if os.name != "posix":
        return
    from unittest.mock import patch
    project = Path("leaf-project")
    project.mkdir()
    main = project / "main.snru"
    leaf = project / "part.snru"
    entry = "mod part;\n" + "".join(f"fn helper{i}(x: i64) -> i64 {{ x + 1 }}\n" for i in range(64))
    entry += "fn main() { let n = part::next(1); }\n"
    main.write_text(entry)
    header = "fn next(x: i64) -> i64"
    original = header + " { x + 1 }\n"
    leaf.write_text(original)
    cache = Path("scalar-leaf-cache").resolve()
    env = {"SAANRU_CACHE": str(cache)}

    def check(label, code):
        cached = saanru("check", str(main), "--json", env=env)
        full = saanru("check", str(main), "--json", "--timings", env=env)
        expect(label, (code, full[1], ""), cached)

    def has_leaf():
        records = list((cache / "plain-check-v1").glob("*"))
        if len(records) != 1:
            return False
        return any(len(parts) == 3 and len(parts[1]) == 64 and parts[2] == str(leaf)
                   for line in records[0].read_text().splitlines()
                   if (parts := line.split("\t")))

    with patch.dict(os.environ):
        for name in ("SAANRU_SMT", "SAANRU_DEBUG", "SAANRU_WILD_GUESSES", "SAANRU_PATH"):
            os.environ.pop(name, None)
        check("fresh scalar project", 0)
        expect("scalar leaf indexed", True, has_leaf())
        for case, source, status in [
                ("arithmetic edit", header + " { x * 2 }", 0),
                ("bad return and diagnostic", header + " { x == 1 }", 1),
                ("unknown name and diagnostic", header + " { missing }", 1),
                ("recursive body", header + " { next(x) }", 0),
                ("ordinary leaf restored", original, 0),
                ("signature changed under caller", "fn next(x: bool) -> i64 { 1 }", 1),
                ("new source declaration", original + "fn another() -> i64 { 2 }", 0),
                ("leaf eligible again", original, 0)]:
            leaf.write_text(source)
            check(case, status)
        main.write_text(entry + "fn uses_contract(x: i64) -> i64 ensures { result == x } { x }\n")
        leaf.write_text(header + " { x - 1 }")
        check("another changed input and new contract", 0)
        main.write_text(entry + "fn move_it(x: String) -> String { x }\n")
        check("ownership-bearing project on the full path", 0)
        expect("ownership-bearing project has no selective records", False, has_leaf())



def native_cache_inputs():
    if os.name != "posix":
        return
    from shutil import which
    cc = which(os.environ.get("CC") or "cc")
    if not cc:
        return
    tool = Path("cache-tool").resolve()
    tool.mkdir()
    helper = tool / "value.c"
    helper.write_text("#ifndef MODE\n#define MODE 0\n#endif\nint build_mode(void) { return MODE; }\n")
    counter = tool / "builds"
    wrapper = tool / "cc"
    wrapper.write_text("#!" + sys.executable + "\nimport os, sys\nfrom pathlib import Path\n"
                       + f"with Path({str(counter)!r}).open('a') as f: f.write('build\\n')\n"
                       + "mode = os.getenv('NIX_CFLAGS_COMPILE') or os.getenv('NIX_LDFLAGS_test_target') or '0'\n"
                       + f"os.execv({cc!r}, [{cc!r}, *sys.argv[1:], {str(helper)!r}, '-DMODE=' + mode])\n")
    wrapper.chmod(0o755)
    env = {k: v for k, v in os.environ.items() if not k.startswith("NIX_") and k != "SAANRU_CC_ID"}
    env.update(CC=str(wrapper), SAANRU_CACHE=str(tool / "cache"))
    prog = tool / "mode.snru"
    prog.write_text("extern fn build_mode() -> i32;\nfn main() { println(build_mode()); }\n")

    def result(argv):
        r = subprocess.run([SAANRU, *argv], env=env, capture_output=True, text=True, timeout=60)
        return r.returncode, r.stdout, r.stderr

    for value in ("1", "2", "1"):
        env["NIX_CFLAGS_COMPILE"] = value
        expect("wrapper compile inputs " + value, (0, value + "\n", ""), result(["run", prog]))
    del env["NIX_CFLAGS_COMPILE"]
    env["NIX_LDFLAGS_test_target"] = "3"
    expect("target-specific wrapper link inputs", (0, "3\n", ""), result(["run", prog]))
    del env["NIX_LDFLAGS_test_target"]
    expect("removed wrapper setting", (0, "0\n", ""), result(["run", prog]))
    before = counter.read_text()
    expect("warm identical environment", (0, "0\n", ""), result(["run", prog]))
    expect("warm run avoided compilation", before, counter.read_text())
    changed = tool / "new-cc"
    changed.write_text(wrapper.read_text().replace("or '0'", "or '6'"))
    changed.chmod(0o755)
    changed.replace(wrapper)
    expect("replacement compiler at same path", (0, "6\n", ""), result(["run", prog]))
    helper.write_text("int build_mode(void) { return 4; }\n")
    env["SAANRU_CC_ID"] = "new-private-helper"
    expect("wrapper identity changed", (0, "4\n", ""), result(["run", prog]))
    env["SAANRU_CC_ID"] = "off"
    result(["run", prog])
    helper.write_text("int build_mode(void) { return 5; }\n")
    expect("wrapper opted out", (0, "5\n", ""), result(["run", prog]))
    for k in ("CC", "SAANRU_CC_ID", "CPATH", "C_INCLUDE_PATH", "LIBRARY_PATH", "SDKROOT",
              "DEVELOPER_DIR", "MACOSX_DEPLOYMENT_TARGET", "DYLD_INSERT_LIBRARIES", "LD_PRELOAD"):
        env.pop(k, None)
    env["PATH"] = str(tool) + os.pathsep + env["PATH"]
    prog.write_text("fn test_simple() -> bool { 1 + 1 == 2 }\n")
    for value, hit in (("1", False), ("1", True), ("2", False), ("2", True), ("1", True)):
        env["NIX_HARDENING_ENABLE_test_target"] = value
        status, out, err = result(["test", prog, "--reuse", "--json"])
        expect("native verdict with wrapper setting " + value, (0, hit, ""),
               (status, '"cached":true' in out, err))
    env["SAANRU_CC_ID"] = "off"
    for _ in range(2):
        status, out, err = result(["test", prog, "--reuse", "--json"])
        expect("wrapper opts out of verdicts", (0, False, ""), (status, '"cached":true' in out, err))


def linked_programs():
    """`[link]` counts for every command, and a program that is linked with more than its own C is kept as long as
    nothing changes that went into it. A C compiler that counts its calls says so."""
    if os.name != "posix":
        return
    from shutil import which
    cc = which(os.environ.get("CC") or "cc")
    if not cc:
        return
    mac = sys.platform == "darwin"
    at = Path("linked").resolve()
    # A space in a path must not matter anywhere.
    app = at / "an app"
    for folder in ("src", "interop/early", "interop/late", "vendor"):
        (app / folder).mkdir(parents=True)
    log = at / "calls"
    wrapper = at / "cc"

    def compiler(more=""):
        wrapper.write_text("#!" + sys.executable + "\nimport os, sys\nargs = sys.argv[1:]\n"
                           + f"with open({str(log)!r}, 'a') as f: f.write(' '.join(args) + '\\n')\n" + more
                           + f"os.execv({cc!r}, [{cc!r}, *args])\n")
        wrapper.chmod(0o755)

    compiler()
    env = {"CC": str(wrapper), "SAANRU_CACHE": str(at / "cache"), "SAANRU_CC_ID": ""}

    def calls(*args, more=None):
        """What the command says, and how often the C compiler was called."""
        log.write_text("")
        here = os.getcwd()
        os.chdir(app)
        try:
            result = saanru(*args, env={**env, **(more or {})})
        finally:
            os.chdir(here)
        return result, len(log.read_text().splitlines())

    def runs(what, want, *args, made=True, more=None):
        """The program is built, and the next time it is there."""
        command = args or ("run",)
        got, first = calls(*command, more=more)
        expect(what, ((0, want, ""), True), (got, first > 0) if made else (got, first == 0))
        got, again = calls(*command, more=more)
        expect(what + ", again", ((0, want, ""), 0), (got, again))

    (app / "src/small.snru").write_text("fn main() { println(7); }\n")
    cache = at / "split cache"
    for mode, cold in (("off", True), ("all", True), ("off", False), ("all", False), ("", True), ("", False)):
        label = "native run in one cache, parts " + (mode or "automatic")
        got, count = calls("run", "src/small.snru", more={"SAANRU_CACHE": str(cache), "SAANRU_PARTS": mode})
        expect(label, ((0, "7\n", ""), cold), (got, count > 0))
        if cold:
            commands = log.read_text()
            if mode == "all":
                for name in ["start", "runtime"]:
                    expect(label + " compiled " + name, True, bool(re.search(r"-c .*?/" + name + r"\.c ", commands)))
                    expect(label + " saved " + name, True, any((cache / "objects").glob("*/" + name + ".o")))
            else:
                expect(label + " compiled one C file", True, "/program.c " in commands)

    source = app / "interop" / ("length.m" if mac else "length.c")
    lines = ["#import <Foundation/Foundation.h>\n" if mac else "#include <string.h>\n",
             '#include "more.h"\n#include "late.h"\nint in_archive(void);\n',
             "int length(const char *s) { int n = ", "(int)[NSString stringWithUTF8String:s].length" if mac else "(int)strlen(s)",
             "; return n + MORE + LATE + EXTRA + in_archive(); }\n"]
    # All have to be there, also those for the other system.
    for name in ("length.m", "length.c"):
        (app / "interop" / name).write_text("".join(lines) if name == source.name else "#error not this one\n")
    (app / "interop/more.h").write_text("#define MORE 10\n")
    (app / "interop/late/late.h").write_text("#define LATE 0\n")
    manifest = app / "saanru.toml"
    text = f"""[package]
name = "app"
version = "0.1.0"

[link]
libs = ["sqlite3"]
flags = ["-DEXTRA=100", "-Lvendor", "-Iinterop/early", "-I", "interop/late", "-Dint64_t=broken"]

[link.macos]
frameworks = ["Foundation"]
sources = ["interop/length.m"]
libs = "counted"

[link.linux]
sources = ["interop/length.c"]
libs = "counted"
"""
    manifest.write_text(text)

    def archive(value, name="counted"):
        """Of the same length whatever the value is."""
        file = app / "vendor/counted.c"
        file.write_text(f"int in_archive(void) {{ return {value}; }}\n")
        subprocess.run([cc, "-c", str(file), "-o", str(file.with_suffix(".o"))], check=True)
        subprocess.run(["ar", "rcs", str(app / f"vendor/lib{name}.a"), str(file.with_suffix(".o"))], check=True)

    archive(1000)
    program = ("extern fn length(s: CStr) -> i32;\nextern fn sqlite3_libversion_number() -> i32;\n"
               'fn main() { println(length(cstr_from("four")), sqlite3_libversion_number() > 3000000); }\n'
               "fn twice(x: i64) -> i64 { x + length(cstr_from(\"ab\")) as i64 }\n"
               'fn test_sum() -> bool { 1 + 1 == 2 }\nfn test_length() -> bool { length(cstr_from("a")) > 0 }\n')
    (app / "src/main.snru").write_text(program)

    # The C of the program would not compile with the last flag, which is for the sources alone.
    runs("a library and a source file", "1114 true\n")
    source.write_text(source.read_text().replace("+ MORE", "- MORE"))
    runs("another source file", "1094 true\n")
    (app / "interop/more.h").write_text("#define MORE 20\n")
    runs("a header that it includes", "1084 true\n")
    (app / "interop/early/late.h").write_text("#define LATE 5\n")
    runs("a header in a folder that comes first", "1089 true\n")
    manifest.write_text(text.replace("EXTRA=100", "EXTRA=200"))
    runs("another flag", "1189 true\n")
    archive(2000)
    runs("another static library", "2189 true\n")
    (app / "interop/early/late.h").unlink()
    runs("a header that is gone", "2184 true\n")
    source.write_text(source.read_text())
    os.utime(source)
    runs("a source file that was only touched", "2184 true\n")
    calls("run")
    expect("nothing is left of a build", [], [str(p) for p in (at / "cache").rglob("tmp-*")])

    # The flags of the command come last, and files among them count in the same way.
    extra = at / "extra.c"
    extra.write_text("int extra(void) { return VALUE; }\n")
    (at / "value.h").write_text("#define VALUE 1\n")
    entry = app / "src/extra.snru"
    entry.write_text("extern fn extra() -> i32;\nfn main() { println(extra()); }\n")
    build = ("run", "src/extra.snru", "--cc-flags")
    runs("a source file in --cc-flags", "1\n", *build, f"-include {at / 'value.h'} {extra}")
    (at / "value.h").write_text("#define VALUE 2\n")
    runs("a header in --cc-flags", "2\n", *build, f"-include {at / 'value.h'} {extra}")
    extra.write_text("int extra(void) { return VALUE + 1; }\n")
    runs("the source file in --cc-flags", "3\n", *build, f"-include {at / 'value.h'} {extra}")
    subprocess.run([cc, "-c", "-DVALUE=7", str(extra), "-o", str(at / "extra.o")], check=True)
    runs("an object file in --cc-flags", "8\n", *build, str(at / "extra.o"))
    subprocess.run([cc, "-c", "-DVALUE=8", str(extra), "-o", str(at / "extra.o")], check=True)
    runs("another object file in --cc-flags", "9\n", *build, str(at / "extra.o"))
    for what, flags in (("flags that say what the compiler makes", f"-DVALUE=1 -xnone {extra}"), ("flags that are in a file", f"@{at / 'flags'} {extra}")):
        (at / "flags").write_text("-DVALUE=1\n")
        for _ in range(2):
            got, n = calls(*build, flags)
            expect(what, ((0, "2\n", ""), True), (got, n > 0))

    for _ in range(2):
        got, n = calls(*build, f"-DVALUE=5 {extra}", more={"SAANRU_CC_ID": "off"})
        expect("a compiler that nobody can tell from another", ((0, "6\n", ""), True), (got, n > 0))

    # Without a list from the linker the program is linked every time, as a library could be another one.
    for what, more in (("a linker that names no files", "args = [a for a in args if a != '-Wl,-t']\n"),
                       ("a linker without -t", "if '-Wl,-t' in args: sys.exit('ld: error: unknown option: -t')\n")):
        compiler(more)
        for _ in range(2):
            got, n = calls("run")
            expect(what, ((0, "2184 true\n", ""), True), (got, n > 0))
    compiler()

    # The other commands read the same table.
    tested = "test test_sum ... ok\ntest test_length ... ok\n2 test(s), 0 failed\n"
    runs("saanru test", tested, "test")
    # An explicit compiler always executes the tests, so this one is on the PATH.
    first = {"CC": "", "PATH": f"{at}{os.pathsep}{os.environ['PATH']}", **dict.fromkeys(
        ("CPATH", "C_INCLUDE_PATH", "LIBRARY_PATH", "SDKROOT", "DEVELOPER_DIR", "MACOSX_DEPLOYMENT_TARGET", "DYLD_INSERT_LIBRARIES", "LD_PRELOAD"), "")}
    kept = tested.replace("test_sum ... ok", "test_sum ... ok (cached)")
    for what, want in (("the first time", tested), ("the second time", kept), ("and the third", kept)):
        expect(f"saanru test --reuse, {what}", (0, want, ""), calls("test", "--reuse", more=first)[0])
    archive(3000)
    for what, want in (("with another library", tested), ("and again", kept)):
        expect(f"saanru test --reuse, {what}", (0, want, ""), calls("test", "--reuse", more=first)[0])
    expect("saanru build", (0, "built app\n", ""), calls("build", "src/main.snru", "-o", "app", "--emit-c", "kept.c")[0])
    expect("what it built", "3184 true\n", subprocess.run([app / "app"], capture_output=True, text=True).stdout)
    expect("saanru build, faster", 0, calls("build", "src/main.snru", "-o", "app", "--lto", "--native", "--opt-level", "3")[0][0])
    expect("what it built then", "3184 true\n", subprocess.run([app / "app"], capture_output=True, text=True).stdout)
    expect("saanru build --lib", 0, calls("build", "src/main.snru", "--lib", "-o", "shared")[0][0])
    got = subprocess.run([sys.executable, "-B", "-c", "import shared; print(shared.twice(1))"], cwd=app, capture_output=True, text=True)
    expect("a library with a source file", "3183\n", got.stdout)
    expect("the files of the project", sorted(["saanru.toml", "app", "kept.c", "interop", "src", "vendor", "shared.h", "shared.py", "libshared.so" if not mac else "shared.dylib"]),
           sorted(p.name for p in app.iterdir()))

    # What a source file does is not known, also if nobody calls it.
    (app / "src/quiet.snru").write_text("fn main() { println(1); }\n")
    status, out, _ = calls("audit", "src/quiet.snru", "--json")[0]
    effects = [json.loads(line) for line in out.splitlines()]
    want = {"event": "effect", "file": str(manifest), "line": 11 if mac else 15, "col": 1, "fn": "app", "effect": "extern", "through": f"interop/{source.name}"}
    expect("the effect of a source file", (0, True, ["extern", "print"]), (status, want in effects, effects[-1]["effects"]))
    status, out, _ = calls("check", "src/quiet.snru", "--json", "--allow-effects", "print")[0]
    expect("a policy against it", (1, "E_EFFECT"), (status, json.loads(out.splitlines()[0])["code"]))
    manifest.write_text(manifest.read_text() + '[capabilities]\nallow = ["print"]\n')
    status, out, _ = calls("check", "src/quiet.snru", "--json")[0]
    expect("a package that may not do it", (1, "E_EFFECT"), (status, json.loads(out.splitlines()[0])["code"]))
    manifest.write_text(text)

    # Mistakes are said where they are, by `check` as well.
    for what, old, new, line, code, message in (
        ("a wrong key", "\nsources", "\nsource", 11, "E_SYNTAX", "unknown key `source` in `[link.macos]`; did you mean `sources`?"),
        ("a wrong system", "[link.linux]", "[link.windows]", 14, "E_SYNTAX", "unknown key `windows` in `[link]`; there are libs, frameworks, sources, flags, macos, ios, linux"),
        ("a source file that is not there", "interop/length.c", "interop/len.c", 15, "E_LOAD", "cannot find `interop/len.c`, which `sources` in `[link]` names"),
    ):
        manifest.write_text(text.replace(old, new))
        for command in ("check", "run"):
            status, out, _ = calls(command, "src/main.snru", "--json")[0]
            got = json.loads(out.splitlines()[0])
            expect(f"{what}, saanru {command}", (1, line, code, message), (status, got["line"], got["code"], got["message"]))
    manifest.write_text(text)
    good = source.read_text()
    source.write_text("int length(const char *s) { return }\n")
    status, out, err = calls("run")[0]
    # The interpreter could run this one, but the project is broken.
    expect("a source file with an error", (1, "", True), (status, out, f"interop/{source.name}:1:" in err and "interpreter" not in err))
    expect("the same with saanru build", 1, calls("build", "src/main.snru")[0][0])
    source.write_text(good.replace("int length", "#warning seen\nint length"))
    expect("a warning that nobody asked for", (0, "3084 true\n", ""), calls("run")[0])
    manifest.write_text(text.replace('"-Lvendor"', '"-Lvendor", "-Wall"'))
    source.write_text(good.replace("int length", "#warning  seen\nint length"))
    status, out, err = calls("run")[0]
    expect("a warning that the package asked for", (0, "3084 true\n", True), (status, out, "seen" in err))
    source.write_text(good)

    # C++ needs its library, and a Mac has several frameworks.
    (app / "interop/words.cpp").write_text('#include <string>\nextern "C" int words(void) { std::string s = "ab"; s += std::to_string(1234); return (int)s.size(); }\n')
    names = ["interop/words.cpp"]
    calling = "words()"
    if mac:
        (app / "interop/list.mm").write_text('#import <Foundation/Foundation.h>\n#include <vector>\nextern "C" int list(void) { std::vector<int> v(7); return (int)(v.size() + @"ab".length); }\n')
        names.append("interop/list.mm")
        calling += " + list()"
    (app / "saanru.toml").write_text(f'[package]\nname = "app"\n[link]\nsources = {json.dumps(names)}\n[link.macos]\nframeworks = ["Foundation"]\n')
    (app / "src/words.snru").write_text("extern fn words() -> i32;\nextern fn list() -> i32;\nfn main() { println(" + calling + "); }\n")
    runs("C++", "15\n" if mac else "6\n", "run", "src/words.snru")
    # A second simultaneous compilation would fail to take this lock.
    compiler("if '-c' in args:\n"
             "    import fcntl, subprocess\n"
             f"    with open({str(at / 'compiler.lock')!r}, 'a') as lock:\n"
             "        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)\n"
             f"        sys.exit(subprocess.call([{cc!r}, *args]))\n")
    serial = {"SAANRU_THREADS": "1", "SAANRU_PARTS": "all", "SAANRU_CACHE": str(at / "serial")}
    expect("compile C parts and linked sources on one worker", (0, "15\n" if mac else "6\n", ""),
           calls("run", "src/words.snru", more=serial)[0])
    compiler()
    if mac:
        (app / "interop/play.m").write_text("#import <AVFoundation/AVFoundation.h>\nint loops(void) { CMTime t = CMTimeMake(3, 1); return (int)([[AVAudioPlayer alloc] init].numberOfLoops * 0 + t.value); }\n")
        (app / "src/play.snru").write_text("extern fn loops() -> i32;\nfn main() { println(loops()); }\n")
        table = '[package]\nname = "app"\n[link.macos]\nsources = "interop/play.m"\nflags = "-fobjc-arc"\n'
        (app / "saanru.toml").write_text(table)
        for command in (["run", "src/play.snru"], ["build", "src/play.snru", "-o", "app"]):
            status, out, err = calls(*command)[0]
            said = err.splitlines()
            line = next((l for l in said if l.startswith("the program is not linked with")), "")
            expect(f"frameworks that are missing, saanru {command[0]}", (1, "", ["`AVFoundation`, which has `AVAudioPlayer`", "`CoreMedia`, which has `CMTimeMake`"], True),
                   (status, out, sorted(re.findall(r"`\w+`, which has `\w+`", line)), line.endswith("to `frameworks` under `[link.macos]` in saanru.toml")))
        (app / "saanru.toml").write_text(table + 'frameworks = ["AVFoundation", "CoreMedia"]\n')
        runs("frameworks", "3\n", "run", "src/play.snru")


def test_reuse():
    src = Path("reuse.snru")
    original = ('const result: i64 = 7;\n'
                'fn inner() -> i64 { result }\n'
                'fn outer() -> i64 { inner() }\n'
                'fn test_value() -> bool { outer() == 7 }\n'
                'fn test_alone() -> bool { let mut n = 1; while n < 7 { n += 1; } n == 7 }\n'
                'fn test_output() { println("hello from test"); }\n')
    cache = Path("verdict-cache").resolve()
    env = {"SAANRU_CACHE": str(cache), "SAANRU_PARTS": "off", **dict.fromkeys(
        ("CC", "CPATH", "C_INCLUDE_PATH", "LIBRARY_PATH", "SDKROOT", "DEVELOPER_DIR",
         "MACOSX_DEPLOYMENT_TARGET", "DYLD_INSERT_LIBRARIES", "LD_PRELOAD"), "")}
    for mode in (["--interp"], []):
        src.write_text(original)
        args = ["test", str(src), "--json", *mode]
        def run(label, cached, failed=(), flags=("--reuse",)):
            status, out, err = saanru(*args, *flags, env=env)
            lines = out.splitlines()
            events = [json.loads(line) for line in lines if line.startswith("{")]
            results = {r["test"]: r for r in events if "test" in r}
            got = (status, set(results), {n for n, r in results.items() if r.get("cached")},
                   {n for n, r in results.items() if r["status"] == "failed"},
                   lines.count("hello from test"), events[-1] if events else None, err)
            want = (int(bool(failed)), {"test_value", "test_alone", "test_output"}, set(cached),
                    set(failed), 1, {"tests": 3, "failed": len(failed)}, "")
            expect(label + " " + str(mode), want, got)

        pure = ["test_value", "test_alone"]
        run("separate first run per backend", [])
        run("repeat with observable output", pure)
        env["SAANRU_PARTS"] = "all"
        run("first forced split", pure if mode else [])
        run("repeat forced split", pure)
        env["SAANRU_PARTS"] = "off"
        run("restored monolithic mode", pure)
        run("ordinary test always executes", [], flags=())
        src.write_text(original.replace("= 7;", "= 8;"))
        run("global constant changed through two callees", ["test_alone"], ["test_value"])
        run("failure executes on retry", ["test_alone"], ["test_value"])
        src.write_text(original.replace("{ inner() }", "{ 9 }"))
        run("helper body changed", ["test_alone"], ["test_value"])
        src.write_text(original.replace("-> i64 { result }", "-> i64 ensures { result != 7 } { result }"))
        run("only a transitive postcondition changed", ["test_alone"], ["test_value"])
        src.write_text(original)
        run("restored code", pure)
        src.write_text(original.replace("n == 7", "n == true"))
        status, out, _ = saanru(*args, "--reuse", env=env)
        expect("even cached programs get checked " + str(mode), (1, False), (status, '"cached":true' in out))
        src.write_text(original)
        if not mode:
            run("custom compilation flags always execute", [], flags=("--reuse", "--cc-flags", "-O0"))
            env["CC"] = "cc"
            run("explicit compiler always executes", [])
            env["CC"] = ""
        records = list((cache / "test-verdicts-v1").iterdir())
        expect("has verdict records " + str(mode), True, len(records) >= 2)
        for path in records:
            path.write_text(path.name + "?")
        run("damaged records cause execution", [])
        run("damaged records repaired", pure)

        dependent = Path("test-env.snru")
        dependent.write_text('fn setting() -> bool { env("SAANRU_TEST_SETTING") == "yes" }\n'
                             'fn test_setting() -> bool { setting() }\n')
        for value, code in (("yes", 0), ("yes", 0), ("no", 1), ("yes", 0)):
            status, out, err = saanru("test", str(dependent), "--json", "--reuse", *mode,
                                     env={**env, "SAANRU_TEST_SETTING": value})
            expect("observe changed environment in a callee " + str(mode),
                   (code, False, ""), (status, '"cached":true' in out, err))


def dependency_path():
    here = Path.cwd()
    for name, deps in (("app", 'z = "../right"\nb = "../left"'), ("left", 'inner = "../base"'),
                       ("right", 'base = "../base"'), ("base", "")):
        folder = Path("why-project") / name
        folder.mkdir(parents=True)
        (folder / "saanru.toml").write_text(f'[package]\nname = "{name}"\n[dependencies]\n{deps}\n')
    subdir = Path("why-project/app/src")
    subdir.mkdir()
    os.chdir(subdir)
    try:
        opts = {"SAANRU_OFFLINE": "1"}
        for target in ("base", "inner"):
            status, out, err = saanru("why", target, "--json", env=opts)
            expect("shortest dependency path with aliases: " + target,
                   (0, {"path": ["app", "b (left)", "inner (base)"]}, ""), (status, json.loads(out), err))
        expect("direct dependency via its package name", (0, "app -> z (right)\n", ""), saanru("why", "right", env=opts))
        status, out, _ = saanru("why", "unknown", "--json", env=opts)
        expect("unknown dependency", (1, True), (status, "no Saanru dependency" in json.loads(out)["message"]))
    finally:
        os.chdir(here)


def package():
    """`saanru new`, and commands in the folder it makes."""
    expect("saanru new", 0, saanru("new", "tool")[0])
    expect("UI starter", 0, saanru("new", "notebook", "--ui")[0])
    expect("UI starter checks", 0, saanru("check", "notebook/src/main.snru")[0])
    expect("UI starter runs its headless test", 0, saanru("test", "--interp", "notebook/src/main.snru")[0])
    expect("UI starter in a named directory", 0, saanru("new", ".My Notebook", "--ui")[0])
    expect("UI starter uses a portable executable name", True, 'name = "My-Notebook"' in Path(".My Notebook/saanru.toml").read_text())
    os.makedirs("occupied/src")
    with open("occupied/src/main.snru", "w") as f:
        f.write("my program")
    expect("starter preserves existing source", 1, saanru("new", "occupied", "--ui")[0])
    with open("occupied/src/main.snru") as f:
        expect("source contents", "my program", f.read())
    expect("starter cleans partial files", False, os.path.exists("occupied/src/app.css") or os.path.exists("occupied/saanru.toml"))
    expect("saanru new, a library", 0, saanru("new", "lib")[0])
    os.rename("lib/src/main.snru", "lib/src/lib.snru")
    for path, text in (("tool/src/main.snru", "mod lib;\n" + ARGS), ("lib/src/lib.snru", "fn seven() -> i64 { 7 }\n")):
        with open(path, "w") as out:
            out.write(text)
    manifest = '[package]\nname = "tool"\n\n[dependencies]\n'

    def depend(line):
        with open("saanru.toml", "w") as out:
            out.write(manifest + line + "\n")

    os.chdir("tool")
    for line in ('lib = "../lib"', 'lib = { path = "../lib" }', 'lib = { version = "1", path = "../lib" }   # as in Cargo'):
        depend(line)
        for mode in ([], ["--interp"]):
            expect(f"{line} {mode}", (3, "one\n-5\n--json\n", ""), saanru("run", *mode, "--", "one", "-5", "--json"))
    expect("saanru run in a package", (3, "", ""), saanru("run"))
    status, _, err = saanru("run", "report")
    expect("an argument that looks like a file", (1, True), (status, err.endswith("goes after `--`: `saanru run -- report`\n")))
    expect("saanru build in a package", (0, "built tool\n"), saanru("build")[:2])
    expect("what it built", b"one\n", subprocess.run(["./tool", "one"], capture_output=True).stdout)
    expect("saanru build with a file", (0, "built main\n"), saanru("build", "src/main.snru")[:2])
    depend('lib = "../nowhere"')
    status, _, err = saanru("run")
    expect("a dependency that is not there", (1, True), (status, "saanru.toml says it is in" in err and "nowhere`, where there is no `src/lib.snru`" in err))
    depend('lib = { version = "1" }')
    status, out, err = saanru("run")
    expect("a dependency that is not installed", (1, "", "error[E_LOAD]: `lib` is not installed; run `saanru install`"), (status, out, err.split("\n")[0]))
    os.chdir("..")


def arguments_in_bytes():
    """Arguments of a program need not be UTF-8, and reach it as they are. What is for `saanru` itself has to be."""
    odd = [b"A\xffB", b"\xa3", "é".encode(), b"\xe2\x82", b"-\xff", b""]
    words = [a for a in odd if not a.startswith(b"-")]

    def run(*args, program=SAANRU):
        r = subprocess.run([program, *args], capture_output=True, timeout=60)
        return r.returncode, r.stdout, r.stderr

    def printed(args):
        return b"".join(a + b"\n" for a in args)

    with open("shows.snru", "w") as out:
        out.write("fn test_shows() { for i in 1..arg_count() { println(arg(i)); } }\n")
    expect("saanru new, for bytes", 0, saanru("new", "bytes")[0])
    with open("bytes/src/main.snru", "w") as out:
        out.write(ARGS)
    expect("saanru build, for bytes", 0, saanru("build", "args.snru", "-o", "shows")[0])
    expect("bytes for a program that was built", (3, printed(odd), b""), run(*odd, program="./shows"))
    for mode in ([], ["--interp"]):
        for what, want, args in (
            ("after --", odd, ["run", *mode, "args.snru", "--", *odd]),
            ("before --", words, ["run", *mode, "args.snru", *words]),
            ("and the file after --", odd, ["run", *mode, "--", "args.snru", *odd]),
            ("through the toolchain", odd, ["toolchain", "exec", "run", *mode, "args.snru", "--", *odd]),
        ):
            expect(f"bytes {what} {mode}", (3, printed(want), b""), run(*args))
        os.chdir("bytes")
        expect(f"bytes in a package {mode}", (3, printed(odd), b""), run("run", *mode, "--", *odd))
        os.chdir("..")
        status, out, _ = run("test", *mode, "shows.snru", "--", *odd)
        expect(f"bytes for a test {mode}", (0, True), (status, out.startswith(printed(odd))))
        status, out, err = run("run", *mode, "args.snru", b"-\xff")
        want = "error: `-\ufffd` is not UTF-8; arguments for the program go after `--`\n"
        expect(f"a flag in bytes without -- {mode}", (1, b"", want), (status, out, err.decode()))

    name = b"A\xffB"
    refusal = "`A\ufffdB` is not UTF-8"
    for args in (
        *([c] for c in ("run", "test", "build", "check", "audit", "contracts", "proofs", "fmt", "doc", "bind", "new", "install", "remove", "update",
                        "why", "search", "publish", "guide", "lsp", "version", "schema", "compute", "laws", "agent", "lock", "workspace")),
        ["check", "--"], ["run", "--"], ["build", "args.snru", "-o"], ["run", "--link"], ["install", "npm"],
    ):
        status, out, err = run(*args, name)
        expect(f"saanru {' '.join(args)} and a name in bytes", (1, b"", "error: " + refusal), (status, out, err.decode().split(";")[0].rstrip()))
    status, out, _ = run("check", "--json", name)
    expect("saanru check --json and a name in bytes", (1, "E_USAGE", refusal), (status, *(json.loads(out)[k] for k in ("code", "message"))))
    status, out, err = run(name)
    expect("a command in bytes", (2, b"", True), (status, out, err.decode().startswith("error: unknown command `A\ufffdB`\n")))


def source_endings():
    path = Path("endings.snru")
    run = lambda *args: subprocess.run([SAANRU, *args, path], capture_output=True, timeout=60)
    diagnostics = []
    for ending in (b"\n", b"\r\n", b"\r"):
        literal = b'r#"a' + ending + b'//inside"#'
        path.write_bytes(ending.join([b'fn main() {', b'  // ordinary comment', b'  println(' + literal + b');', b'}']))
        expect("check source line endings", 0, run("check").returncode)
        formatted = run("fmt")
        expect("keep original raw bytes and real comment", (0, True, 1),
               (formatted.returncode, literal in formatted.stdout, formatted.stdout.count(b"// ordinary comment")))
        path.write_bytes(formatted.stdout)
        expect("format line endings twice", formatted.stdout, run("fmt").stdout)
        for args in (["run"], ["run", "--interp"]):
            r = run(*args)
            expect("literal bytes after formatting", (0, b"a" + ending + b"//inside\n", b""),
                   (r.returncode, r.stdout, r.stderr))
        body = ending.join([b"{", b"// }", b"  return 1;", b"}"])
        path.write_bytes(b"extern js fn value() -> i64 " + body + ending + b"fn main() {}")
        formatted = run("fmt")
        expect("keep foreign source bytes", (0, True), (formatted.returncode, body in formatted.stdout))
        path.write_bytes(formatted.stdout)
        expect("format embedded source twice", formatted.stdout, run("fmt").stdout)
        path.write_bytes(ending.join([b"fn main() {", b"// comment", '    println("🥝", absent);'.encode(), b"}"]))
        r = run("check", "--json")
        d = json.loads(r.stdout)
        diagnostics.append((r.returncode, d["code"], d["line"], d["col"]))
    expect("check has the same scalar source location", [(1, diagnostics[0][1], 3, 18)] * 3, diagnostics)


def sizes_of_windows(f):
    """`saanru sizes` and `saanru preview`, as far as they need no window."""
    # The first time it compiles all of `std::ui`, which takes a busy machine a minute.
    at_work = lambda *args: saanru(*args, timeout=600)
    refused(["sizes", f, "--from", "900", "--to", "300"], "`--from 900` is more than `--to 300`")
    refused(["sizes", f, "--from", "small"], "`--from` takes a number from 100 to 20000, not `small`")
    refused(["sizes", f, "--text", "100,20"], "`--text` takes numbers from 50 to 1000 with `,` between them, 8 at most, not `100,20`")
    refused(["preview", f, "--size", "393"], "`--size` takes a width and a height in pixels, such as `393x852`, not `393`")
    refused(["preview", f, "--text", "9"], "`--text` takes a number from 50 to 400, in percent, not `9`")
    refused(["preview", f, "--picture"], "`--picture` needs a value; write `--picture <file.png>`")
    if os.name == "nt":
        return
    Path("none.snru").write_text("mod std;\nfn main() { println(3); }\n")
    expect("no window to look at", (1, "3\n", "error: the program ended without opening a window, so there is nothing to look at; `saanru sizes` is for programs that call `std::ui::run`\n"), at_work("sizes", "none.snru"))
    Path("wide.snru").write_text("""mod std;
use std::ui::Ui;
fn view(m: &i64) -> Ui<i64> {
    ui {
        column {
            row(width = 300) { text("fixed") }
            row(width = 400) { button(on_click = 1, width = 400) { text("wide") } }
        }
    }
}
fn main() { std::ui::run("Wide", 0, |m: &mut i64, n: i64| { m = n; }, view); }
""")
    words = "button \"wide\" sticks out of the column around it, 80 px to the right"
    status, out, err = at_work("sizes", "wide.snru", "--text", "100", "--height", "500")
    expect("what does not fit", (1, [f"wide.snru:7:38: {words}", "  100 % letters: up to 398 px wide", "", "1 thing does not fit in windows 320 to 2200 px wide and 500 px high. Everything fits with",
                                     "  100 % letters: from 399 px wide on"], ""), (status, out.splitlines(), err))
    status, out, err = at_work("sizes", "wide.snru", "--json", "--text", "100", "--height", "500")
    expect("what does not fit, as JSON", (1, [{"file": "wide.snru", "line": 7, "column": 38, "message": words, "text_size": 100, "height": 500, "from": 320, "to": 398}], ""), (status, [json.loads(line) for line in out.splitlines()], err))
    expect("what fits", (0, "Everything fits in windows 400 to 900 px wide and 500 and 300 px high, with 100 and 200 % letters.\n", ""), at_work("sizes", "wide.snru", "--from", "400", "--to", "900", "--height", "500,300", "--text", "100,200"))


def main():
    source_endings()
    f, other = "f.snru", "g.snru"
    for name, text in ((f, DIVIDES), (other, DIVIDES), ("args.snru", ARGS), ("h.h", "int one(void);\n")):
        with open(name, "w") as out:
            out.write(text)

    # A typo is not a check that passed.
    expect("the right flag", 1, saanru("check", f, "--no-traps")[0])
    refused(["check", f, "--no-trap"], "unknown flag `--no-trap`; did you mean `--no-traps`?")
    refused(["check", f, "--requre-proved"], "unknown flag `--requre-proved`; did you mean `--require-proved`?")
    refused(["build", f, "--no-chek"], "unknown flag `--no-chek`; did you mean `--no-check`?")
    refused(["audit", f, "--jsno"], "unknown flag `--jsno`; did you mean `--json`?")
    refused(["fmt", f, "--wriet"], "unknown flag `--wriet`; did you mean `--write`?")
    # A flag of another command, other ways to write one, and one that nothing resembles.
    refused(["check", f, "--no-check"], "unknown flag `--no-check`; `saanru check` does not have it, `saanru run` and `saanru build` do")
    refused(["check", f, "--allow-effects=none"], "unknown flag `--allow-effects=none`; write `--allow-effects none`")
    refused(["build", f, "-O3"], "unknown flag `-O3`; write `--opt-level 3`")
    refused(["build", f, "--output", "x"], "unknown flag `--output`; did you mean `-o`?")
    refused(["build", f, "--release"], "unknown flag `--release`; leave it out, native code is always optimized")
    refused(["doc", f, "-o", "x"], "unknown flag `-o`; did you mean `--out`?")
    refused(["fmt", f, "--check"], "unknown flag `--check`; `saanru fmt` takes --write")
    refused(["new", "--bare"], "unknown flag `--bare`; `saanru new` takes --ui")
    # Both names are packages of Saanru.
    refused(["install", "other", "lib"], "there is no `saanru.toml` in this folder or above it; `saanru new DIR` makes a package")
    refused(["install", "npm", "--global"], "unknown flag `--global`; `saanru install` takes --offline, --no-default-features, --features")
    refused(["install", "rust", "one", "two"], "expected `saanru install npm|pypi|rust [PACKAGE]`; install one package per command")
    refused(["install", "npm", "one", "--features", "a"], "`--features` is about one crate of Rust; write `saanru install rust CRATE --features a,b`")
    refused(["install", "one", "--no-default-features"], "`--no-default-features` is about one crate of Rust; write `saanru install rust CRATE --no-default-features`")
    expect("package usage", True, "saanru guide packages" in saanru("install", "--help")[1])
    expect("help install", saanru("install", "--help"), saanru("help", "install"))
    for module, manager in (("py", "pypi"), ("node", "npm")):
        Path("foreign.snru").write_text("mod std;\nuse std::result::Result;\nfn main() -> Result<(), String> { "
                                      f'std::{module}::call("missing", "f", "[]")?; Result::Ok(()) }}\n')
        status, out, err = saanru("run", "foreign.snru")
        expect("missing package of " + manager, (1, True), (status, f"saanru install {manager} missing" in err))
    rust = "extern rust fn positive(x: i32) -> bool = demo::positive;\n"
    Path("foreign.snru").write_text(rust + "fn main() { println(positive(1)); }\n")
    formatted = saanru("fmt", "foreign.snru")[1]
    Path("formatted.snru").write_text(formatted)
    expect("format Rust import", (True, formatted), (rust in formatted, saanru("fmt", "formatted.snru")[1]))
    expect("check Rust import without Cargo", 0, saanru("check", "foreign.snru")[0])
    expect("audit names the Rust function", True, "demo::positive" in saanru("audit", "foreign.snru")[1])
    status, _, err = saanru("run", "--interp", "foreign.snru")
    expect("interpreter names the Rust function", (2, True), (status, "demo::positive" in err))
    expect("build Rust import without Cargo project", True, "saanru install rust CRATE" in saanru("build", "foreign.snru")[2])
    Path("foreign.snru").write_text("mod std;\n" + rust + 'fn answer() -> i64 { 42 }\n'
                                  + 'fn test_foreign() { std::node::call("x", "", "[]"); }\n'
                                  + 'fn main() { println(positive(1)); }\n')
    status, _, err = saanru("build", "foreign.snru", "--lib")
    expect("a library with JavaScript", (1, True), (status, "a library cannot use JavaScript, as `test_foreign` does: Node.js has to start before it" in err))
    text = Path("foreign.snru").read_text().replace("std::node::", "std::py::")
    Path("foreign.snru").write_text(text)
    expect("only the library exports need linking", 0, saanru("build", "foreign.snru", "--lib", "--opt-level", "0")[0])
    Path("service.snru").write_text('mod std;\nuse std::services::{Clock, FixedClock};\n'
                                  'fn ms(clock: &dyn Clock) -> i64 { clock.now_ms() }\n'
                                  'fn timestamp() -> i64 { let c = FixedClock { time_ms: 1015 }; ms(&c) }\n')
    expect("a borrowed clock in a library leaves out unused services", 0, saanru("build", "service.snru", "--lib")[0])
    generated = Path(".saanru/rust/twins")
    generated.mkdir(parents=True)
    (generated / "mod.snru").write_text("struct Inner { x: i64 }\nstruct Twin { member: Inner }\n"
                                      "trait Twin { fn get(&self) -> i64 { 42 } }\nasync fn background() -> i64 { 42 }\n")
    Path("twins.snru").write_text("mod std;\nuse rust::twins::Twin;\nfn member(t: Twin) -> i64 { t.member.x }\n"
                                "fn api() -> i64 { 0 }\n")
    expect("a type and trait of the same name retain their dependencies", 0, saanru("build", "twins.snru", "--lib")[0])
    Path("ordinary.snru").write_text('mod std;\nfn main() { println(42); }\n')
    expect("unused native imports at O0", 0, saanru("build", "ordinary.snru", "--opt-level", "0")[0])
    expect("unused native imports on cached run at O0", (0, "42\n", ""), saanru("run", "ordinary.snru", "--cc-flags", "-O0"))
    # Flags that did nothing, files that nobody looked at.
    refused(["build", f, "--strict-exports"], "`--strict-exports` does nothing without `--lib`; add `--lib`")
    refused(["check", f, "--max-checks", "1"], "`--max-checks` does nothing without `--watch`; add `--watch`")
    refused(["check", f, other], f"`saanru check` takes one file, and `{other}` is another; run it once for each")
    sizes_of_windows(f)
    topics = ", ".join(f"`{t}`" for t in TOPICS)
    refused(["guide", "std::vec"], f"unknown topic `std::vec`; the topics are {topics}")
    refused(["guide", "vec", "maps"], f"unknown topic `maps`; the topics are {topics}")
    expect("nothing was built", [], [n for n in os.listdir(".") if n in ("f", "x", "g")])

    # The guide and its topics are the files in docs/.
    page = (ROOT / "docs/AGENT.md").read_text()
    pages = [(ROOT / f"docs/guide/{t}.md").read_text() for t in TOPICS]
    expect("saanru guide", (0, page, ""), saanru("guide"))
    for topic, text in zip(TOPICS, pages):
        expect(f"saanru guide {topic}", (0, text, ""), saanru("guide", topic))
        expect(f"the guide names {topic}", True, f"`{topic}`" in page)
    expect("saanru guide with all topics", (0, "\n".join(pages), ""), saanru("guide", *TOPICS))
    expect("files in docs/guide", sorted(TOPICS), sorted(p.stem for p in (ROOT / "docs/guide").iterdir()))

    # Commands with arguments of their own.
    for args, want in (
        (["laws", "--requre", "x"], "unknown flag `--requre`; did you mean `--require`?"),
        (["lock", "--verfy"], "unknown flag `--verfy`; did you mean `--verify`?"),
        (["compute", f, "--mpa", "div"], "unknown flag `--mpa`; did you mean `--map`?"),
        (["agent", "symbols", f, "--jsn"], "unknown flag `--jsn`; did you mean `--json`?"),
        (["agent", "edit", f, "div", "--revison", "x"], "unknown flag `--revison`; did you mean `--revision`?"),
    ):
        status, out, err = saanru(*args)
        expect("saanru " + " ".join(args), (1, True), (status, want in out.replace('\\"', '"') + err))

    # A flag that needs a value: at the end, and before another flag.
    for command, flags in {
        "run": ["--link", "--cc-flags"],
        "test": ["--link", "--cc-flags", "--filter"],
        "build": ["-o", "--emit-c", "--opt-level", "--cc-flags", "--gpu", "--link", "--target", "--wasm-imports", "--allow-effects"],
        "check": ["--allow-effects", "--max-checks"],
        "proofs": ["-o", "--verify"],
        "doc": ["--out"],
        "bind": ["--only", "--out", "--cc-flags"],
        "compute": ["--map", "--backend", "-o"],
        "laws": ["--require", "--instantiate", "--verify"],
        "lock": ["--out", "--link", "--target"],
    }.items():
        for flag in flags:
            for more in ([], ["--lib"]):
                if more and flag == "--cc-flags":
                    continue  # its value begins like a flag
                status, out, err = saanru(command, f, flag, *more)
                expect(f"saanru {command} {flag} without a value", (1, True), (status, f"`{flag}` needs a value" in out + err))
    status, out, _ = saanru("agent", "edit", f, "div", "--revision")
    expect("saanru agent edit --revision without a value", (1, True), (status, "`--revision` needs a value" in out))

    # The usage text and the table of flags are the same, so neither can forget one.
    _, usage, _ = saanru("help")
    for command in ("run", "test", "build", "check", "audit", "contracts", "proofs", "fmt", "doc", "bind", "lsp",
                    "install", "remove", "update", "search", "publish"):
        lines = re.findall(rf"^  saanru {command}\b.*(?:\n {{10,}}.*)*", usage, re.M)
        _, _, err = saanru(command, f, "--zzzzzz")
        if command in ("run", "test"):
            continue
        expect(f"flags of saanru {command}", flags_in("".join(lines)), flags_in(err.split("takes ", 1)[-1]))
    for command in ("run", "test"):
        for flag in flags_in("".join(re.findall(rf"^  saanru {command}\b.*(?:\n {{10,}}.*)*", usage, re.M))):
            if flag == "--":
                continue
            _, out, err = saanru(command, f, flag, *(["m"] if flag == "--link" else ["-O1"] if flag == "--cc-flags" else []))
            expect(f"saanru {command} takes {flag}", False, "unknown flag" in out + err)
    for args in (["help"], ["--help"], ["check", "--help"], ["build", f, "-h"], ["laws", "--help"], ["agent", "--help"], ["compute", "--help"]):
        status, out, _ = saanru(*args)
        expect("saanru " + " ".join(args), (0, True), (status, "saanru" in out))
    expect("saanru lsp --stdio", 0, saanru("lsp", "--stdio")[0])
    status, _, err = saanru("chekc", f)
    expect("unknown command", (2, True), (status, err.startswith("error: unknown command `chekc`; did you mean `check`?\n")))

    # What is meant for the program reaches it, on both backends.
    for mode in ([], ["--interp"]):
        got = saanru("run", *mode, "args.snru", "one", "-5", "-", "--", "--json", "-x", "--", "two")
        expect(f"program arguments {mode}", (3, "one\n-5\n-\n--json\n-x\n--\ntwo\n", ""), got)
        got = saanru("run", *mode, "--", "args.snru", "one")
        expect(f"a file after -- {mode}", (3, "one\n", ""), got)
        status, _, err = saanru("run", *mode, "args.snru", "--name", "x")
        want = "error: unknown flag `--name`; arguments for the program go after `--`, as in `saanru run f.snru -- --name`\n"
        expect(f"a flag for the program without -- {mode}", (1, want), (status, err))

    # `run` and `test` say when they interpret, and why. The program does the same.
    with open("t.snru", "w") as out:
        out.write("fn test_one() { assert(1 == 1, \"one\"); }\n")
    for cc, why in (
        ("/nonexistent/cc", "there is no C compiler `/nonexistent/cc`, which `CC` names"),
        ("no-such-compiler", "there is no C compiler `no-such-compiler`, which `CC` names"),
        ("cc -O1", "`CC` names one program, and there is none called `cc -O1`; flags go in --cc-flags"),
        ("false", "failed with exit status: 1"),
    ):
        env = {"CC": cc}
        for args in (["run", "args.snru", "one"], ["test", "t.snru"]):
            name = f"CC={cc!r} saanru {args[0]}"
            status, out, err = saanru(*args, env=env)
            plain = saanru(args[0], "--interp", *args[1:])
            expect(name, plain[:2], (status, out))
            expect(name + " says so in one line", (1, True, True), (err.count("\n"), err.startswith("note: using the interpreter: "), why in err))
            status, out, err = saanru(args[0], "--json", *args[1:], env=env)
            expect(name + " --json", saanru(args[0], "--interp", "--json", *args[1:])[:2], (status, out))
            notes = [json.loads(line) for line in err.splitlines()]
            expect(name + " --json, stderr", (["note"], True), ([n["event"] for n in notes], why in notes[0]["message"]))
    expect("--interp says nothing", "", saanru("run", "--interp", "args.snru", env={"CC": "cc -O1"})[2])
    # Only a program that the interpreter cannot run needs a C compiler.
    with open("uses_std.snru", "w") as out:
        out.write("mod std;\nfn main() { println(str_from(\"a,b\").split(\",\").len()); }\n")
    with open("calls_c.snru", "w") as out:
        out.write("mod std;\nextern fn getppid() -> i32;\nfn parent() -> i64 { getppid() as i64 }\nfn main() { println(1); println(parent()); }\n")
    status, out, err = saanru("run", "uses_std.snru", env={"CC": "no-such-compiler"})
    expect("the standard library without a C compiler", (0, "2\n", True), (status, out, err.startswith("note: using the interpreter: ")))
    expect("a call of C without a C compiler", (1, "", "error: there is no C compiler `no-such-compiler`, which `CC` names\n"),
           saanru("run", "calls_c.snru", env={"CC": "no-such-compiler"}))
    nobody_reads()
    check_timings()
    test_selection()
    plain_check_cache()
    on_any_number_of_threads()
    selective_check()
    native_cache_inputs()
    linked_programs()
    test_reuse()
    dependency_path()
    package()
    arguments_in_bytes()
    classes_of_tailwind()
    status, _, err = saanru("build", f, "-o", "x", env={"CC": "cc -O1"})
    expect("saanru build with flags in CC", (1, "error: `CC` names one program, and there is none called `cc -O1`; flags go in --cc-flags\n"), (status, err))
    # Without a C compiler every command that needs one says how to get it.
    how = "xcode-select --install" if sys.platform == "darwin" else "install "
    with open("map.snru", "w") as out:
        out.write("fn half(x: u32) -> u32 { x / 2 }\nfn main() {}\n")
    for args in (["build", f, "-o", "x"], ["bind", "zlib.h"], ["compute", "map.snru", "--map", "half", "-o", "x"], ["lock", "map.snru"]):
        status, out, err = saanru(*args, env={"PATH": "/nonexistent", "CC": ""})
        want = "there is no C compiler, `cc` is not on the PATH; install "
        expect(f"saanru {args[0]} without a C compiler", (1, True, True), (status, want in err, how in err))


with tempfile.TemporaryDirectory() as tmp:
    os.chdir(tmp)
    os.environ["SAANRU_CACHE"] = os.path.join(tmp, "cache")
    main()
    os.chdir("/")
if failures:
    print("FAIL (command line):")
    for text in failures:
        print("  " + text)
    sys.exit(1)
print(f"command line: {checks} checks ok")
