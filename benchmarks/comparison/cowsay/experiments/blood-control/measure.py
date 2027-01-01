"""Compare two native translations of the width-40 fixture and original Perl cowsay."""
import argparse
import datetime
import itertools
import json
import os
import platform
import random
import re
import runpy
import shutil
import statistics
import subprocess
import sys
import tempfile
import time
from pathlib import Path


HERE = Path(__file__).resolve().parent
FIXTURE = HERE.parent.parent
baseline = runpy.run_path(str(FIXTURE / "measure.py"))
digest = baseline["digest"]


def with_file_size(source):
    # Match Saanru's regular-file reservation while keeping the pipe path and reading to EOF.
    original = """pub fn main() needs { std.sys.Stdio } fails { std.sys.IoError } {
    let input = std.bytes.Bytes.new()"""
    replacement = """pub fn main() needs { std.sys.Stdio, std.sys.Fs } fails { std.sys.IoError } {
    let size = std.sys.stdin_size()
    let input = if size > 0 { std.bytes.Bytes.with_capacity(size + std.sys.READ_SPARE) }
                else { std.bytes.Bytes.new() }"""
    if source.count(original) != 1:
        raise ValueError("unexpected Blood entry point")
    return source.replace(original, replacement)


def verify(commands, work, env):
    rng = random.Random(35677)
    cases = [b"", b"\n", b"short", b"two words\n", b"a" * 39 + b" b", b"x" * 730,
             b" ".join([b"w" * 22] * 3072), b" ".join([b"z" * 22] * 3072 + [b"a" * 39])]
    for _ in range(24):
        cases.append(b" ".join(b"z" * rng.randint(1, 80) for _ in range(rng.randint(1, 80))))
    full = work / "prose"
    full.write_bytes(baseline["prose"]())
    for data in cases:
        want = subprocess.check_output(commands["perl"], input=data, env=env, timeout=30)
        for name, cmd in commands.items():
            if name == "perl":
                continue
            got = subprocess.check_output(cmd, input=data, env=env, timeout=30)
            if got != want:
                raise ValueError(f"{name} output differs for {data[:120]!r}")
    output = {}
    for name, cmd in commands.items():
        with full.open("rb") as stdin:
            output[name] = subprocess.check_output(cmd, stdin=stdin, env=env, timeout=120)
    if any(value != output["perl"] for value in output.values()):
        raise ValueError("10 MB fixture differs")
    return full, dict(cases_per_binary=len(cases) + 1, output_bytes=len(output["perl"]),
                      output_sha256=digest(output["perl"]))


def sample(cmd, source, env):
    with source.open("rb") as stdin:
        start = time.perf_counter_ns()
        with subprocess.Popen(cmd, stdin=stdin, stdout=subprocess.DEVNULL, env=env) as child:
            _, status, usage = os.wait4(child.pid, 0)
            elapsed = time.perf_counter_ns() - start
            child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode:
            raise subprocess.CalledProcessError(child.returncode, cmd)
        rss_bytes = usage.ru_maxrss if sys.platform == "darwin" else usage.ru_maxrss * 1024
        return dict(wall_ms=elapsed / 1e6, cpu_ms=(usage.ru_utime + usage.ru_stime) * 1000,
                    rss_bytes=rss_bytes)


def describe(rows):
    programs = rows[0]["values"]
    medians = {name: {key: statistics.median(r["values"][name][key] for r in rows)
                      for key in vals} for name, vals in programs.items()}
    paired = {}
    comparisons = [("saanru", "blood"), ("perl", "saanru"), ("perl", "blood")]
    if "blood_sized" in programs:
        comparisons += [("saanru", "blood_sized"), ("blood_sized", "blood"), ("perl", "blood_sized")]
    for a, b in comparisons:
        ratios = [r["values"][a]["wall_ms"] / r["values"][b]["wall_ms"] for r in rows]
        rng = random.Random(9189)
        boot = sorted(statistics.median(rng.choices(ratios, k=len(rows))) for _ in range(10000))
        paired[a + "_over_" + b] = dict(median=statistics.median(ratios),
                                         percentile_bootstrap_95=[boot[249], boot[9749]])
    return dict(medians=medians, paired_wall_ratios=paired)


def mac_counters(commands, full, env, work):
    pairs = []
    for i in range(6):
        names = [n for n in commands if n != "perl"]
        if i % 2:
            names.reverse()
        row = {}
        for name in names:
            report = work / "time.txt"
            with full.open("rb") as stdin:
                subprocess.run(["/usr/bin/time", "-l", "-o", report, *commands[name]], stdin=stdin,
                               stdout=subprocess.DEVNULL, env=env, check=True)
            row[name] = {key: int(re.search(r"^\s*(\d+)\s+" + label, report.read_text(), re.M)[1])
                         for key, label in [("instructions", "instructions retired"),
                                            ("cycles", "cycles elapsed")]}
        pairs.append(row)
    return pairs


