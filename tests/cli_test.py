#!/usr/bin/env python3
"""The command line says what it does not do: unknown flags, missing values and
second files are refused, arguments of a program reach it, and `krait run` says when
and why it interprets. cli_test.py [KRAIT]"""
import json
import os
import re
import subprocess
import sys
import tempfile
from pathlib import Path

KRAIT = os.path.abspath(sys.argv[1] if len(sys.argv) > 1 else "target/release/krait")
ROOT = Path(__file__).resolve().parent.parent
TOPICS = ["vec", "string", "map", "set", "io", "async", "ffi", "lib", "registry", "packages", "contracts", "gpu", "compute"]
DIVIDES = "fn div(a: i64, b: i64) -> i64 { a / b }\nfn main() { println(div(7, arg_count())); }\n"
ARGS = "fn main() -> i64 { for i in 1..arg_count() { println(arg(i)); } 3 }\n"
failures = []
checks = 0


def krait(*args, env=None, stdin=""):
    r = subprocess.run([KRAIT, *args], capture_output=True, text=True, input=stdin, env={**os.environ, **(env or {})}, timeout=60)
    return r.returncode, r.stdout, r.stderr


def expect(what, want, got):
    global checks
    checks += 1
    if want != got:
        failures.append(f"{what}\n    want {want!r}\n    got  {got!r}")


def refused(args, message, code="E_USAGE"):
    """Exit status 1 and nothing done, as text and as JSON."""
    name = "krait " + " ".join(args)
    expect(name, (1, "", f"error: {message}\n"), krait(*args))
    if args[0] in ("run", "test", "build", "check", "audit", "contracts", "proofs"):
        status, out, err = krait(args[0], "--json", *args[1:])
        got = json.loads(out)
        want = {"file": "", "line": 0, "col": 0, "phase": "usage", "code": code, "message": message}
        if "; " in message:
            want["hint"] = message.split("; ", 1)[1]
        expect(name + " (as JSON)", (1, want, ""), (status, got, err))


def nobody_reads():
    """When the reader of its output goes away, `krait` ends as a program it built does:
    without a word, and with the status of SIGPIPE in a shell."""
    def gone(stream, *args):
        reader, writer = os.pipe()
        os.close(reader)
        r = subprocess.run([KRAIT, *args], stdin=subprocess.DEVNULL, timeout=60,
                           **{"stdout": subprocess.PIPE, "stderr": subprocess.PIPE, stream: writer})
        os.close(writer)
        other = r.stderr if stream == "stdout" else r.stdout
        return (r.returncode if r.returncode >= 0 else 128 - r.returncode), other

    with open("wrong.kr", "w") as out:
        out.write("fn main() { let x: i64 = true; }\n")
    for args in (["help"], ["version"], ["guide", "vec"], ["check", "args.kr"], ["check", "--json", "wrong.kr"], ["fmt", "args.kr"],
                 ["audit", "args.kr"], ["agent", "symbols", "args.kr"], ["laws", "--help"], ["lock", "--help"], ["compute", "--help"],
                 ["build", "args.kr", "-o", "x"], ["test", "t.kr"], ["test", "--interp", "t.kr"], ["run", "args.kr", "x"], ["run", "--interp", "args.kr", "x"]):
        expect(f"krait {' '.join(args)}, and nobody reads", (141, b""), gone("stdout", *args))
    for args in (["check", "wrong.kr"], ["run", "wrong.kr"], ["nonsense"]):
        expect(f"krait {' '.join(args)}, and nobody reads the errors", (141, b""), gone("stderr", *args))


def flags_in(text):
    return set(re.findall(r"(?<![\w-])--?[a-z][a-z-]*", text))


