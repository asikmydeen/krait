"""Replay the cowsay output experiments on macOS with the built-in C compiler and Perl."""

import argparse
import itertools
import json
import os
from pathlib import Path
import platform
import random
import re
import runpy
import shutil
import statistics
import subprocess
import tempfile
import time

HERE = Path(__file__).resolve().parent
FIXTURE = HERE.parent.parent
REFERENCE = runpy.run_path(str(FIXTURE / "measure.py"))
VARIANTS = ("base", "copy", "test")
CC = ["/usr/bin/cc", "-std=c11", "-Wno-parentheses-equality", "-Wno-format-security",
      "-Wno-deprecated-declarations", "-O2"]
FLUSH = "        if (((int64_t)(((int64_t)(((saanru_str){ (v_lines).ptr, (v_lines).len })).len)) >= (int64_t)(INT64_C(65536)))) {"


def instrument(code, buffered):
    signatures = {
        "saanru_string_room(char* ptr, int64_t len, int64_t n) {": "room",
        "saanru_string_moved(char* ptr, int64_t len, int64_t cap) {": "grown",
        "saanru_string_add(saanru_string* s, const char* p, int64_t n) {": "appended",
        "static inline void saanru_put(saanru_str s) {": "puts_count",
    }
    row = "const char* prefix, const char* suffix) {"
    if row in code:
        signatures[row] = "row_appends"
    names = [*signatures.values(), "flushed", "capacity"]
    replacements = {signature: signature + " ++" + name + ";" for signature, name in signatures.items()}
    if buffered:
        replacements[FLUSH] = (FLUSH + "\n        ++flushed; "
                               "if (saanru_string_own(v_lines.ptr) < v_lines.len) abort(); "
                               "capacity = saanru_string_own(v_lines.ptr);")
    report = 'fprintf(stderr, "' + " ".join(name + "=%llu" for name in names) + '\\n", ' + ", ".join(names) + ");"
    replacements["return saanru_start();"] = f"int status = saanru_start(); {report} return status;"
    for original, replacement in replacements.items():
        if code.count(original) != 1:
            raise ValueError(f"expected one generated C match for {original!r}")
        code = code.replace(original, replacement)
    return "static unsigned long long " + ", ".join(names) + ";\n" + code


def prepare(args, work, env):
    def build(source, generated, binary):
        subprocess.run([args.saanru, "build", source, "--opt-level", "2", "--emit-c", generated,
                        "-o", binary], check=True, env={**env, "CC": CC[0]})

    def compile_c(source, binary):
        subprocess.run([*CC, "-o", binary, source, "-pthread", "-lm"], check=True)

    def patch(source, destination):
        with (HERE / (args.strategy + ".patch")).open("rb") as diff:
            subprocess.run(["patch", "-s", "-o", destination, source], stdin=diff, check=True)

    programs = {}
    for name in VARIANTS:
        folder = work / name
        folder.mkdir()
        programs[name] = folder / "saanru-cow"
    base_c, test_c = work / "base/base.c", work / "test/test.c"
    source = FIXTURE / "experiments" / "baseline" / "main.snru"
    build(source, base_c, programs["base"])
    shutil.copy2(programs["base"], programs["copy"])
    if args.strategy != "direct":
        patch(base_c, test_c)
        compile_c(test_c, programs["test"])
    else:
        test_source = work / "test/direct.snru"
        patch(source, test_source)
        build(test_source, test_c, programs["test"])
    for name, generated in (("base", base_c), ("test", test_c)):
        counted = work / name / "instrument.c"
        buffered = name == "base" or args.strategy != "direct"
        counted.write_text(instrument(generated.read_text(), buffered))
        compile_c(counted, work / name / "instrument")
    return programs


def small_cases():
    yield from [b"", b"\n", b"a", b"a" * 38 + b" b", b"a" * 39, b"a" * 40,
                b"a" * 85 + b"\n", b"word", b"short final row", b"w" * 38 + b" " + b"z" * 38,
                (b"w" * 20 + b" ") * 199999 + b"x", (b"1234 " * 12000) + b"last"]
    rng = random.Random(38742)
    words = [b"w", b"word", b"print", b"ab" * 20, b"a" * 39, b"q" * 38]
    for _ in range(40):
        yield b" ".join(rng.choice(words) for _ in range(rng.randint(1, 44)))