def benchmark(args, work):
    env = dict(os.environ, LC_ALL="C.UTF-8", COWPATH=str(args.oracle / "cows"))
    for name, expected in baseline["ORACLE_FILES"].items():
        if digest((args.oracle / name).read_bytes()) != expected:
            raise ValueError(f"expected original cowsay 3.03 at {args.oracle / name}")
    for name in ("package.blood", "main.blood"):
        shutil.copyfile(HERE / name, work / name)
    saanru_source = args.saanru_source or FIXTURE / "experiments" / "baseline" / "main.snru"
    saanru = work / "saanru-cow"
    blood = work / "blood-cow"
    subprocess.run([args.saanru, "build", saanru_source, "--opt-level", "2", "-o", saanru],
                   cwd=work, stdout=sys.stderr, check=True)
    subprocess.run([args.blood, "build", "--release", "--opt", "2", "-o", blood, "--db", work / "db"],
                   cwd=work, stdout=sys.stderr, check=True)
    commands = dict(saanru=[saanru], blood=[blood], perl=[args.perl, args.oracle / "cowsay", "-W", "40"])
    reservation = None
    if args.size_control:
        source = with_file_size((HERE / "main.blood").read_text())
        (work / "main.blood").write_text(source)
        sized = work / "blood-sized-cow"
        subprocess.run([args.blood, "build", "--release", "--opt", "2", "-o", sized, "--db", work / "db"],
                       cwd=work, stdout=sys.stderr, check=True)
        commands["blood_sized"] = [sized]
        reservation = dict(source_sha256=digest(source.encode()), program_sha256=digest(sized.read_bytes()))
    full, parity = verify(commands, work, env)
    orders = list(itertools.permutations(commands))
    rng = random.Random(74077)
    rows = []
    for _ in range(args.rounds // len(orders)):
        rng.shuffle(orders)
        for order in orders:
            rows.append(dict(order=order, values={n: sample(commands[n], full, env) for n in order}))
    empty = work / "empty"
    empty.touch()
    startup = [{n: sample(commands[n], empty, env) for n in order} for order in orders]
    cpu = (subprocess.check_output(["sysctl", "-n", "machdep.cpu.brand_string"], text=True).strip()
           if sys.platform == "darwin" else platform.processor())
    return dict(utc=datetime.datetime.now(datetime.timezone.utc).isoformat(), host=platform.platform(),
                cpu=cpu, logical_cpus=os.cpu_count(), context="shared unpinned host, fresh processes, "
                "file stdin, /dev/null stdout, one complete verification per renderer before timing",
                versions={name: subprocess.check_output([exe, "--version"], text=True).strip()
                          for name, exe in [("saanru", args.saanru), ("blood", args.blood)]},
                cc=subprocess.check_output([os.environ.get("CC", "cc"), "--version"], text=True).splitlines()[0],
                perl_version=subprocess.check_output([args.perl, "-e", "print $^V"], text=True),
                hashes={name: digest(path.read_bytes()) for name, path in
                        [("saanru_compiler", args.saanru), ("blood_compiler", args.blood), ("perl", args.perl),
                         ("saanru_source", saanru_source), ("blood_source", HERE / "main.blood"),
                         ("saanru_program", saanru), ("blood_program", blood), ("input", full)]},
                file_reservation_control=reservation,
                cow_files=baseline["ORACLE_FILES"], parity=parity, input_bytes=full.stat().st_size,
                opt_level=2, order_seed=74077, samples=rows, summary=describe(rows), empty=startup,
                mac_native_counter_pairs=mac_counters(commands, full, env, work) if sys.platform == "darwin" else [])


if __name__ == "__main__":
    p = argparse.ArgumentParser(description=__doc__)
    for name in ("saanru", "blood", "oracle"):
        p.add_argument("--" + name, required=True, type=lambda s: Path(s).resolve())
    p.add_argument("--perl", type=lambda s: Path(s).resolve(), default=Path("/usr/bin/perl"))
    p.add_argument("--saanru-source", type=lambda s: Path(s).resolve(), help="Saanru renderer to compare (default: original whole-input implementation)")
    p.add_argument("--size-control", action="store_true", help="also test Blood with file-size reservation")
    p.add_argument("--rounds", type=int)
    args = p.parse_args()
    block_size = 24 if args.size_control else 6
    if args.rounds is None:
        args.rounds = 24 if args.size_control else 18
    if args.rounds < block_size or args.rounds % block_size:
        p.error(f"rounds must be a positive multiple of {block_size}")
    with tempfile.TemporaryDirectory(prefix="cow-control-") as tmp:
        print(json.dumps(benchmark(args, Path(tmp)), indent=2))