def package():
    """`krait new`, and commands in the folder it makes."""
    expect("krait new", 0, krait("new", "tool")[0])
    expect("krait new, a library", 0, krait("new", "lib")[0])
    os.rename("lib/src/main.kr", "lib/src/lib.kr")
    for path, text in (("tool/src/main.kr", "mod lib;\n" + ARGS), ("lib/src/lib.kr", "fn seven() -> i64 { 7 }\n")):
        with open(path, "w") as out:
            out.write(text)
    manifest = '[package]\nname = "tool"\n\n[dependencies]\n'

    def depend(line):
        with open("krait.toml", "w") as out:
            out.write(manifest + line + "\n")

    os.chdir("tool")
    for line in ('lib = "../lib"', 'lib = { path = "../lib" }', 'lib = { version = "1", path = "../lib" }   # as in Cargo'):
        depend(line)
        for mode in ([], ["--interp"]):
            expect(f"{line} {mode}", (3, "one\n-5\n--json\n", ""), krait("run", *mode, "--", "one", "-5", "--json"))
    expect("krait run in a package", (3, "", ""), krait("run"))
    status, _, err = krait("run", "report")
    expect("an argument that looks like a file", (1, True), (status, err.endswith("goes after `--`: `krait run -- report`\n")))
    expect("krait build in a package", (0, "built tool\n"), krait("build")[:2])
    expect("what it built", b"one\n", subprocess.run(["./tool", "one"], capture_output=True).stdout)
    expect("krait build with a file", (0, "built main\n"), krait("build", "src/main.kr")[:2])
    depend('lib = "../nowhere"')
    status, _, err = krait("run")
    expect("a dependency that is not there", (1, True), (status, "krait.toml says it is in" in err and "nowhere`, where there is no `src/lib.kr`" in err))
    depend('lib = { version = "1" }')
    status, out, err = krait("run")
    expect("a dependency that is not installed", (1, "", "error[E_LOAD]: `lib` is not installed; run `krait install`"), (status, out, err.split("\n")[0]))
    os.chdir("..")