def verify(args, programs, work, env):
    sha = REFERENCE["digest"]
    for filename, digest in REFERENCE["ORACLE_FILES"].items():
        if sha((args.oracle / filename).read_bytes()) != digest:
            raise ValueError(f"wrong Perl oracle for {filename}")
    oracle = ["/usr/bin/perl", args.oracle / "cowsay", "-W", "40"]
    archive = json.loads((FIXTURE / "macos-arm64.json").read_text())
    corpus = REFERENCE["prose"]()
    if sha(corpus) != archive["input_sha256"]:
        raise ValueError("archived input mismatch")
    full = work / "full"
    full.write_bytes(corpus)
    (work / "empty").touch()
    sample = work / "sample"

    def output(command, infile):
        with infile.open("rb") as stream:
            return subprocess.run(command, stdin=stream, capture_output=True, env=env,
                                  timeout=40, check=True)

    samples = list(small_cases())
    for data, infile in itertools.chain(((item, sample) for item in samples), [(corpus, full)]):
        if infile == sample:
            sample.write_bytes(data)
        expected = output(oracle, infile).stdout
        for name in ("base", "test"):
            child = output([programs[name]], infile)
            if child.stdout != expected or child.stderr:
                raise ValueError(f"{name} disagrees with Perl on {len(data)} input bytes")
    if sha(expected) != archive["output_sha256"]:
        raise ValueError("archived output mismatch")
    counters = {}
    for name in ("base", "test"):
        child = output([work / name / "instrument"], full)
        if child.stdout != expected:
            raise ValueError(f"{name} instrumented output differs")
        counters[name] = {k: int(v) for k, v in re.findall(r"(\w+)=(\d+)", child.stderr.decode())}
    return {"counters": counters, "cases_per_variant": len(samples) + 1,
            "input_sha256": sha(corpus), "output_sha256": sha(expected),
            "input_bytes": len(corpus), "output_bytes": len(expected),
            "executables": {name: sha(path.read_bytes()) for name, path in programs.items()}}


def timed(program, infile, env):
    with infile.open("rb") as stream, open(os.devnull, "wb") as sink:
        start = time.perf_counter_ns()
        child = subprocess.Popen([program], stdin=stream, stdout=sink, stderr=sink, env=env)
        _, status, usage = os.wait4(child.pid, 0)
        elapsed = time.perf_counter_ns() - start
        child.returncode = os.waitstatus_to_exitcode(status)
        if child.returncode:
            raise RuntimeError(f"{program} returned {child.returncode}")
        return {"wall_ms": elapsed / 1e6, "cpu_ms": 1000 * (usage.ru_stime + usage.ru_utime),
                "max_rss_bytes": usage.ru_maxrss}


def timing(args, programs, work, env):
    full = work / "full"
    for _ in range(3):
        for program in programs.values():
            timed(program, full, env)
    rng = random.Random(args.seed)

    def sample(order, infile):
        return {"order": order, "values": {name: timed(programs[name], infile, env) for name in order}}

    rounds = []
    for _ in range(args.rounds // 6):
        orders = list(itertools.permutations(VARIANTS))
        rng.shuffle(orders)
        rounds.extend(sample(order, full) for order in orders)
    controls = [sample(order, work / "empty") for order in itertools.permutations(VARIANTS)]
    hardware = []
    labels = {"cycles": "cycles elapsed", "instructions": "instructions retired",
              "max_rss_bytes": "maximum resident set size"}
    for i in range(6):
        order = ("base", "test") if i % 2 == 0 else ("test", "base")
        values = {}
        for name in order:
            with full.open("rb") as stream:
                child = subprocess.run(["/usr/bin/time", "-l", programs[name]], stdin=stream,
                                       stdout=subprocess.DEVNULL, stderr=subprocess.PIPE, env=env, check=True)
            listing = child.stderr.decode()
            values[name] = {k: int(re.search(r"^\s*(\d+)\s+" + label, listing, re.M)[1])
                            for k, label in labels.items()}
        hardware.append({"order": order, "values": values})
    median = statistics.median
    ratios = {metric: median(row["values"]["test"][metric] / row["values"]["base"][metric]
                             for row in rounds) for metric in ("wall_ms", "cpu_ms", "max_rss_bytes")}
    return {"rounds": rounds, "empty_controls": controls, "hardware_counter_pairs": hardware,
            "median_paired_test_over_base": ratios}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("strategy", choices=("reuse", "direct", "row"))
    parser.add_argument("--saanru", type=Path, required=True)
    parser.add_argument("--oracle", type=Path, required=True)
    parser.add_argument("--result", type=Path, required=True)
    parser.add_argument("--verify-only", action="store_true")
    parser.add_argument("--rounds", type=int, default=48)
    parser.add_argument("--seed", type=int, default=20261230)
    args = parser.parse_args()
    if platform.system() != "Darwin" or args.rounds < 6 or args.rounds % 6:
        parser.error("use macOS and a positive multiple of six rounds")
    args.saanru, args.oracle = args.saanru.resolve(), args.oracle.resolve()
    env = {**os.environ, "LC_ALL": "C.UTF-8", "COWPATH": str(args.oracle / "cows")}
    with tempfile.TemporaryDirectory(prefix="saanru-cowsay-output-") as tmp:
        work = Path(tmp)
        programs = prepare(args, work, env)
        result = verify(args, programs, work, env)
        result.update({"strategy": args.strategy, "machine": platform.platform(), "seed": args.seed,
                       "cc": subprocess.check_output([CC[0], "--version"], text=True).splitlines()[0],
                       "compiler_sha256": REFERENCE["digest"](args.saanru.read_bytes())})
        if not args.verify_only:
            result.update(timing(args, programs, work, env))
        with args.result.open("x") as outfile:
            json.dump(result, outfile, indent=2)
            outfile.write("\n")


if __name__ == "__main__":
    main()
