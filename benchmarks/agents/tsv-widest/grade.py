"""Stage a public task, grade one submission, or verify all three starters and reference repairs."""
import argparse
from itertools import product
from pathlib import Path
import random
import shutil
import subprocess
import sys
import tempfile


HERE = Path(__file__).resolve().parent
LANGUAGES = ("krait", "blood", "rust")
DEFAULT_SEED = 18503
TIE = b"a\nbb\n"
TAB = b"\tvalue\t"


def corpus(seed):
    fixed = [b"", b"\n", b"\n\n", b"ab", TIE, TAB, b"a\tb\nc\td\n",
             b"   spaces   ", b"\t\n\t\n", b"\r\n\n", "中\nλ\t🙂\n".encode(),
             b'"quoted\ttab"\x00,end', b"\t" * 4096, b"z\n" * 1024 + b"\ta"]
    rows = [b"", b"x", b"a b", b"\t", b"x\t\t"]
    exhaustive = [a + b"\n" + b + ending for a, b, ending in product(rows, rows, (b"", b"\n"))]
    rng = random.Random(seed)
    generated = []
    fields = ["", " a b ", "中", "🙂", '"', "\x00", "\r", ",", "x"]
    for _ in range(32):
        lines = ["\t".join(rng.choices(fields, k=rng.randint(1, 6)))
                 for _ in range(rng.randint(1, 7))]
        generated.append(("\n".join(lines) + rng.choice(["", "\n"])).encode())
    return list(dict.fromkeys(fixed + exhaustive + generated))


def expected(data):
    lines = data.split(b"\n")
    if lines[-1] == b"":
        lines.pop()
    widths = [len(line.split(b"\t")) for line in lines]
    width = max(widths, default=0)
    number = widths.index(width) + 1 if widths else 0
    return f"{number} {width}\n".encode()


def build(language, source, destination, args):
    compiler = getattr(args, language)
    # Resolve paths before changing to the staged source directory.
    program = shutil.which(compiler)
    if program is None:
        raise SystemExit(f"cannot find {language} compiler {compiler!r}")
    program = str(Path(program).absolute())
    if language == "krait":
        command = [program, "build", "main.kr", "-o", destination]
    elif language == "rust":
        command = [program, "--edition=2021", "-C", "overflow-checks=yes", "main.rs", "-o", destination]
    else:
        command = [program, "build", "--release", "--db", destination.parent / "db", "-o", destination]
    try:
        result = subprocess.run(command, cwd=source, capture_output=True, timeout=180)
    except subprocess.TimeoutExpired:
        raise SystemExit(f"{language}: build timed out after 180 seconds") from None
    if result.returncode:
        diagnostic = (result.stderr or result.stdout).decode(errors="replace").strip()
        print(f"{language}: build failed (exit {result.returncode})", file=sys.stderr)
        if diagnostic:
            print(diagnostic[:1200], file=sys.stderr)
        raise SystemExit(1)


def grade(language, source, args, cases):
    if not source.is_dir():
        raise SystemExit(f"submission directory does not exist: {source}")
    with tempfile.TemporaryDirectory() as directory:
        work = Path(directory)
        project = work / "submission"
        shutil.copytree(source, project)
        binary = work / "program"
        build(language, project, binary, args)
        errors = []
        for index, data in enumerate(cases, 1):
            try:
                result = subprocess.run([binary], cwd=project, input=data, capture_output=True, timeout=5)
            except subprocess.TimeoutExpired:
                raise SystemExit(f"{language}: failed on case {index}/{len(cases)} (5-second execution timeout)") from None
            if result.returncode or result.stderr or result.stdout != expected(data):
                errors.append(data)
    return errors


def stage(language, path):
    shutil.copytree(HERE / "starter" / language, path)
    shutil.copyfile(HERE / "TASK.md", path / "TASK.md")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for language, default in zip(LANGUAGES, ("krait", "blood", "rustc")):
        parser.add_argument("--" + language, default=default, metavar="COMPILER")
    parser.add_argument("--seed", type=int, default=DEFAULT_SEED)
    actions = parser.add_subparsers(dest="action", required=True)
    actions.add_parser("smoke")
    for name in ("stage", "grade"):
        action = actions.add_parser(name)
        action.add_argument("language", choices=LANGUAGES)
        action.add_argument("directory", type=Path)
    args = parser.parse_args()
    if args.action == "stage":
        stage(args.language, args.directory)
        return 0

    cases = corpus(args.seed)
    if args.action == "grade":
        errors = grade(args.language, args.directory, args, cases)
        print(f"{args.language}: {len(cases) - len(errors)}/{len(cases)} exact outputs")
        return int(bool(errors))

    with tempfile.TemporaryDirectory() as directory:
        reference = Path(directory) / "reference"
        shutil.copytree(HERE / "starter", reference)
        with (HERE / "reference.patch").open("rb") as patch:
            subprocess.run(["patch", "-p0"], cwd=reference, stdin=patch,
                           stdout=subprocess.DEVNULL, check=True)
        for language in LANGUAGES:
            failures = grade(language, HERE / "starter" / language, args, cases)
            reference_failures = grade(language, reference / language, args, cases)
            print(f"{language}: starter {len(cases) - len(failures)}/{len(cases)}, "
                  f"reference {len(cases) - len(reference_failures)}/{len(cases)}", flush=True)
            if TIE not in failures or TAB not in failures or reference_failures:
                raise SystemExit("expected each starter to fail the two separate faults and each reference to pass")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
