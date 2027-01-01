"""Compare the width-40 Saanru fixture with original Perl cowsay 3.03 on stdin."""

import argparse
import datetime
import hashlib
import json
import os
import platform
import resource
import signal
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path


HERE = Path(__file__).resolve().parent
ORACLE_FILES = {
    "cowsay": "9a35a2eb25a581f7956d46a2333dfd689364b021a57af80e139f6c8b329def36",
    "cows/default.cow": "da4d563fdbb2334a7b70a2c916c299696ffc53f546e456d6c3d3a9b3c69a7142",
}


def digest(data):
    return hashlib.sha256(data).hexdigest()


def prose():
    phrase = (
        b"Every spring the river fills with rain. The shallow water moves past the old "
        b"stone bridge and the boats return to the harbor. From the far bank a child "
        b"can watch a line of small birds cross the wide blue sky. "
    )
    size = 10_000_000
    return (phrase * (1 + size // len(phrase)))[:size - 2] + b".\n"


def replay_checks(commands, env, work):
    # A full-width row after the first chunk settles the width of a pipe prefix.
    word = b"x" * 21
    narrow = b" ".join([word] * 12000) + b"\n"
    prefix = (word + b" ") * 4200 + b"w" * 39
    late = prefix + b" " + b" ".join([word] * 17500) + b"\n"

    def check(command, expected, **kw):
        result = subprocess.run(command, capture_output=True, env=env, timeout=60, **kw)
        if result.returncode or result.stdout != expected or result.stderr:
            raise ValueError(f"cowsay replay differs: {result.stderr!r}")

    def file_limit():
        resource.setrlimit(resource.RLIMIT_FSIZE, (196608, 196608))
        signal.signal(signal.SIGXFSZ, signal.SIG_IGN)

    for data in (narrow, late):
        expected = subprocess.check_output(commands["perl"], input=data, env=env)
        # A limit above the unresolved prefix but below the whole paragraph also catches
        # accidentally spooling a regular file, and continuing to spool a resolved pipe.
        with (work / "offset-input").open("w+b") as source:
            source.write(b"skip " + data)
            source.seek(5)
            check(commands["saanru"], expected, stdin=source, preexec_fn=file_limit)
        if data == late:
            check(commands["saanru"], expected, input=data, preexec_fn=file_limit)
        else:
            check(commands["saanru"], expected, input=data)
            failed = subprocess.run(commands["saanru"], input=data, env=env, capture_output=True,
                                    preexec_fn=file_limit, timeout=60)
            if failed.returncode != 1 or failed.stdout or b"temporary file" not in failed.stderr:
                raise ValueError(f"unexpected spool failure: {failed.returncode}, {failed.stderr!r}")


def run(args, work):
    oracle = args.oracle.resolve()
    for name, expected in ORACLE_FILES.items():
        if digest((oracle / name).read_bytes()) != expected:
            raise ValueError(f"expected cowsay 3.03 at {oracle / name}")
    binary = work / "saanru-cow"
    subprocess.run([args.saanru, "build", args.source, "--opt-level", "2", "-o", binary],
                   stdout=sys.stderr, check=True)
    commands = {"saanru": [binary], "perl": [args.perl, oracle / "cowsay", "-W", "40"]}
    env = dict(os.environ, COWPATH=str(oracle / "cows"), LC_ALL="C.UTF-8")
    # Cover the first/last border, the 39-column split and a long word.
    for small in (b"", b"one word\n", b"a" * 39 + b" b", b"a" * 85):
        a, b = [subprocess.check_output(cmd, input=small, env=env) for cmd in commands.values()]
        if a != b:
            raise ValueError(f"small fixture differs for {small!r}")
    if args.source.resolve() == HERE / "main.snru":
        replay_checks(commands, env, work)
    data = prose()
    source = work / "prose.txt"
    source.write_bytes(data)
    # Each program reads a regular file via stdin for both the parity run and the timed runs.
    outputs = []
    for cmd in commands.values():
        with source.open("rb") as stdin:
            outputs.append(subprocess.check_output(cmd, stdin=stdin, env=env, timeout=180))
    if outputs[0] != outputs[1]:
        raise ValueError("10 MB fixture differs")
    output_bytes, output_sha = len(outputs[0]), digest(outputs[0])
    del outputs
    pairs = []
    for i in range(args.pairs):
        order = ["saanru", "perl"] if i % 2 == 0 else ["perl", "saanru"]
        times = {}
        for name in order:
            with source.open("rb") as stdin:
                start = time.perf_counter_ns()
                child = subprocess.run(commands[name], stdin=stdin, stdout=subprocess.DEVNULL, env=env)
                times[name] = round((time.perf_counter_ns() - start) / 1_000_000, 3)
                child.check_returncode()
        pairs.append({"order": order, "ms": times})
    cpu = platform.processor()
    if sys.platform == "darwin":
        cpu = subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
    return {
        "utc": datetime.datetime.now(datetime.timezone.utc).isoformat(),
        "host": platform.platform(), "cpu": cpu, "logical_cpus": os.cpu_count(),
        "context": "shared host, unpinned, warmed by the parity run, fresh processes, stdout to /dev/null",
        "saanru": subprocess.check_output([args.saanru, "--version"], text=True).strip(),
        "saanru_compiler_sha256": digest(args.saanru.read_bytes()),
        "saanru_fixture_sha256": digest(args.source.read_bytes()),
        "saanru_program_sha256": digest(binary.read_bytes()), "opt_level": 2,
        "cc": subprocess.check_output([os.environ.get("CC", "cc"), "--version"], text=True).splitlines()[0],
        "perl": subprocess.check_output([args.perl, "-e", "print $^V"], text=True),
        "perl_executable_sha256": digest(args.perl.read_bytes()),
        "text_wrap": subprocess.check_output([args.perl, "-MText::Wrap", "-e", "print $Text::Wrap::VERSION"], text=True),
        "cowsay": "3.03", "cowsay_commit": "38fed456fa0a343468fda5ace1aec8a9d7208d20",
        "oracle_sha256": ORACLE_FILES, "locale": env["LC_ALL"],
        "input_bytes": len(data), "input_sha256": digest(data),
        "output_bytes": output_bytes, "output_sha256": output_sha,
        "pairs": pairs,
        "median_ms": {k: statistics.median(row["ms"][k] for row in pairs) for k in commands},
        "median_paired_perl_over_saanru": statistics.median(row["ms"]["perl"] / row["ms"]["saanru"] for row in pairs),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, default=HERE / "main.snru", help="Saanru renderer to build")
    parser.add_argument("--saanru", type=Path, required=True, help="release compiler")
    parser.add_argument("--oracle", type=Path, required=True, help="pinned cowsay 3.03 source directory")
    parser.add_argument("--perl", type=Path, default=Path(shutil.which("perl") or "/usr/bin/perl"))
    parser.add_argument("--pairs", type=int, default=10)
    args = parser.parse_args()
    if args.pairs < 1:
        parser.error("--pairs must be positive")
    with tempfile.TemporaryDirectory(prefix="saanru-cowsay-") as temp:
        print(json.dumps(run(args, Path(temp)), indent=2))
