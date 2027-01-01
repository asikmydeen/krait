"""Time a checked CommonMark build and replay its actual native C driver command."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import platform
import shutil
import subprocess
import tempfile
import time

from mark import ROOT, INPUT, HTML


CAPTURE = """#!/usr/bin/env python3
import json
import os
from pathlib import Path
import shutil
import sys

args = sys.argv[1:]
inputs = [arg for arg in args if arg.endswith('.c')]
if len(inputs) != 1 or '-o' not in args:
    raise SystemExit('expected one C input and a named executable')
shutil.copyfile(inputs[0], os.environ['PROBE_C'])
args_out = list(args)
args_out[args_out.index(inputs[0])] = '$input'
args_out[args_out.index('-o') + 1] = '$output'
Path(os.environ['PROBE_ARGS']).write_text(json.dumps(args_out))
cc = os.environ['PROBE_CC']
os.execv(cc, [cc, *args])
"""


def timed(command, env):
    start = time.perf_counter_ns()
    result = subprocess.run(command, env=env, cwd=ROOT, stdout=subprocess.PIPE,
                            stderr=subprocess.PIPE, check=True)
    return time.perf_counter_ns() - start, result


def verify(exe, fixture, reference):
    result = subprocess.run([exe, "--commonmark", "--unsafe-html", fixture], capture_output=True,
                            check=True)
    if result.stdout != reference or result.stderr:
        raise ValueError(f"{exe} produced unexpected output")


def replay_args(template, source, output):
    return [str(source) if arg == "$input" else str(output) if arg == "$output" else arg
            for arg in template]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("saanru", "cmark", "spec-text"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--rounds", type=int, default=3)
    args = parser.parse_args()
    if args.rounds < 1:
        parser.error("--rounds must be positive")
    compiler = args.saanru.resolve(strict=True)
    cc = shutil.which(os.environ.get("CC", "cc"))
    if not cc:
        parser.error("a native C compiler must be on PATH or in CC")
    spec = b"\n\n".join([args.spec_text.read_bytes()] * 16)
    if hashlib.sha256(spec).hexdigest() != INPUT:
        raise ValueError("unexpected input fixture")
    main_kr = "examples/commonmark/main.snru"
    with tempfile.TemporaryDirectory() as directory:
        tmp = Path(directory)
        env = {**os.environ, "CC": cc}
        source, capture, wrapper = tmp / "mark.c", tmp / "arguments.json", tmp / "capture"
        fixture = tmp / "spec-16.md"
        fixture.write_bytes(spec)
        reference = subprocess.check_output([args.cmark.resolve(strict=True), "--unsafe", fixture])
        if hashlib.sha256(reference).hexdigest() != HTML:
            raise ValueError("unexpected reference HTML")

        wrapper.write_text(CAPTURE)
        wrapper.chmod(0o700)
        capture_env = {**env, "CC": str(wrapper), "PROBE_CC": cc, "PROBE_ARGS": str(capture),
                       "PROBE_C": str(source), "SAANRU_CACHE": str(tmp / "cache-capture")}
        captured = tmp / "captured"
        subprocess.run([compiler, "build", main_kr, "-o", captured], env=capture_env,
                       cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
        verify(captured, fixture, reference)
        template = json.loads(capture.read_text())
        expected = {"-std=c11", "-Wno-parentheses-equality", "-Wno-format-security",
                    "-Wno-deprecated-declarations", "-O2", "-o", "$output", "$input", "-pthread"}
        if set(template) - expected - {"-lm", "-ldl"} or not expected.issubset(template):
            raise ValueError(f"review split compile/link flags for this toolchain: {template}")
        libs = [arg for arg in template if arg.startswith("-l")]
        c_flags = [arg for arg in template if arg not in libs]
        print(json.dumps(dict(host=platform.platform(),
                              saanru=subprocess.check_output([compiler, "version"], text=True).strip(),
                              cc=subprocess.check_output([cc, "--version"], text=True).splitlines()[0],
                              native_args=template, c_bytes=source.stat().st_size,
                              c_sha256=hashlib.sha256(source.read_bytes()).hexdigest(),
                              input_sha256=INPUT, html_sha256=HTML)))
        for i in range(args.rounds):
            d = tmp / str(i)
            d.mkdir()
            env["SAANRU_CACHE"] = str(d / "cache")
            row = {"round": i + 1}
            order = ["stock", "combined", "split"]
            order = order[i % 3:] + order[:i % 3]
            row["order"] = order
            for case in order:
                exe = d / case
                if case == "stock":
                    row["stock_ns"], _ = timed([compiler, "build", main_kr, "-o", exe], env)
                elif case == "combined":
                    row["combined_ns"], _ = timed([cc, *replay_args(template, source, exe)], env)
                else:
                    obj = d / "mark.o"
                    row["compile_object_ns"], _ = timed([cc, "-c", *replay_args(c_flags, source, obj)], env)
                    row["link_ns"], _ = timed([cc, "-pthread", "-o", exe, obj, *libs], env)
                    row["object_bytes"] = obj.stat().st_size
                verify(exe, fixture, reference)
                row[case + "_bytes"] = exe.stat().st_size
            _, check = timed([compiler, "check", main_kr, "--json", "--timings"], env)
            events = [json.loads(s) for s in check.stderr.splitlines() if s.startswith(b'{"event":"timings"')]
            if len(events) != 1 or events[0]["unit"] != "ms":
                raise ValueError("missing check stage timings")
            row["check_stages_ms"] = events[0]["stages"]
            row["check_total_ms"] = events[0]["total"]
            print(json.dumps(row))


if __name__ == "__main__":
    main()