def main():
    f, other = "f.kr", "g.kr"
    for name, text in ((f, DIVIDES), (other, DIVIDES), ("args.kr", ARGS), ("h.h", "int one(void);\n")):
        with open(name, "w") as out:
            out.write(text)

    # A typo is not a check that passed.
    expect("the right flag", 1, krait("check", f, "--no-traps")[0])
    refused(["check", f, "--no-trap"], "unknown flag `--no-trap`; did you mean `--no-traps`?")
    refused(["check", f, "--requre-proved"], "unknown flag `--requre-proved`; did you mean `--require-proved`?")
    refused(["build", f, "--no-chek"], "unknown flag `--no-chek`; did you mean `--no-check`?")
    refused(["audit", f, "--jsno"], "unknown flag `--jsno`; did you mean `--json`?")
    refused(["fmt", f, "--wriet"], "unknown flag `--wriet`; did you mean `--write`?")
    # A flag of another command, other ways to write one, and one that nothing resembles.
    refused(["check", f, "--no-check"], "unknown flag `--no-check`; `krait check` does not have it, `krait run` and `krait build` do")
    refused(["check", f, "--allow-effects=none"], "unknown flag `--allow-effects=none`; write `--allow-effects none`")
    refused(["build", f, "-O3"], "unknown flag `-O3`; write `--opt-level 3`")
    refused(["build", f, "--output", "x"], "unknown flag `--output`; did you mean `-o`?")
    refused(["build", f, "--release"], "unknown flag `--release`; leave it out, native code is always optimized")
    refused(["doc", f, "-o", "x"], "unknown flag `-o`; did you mean `--out`?")
    refused(["fmt", f, "--check"], "unknown flag `--check`; `krait fmt` takes --write")
    refused(["new", "--bare"], "unknown flag `--bare`; `krait new` takes none")
    # Both names are packages of Krait.
    refused(["install", "other", "lib"], "there is no `krait.toml` in this folder or above it; `krait new DIR` makes a package")
    refused(["install", "npm", "--global"], "unknown flag `--global`; `krait install` takes --offline, --no-default-features, --features")
    refused(["install", "rust", "one", "two"], "expected `krait install npm|pypi|rust [PACKAGE]`; install one package per command")
    refused(["install", "npm", "one", "--features", "a"], "`--features` is about one crate of Rust; write `krait install rust CRATE --features a,b`")
    refused(["install", "one", "--no-default-features"], "`--no-default-features` is about one crate of Rust; write `krait install rust CRATE --no-default-features`")
    expect("package usage", True, "krait guide packages" in krait("install", "--help")[1])
    expect("help install", krait("install", "--help"), krait("help", "install"))
    for module, manager in (("py", "pypi"), ("node", "npm")):
        Path("foreign.kr").write_text("mod std;\nuse std::result::Result;\nfn main() -> Result<(), String> { "
                                      f'std::{module}::call("missing", "f", "[]")?; Result::Ok(()) }}\n')
        status, out, err = krait("run", "foreign.kr")
        expect("missing package of " + manager, (1, True), (status, f"krait install {manager} missing" in err))
    rust = "extern rust fn positive(x: i32) -> bool = demo::positive;\n"
    Path("foreign.kr").write_text(rust + "fn main() { println(positive(1)); }\n")
    formatted = krait("fmt", "foreign.kr")[1]
    Path("formatted.kr").write_text(formatted)
    expect("format Rust import", (True, formatted), (rust in formatted, krait("fmt", "formatted.kr")[1]))
    expect("check Rust import without Cargo", 0, krait("check", "foreign.kr")[0])
    expect("audit names the Rust function", True, "demo::positive" in krait("audit", "foreign.kr")[1])
    status, _, err = krait("run", "--interp", "foreign.kr")
    expect("interpreter names the Rust function", (2, True), (status, "demo::positive" in err))
    expect("build Rust import without Cargo project", True, "krait install rust CRATE" in krait("build", "foreign.kr")[2])
    Path("foreign.kr").write_text("mod std;\n" + rust + 'fn answer() -> i64 { 42 }\n'
                                  + 'fn test_foreign() { std::node::call("x", "", "[]"); }\n'
                                  + 'fn main() { println(positive(1)); }\n')
    status, _, err = krait("build", "foreign.kr", "--lib")
    expect("a library with JavaScript", (1, True), (status, "a library cannot use JavaScript, as `test_foreign` does: Node.js has to start before it" in err))
    text = Path("foreign.kr").read_text().replace("std::node::", "std::py::")
    Path("foreign.kr").write_text(text)
    expect("only the library exports need linking", 0, krait("build", "foreign.kr", "--lib", "--opt-level", "0")[0])
    Path("ordinary.kr").write_text('mod std;\nfn main() { println(42); }\n')
    expect("unused native imports at O0", 0, krait("build", "ordinary.kr", "--opt-level", "0")[0])
    expect("unused native imports on cached run at O0", (0, "42\n", ""), krait("run", "ordinary.kr", "--cc-flags", "-O0"))
    # Flags that did nothing, files that nobody looked at.
    refused(["build", f, "--strict-exports"], "`--strict-exports` does nothing without `--lib`; add `--lib`")
    refused(["check", f, "--max-checks", "1"], "`--max-checks` does nothing without `--watch`; add `--watch`")
    refused(["check", f, other], f"`krait check` takes one file, and `{other}` is another; run it once for each")
    topics = ", ".join(f"`{t}`" for t in TOPICS)
    refused(["guide", "std::vec"], f"unknown topic `std::vec`; the topics are {topics}")
    refused(["guide", "vec", "maps"], f"unknown topic `maps`; the topics are {topics}")
    expect("nothing was built", [], [n for n in os.listdir(".") if n in ("f", "x", "g")])

    # The guide and its topics are the files in docs/.
    page = (ROOT / "docs/AGENT.md").read_text()
    pages = [(ROOT / f"docs/guide/{t}.md").read_text() for t in TOPICS]
    expect("krait guide", (0, page, ""), krait("guide"))
    for topic, text in zip(TOPICS, pages):
        expect(f"krait guide {topic}", (0, text, ""), krait("guide", topic))
        expect(f"the guide names {topic}", True, f"`{topic}`" in page)
    expect("krait guide with all topics", (0, "\n".join(pages), ""), krait("guide", *TOPICS))
    expect("files in docs/guide", sorted(TOPICS), sorted(p.stem for p in (ROOT / "docs/guide").iterdir()))

    # Commands with arguments of their own.
    for args, want in (
        (["laws", "--requre", "x"], "unknown flag `--requre`; did you mean `--require`?"),
        (["lock", "--verfy"], "unknown flag `--verfy`; did you mean `--verify`?"),
        (["compute", f, "--mpa", "div"], "unknown flag `--mpa`; did you mean `--map`?"),
        (["agent", "symbols", f, "--jsn"], "unknown flag `--jsn`; did you mean `--json`?"),
        (["agent", "edit", f, "div", "--revison", "x"], "unknown flag `--revison`; did you mean `--revision`?"),
    ):
        status, out, err = krait(*args)
        expect("krait " + " ".join(args), (1, True), (status, want in out.replace('\\"', '"') + err))

    # A flag that needs a value: at the end, and before another flag.
    for command, flags in {
        "run": ["--link", "--cc-flags"],
        "test": ["--link", "--cc-flags"],
        "build": ["-o", "--emit-c", "--opt-level", "--cc-flags", "--gpu", "--link", "--target", "--allow-effects"],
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
                status, out, err = krait(command, f, flag, *more)
                expect(f"krait {command} {flag} without a value", (1, True), (status, f"`{flag}` needs a value" in out + err))
    status, out, _ = krait("agent", "edit", f, "div", "--revision")
    expect("krait agent edit --revision without a value", (1, True), (status, "`--revision` needs a value" in out))

    # The usage text and the table of flags are the same, so neither can forget one.
    _, usage, _ = krait("help")
    for command in ("run", "test", "build", "check", "audit", "contracts", "proofs", "fmt", "doc", "bind", "lsp",
                    "install", "remove", "update", "search", "publish"):
        lines = re.findall(rf"^  krait {command}\b.*(?:\n {{10,}}.*)*", usage, re.M)
        _, _, err = krait(command, f, "--zzzzzz")
        if command in ("run", "test"):
            continue
        expect(f"flags of krait {command}", flags_in("".join(lines)), flags_in(err.split("takes ", 1)[-1]))
    for command in ("run", "test"):
        for flag in flags_in("".join(re.findall(rf"^  krait {command}\b.*(?:\n {{10,}}.*)*", usage, re.M))):
            if flag == "--":
                continue
            _, out, err = krait(command, f, flag, *(["m"] if flag == "--link" else ["-O1"] if flag == "--cc-flags" else []))
            expect(f"krait {command} takes {flag}", False, "unknown flag" in out + err)
    for args in (["help"], ["--help"], ["check", "--help"], ["build", f, "-h"], ["laws", "--help"], ["agent", "--help"], ["compute", "--help"]):
        status, out, _ = krait(*args)
        expect("krait " + " ".join(args), (0, True), (status, "krait" in out))
    expect("krait lsp --stdio", 0, krait("lsp", "--stdio")[0])
    status, _, err = krait("chekc", f)
    expect("unknown command", (2, True), (status, err.startswith("error: unknown command `chekc`; did you mean `check`?\n")))

    # What is meant for the program reaches it, on both backends.
    for mode in ([], ["--interp"]):
        got = krait("run", *mode, "args.kr", "one", "-5", "-", "--", "--json", "-x", "--", "two")
        expect(f"program arguments {mode}", (3, "one\n-5\n-\n--json\n-x\n--\ntwo\n", ""), got)
        got = krait("run", *mode, "--", "args.kr", "one")
        expect(f"a file after -- {mode}", (3, "one\n", ""), got)
        status, _, err = krait("run", *mode, "args.kr", "--name", "x")
        want = "error: unknown flag `--name`; arguments for the program go after `--`, as in `krait run f.kr -- --name`\n"
        expect(f"a flag for the program without -- {mode}", (1, want), (status, err))

    # `run` and `test` say when they interpret, and why. The program does the same.
    with open("t.kr", "w") as out:
        out.write("fn test_one() { assert(1 == 1, \"one\"); }\n")
    for cc, why in (
        ("/nonexistent/cc", "there is no C compiler `/nonexistent/cc`, which `CC` names"),
        ("no-such-compiler", "there is no C compiler `no-such-compiler`, which `CC` names"),
        ("cc -O1", "`CC` names one program, and there is none called `cc -O1`; flags go in --cc-flags"),
        ("false", "failed with exit status: 1"),
    ):
        env = {"CC": cc}
        for args in (["run", "args.kr", "one"], ["test", "t.kr"]):
            name = f"CC={cc!r} krait {args[0]}"
            status, out, err = krait(*args, env=env)
            plain = krait(args[0], "--interp", *args[1:])
            expect(name, plain[:2], (status, out))
            expect(name + " says so in one line", (1, True, True), (err.count("\n"), err.startswith("note: using the interpreter: "), why in err))
            status, out, err = krait(args[0], "--json", *args[1:], env=env)
            expect(name + " --json", krait(args[0], "--interp", "--json", *args[1:])[:2], (status, out))
            notes = [json.loads(line) for line in err.splitlines()]
            expect(name + " --json, stderr", (["note"], True), ([n["event"] for n in notes], why in notes[0]["message"]))
    expect("--interp says nothing", "", krait("run", "--interp", "args.kr", env={"CC": "cc -O1"})[2])
    # Only a program that the interpreter cannot run needs a C compiler.
    with open("uses_std.kr", "w") as out:
        out.write("mod std;\nfn main() { println(str_from(\"a,b\").split(\",\").len()); }\n")
    with open("calls_c.kr", "w") as out:
        out.write("mod std;\nextern fn getppid() -> i32;\nfn parent() -> i64 { getppid() as i64 }\nfn main() { println(1); println(parent()); }\n")
    status, out, err = krait("run", "uses_std.kr", env={"CC": "no-such-compiler"})
    expect("the standard library without a C compiler", (0, "2\n", True), (status, out, err.startswith("note: using the interpreter: ")))
    expect("a call of C without a C compiler", (1, "", "error: there is no C compiler `no-such-compiler`, which `CC` names\n"),
           krait("run", "calls_c.kr", env={"CC": "no-such-compiler"}))
    nobody_reads()
    package()
    status, _, err = krait("build", f, "-o", "x", env={"CC": "cc -O1"})
    expect("krait build with flags in CC", (1, "error: `CC` names one program, and there is none called `cc -O1`; flags go in --cc-flags\n"), (status, err))
    # Without a C compiler every command that needs one says how to get it.
    how = "xcode-select --install" if sys.platform == "darwin" else "install "
    with open("map.kr", "w") as out:
        out.write("fn half(x: u32) -> u32 { x / 2 }\nfn main() {}\n")
    for args in (["build", f, "-o", "x"], ["bind", "zlib.h"], ["compute", "map.kr", "--map", "half", "-o", "x"], ["lock", "map.kr"]):
        status, out, err = krait(*args, env={"PATH": "/nonexistent", "CC": ""})
        want = "there is no C compiler, `cc` is not on the PATH; install "
        expect(f"krait {args[0]} without a C compiler", (1, True, True), (status, want in err, how in err))


with tempfile.TemporaryDirectory() as tmp:
    os.chdir(tmp)
    os.environ["KRAIT_CACHE"] = os.path.join(tmp, "cache")
    main()
    os.chdir("/")
if failures:
    print("FAIL (command line):")
    for text in failures:
        print("  " + text)
    sys.exit(1)
print(f"command line: {checks} checks ok")
